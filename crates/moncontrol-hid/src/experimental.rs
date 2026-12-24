//! One experimental write to a read-only short-command model
//! ([`moncontrol_protocol::short_models::write`]), under one cross-process lock: read twice, plan,
//! send once, read back. It never resends and never sends a second command.

use crate::probe::{ShortIo, ask, copy_body, drain, send_and_wait};
use crate::{HidError, LOCK_TIMEOUT, Monitor};
use moncontrol_protocol::model::ModelId;
use moncontrol_protocol::plan::Refusal;
use moncontrol_protocol::short::{self, UART_VERSION_QUERY};
use moncontrol_protocol::short_models::{ShortModel, write::GUARDS};
use std::time::Duration;

/// The MPG 322UR QD-OLED X24 answers within 15 ms; GI waits 1500 ms.
const ANSWER_TIMEOUT: Duration = Duration::from_millis(500);
const ACK_TIMEOUT: Duration = Duration::from_millis(1500);
/// Waits before each read-back, until one shows the sent value.
const SETTLE: [Duration; 3] = [Duration::from_millis(300), Duration::from_secs(1), Duration::from_secs(2)];
/// Wait before the second read that has to confirm it: automatic brightness may put the old value back.
const CONFIRM: Duration = Duration::from_millis(1500);

/// A write that was planned, and sent unless `from == to`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExperimentalWrite {
    pub from: i32,
    pub to: i32,
    pub read_back: Option<i32>,
    /// The monitor answered `5600+`. It also does so for a change it ignores.
    pub acknowledged: bool,
    /// GI's names of the settings that read back otherwise than expected; empty is a success.
    pub unexpected: Vec<&'static str>,
}

#[derive(Debug)]
pub enum ExperimentalError {
    /// Nothing was sent.
    Refused(Refusal),
    /// Nothing was sent.
    Hid(HidError),
    /// The command went out, or may have, and the monitor couldn't be read afterwards.
    Unverified(HidError),
}

impl Monitor {
    /// Set `id` to `value` once. `expected` is the model the owner turned this on for, `from_mode` the
    /// picture mode they saw.
    pub fn experimental_write(
        &self,
        expected: ModelId,
        id: &str,
        value: i32,
        from_mode: &str,
    ) -> Result<ExperimentalWrite, ExperimentalError> {
        if self.model != expected {
            return Err(ExperimentalError::Hid(HidError::ModelMismatch));
        }
        let ModelId::Short(model) = self.model else {
            return Err(ExperimentalError::Hid(HidError::Unsupported));
        };
        let _guard = self.lock.acquire(LOCK_TIMEOUT).map_err(ExperimentalError::Hid)?;
        write_with(&self.dev, model, (id, value, from_mode), ANSWER_TIMEOUT, ACK_TIMEOUT, std::thread::sleep)
    }
}

fn write_with(
    io: &impl ShortIo,
    model: ShortModel,
    (id, value, from_mode): (&str, i32, &str),
    answer: Duration,
    ack: Duration,
    sleep: impl Fn(Duration),
) -> Result<ExperimentalWrite, ExperimentalError> {
    let before = read_guards(io, model, answer).map_err(ExperimentalError::Hid)?;
    let again = read_guards(io, model, answer).map_err(ExperimentalError::Hid)?;
    if before != again {
        return Err(ExperimentalError::Hid(HidError::Timeout { what: "a stable snapshot" }));
    }
    let write = model.plan_experimental(&before, id, value, from_mode).map_err(ExperimentalError::Refused)?;
    let (from, to) = (write.from(), write.to());
    if from == to {
        return Ok(ExperimentalWrite { from, to, read_back: Some(from), acknowledged: false, unexpected: Vec::new() });
    }
    drain(io).map_err(ExperimentalError::Hid)?;
    let acknowledged =
        send_and_wait(io, &write.frame(), ack, |raw| raw.strip_prefix(&[1]).unwrap_or(raw).starts_with(b"5600+\r"))
            .map_err(ExperimentalError::Unverified)?
            .is_some();

    let as_expected =
        |read: &Result<Vec<u8>, HidError>| read.as_ref().is_ok_and(|after| write.unexpected(&before, after).is_empty());
    let mut last = Err(HidError::Timeout { what: "read-back" });
    for wait in SETTLE {
        sleep(wait);
        last = read_guards(io, model, answer);
        if !as_expected(&last) {
            continue;
        }
        sleep(CONFIRM);
        last = read_guards(io, model, answer);
        if as_expected(&last) {
            break;
        }
    }
    let after = last.map_err(ExperimentalError::Unverified)?;
    Ok(ExperimentalWrite {
        from,
        to,
        read_back: write.read_back(&after),
        acknowledged,
        unexpected: write.unexpected(&before, &after),
    })
}

