//! Hardware transport abstraction owned by the daemon's single HID worker thread.
//!
//! [`HidTransport`] uses `moncontrol-hid`; tests inject a deterministic in-memory
//! transport so the entire daemon service and IPC stack run offline without a monitor.

use moncontrol_hid::{Applied, DeviceInfo, HidError, Monitor, ProbeBatch, ProbeCandidate, ReminderReplyOutcome};
use moncontrol_protocol::model::ModelId;
use moncontrol_protocol::plan::{ExecutablePlan, Refusal};
use moncontrol_protocol::reminder::{ReminderEvent, ReminderReply};
use std::collections::HashMap;
use std::fmt;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

/// Raw stable snapshot read from a connected monitor (values + status + HDR).
#[derive(Debug, Clone)]
pub struct RawDeviceRead {
    pub info: DeviceInfo,
    pub values: Vec<u8>,
    pub status: Vec<u8>,
    pub hdr: Option<bool>,
}

/// Stable values + status reports without an HDR query (used by `ReadReports` / `dump`).
#[derive(Debug, Clone)]
pub struct RawReportsRead {
    pub info: DeviceInfo,
    pub values: Vec<u8>,
    pub status: Vec<u8>,
}

/// Result of applying a [`ExecutablePlan`] and reading back the post-write state.
#[derive(Debug, Clone)]
pub struct AppliedDeviceRead {
    pub info: DeviceInfo,
    pub values: Vec<u8>,
    pub status: Vec<u8>,
    /// Independent HDR query. The app compares it with status before backing up an SDR profile.
    pub hdr: Option<bool>,
    pub mismatched: Vec<usize>,
}

impl AppliedDeviceRead {
    pub(crate) fn from_readback(info: DeviceInfo, applied: Applied, hdr: Result<bool, HidError>) -> Self {
        // The write has already been verified. A failed second query cannot undo that
        // result, and substituting the status report would count the same evidence twice.
        let hdr = hdr.inspect_err(|err| log::warn!("post-apply HDR read failed: {err}")).ok();
        Self { info, values: applied.values, status: applied.status, hdr, mismatched: applied.mismatched }
    }
}

/// Outcome of an atomic [`HardwareTransport::execute_plan_tx`] transaction.
#[derive(Debug, Clone)]
pub enum PlanTxOutcome {
    /// ExecutablePlan had zero wire changes (no HID write sent).
    NoChange { plan: moncontrol_protocol::PlanPreview, read: RawDeviceRead },
    /// `apply == false` (no HID write sent).
    DryRun { plan: moncontrol_protocol::PlanPreview, read: RawDeviceRead },
    /// `apply == true`: payload was sent once, waited, re-read stably, and verified.
    Applied { plan: moncontrol_protocol::PlanPreview, read: AppliedDeviceRead },
}

/// Error returned by [`HardwareTransport::execute_plan_tx`], preserving the active [`ExecutablePlan`]
/// if a write was sent and post-write verification read-back failed.
#[derive(Debug)]
pub enum PlanTxError {
    Hid(HidError),
    Refused(Refusal),
    PostWriteRead { model: ModelId, plan: Box<moncontrol_protocol::PlanPreview>, error: HidError },
    DeadlineExceeded,
}

/// Blocking HID transport interface driven exclusively from the daemon's worker thread.
pub trait HardwareTransport: Send + 'static {
    /// Opaque opened-device handle bound to the exact physical connection that produced a
    /// Panel Protect reminder event. Lives exclusively on the worker thread and is dropped
    /// immediately unless stored for an active pending reminder.
    type ReminderHandle;

    /// Every connected supported monitor. Never opens one, so the model is a USB candidate until
    /// the monitor has been opened.
    fn list(&self) -> Result<Vec<DeviceInfo>, HidError>;

    /// The model that `device`, just returned by [`list`](Self::list), reports itself. Opens the
    /// monitor only if this process hasn't identified it yet, so only call it on request, never
    /// from a background tick.
    fn identify(&self, device: &DeviceInfo) -> Result<ModelId, HidError>;

    fn read_device(&self, path: &str) -> Result<RawDeviceRead, HidError>;
    fn read_reports(&self, path: &str) -> Result<RawReportsRead, HidError>;

    /// Devices [`probe`](Self::probe) accepts, including monitors no model supports.
    fn probe_candidates(&self) -> Result<Vec<ProbeCandidate>, HidError> {
        Err(HidError::Unsupported)
    }

    /// Read a batch of settings by `CommandType`, whatever model the monitor reports.
    fn probe(&self, _path: &str, _ids: &[u16], _pause: bool) -> Result<ProbeBatch, HidError> {
        Err(HidError::Unsupported)
    }

    /// Execute `read_stable -> read_hdr -> plan_fn -> (optional apply + verify)` atomically
    /// on ONE opened handle and under ONE cross-process transaction guard.
    fn execute_plan_tx<F>(
        &self,
        path: &str,
        expected_serial: Option<&str>,
        apply: bool,
        deadline: Option<Instant>,
        plan_fn: F,
    ) -> Result<PlanTxOutcome, PlanTxError>
    where
        F: FnOnce(ModelId, &[u8], &[u8], Option<bool>) -> Result<ExecutablePlan, Refusal>;

    fn panel_protect_short(&self, path: &str, expected_serial: Option<&str>) -> Result<Option<Vec<u8>>, HidError>;

    /// Poll a monitor for a Panel Protect reminder, returning the raw input report bytes and
    /// the opened handle that produced them.
    fn poll_reminder(&self, path: &str) -> Result<(Vec<u8>, Self::ReminderHandle), HidError>;

    /// Send an explicit reminder reply directly on the exact opened handle returned by
    /// [`poll_reminder`](Self::poll_reminder) without reopening by path.
    fn send_reminder_reply_on(
        &self,
        handle: Self::ReminderHandle,
        event: ReminderEvent,
        reply: ReminderReply,
    ) -> Result<ReminderReplyOutcome, HidError>;
}

