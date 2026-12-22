//! Read-only probe of an MSI monitor, including models MonControl doesn't support.
//!
//! Sends only the fixed reads in [`moncontrol_protocol::short`]; callers pick them by
//! `CommandType` and can't pass bytes. A probe is read in small batches, each under its own
//! cross-process lock, so another program waits for one batch and not for the whole probe.

use crate::{
    HidError, LOCK_TIMEOUT, MODEL_ANSWER_PREFIX, MODEL_QUERY, Monitor, SHORT_LEN, lock,
    parse_model_response,
};
use moncontrol_protocol::model::{self, UsbId};
use moncontrol_protocol::short::{self, ShortRead, UART_VERSION_QUERY};
use std::time::{Duration, Instant};

/// Most commands in one batch. With a full wait for the lock (3 s) and no answer to anything,
/// not even the model and UART version, a batch takes about 11 s; the daemon allows 12 s.
pub const PROBE_BATCH: usize = 3;

/// GI waits this long before each read (`CMDExecutor.Run`). Whether monitors need it is unknown.
const PAUSE: Duration = Duration::from_millis(100);
/// GI's timeout for one short exchange (`MSILedDll`).
const ANSWER_TIMEOUT: Duration = Duration::from_millis(1500);
/// GI asks up to three times before it takes a refusal as the answer.
const ATTEMPTS: usize = 3;

/// The other USB IDs GI accepts (`MonitorHelper.supportDevList`). They aren't MSI's own, so a
/// device with one is probed only when the user names it.
const OTHER_GI_USB_IDS: &[UsbId] = &[
    UsbId { vid: 0x0416, pid: 0x5020, interface: 0 },
    UsbId { vid: 0x1038, pid: 0x1126, interface: 0 },
];

/// A device that may be an MSI monitor. Listing never opens it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProbeCandidate {
    pub path: String,
    pub product: Option<String>,
    pub vendor_id: u16,
    pub product_id: u16,
    pub interface: i32,
    /// The USB ID is one MonControl looks for. Others need an explicit choice.
    pub msi: bool,
}

/// One command's answer. `raw` has no report ID or padding, and is empty without an answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProbeReply {
    pub id: u16,
    pub raw: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProbeBatch {
    /// The model index the monitor reports, `None` without a well-formed answer.
    pub model_index: Option<u8>,
    pub uart_version: Option<u8>,
    pub replies: Vec<ProbeReply>,
    /// Time spent on `replies` alone.
    pub elapsed: Duration,
}

/// Every connected device whose USB ID GI accepts for a monitor.
pub fn probe_candidates() -> Result<Vec<ProbeCandidate>, HidError> {
    Ok(candidates_in(&hidapi::HidApi::new()?))
}

fn candidates_in(api: &hidapi::HidApi) -> Vec<ProbeCandidate> {
    let mut out = Vec::<ProbeCandidate>::new();
    for d in api.device_list() {
        let id = UsbId { vid: d.vendor_id(), pid: d.product_id(), interface: d.interface_number() };
        let msi = model::by_usb(id.vid, id.pid, id.interface).is_some();
        let path = d.path().to_string_lossy().into_owned();
        if (msi || OTHER_GI_USB_IDS.contains(&id)) && out.iter().all(|c| c.path != path) {
            out.push(ProbeCandidate {
                path,
                product: d.product_string().map(str::to_owned),
                vendor_id: id.vid,
                product_id: id.pid,
                interface: id.interface,
                msi,
            });
        }
    }
    out
}

/// The reads named by `ids`: a non-empty batch from [`short::READS`], or nothing is sent.
fn batch_reads(ids: &[u16]) -> Result<Vec<&'static ShortRead>, HidError> {
    if ids.is_empty() || ids.len() > PROBE_BATCH {
        return Err(HidError::Unsupported);
    }
    ids.iter().map(|&id| short::by_id(id).ok_or(HidError::Unsupported)).collect()
}

/// Probe one batch on the candidate at `path`, whatever model it reports.
pub fn probe(path: &str, ids: &[u16], pause: bool) -> Result<ProbeBatch, HidError> {
    let reads = batch_reads(ids)?;
    let api = hidapi::HidApi::new()?;
    if candidates_in(&api).iter().all(|c| c.path != path) {
        return Err(HidError::NotFound);
    }
    let c_path = std::ffi::CString::new(path).map_err(|_| HidError::NotFound)?;
    let dev = api.open_path(&c_path)?;
    let lock = lock::NamedLock::new()?;
    let _guard = lock.acquire(LOCK_TIMEOUT)?;
    probe_with(&dev, &reads, if pause { PAUSE } else { Duration::ZERO }, ANSWER_TIMEOUT)
}