/// The UART version and [`GUARDS`] in the layout of a full short snapshot; the rest stays silent.
fn read_guards(io: &impl ShortIo, model: ShortModel, timeout: Duration) -> Result<Vec<u8>, HidError> {
    let mut values = vec![0; 11];
    let raw = ask(io, UART_VERSION_QUERY, timeout, |raw| short::decode_uart_version(raw).is_some())?
        .ok_or(HidError::Timeout { what: "UART version" })?;
    copy_body(&mut values, &raw);
    let ids = model.reads(short::decode_uart_version(&values));
    values.resize(11 * (1 + ids.len()), 0);
    for (i, id) in ids.iter().enumerate().filter(|(_, id)| GUARDS.contains(id)) {
        let read = short::by_id(*id).ok_or(HidError::Unsupported)?;
        if let Some(raw) = ask(io, read.query, timeout, |r| read.decode(r).is_some())? {
            copy_body(&mut values[11 * (1 + i)..][..11], &raw);
        }
    }
    Ok(values)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SHORT_LEN;
    use std::cell::{Cell, RefCell};
    use std::collections::{HashMap, VecDeque};

    /// A monitor that holds its settings by command code and applies writes.
    struct Fake {
        state: RefCell<HashMap<Vec<u8>, [u8; 3]>>,
        queue: RefCell<VecDeque<Vec<u8>>>,
        writes: RefCell<Vec<Vec<u8>>>,
        reads: Cell<usize>,
        acks: bool,
        applies: bool,
        /// Answers this many reads, then falls silent.
        reads_left: Cell<usize>,
        /// The n-th read changes the brightness first.
        drifts_at: Option<usize>,
        /// Applying a write also changes the contrast.
        side_effect: bool,
        /// The send of a write fails.
        send_fails: bool,
    }

    impl Fake {
        fn new() -> Self {
            let state =
                [(b"00150", b"V21"), (b"00120", b"000"), (b"00190", b"000"), (b"00400", b"070"), (b"00410", b"070")];
            Self {
                state: RefCell::new(state.iter().map(|(k, v)| (k.to_vec(), **v)).collect()),
                queue: RefCell::default(),
                writes: RefCell::default(),
                reads: Cell::new(0),
                acks: true,
                applies: true,
                reads_left: Cell::new(usize::MAX),
                drifts_at: None,
                side_effect: false,
                send_fails: false,
            }
        }

        fn with(self, code: &[u8], value: &[u8; 3]) -> Self {
            self.state.borrow_mut().insert(code.to_vec(), *value);
            self
        }

        fn run(&self, value: i32) -> Result<ExperimentalWrite, ExperimentalError> {
            let ms = Duration::from_millis(2);
            write_with(self, ShortModel::Mpg271qrx, ("brightness", value, "user"), ms, ms, |_| {})
        }
    }

    impl ShortIo for Fake {
        fn send(&self, tx: &[u8; SHORT_LEN]) -> Result<(), HidError> {
            assert_eq!(tx[0], 1);
            let body = &tx[1..];
            let end = body.iter().position(|&b| b == b'\r').unwrap();
            assert!(body[end + 1..].iter().all(|&b| b == 0));
            let mut raw = vec![1];
            match &body[..2] {
                b"58" => {
                    self.reads.set(self.reads.get() + 1);
                    if self.drifts_at == Some(self.reads.get()) {
                        self.state.borrow_mut().insert(b"00400".to_vec(), *b"071");
                    }
                    if self.reads_left.get() == 0 {
                        return Ok(());
                    }
                    self.reads_left.set(self.reads_left.get() - 1);
                    let Some(value) = self.state.borrow().get(&body[2..7]).copied() else { return Ok(()) };
                    raw.extend(b"5b");
                    raw.extend(&body[2..7]);
                    raw.extend(value);
                    raw.push(b'\r');
                }
                b"5b" => {
                    self.writes.borrow_mut().push(body[..=end].to_vec());
                    if self.send_fails {
                        return Err(HidError::NotFound);
                    }
                    if self.applies {
                        self.state.borrow_mut().insert(body[2..7].to_vec(), body[7..10].try_into().unwrap());
                    }
                    if self.side_effect {
                        self.state.borrow_mut().insert(b"00410".to_vec(), *b"050");
                    }
                    if !self.acks {
                        return Ok(());
                    }
                    raw.extend(b"5600+\r");
                }
                other => panic!("{other:?}"),
            }
            raw.resize(SHORT_LEN, 0);
            self.queue.borrow_mut().push_back(raw);
            Ok(())
        }

        fn receive(&self, _: Duration) -> Result<Vec<u8>, HidError> {
            Ok(self.queue.borrow_mut().pop_front().unwrap_or_default())
        }
    }

    #[test]
    fn a_write_is_sent_once_and_read_back() {
        let io = Fake::new();
        let done = io.run(60).unwrap();
        assert_eq!(
            done,
            ExperimentalWrite { from: 70, to: 60, read_back: Some(60), acknowledged: true, unexpected: vec![] }
        );
        assert_eq!(*io.writes.borrow(), [b"5b00400060\r".to_vec()]);
        assert_eq!(io.reads.get(), 4 * (1 + GUARDS.len()), "read twice before, twice after");
    }

    #[test]
    fn a_value_the_monitor_puts_back_is_not_a_success() {
        // The first read-back shows 60; by the one that confirms it, the brightness is 71.
        let io = Fake { drifts_at: Some(3 * (1 + GUARDS.len()) + 1), ..Fake::new() };
        let done = io.run(60).unwrap();
        assert_eq!((done.read_back, done.unexpected), (Some(71), vec!["Brightness"]));
        assert_eq!(io.writes.borrow().len(), 1);
    }

    #[test]
    fn the_same_value_sends_nothing() {
        let io = Fake::new();
        assert!(io.run(70).unwrap().unexpected.is_empty());
        assert!(io.writes.borrow().is_empty());
    }

    /// Captured on the MPG 322UR QD-OLED X24 with automatic brightness on.
    #[test]
    fn an_acknowledged_write_the_monitor_ignores_is_reported_and_not_resent() {
        let io = Fake { applies: false, ..Fake::new() };
        let done = io.run(60).unwrap();
        assert_eq!((done.read_back, done.acknowledged, done.unexpected), (Some(70), true, vec!["Brightness"]));
        assert_eq!(io.writes.borrow().len(), 1);
    }

    #[test]
    fn a_missing_acknowledgement_is_settled_by_the_read_back() {
        let io = Fake { acks: false, ..Fake::new() };
        let done = io.run(60).unwrap();
        assert!(!done.acknowledged && done.unexpected.is_empty());
        assert_eq!(io.writes.borrow().len(), 1);
    }

    #[test]
    fn a_side_effect_is_reported() {
        let io = Fake { side_effect: true, ..Fake::new() };
        assert_eq!(io.run(60).unwrap().unexpected, ["Contrast"]);
    }

    #[test]
    fn nothing_is_sent_to_a_monitor_that_changes_is_in_hdr_or_is_out_of_range() {
        let io = Fake { drifts_at: Some(8), ..Fake::new() };
        assert!(matches!(io.run(60), Err(ExperimentalError::Hid(HidError::Timeout { .. }))));
        assert!(io.writes.borrow().is_empty());
        for (io, value) in
            [(Fake::new().with(b"00190", b"001"), 60), (Fake::new().with(b"00120", b"001"), 60), (Fake::new(), 101)]
        {
            assert!(matches!(io.run(value), Err(ExperimentalError::Refused(_))));
            assert!(io.writes.borrow().is_empty());
        }
    }

    #[test]
    fn once_sent_a_failure_is_unverified() {
        let silent = Fake { reads_left: Cell::new(2 * (1 + GUARDS.len())), ..Fake::new() };
        assert!(matches!(silent.run(60), Err(ExperimentalError::Unverified(_))));
        assert_eq!(silent.writes.borrow().len(), 1);
        let broken = Fake { send_fails: true, ..Fake::new() };
        assert!(matches!(broken.run(60), Err(ExperimentalError::Unverified(HidError::NotFound))));
        assert_eq!(broken.writes.borrow().len(), 1);
    }
}