struct HeldEntry<M> {
    token: u64,
    refcount: usize,
    monitor: M,
}

struct HeldMonitorHandle<M> {
    path: String,
    token: u64,
    entries: Arc<Mutex<HashMap<String, HeldEntry<M>>>>,
}

impl<M> Drop for HeldMonitorHandle<M> {
    fn drop(&mut self) {
        let mut map = self.entries.lock().unwrap_or_else(|p| p.into_inner());
        let should_remove = match map.get_mut(&self.path) {
            Some(entry) if entry.token == self.token => {
                entry.refcount = entry.refcount.saturating_sub(1);
                entry.refcount == 0
            }
            _ => false,
        };
        if should_remove {
            map.remove(&self.path);
        }
    }
}

/// Per-path pool of open monitor handles retained only while a Panel Protect reminder
/// is pending on that path.
///
/// On macOS, `hidapi` opens `IOHIDDevice` with exclusive access (`kIOHIDOptionsTypeSeizeDevice`),
/// so reopening a path while a pending reminder holds its handle fails with `0xE00002C5`.
/// Reusing the already-open handle avoids exclusive-open contention while preserving
/// handle-binding safety via monotonic per-entry tokens:
/// * Idle paths hold zero handles (ephemeral opens are dropped immediately).
/// * When a reminder is pending, `refcount >= 1` keeps that exact handle open.
/// * Any fatal transport error evicts the dead entry immediately so disconnected handles
///   are closed and cannot be reused.
/// * Sending a reminder reply requires an exact `(path, token)` match in the pool; if the
///   entry was evicted or replaced (higher token), it fails with `NotFound` and zero sends.
struct HeldMonitorPool<M> {
    entries: Arc<Mutex<HashMap<String, HeldEntry<M>>>>,
    next_token: AtomicU64,
}

impl<M> Default for HeldMonitorPool<M> {
    fn default() -> Self {
        Self::new()
    }
}

impl<M> HeldMonitorPool<M> {
    fn new() -> Self {
        Self { entries: Arc::new(Mutex::new(HashMap::new())), next_token: AtomicU64::new(1) }
    }

    /// Run `op` against an already-held monitor for `path` (reusing the exclusive handle),
    /// or open a temporary monitor just for this call when no reminder is pending on `path`.
    ///
    /// Evicts a held entry immediately if `should_evict` reports a fatal transport error.
    fn with_monitor<R, E>(
        &self,
        path: &str,
        open: impl FnOnce(&str) -> Result<M, E>,
        op: impl FnOnce(&M) -> Result<R, E>,
        should_evict: impl FnOnce(&E) -> bool,
    ) -> Result<R, E> {
        let mut map = self.entries.lock().unwrap_or_else(|p| p.into_inner());
        if let Some(entry) = map.get(path) {
            let res = op(&entry.monitor);
            if let Err(ref err) = res
                && should_evict(err)
            {
                map.remove(path);
            }
            return res;
        }
        drop(map);
        let monitor = open(path)?;
        op(&monitor)
    }

    /// The model the monitor at `device`'s path reported when it was opened, through the handle a
    /// pending reminder holds, if any. `NotFound` if another monitor has taken the path.
    fn identify(
        &self,
        device: &DeviceInfo,
        open: impl FnOnce(&str) -> Result<M, HidError>,
        info: impl FnOnce(&M) -> &DeviceInfo,
    ) -> Result<ModelId, HidError> {
        let op = |m: &M| {
            let opened = info(m);
            if opened.serial == device.serial { Ok(opened.model) } else { Err(HidError::NotFound) }
        };
        self.with_monitor(&device.path, open, op, is_fatal_hid_error)
    }