impl Monitor {
    /// [`probe`] on this already opened monitor.
    pub fn probe(&self, ids: &[u16], pause: bool) -> Result<ProbeBatch, HidError> {
        let reads = batch_reads(ids)?;
        let _guard = self.lock.acquire(LOCK_TIMEOUT)?;
        probe_with(&self.dev, &reads, if pause { PAUSE } else { Duration::ZERO }, ANSWER_TIMEOUT)
    }
}

/// One 64-byte report exchange, so tests can script a monitor.
trait ShortIo {
    fn send(&self, report: &[u8; SHORT_LEN]) -> Result<(), HidError>;
    /// One input report, or an empty one after `timeout`.
    fn receive(&self, timeout: Duration) -> Result<Vec<u8>, HidError>;
}

impl ShortIo for hidapi::HidDevice {
    fn send(&self, report: &[u8; SHORT_LEN]) -> Result<(), HidError> {
        self.write(report)?;
        Ok(())
    }

    fn receive(&self, timeout: Duration) -> Result<Vec<u8>, HidError> {
        let mut rx = [0u8; SHORT_LEN];
        let n = self.read_timeout(&mut rx, timeout.as_millis() as i32)?;
        Ok(rx[..n].to_vec())
    }
}

/// Send `query` and wait for a report `accept` takes. `None` when none arrives in time.
fn ask(
    io: &impl ShortIo,
    query: &[u8; 8],
    timeout: Duration,
    accept: impl Fn(&[u8]) -> bool,
) -> Result<Option<Vec<u8>>, HidError> {
    // A refusal doesn't name its command, so a late one must not be taken for this answer.
    for _ in 0..16 {
        if io.receive(Duration::ZERO)?.is_empty() {
            break;
        }
    }
    let mut tx = [0u8; SHORT_LEN];
    tx[0] = 0x01;
    tx[1..9].copy_from_slice(query);
    io.send(&tx)?;
    let start = Instant::now();
    while let Some(left) = timeout.checked_sub(start.elapsed()).filter(|t| !t.is_zero()) {
        let raw = io.receive(left.clamp(Duration::from_millis(1), Duration::from_millis(200)))?;
        if accept(&raw) {
            return Ok(Some(raw));
        }
    }
    Ok(None)
}

