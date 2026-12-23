//! HID transport for supported MSI monitors (the USB IDs in the model registry).
//!
//! Devices are discovered through the protocol crate's model registry
//! ([`moncontrol_protocol::model::by_usb`]). Two exchanges are used, both the Gaming
//! Intelligence channels verified on the MPG 322UR QD-OLED X24:
//! * Feature report 0x11, 257 bytes: combined values/status reads and the combined write.
//! * Output/Input report 0x01, 64 bytes: standard single commands (model read, HDR read,
//!   Panel Protect manual trigger, Panel Protect reminder poll and reply).
//!
//! The USB identity only says the device speaks MSI's protocol: Gaming Intelligence accepts the
//! same few USB IDs for every model. [`Monitor::open`] therefore reads the model index the
//! device reports and refuses a monitor whose index is not registered for that USB identity.
//!
//! [`probe()`] is the exception: it reads any monitor with a GI USB ID, for a support report.
//! It can send only the fixed reads in [`moncontrol_protocol::short`].
//!
//! Every exchange (or scoped [`Monitor::transaction`]) holds a cross-process lock:
//! * Windows: `Local\MonControl_HID` followed by the vendor DLL mutex `USB_HID`.
//! * Unix (macOS / Linux): an owner-private per-user lock file (`hid.lock`) paired with an
//!   in-process mutex in a stable per-user runtime directory ([`default_runtime_dir`]).

use moncontrol_protocol::model::{self, ModelId};
// The combined-report framing (queries, headers, length, report ID) is shared by every
// registered model; report validation is per model (`ModelId::check_*`).
use moncontrol_protocol::Plan;
use moncontrol_protocol::models::mpg322ur_x24::codec::{
    PAYLOAD_LEN, REPORT_ID, STATUS_HEADER, STATUS_QUERY, VALUES_HEADER, VALUES_QUERY,
};
use moncontrol_protocol::reminder::{
    ReminderEvent, ReminderPoll, ReminderReply, ReminderReplyError,
};
use std::time::{Duration, Instant};

mod probe;
pub use probe::{
    PROBE_BATCH, ProbeBatch, ProbeCandidate, ProbeReply, probe, probe_candidates,
};
mod experimental;
pub use experimental::{ExperimentalError, ExperimentalWrite};
mod probe_report;
pub use probe_report::{ProbeAnswer, ProbeReport, ProbeRow};

#[cfg(unix)]
pub use lock::{default_runtime_dir, resolve_runtime_dir};

const FEATURE_LEN: usize = 1 + PAYLOAD_LEN;
const SHORT_LEN: usize = 64;
const LOCK_TIMEOUT: Duration = Duration::from_secs(3);

/// One combined report body (without the report ID).
pub type Report = [u8; PAYLOAD_LEN];

/// Standard HDR read, CommandType 83 (`5800190\r`); answer `5b00190XXX\r`.
const HDR_QUERY: &[u8] = b"5800190\r";
const HDR_ANSWER_PREFIX: &[u8] = b"5b00190";

/// Standard model read, CommandType 53 (`5800140\r`); answer `5b00140` + `00` + value byte +
/// `\r`. Gaming Intelligence (`Nuvoton.GetReturnValue`, case 53) decodes the model index as the
/// value byte minus `0x30`; the MPG322UR X24 answers `0xBE` (142).
const MODEL_QUERY: &[u8] = b"5800140\r";
const MODEL_ANSWER_PREFIX: &[u8] = b"5b00140";

/// `CommandProtocol.SetPanelProtectShortTime` (research/panel-protect-followup-2026-11-09.md).
const PANEL_PROTECT_SHORT: &[u8] = b"5b00;10001\r";

#[derive(Debug)]
pub enum HidError {
    NotFound,
    Hid(hidapi::HidError),
    /// No matching response within the deadline.
    Timeout {
        what: &'static str,
    },
    BadResponse {
        what: &'static str,
        raw: Vec<u8>,
    },
    /// Another process (normally Gaming Intelligence or another MonControl instance) holds the device lock.
    Busy,
    /// A plan computed for one model was handed to a monitor of another model.
    ModelMismatch,
    /// The connected model does not support the requested operation.
    Unsupported,
    /// The monitor reports a Gaming Intelligence model index that is not registered for its
    /// USB identity, so it is not opened (no reads, no writes).
    UnknownModel {
        index: u8,
    },
    /// The write was sent, but post-write read-back verification failed.
    PostWriteRead(Box<HidError>),
    /// The requested Panel Protect reminder reply is not valid for this model or event.
    InvalidReminderReply(ReminderReplyError),
}

impl std::fmt::Display for HidError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            HidError::NotFound => write!(f, "no supported MSI monitor found"),
            HidError::Hid(e) => write!(f, "HID error: {e}"),
            HidError::Timeout { what } => write!(f, "timed out waiting for {what}"),
            HidError::BadResponse { what, raw } => {
                write!(
                    f,
                    "unexpected {what} response: {:02X?}",
                    &raw[..raw.len().min(16)]
                )
            }
            HidError::Busy => write!(
                f,
                "device is in use by another program (close MSI Gaming Intelligence)"
            ),
            HidError::ModelMismatch => write!(f, "plan was made for another monitor model"),
            HidError::Unsupported => write!(f, "this monitor model does not support the operation"),
            HidError::UnknownModel { index } => {
                write!(
                    f,
                    "the connected MSI monitor reports model index {index}, which MonControl does not support yet"
                )
            }
            HidError::PostWriteRead(e) => {
                write!(f, "write was sent, but post-write read-back failed: {e}")
            }
            HidError::InvalidReminderReply(e) => {
                write!(f, "invalid panel protect reminder reply: {e}")
            }
        }
    }
}
impl std::error::Error for HidError {}
impl From<hidapi::HidError> for HidError {
    fn from(e: hidapi::HidError) -> Self {
        HidError::Hid(e)
    }
}

#[derive(Debug, Clone)]
pub struct DeviceInfo {
    pub path: String,
    pub serial: Option<String>,
    pub product: Option<String>,
    /// USB candidate until this process successfully opens the device.
    pub model: ModelId,
}

fn supported(api: &hidapi::HidApi) -> impl Iterator<Item = (&hidapi::DeviceInfo, DeviceInfo)> {
    api.device_list().filter_map(|d| {
        let m = model::by_usb(d.vendor_id(), d.product_id(), d.interface_number())?;
        let info = DeviceInfo {
            path: d.path().to_string_lossy().into_owned(),
            serial: d.serial_number().map(str::to_owned),
            product: d.product_string().map(str::to_owned),
            model: m.id,
        };
        Some((d, info))
    })
}

struct LearnedModel {
    usb: (u16, u16),
    serial: Option<String>,
    model: ModelId,
}

#[derive(Default)]
struct ModelCache(std::collections::BTreeMap<String, LearnedModel>);

static MODELS: std::sync::Mutex<ModelCache> =
    std::sync::Mutex::new(ModelCache(std::collections::BTreeMap::new()));

impl ModelCache {
    fn remember(&mut self, usb: (u16, u16), info: &DeviceInfo) {
        self.0.insert(info.path.clone(), LearnedModel {
            usb,
            serial: info.serial.clone(),
            model: info.model,
        });
    }

    fn listed(&mut self, devices: impl Iterator<Item = ((u16, u16), DeviceInfo)>) -> Vec<DeviceInfo> {
        let mut out = Vec::<DeviceInfo>::new();
        for (usb, mut info) in devices {
            if out.iter().any(|d| d.path == info.path) {
                continue;
            }
            if let Some(entry) = self.0.get(&info.path) {
                if entry.usb == usb && entry.serial == info.serial {
                    info.model = entry.model;
                } else {
                    self.0.remove(&info.path);
                }
            }
            out.push(info);
        }
        self.0.retain(|path, _| out.iter().any(|d| d.path == *path));
        out
    }
}

/// Every connected monitor whose USB identity is registered in the model registry.
/// macOS lists one entry per top-level HID usage of the same interface; those share a path
/// and are reported once. Enumeration never opens devices. The model is a USB candidate
/// until a successful [`Monitor::open`] in this process identifies the monitor.
pub fn list() -> Result<Vec<DeviceInfo>, HidError> {
    let api = hidapi::HidApi::new()?;
    let devices = supported(&api).map(|(d, info)| ((d.vendor_id(), d.product_id()), info));
    Ok(MODELS.lock().unwrap_or_else(|e| e.into_inner()).listed(devices))
}

/// Result of [`Monitor::apply`] / [`MonitorTx::apply`]: the stable post-write reports and the
/// offsets that did not verify (empty = verified).
#[derive(Debug)]
pub struct Applied {
    pub values: Vec<u8>,
    pub status: Vec<u8>,
    pub mismatched: Vec<usize>,
}

/// Result of [`Monitor::send_reminder_reply`] / [`MonitorTx::send_reminder_reply`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReminderReplyOutcome {
    /// True if a valid model ACK frame (e.g. `5600+\r`) was received within the deadline.
    pub accepted: bool,
    /// Raw input report bytes of the ACK, or the last non-empty input report received
    /// before the deadline if no ACK arrived.
    pub raw: Option<Vec<u8>>,
}

/// Outcome of sending a combined write report and waiting for its ACK.
///
/// Only returned when `send_feature_report` succeeded; a `send_feature_report` failure
/// returns `Err(HidError)` directly because nothing reached the device.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WriteAck {
    Acked,
    TimedOut,
}

/// Strictly parse a raw short HID report as an HDR response (`5b00190<digits>\r\0*`).
///
/// Performs a single optional leading-`0x01` report ID normalization, requires the exact
/// `5b00190` prefix, a `b'\r'` terminator, the evidenced digits `000` (off) or `001` (on)
/// between prefix and `\r`, and requires every byte after `\r` to be `0x00`.
pub(crate) fn parse_hdr_response(raw: &[u8]) -> Result<bool, HidError> {
    let body = raw.strip_prefix(&[0x01]).unwrap_or(raw);
    let bad = || HidError::BadResponse {
        what: "HDR",
        raw: raw.to_vec(),
    };
    let Some(rest) = body.strip_prefix(HDR_ANSWER_PREFIX) else {
        return Err(bad());
    };
    let Some(cr_pos) = rest.iter().position(|&b| b == b'\r') else {
        return Err(bad());
    };
    let digits = &rest[..cr_pos];
    let trailing = &rest[cr_pos + 1..];
    if digits.is_empty()
        || !digits.iter().all(u8::is_ascii_digit)
        || !trailing.iter().all(|&b| b == 0)
    {
        return Err(bad());
    }
    match digits {
        b"000" => Ok(false),
        b"001" => Ok(true),
        _ => Err(bad()),
    }
}