    /// Run `op` on the monitor a pending reminder holds for `path`, or return `None`.
    fn with_held<R, E>(
        &self,
        path: &str,
        op: impl FnOnce(&M) -> Result<R, E>,
        should_evict: impl FnOnce(&E) -> bool,
    ) -> Option<Result<R, E>> {
        let mut map = self.entries.lock().unwrap_or_else(|p| p.into_inner());
        let res = op(&map.get(path)?.monitor);
        if let Err(ref err) = res
            && should_evict(err)
        {
            map.remove(path);
        }
        Some(res)
    }

    /// Poll a monitor for a Panel Protect reminder, reusing any held handle for `path`
    /// (incrementing `refcount`) or opening a new handle and inserting it with `refcount = 1`.
    ///
    /// Dropping the returned [`HeldMonitorHandle`] decrements `refcount` and closes the
    /// handle immediately when `refcount` reaches 0 (zero idle handle retention).
    fn poll_with<R, E>(
        &self,
        path: &str,
        open: impl FnOnce(&str) -> Result<M, E>,
        poll: impl FnOnce(&M) -> Result<R, E>,
        should_evict: impl FnOnce(&E) -> bool,
    ) -> Result<(R, HeldMonitorHandle<M>), E> {
        let mut map = self.entries.lock().unwrap_or_else(|p| p.into_inner());
        if let Some(entry) = map.get_mut(path) {
            match poll(&entry.monitor) {
                Ok(raw) => {
                    entry.refcount += 1;
                    let token = entry.token;
                    return Ok((
                        raw,
                        HeldMonitorHandle { path: path.to_owned(), token, entries: Arc::clone(&self.entries) },
                    ));
                }
                Err(err) => {
                    if should_evict(&err) {
                        map.remove(path);
                    }
                    return Err(err);
                }
            }
        }

        let monitor = open(path)?;
        let raw = poll(&monitor)?;
        let token = self.next_token.fetch_add(1, Ordering::Relaxed);
        map.insert(path.to_owned(), HeldEntry { token, refcount: 1, monitor });
        Ok((raw, HeldMonitorHandle { path: path.to_owned(), token, entries: Arc::clone(&self.entries) }))
    }

    /// Execute `op` directly on the exact open handle bound to `handle`, requiring an exact
    /// `(path, token)` match. Consumes `handle` so `Drop` releases its refcount afterwards.
    fn reply_on<R, E>(
        &self,
        handle: HeldMonitorHandle<M>,
        not_found: impl FnOnce() -> E,
        op: impl FnOnce(&M) -> Result<R, E>,
        should_evict: impl FnOnce(&E) -> bool,
    ) -> Result<R, E> {
        let res = {
            let mut map = self.entries.lock().unwrap_or_else(|p| p.into_inner());
            match map.get(&handle.path) {
                Some(entry) if entry.token == handle.token => {
                    let res = op(&entry.monitor);
                    if let Err(ref err) = res
                        && should_evict(err)
                    {
                        map.remove(&handle.path);
                    }
                    res
                }
                _ => Err(not_found()),
            }
        };
        drop(handle);
        res
    }
}

/// Opened HID monitor handle token bound to one pending Panel Protect reminder.
pub struct HidReminderHandle(HeldMonitorHandle<Monitor>);

/// Production HID transport backed by [`moncontrol_hid`].
///
/// Keeps an open handle cached per path only while a Panel Protect reminder is pending on
/// that path (avoiding macOS exclusive-seize `0xE00002C5` contention while still ensuring
/// replaced monitors on a reused USB path can never receive stale replies). Idle paths open
/// and close a handle per operation.
#[derive(Default)]
pub struct HidTransport {
    pool: HeldMonitorPool<Monitor>,
}

impl HidTransport {
    pub fn new() -> Self {
        Self::default()
    }
}

impl fmt::Debug for HidTransport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("HidTransport").finish_non_exhaustive()
    }
}

fn is_fatal_hid_error(err: &HidError) -> bool {
    matches!(err, HidError::Hid(_) | HidError::NotFound)
}

enum SerialChecked<E> {
    SerialMismatch,
    Inner(E),
}

fn check_expected_serial(actual: Option<&str>, expected: Option<&str>) -> Result<(), HidError> {
    if let Some(exp) = expected
        && actual != Some(exp)
    {
        return Err(HidError::NotFound);
    }
    Ok(())
}

impl HardwareTransport for HidTransport {
    type ReminderHandle = HidReminderHandle;

    fn list(&self) -> Result<Vec<DeviceInfo>, HidError> {
        moncontrol_hid::list()
    }