fn probe_with(
    io: &impl ShortIo,
    reads: &[&ShortRead],
    pause: Duration,
    timeout: Duration,
) -> Result<ProbeBatch, HidError> {
    let model_query: &[u8; 8] = MODEL_QUERY.try_into().expect("8-byte query");
    let model_index = ask(io, model_query, timeout, |raw| {
        raw.strip_prefix(&[0x01]).unwrap_or(raw).starts_with(MODEL_ANSWER_PREFIX)
    })?
    .and_then(|raw| parse_model_response(&raw).ok());
    let uart_version = ask(io, UART_VERSION_QUERY, timeout, |raw| {
        short::is_refusal(raw) || short::decode_uart_version(raw).is_some()
    })?
    .and_then(|raw| short::decode_uart_version(&raw));

    let start = Instant::now();
    let mut replies = Vec::with_capacity(reads.len());
    for read in reads {
        let mut raw = Vec::new();
        for _ in 0..ATTEMPTS {
            std::thread::sleep(pause);
            raw = ask(io, read.query, timeout, |raw| read.is_answer(raw) || short::is_refusal(raw))?
                .unwrap_or_default();
            // No answer already took the whole timeout; only a refusal is asked again.
            if !short::is_refusal(&raw) {
                break;
            }
        }
        let body = raw.strip_prefix(&[0x01]).unwrap_or(&raw);
        let len = body.iter().rposition(|&b| b != 0).map_or(0, |i| i + 1);
        replies.push(ProbeReply { id: read.id, raw: body[..len].to_vec() });
    }
    Ok(ProbeBatch { model_index, uart_version, replies, elapsed: start.elapsed() })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::collections::VecDeque;

    const BRIGHTNESS: &[u8] = b"5b00400100\r";
    const REFUSED: &[u8] = b"6b00;30000\r";

    /// A query and its answers, in order.
    type Script = (&'static [u8], VecDeque<&'static [u8]>);

    /// Answers each query from a script and records everything sent.
    #[derive(Default)]
    struct FakeMonitor {
        script: RefCell<Vec<Script>>,
        queue: RefCell<VecDeque<Vec<u8>>>,
        sent: RefCell<Vec<Vec<u8>>>,
    }

    impl FakeMonitor {
        fn on(self, query: &'static [u8], answers: &[&'static [u8]]) -> Self {
            self.script.borrow_mut().push((query, answers.iter().copied().collect()));
            self
        }

        fn supported() -> Self {
            Self::default().on(b"5800140\r", &[b"5b0014000\x9e\r"]).on(b"5800150\r", &[b"5b00150V21\r"])
        }

        fn sends_of(&self, query: &[u8]) -> usize {
            self.sent.borrow().iter().filter(|s| *s == query).count()
        }
    }

    fn report(body: &[u8]) -> Vec<u8> {
        let mut raw = vec![0x01];
        raw.extend(body);
        raw.resize(SHORT_LEN, 0);
        raw
    }

    impl ShortIo for FakeMonitor {
        fn send(&self, tx: &[u8; SHORT_LEN]) -> Result<(), HidError> {
            assert_eq!(tx[0], 0x01);
            assert!(tx[9..].iter().all(|&b| b == 0));
            self.sent.borrow_mut().push(tx[1..9].to_vec());
            if let Some((_, answers)) = self.script.borrow_mut().iter_mut().find(|(q, _)| *q == &tx[1..9])
                && let Some(answer) = answers.pop_front()
            {
                self.queue.borrow_mut().push_back(report(answer));
            }
            Ok(())
        }

        fn receive(&self, timeout: Duration) -> Result<Vec<u8>, HidError> {
            let next = self.queue.borrow_mut().pop_front();
            if next.is_none() {
                std::thread::sleep(timeout);
            }
            Ok(next.unwrap_or_default())
        }
    }

    fn run(io: &FakeMonitor, ids: &[u16]) -> ProbeBatch {
        probe_with(io, &batch_reads(ids).unwrap(), Duration::ZERO, Duration::from_millis(15)).unwrap()
    }

    #[test]
    fn an_unsupported_model_is_read_and_only_reads_are_sent() {
        let io = FakeMonitor::supported()
            .on(b"5800400\r", &[BRIGHTNESS])
            .on(b"5800434\r", &[b"5b00434\x90\x91\x94\r"]);
        let batch = run(&io, &[16, 40]);
        assert_eq!(batch.model_index, Some(110), "MPG 271QRX QD-OLED, which has no ModelId");
        assert_eq!(batch.uart_version, Some(21));
        assert_eq!(batch.replies, [
            ProbeReply { id: 16, raw: BRIGHTNESS.to_vec() },
            ProbeReply { id: 40, raw: b"5b00434\x90\x91\x94\r".to_vec() },
        ]);
        assert!(io.sent.borrow().iter().all(|q| q.starts_with(b"58")), "{:?}", io.sent);
    }

    #[test]
    fn a_late_refusal_is_not_taken_for_the_next_answer() {
        let io = FakeMonitor::default().on(b"5800400\r", &[BRIGHTNESS]);
        io.queue.borrow_mut().push_back(report(REFUSED));
        let read = short::by_id(16).unwrap();
        let answer = ask(&io, read.query, Duration::from_millis(15), |raw| {
            read.is_answer(raw) || short::is_refusal(raw)
        });
        assert_eq!(answer.unwrap(), Some(report(BRIGHTNESS)));
    }

    #[test]
    fn another_commands_answer_is_skipped() {
        let io = FakeMonitor::supported().on(b"5800400\r", &[b"5b00410070\r"]);
        assert_eq!(run(&io, &[16]).replies[0].raw, b"");
    }

    #[test]
    fn a_refusal_is_asked_again_and_silence_is_not() {
        let io = FakeMonitor::supported()
            .on(b"5800400\r", &[REFUSED, BRIGHTNESS])
            .on(b"5800220\r", &[REFUSED, REFUSED, REFUSED, REFUSED]);
        let batch = run(&io, &[16, 3, 17]);
        assert_eq!(batch.replies[0].raw, BRIGHTNESS);
        assert_eq!(batch.replies[1].raw, REFUSED);
        assert_eq!(batch.replies[2].raw, b"");
        assert_eq!((io.sends_of(b"5800400\r"), io.sends_of(b"5800220\r"), io.sends_of(b"5800410\r")), (2, 3, 1));
    }

    #[test]
    fn a_monitor_that_does_not_identify_itself_is_still_read() {
        let io = FakeMonitor::default().on(b"5800140\r", &[b"5b0014099\x9e\r"]).on(b"5800400\r", &[BRIGHTNESS]);
        let batch = run(&io, &[16]);
        assert_eq!((batch.model_index, batch.uart_version), (None, None));
        assert_eq!(batch.replies[0].raw, BRIGHTNESS);
    }

    #[test]
    fn only_a_small_batch_from_the_read_list_is_accepted() {
        for ids in [&[][..], &[16; PROBE_BATCH + 1], &[16, 28], &[51], &[9999]] {
            assert!(matches!(batch_reads(ids), Err(HidError::Unsupported)), "{ids:?}");
        }
        assert_eq!(batch_reads(&[16; PROBE_BATCH]).unwrap().len(), PROBE_BATCH);
    }
}