/// Strictly parse a raw short HID report as a model response (`5b00140` `00` value `\r` `\0*`).
///
/// Performs a single optional leading-`0x01` report ID normalization, requires the exact
/// `5b00140` prefix, the evidenced high digits `00`, one value byte of at least `0x30`, a
/// `b'\r'` terminator and only `0x00` after it. Returns the value byte minus `0x30`.
pub(crate) fn parse_model_response(raw: &[u8]) -> Result<u8, HidError> {
    let body = raw.strip_prefix(&[0x01]).unwrap_or(raw);
    let bad = || HidError::BadResponse {
        what: "model",
        raw: raw.to_vec(),
    };
    let rest = body.strip_prefix(MODEL_ANSWER_PREFIX).ok_or_else(bad)?;
    match rest {
        [b'0', b'0', value @ 0x30..=0xFF, b'\r', trailing @ ..]
            if trailing.iter().all(|&b| b == 0) =>
        {
            Ok(value - 0x30)
        }
        _ => Err(bad()),
    }
}

/// The registered model a device with this USB identity is, given the model index it reports.
fn model_for(vid: u16, pid: u16, interface: i32, index: u8) -> Result<ModelId, HidError> {
    model::by_gi_index(i64::from(index))
        .filter(|m| m.matches_usb(vid, pid, interface))
        .map(|m| m.id)
        .ok_or(HidError::UnknownModel { index })
}

const POST_WRITE_SETTLE: Duration = Duration::from_millis(500);
/// Waits before each post-write read retry. With the settle and each failed read's 2 s timeout
/// the last read starts about 13 s after the write (the blank lasts 6-10 s), and the whole apply
/// stays under the IPC client's 20 s reply timeout.
const POST_WRITE_RETRIES: &[Duration] = &[
    Duration::from_secs(1),
    Duration::from_secs(2),
    Duration::from_secs(4),
];

/// Core apply-and-verify state machine shared by [`Monitor::apply_locked`] and unit tests.
///
/// Guarantees:
/// * Pre-send validation (`ModelMismatch`) and `send_feature_report` errors return `Err`
///   directly without entering post-write read-back.
/// * Once `send_feature_report` succeeds — even if the write ACK times out — we ALWAYS
///   wait, attempt a stable read-back (mapping read failure to [`HidError::PostWriteRead`]),
///   and run [`ModelId::verify`]. Never resends automatically.
/// * A read-back that times out or is malformed is retried after each [`POST_WRITE_RETRIES`]
///   wait: a scaler re-sync (Screen Size 24.5″/27″, 2026-12-04) keeps the monitor from
///   answering for several seconds after it accepted the write.
fn apply_plan_with<W, R, S>(
    model: ModelId,
    plan: &Plan,
    mut write_and_wait_ack: W,
    mut read_stable: R,
    mut wait_settle: S,
) -> Result<Applied, HidError>
where
    W: FnMut(&[u8]) -> Result<WriteAck, HidError>,
    R: FnMut() -> Result<(Report, Report), HidError>,
    S: FnMut(Duration),
{
    if matches!(model, ModelId::Short(_)) { return Err(HidError::Unsupported); }
    if plan.model != model {
        return Err(HidError::ModelMismatch);
    }
    if plan.wire_changes.is_empty() {
        let (values, status) = read_stable()?;
        return Ok(Applied {
            values: values.to_vec(),
            status: status.to_vec(),
            mismatched: Vec::new(),
        });
    }
    // Any Err here happened BEFORE or DURING `send_feature_report`; nothing was applied.
    // Both `WriteAck::Acked` and `WriteAck::TimedOut` mean `send_feature_report` succeeded
    // and MUST proceed to settle + stable read-back + verify without resending.
    let _ack = write_and_wait_ack(&plan.payload)?;
    wait_settle(POST_WRITE_SETTLE);
    let mut read = read_stable();
    for &wait in POST_WRITE_RETRIES {
        if !matches!(
            read,
            Err(HidError::Timeout { .. } | HidError::BadResponse { .. })
        ) {
            break;
        }
        wait_settle(wait);
        read = read_stable();
    }
    let (values, status) = read.map_err(|e| HidError::PostWriteRead(Box::new(e)))?;
    let mismatched = model.verify(plan, &values);
    Ok(Applied {
        values: values.to_vec(),
        status: status.to_vec(),
        mismatched,
    })
}

/// Read raw short reports until `deadline` looking for a structurally valid reminder reply
/// (`decode_reminder` != `None | Some(ReminderPoll::Malformed)`).
///
/// Skips empty reads and unrelated short reports queued ahead of the reminder response,
/// falling back to the last non-empty report if no matching reminder frame arrives before
/// `deadline`, or `HidError::Timeout` if only empty reads occurred.
fn poll_reminder_with<F>(
    model: ModelId,
    deadline: Duration,
    mut read_raw: F,
) -> Result<Vec<u8>, HidError>
where
    F: FnMut(i32) -> Result<Vec<u8>, HidError>,
{
    let start = Instant::now();
    let mut last_non_empty: Option<Vec<u8>> = None;
    while start.elapsed() < deadline {
        let remaining_ms = deadline
            .saturating_sub(start.elapsed())
            .as_millis()
            .min(200) as i32;
        let raw = read_raw(remaining_ms.max(1))?;
        if raw.is_empty() {
            continue;
        }
        if !matches!(
            model.decode_reminder(&raw),
            None | Some(ReminderPoll::Malformed)
        ) {
            return Ok(raw);
        }
        last_non_empty = Some(raw);
    }
    if let Some(raw) = last_non_empty {
        return Ok(raw);
    }
    Err(HidError::Timeout {
        what: "panel reminder",
    })
}

/// Scoped handle to a [`Monitor`] while the cross-process HID lock is held.
///
/// Created exclusively by [`Monitor::transaction`]. Every method executes directly on the
/// underlying opened HID handle under the already-acquired lock guard so
/// `read_stable -> read_hdr -> plan -> apply -> verify` runs atomically without reopening
/// the device or releasing the cross-process lock in between.
pub struct MonitorTx<'a> {
    monitor: &'a Monitor,
    _guard: lock::Guard<'a>,
}

impl MonitorTx<'_> {
    pub fn info(&self) -> &DeviceInfo {
        &self.monitor.info
    }

    pub fn model(&self) -> ModelId {
        self.monitor.model
    }

    pub fn read_values(&self) -> Result<Report, HidError> {
        self.monitor.read_values_locked()
    }

    pub fn read_status(&self) -> Result<Report, HidError> {
        self.monitor.read_status_locked()
    }

    pub fn read_stable(&self) -> Result<(Report, Report), HidError> {
        self.monitor.read_stable_locked()
    }

    pub fn read_hdr(&self) -> Result<bool, HidError> {
        self.monitor.read_hdr_locked()
    }

    pub fn write_values(&self, payload: &[u8]) -> Result<(), HidError> {
        self.monitor.write_values_locked(payload)
    }

    pub fn apply(&self, plan: &Plan) -> Result<Applied, HidError> {
        self.monitor.apply_locked(plan)
    }

    pub fn panel_protect_short(&self) -> Result<Option<Vec<u8>>, HidError> {
        self.monitor.panel_protect_short_locked()
    }

    pub fn poll_reminder(&self) -> Result<Vec<u8>, HidError> {
        self.monitor.poll_reminder_locked()
    }

    pub fn send_reminder_reply(
        &self,
        event: ReminderEvent,
        reply: ReminderReply,
    ) -> Result<ReminderReplyOutcome, HidError> {
        self.monitor.send_reminder_reply_locked(event, reply)
    }
}

pub struct Monitor {
    dev: hidapi::HidDevice,
    lock: lock::NamedLock,
    pub info: DeviceInfo,
    pub model: ModelId,
}

impl Monitor {
    /// Open the first supported monitor, or the one whose HID path equals `path`.
    ///
    /// Reads the model index the device reports and refuses ([`HidError::UnknownModel`]) a
    /// monitor whose index is not registered for its USB identity.
    pub fn open(path: Option<&str>) -> Result<Monitor, HidError> {
        let api = hidapi::HidApi::new()?;
        let (d, info) = supported(&api)
            .find(|(_, info)| path.is_none_or(|p| info.path == p))
            .ok_or(HidError::NotFound)?;
        let dev = d.open_device(&api)?;
        let model = info.model;
        let mut monitor = Monitor {
            dev,
            lock: lock::NamedLock::new()?,
            info,
            model,
        };
        let index = {
            let _guard = monitor.lock.acquire(LOCK_TIMEOUT)?;
            monitor.read_model_index_locked()?
        };
        let model = model_for(d.vendor_id(), d.product_id(), d.interface_number(), index)?;
        monitor.model = model;
        monitor.info.model = model;
        MODELS.lock().unwrap_or_else(|e| e.into_inner())
            .remember((d.vendor_id(), d.product_id()), &monitor.info);
        Ok(monitor)
    }