    fn identify(&self, device: &DeviceInfo) -> Result<ModelId, HidError> {
        if let Some(model) = moncontrol_hid::identified_model(device) {
            return Ok(model);
        }
        self.pool.identify(device, |p| Monitor::open(Some(p)), |m| &m.info)
    }

    fn read_device(&self, path: &str) -> Result<RawDeviceRead, HidError> {
        self.pool.with_monitor(
            path,
            |p| Monitor::open(Some(p)),
            |m| {
                if let ModelId::Short(short) = m.model {
                    let (values, status) = m.read_reports()?;
                    return Ok(RawDeviceRead { info: m.info.clone(), hdr: short.hdr(&values), values, status });
                }
                let (values, status, hdr) = m.transaction(|tx| {
                    let (v, s) = tx.read_stable()?;
                    let h = tx.read_hdr()?;
                    Ok((v.to_vec(), s.to_vec(), Some(h)))
                })?;
                Ok(RawDeviceRead { info: m.info.clone(), values, status, hdr })
            },
            is_fatal_hid_error,
        )
    }

    fn read_reports(&self, path: &str) -> Result<RawReportsRead, HidError> {
        self.pool.with_monitor(
            path,
            |p| Monitor::open(Some(p)),
            |m| {
                let (values, status) = m.read_reports()?;
                Ok(RawReportsRead { info: m.info.clone(), values, status })
            },
            is_fatal_hid_error,
        )
    }

    fn probe_candidates(&self) -> Result<Vec<ProbeCandidate>, HidError> {
        moncontrol_hid::probe_candidates()
    }

    fn probe(&self, path: &str, ids: &[u16], pause: bool) -> Result<ProbeBatch, HidError> {
        // A pending reminder holds the path's only handle on macOS, so read through that one.
        let held = self.pool.with_held(path, |m| m.probe(ids, pause), is_fatal_hid_error);
        held.unwrap_or_else(|| moncontrol_hid::probe(path, ids, pause))
    }

    fn execute_plan_tx<F>(
        &self,
        path: &str,
        expected_serial: Option<&str>,
        apply: bool,
        deadline: Option<Instant>,
        plan_fn: F,
    ) -> Result<PlanTxOutcome, PlanTxError>
    where
        F: FnOnce(ModelId, &[u8], &[u8], Option<bool>) -> Result<ExecutablePlan, Refusal>,
    {
        if deadline.is_some_and(|d| Instant::now() >= d) {
            return Err(PlanTxError::DeadlineExceeded);
        }
        self.pool
            .with_monitor(
                path,
                |p| Monitor::open(Some(p)).map_err(|e| SerialChecked::Inner(PlanTxError::Hid(e))),
                |m| {
                    if check_expected_serial(m.info.serial.as_deref(), expected_serial).is_err() {
                        return Err(SerialChecked::SerialMismatch);
                    }
                    m.transaction(|tx| -> Result<Result<PlanTxOutcome, PlanTxError>, HidError> {
                        if deadline.is_some_and(|d| Instant::now() >= d) {
                            return Ok(Err(PlanTxError::DeadlineExceeded));
                        }
                        if matches!(tx.model(), ModelId::Short(_)) {
                            return Ok(Err(PlanTxError::Refused(Refusal::ReadOnlyModel { model: tx.model() })));
                        }
                        let (values, status) = tx.read_stable()?;
                        let hdr = match tx.read_hdr() {
                            Ok(h) => Some(h),
                            Err(HidError::BadResponse { what: "HDR", .. }) => None,
                            Err(e) => return Err(e),
                        };
                        let values_vec = values.to_vec();
                        let status_vec = status.to_vec();

                        let plan = match plan_fn(tx.model(), &values_vec, &status_vec, hdr) {
                            Ok(p) => p,
                            Err(refusal) => return Ok(Err(PlanTxError::Refused(refusal))),
                        };

                        let pre_read =
                            RawDeviceRead { info: tx.info().clone(), values: values_vec, status: status_vec, hdr };

                        if plan.wire_changes.is_empty() {
                            return Ok(Ok(PlanTxOutcome::NoChange { plan: plan.into_preview(), read: pre_read }));
                        }

                        if !apply {
                            return Ok(Ok(PlanTxOutcome::DryRun { plan: plan.into_preview(), read: pre_read }));
                        }

                        // Re-check deadline right before transmitting so expired queued/slow requests
                        // send zero bytes.
                        if deadline.is_some_and(|d| Instant::now() >= d) {
                            return Ok(Err(PlanTxError::DeadlineExceeded));
                        }

                        let applied = match tx.apply(&plan) {
                            Ok(a) => a,
                            Err(err @ HidError::PostWriteRead(_)) => {
                                return Ok(Err(PlanTxError::PostWriteRead {
                                    model: tx.model(),
                                    plan: Box::new(plan.into_preview()),
                                    error: err,
                                }));
                            }
                            Err(err) => return Err(err),
                        };

                        Ok(Ok(PlanTxOutcome::Applied {
                            plan: plan.into_preview(),
                            read: AppliedDeviceRead::from_readback(tx.info().clone(), applied, tx.read_hdr()),
                        }))
                    })
                    .map_err(|e| SerialChecked::Inner(PlanTxError::Hid(e)))?
                    .map_err(SerialChecked::Inner)
                },
                |err| {
                    matches!(
                        err,
                        SerialChecked::Inner(
                            PlanTxError::Hid(h) | PlanTxError::PostWriteRead { error: h, .. }
                        ) if is_fatal_hid_error(h)
                    )
                },
            )
            .map_err(|err| match err {
                SerialChecked::SerialMismatch => PlanTxError::Hid(HidError::NotFound),
                SerialChecked::Inner(inner) => inner,
            })
    }

    fn panel_protect_short(&self, path: &str, expected_serial: Option<&str>) -> Result<Option<Vec<u8>>, HidError> {
        self.pool
            .with_monitor(
                path,
                |p| Monitor::open(Some(p)).map_err(SerialChecked::Inner),
                |m| {
                    if check_expected_serial(m.info.serial.as_deref(), expected_serial).is_err() {
                        return Err(SerialChecked::SerialMismatch);
                    }
                    m.panel_protect_short().map_err(SerialChecked::Inner)
                },
                |err| matches!(err, SerialChecked::Inner(h) if is_fatal_hid_error(h)),
            )
            .map_err(|err| match err {
                SerialChecked::SerialMismatch => HidError::NotFound,
                SerialChecked::Inner(inner) => inner,
            })
    }

    fn poll_reminder(&self, path: &str) -> Result<(Vec<u8>, Self::ReminderHandle), HidError> {
        let (raw, handle) =
            self.pool.poll_with(path, |p| Monitor::open(Some(p)), Monitor::poll_reminder, is_fatal_hid_error)?;
        Ok((raw, HidReminderHandle(handle)))
    }

    fn send_reminder_reply_on(
        &self,
        handle: Self::ReminderHandle,
        event: ReminderEvent,
        reply: ReminderReply,
    ) -> Result<ReminderReplyOutcome, HidError> {
        self.pool.reply_on(handle.0, || HidError::NotFound, |m| m.send_reminder_reply(event, reply), is_fatal_hid_error)
    }
}

#[cfg(test)]
type StubListHook = Box<dyn Fn() -> Result<Vec<DeviceInfo>, HidError> + Send>;
#[cfg(test)]
type StubExecutePlanTxHook =
    Box<dyn Fn(&str, Option<&str>, bool, Option<Instant>) -> Result<PlanTxOutcome, PlanTxError> + Send>;

#[cfg(test)]
pub(crate) struct StubTransport {
    list_fn: StubListHook,
    execute_plan_tx_fn: StubExecutePlanTxHook,
}

#[cfg(test)]
impl Default for StubTransport {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
impl StubTransport {
    pub(crate) fn new() -> Self {
        Self {
            list_fn: Box::new(|| Ok(Vec::new())),
            execute_plan_tx_fn: Box::new(|_, _, _, _| Err(PlanTxError::Hid(HidError::Unsupported))),
        }
    }

    pub(crate) fn with_list(mut self, f: impl Fn() -> Result<Vec<DeviceInfo>, HidError> + Send + 'static) -> Self {
        self.list_fn = Box::new(f);
        self
    }

    pub(crate) fn with_execute_plan_tx(
        mut self,
        f: impl Fn(&str, Option<&str>, bool, Option<Instant>) -> Result<PlanTxOutcome, PlanTxError> + Send + 'static,
    ) -> Self {
        self.execute_plan_tx_fn = Box::new(f);
        self
    }
}

#[cfg(test)]
impl HardwareTransport for StubTransport {
    type ReminderHandle = ();

    fn list(&self) -> Result<Vec<DeviceInfo>, HidError> {
        (self.list_fn)()
    }

    fn identify(&self, device: &DeviceInfo) -> Result<ModelId, HidError> {
        Ok(device.model)
    }

    fn read_device(&self, _path: &str) -> Result<RawDeviceRead, HidError> {
        Err(HidError::Unsupported)
    }

    fn read_reports(&self, _path: &str) -> Result<RawReportsRead, HidError> {
        Err(HidError::Unsupported)
    }

    fn execute_plan_tx<F>(
        &self,
        path: &str,
        expected_serial: Option<&str>,
        apply: bool,
        deadline: Option<Instant>,
        _plan_fn: F,
    ) -> Result<PlanTxOutcome, PlanTxError>
    where
        F: FnOnce(ModelId, &[u8], &[u8], Option<bool>) -> Result<ExecutablePlan, Refusal>,
    {
        (self.execute_plan_tx_fn)(path, expected_serial, apply, deadline)
    }