    /// Execute `f` while holding a single cross-process HID lock guard on this opened device.
    ///
    /// Callers must never hold a transaction across user prompts. Acquire it only for an
    /// atomic `read_stable -> read_hdr -> plan -> apply -> verify` sequence.
    pub fn transaction<R>(
        &self,
        f: impl FnOnce(&MonitorTx<'_>) -> Result<R, HidError>,
    ) -> Result<R, HidError> {
        let guard = self.lock.acquire(LOCK_TIMEOUT)?;
        let tx = MonitorTx {
            monitor: self,
            _guard: guard,
        };
        f(&tx)
    }

    /// One Feature exchange: SetFeature(request), then GetFeature until a response whose
    /// header is `expect` arrives (the device may first return a stale report).
    /// Caller must hold `self.lock`.
    fn feature_exchange_locked(
        &self,
        request: &Report,
        expect: &[u8; 6],
        deadline: Duration,
        what: &'static str,
    ) -> Result<Report, HidError> {
        if matches!(self.model, ModelId::Short(_)) { return Err(HidError::Unsupported); }
        let mut tx = [0u8; FEATURE_LEN];
        tx[0] = REPORT_ID;
        tx[1..].copy_from_slice(request);
        self.dev.send_feature_report(&tx)?;
        let start = Instant::now();
        loop {
            let mut rx = [0u8; FEATURE_LEN];
            rx[0] = REPORT_ID;
            // A failed read (Windows ERROR_GEN_FAILURE = 31) is transient while the scaler works.
            if let Ok(n) = self.dev.get_feature_report(&mut rx)
                && n >= FEATURE_LEN
                && rx[0] == REPORT_ID
                && &rx[1..7] == expect
            {
                return Ok(rx[1..].try_into().expect("256"));
            }
            if start.elapsed() > deadline {
                return Err(HidError::Timeout { what });
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn query(q: &[u8; 8]) -> Report {
        let mut p = [0u8; PAYLOAD_LEN];
        p[..8].copy_from_slice(q);
        p
    }

    fn read_values_locked(&self) -> Result<Report, HidError> {
        let p = self.feature_exchange_locked(
            &Self::query(VALUES_QUERY),
            VALUES_HEADER,
            Duration::from_secs(2),
            "values report",
        )?;
        self.model
            .check_values_report(&p)
            .map_err(|_| HidError::BadResponse {
                what: "values",
                raw: p.to_vec(),
            })?;
        Ok(p)
    }

    fn read_status_locked(&self) -> Result<Report, HidError> {
        let p = self.feature_exchange_locked(
            &Self::query(STATUS_QUERY),
            STATUS_HEADER,
            Duration::from_secs(2),
            "status report",
        )?;
        self.model
            .check_status_report(&p)
            .map_err(|_| HidError::BadResponse {
                what: "status",
                raw: p.to_vec(),
            })?;
        Ok(p)
    }

    fn read_stable_locked(&self) -> Result<(Report, Report), HidError> {
        for _ in 0..3 {
            let a = (self.read_values_locked()?, self.read_status_locked()?);
            let b = (self.read_values_locked()?, self.read_status_locked()?);
            if a == b {
                return Ok(a);
            }
            std::thread::sleep(Duration::from_millis(300));
        }
        Err(HidError::Timeout {
            what: "a stable snapshot",
        })
    }

    /// Send one 64-byte output report (ID 0x01) carrying an ASCII command.
    fn send_short(&self, cmd: &[u8]) -> Result<(), HidError> {
        debug_assert!(cmd.len() < SHORT_LEN);
        let mut tx = [0u8; SHORT_LEN];
        tx[0] = 0x01;
        tx[1..1 + cmd.len()].copy_from_slice(cmd);
        self.dev.write(&tx)?;
        Ok(())
    }

    /// One raw input report within `timeout_ms`, WITHOUT stripping a leading report ID.
    ///
    /// Protocol decoders perform the single optional leading-`0x01` normalization so
    /// malformed double-ID frames (`[0x01, 0x01, ...]`) are never silently accepted.
    fn read_short_raw(&self, timeout_ms: i32) -> Result<Vec<u8>, HidError> {
        let mut rx = [0u8; SHORT_LEN];
        let n = self.dev.read_timeout(&mut rx, timeout_ms)?;
        Ok(rx[..n].to_vec())
    }

    fn read_model_index_locked(&self) -> Result<u8, HidError> {
        self.send_short(MODEL_QUERY)?;
        let start = Instant::now();
        let deadline = Duration::from_millis(1500);
        while start.elapsed() < deadline {
            let remaining_ms = deadline
                .saturating_sub(start.elapsed())
                .as_millis()
                .min(200) as i32;
            let raw = self.read_short_raw(remaining_ms.max(1))?;
            let body = raw.strip_prefix(&[0x01]).unwrap_or(&raw);
            if body.starts_with(MODEL_ANSWER_PREFIX) {
                return parse_model_response(&raw);
            }
        }
        Err(HidError::Timeout {
            what: "model index",
        })
    }

    fn read_hdr_locked(&self) -> Result<bool, HidError> {
        if matches!(self.model, ModelId::Short(_)) { return Err(HidError::Unsupported); }
        self.send_short(HDR_QUERY)?;
        let start = Instant::now();
        let deadline = Duration::from_millis(1500);
        while start.elapsed() < deadline {
            let remaining_ms = deadline
                .saturating_sub(start.elapsed())
                .as_millis()
                .min(200) as i32;
            let raw = self.read_short_raw(remaining_ms.max(1))?;
            if raw.is_empty() {
                continue;
            }
            let body = raw.strip_prefix(&[0x01]).unwrap_or(&raw);
            if body.starts_with(HDR_ANSWER_PREFIX) {
                return parse_hdr_response(&raw);
            }
        }
        Err(HidError::Timeout { what: "HDR status" })
    }

    fn write_values_inner_locked(&self, payload: &[u8]) -> Result<WriteAck, HidError> {
        if self.model.check_write_payload(payload).is_err() {
            return Err(HidError::BadResponse {
                what: "outgoing payload",
                raw: payload.to_vec(),
            });
        }
        if matches!(self.model, ModelId::Short(_)) { return Err(HidError::Unsupported); }
        let mut tx = [0u8; FEATURE_LEN];
        tx[0] = REPORT_ID;
        tx[1..].copy_from_slice(payload);
        // If `send_feature_report` fails, nothing was transmitted.
        self.dev.send_feature_report(&tx)?;
        let start = Instant::now();
        loop {
            let mut rx = [0u8; FEATURE_LEN];
            rx[0] = REPORT_ID;
            if let Ok(n) = self.dev.get_feature_report(&mut rx)
                && n >= 7
                && rx[0] == REPORT_ID
                && rx[1..].starts_with(b"5600+\r")
            {
                return Ok(WriteAck::Acked);
            }
            if start.elapsed() > Duration::from_secs(2) {
                return Ok(WriteAck::TimedOut);
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn write_values_locked(&self, payload: &[u8]) -> Result<(), HidError> {
        match self.write_values_inner_locked(payload)? {
            WriteAck::Acked => Ok(()),
            WriteAck::TimedOut => Err(HidError::Timeout {
                what: "write acknowledgement",
            }),
        }
    }

    fn apply_locked(&self, plan: &Plan) -> Result<Applied, HidError> {
        apply_plan_with(
            self.model,
            plan,
            |payload| self.write_values_inner_locked(payload),
            || self.read_stable_locked(),
            std::thread::sleep,
        )
    }

    fn panel_protect_short_locked(&self) -> Result<Option<Vec<u8>>, HidError> {
        if !self.model.info().panel_protect {
            return Err(HidError::Unsupported);
        }
        self.send_short(PANEL_PROTECT_SHORT)?;
        let start = Instant::now();
        let deadline = Duration::from_millis(1500);
        while start.elapsed() < deadline {
            let remaining_ms = deadline
                .saturating_sub(start.elapsed())
                .as_millis()
                .min(200) as i32;
            let raw = self.read_short_raw(remaining_ms.max(1))?;
            if !raw.is_empty() {
                return Ok(Some(raw));
            }
        }
        Ok(None)
    }

    fn poll_reminder_locked(&self) -> Result<Vec<u8>, HidError> {
        let cmd = self
            .model
            .reminder_poll_command()
            .ok_or(HidError::Unsupported)?;
        self.send_short(cmd)?;
        poll_reminder_with(self.model, Duration::from_millis(1500), |ms| {
            self.read_short_raw(ms)
        })
    }

    fn send_reminder_reply_locked(
        &self,
        event: ReminderEvent,
        reply: ReminderReply,
    ) -> Result<ReminderReplyOutcome, HidError> {
        let cmd = self
            .model
            .encode_reminder_reply(event, reply)
            .map_err(|e| match e {
                ReminderReplyError::UnsupportedModel { .. } => HidError::Unsupported,
                other @ ReminderReplyError::DisallowedReply { .. } => {
                    HidError::InvalidReminderReply(other)
                }
            })?;
        self.send_short(cmd)?;
        let start = Instant::now();
        let deadline = Duration::from_millis(1500);
        let mut last_non_empty: Option<Vec<u8>> = None;
        while start.elapsed() < deadline {
            let remaining_ms = deadline
                .saturating_sub(start.elapsed())
                .as_millis()
                .min(200) as i32;
            let raw = self.read_short_raw(remaining_ms.max(1))?;
            if raw.is_empty() {
                continue;
            }
            if self.model.is_reminder_ack(&raw) {
                return Ok(ReminderReplyOutcome {
                    accepted: true,
                    raw: Some(raw),
                });
            }
            last_non_empty = Some(raw);
        }
        Ok(ReminderReplyOutcome {
            accepted: false,
            raw: last_non_empty,
        })
    }

    /// `5800<00`: current values. Validated (header + CR).
    /// GI combined-report channel; verified on the MPG322UR X24.
    pub fn read_values(&self) -> Result<Report, HidError> {
        self.transaction(|tx| tx.read_values())
    }

    /// `5800<10`: availability/status. Validated (header + CR).
    /// GI combined-report channel; verified on the MPG322UR X24.
    pub fn read_status(&self) -> Result<Report, HidError> {
        self.transaction(|tx| tx.read_status())
    }

    /// Read both reports twice and require identical results, so a write is never planned
    /// from a stale or half-updated snapshot. GI combined-report channel; verified on the MPG322UR X24.
    pub fn read_stable(&self) -> Result<(Report, Report), HidError> {
        self.transaction(|tx| tx.read_stable())
    }

    /// Standard 64-byte HDR read (CommandType 83). Returns true when HDR is active.
    /// GI single-command channel; verified on the MPG322UR X24.
    pub fn read_hdr(&self) -> Result<bool, HidError> {
        self.transaction(|tx| tx.read_hdr())
    }

    /// Send a combined write payload produced by a planner of this crate's protocol model.
    ///
    /// Mirrors `MSILedDll._LongCMD` + `Nuvoton.LongCMD`: SetFeature, then GetFeature for up to
    /// 2 s; the app treats `5600+\r` as accepted. On no ACK the app sleeps 2 s and resends once;
    /// we never resend automatically — the caller re-reads and verifies instead.
    /// GI combined-report channel; verified on the MPG322UR X24.
    pub fn write_values(&self, payload: &[u8]) -> Result<(), HidError> {
        if self.model.check_write_payload(payload).is_err() {
            return Err(HidError::BadResponse {
                what: "outgoing payload",
                raw: payload.to_vec(),
            });
        }
        self.transaction(|tx| tx.write_values(payload))
    }

    /// Send a plan made for this monitor's model, wait for the scaler, re-read stably and verify.
    pub fn apply(&self, plan: &Plan) -> Result<Applied, HidError> {
        if plan.model != self.model {
            return Err(HidError::ModelMismatch);
        }
        self.transaction(|tx| tx.apply(plan))
    }

    /// Start the short Panel Protect maintenance. Refused unless the model declares `panel_protect`.
    /// Returns the first input report seen within 1500 ms, if any; the ACK format is unverified.
    /// Never resends.
    pub fn panel_protect_short(&self) -> Result<Option<Vec<u8>>, HidError> {
        if !self.model.info().panel_protect {
            return Err(HidError::Unsupported);
        }
        self.transaction(|tx| tx.panel_protect_short())
    }

    /// Poll the monitor for a pending Panel Protect reminder (`6800;30\r` on X24).
    ///
    /// Returns the raw input report bytes (WITHOUT pre-stripping report ID `0x01`) for
    /// [`ModelId::decode_reminder`] to classify. Skips empty reads and unrelated short
    /// reports queued ahead of the reminder response up to 1500 ms. On X24, nonzero reminder
    /// events are consume-on-read, so callers must only poll when reminder handling is enabled.
    pub fn poll_reminder(&self) -> Result<Vec<u8>, HidError> {
        if self.model.reminder_poll_command().is_none() {
            return Err(HidError::Unsupported);
        }
        self.transaction(|tx| tx.poll_reminder())
    }

    /// Send an explicit Panel Protect reminder reply (`5b00;3000[012]\r` on X24).
    ///
    /// Validates the command via [`ModelId::encode_reminder_reply`], acquires the cross-process
    /// HID lock, sends the 64-byte `0x01` output report **once** (never resends), and reads for
    /// up to 1500 ms waiting for a model-valid ACK ([`ModelId::is_reminder_ack`]).
    pub fn send_reminder_reply(
        &self,
        event: ReminderEvent,
        reply: ReminderReply,
    ) -> Result<ReminderReplyOutcome, HidError> {
        let _ = self
            .model
            .encode_reminder_reply(event, reply)
            .map_err(|e| match e {
                ReminderReplyError::UnsupportedModel { .. } => HidError::Unsupported,
                other @ ReminderReplyError::DisallowedReply { .. } => {
                    HidError::InvalidReminderReply(other)
                }
            })?;
        self.transaction(|tx| tx.send_reminder_reply(event, reply))
    }
}

mod lock {
    //! Cross-process HID lock serialization.
    //!
    //! * Windows: acquires `Local\MonControl_HID` first, then the vendor DLL mutex `USB_HID`,
    //!   and releases in reverse order so both MonControl-to-MonControl and MonControl-to-GI
    //!   exchanges are serialized without deadlocks.
    //! * Unix (macOS / Linux): combines an in-process mutex (keyed by canonical lock path) with
    //!   an owner-private per-user file lock (`File::try_lock`) in a bounded retry loop.
    use super::HidError;
    #[cfg(not(unix))]
    use std::time::Duration;

    #[cfg(windows)]
    pub struct NamedLock {
        moncontrol: windows_sys::Win32::Foundation::HANDLE,
        vendor: windows_sys::Win32::Foundation::HANDLE,
    }

    #[cfg(windows)]
    unsafe impl Send for NamedLock {}
    #[cfg(windows)]
    unsafe impl Sync for NamedLock {}

    #[cfg(windows)]
    impl NamedLock {
        fn create_mutex(name: &str) -> Result<windows_sys::Win32::Foundation::HANDLE, HidError> {
            use windows_sys::Win32::System::Threading::CreateMutexW;
            let wide: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
            // SAFETY: `wide` is NUL-terminated; null security attributes; not initially owned.
            let h = unsafe { CreateMutexW(std::ptr::null(), 0, wide.as_ptr()) };
            if h.is_null() {
                return Err(HidError::Busy);
            }
            Ok(h)
        }

        pub fn new() -> Result<Self, HidError> {
            let moncontrol = Self::create_mutex(r"Local\MonControl_HID")?;
            match Self::create_mutex("USB_HID") {
                Ok(vendor) => Ok(NamedLock { moncontrol, vendor }),
                Err(e) => {
                    // SAFETY: `moncontrol` was created by CreateMutexW and is not yet closed.
                    unsafe { windows_sys::Win32::Foundation::CloseHandle(moncontrol) };
                    Err(e)
                }
            }
        }

        pub fn acquire(&self, timeout: Duration) -> Result<Guard<'_>, HidError> {
            use std::time::Instant;
            use windows_sys::Win32::Foundation::{WAIT_ABANDONED, WAIT_OBJECT_0};
            use windows_sys::Win32::System::Threading::{ReleaseMutex, WaitForSingleObject};

            let deadline = Instant::now() + timeout;
            let first_ms = timeout.as_millis().min(u32::MAX as u128) as u32;
            // SAFETY: `self.moncontrol` is a valid mutex handle owned by self.
            let r1 = unsafe { WaitForSingleObject(self.moncontrol, first_ms) };
            if r1 != WAIT_OBJECT_0 && r1 != WAIT_ABANDONED {
                return Err(HidError::Busy);
            }

            let rem_ms = deadline
                .saturating_duration_since(Instant::now())
                .as_millis()
                .min(u32::MAX as u128) as u32;
            // SAFETY: `self.vendor` is a valid mutex handle owned by self.
            let r2 = unsafe { WaitForSingleObject(self.vendor, rem_ms) };
            if r2 != WAIT_OBJECT_0 && r2 != WAIT_ABANDONED {
                // SAFETY: we hold `self.moncontrol` from step 1 and must release it on failure.
                unsafe { ReleaseMutex(self.moncontrol) };
                return Err(HidError::Busy);
            }

            Ok(Guard(self))
        }
    }

    #[cfg(windows)]
    impl Drop for NamedLock {
        fn drop(&mut self) {
            // SAFETY: both handles were created by CreateMutexW and not yet closed.
            unsafe {
                windows_sys::Win32::Foundation::CloseHandle(self.vendor);
                windows_sys::Win32::Foundation::CloseHandle(self.moncontrol);
            }
        }
    }

    #[cfg(windows)]
    pub struct Guard<'a>(&'a NamedLock);

    #[cfg(windows)]
    impl Drop for Guard<'_> {
        fn drop(&mut self) {
            // SAFETY: we own both mutexes in acquisition order; release in reverse order.
            unsafe {
                windows_sys::Win32::System::Threading::ReleaseMutex((self.0).vendor);
                windows_sys::Win32::System::Threading::ReleaseMutex((self.0).moncontrol);
            }
        }
    }

    #[cfg(unix)]
    mod unix_impl {
        use super::HidError;
        use std::collections::HashMap;
        use std::fs::{DirBuilder, File, OpenOptions, Permissions, TryLockError};
        use std::io;
        use std::os::unix::ffi::OsStrExt;
        use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
        use std::path::{Path, PathBuf};
        use std::sync::{
            Arc, LazyLock, Mutex, MutexGuard, TryLockError as MutexTryLockError, Weak,
        };
        use std::time::{Duration, Instant};

        /// Keep `<runtime_dir>/daemon.sock` comfortably inside macOS `sun_path` (104 bytes).
        const MAX_UNIX_SOCKET_PATH_BYTES: usize = 100;

        static PROCESS_LOCKS: LazyLock<Mutex<HashMap<PathBuf, Weak<Mutex<()>>>>> =
            LazyLock::new(|| Mutex::new(HashMap::new()));

        fn current_uid() -> u32 {
            // SAFETY: `geteuid` is always safe to call and has no preconditions.
            unsafe { libc::geteuid() }
        }

        fn process_lock_for(key: PathBuf) -> Arc<Mutex<()>> {
            let mut map = PROCESS_LOCKS.lock().unwrap_or_else(|p| p.into_inner());
            map.retain(|_, weak| weak.strong_count() > 0);
            if let Some(existing) = map.get(&key).and_then(Weak::upgrade) {
                return existing;
            }
            let lock = Arc::new(Mutex::new(()));
            map.insert(key, Arc::downgrade(&lock));
            lock
        }

        fn is_valid_owned_dir(path: &Path, uid: u32) -> bool {
            path.is_absolute()
                && std::fs::symlink_metadata(path).is_ok_and(|meta| {
                    !meta.file_type().is_symlink() && meta.file_type().is_dir() && meta.uid() == uid
                })
        }

        fn is_absent_or_valid_owned_dir(path: &Path, uid: u32) -> bool {
            match std::fs::symlink_metadata(path) {
                Ok(meta) => {
                    !meta.file_type().is_symlink() && meta.file_type().is_dir() && meta.uid() == uid
                }
                Err(e) if e.kind() == io::ErrorKind::NotFound => true,
                Err(_) => false,
            }
        }

        fn fits_unix_socket_limit(runtime_dir: &Path) -> bool {
            runtime_dir.join("daemon.sock").as_os_str().as_bytes().len()
                < MAX_UNIX_SOCKET_PATH_BYTES
        }

        pub(crate) fn home_dir_from_passwd(uid: u32) -> Option<PathBuf> {
            use std::ffi::{CStr, OsStr};

            // SAFETY: `sysconf(_SC_GETPW_R_SIZE_MAX)` has no preconditions.
            let initial_size = match unsafe { libc::sysconf(libc::_SC_GETPW_R_SIZE_MAX) } {
                n if n > 0 => (n as usize).clamp(1024, 16 * 1024),
                _ => 1024,
            };
            let mut buf_len = initial_size;
            const MAX_BUF_LEN: usize = 1024 * 1024;

            loop {
                let mut buf = vec![0u8; buf_len];
                let mut pwd = std::mem::MaybeUninit::<libc::passwd>::uninit();
                let mut result: *mut libc::passwd = std::ptr::null_mut();
                // SAFETY: `pwd` and `result` are valid out-pointers and `buf` is valid for `buf.len()` bytes.
                let rc = unsafe {
                    libc::getpwuid_r(
                        uid,
                        pwd.as_mut_ptr(),
                        buf.as_mut_ptr().cast::<libc::c_char>(),
                        buf.len(),
                        &mut result,
                    )
                };
                if rc == 0 {
                    if result.is_null() {
                        return None;
                    }
                    // SAFETY: `getpwuid_r` succeeded with non-null `result`; `pwd` is initialized
                    // and any non-null string pointers reference `buf`.
                    let pwd = unsafe { pwd.assume_init() };
                    if pwd.pw_dir.is_null() {
                        return None;
                    }
                    // SAFETY: `pw_dir` is a valid NUL-terminated C string inside `buf`.
                    let bytes = unsafe { CStr::from_ptr(pwd.pw_dir) }.to_bytes();
                    if bytes.is_empty() {
                        return None;
                    }
                    return Some(PathBuf::from(OsStr::from_bytes(bytes)));
                }
                if rc == libc::ERANGE && buf_len < MAX_BUF_LEN {
                    buf_len = (buf_len * 2).min(MAX_BUF_LEN);
                    continue;
                }
                return None;
            }
        }

        fn resolve_home_dir(uid: u32) -> Option<PathBuf> {
            std::env::var_os("HOME")
                .filter(|v| !v.is_empty())
                .map(PathBuf::from)
                .or_else(|| home_dir_from_passwd(uid))
        }

        /// Resolve the stable per-user runtime directory shared by `moncontrol-hid` (`hid.lock`)
        /// and `moncontrol-daemon` (`daemon.sock`).
        ///
        /// Resolution order:
        /// 1. `$XDG_RUNTIME_DIR/moncontrol` when `$XDG_RUNTIME_DIR` is set, absolute, points to a
        ///    non-symlink directory owned by `uid`, and keeps `daemon.sock` within `sun_path` limits.
        /// 2. Under a validated user-owned `$HOME` (absolute, non-symlink directory owned by `uid`):
        ///    - On macOS: `$HOME/Library/Caches/moncontrol`.
        ///    - On other Unix platforms: `$HOME/.cache/moncontrol`.
        ///    - If the preferred cache directory cannot be used or overflows `sun_path`,
        ///      `$HOME/.moncontrol` when it fits `sun_path`.
        /// 3. Last resort: `/tmp/moncontrol-<uid>`.
        ///
        /// Deliberately ignores `$TMPDIR` (macOS LaunchServices GUI apps and Terminal shells
        /// receive different ones) and `$XDG_CACHE_HOME` (often set only in shell rc files, not
        /// in the desktop session), so the app and the CLI always pick the same directory.
        pub fn resolve_runtime_dir(
            xdg_runtime_dir: Option<&std::ffi::OsStr>,
            home: Option<&std::ffi::OsStr>,
            uid: u32,
        ) -> PathBuf {
            if let Some(xdg) = xdg_runtime_dir
                && !xdg.is_empty()
            {
                let xdg_dir = PathBuf::from(xdg);
                if is_valid_owned_dir(&xdg_dir, uid) {
                    let runtime_dir = xdg_dir.join("moncontrol");
                    if fits_unix_socket_limit(&runtime_dir) {
                        return runtime_dir;
                    }
                }
            }

            if let Some(home_raw) = home
                && !home_raw.is_empty()
            {
                let home_dir = PathBuf::from(home_raw);
                if is_valid_owned_dir(&home_dir, uid) {
                    #[cfg(target_os = "macos")]
                    {
                        let library = home_dir.join("Library");
                        let caches = library.join("Caches");
                        let preferred = caches.join("moncontrol");
                        if is_absent_or_valid_owned_dir(&library, uid)
                            && is_absent_or_valid_owned_dir(&caches, uid)
                            && fits_unix_socket_limit(&preferred)
                        {
                            return preferred;
                        }
                    }

                    #[cfg(not(target_os = "macos"))]
                    {
                        let cache = home_dir.join(".cache");
                        let preferred = cache.join("moncontrol");
                        if is_absent_or_valid_owned_dir(&cache, uid)
                            && fits_unix_socket_limit(&preferred)
                        {
                            return preferred;
                        }
                    }

                    let short_fallback = home_dir.join(".moncontrol");
                    if fits_unix_socket_limit(&short_fallback) {
                        return short_fallback;
                    }
                }
            }

            PathBuf::from(format!("/tmp/moncontrol-{uid}"))
        }

        /// Return the default owner-private per-user runtime directory on Unix.
        pub fn default_runtime_dir() -> PathBuf {
            let uid = current_uid();
            let home = resolve_home_dir(uid);
            resolve_runtime_dir(
                std::env::var_os("XDG_RUNTIME_DIR").as_deref(),
                home.as_deref().map(Path::as_os_str),
                uid,
            )
        }

        #[cfg(test)]
        pub(crate) fn resolve_lock_path(
            xdg_runtime_dir: Option<&std::ffi::OsStr>,
            home: Option<&std::ffi::OsStr>,
            uid: u32,
        ) -> PathBuf {
            resolve_runtime_dir(xdg_runtime_dir, home, uid).join("hid.lock")
        }

        fn default_lock_path(uid: u32) -> PathBuf {
            let home = resolve_home_dir(uid);
            resolve_runtime_dir(
                std::env::var_os("XDG_RUNTIME_DIR").as_deref(),
                home.as_deref().map(Path::as_os_str),
                uid,
            )
            .join("hid.lock")
        }

        /// Create any missing intermediate parent directories with mode `0o700` and verify
        /// every newly created directory is a non-symlink directory owned by `uid` without
        /// group/world write bits. Existing ancestors are left untouched.
        fn ensure_missing_ancestors(parent: &Path, uid: u32) -> io::Result<()> {
            let mut missing = Vec::new();
            for ancestor in parent.ancestors() {
                if ancestor.as_os_str().is_empty() {
                    break;
                }
                match std::fs::symlink_metadata(ancestor) {
                    Ok(_) => break,
                    Err(e) if e.kind() == io::ErrorKind::NotFound => missing.push(ancestor),
                    Err(e) => return Err(e),
                }
            }
            for ancestor in missing.into_iter().rev() {
                match DirBuilder::new().mode(0o700).create(ancestor) {
                    Ok(()) => {}
                    Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
                    Err(e) => return Err(e),
                }
                let meta = std::fs::symlink_metadata(ancestor)?;
                if meta.file_type().is_symlink() || !meta.file_type().is_dir() {
                    return Err(io::Error::new(
                        io::ErrorKind::PermissionDenied,
                        "HID lock ancestor path must be a directory and not a symlink",
                    ));
                }
                if meta.uid() != uid {
                    return Err(io::Error::new(
                        io::ErrorKind::PermissionDenied,
                        "HID lock ancestor directory is not owned by the current user",
                    ));
                }
                if meta.mode() & 0o022 != 0 {
                    return Err(io::Error::new(
                        io::ErrorKind::PermissionDenied,
                        "HID lock ancestor directory has unsafe group/world write permissions",
                    ));
                }
            }
            Ok(())
        }

        fn ensure_private_dir(dir: &Path, uid: u32) -> io::Result<()> {
            match DirBuilder::new().mode(0o700).create(dir) {
                Ok(()) => {}
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
                Err(e) if e.kind() == io::ErrorKind::NotFound => {
                    let Some(parent) = dir.parent() else {
                        return Err(e);
                    };
                    ensure_missing_ancestors(parent, uid)?;
                    match DirBuilder::new().mode(0o700).create(dir) {
                        Ok(()) => {}
                        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
                        Err(e) => return Err(e),
                    }
                }
                Err(e) => return Err(e),
            }
            let meta = std::fs::symlink_metadata(dir)?;
            if meta.file_type().is_symlink() || !meta.file_type().is_dir() {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "HID lock directory must be a directory and not a symlink",
                ));
            }
            if meta.uid() != uid {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "HID lock directory is not owned by the current user",
                ));
            }
            if meta.mode() & 0o777 != 0o700 {
                std::fs::set_permissions(dir, Permissions::from_mode(0o700))?;
            }
            Ok(())
        }

        fn open_verified_lock_file(path: &Path, uid: u32) -> io::Result<File> {
            let parent = path.parent().ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "HID lock path has no parent directory",
                )
            })?;
            ensure_private_dir(parent, uid)?;
            let file = OpenOptions::new()
                .read(true)
                .write(true)
                .create(true)
                .mode(0o600)
                .custom_flags(libc::O_NOFOLLOW)
                .open(path)?;
            let meta = file.metadata()?;
            if !meta.file_type().is_file() || meta.uid() != uid {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "HID lock file must be a regular file owned by the current user",
                ));
            }
            if meta.mode() & 0o777 != 0o600 {
                file.set_permissions(Permissions::from_mode(0o600))?;
            }
            Ok(file)
        }

        fn io_to_hid(error: io::Error) -> HidError {
            HidError::Hid(hidapi::HidError::IoError { error })
        }

        pub struct NamedLock {
            path: PathBuf,
            process_lock: Arc<Mutex<()>>,
        }

        pub struct Guard<'a> {
            file: File,
            _proc_guard: MutexGuard<'a, ()>,
        }

        impl Drop for Guard<'_> {
            fn drop(&mut self) {
                let _ = self.file.unlock();
            }
        }

        impl NamedLock {
            pub fn new() -> Result<Self, HidError> {
                Self::open_at(default_lock_path(current_uid()))
            }

            #[cfg(test)]
            pub fn at_path(path: PathBuf) -> Result<Self, HidError> {
                Self::open_at(path)
            }

            fn open_at(path: PathBuf) -> Result<Self, HidError> {
                let uid = current_uid();
                let _ = open_verified_lock_file(&path, uid).map_err(io_to_hid)?;
                let key = std::fs::canonicalize(&path).unwrap_or_else(|_| path.clone());
                let process_lock = process_lock_for(key);
                Ok(NamedLock { path, process_lock })
            }

            pub fn acquire(&self, timeout: Duration) -> Result<Guard<'_>, HidError> {
                let start = Instant::now();
                let proc_guard = loop {
                    match self.process_lock.try_lock() {
                        Ok(g) => break g,
                        Err(MutexTryLockError::Poisoned(p)) => break p.into_inner(),
                        Err(MutexTryLockError::WouldBlock) => {
                            let Some(rem) = timeout.checked_sub(start.elapsed()) else {
                                return Err(HidError::Busy);
                            };
                            if rem.is_zero() {
                                return Err(HidError::Busy);
                            }
                            std::thread::sleep(rem.min(Duration::from_millis(10)));
                        }
                    }
                };

                let uid = current_uid();
                let file = open_verified_lock_file(&self.path, uid).map_err(io_to_hid)?;

                loop {
                    match file.try_lock() {
                        Ok(()) => {
                            return Ok(Guard {
                                file,
                                _proc_guard: proc_guard,
                            });
                        }
                        Err(TryLockError::WouldBlock) => {
                            let Some(rem) = timeout.checked_sub(start.elapsed()) else {
                                return Err(HidError::Busy);
                            };
                            if rem.is_zero() {
                                return Err(HidError::Busy);
                            }
                            std::thread::sleep(rem.min(Duration::from_millis(10)));
                        }
                        Err(TryLockError::Error(error)) => return Err(io_to_hid(error)),
                    }
                }
            }
        }
    }

    #[cfg(unix)]
    pub use unix_impl::{Guard, NamedLock, default_runtime_dir, resolve_runtime_dir};
    #[cfg(all(unix, test))]
    pub(crate) use unix_impl::{home_dir_from_passwd, resolve_lock_path};

    #[cfg(all(not(windows), not(unix)))]
    pub type Guard<'a> = std::sync::MutexGuard<'a, ()>;

    #[cfg(all(not(windows), not(unix)))]
    pub struct NamedLock(std::sync::Mutex<()>);

    #[cfg(all(not(windows), not(unix)))]
    impl NamedLock {
        pub fn new() -> Result<Self, HidError> {
            Ok(NamedLock(std::sync::Mutex::new(())))
        }
        pub fn acquire(&self, _timeout: Duration) -> Result<Guard<'_>, HidError> {
            self.0.lock().map_err(|_| HidError::Busy)
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn listed_model_requires_continuous_matching_identity() {
        let usb = (0x1462, 0x3fa4);
        let candidate = ModelId::Mpg322urQdOledX24;
        let learned = ModelId::Mpg271qrQdOledX50;
        let info = super::DeviceInfo {
            path: "one".into(),
            serial: Some("serial".into()),
            product: None,
            model: candidate,
        };
        let mut cache = super::ModelCache::default();
        let opened = super::DeviceInfo { model: learned, ..info.clone() };
        for replacement in [
            vec![],
            vec![(usb, super::DeviceInfo { path: "two".into(), ..info.clone() })],
            vec![(usb, super::DeviceInfo { serial: None, ..info.clone() })],
            vec![((usb.0, 0x3fa3), info.clone())],
            vec![((0, usb.1), info.clone())],
        ] {
            cache.remember(usb, &opened);
            for _ in 0..2 {
                assert_eq!(cache.listed(std::iter::once((usb, info.clone())))[0].model, learned);
            }
            assert!(cache.listed(replacement.into_iter()).iter().all(|d| d.model == candidate));
            assert_eq!(cache.listed(std::iter::once((usb, info.clone())))[0].model, candidate);
        }
    }

    use super::{
        HidError, Report, WriteAck, apply_plan_with, model_for, parse_hdr_response,
        parse_model_response, poll_reminder_with,
    };
    use moncontrol_protocol::models::mpg322ur_x24::codec::{PAYLOAD_LEN, VALUES_CR, VALUES_HEADER};
    use moncontrol_protocol::plan::ByteChange;
    use moncontrol_protocol::{
        ModelId, Plan, ReminderEvent, ReminderPoll, ReminderReply, ReminderReplyError,
    };
    use std::collections::VecDeque;
    use std::time::Duration;

    fn make_valid_report(brightness: u8) -> Report {
        let mut r = [0u8; PAYLOAD_LEN];
        r[..6].copy_from_slice(VALUES_HEADER);
        r[72] = brightness;
        r[VALUES_CR] = b'\r';
        r
    }

    #[test]
    fn short_models_never_reach_the_feature_writer() {
        for index in [0, 14, 53, 80, 43, 71, 107, 130, 132, 110, 111, 117, 124, 125, 126, 127, 128] {
            for pid in [0x3fa3, 0x3fa4] {
                let model = model_for(0x1462, pid, 0, index).unwrap();
                let mut plan = make_plan(b'1', b'2');
                plan.model = model;
                let result = apply_plan_with(model, &plan, |_| panic!("sent"), || panic!("read"), |_| panic!("wait"));
                assert!(matches!(result, Err(HidError::Unsupported)));
            }
        }
    }

    fn make_plan(from_byte: u8, to_byte: u8) -> Plan {
        let payload = make_valid_report(to_byte);
        let expected_values = payload;
        Plan {
            model: ModelId::Mpg322urQdOledX24,
            id: "brightness",
            value: (to_byte - 0x30) as i32,
            change: moncontrol_protocol::plan::Change::Setting {
                id: "brightness",
                from: 0,
                to: (to_byte - 0x30) as i32,
            },
            payload: payload.to_vec(),
            expected_values: expected_values.to_vec(),
            verify_mirrored: Vec::new(),
            effects: Vec::new(),
            wire_changes: vec![ByteChange {
                offset: 72,
                from: from_byte,
                to: to_byte,
            }],
        }
    }

    #[test]
    fn post_write_read_display_includes_inner_error() {
        let err = HidError::PostWriteRead(Box::new(HidError::Timeout {
            what: "a stable snapshot",
        }));
        assert_eq!(
            err.to_string(),
            "write was sent, but post-write read-back failed: timed out waiting for a stable snapshot"
        );
    }

    #[test]
    fn invalid_reminder_reply_display_includes_protocol_reason() {
        let disallowed = HidError::InvalidReminderReply(ReminderReplyError::DisallowedReply {
            event: ReminderEvent::ShortTime,
            reply: ReminderReply::Later,
        });
        let msg = disallowed.to_string();
        assert!(msg.contains("invalid panel protect reminder reply"));
        assert!(msg.contains("Later"));
        assert!(msg.contains("ShortTime"));

        let unsupported = HidError::InvalidReminderReply(ReminderReplyError::UnsupportedModel {
            model: ModelId::Mpg322urQdOledX24,
        });
        assert!(unsupported.to_string().contains("mpg322ur_qd_oled_x24"));
    }

    #[test]
    fn strict_hdr_parser_accepts_valid_and_rejects_malformed_or_double_id() {
        let pad64 = |prefix: &[u8]| {
            let mut buf = vec![0u8; 64];
            buf[..prefix.len()].copy_from_slice(prefix);
            buf
        };
        let pad63 = |prefix: &[u8]| {
            let mut buf = vec![0u8; 63];
            buf[..prefix.len()].copy_from_slice(prefix);
            buf
        };

        // Valid HDR off and HDR on, with single optional leading 0x01 or without.
        assert!(!parse_hdr_response(&pad64(b"\x015b00190000\r")).unwrap());
        assert!(!parse_hdr_response(&pad63(b"5b00190000\r")).unwrap());
        assert!(parse_hdr_response(&pad64(b"\x015b00190001\r")).unwrap());
        assert!(parse_hdr_response(&pad63(b"5b00190001\r")).unwrap());

        // Reject double report ID (0x01 0x01 ...).
        assert!(matches!(
            parse_hdr_response(&pad64(b"\x01\x015b00190000\r")),
            Err(HidError::BadResponse { what: "HDR", .. })
        ));

        // Reject missing CR (truncated zero must NEVER be treated as HDR=false).
        assert!(matches!(
            parse_hdr_response(b"5b00190000"),
            Err(HidError::BadResponse { what: "HDR", .. })
        ));
        assert!(matches!(
            parse_hdr_response(&pad64(b"\x015b00190000")),
            Err(HidError::BadResponse { what: "HDR", .. })
        ));

        // Reject empty digits, sign, whitespace, non-digits.
        for bad in [
            b"5b00190\r".as_slice(),
            b"5b00190+0\r",
            b"5b00190-0\r",
            b"5b00190 0\r",
            b"5b0019000a\r",
            b"5b00190000\r\n",
            b"5b00190000\rX",
            b"5b00191000\r",
            b"5b00190002\r",
            b"5b0019001\r",
            b"5b001900001\r",
            b"5b001901\r",
            b"5b00190100\r",
        ] {
            assert!(
                matches!(
                    parse_hdr_response(bad),
                    Err(HidError::BadResponse { what: "HDR", .. })
                ),
                "expected BadResponse for {bad:?}"
            );
        }

        // Reject non-zero trailing byte later in 64-byte padding.
        let mut dirty = pad64(b"\x015b00190000\r");
        dirty[30] = 0x01;
        assert!(matches!(
            parse_hdr_response(&dirty),
            Err(HidError::BadResponse { what: "HDR", .. })
        ));
    }

    #[test]
    fn ack_timeout_still_runs_post_write_verification_without_resending() {
        let model = ModelId::Mpg322urQdOledX24;
        let plan = make_plan(0x30 + 70, 0x30 + 69);
        let status = [0u8; PAYLOAD_LEN];

        // 1. ACK timeout where device DID apply the write -> verifies cleanly, 1 send.
        let mut sends = 0usize;
        let mut reads = 0usize;
        let mut sleeps = 0usize;
        let ok = apply_plan_with(
            model,
            &plan,
            |_| {
                sends += 1;
                Ok(WriteAck::TimedOut)
            },
            || {
                reads += 1;
                Ok((make_valid_report(0x30 + 69), status))
            },
            |_| sleeps += 1,
        )
        .expect("ACK timeout that applied on device must verify");
        assert!(ok.mismatched.is_empty());
        assert_eq!((sends, sleeps, reads), (1, 1, 1));

        // 2. ACK timeout where device did NOT apply the write -> returns mismatched offsets (exit 4), 1 send.
        let mut sends = 0usize;
        let mm = apply_plan_with(
            model,
            &plan,
            |_| {
                sends += 1;
                Ok(WriteAck::TimedOut)
            },
            || Ok((make_valid_report(0x30 + 70), status)),
            |_| {},
        )
        .expect("ACK timeout with mismatch returns Applied with mismatched offsets");
        assert_eq!(mm.mismatched, vec![72]);
        assert_eq!(sends, 1, "must never resend on ACK timeout");

        // 3. ACK timeout where post-write stable read fails -> returns PostWriteRead (exit 4), 1 send.
        let mut sends = 0usize;
        let err = apply_plan_with(
            model,
            &plan,
            |_| {
                sends += 1;
                Ok(WriteAck::TimedOut)
            },
            || {
                Err(HidError::Timeout {
                    what: "a stable snapshot",
                })
            },
            |_| {},
        )
        .expect_err("failed read-back after ACK timeout must return PostWriteRead");
        assert!(matches!(err, HidError::PostWriteRead(_)));
        assert_eq!(sends, 1);

        // 3b. The monitor stops answering while its scaler re-syncs, then answers: the read-back
        // is retried after growing waits and verifies, still with one send.
        let (mut sends, mut reads) = (0usize, 0usize);
        let mut waits = Vec::new();
        let ok = apply_plan_with(
            model,
            &plan,
            |_| {
                sends += 1;
                Ok(WriteAck::Acked)
            },
            || {
                reads += 1;
                if reads < 4 {
                    Err(HidError::Timeout {
                        what: "values report",
                    })
                } else {
                    Ok((make_valid_report(0x30 + 69), status))
                }
            },
            |d| waits.push(d),
        )
        .expect("a read-back that recovers within the retries verifies");
        assert!(ok.mismatched.is_empty());
        assert_eq!((sends, reads), (1, 4));
        assert_eq!(
            waits,
            [
                Duration::from_millis(500),
                Duration::from_secs(1),
                Duration::from_secs(2),
                Duration::from_secs(4)
            ]
        );

        // 3c. A monitor that never answers again uses every retry, then reports PostWriteRead.
        let mut reads = 0usize;
        let mut waits = Vec::new();
        let err = apply_plan_with(
            model,
            &plan,
            |_| Ok(WriteAck::Acked),
            || {
                reads += 1;
                Err(HidError::Timeout {
                    what: "values report",
                })
            },
            |d| waits.push(d),
        )
        .expect_err("a read-back that never recovers returns PostWriteRead");
        assert!(matches!(err, HidError::PostWriteRead(_)));
        assert_eq!(reads, 1 + super::POST_WRITE_RETRIES.len());
        assert_eq!(waits.iter().sum::<Duration>(), Duration::from_millis(7_500));

        // 3d. Any other read error (e.g. the device is gone) is not retried.
        let mut reads = 0usize;
        let err = apply_plan_with(
            model,
            &plan,
            |_| Ok(WriteAck::Acked),
            || {
                reads += 1;
                Err(HidError::Busy)
            },
            |_| {},
        )
        .expect_err("a non-timeout read error returns PostWriteRead at once");
        assert!(matches!(err, HidError::PostWriteRead(_)));
        assert_eq!(reads, 1);

        // 4. send_feature_report itself fails -> returns direct error, skips settle/read-back.
        let mut reads = 0usize;
        let mut sleeps = 0usize;
        let send_err = apply_plan_with(
            model,
            &plan,
            |_| Err(HidError::Busy),
            || {
                reads += 1;
                Ok((make_valid_report(0x30 + 69), status))
            },
            |_| sleeps += 1,
        )
        .expect_err("pre-send / send error returns directly");
        assert!(matches!(send_err, HidError::Busy));
        assert_eq!((sleeps, reads), (0, 0));
    }

    #[test]
    fn poll_reminder_skips_unrelated_and_double_id_reports_and_returns_valid_event() {
        let model = ModelId::Mpg322urQdOledX24;
        let pad64 = |prefix: &[u8]| {
            let mut buf = vec![0u8; 64];
            buf[..prefix.len()].copy_from_slice(prefix);
            buf
        };

        // Queued empty read, unrelated ACK, and malformed double-ID frame ahead of real ShortTime.
        let mut frames = VecDeque::from(vec![
            Vec::new(),
            pad64(b"\x015600+\r"),
            pad64(b"\x01\x016b00;30001\r"),
            pad64(b"\x016b00;30001\r"),
        ]);
        let got = poll_reminder_with(model, Duration::from_millis(200), |_| {
            Ok(frames.pop_front().unwrap_or_default())
        })
        .expect("should read past unrelated reports and capture real reminder");
        assert_eq!(
            model.decode_reminder(&got),
            Some(ReminderPoll::Event(ReminderEvent::ShortTime))
        );

        // Double-ID reminder alone is NOT matched early; returned only at deadline so caller classifies Malformed.
        let mut bad_only = VecDeque::from(vec![pad64(b"\x01\x016b00;30001\r")]);
        let raw_bad = poll_reminder_with(model, Duration::from_millis(20), |_| {
            std::thread::sleep(Duration::from_millis(5));
            Ok(bad_only.pop_front().unwrap_or_default())
        })
        .expect("returns last non-empty malformed frame at deadline");
        assert_eq!(
            model.decode_reminder(&raw_bad),
            Some(ReminderPoll::Malformed)
        );

        // Double-ID ACK is strictly rejected by single-normalization model check.
        assert!(!model.is_reminder_ack(&pad64(b"\x01\x015600+\r")));
        assert!(model.is_reminder_ack(&pad64(b"\x015600+\r")));
    }

    #[cfg(unix)]
    mod unix_lock_tests {
        use super::super::HidError;
        use super::super::lock::NamedLock;
        use std::fs::{OpenOptions, TryLockError};
        use std::os::unix::fs::{MetadataExt, symlink};
        use std::path::PathBuf;
        use std::sync::atomic::{AtomicU64, Ordering};
        use std::sync::mpsc;
        use std::time::Duration;

        static NEXT_ID: AtomicU64 = AtomicU64::new(0);

        struct TempLockDir(PathBuf);

        impl TempLockDir {
            fn new(tag: &str) -> Self {
                let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
                let dir = std::env::temp_dir().join(format!(
                    "moncontrol-hid-test-{}-{}-{id}",
                    tag,
                    std::process::id()
                ));
                let _ = std::fs::remove_dir_all(&dir);
                Self(dir)
            }

            fn lock_path(&self) -> PathBuf {
                self.0.join("hid.lock")
            }
        }

        impl Drop for TempLockDir {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }

        #[test]
        fn unix_lock_enforces_owner_private_permissions() {
            let tmp = TempLockDir::new("perms");
            let lock_path = tmp.lock_path();
            let lock = NamedLock::at_path(lock_path.clone()).expect("create lock");
            let _guard = lock
                .acquire(Duration::from_millis(200))
                .expect("acquire lock");

            let dir_meta = std::fs::symlink_metadata(&tmp.0).expect("dir metadata");
            assert_eq!(dir_meta.mode() & 0o777, 0o700);
            let file_meta = std::fs::symlink_metadata(&lock_path).expect("file metadata");
            assert_eq!(file_meta.mode() & 0o777, 0o600);
        }

        #[test]
        fn unix_lock_serializes_threads_times_out_busy_and_releases_on_drop() {
            let tmp = TempLockDir::new("threads");
            let lock_path = tmp.lock_path();
            let lock_a = NamedLock::at_path(lock_path.clone()).expect("open lock A");
            let lock_b = NamedLock::at_path(lock_path).expect("open lock B");

            let (held_tx, held_rx) = mpsc::channel();
            let (release_tx, release_rx) = mpsc::channel();

            let holder = std::thread::spawn(move || {
                let guard = lock_a
                    .acquire(Duration::from_secs(1))
                    .expect("lock A acquire");
                held_tx.send(()).unwrap();
                release_rx.recv().unwrap();
                drop(guard);
            });

            held_rx.recv().unwrap();

            // Contention from another thread must time out with HidError::Busy.
            let err = match lock_b.acquire(Duration::from_millis(60)) {
                Ok(_) => panic!("second lock acquisition should have failed while first is held"),
                Err(e) => e,
            };
            assert!(matches!(err, HidError::Busy), "expected Busy, got {err:?}");

            // Once released, acquisition succeeds immediately.
            release_tx.send(()).unwrap();
            holder.join().unwrap();
            let _guard = lock_b
                .acquire(Duration::from_secs(1))
                .expect("lock B acquire after drop");
        }

        #[test]
        fn unix_lock_holds_real_os_file_lock_against_separate_fd() {
            let tmp = TempLockDir::new("os_fd");
            let lock_path = tmp.lock_path();
            let lock = NamedLock::at_path(lock_path.clone()).expect("open lock");

            // 1. While NamedLock holds the guard, an independent File FD sees WouldBlock.
            {
                let _guard = lock.acquire(Duration::from_secs(1)).expect("acquire lock");
                let external_fd = OpenOptions::new()
                    .read(true)
                    .write(true)
                    .open(&lock_path)
                    .expect("open independent fd");
                assert!(
                    matches!(external_fd.try_lock(), Err(TryLockError::WouldBlock)),
                    "independent FD should be blocked by NamedLock's OS file lock"
                );
            }

            // 2. After guard drop, independent FD can acquire the OS lock, and NamedLock then
            //    times out with HidError::Busy until the external FD drops it.
            let external_fd = OpenOptions::new()
                .read(true)
                .write(true)
                .open(&lock_path)
                .expect("open independent fd");
            external_fd
                .try_lock()
                .expect("independent FD acquires OS lock after drop");

            let err = match lock.acquire(Duration::from_millis(60)) {
                Ok(_) => panic!("NamedLock should fail while external FD holds OS lock"),
                Err(e) => e,
            };
            assert!(matches!(err, HidError::Busy), "expected Busy, got {err:?}");

            drop(external_fd);

            // 3. Once the external FD drops its OS lock, NamedLock acquires cleanly.
            let _guard = lock
                .acquire(Duration::from_secs(1))
                .expect("NamedLock acquires after external FD release");
        }

        #[test]
        fn unix_lock_rejects_symlink_lock_file_and_symlink_dir() {
            let tmp = TempLockDir::new("symlink");
            std::fs::create_dir_all(&tmp.0).expect("create temp dir");

            // Symlink at lock file path must be rejected (O_NOFOLLOW).
            let real_target = tmp.0.join("real.txt");
            std::fs::write(&real_target, b"").expect("write target");
            let symlink_lock = tmp.0.join("hid.lock");
            symlink(&real_target, &symlink_lock).expect("create lock symlink");
            assert!(
                NamedLock::at_path(symlink_lock).is_err(),
                "symlink lock file must be rejected"
            );

            // Symlink at parent directory must also be rejected.
            let real_dir = tmp.0.join("real_dir");
            std::fs::create_dir(&real_dir).expect("create real dir");
            let sym_dir = tmp.0.join("sym_dir");
            symlink(&real_dir, &sym_dir).expect("create dir symlink");
            assert!(
                NamedLock::at_path(sym_dir.join("hid.lock")).is_err(),
                "symlink lock directory must be rejected"
            );
        }

        #[test]
        fn unix_lock_path_resolution_prefers_xdg_then_home_cache_then_short_home_ignoring_tmpdir() {
            use super::super::lock::{
                home_dir_from_passwd, resolve_lock_path, resolve_runtime_dir,
            };
            let base = PathBuf::from(format!("/tmp/mc-hid-res-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&base);
            let xdg = base.join("xdg");
            let home = base.join("h");
            let cache = base.join("c");
            std::fs::create_dir_all(&xdg).expect("create xdg");
            std::fs::create_dir_all(&home).expect("create home");
            std::fs::create_dir_all(&cache).expect("create cache");
            let uid = std::fs::symlink_metadata(&xdg).unwrap().uid();

            // 1. Valid owned XDG_RUNTIME_DIR -> $XDG_RUNTIME_DIR/moncontrol/hid.lock
            assert_eq!(
                resolve_lock_path(Some(xdg.as_os_str()), Some(home.as_os_str()), uid),
                xdg.join("moncontrol").join("hid.lock")
            );

            // 2. Unset XDG_RUNTIME_DIR with valid HOME:
            //    macOS -> $HOME/Library/Caches/moncontrol/hid.lock
            //    other Unix -> $HOME/.cache/moncontrol/hid.lock
            #[cfg(target_os = "macos")]
            let expected_home_cache = home.join("Library").join("Caches").join("moncontrol");
            #[cfg(not(target_os = "macos"))]
            let expected_home_cache = home.join(".cache").join("moncontrol");
            assert_eq!(
                resolve_lock_path(None, Some(home.as_os_str()), uid),
                expected_home_cache.join("hid.lock")
            );

            // 3. Symlinked $HOME/.cache (or $HOME/Library on macOS) -> rejected, falls back to
            //    $HOME/.moncontrol.
            #[cfg(target_os = "macos")]
            let sym_cache_parent = home.join("Library");
            #[cfg(not(target_os = "macos"))]
            let sym_cache_parent = home.join(".cache");
            symlink(&cache, &sym_cache_parent).expect("create cache symlink");
            assert_eq!(
                resolve_lock_path(None, Some(home.as_os_str()), uid),
                home.join(".moncontrol").join("hid.lock")
            );
            let _ = std::fs::remove_file(&sym_cache_parent);

            // 4. Symlink XDG_RUNTIME_DIR -> rejected, falls back to user-owned home cache.
            let sym_xdg = base.join("sym_xdg");
            symlink(&xdg, &sym_xdg).expect("create xdg symlink");
            assert_eq!(
                resolve_lock_path(Some(sym_xdg.as_os_str()), Some(home.as_os_str()), uid),
                expected_home_cache.join("hid.lock")
            );

            // 5. Symlink HOME -> rejected, falls back to /tmp/moncontrol-<uid>/hid.lock.
            let sym_home = base.join("sym_home");
            symlink(&home, &sym_home).expect("create home symlink");
            assert_eq!(
                resolve_lock_path(None, Some(sym_home.as_os_str()), uid),
                PathBuf::from(format!("/tmp/moncontrol-{uid}/hid.lock"))
            );

            // 6. Wrong UID on XDG_RUNTIME_DIR and HOME -> rejected, falls back to /tmp.
            let wrong_uid = uid.wrapping_add(1);
            assert_eq!(
                resolve_lock_path(Some(xdg.as_os_str()), Some(home.as_os_str()), wrong_uid),
                PathBuf::from(format!("/tmp/moncontrol-{wrong_uid}/hid.lock"))
            );

            // 7. Excessively long XDG_RUNTIME_DIR -> falls back to user-owned home cache.
            let long_xdg = base.join("a".repeat(90));
            std::fs::create_dir_all(&long_xdg).expect("create long xdg");
            assert_eq!(
                resolve_lock_path(Some(long_xdg.as_os_str()), Some(home.as_os_str()), uid),
                expected_home_cache.join("hid.lock")
            );

            // 8. Long HOME where preferred cache + /daemon.sock >= 100 bytes,
            //    but $HOME/.moncontrol/daemon.sock < 100 bytes -> selects $HOME/.moncontrol.
            //    Target home length: e.g. 72 bytes so:
            //      Linux: 72 + "/.cache/moncontrol/daemon.sock"(30) = 102 >= 100
            //      macOS: 72 + "/Library/Caches/moncontrol/daemon.sock"(38) = 110 >= 100
            //      short: 72 + "/.moncontrol/daemon.sock"(24) = 96 < 100
            let prefix_len = base.as_os_str().len() + 1;
            let pad_len = 72usize.saturating_sub(prefix_len);
            let long_home = base.join("h".repeat(pad_len));
            std::fs::create_dir_all(&long_home).expect("create long home");
            assert_eq!(
                resolve_runtime_dir(None, Some(long_home.as_os_str()), uid),
                long_home.join(".moncontrol")
            );

            // 9. Extremely long HOME where even $HOME/.moncontrol/daemon.sock >= 100 -> /tmp fallback.
            let very_long_home = base.join("z".repeat(85));
            std::fs::create_dir_all(&very_long_home).expect("create very long home");
            assert_eq!(
                resolve_runtime_dir(None, Some(very_long_home.as_os_str()), uid),
                PathBuf::from(format!("/tmp/moncontrol-{uid}"))
            );

            // 10. getpwuid_r lookup returns an absolute path for the current user when present.
            if let Some(pw_home) = home_dir_from_passwd(uid) {
                assert!(pw_home.is_absolute(), "passwd home dir must be absolute");
            }

            let _ = std::fs::remove_dir_all(&base);
        }

        #[test]
        fn unix_lock_creates_missing_intermediate_home_cache_dirs_with_0700() {
            use super::super::lock::resolve_runtime_dir;
            // A short `/tmp` home, not `std::env::temp_dir()`: macOS's `$TMPDIR` is long enough
            // that the socket path would overflow `sun_path` and resolve to `/tmp` instead.
            let tmp = TempLockDir(PathBuf::from(format!(
                "/tmp/mc-hid-nest-{}",
                std::process::id()
            )));
            let _ = std::fs::remove_dir_all(&tmp.0);
            std::fs::create_dir_all(&tmp.0).expect("create temp home");
            let uid = std::fs::symlink_metadata(&tmp.0).unwrap().uid();

            // Intermediate `.cache` (Linux) or `Library/Caches` (macOS) does not exist yet.
            let runtime_dir = resolve_runtime_dir(None, Some(tmp.0.as_os_str()), uid);
            assert!(
                runtime_dir.starts_with(&tmp.0),
                "expected fallback under temp home, got {runtime_dir:?}"
            );
            let lock_path = runtime_dir.join("hid.lock");
            let lock = NamedLock::at_path(lock_path.clone()).expect("create lock with nested dirs");
            let _guard = lock
                .acquire(Duration::from_millis(200))
                .expect("acquire lock");

            let dir_meta = std::fs::symlink_metadata(&runtime_dir).expect("runtime dir meta");
            assert_eq!(dir_meta.mode() & 0o777, 0o700);
            assert_eq!(dir_meta.uid(), uid);
            let parent_meta =
                std::fs::symlink_metadata(runtime_dir.parent().unwrap()).expect("cache dir meta");
            assert_eq!(parent_meta.mode() & 0o777, 0o700);
            assert_eq!(parent_meta.uid(), uid);
            let file_meta = std::fs::symlink_metadata(&lock_path).expect("lock file meta");
            assert_eq!(file_meta.mode() & 0o777, 0o600);
        }
    }

    /// The X24's live reply to `5800140\r` (research/data/read-probes-all.csv), padded to 64 bytes.
    fn x24_model_reply() -> Vec<u8> {
        let mut raw = vec![
            0x01, b'5', b'b', b'0', b'0', b'1', b'4', b'0', b'0', b'0', 0xBE, b'\r',
        ];
        raw.resize(64, 0);
        raw
    }

    #[test]
    fn model_response_decodes_the_x24_capture() {
        assert_eq!(parse_model_response(&x24_model_reply()).unwrap(), 142);
        // Without the report ID too.
        assert_eq!(parse_model_response(&x24_model_reply()[1..]).unwrap(), 142);
    }

    #[test]
    fn model_response_rejects_malformed_frames() {
        let bad = |mutate: &dyn Fn(&mut Vec<u8>)| {
            let mut raw = x24_model_reply();
            mutate(&mut raw);
            matches!(
                parse_model_response(&raw),
                Err(HidError::BadResponse { what: "model", .. })
            )
        };
        assert!(bad(&|r| r[7] = b'1'), "non-zero high digit");
        assert!(bad(&|r| r[2] = b'8'), "query echo, not an answer");
        assert!(bad(&|r| r[6] = b'9'), "another command's answer");
        assert!(bad(&|r| r[10] = 0x2F), "value byte below 0x30");
        assert!(bad(&|r| r[11] = 0), "missing CR");
        assert!(bad(&|r| r[12] = b'x'), "garbage after CR");
        assert!(bad(&|r| r.insert(0, 0x01)), "double report ID");
        assert!(bad(&|r| r.truncate(10)), "truncated");
    }

    #[test]
    fn model_index_must_match_a_registered_model_with_the_same_usb_identity() {
        assert_eq!(
            model_for(0x1462, 0x3FA4, 0, 142).unwrap(),
            ModelId::Mpg322urQdOledX24
        );
        // The read-only MPG 271QR QD-OLED X50 shares the MPG 322UR QD-OLED X24's USB identity; its index selects it.
        assert_eq!(
            model_for(0x1462, 0x3FA4, 0, 135).unwrap(),
            ModelId::Mpg271qrQdOledX50
        );
        for pid in [0x3FA3, 0x3FA4] {
            assert_eq!(
                model_for(0x1462, pid, 0, 137).unwrap(),
                ModelId::Mpg341cqrQdOledX36
            );
            assert!(matches!(
                model_for(0x1462, pid, 1, 137),
                Err(HidError::UnknownModel { index: 137 })
            ));
            assert_eq!(
                model_for(0x1462, pid, 0, 144).unwrap(),
                ModelId::Mag271kpd7
            );
            assert!(matches!(
                model_for(0x1462, pid, 1, 144),
                Err(HidError::UnknownModel { index: 144 })
            ));
            assert_eq!(
                model_for(0x1462, pid, 0, 147).unwrap(),
                ModelId::Mag322urd16
            );
            assert!(matches!(
                model_for(0x1462, pid, 1, 147),
                Err(HidError::UnknownModel { index: 147 })
            ));
            assert_eq!(model_for(0x1462, pid, 0, 145).unwrap(), ModelId::MegX);
            assert!(matches!(
                model_for(0x1462, pid, 1, 145),
                Err(HidError::UnknownModel { index: 145 })
            ));
            assert_eq!(model_for(0x1462, pid, 0, 149).unwrap(), ModelId::Mpgoled322urdy24);
            assert!(matches!(
                model_for(0x1462, pid, 1, 149),
                Err(HidError::UnknownModel { index: 149 })
            ));
            assert_eq!(model_for(0x1462, pid, 0, 153).unwrap(), ModelId::Mag401qr20);
            assert!(matches!(
                model_for(0x1462, pid, 1, 153),
                Err(HidError::UnknownModel { index: 153 })
            ));
            assert!(matches!(
                model_for(0x1462, pid, 0, 7),
                Err(HidError::UnknownModel { index: 7 })
            ));
        }
        for (vid, pid) in [(0x0416, 0x5020), (0x1038, 0x1126)] {
            assert!(matches!(
                model_for(vid, pid, 1, 137),
                Err(HidError::UnknownModel { index: 137 })
            ));
            for index in [137, 142, 135, 144, 145, 147, 149, 153, 0] {
                assert!(
                    matches!(model_for(vid, pid, 0, index), Err(HidError::UnknownModel { index: got }) if got == index)
                );
            }
        }
        for (pid, interface) in [(0x3FA3, 0), (0x3FA4, 1)] {
            assert!(matches!(
                model_for(0x1462, pid, interface, 142),
                Err(HidError::UnknownModel { index: 142 })
            ));
            assert!(matches!(
                model_for(0x1462, pid, interface, 135),
                Err(HidError::UnknownModel { index: 135 })
            ));
        }
    }
}