    fn panel_protect_short(&self, _path: &str, _expected_serial: Option<&str>) -> Result<Option<Vec<u8>>, HidError> {
        Err(HidError::Unsupported)
    }

    fn poll_reminder(&self, _path: &str) -> Result<(Vec<u8>, Self::ReminderHandle), HidError> {
        Err(HidError::Unsupported)
    }

    fn send_reminder_reply_on(
        &self,
        _handle: Self::ReminderHandle,
        _event: ReminderEvent,
        _reply: ReminderReply,
    ) -> Result<ReminderReplyOutcome, HidError> {
        Err(HidError::Unsupported)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum MockErr {
        Fatal,
        Transient,
        SerialMismatch,
        NotFound,
    }

    fn is_fatal(e: &MockErr) -> bool {
        matches!(e, MockErr::Fatal | MockErr::NotFound)
    }

    struct MockMonitor {
        instance_id: usize,
        serial: &'static str,
        reads: Arc<AtomicUsize>,
        polls: Arc<AtomicUsize>,
        replies: Arc<AtomicUsize>,
        drops: Arc<AtomicUsize>,
    }

    impl Drop for MockMonitor {
        fn drop(&mut self) {
            self.drops.fetch_add(1, Ordering::SeqCst);
        }
    }

    struct MockFactory {
        next_id: AtomicUsize,
        opens: AtomicUsize,
        drops: Arc<AtomicUsize>,
    }

    impl MockFactory {
        fn new() -> Self {
            Self { next_id: AtomicUsize::new(1), opens: AtomicUsize::new(0), drops: Arc::new(AtomicUsize::new(0)) }
        }

        fn open(&self, serial: &'static str) -> MockMonitor {
            self.opens.fetch_add(1, Ordering::SeqCst);
            let id = self.next_id.fetch_add(1, Ordering::SeqCst);
            MockMonitor {
                instance_id: id,
                serial,
                reads: Arc::new(AtomicUsize::new(0)),
                polls: Arc::new(AtomicUsize::new(0)),
                replies: Arc::new(AtomicUsize::new(0)),
                drops: Arc::clone(&self.drops),
            }
        }

        fn open_count(&self) -> usize {
            self.opens.load(Ordering::SeqCst)
        }

        fn drop_count(&self) -> usize {
            self.drops.load(Ordering::SeqCst)
        }
    }

    #[test]
    fn idle_poll_and_drop_closes_handle_immediately() {
        let pool = HeldMonitorPool::<MockMonitor>::new();
        let factory = MockFactory::new();

        let (id, handle) = pool
            .poll_with(
                "/dev/mpg322ur_qd_oled_x24-0",
                |_| Ok::<_, MockErr>(factory.open("SN001")),
                |m| {
                    m.polls.fetch_add(1, Ordering::SeqCst);
                    Ok(m.instance_id)
                },
                is_fatal,
            )
            .unwrap();
        assert_eq!(id, 1);
        assert_eq!(factory.open_count(), 1);
        assert_eq!(factory.drop_count(), 0);
        assert_eq!(pool.entries.lock().unwrap().len(), 1);

        // Dropping the temporary handle when no reminder is pending closes the handle immediately.
        drop(handle);
        assert_eq!(factory.drop_count(), 1);
        assert!(pool.entries.lock().unwrap().is_empty());

        // Idle read opens ephemeral handle and closes it immediately.
        let read_id = pool
            .with_monitor(
                "/dev/mpg322ur_qd_oled_x24-0",
                |_| Ok::<_, MockErr>(factory.open("SN001")),
                |m| {
                    m.reads.fetch_add(1, Ordering::SeqCst);
                    Ok(m.instance_id)
                },
                is_fatal,
            )
            .unwrap();
        assert_eq!(read_id, 2);
        assert_eq!(factory.open_count(), 2);
        assert_eq!(factory.drop_count(), 2);
        assert!(pool.entries.lock().unwrap().is_empty());
    }

    #[test]
    fn identifying_a_monitor_uses_the_handle_a_pending_reminder_holds() {
        let candidate = DeviceInfo {
            path: "/dev/shared-usb-id".into(),
            serial: Some("SN001".into()),
            product: None,
            model: ModelId::Mpg322urQdOledX24,
        };
        let opened = DeviceInfo { model: ModelId::Mpg271qrQdOledX50, ..candidate.clone() };
        let pool = HeldMonitorPool::<DeviceInfo>::new();
        // Opening again fails while the handle is held, as on macOS.
        let exclusive = |_: &str| -> Result<DeviceInfo, HidError> { panic!("the monitor is already open") };

        let hold = || pool.poll_with(&candidate.path, |_| Ok::<_, HidError>(opened.clone()), |_| Ok(()), |_| false);
        let (_, handle) = hold().unwrap();
        assert_eq!(pool.identify(&candidate, exclusive, |m| m).unwrap(), opened.model);
        assert_eq!(pool.entries.lock().unwrap().len(), 1, "the reminder keeps its handle");

        // Another monitor on the same path is not taken for the one the reminder came from.
        let replaced = DeviceInfo { serial: Some("SN002".into()), ..candidate.clone() };
        assert!(matches!(pool.identify(&replaced, exclusive, |m| m), Err(HidError::NotFound)));
        drop(handle);

        // Without a reminder the monitor is opened for this call only.
        assert_eq!(pool.identify(&candidate, |_| Ok(opened.clone()), |m| m).unwrap(), opened.model);
        assert!(pool.entries.lock().unwrap().is_empty());
    }

    #[test]
    fn active_pending_reuses_handle_across_polls_reads_and_reply() {
        let pool = HeldMonitorPool::<MockMonitor>::new();
        let factory = MockFactory::new();

        // 1. Initial poll detects a reminder and keeps `active_handle` alive (refcount = 1).
        let (first_id, active_handle) = pool
            .poll_with(
                "/dev/mpg322ur_qd_oled_x24-0",
                |_| Ok::<_, MockErr>(factory.open("SN001")),
                |m| {
                    m.polls.fetch_add(1, Ordering::SeqCst);
                    Ok(m.instance_id)
                },
                is_fatal,
            )
            .unwrap();
        assert_eq!(first_id, 1);
        assert_eq!(factory.open_count(), 1);
        assert_eq!(pool.entries.lock().unwrap()["/dev/mpg322ur_qd_oled_x24-0"].refcount, 1);

        // 2. Subsequent 1s poll reuses the exact same handle without reopening (refcount 1 -> 2 -> 1).
        let (second_id, temp_handle) = pool
            .poll_with(
                "/dev/mpg322ur_qd_oled_x24-0",
                |_| panic!("must reuse held handle instead of reopening"),
                |m| {
                    m.polls.fetch_add(1, Ordering::SeqCst);
                    Ok(m.instance_id)
                },
                is_fatal,
            )
            .unwrap();
        assert_eq!(second_id, 1);
        assert_eq!(factory.open_count(), 1);
        assert_eq!(pool.entries.lock().unwrap()["/dev/mpg322ur_qd_oled_x24-0"].refcount, 2);
        drop(temp_handle);
        assert_eq!(factory.drop_count(), 0);
        assert_eq!(pool.entries.lock().unwrap()["/dev/mpg322ur_qd_oled_x24-0"].refcount, 1);

        // A probe reads through the held handle too, and opens its own only without one.
        assert_eq!(pool.with_held("/dev/mpg322ur_qd_oled_x24-0", |m| Ok(m.instance_id), is_fatal), Some(Ok(1)));
        assert!(pool.with_held("/dev/other", |m| Ok(m.instance_id), is_fatal).is_none());

        // 3. UI refresh / CLI read / CLI write reuses the exact same handle without reopening.
        let read_id = pool
            .with_monitor(
                "/dev/mpg322ur_qd_oled_x24-0",
                |_| panic!("must reuse held handle instead of reopening"),
                |m| {
                    m.reads.fetch_add(1, Ordering::SeqCst);
                    Ok(m.instance_id)
                },
                is_fatal,
            )
            .unwrap();
        assert_eq!(read_id, 1);
        assert_eq!(factory.open_count(), 1);

        // 4. Transient error or serial mismatch must NOT evict the live held handle.
        let transient: Result<(), MockErr> = pool.with_monitor(
            "/dev/mpg322ur_qd_oled_x24-0",
            |_| panic!("must reuse held handle"),
            |_| Err(MockErr::Transient),
            is_fatal,
        );
        assert_eq!(transient, Err(MockErr::Transient));
        let serial_err: Result<(), MockErr> = pool.with_monitor(
            "/dev/mpg322ur_qd_oled_x24-0",
            |_| panic!("must reuse held handle"),
            |m| {
                if m.serial != "WRONG" { Err(MockErr::SerialMismatch) } else { Ok(()) }
            },
            is_fatal,
        );
        assert_eq!(serial_err, Err(MockErr::SerialMismatch));
        assert_eq!(factory.drop_count(), 0);
        assert_eq!(pool.entries.lock().unwrap()["/dev/mpg322ur_qd_oled_x24-0"].refcount, 1);

        // 5. Sending the reply uses the exact same open handle and closes it upon completion.
        let replied_id = pool
            .reply_on(
                active_handle,
                || MockErr::NotFound,
                |m| {
                    m.replies.fetch_add(1, Ordering::SeqCst);
                    Ok(m.instance_id)
                },
                is_fatal,
            )
            .unwrap();
        assert_eq!(replied_id, 1);
        assert_eq!(factory.open_count(), 1);
        assert_eq!(factory.drop_count(), 1);
        assert!(pool.entries.lock().unwrap().is_empty());
    }

    #[test]
    fn fatal_error_evicts_handle_and_blocks_stale_reply_on_replacement_monitor() {
        let pool = HeldMonitorPool::<MockMonitor>::new();
        let factory = MockFactory::new();

        // 1. Monitor A opens with token 1 and holds an active pending reminder.
        let (id_a, stale_handle) = pool
            .poll_with(
                "/dev/mpg322ur_qd_oled_x24-0",
                |_| Ok::<_, MockErr>(factory.open("SN-A")),
                |m| Ok(m.instance_id),
                is_fatal,
            )
            .unwrap();
        assert_eq!(id_a, 1);
        assert_eq!(factory.drop_count(), 0);

        // 2. Monitor A disconnects -> next HID op hits fatal error and immediately evicts token 1.
        let read_err: Result<(), MockErr> = pool.with_monitor(
            "/dev/mpg322ur_qd_oled_x24-0",
            |_| panic!("should attempt existing held monitor first"),
            |_| Err(MockErr::Fatal),
            is_fatal,
        );
        assert_eq!(read_err, Err(MockErr::Fatal));
        assert_eq!(factory.drop_count(), 1);
        assert!(pool.entries.lock().unwrap().is_empty());

        // 3. Replacement Monitor B plugs into the exact same USB path -> gets token 2.
        let b_replies = Arc::new(AtomicUsize::new(0));
        let (id_b, handle_b) = pool
            .poll_with(
                "/dev/mpg322ur_qd_oled_x24-0",
                |_| {
                    let mut m = factory.open("SN-B");
                    m.replies = Arc::clone(&b_replies);
                    Ok::<_, MockErr>(m)
                },
                |m| Ok(m.instance_id),
                is_fatal,
            )
            .unwrap();
        assert_eq!(id_b, 2);
        assert_eq!(factory.open_count(), 2);

        // 4. Stale reply bound to Monitor A (token 1) MUST fail with NotFound and send ZERO
        //    bytes to Monitor B, AND dropping `stale_handle` must leave Monitor B intact.
        let stale_res = pool.reply_on(
            stale_handle,
            || MockErr::NotFound,
            |m| {
                m.replies.fetch_add(1, Ordering::SeqCst);
                Ok(m.instance_id)
            },
            is_fatal,
        );
        assert_eq!(stale_res, Err(MockErr::NotFound));
        assert_eq!(b_replies.load(Ordering::SeqCst), 0);
        assert_eq!(factory.drop_count(), 1);
        assert_eq!(pool.entries.lock().unwrap()["/dev/mpg322ur_qd_oled_x24-0"].refcount, 1);

        // 5. Monitor B's own handle still works and cleans up on reply.
        let b_res = pool
            .reply_on(
                handle_b,
                || MockErr::NotFound,
                |m| {
                    m.replies.fetch_add(1, Ordering::SeqCst);
                    Ok(m.instance_id)
                },
                is_fatal,
            )
            .unwrap();
        assert_eq!(b_res, 2);
        assert_eq!(b_replies.load(Ordering::SeqCst), 1);
        assert_eq!(factory.drop_count(), 2);
        assert!(pool.entries.lock().unwrap().is_empty());
    }

    #[test]
    fn superseded_event_keeps_open_handle_until_new_handle_drops() {
        let pool = HeldMonitorPool::<MockMonitor>::new();
        let factory = MockFactory::new();

        let (_, old_handle) = pool
            .poll_with(
                "/dev/mpg322ur_qd_oled_x24-0",
                |_| Ok::<_, MockErr>(factory.open("SN001")),
                |m| Ok(m.instance_id),
                is_fatal,
            )
            .unwrap();
        let (_, new_handle) = pool
            .poll_with(
                "/dev/mpg322ur_qd_oled_x24-0",
                |_| panic!("must reuse held handle"),
                |m| Ok(m.instance_id),
                is_fatal,
            )
            .unwrap();
        assert_eq!(pool.entries.lock().unwrap()["/dev/mpg322ur_qd_oled_x24-0"].refcount, 2);

        // Superseding drops the old handle while keeping refcount == 1 for the new handle.
        drop(old_handle);
        assert_eq!(factory.drop_count(), 0);
        assert_eq!(pool.entries.lock().unwrap()["/dev/mpg322ur_qd_oled_x24-0"].refcount, 1);

        let replied_id = pool.reply_on(new_handle, || MockErr::NotFound, |m| Ok(m.instance_id), is_fatal).unwrap();
        assert_eq!(replied_id, 1);
        assert_eq!(factory.drop_count(), 1);
        assert!(pool.entries.lock().unwrap().is_empty());
    }
}
