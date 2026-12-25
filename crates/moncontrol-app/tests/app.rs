//! The app's flows on the real engine, headless, against a fake device built from a synthetic
//! MPG 322UR QD-OLED X24 state. Writes go through the protocol planner exactly as on the device.

use moncontrol_app::cli_install::{CliInstallError, CliInstallStatus, CliInstaller, set_installer};
use moncontrol_app::device::{
    DeviceBackend, DeviceError, DeviceRead, DeviceTarget, ExperimentalSet, WriteOutcome, set_backend,
};
use moncontrol_app::notifications::{Notification, NotificationPermission, NotifierBackend, set_notifier};
use moncontrol_app::store::reminder_notification_id;
use moncontrol_app::{App, MainPreview, TrayPanelPreview};
use moncontrol_daemon::{
    DaemonDeviceRead, DaemonEvent, ExperimentalWrite, PendingReminder, ProbeBatch, ProbeCandidate, ProbeReply,
    ReminderClearReason,
};
use moncontrol_protocol::model::ModelId;
use moncontrol_protocol::plan::{Confirmation, Context, Reviewed};
use moncontrol_protocol::profiles::{ModeProfile, import_profile_backup};
use moncontrol_protocol::reminder::{ReminderEvent, ReminderReply};
use nsh_core::{DialogButtonStyle, Size, element::Root, platform::Os, prelude::px, time::Clock};
use nsh_engine::EngineConfig;
use nsh_testing::{DialogAnswer, Headless, MemoryStorage, windowed_root};
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, SystemTime};

#[path = "support/fixtures.rs"]
mod fixtures;

struct EventQueue {
    events: VecDeque<DaemonEvent>,
    closed: bool,
}

struct Gate {
    entered: Mutex<bool>,
    entered_cv: Condvar,
    released: Mutex<bool>,
    released_cv: Condvar,
}

impl Gate {
    fn new() -> Self {
        Self {
            entered: Mutex::new(false),
            entered_cv: Condvar::new(),
            released: Mutex::new(false),
            released_cv: Condvar::new(),
        }
    }
    fn wait_inside(&self) {
        {
            let mut e = self.entered.lock().unwrap();
            *e = true;
            self.entered_cv.notify_all();
        }
        let mut r = self.released.lock().unwrap();
        while !*r {
            r = self.released_cv.wait(r).unwrap();
        }
    }
    fn wait_until_entered(&self, timeout: Duration) -> bool {
        let mut e = self.entered.lock().unwrap();
        let deadline = std::time::Instant::now() + timeout;
        while !*e {
            let Some(rem) = deadline.checked_duration_since(std::time::Instant::now()) else {
                return false;
            };
            let (guard, res) = self.entered_cv.wait_timeout(e, rem).unwrap();
            e = guard;
            if res.timed_out() {
                return *e;
            }
        }
        true
    }
    fn release(&self) {
        let mut r = self.released.lock().unwrap();
        *r = true;
        self.released_cv.notify_all();
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Experiment {
    Works,
    /// Acknowledged, but the value stays.
    Ignored,
    Unverified,
}

/// A monitor in memory: writes are planned by the protocol crate and their expected values
/// become the new state.
struct FakeBackend {
    state: Mutex<(Vec<u8>, Vec<u8>)>,
    writes: AtomicUsize,
    written_offsets: Mutex<Vec<Vec<usize>>>,
    write_targets: Mutex<Vec<Option<DeviceTarget>>>,
    ipc_owner: AtomicBool,
    enable_error: Mutex<Option<DeviceError>>,
    enable_true_gate: Mutex<Option<Arc<Gate>>>,
    enable_calls: Mutex<Vec<bool>>,
    pause_calls: AtomicUsize,
    reply_error_once: Mutex<Option<DeviceError>>,
    replies: Mutex<Vec<(u64, String, ReminderEvent, ReminderReply)>>,
    dismissals: Mutex<Vec<u64>>,
    reply_accepted: AtomicBool,
    event_queue: Mutex<EventQueue>,
    event_cv: Condvar,
    hdr: AtomicBool,
    /// The SDR reports `set_hdr_reports(true)` replaced.
    sdr_saved: Mutex<Option<(Vec<u8>, Vec<u8>)>>,
    /// Auto-backup tests: a gate the next reads wait in, an error reads return, and whether the
    /// store may back this monitor's reads up (false like the debug demo monitor).
    read_gate: Mutex<Option<Arc<Gate>>>,
    read_error: Mutex<Option<DeviceError>>,
    backs_up: AtomicBool,
    /// A gate Panel Protect waits in, an error the next `set` returns (after counting its
    /// target), and the monitor's (path, serial).
    protect_gate: Mutex<Option<Arc<Gate>>>,
    set_error_once: Mutex<Option<DeviceError>>,
    protect_error_once: Mutex<Option<DeviceError>>,
    /// What becomes of experimental writes; every one asked, by setting and value.
    experiment: Mutex<Experiment>,
    experiments: Mutex<Vec<(String, i32)>>,
    /// The model `read` reports.
    model: Mutex<ModelId>,
    identity: Mutex<(String, Option<String>)>,
    /// Emit `DeviceUpdated` after each applied write, as the real daemon does.
    emit_updates: AtomicBool,
    /// A gate the next `set` waits in.
    set_gate: Mutex<Option<Arc<Gate>>>,
    /// Every `read` and `set` in order ("read", "set", "set-confirmed").
    calls: Mutex<Vec<&'static str>>,
    /// The next applied write reports a read-back mismatch at these offsets; with
    /// `transient_status_once`, that outcome's read also has DisplayHDR unavailable (status 26).
    mismatch_once: Mutex<Option<Vec<usize>>>,
    transient_status_once: AtomicBool,
    missing_post_write_hdr_once: AtomicBool,
    /// While above zero, `read` counts it down and fails with `NotFound` (the monitor re-enumerating).
    read_failures: AtomicUsize,
    /// The next `set` / `switch_mode` applies its plan, then fails with `Unverified`.
    unverified_once: AtomicBool,
    /// The next confirmed `switch_mode` fails with this before planning anything.
    switch_error_once: Mutex<Option<DeviceError>>,
    /// Change one value between dry-run and reviewed re-plan (without a UI refresh).
    switch_change_once: Mutex<Option<(usize, u8)>>,
    /// The next confirmed `switch_mode` applies its plan, then fails with `Timeout`.
    switch_timeout_after_apply_once: AtomicBool,
    /// What a diagnostic report finds, the model index it answers with, the error its next batch
    /// after the first returns, a gate the first batch waits in, and every batch asked for.
    candidates: Mutex<Vec<ProbeCandidate>>,
    probe_index: AtomicU64,
    probe_error: Mutex<Option<DeviceError>>,
    probe_gate: Mutex<Option<Arc<Gate>>>,
    probed: Mutex<Vec<(String, Vec<u16>)>>,
}

const MODEL: ModelId = ModelId::Mpg322urQdOledX24;
const SDR: Context = Context { hdr_active: Some(false) };

impl FakeBackend {
    fn new() -> Self {
        let (values, status) = fixtures::sdr();
        FakeBackend {
            state: Mutex::new((values, status)),
            writes: AtomicUsize::new(0),
            written_offsets: Mutex::new(Vec::new()),
            write_targets: Mutex::new(Vec::new()),
            ipc_owner: AtomicBool::new(true),
            enable_error: Mutex::new(None),
            enable_true_gate: Mutex::new(None),
            enable_calls: Mutex::new(Vec::new()),
            pause_calls: AtomicUsize::new(0),
            reply_error_once: Mutex::new(None),
            replies: Mutex::new(Vec::new()),
            dismissals: Mutex::new(Vec::new()),
            reply_accepted: AtomicBool::new(true),
            event_queue: Mutex::new(EventQueue { events: VecDeque::new(), closed: false }),
            event_cv: Condvar::new(),
            hdr: AtomicBool::new(false),
            sdr_saved: Mutex::new(None),
            read_gate: Mutex::new(None),
            read_error: Mutex::new(None),
            backs_up: AtomicBool::new(true),
            protect_gate: Mutex::new(None),
            set_error_once: Mutex::new(None),
            protect_error_once: Mutex::new(None),
            experiment: Mutex::new(Experiment::Works),
            experiments: Mutex::new(Vec::new()),
            model: Mutex::new(MODEL),
            identity: Mutex::new(("/fake/x24-0".into(), Some("SN001".into()))),
            emit_updates: AtomicBool::new(false),
            set_gate: Mutex::new(None),
            calls: Mutex::new(Vec::new()),
            mismatch_once: Mutex::new(None),
            transient_status_once: AtomicBool::new(false),
            missing_post_write_hdr_once: AtomicBool::new(false),
            read_failures: AtomicUsize::new(0),
            unverified_once: AtomicBool::new(false),
            switch_error_once: Mutex::new(None),
            switch_change_once: Mutex::new(None),
            switch_timeout_after_apply_once: AtomicBool::new(false),
            candidates: Mutex::new(vec![ProbeCandidate {
                path: "/fake/x24-0".into(),
                product: Some("MPG 322U X24".into()),
                vendor_id: 0x1462,
                product_id: 0x3FA4,
                interface: 0,
                msi: true,
            }]),
            probe_index: AtomicU64::new(142),
            probe_error: Mutex::new(None),
            probe_gate: Mutex::new(None),
            probed: Mutex::new(Vec::new()),
        }
    }
    fn set_hdr(&self, on: bool) {
        self.hdr.store(on, Ordering::SeqCst);
    }
    /// HDR as the monitor reports it: the synthetic HDR-on reports (an SDR status with HDR true
    /// would disagree, and every write would refuse as HDR-unknown); off restores the SDR ones.
    fn set_hdr_reports(&self, on: bool) {
        self.set_hdr_fixture(on.then(|| fixtures::hdr(false)));
    }
    fn set_hdr_fixture(&self, reports: Option<(Vec<u8>, Vec<u8>)>) {
        let on = reports.is_some();
        let mut saved = self.sdr_saved.lock().unwrap();
        let mut state = self.state.lock().unwrap();
        if let Some(hdr) = reports {
            saved.get_or_insert_with(|| std::mem::replace(&mut *state, hdr));
        } else if let Some(sdr) = saved.take() {
            *state = sdr;
        }
        self.hdr.store(on, Ordering::SeqCst);
    }
    fn ctx(&self) -> Context {
        Context { hdr_active: Some(self.hdr.load(Ordering::SeqCst)) }
    }
    fn write_count(&self) -> usize {
        self.writes.load(Ordering::SeqCst)
    }
    fn written_offsets(&self) -> Vec<Vec<usize>> {
        self.written_offsets.lock().unwrap().clone()
    }
    fn write_targets(&self) -> Vec<Option<DeviceTarget>> {
        self.write_targets.lock().unwrap().clone()
    }
    fn set_ipc_owner(&self, owner: bool) {
        self.ipc_owner.store(owner, Ordering::SeqCst);
    }
    fn set_enable_error(&self, err: Option<DeviceError>) {
        *self.enable_error.lock().unwrap() = err;
    }
    fn set_enable_true_gate(&self, gate: Option<Arc<Gate>>) {
        *self.enable_true_gate.lock().unwrap() = gate;
    }
    fn set_reply_error_once(&self, err: Option<DeviceError>) {
        *self.reply_error_once.lock().unwrap() = err;
    }
    fn enable_calls(&self) -> Vec<bool> {
        self.enable_calls.lock().unwrap().clone()
    }
    fn pause_calls(&self) -> usize {
        self.pause_calls.load(Ordering::SeqCst)
    }
    fn replies(&self) -> Vec<(u64, String, ReminderEvent, ReminderReply)> {
        self.replies.lock().unwrap().clone()
    }
    fn dismissals(&self) -> Vec<u64> {
        self.dismissals.lock().unwrap().clone()
    }
    fn set_reply_accepted(&self, accepted: bool) {
        self.reply_accepted.store(accepted, Ordering::SeqCst);
    }
    fn push_event(&self, ev: DaemonEvent) {
        let mut q = self.event_queue.lock().unwrap();
        q.events.push_back(ev);
        self.event_cv.notify_all();
    }
    fn set_raw_value_byte(&self, offset: usize, byte: u8) {
        self.state.lock().unwrap().0[offset] = byte;
    }
    fn set_raw_status_byte(&self, offset: usize, byte: u8) {
        self.state.lock().unwrap().1[offset] = byte;
    }
    fn snapshot(&self) -> DeviceRead {
        let (v, s) = self.state.lock().unwrap().clone();
        let (path, serial) = self.identity.lock().unwrap().clone();
        DeviceRead {
            path,
            serial,
            model: *self.model.lock().unwrap(),
            values: v,
            status: s,
            hdr: Some(self.hdr.load(Ordering::SeqCst)),
            product: Some("Fake".into()),
        }
    }
    fn daemon_read(&self) -> DaemonDeviceRead {
        let (v, s) = self.state.lock().unwrap().clone();
        let (path, serial) = self.identity.lock().unwrap().clone();
        DaemonDeviceRead {
            path,
            serial,
            product: Some("Fake".into()),
            model: *self.model.lock().unwrap(),
            values: v,
            status: s,
            hdr: Some(self.hdr.load(Ordering::SeqCst)),
        }
    }
    fn apply(&self, plan: moncontrol_protocol::Plan) -> WriteOutcome {
        if plan.wire_changes.is_empty() {
            return WriteOutcome::NoChange(self.snapshot());
        }
        let offsets: Vec<usize> = plan.wire_changes.iter().map(|c| c.offset).collect();
        self.written_offsets.lock().unwrap().push(offsets);
        self.writes.fetch_add(1, Ordering::SeqCst);
        self.state.lock().unwrap().0 = plan.expected_values.clone();
        if self.emit_updates.load(Ordering::SeqCst) {
            self.push_event(DaemonEvent::DeviceUpdated(self.daemon_read()));
        }
        if let Some(offsets) = self.mismatch_once.lock().unwrap().take() {
            let mut read = self.snapshot();
            if self.transient_status_once.swap(false, Ordering::SeqCst) {
                read.status[26] = b'0';
            }
            return WriteOutcome::Mismatch { read, offsets };
        }
        let mut read = self.snapshot();
        if self.missing_post_write_hdr_once.swap(false, Ordering::SeqCst) {
            read.hdr = None;
        }
        WriteOutcome::Applied(read)
    }
    fn apply_checked(&self, plan: moncontrol_protocol::Plan) -> Result<WriteOutcome, DeviceError> {
        let outcome = self.apply(plan);
        if self.unverified_once.swap(false, Ordering::SeqCst) {
            return Err(DeviceError::Unverified("read-back failed".into()));
        }
        Ok(outcome)
    }
    fn read_count(&self) -> usize {
        self.calls.lock().unwrap().iter().filter(|c| **c == "read").count()
    }
}

impl DeviceBackend for FakeBackend {
    fn probe_candidates(&self) -> Result<Vec<ProbeCandidate>, DeviceError> {
        Ok(self.candidates.lock().unwrap().clone())
    }
    fn probe(&self, path: &str, ids: &[u16], _: bool) -> Result<ProbeBatch, DeviceError> {
        let first = {
            let mut probed = self.probed.lock().unwrap();
            probed.push((path.to_owned(), ids.to_vec()));
            probed.len() == 1
        };
        if first {
            let gate = self.probe_gate.lock().unwrap().clone();
            if let Some(gate) = gate {
                gate.wait_inside();
            }
        } else if let Some(e) = self.probe_error.lock().unwrap().clone() {
            return Err(e);
        }
        Ok(ProbeBatch {
            model_index: Some(self.probe_index.load(Ordering::SeqCst) as u8),
            uart_version: Some(21),
            replies: ids.iter().map(|&id| ProbeReply { id, raw: b"malformed".to_vec() }).collect(),
            elapsed: Duration::from_millis(10),
        })
    }
    fn read(&self) -> Result<DeviceRead, DeviceError> {
        self.calls.lock().unwrap().push("read");
        if self.read_failures.load(Ordering::SeqCst) > 0 {
            self.read_failures.fetch_sub(1, Ordering::SeqCst);
            return Err(DeviceError::NotFound);
        }
        let gate = self.read_gate.lock().unwrap().clone();
        if let Some(gate) = gate {
            gate.wait_inside();
        }
        if let Some(e) = self.read_error.lock().unwrap().clone() {
            return Err(e);
        }
        Ok(self.snapshot())
    }
    fn set(
        &self,
        target: Option<&DeviceTarget>,
        id: &str,
        value: i32,
        reviewed: Option<&Reviewed>,
    ) -> Result<WriteOutcome, DeviceError> {
        self.write_targets.lock().unwrap().push(target.cloned());
        self.calls.lock().unwrap().push(if reviewed.is_some() { "set-confirmed" } else { "set" });
        if let Some(e) = self.set_error_once.lock().unwrap().take() {
            return Err(e);
        }
        let gate = self.set_gate.lock().unwrap().take();
        if let Some(gate) = gate {
            gate.wait_inside();
        }
        let (v, s) = self.state.lock().unwrap().clone();
        let confirmation = Confirmation::for_request(false, reviewed.copied(), true)?;
        let plan = MODEL.plan_set_with(&v, &s, self.ctx(), id, value, confirmation)?;
        self.apply_checked(plan)
    }
    fn switch_mode(
        &self,
        target: Option<&DeviceTarget>,
        profile: &ModeProfile,
        reviewed: Option<&Reviewed>,
    ) -> Result<WriteOutcome, DeviceError> {
        self.write_targets.lock().unwrap().push(target.cloned());
        if reviewed.is_some()
            && let Some(e) = self.switch_error_once.lock().unwrap().take()
        {
            return Err(e);
        }
        if reviewed.is_some()
            && let Some((offset, value)) = self.switch_change_once.lock().unwrap().take()
        {
            self.set_raw_value_byte(offset, value);
        }
        let (v, s) = self.state.lock().unwrap().clone();
        let confirmation = Confirmation::for_request(false, reviewed.copied(), true)?;
        let plan = MODEL.plan_switch_mode_with(&v, &s, self.ctx(), profile, confirmation)?;
        let outcome = self.apply_checked(plan)?;
        if reviewed.is_some() && self.switch_timeout_after_apply_once.swap(false, Ordering::SeqCst) {
            return Err(DeviceError::Timeout);
        }
        Ok(outcome)
    }
    fn experimental_set(
        &self,
        _: &DeviceTarget,
        model: ModelId,
        id: &str,
        value: i32,
        from_mode: &str,
    ) -> Result<ExperimentalSet, DeviceError> {
        self.experiments.lock().unwrap().push((id.to_owned(), value));
        assert_eq!(model, *self.model.lock().unwrap());
        let ModelId::Short(m) = *self.model.lock().unwrap() else { return Err(DeviceError::Unsupported) };
        let mut state = self.state.lock().unwrap();
        let write = m.plan_experimental(&state.0, id, value, from_mode)?;
        let before = state.0.clone();
        let experiment = *self.experiment.lock().unwrap();
        if experiment != Experiment::Ignored {
            let frame = write.frame();
            *state.0.as_chunks_mut::<11>().0.iter_mut().find(|c| c[..7] == frame[..7]).unwrap() = frame;
        }
        if experiment == Experiment::Unverified {
            return Err(DeviceError::Unverified("no answer".into()));
        }
        let done = ExperimentalWrite {
            from: write.from(),
            to: value,
            read_back: write.read_back(&state.0),
            acknowledged: true,
            unexpected: write.unexpected(&before, &state.0),
        };
        drop(state);
        Ok(ExperimentalSet { write: done, read: Some(self.snapshot()) })
    }
    fn panel_protect(&self, target: Option<&DeviceTarget>) -> Result<(), DeviceError> {
        let gate = self.protect_gate.lock().unwrap().clone();
        if let Some(gate) = gate {
            gate.wait_inside();
        }
        if let Some(e) = self.protect_error_once.lock().unwrap().take() {
            return Err(e);
        }
        self.write_targets.lock().unwrap().push(target.cloned());
        self.writes.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }
    fn backs_up_profiles(&self) -> bool {
        self.backs_up.load(Ordering::SeqCst)
    }
    fn is_ipc_owner(&self) -> bool {
        self.ipc_owner.load(Ordering::SeqCst)
    }
    fn set_reminders_enabled(&self, enabled: bool) -> Result<(), DeviceError> {
        if enabled {
            if let Some(gate) = self.enable_true_gate.lock().unwrap().take() {
                gate.wait_inside();
            }
            if let Some(err) = self.enable_error.lock().unwrap().clone() {
                return Err(err);
            }
        }
        self.enable_calls.lock().unwrap().push(enabled);
        Ok(())
    }
    fn pause_reminder_polling(&self) -> Result<(), DeviceError> {
        self.pause_calls.fetch_add(1, Ordering::SeqCst);
        self.enable_calls.lock().unwrap().push(false);
        Ok(())
    }
    fn reply_reminder(
        &self,
        id: u64,
        device_path: &str,
        event: ReminderEvent,
        reply: ReminderReply,
    ) -> Result<bool, DeviceError> {
        if let Some(err) = self.reply_error_once.lock().unwrap().take() {
            return Err(err);
        }
        self.replies.lock().unwrap().push((id, device_path.to_owned(), event, reply));
        Ok(self.reply_accepted.load(Ordering::SeqCst))
    }
    fn dismiss_reminder(&self, id: u64) -> Result<(), DeviceError> {
        self.dismissals.lock().unwrap().push(id);
        Ok(())
    }
    fn next_event(&self) -> Option<DaemonEvent> {
        let mut q = self.event_queue.lock().unwrap();
        loop {
            if let Some(ev) = q.events.pop_front() {
                return Some(ev);
            }
            if q.closed {
                return None;
            }
            q = self.event_cv.wait(q).unwrap();
        }
    }
    fn shutdown(&self) {
        let mut q = self.event_queue.lock().unwrap();
        q.closed = true;
        self.event_cv.notify_all();
    }
}

struct PressQueue {
    presses: VecDeque<String>,
    closed: bool,
}

struct FakeNotifier {
    permission: Mutex<NotificationPermission>,
    request_permission: Mutex<NotificationPermission>,
    request_gate: Mutex<Option<Arc<Gate>>>,
    show_result: AtomicBool,
    shown: Mutex<Vec<Notification>>,
    closed: Mutex<Vec<String>>,
    press_queue: Mutex<PressQueue>,
    press_cv: Condvar,
}

impl FakeNotifier {
    fn new(perm: NotificationPermission) -> Self {
        Self {
            permission: Mutex::new(perm),
            request_permission: Mutex::new(perm),
            request_gate: Mutex::new(None),
            show_result: AtomicBool::new(true),
            shown: Mutex::new(Vec::new()),
            closed: Mutex::new(Vec::new()),
            press_queue: Mutex::new(PressQueue { presses: VecDeque::new(), closed: false }),
            press_cv: Condvar::new(),
        }
    }
    fn set_permissions(&self, current: NotificationPermission, on_request: NotificationPermission) {
        *self.permission.lock().unwrap() = current;
        *self.request_permission.lock().unwrap() = on_request;
    }
    fn set_request_gate(&self, gate: Option<Arc<Gate>>) {
        *self.request_gate.lock().unwrap() = gate;
    }
    fn set_show_result(&self, ok: bool) {
        self.show_result.store(ok, Ordering::SeqCst);
    }
    fn shown(&self) -> Vec<Notification> {
        self.shown.lock().unwrap().clone()
    }
    fn closed_ids(&self) -> Vec<String> {
        self.closed.lock().unwrap().clone()
    }
    fn push_press(&self, id: impl Into<String>) {
        let mut q = self.press_queue.lock().unwrap();
        q.presses.push_back(id.into());
        self.press_cv.notify_all();
    }
}

impl NotifierBackend for FakeNotifier {
    fn permission(&self) -> NotificationPermission {
        *self.permission.lock().unwrap()
    }
    fn request_permission(&self) -> NotificationPermission {
        if let Some(gate) = self.request_gate.lock().unwrap().take() {
            gate.wait_inside();
        }
        *self.request_permission.lock().unwrap()
    }
    fn show(&self, notification: Notification) -> bool {
        self.shown.lock().unwrap().push(notification);
        self.show_result.load(Ordering::SeqCst)
    }
    fn close(&self, id: &str) {
        self.closed.lock().unwrap().push(id.to_owned());
    }
    fn next_press(&self) -> Option<String> {
        let mut q = self.press_queue.lock().unwrap();
        loop {
            if let Some(id) = q.presses.pop_front() {
                return Some(id);
            }
            if q.closed {
                return None;
            }
            q = self.press_cv.wait(q).unwrap();
        }
    }
    fn shutdown(&self) {
        let mut q = self.press_queue.lock().unwrap();
        q.closed = true;
        self.press_cv.notify_all();
    }
}

struct FakeInstaller {
    status: Mutex<CliInstallStatus>,
    installs: AtomicUsize,
    uninstalls: AtomicUsize,
}

impl FakeInstaller {
    fn new(status: CliInstallStatus) -> Self {
        Self { status: Mutex::new(status), installs: AtomicUsize::new(0), uninstalls: AtomicUsize::new(0) }
    }
}

impl CliInstaller for FakeInstaller {
    fn status(&self) -> CliInstallStatus {
        self.status.lock().unwrap().clone()
    }
    fn install(&self) -> Result<CliInstallStatus, CliInstallError> {
        self.installs.fetch_add(1, Ordering::SeqCst);
        let mut status = self.status.lock().unwrap();
        if let CliInstallStatus::UpdateAvailable { source, target, on_path } = status.clone() {
            *status = CliInstallStatus::Installed { source, target, on_path };
        }
        Ok(status.clone())
    }
    fn uninstall(&self) -> Result<(), CliInstallError> {
        self.uninstalls.fetch_add(1, Ordering::SeqCst);
        let mut status = self.status.lock().unwrap();
        if let CliInstallStatus::Installed { source, target, .. }
        | CliInstallStatus::UpdateAvailable { source, target, .. } = status.clone()
        {
            *status = CliInstallStatus::NotInstalled { source: Some(source), target };
        }
        Ok(())
    }
}

struct TestGuard {
    _lock: MutexGuard<'static, ()>,
    backend: Arc<FakeBackend>,
    notifier: Arc<FakeNotifier>,
}

impl Drop for TestGuard {
    fn drop(&mut self) {
        self.backend.shutdown();
        self.notifier.shutdown();
    }
}

fn acquire_env() -> (TestGuard, Arc<FakeBackend>, Arc<FakeNotifier>) {
    static TEST_LOCK: Mutex<()> = Mutex::new(());
    let lock = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let backend = Arc::new(FakeBackend::new());
    let notifier = Arc::new(FakeNotifier::new(NotificationPermission::Granted));
    set_backend(backend.clone());
    set_notifier(notifier.clone());
    set_installer(Arc::new(FakeInstaller::new(CliInstallStatus::NotInstalled {
        source: None,
        target: PathBuf::from("/fake/bin/moncontrol"),
    })));
    let guard = TestGuard { _lock: lock, backend: backend.clone(), notifier: notifier.clone() };
    (guard, backend, notifier)
}

fn acquire_backend() -> (TestGuard, Arc<FakeBackend>) {
    let (guard, backend, _) = acquire_env();
    (guard, backend)
}

fn start(root: Root) -> Headless {
    let prefs = r#"{"language":"zh"}"#.to_owned();
    start_with_storage(root, MemoryStorage::new([("prefs_v1".to_owned(), prefs)]), Clock::system())
}

fn start_with_storage(root: Root, storage: Arc<MemoryStorage>, clock: Clock) -> Headless {
    start_on(Os::MacOs, root, storage, clock)
}

fn start_on(os: Os, root: Root, storage: Arc<MemoryStorage>, clock: Clock) -> Headless {
    let mut config = EngineConfig {
        viewport: Size::new(px(1100.0), px(900.0)),
        storage: Some(storage),
        clock,
        ..EngineConfig::new(root)
    };
    config.environment.os = os;
    let mut app = Headless::start(config).unwrap();
    app.first_render().unwrap();
    app
}

fn shot(app: &Headless) -> String {
    app.screen().texts().join(" | ")
}

#[test]
fn flows() -> Result<(), String> {
    let (_guard, backend) = acquire_backend();

    // 1–2. The panel names the monitor, shows no HDR badge, and offers brightness.
    let mut panel = start(windowed_root::<TrayPanelPreview>());
    panel.wait_for("text:MPG 322UR X24")?;
    panel.wait_for("label:亮度")?;
    assert!(!panel.shows("HDR"), "{}", shot(&panel));

    // A screen reader's increment commits immediately: 70 → 71.
    let thumb = panel.screen().press_target("role:adjustable[亮度]")?.ok_or("no brightness thumb")?;
    panel.engine().control().dispatch_event(
        thumb,
        nsh_core::EventKind::AccessibilityAction,
        nsh_core::EventPayload::Map(vec![("actionName", nsh_core::PayloadValue::Str("increment".into()))]),
    );
    panel.wait_for("text:71")?;
    // The keyboard, in the panel's Tab order (Clean → Open → Quit → Mode → Brightness):
    // Left previews 70. The release that commits it is tested on headless Linux below.
    for _ in 0..5 {
        panel.press_key("tab")?;
    }
    panel.press_key("left")?;
    panel.wait_for("text:70")?;

    // 3–6 on the main window, organised as the monitor's OSD.
    let mut app = start(windowed_root::<MainPreview>());
    app.press("id:nav-oled_care")?;
    app.wait_for("label:静态画面检测")?;

    // 3–4. Static screen detection is a switch disclosure on OLED Care: off hides its children
    // (they are not greyed), on shows them again, usable.
    app.wait_for("text:开始时间")?;
    assert!(!app.shows("打开“静态画面检测”后可更改。"), "{}", shot(&app));
    app.press("label:静态画面检测")?;
    app.wait_for_gone("text:开始时间", Duration::from_secs(3))?;
    assert!(!app.shows("打开“静态画面检测”后可更改。"), "hidden, not greyed: {}", shot(&app));
    app.press("label:静态画面检测")?;
    app.wait_for("text:开始时间")?;

    // 6. SLMB (the catalog's `mprt`, second under Gaming Features) has side effects: cancel
    //    leaves it off; apply turns Adaptive-Sync off.
    let checked = |app: &Headless, sel: &str| app.screen().accessibility_state(sel).ok().and_then(|a| a.checked);
    app.press("label:游戏功能")?;
    app.wait_for("label:SLMB")?;
    assert_eq!(checked(&app, "label:Adaptive-Sync"), Some(nsh_core::Checked::True), "{}", shot(&app));
    app.on_dialog(|_| DialogAnswer::Press("取消".to_owned()));
    app.press("label:SLMB")?;
    app.wait_until("the confirmation was asked", Duration::from_secs(3), |s| s.dialogs().len() == 1)?;
    app.idle(Duration::from_millis(300))?;
    assert_eq!(checked(&app, "label:SLMB"), Some(nsh_core::Checked::False), "{}", shot(&app));
    assert_eq!(checked(&app, "label:Adaptive-Sync"), Some(nsh_core::Checked::True));
    app.on_dialog(|_| DialogAnswer::Press("应用".to_owned()));
    app.press("label:SLMB")?;
    app.wait_until("Adaptive-Sync turned off", Duration::from_secs(3), |s| {
        s.accessibility_state("label:Adaptive-Sync").ok().and_then(|a| a.checked) == Some(nsh_core::Checked::False)
    })?;
    assert_eq!(checked(&app, "label:SLMB"), Some(nsh_core::Checked::True));

    // HDR brightness is on the Gaming page and only with HDR; never on Modes.
    app.press("label:模式")?;
    app.wait_for("id:brightness")?;
    assert_eq!(app.screen().count("id:hdr_brightness")?, 0, "{}", shot(&app));

    // 5. Importing the GI export stores a profile for all 11 modes.
    let export = fixtures::export_file();
    let gi_user = moncontrol_protocol::profiles::import_gi_export(&std::fs::read_to_string(&export.0).unwrap())
        .unwrap()
        .into_iter()
        .find(|i| i.profile.mode == "user")
        .unwrap()
        .profile;
    // Brightness changed on the monitor's OSD (not yet read by the app): the import's User
    // Brightness (70) differs from the device's, so applying it is a real write. (Its other
    // differences are global settings, which a mode switch never applies.)
    assert_eq!(gi_user.data["cmds"]["Image.Brightness"][0], 70);
    backend.set_raw_value_byte(72, 0x30 + 55);
    // What applying it sends, as the planner plans it from the device's current state.
    let expected = {
        let (v, st) = backend.state.lock().unwrap().clone();
        MODEL.plan_switch_mode(&v, &st, SDR, &gi_user, true).unwrap()
    };
    assert_eq!(
        expected.wire_changes.iter().map(|c| c.offset).collect::<Vec<_>>(),
        vec![72],
        "only Brightness: {:?}",
        expected.wire_changes
    );
    let writes_before = backend.write_count();
    app.press("label:模式")?;
    app.on_open_dialog(vec![export.0.clone()])?;
    profile_menu(&mut app, "导入 Gaming Intelligence 配置…")?;
    app.wait_for("text:选择要导入的模式")?;
    app.press("text:应用")?;
    // The import includes the current mode (User): it is not saved but offered ("Apply now?");
    // the earlier "应用" answer applies it (its own switch confirmation too), in one write, and
    // the read-back becomes User's saved copy (auto-backup).
    app.wait_for("text:已导入 10 个模式")?;
    for mode in
        ["eco", "premium_color", "fps", "racing", "rts", "rpg", "srgb", "adobe_rgb", "display_p3", "black_white"]
    {
        wait_hint(&mut app, mode, "已保存")?;
    }
    app.wait_until("the import's User was applied", Duration::from_secs(3), |_| backend.write_count() > writes_before)?;
    app.idle(Duration::from_millis(200))?;
    assert_eq!(backend.write_count(), writes_before + 1, "exactly one write");
    assert_eq!(backend.snapshot().values, expected.expected_values, "the device holds the import's User");
    wait_hint(&mut app, "user", "已同步")?;
    assert_eq!(
        app.screen().count("text:请先在显示器上选择一次该模式，或导入、恢复备份。MonControl 随后会自动保存。")?,
        0,
        "{}",
        shot(&app)
    );
    Ok(())
}

#[test]
fn migration_clears_exposure_and_preserves_state() -> Result<(), String> {
    let (_guard, _) = acquire_backend();

    let legacy_prefs =
        r#"{"language":"en","quick_controls":["brightness","low_blue_light"],"exposure_enabled":true}"#.to_owned();
    let legacy_exposure = serde_json::json!({
        "mpg322ur_qd_oled_x24": {
            "schema": 1,
            "cols": 24,
            "rows": 10,
            "cells": vec![1.0_f64; 240],
            "sample_count": 35,
            "first_sample_unix_ms": 1000,
            "last_sample_unix_ms": 2000,
        }
    })
    .to_string();
    let seeded_usage =
        r#"{"mpg322ur_qd_oled_x24":{"total_seconds":120,"since_clean_seconds":60,"last_clean_unix_ms":null}}"#
            .to_owned();
    // RTS, not the device's current mode (User): an imported copy of another mode is kept as is,
    // while User's copy follows the device.
    let seeded_profiles = serde_json::json!([
        {
            "profile": {
                "model": "mpg322ur_qd_oled_x24",
                "mode": "rts",
                "data": {
                    "cmds": { "Image.Brightness": [55, true, true] },
                    "nums": {}
                }
            },
            "source": "imported"
        }
    ])
    .to_string();

    let storage = MemoryStorage::new([
        ("prefs_v1".to_owned(), legacy_prefs),
        ("exposure_v1".to_owned(), legacy_exposure),
        ("usage_v1".to_owned(), seeded_usage),
        ("mode_profiles_v1".to_owned(), seeded_profiles),
    ]);

    let clock = Clock::manual(SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000));
    let mut app = start_with_storage(windowed_root::<MainPreview>(), storage.clone(), clock.clone());

    // 1. exposure_v1 is cleared on Store startup.
    app.wait_for("text:Total use")?;
    assert!(!storage.entries().contains_key("exposure_v1"));

    // 2. Overview shows seeded usage, and does not show burn-in heatmap.
    app.wait_for("text:0h 02min")?;
    app.wait_for("text:0h 01min")?;
    assert!(!app.shows("Burn-in heatmap"), "{}", shot(&app));
    assert!(!app.shows("Start recording"), "{}", shot(&app));
    assert!(!app.shows("Collecting data"), "{}", shot(&app));

    // 3. Preferences omits "Heatmap recording" and preserves "en" + quick_controls.
    app.press("label:Preferences")?;
    app.wait_for("text:Quick controls")?;
    assert!(!app.shows("Heatmap recording"), "{}", shot(&app));
    assert!(app.shows("Language"), "{}", shot(&app));
    assert!(app.shows("Brightness"), "{}", shot(&app));
    assert!(app.shows("Low Blue Light"), "{}", shot(&app));

    // 4. Minute tick still increments usage seconds and persists on quit.
    app.press("label:Overview")?;
    app.wait_for("text:0h 02min")?;
    app.fast_forward(Duration::from_secs(60))?;
    app.wait_for("text:0h 03min")?;
    assert!(app.shows("0h 02min"), "{}", shot(&app));
    app.idle(Duration::from_millis(100))?;
    drop(app);

    let after_first = storage.entries();
    assert!(!after_first.contains_key("exposure_v1"));
    let usage_json: serde_json::Value = serde_json::from_str(&after_first["usage_v1"]).unwrap();
    assert_eq!(usage_json["mpg322ur_qd_oled_x24"]["total_seconds"], 180);
    assert_eq!(usage_json["mpg322ur_qd_oled_x24"]["since_clean_seconds"], 120);

    // 5. Restarting with the resulting storage preserves prefs, updated usage, and mode profile.
    let mut app2 = start_with_storage(
        windowed_root::<MainPreview>(),
        storage.clone(),
        Clock::manual(SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_001_000)),
    );
    app2.wait_for("text:0h 03min")?;
    app2.wait_for("text:0h 02min")?;
    assert!(!app2.shows("Burn-in heatmap"), "{}", shot(&app2));

    app2.press("label:Preferences")?;
    app2.wait_for("text:Quick controls")?;
    assert!(!app2.shows("Heatmap recording"), "{}", shot(&app2));
    assert!(app2.shows("Brightness"), "{}", shot(&app2));
    assert!(app2.shows("Low Blue Light"), "{}", shot(&app2));

    app2.press("label:Modes")?;
    wait_hint(&mut app2, "rts", "Saved")?;
    drop(app2);

    let after_second = storage.entries();
    assert!(!after_second.contains_key("exposure_v1"));
    let prefs_json: serde_json::Value = serde_json::from_str(&after_second["prefs_v1"]).unwrap();
    assert_eq!(prefs_json["language"], "en");
    assert_eq!(prefs_json["quick_controls"], serde_json::json!(["brightness", "low_blue_light"]));
    let profiles_json: serde_json::Value = serde_json::from_str(&after_second["mode_profiles_v1"]).unwrap();
    assert_eq!(profiles_json[0]["profile"]["mode"], "rts");
    assert_eq!(profiles_json[0]["profile"]["data"]["cmds"]["Image.Brightness"][0], 55);
    assert_eq!(profiles_json[0]["source"], "imported");
    assert_eq!(profiles_json[1]["profile"]["mode"], "user");
    assert_eq!(profiles_json[1]["source"], "monitor");
    Ok(())
}

struct TempFile(PathBuf);

impl TempFile {
    fn new(tag: &str) -> Self {
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let id = SEQ.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("moncontrol-{tag}-{}-{id}.json", std::process::id()));
        let _ = std::fs::remove_file(&path);
        Self(path)
    }
}

impl Drop for TempFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

#[test]
fn backup_and_restore_two_modes_and_switch_confirmation() -> Result<(), String> {
    let (_guard, backend) = acquire_backend();

    let en_prefs = r#"{"language":"en"}"#.to_owned();
    let mut app = start_with_storage(
        windowed_root::<MainPreview>(),
        MemoryStorage::new([("prefs_v1".to_owned(), en_prefs.clone())]),
        Clock::system(),
    );
    app.press("label:Modes")?;
    app.wait_for("text:Back up profiles…")?;

    // Before importing GI, the connected monitor's current mode ("User") is stored as Read from monitor.
    wait_hint(&mut app, "user", "Synced")?;
    app.press("text:Back up profiles…")?;
    app.wait_for("text:Choose modes to back up")?;
    app.wait_for("text:Read from monitor")?;
    app.press("role:button[Cancel]")?;
    app.wait_for_gone("text:Choose modes to back up", Duration::from_secs(3))?;

    // Import all 11 modes from GI export.
    let export = fixtures::export_file();
    app.on_open_dialog(vec![export.0.clone()])?;
    profile_menu(&mut app, "Import Gaming Intelligence profiles…")?;
    app.wait_for("text:Choose modes to import")?;
    app.on_dialog(|_| DialogAnswer::Press("Cancel".to_owned()));
    app.press("role:button[Apply]")?;
    // User is on screen: its copy is offered ("Apply now?", cancelled here), not saved.
    app.wait_for("text:Imported 10 modes")?;
    // The modes MonControl can switch to say "Saved" now (the four it can't say why instead).
    for mode in ["eco", "premium_color", "fps", "racing", "rts", "rpg"] {
        wait_hint(&mut app, mode, "Saved")?;
    }
    wait_hint(&mut app, "user", "Synced")?;

    // Open Backup dialog, verify confirm disables when 0 checked, then select only User & RTS.
    app.press("text:Back up profiles…")?;
    app.wait_for("text:Choose modes to back up")?;

    let all_labels = [
        "Eco",
        "User",
        "Premium Color",
        "FPS",
        "Racing",
        "RTS",
        "RPG",
        "Black-White",
        "sRGB",
        "Adobe RGB",
        "Display-P3",
    ];
    for label in all_labels {
        app.press(&format!("role:checkbox[{label}]"))?;
    }
    assert!(app.screen().accessibility_state("role:button[Back up…]")?.disabled);

    app.press("role:checkbox[User]")?;
    app.press("role:checkbox[RTS]")?;
    assert!(!app.screen().accessibility_state("role:button[Back up…]")?.disabled);

    let backup_file = TempFile::new("two-modes-backup");
    app.on_save_dialog(Some(backup_file.0.clone()))?;
    app.press("role:button[Back up…]")?;
    app.wait_for("text:Backed up 2 modes")?;

    let raw_backup = std::fs::read_to_string(&backup_file.0).map_err(|e| e.to_string())?;
    let parsed_backup = import_profile_backup(&raw_backup, Some(MODEL)).map_err(|e| e.to_string())?;
    let modes: Vec<&str> = parsed_backup.iter().map(|p| p.mode).collect();
    assert_eq!(modes, vec!["user", "rts"]);
    drop(app);

    // Fresh instance with clean storage: restore the 2-mode backup.
    let storage2 = MemoryStorage::new([("prefs_v1".to_owned(), en_prefs)]);
    let mut app2 = start_with_storage(windowed_root::<MainPreview>(), storage2.clone(), Clock::system());
    app2.press("label:Modes")?;
    wait_hint(&mut app2, "user", "Synced")?;
    wait_hint(
        &mut app2,
        "rts",
        "Select this mode once on the monitor, or import or restore a backup. MonControl then saves it automatically.",
    )?;

    let writes_before_restore = backend.write_count();
    app2.on_open_dialog(vec![backup_file.0.clone()])?;
    profile_menu(&mut app2, "Restore profiles…")?;
    app2.wait_for("text:Choose modes to restore")?;
    app2.wait_for("text:Replace")?;
    app2.wait_for("text:Add")?;

    // Restoring includes the active "User" mode, so it prompts ApplyNow; decline first so no write occurs yet.
    app2.on_dialog(|_| DialogAnswer::Press("Cancel".to_owned()));
    app2.press("role:button[Restore]")?;
    // Only RTS is saved; User (on screen) is offered instead, and declining keeps the device's.
    app2.wait_for("text:Restored 1 modes")?;
    app2.wait_until("apply-now dialog was asked", Duration::from_secs(3), |s| s.dialogs().len() == 1)?;
    assert_eq!(app2.screen().dialogs()[0].title.as_deref(), Some("Apply “User” to the monitor now?"));
    assert_eq!(
        app2.screen().dialogs()[0].message.as_deref(),
        Some("If you don't apply it, MonControl keeps the monitor's current settings for this mode.")
    );
    wait_hint(&mut app2, "user", "Synced")?;
    wait_hint(&mut app2, "rts", "Saved")?;
    assert_eq!(backend.write_count(), writes_before_restore);

    let stored: serde_json::Value = serde_json::from_str(&storage2.entries()["mode_profiles_v1"]).unwrap();
    let arr = stored.as_array().unwrap();
    assert_eq!(arr.len(), 2);
    assert!(arr.iter().any(|x| x["profile"]["mode"] == "user" && x["source"] == "monitor"));
    assert!(arr.iter().any(|x| x["profile"]["mode"] == "rts" && x["source"] == "imported"));

    // Subsequent switch to restored "RTS" mode must prompt confirmation and apply via plan_switch_mode.
    app2.on_dialog(|_| DialogAnswer::Press("Cancel".to_owned()));
    app2.press("id:tab-rts")?;
    app2.wait_until("switch confirmation was asked", Duration::from_secs(3), |s| s.dialogs().len() == 2)?;
    assert!(app2.screen().dialogs()[1].title.as_deref().is_some_and(|t| t.starts_with("Switching to “RTS”")));
    app2.idle(Duration::from_millis(300))?;
    assert_eq!(backend.write_count(), writes_before_restore);
    assert!(app2.screen().accessibility_state("id:tab-user")?.selected, "a cancelled switch leaves the mode as it was");

    app2.on_dialog(|_| DialogAnswer::Press("Apply".to_owned()));
    app2.press("id:tab-rts")?;
    app2.wait_until("second switch confirmation was asked", Duration::from_secs(3), |s| s.dialogs().len() == 3)?;
    wait_selected(&mut app2, "rts")?;
    assert_eq!(backend.write_count(), writes_before_restore + 1);
    Ok(())
}

#[test]
fn corrupt_backups_leave_storage_and_device_untouched() -> Result<(), String> {
    let (_guard, backend) = acquire_backend();

    let en_prefs = r#"{"language":"en"}"#.to_owned();
    let seeded_profiles = serde_json::json!([
        {
            "profile": {
                "model": "mpg322ur_qd_oled_x24",
                "mode": "user",
                "data": {
                    "cmds": { "Image.Brightness": [55, true, true] },
                    "nums": {}
                }
            },
            "source": "imported"
        }
    ])
    .to_string();

    let storage = MemoryStorage::new([
        ("prefs_v1".to_owned(), en_prefs),
        ("mode_profiles_v1".to_owned(), seeded_profiles.clone()),
    ]);
    let mut app = start_with_storage(windowed_root::<MainPreview>(), storage.clone(), Clock::system());
    app.set_viewport(Size::new(px(760.0), px(520.0)))?;
    app.press("label:Modes")?;
    app.wait_for("label:More profile actions")?;

    let initial_stored = storage.entries()["mode_profiles_v1"].clone();
    let writes_before = backend.write_count();

    let corrupt_entry_file = TempFile::new("corrupt-entry");
    let corrupt_json = serde_json::json!({
        "version": 1,
        "profiles": [
            {
                "model": "mpg322ur_qd_oled_x24",
                "mode": "rts",
                "data": { "cmds": { "Image.Brightness": [65, true, true] }, "nums": {} }
            },
            {
                "model": "mpg322ur_qd_oled_x24",
                "mode": "fps",
                "data": { "cmds": "corrupted", "nums": {} }
            }
        ]
    })
    .to_string();
    std::fs::write(&corrupt_entry_file.0, corrupt_json).map_err(|e| e.to_string())?;
    app.on_open_dialog(vec![corrupt_entry_file.0.clone()])?;
    profile_menu(&mut app, "Restore profiles…")?;
    app.wait_for("text:Profile #2 in the backup is damaged")?;
    assert_eq!(storage.entries()["mode_profiles_v1"], initial_stored);
    assert_eq!(backend.write_count(), writes_before);

    let duplicate_file = TempFile::new("duplicate-mode");
    let dup_json = serde_json::json!({
        "version": 1,
        "profiles": [
            {
                "model": "mpg322ur_qd_oled_x24",
                "mode": "user",
                "data": { "cmds": { "Image.Brightness": [70, true, true] }, "nums": {} }
            },
            {
                "model": "mpg322ur_qd_oled_x24",
                "mode": "user",
                "data": { "cmds": { "Image.Brightness": [80, true, true] }, "nums": {} }
            }
        ]
    })
    .to_string();
    std::fs::write(&duplicate_file.0, dup_json).map_err(|e| e.to_string())?;
    app.on_open_dialog(vec![duplicate_file.0.clone()])?;
    profile_menu(&mut app, "Restore profiles…")?;
    app.wait_for("text:The backup has duplicate profiles for “User”")?;
    assert_eq!(storage.entries()["mode_profiles_v1"], initial_stored);
    assert_eq!(backend.write_count(), writes_before);

    let bad_version_file = TempFile::new("bad-version");
    let bad_ver_json = serde_json::json!({
        "version": 99,
        "profiles": [
            {
                "model": "mpg322ur_qd_oled_x24",
                "mode": "rts",
                "data": { "cmds": { "Image.Brightness": [65, true, true] }, "nums": {} }
            }
        ]
    })
    .to_string();
    std::fs::write(&bad_version_file.0, bad_ver_json).map_err(|e| e.to_string())?;
    app.on_open_dialog(vec![bad_version_file.0.clone()])?;
    profile_menu(&mut app, "Restore profiles…")?;
    app.wait_for("text:Unsupported backup version (v99)")?;
    assert_eq!(storage.entries()["mode_profiles_v1"], initial_stored);
    assert_eq!(backend.write_count(), writes_before);

    // Feeding a GI export into Restore profiles… tells the user to use GI import instead.
    let export = fixtures::export_file();
    app.on_open_dialog(vec![export.0.clone()])?;
    profile_menu(&mut app, "Restore profiles…")?;
    app.wait_for(
        "text:This looks like a Gaming Intelligence export — use “Import Gaming Intelligence profiles…” instead",
    )?;
    assert_eq!(storage.entries()["mode_profiles_v1"], initial_stored);
    assert_eq!(backend.write_count(), writes_before);

    Ok(())
}

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let id = SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("moncontrol-dir-{tag}-{}-{id}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn overwriting_existing_backup_is_atomic_and_leaves_no_temp_files() -> Result<(), String> {
    let (_guard, _) = acquire_backend();

    let en_prefs = r#"{"language":"en"}"#.to_owned();
    let mut app = start_with_storage(
        windowed_root::<MainPreview>(),
        MemoryStorage::new([("prefs_v1".to_owned(), en_prefs)]),
        Clock::system(),
    );
    app.press("label:Modes")?;
    wait_hint(&mut app, "user", "Synced")?;

    let dir = TempDir::new("overwrite-backup");
    let backup_path = dir.0.join("backup.json");
    std::fs::write(&backup_path, "sentinel-existing-backup").map_err(|e| e.to_string())?;

    app.press("text:Back up profiles…")?;
    app.wait_for("text:Choose modes to back up")?;
    app.on_save_dialog(Some(backup_path.clone()))?;
    app.press("role:button[Back up…]")?;
    app.wait_for("text:Backed up 1 modes")?;

    let raw = std::fs::read_to_string(&backup_path).map_err(|e| e.to_string())?;
    let parsed = import_profile_backup(&raw, Some(MODEL)).map_err(|e| e.to_string())?;
    assert_eq!(parsed.iter().map(|p| p.mode).collect::<Vec<_>>(), vec!["user"]);

    let siblings: Vec<String> = std::fs::read_dir(&dir.0)
        .map_err(|e| e.to_string())?
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    assert_eq!(siblings, vec!["backup.json"]);
    Ok(())
}

#[test]
fn restore_persistence_failure_leaves_memory_and_storage_untouched() -> Result<(), String> {
    let (_guard, backend) = acquire_backend();

    let en_prefs = r#"{"language":"en"}"#.to_owned();
    // User is the device's current mode: seed it as the device's own copy, so auto-backup on the
    // first read finds nothing new to store (storage is full on purpose).
    let live_user = {
        let r = backend.snapshot();
        MODEL.capture_profile(&r.values, &r.status).unwrap()
    };
    let seeded_profiles = serde_json::json!([{ "profile": live_user.to_json(), "source": "monitor" }]).to_string();
    let used = "prefs_v1".len() + en_prefs.len() + "mode_profiles_v1".len() + seeded_profiles.len() + "filler".len();
    let filler = "x".repeat(nsh_core::storage::QUOTA - used - 50);

    let storage = MemoryStorage::new([
        ("prefs_v1".to_owned(), en_prefs),
        ("mode_profiles_v1".to_owned(), seeded_profiles.clone()),
        ("filler".to_owned(), filler),
    ]);
    let mut app = start_with_storage(windowed_root::<MainPreview>(), storage.clone(), Clock::system());
    app.press("label:Modes")?;
    wait_hint(&mut app, "user", "Synced")?;
    wait_hint(
        &mut app,
        "rts",
        "Select this mode once on the monitor, or import or restore a backup. MonControl then saves it automatically.",
    )?;

    let backup_file = TempFile::new("quota-restore");
    let backup_json = serde_json::json!({
        "version": 1,
        "profiles": [
            {
                "model": "mpg322ur_qd_oled_x24",
                "mode": "rts",
                "data": { "cmds": { "Image.Brightness": [65, true, true] }, "nums": {} }
            }
        ]
    })
    .to_string();
    std::fs::write(&backup_file.0, backup_json).map_err(|e| e.to_string())?;

    let writes_before = backend.write_count();
    app.on_open_dialog(vec![backup_file.0.clone()])?;
    profile_menu(&mut app, "Restore profiles…")?;
    app.wait_for("text:Choose modes to restore")?;
    app.press("role:button[Restore]")?;
    app.wait_for("text:Couldn't save: storage is full")?;
    app.idle(Duration::from_millis(200))?;

    assert!(!app.shows("Restored 1 modes"), "{}", shot(&app));
    assert!(app.screen().dialogs().is_empty(), "{:?}", app.screen().dialogs());
    assert_eq!(
        app.screen().accessibility_description("id:tab-rts")?.as_deref(),
        Some(
            "Select this mode once on the monitor, or import or restore a backup. MonControl then saves it automatically."
        ),
        "{}",
        shot(&app)
    );
    assert_eq!(storage.entries()["mode_profiles_v1"], seeded_profiles);
    assert_eq!(backend.write_count(), writes_before);
    Ok(())
}

#[test]
fn file_picker_errors_surface_danger_toasts_and_cancel_stays_quiet() -> Result<(), String> {
    let (_guard, _) = acquire_backend();

    let en_prefs = r#"{"language":"en"}"#.to_owned();
    let mut app = start_with_storage(
        windowed_root::<MainPreview>(),
        MemoryStorage::new([("prefs_v1".to_owned(), en_prefs)]),
        Clock::system(),
    );
    app.press("label:Modes")?;
    wait_hint(&mut app, "user", "Synced")?;

    // File requests are unavailable in the default headless environment, so pickers return Err(..).
    profile_menu(&mut app, "Import Gaming Intelligence profiles…")?;
    app.wait_for("text:/^Couldn't read backup:/")?;

    profile_menu(&mut app, "Restore profiles…")?;
    app.wait_for("text:/^Couldn't read backup:/ >> nth=1")?;

    app.press("text:Back up profiles…")?;
    app.wait_for("text:Choose modes to back up")?;
    app.press("role:button[Back up…]")?;
    app.wait_for("text:/^Couldn't save backup:/")?;

    // Cancelling an open dialog (Ok(None)) returns quietly with no preview or new error toast.
    let err_count = app.screen().count("text:/^Couldn't read backup:/")?;
    app.on_open_dialog(vec![])?;
    profile_menu(&mut app, "Restore profiles…")?;
    app.idle(Duration::from_millis(200))?;
    assert!(!app.shows("Choose modes to restore"), "{}", shot(&app));
    assert_eq!(app.screen().count("text:/^Couldn't read backup:/")?, err_count);
    Ok(())
}

static LAST_MULTI_ICON_LEVEL: Mutex<Option<moncontrol_protocol::SettingView>> = Mutex::new(None);

#[nsh_core::prelude::component]
fn MainPreviewWithMultiIconProbe() -> impl nsh_core::prelude::IntoElement {
    use nsh_core::prelude::*;
    moncontrol_app::store::start();
    let s = moncontrol_app::store::store();
    effect(move || {
        *LAST_MULTI_ICON_LEVEL.lock().unwrap() = s.setting("multi_icon_level");
    });
    view().flex_1().child(moncontrol_app::main_window::shell()).child(
        nsh_base::button()
            .test_id("probe-set-multi-icon-level-1")
            .w(px(4.0))
            .h(px(4.0))
            .on_press(move || s.set_setting("multi_icon_level", 1)),
    )
}

#[test]
fn multi_icon_detection_nesting_and_parent_gate() -> Result<(), String> {
    let (_guard, backend) = acquire_backend();
    *LAST_MULTI_ICON_LEVEL.lock().unwrap() = None;

    let en_prefs = r#"{"language":"en"}"#.to_owned();
    let mut app = start_with_storage(
        windowed_root::<MainPreviewWithMultiIconProbe>(),
        MemoryStorage::new([("prefs_v1".to_owned(), en_prefs)]),
        Clock::system(),
    );

    // 1–2. OLED Care holds multi_icon_detection, its burn-in note,
    //      and multi_icon_level inside its disclosure, one level in.
    app.press("id:nav-oled_care")?;
    app.wait_for("id:multi_icon_detection")?;
    app.wait_for("id:multi_icon_detection >> text:Off reduces burn-in protection.")?;
    app.wait_for("id:multi_icon_level")?;
    // Under its switch the level reads "Reducing Level"; its control keeps the full name.
    app.wait_for("id:multi_icon_level >> text:Reducing Level")?;
    app.wait_for("id:multi_icon_level >> label:Multi Icon: Reducing Level")?;
    app.wait_until("initial multi_icon_level snapshot available and writable", Duration::from_secs(3), |_| {
        LAST_MULTI_ICON_LEVEL.lock().unwrap().as_ref().is_some_and(|v| v.value == 0 && v.available && v.writable)
    })?;

    // 3. Turning multi_icon_detection off (0) touches only offset 178, hides multi_icon_level
    //    (its switch disclosure closes), marks it !available && !writable in the snapshot, and
    //    blocks direct writes.
    let writes_before = backend.write_count();
    app.press("label:Multi Icon Detection")?;
    app.wait_for_gone("id:multi_icon_level", Duration::from_secs(3))?;
    app.wait_until("multi_icon_level gated off in snapshot", Duration::from_secs(3), |_| {
        LAST_MULTI_ICON_LEVEL.lock().unwrap().as_ref().is_some_and(|v| !v.available && !v.writable)
    })?;
    assert_eq!(backend.write_count(), writes_before + 1);
    assert_eq!(backend.written_offsets(), vec![vec![178]]);

    // Pressing the disabled level does nothing.
    app.press("id:multi_icon_level >> text:Level 2").ok();
    app.idle(Duration::from_millis(200))?;
    assert_eq!(backend.write_count(), writes_before + 1);

    // Calling store.set_setting("multi_icon_level", 1) while multi_icon_detection == 0 performs zero device writes.
    // (Its refusal lands on the row, which is hidden here; the main window adds no toast for it.)
    app.press("id:probe-set-multi-icon-level-1")?;
    app.idle(Duration::from_millis(300))?;
    assert_eq!(backend.write_count(), writes_before + 1);
    assert_eq!(backend.written_offsets(), vec![vec![178]]);

    // 4. Turning multi_icon_detection back on (1) touches only offset 178 and enables multi_icon_level again.
    app.press("label:Multi Icon Detection")?;
    app.wait_for("id:multi_icon_level")?;
    app.wait_until("multi_icon_level available and writable again", Duration::from_secs(3), |_| {
        LAST_MULTI_ICON_LEVEL.lock().unwrap().as_ref().is_some_and(|v| v.available && v.writable)
    })?;
    assert_eq!(backend.write_count(), writes_before + 2);
    assert_eq!(backend.written_offsets(), vec![vec![178], vec![178]]);

    // 5. Writing multi_icon_level to 1 ("Level 2") succeeds and touches only offset 179.
    app.press("id:multi_icon_level >> text:Level 2")?;
    app.wait_until("multi_icon_level written to 1", Duration::from_secs(3), |_| {
        LAST_MULTI_ICON_LEVEL.lock().unwrap().as_ref().is_some_and(|v| v.value == 1 && v.available && v.writable)
    })?;
    assert_eq!(backend.write_count(), writes_before + 3);
    assert_eq!(backend.written_offsets(), vec![vec![178], vec![178], vec![179]]);
    Ok(())
}

#[test]
fn phase_6_2_nested_controls_and_rgb_parent_gate() -> Result<(), String> {
    let (_guard, backend) = acquire_backend();

    let en_prefs = r#"{"language":"en"}"#.to_owned();
    let mut app = start_with_storage(
        windowed_root::<MainPreview>(),
        MemoryStorage::new([("prefs_v1".to_owned(), en_prefs)]),
        Clock::system(),
    );

    app.press("label:General")?;
    app.wait_for("id:rgb_led")?;
    app.wait_for("id:rgb_brightness")?;

    // Toggling rgb_led off (0) triggers 1 write touching only offset 132; rgb_brightness stays
    // visible, disabled with the reason.
    let writes_before = backend.write_count();
    app.press("label:RGB LED")?;
    app.wait_for("id:rgb_brightness >> text:Turn on RGB LED to change this.")?;
    assert_eq!(backend.write_count(), writes_before + 1);
    assert_eq!(backend.written_offsets(), vec![vec![132]]);

    // Toggling rgb_led back on (1) makes rgb_brightness usable again.
    app.press("label:RGB LED")?;
    app.wait_for_gone("id:rgb_brightness >> text:Turn on RGB LED to change this.", Duration::from_secs(3))?;
    assert_eq!(backend.write_count(), writes_before + 2);
    assert_eq!(backend.written_offsets(), vec![vec![132], vec![132]]);

    // AI Navigator: AI Brightness is Off, so its level is shown disabled with the reason.
    app.press("label:AI Navigator")?;
    app.wait_for("id:ai_brightness_custom >> text:/^Set AI Brightness to Custom/")?;

    // Gaming Features: the timer's slots are edited together, its custom X/Y only show while
    // its position is Custom; the refresh-rate X/Y likewise.
    app.press("label:Gaming Features")?;
    app.wait_for("id:alarm_clock")?;
    assert_eq!(app.screen().count("id:alarm_clock_min_1")?, 0, "{}", shot(&app));
    assert_eq!(app.screen().count("id:alarm_clock_x")?, 0, "{}", shot(&app));
    assert_eq!(app.screen().count("id:refresh_rate_x")?, 0, "{}", shot(&app));
    app.wait_for("id:alarm_clock_preset >> text:Edit durations…")?;

    // Turning the timer on (1) touches only offset 41.
    app.press("label:Timer")?;
    app.wait_until("timer on", Duration::from_secs(3), |s| {
        s.accessibility_state("label:Timer").ok().and_then(|a| a.checked) == Some(nsh_core::Checked::True)
    })?;
    assert_eq!(backend.write_count(), writes_before + 3);
    assert_eq!(backend.written_offsets(), vec![vec![132], vec![132], vec![41]]);
    Ok(())
}

fn make_pending_for(id: u64, path: &str, serial: Option<&str>, event: ReminderEvent) -> PendingReminder {
    PendingReminder {
        id,
        device_path: path.into(),
        serial: serial.map(str::to_owned),
        model: MODEL,
        event,
        choices: event.allowed_replies().to_vec(),
        seen_at_ms: 1_700_000_000_000 + id,
    }
}

fn make_pending(id: u64, event: ReminderEvent) -> PendingReminder {
    make_pending_for(id, "/fake/x24-0", Some("SN001"), event)
}

#[test]
fn panel_reminders_default_off_and_opt_in_permission_matrix() -> Result<(), String> {
    let (_guard, backend, notifier) = acquire_env();
    let en_prefs = r#"{"language":"en"}"#.to_owned();
    let storage = MemoryStorage::new([("prefs_v1".to_owned(), en_prefs)]);
    let mut app = start_with_storage(windowed_root::<MainPreview>(), storage.clone(), Clock::system());
    app.press("id:nav-oled_care")?;

    // 1. Default panel_reminders is false: zero enable calls on startup, switch visible & off on OLED Care.
    app.wait_for("id:panel-protect-reminders")?;
    assert!(app.shows("Panel Protect notifications"), "{}", shot(&app));
    assert!(app.shows("Off: your monitor's own OSD handles reminders"), "{}", shot(&app));
    assert_eq!(
        app.screen().accessibility_state("label:Panel Protect notifications")?.checked,
        Some(nsh_core::Checked::False)
    );
    assert!(backend.enable_calls().is_empty());

    // 2. Denied permission keeps switch off, persists false, never enables polling, zero replies.
    notifier.set_permissions(NotificationPermission::Denied, NotificationPermission::Denied);
    app.press("label:Panel Protect notifications")?;
    app.wait_for("text:/Notification permission denied/")?;
    assert_eq!(
        app.screen().accessibility_state("label:Panel Protect notifications")?.checked,
        Some(nsh_core::Checked::False)
    );
    assert!(backend.enable_calls().is_empty());
    assert!(backend.replies().is_empty());

    // 3. Unavailable permission keeps switch off, persists false, never enables polling, zero replies.
    notifier.set_permissions(NotificationPermission::Unavailable, NotificationPermission::Unavailable);
    app.press("label:Panel Protect notifications")?;
    app.wait_for("text:/System notifications are unavailable/")?;
    assert_eq!(
        app.screen().accessibility_state("label:Panel Protect notifications")?.checked,
        Some(nsh_core::Checked::False)
    );
    assert!(backend.enable_calls().is_empty());
    assert!(backend.replies().is_empty());

    // 4. Granted permission persists panel_reminders = true and enables daemon polling.
    notifier.set_permissions(NotificationPermission::Granted, NotificationPermission::Granted);
    app.press("label:Panel Protect notifications")?;
    app.wait_until("switch checked true", Duration::from_secs(3), |s| {
        s.accessibility_state("label:Panel Protect notifications").ok().and_then(|a| a.checked)
            == Some(nsh_core::Checked::True)
    })?;
    assert!(app.shows("On: MonControl delivers reminders via system notifications"), "{}", shot(&app));
    assert_eq!(backend.enable_calls(), vec![true]);
    let prefs_json: serde_json::Value = serde_json::from_str(&storage.entries()["prefs_v1"]).unwrap();
    assert_eq!(prefs_json["panel_reminders"], true);

    // 5. Toggling off disables polling and persists panel_reminders = false.
    app.press("label:Panel Protect notifications")?;
    app.wait_until("switch checked false", Duration::from_secs(3), |s| {
        s.accessibility_state("label:Panel Protect notifications").ok().and_then(|a| a.checked)
            == Some(nsh_core::Checked::False)
    })?;
    assert_eq!(backend.enable_calls(), vec![true, false]);
    let prefs_json: serde_json::Value = serde_json::from_str(&storage.entries()["prefs_v1"]).unwrap();
    assert_eq!(prefs_json["panel_reminders"], false);
    Ok(())
}

#[test]
fn startup_with_revoked_permission_resets_persisted_opt_in() -> Result<(), String> {
    let (_guard, backend, notifier) = acquire_env();
    notifier.set_permissions(NotificationPermission::Denied, NotificationPermission::Denied);

    let seeded_prefs = r#"{"language":"en","panel_reminders":true}"#.to_owned();
    let storage = MemoryStorage::new([("prefs_v1".to_owned(), seeded_prefs)]);
    let mut app = start_with_storage(windowed_root::<MainPreview>(), storage.clone(), Clock::system());
    app.press("id:nav-oled_care")?;

    app.wait_for("id:panel-protect-reminders")?;
    app.wait_until("panel_reminders reset to false", Duration::from_secs(3), |s| {
        s.accessibility_state("label:Panel Protect notifications").ok().and_then(|a| a.checked)
            == Some(nsh_core::Checked::False)
    })?;
    assert!(
        backend.enable_calls().is_empty(),
        "must never enable polling when permission was revoked: {:?}",
        backend.enable_calls()
    );
    let prefs_json: serde_json::Value = serde_json::from_str(&storage.entries()["prefs_v1"]).unwrap();
    assert_eq!(prefs_json["panel_reminders"], false);
    Ok(())
}

#[test]
fn reminder_short_time_dedup_cancel_and_stale_click() -> Result<(), String> {
    let (_guard, backend, notifier) = acquire_env();
    let storage = MemoryStorage::new([("prefs_v1".to_owned(), r#"{"language":"en"}"#.to_owned())]);
    let mut app = start_with_storage(windowed_root::<MainPreview>(), storage, Clock::system());
    app.press("id:nav-oled_care")?;
    app.wait_for("id:panel-protect-reminders")?;

    // Emit ShortTime twice with same id -> deduplicated to 1 OS notification.
    let pending = make_pending(10, ReminderEvent::ShortTime);
    backend.push_event(DaemonEvent::ReminderDue(pending.clone()));
    backend.push_event(DaemonEvent::ReminderDue(pending));

    app.wait_for("id:pending-reminder-banner")?;
    app.wait_until("one OS notification shown", Duration::from_secs(3), |_| notifier.shown().len() == 1)?;
    let expected_notif_id = reminder_notification_id(10);
    assert_eq!(notifier.shown()[0].id, expected_notif_id);
    assert_eq!(notifier.shown()[0].title, "Panel Protect recommended");
    assert!(notifier.shown()[0].body.contains("MPG 322UR X24 (SN001)"));

    // Notification press opens native dialog with explicit Run Panel Protect + Cancel actions
    // (regular Default style) and dedicated Dismiss (native Cancel/Escape style), NO Later;
    // never sends Execute directly on click.
    app.answer_dialogs_myself();
    notifier.push_press(expected_notif_id.clone());
    app.wait_until("dialog opened from notification press", Duration::from_secs(3), |s| s.dialogs().len() == 1)?;
    let dlg = app.pending_dialog().expect("pending dialog");
    let labels: Vec<String> = dlg.buttons.iter().map(|b| b.text.clone()).collect();
    assert_eq!(labels, vec!["Run Panel Protect", "Cancel", "Dismiss"]);
    // Escape binds to DialogButtonStyle::Cancel -> MUST be Dismiss, NEVER Cancel!
    assert_eq!(dlg.buttons[0].style, DialogButtonStyle::Default);
    assert_eq!(dlg.buttons[1].style, DialogButtonStyle::Default);
    assert_eq!(dlg.buttons[2].style, DialogButtonStyle::Cancel);
    assert!(backend.replies().is_empty(), "clicking OS notification must never transmit a reply directly");
    app.answer_dialog(DialogAnswer::Press("Cancel".to_owned()))?;

    app.wait_for("text:Panel Protect reminder canceled")?;
    app.wait_for_gone("id:pending-reminder-banner", Duration::from_secs(3))?;
    assert_eq!(backend.replies(), vec![(10, "/fake/x24-0".into(), ReminderEvent::ShortTime, ReminderReply::Cancel)]);
    assert!(notifier.closed_ids().contains(&expected_notif_id));

    // Stale second notification press -> zero dialogs, zero additional sends.
    let dialogs_before = app.screen().dialogs().len();
    notifier.push_press(expected_notif_id);
    notifier.push_press("unrelated-id");
    app.idle(Duration::from_millis(200))?;
    assert_eq!(app.screen().dialogs().len(), dialogs_before);
    assert_eq!(backend.replies().len(), 1);
    Ok(())
}

#[test]
fn reminder_later_execute_request_sent_and_dismiss_zero_sends() -> Result<(), String> {
    let (_guard, backend, notifier) = acquire_env();
    let seeded_usage =
        r#"{"mpg322ur_qd_oled_x24":{"total_seconds":3600,"since_clean_seconds":3600,"last_clean_unix_ms":null}}"#
            .to_owned();
    let storage = MemoryStorage::new([
        ("prefs_v1".to_owned(), r#"{"language":"en"}"#.to_owned()),
        ("usage_v1".to_owned(), seeded_usage),
    ]);
    let mut app = start_with_storage(windowed_root::<MainPreview>(), storage.clone(), Clock::system());
    app.wait_for("text:No record yet")?;
    app.wait_for("text:1h 00min")?;

    // 1. ShortTimeWithLater offers Execute / Later / Cancel actions + native Dismiss; explicit Later sends Later once.
    backend.push_event(DaemonEvent::ReminderDue(make_pending(21, ReminderEvent::ShortTimeWithLater)));
    app.wait_for("id:pending-reminder-banner")?;
    app.on_dialog(|d| {
        let labels: Vec<&str> = d.buttons.iter().map(|b| b.text.as_str()).collect();
        assert_eq!(labels, vec!["Run Panel Protect", "Later", "Cancel", "Dismiss"]);
        assert_eq!(d.buttons[2].style, DialogButtonStyle::Default);
        assert_eq!(d.buttons[3].style, DialogButtonStyle::Cancel);
        DialogAnswer::Press("Later".to_owned())
    });
    app.press("id:pending-reminder-banner >> text:Review reminder")?;
    app.wait_for("text:Panel Protect reminder postponed")?;
    assert_eq!(
        backend.replies(),
        vec![(21, "/fake/x24-0".into(), ReminderEvent::ShortTimeWithLater, ReminderReply::Later)]
    );

    // 2a. Un-ACKed Execute, Later, and Cancel report no device confirmation honestly, and
    //     un-ACKed Execute MUST NOT mark cleaning history or activate cleaning write-lock.
    app.answer_dialogs_myself();
    backend.set_reply_accepted(false);
    backend.push_event(DaemonEvent::ReminderDue(make_pending(24, ReminderEvent::LongTime)));
    app.wait_for("id:pending-reminder-banner")?;
    notifier.push_press(reminder_notification_id(24));
    app.wait_until("un-acked execute dialog opened", Duration::from_secs(3), |s| s.dialogs().len() == 2)?;
    app.answer_dialog(DialogAnswer::Press("Run Panel Protect".to_owned()))?;
    app.wait_for("text:Panel Protect request sent without a device confirmation reply")?;
    app.idle(Duration::from_millis(150))?;
    assert!(app.shows("No record yet"), "un-ACKed Execute must not record last clean: {}", shot(&app));
    assert!(
        !app.screen().accessibility_state("role:button[Clean screen]")?.disabled,
        "un-ACKed Execute must not activate cleaning write-lock"
    );
    let usage_after_unacked: serde_json::Value = serde_json::from_str(&storage.entries()["usage_v1"]).unwrap();
    assert!(usage_after_unacked["mpg322ur_qd_oled_x24"]["last_clean_unix_ms"].is_null());
    assert_eq!(usage_after_unacked["mpg322ur_qd_oled_x24"]["since_clean_seconds"], 3600);

    backend.push_event(DaemonEvent::ReminderDue(make_pending(25, ReminderEvent::ShortTimeWithLater)));
    app.wait_for("id:pending-reminder-banner")?;
    notifier.push_press(reminder_notification_id(25));
    app.wait_until("un-acked later dialog opened", Duration::from_secs(3), |s| s.dialogs().len() == 3)?;
    app.answer_dialog(DialogAnswer::Press("Later".to_owned()))?;
    app.wait_for("text:Panel Protect postpone request sent without a device confirmation reply")?;

    backend.push_event(DaemonEvent::ReminderDue(make_pending(26, ReminderEvent::ShortTime)));
    app.wait_for("id:pending-reminder-banner")?;
    notifier.push_press(reminder_notification_id(26));
    app.wait_until("un-acked cancel dialog opened", Duration::from_secs(3), |s| s.dialogs().len() == 4)?;
    app.answer_dialog(DialogAnswer::Press("Cancel".to_owned()))?;
    app.wait_for("text:Panel Protect cancel request sent without a device confirmation reply")?;

    // 2b. ACKed Execute sends Execute once, shows the honest "request sent" toast, records
    //     last_clean_unix_ms, resets since_clean_seconds to 0, and activates cleaning_until.
    backend.set_reply_accepted(true);
    backend.push_event(DaemonEvent::ReminderDue(make_pending(22, ReminderEvent::ShortTime)));
    app.wait_for("id:pending-reminder-banner")?;
    notifier.push_press(reminder_notification_id(22));
    app.wait_until("execute dialog opened", Duration::from_secs(3), |s| s.dialogs().len() == 5)?;
    app.answer_dialog(DialogAnswer::Press("Run Panel Protect".to_owned()))?;
    app.wait_for("text:/Panel Protect request sent \\(cleaning runs/")?;
    app.wait_until("cleaning write-lock activated", Duration::from_secs(3), |s| {
        s.accessibility_state("role:button[Clean screen]").ok().is_some_and(|a| a.disabled)
    })?;
    app.idle(Duration::from_millis(150))?;
    assert_eq!(backend.replies().len(), 5);
    assert_eq!(backend.replies()[4].3, ReminderReply::Execute);
    assert!(!app.shows("No record yet"), "ACKed Execute must record last_clean_unix_ms: {}", shot(&app));
    assert!(app.shows("0h 00min"), "ACKed Execute must reset since_clean_seconds to 0: {}", shot(&app));
    app.press("id:nav-oled_care")?;
    app.wait_for("label:Static Screen Detection")?;
    assert!(
        app.screen().accessibility_state("label:Static Screen Detection")?.disabled,
        "cleaning write-lock must disable monitor write controls"
    );
    let usage_after_acked: serde_json::Value = serde_json::from_str(&storage.entries()["usage_v1"]).unwrap();
    assert!(
        usage_after_acked["mpg322ur_qd_oled_x24"]["last_clean_unix_ms"].is_u64(),
        "ACKed Execute must persist last_clean_unix_ms: {usage_after_acked}"
    );
    assert_eq!(usage_after_acked["mpg322ur_qd_oled_x24"]["since_clean_seconds"], 0);

    // 3a. Pressing the native Cancel-role button ("Dismiss", triggered by Escape on macOS/Windows/Linux)
    //     calls dismiss_reminder with ZERO HID replies.
    backend.push_event(DaemonEvent::ReminderDue(make_pending(23, ReminderEvent::ForcedShortTime)));
    app.wait_for("id:pending-reminder-banner")?;
    notifier.push_press(reminder_notification_id(23));
    app.wait_until("escape/dismiss button dialog opened", Duration::from_secs(3), |s| s.dialogs().len() == 6)?;
    app.answer_dialog(DialogAnswer::Press("Dismiss".to_owned()))?;
    app.wait_for_gone("id:pending-reminder-banner", Duration::from_secs(3))?;
    app.wait_until("dismiss_reminder recorded for Dismiss button", Duration::from_secs(3), |_| {
        backend.dismissals() == vec![23]
    })?;
    assert_eq!(backend.replies().len(), 5, "Dismiss button / Escape must send zero HID replies");

    // 3b. DialogAnswer::Dismiss (closing without a button) ALSO calls dismiss_reminder with ZERO HID replies.
    backend.push_event(DaemonEvent::ReminderDue(make_pending(27, ReminderEvent::ForcedLongTime)));
    app.wait_for("id:pending-reminder-banner")?;
    notifier.push_press(reminder_notification_id(27));
    app.wait_until("dialog dismiss opened", Duration::from_secs(3), |s| s.dialogs().len() == 7)?;
    app.answer_dialog(DialogAnswer::Dismiss)?;
    app.wait_for_gone("id:pending-reminder-banner", Duration::from_secs(3))?;
    app.wait_until("dismiss_reminder recorded for DialogAnswer::Dismiss", Duration::from_secs(3), |_| {
        backend.dismissals() == vec![23, 27]
    })?;
    assert_eq!(backend.replies().len(), 5, "DialogAnswer::Dismiss must send zero HID replies");
    Ok(())
}

#[test]
fn reminder_cleared_on_disconnect_closes_notification_and_blocks_stale_click() -> Result<(), String> {
    let (_guard, backend, notifier) = acquire_env();
    let storage = MemoryStorage::new([("prefs_v1".to_owned(), r#"{"language":"en"}"#.to_owned())]);
    let mut app = start_with_storage(windowed_root::<MainPreview>(), storage, Clock::system());
    app.press("id:nav-oled_care")?;
    app.wait_for("id:panel-protect-reminders")?;

    // Case A: ReminderCleared(Disconnected) while pending closes OS notification & ignores stale click.
    backend.push_event(DaemonEvent::ReminderDue(make_pending(31, ReminderEvent::LongTime)));
    app.wait_for("id:pending-reminder-banner")?;
    app.wait_until("notification shown", Duration::from_secs(3), |_| notifier.shown().len() == 1)?;

    backend.push_event(DaemonEvent::ReminderCleared { id: 31, reason: ReminderClearReason::Disconnected });
    app.wait_for_gone("id:pending-reminder-banner", Duration::from_secs(3))?;
    assert!(notifier.closed_ids().contains(&reminder_notification_id(31)));

    notifier.push_press(reminder_notification_id(31));
    app.idle(Duration::from_millis(200))?;
    assert!(app.screen().dialogs().is_empty());
    assert!(backend.replies().is_empty());

    // Case B: ReminderCleared(Disconnected) while dialog is ALREADY open auto-closes it with zero sends.
    app.answer_dialogs_myself();
    backend.push_event(DaemonEvent::ReminderDue(make_pending(32, ReminderEvent::ShortTime)));
    app.wait_for("id:pending-reminder-banner")?;
    notifier.push_press(reminder_notification_id(32));
    app.wait_until("dialog opened", Duration::from_secs(3), |s| s.dialogs().len() == 1)?;
    assert!(app.pending_dialog().is_some());

    backend.push_event(DaemonEvent::ReminderCleared { id: 32, reason: ReminderClearReason::Disconnected });
    app.wait_for_gone("id:pending-reminder-banner", Duration::from_secs(3))?;
    app.wait_until("dialog auto-closed", Duration::from_secs(3), |_| true)?;
    app.idle(Duration::from_millis(150))?;
    assert!(app.pending_dialog().is_none());
    assert!(backend.replies().is_empty());
    assert!(backend.dismissals().is_empty());
    Ok(())
}

#[test]
fn reminder_delivery_failure_opens_fallback_dialog_and_disables_future_polling() -> Result<(), String> {
    let (_guard, backend, notifier) = acquire_env();
    notifier.set_permissions(NotificationPermission::Granted, NotificationPermission::Granted);
    notifier.set_show_result(false);

    let seeded_prefs = r#"{"language":"en","panel_reminders":true}"#.to_owned();
    let storage = MemoryStorage::new([("prefs_v1".to_owned(), seeded_prefs)]);
    let mut app = start_with_storage(windowed_root::<MainPreview>(), storage.clone(), Clock::system());
    app.press("id:nav-oled_care")?;

    // Startup enables polling since permission is Granted.
    app.wait_until("startup enabled polling", Duration::from_secs(3), |_| backend.enable_calls() == vec![true])?;

    app.answer_dialogs_myself();
    backend.push_event(DaemonEvent::ReminderDue(make_pending(41, ReminderEvent::ShortTime)));

    // 1. Delivery failure immediately disables future polling and resets prefs.panel_reminders = false.
    app.wait_for("text:/Couldn't deliver system notification/")?;
    app.wait_until("switch turned off", Duration::from_secs(3), |s| {
        s.accessibility_state("label:Panel Protect notifications").ok().and_then(|a| a.checked)
            == Some(nsh_core::Checked::False)
    })?;
    assert_eq!(backend.pause_calls(), 1);
    assert_eq!(backend.enable_calls(), vec![true, false]);
    let prefs_json: serde_json::Value = serde_json::from_str(&storage.entries()["prefs_v1"]).unwrap();
    assert_eq!(prefs_json["panel_reminders"], false);

    // 2. Fallback native decision dialog opened immediately and delivered user's Execute reply once.
    app.wait_until("fallback dialog opened", Duration::from_secs(3), |s| s.dialogs().len() == 1)?;
    assert_eq!(app.pending_dialog().and_then(|d| d.title.as_deref()), Some("Panel Protect recommended"));
    app.answer_dialog(DialogAnswer::Press("Run Panel Protect".to_owned()))?;
    app.wait_for("text:/Panel Protect request sent/")?;
    assert_eq!(backend.replies(), vec![(41, "/fake/x24-0".into(), ReminderEvent::ShortTime, ReminderReply::Execute)]);
    Ok(())
}

#[test]
fn external_device_updated_event_refreshes_ui_immediately() -> Result<(), String> {
    let (_guard, backend, _) = acquire_env();
    let mut panel = start(windowed_root::<TrayPanelPreview>());
    panel.wait_for("text:MPG 322UR X24")?;
    panel.wait_for("text:70")?;

    // Simulate an external CLI write changing brightness (offset 72) from 70 to 42. The event
    // only invalidates: the app reads the monitor again (its payload is never used).
    backend.set_raw_value_byte(72, 0x30 + 42);
    let mut stale = backend.daemon_read();
    stale.values[72] = 0x30 + 12;
    backend.push_event(DaemonEvent::DeviceUpdated(stale));

    panel.wait_for("text:42")?;
    Ok(())
}

#[test]
fn tray_scroll_reaches_the_last_quick_control_in_a_full_popup() -> Result<(), String> {
    let (_guard, backend, _) = acquire_env();
    let prefs = r#"{"language":"en","quick_controls":["brightness","contrast","sharpness","low_blue_light","saturation","gamma","power_led","rgb_led","auto_scan","auto_dim","static_screen_detection","alarm_clock","audio_mute"]}"#;
    let storage = MemoryStorage::new([("prefs_v1".to_owned(), prefs.to_owned())]);
    let mut panel = start_with_storage(windowed_root::<TrayPanelPreview>(), storage, Clock::system());
    panel.set_viewport(Size { width: px(320.0), height: px(560.0) })?;
    panel.wait_for("id:audio_mute")?;
    let bottom = |app: &Headless| -> Result<f32, String> {
        let row = app.screen().layout("id:audio_mute")?.ok_or("missing last control")?.bounds;
        Ok((row.origin.y + row.size.height).0)
    };
    assert!(bottom(&panel)? > 560.0);
    panel.scroll("id:tray-scroll", px(2000.0))?;
    assert!(bottom(&panel)? <= 560.0);
    assert_eq!(backend.write_count(), 0);
    Ok(())
}

/// The tray's Clean button confirms in place, with no native dialog (a sheet of the popup would
/// close with it): the first press only arms it, an unanswered arm folds back, the second press
/// starts Panel Protect.
#[test]
fn tray_clean_confirms_in_place() -> Result<(), String> {
    let (_guard, backend, _) = acquire_env();
    let mut panel = start_with_storage(windowed_root::<TrayPanelPreview>(), en_storage(None), Clock::system());
    panel.answer_dialogs_myself();
    panel.wait_for("role:button[Clean screen]")?;

    panel.press("role:button[Clean screen]")?;
    panel.wait_for("role:button[Confirm]")?;
    panel.idle(Duration::from_millis(150))?;
    assert_eq!(panel.screen().dialogs().len(), 0, "no native dialog from the tray");
    assert_eq!(backend.write_count(), 0, "the first press only arms");
    panel.wait_until("arm folds back", Duration::from_secs(6), |s| {
        s.count("role:button[Clean screen]").unwrap_or(0) == 1
    })?;
    assert_eq!(backend.write_count(), 0);

    panel.press("role:button[Clean screen]")?;
    panel.press("role:button[Confirm]")?;
    panel.wait_until("cleaning started", Duration::from_secs(3), |_| backend.write_count() == 1)?;
    assert_eq!(panel.screen().dialogs().len(), 0);
    Ok(())
}

/// The tray's armed Clean belongs to the monitor shown when it was armed: when a read replaces
/// it with another monitor (no disconnected state between), the arm folds back and nothing is
/// sent to either.
#[test]
fn tray_clean_arm_folds_back_when_another_monitor_is_shown() -> Result<(), String> {
    let (_guard, backend, _) = acquire_env();
    let mut panel = start_with_storage(windowed_root::<TrayPanelPreview>(), en_storage(None), Clock::system());
    panel.answer_dialogs_myself();
    panel.wait_for("role:button[Clean screen]")?;
    panel.press("role:button[Clean screen]")?;
    panel.wait_for("role:button[Confirm]")?;

    *backend.identity.lock().unwrap() = ("/fake/x24-other".into(), Some("SN999".into()));
    backend.push_event(DaemonEvent::DevicesChanged(Vec::new()));
    panel.wait_until("arm folds back", Duration::from_secs(3), |s| {
        s.count("role:button[Clean screen]").unwrap_or(0) == 1
    })?;
    assert_eq!(panel.screen().count("role:button[Confirm]")?, 0);
    panel.idle(Duration::from_millis(150))?;
    assert_eq!(backend.write_count(), 0, "nothing was sent to either monitor");
    Ok(())
}

#[test]
fn tray_shows_pending_reminder_banner_and_opens_dialog() -> Result<(), String> {
    let (_guard, backend, _) = acquire_env();
    let storage = MemoryStorage::new([("prefs_v1".to_owned(), r#"{"language":"en"}"#.to_owned())]);
    let mut panel = start_with_storage(windowed_root::<TrayPanelPreview>(), storage, Clock::system());
    panel.wait_for("text:MPG 322UR X24")?;

    backend.push_event(DaemonEvent::ReminderDue(make_pending(55, ReminderEvent::ShortTime)));
    panel.wait_for("id:tray-pending-reminder-banner")?;
    panel.on_dialog(|_| DialogAnswer::Press("Cancel".to_owned()));
    panel.press("id:tray-pending-reminder-banner >> text:Review reminder")?;
    panel.wait_for("text:Panel Protect reminder canceled")?;
    panel.wait_for_gone("id:tray-pending-reminder-banner", Duration::from_secs(3))?;
    assert_eq!(backend.replies(), vec![(55, "/fake/x24-0".into(), ReminderEvent::ShortTime, ReminderReply::Cancel)]);
    Ok(())
}

#[test]
fn multi_monitor_reminders_stay_tracked_and_transient_error_preserves_banner() -> Result<(), String> {
    let (_guard, backend, notifier) = acquire_env();
    let storage = MemoryStorage::new([("prefs_v1".to_owned(), r#"{"language":"en"}"#.to_owned())]);
    let mut app = start_with_storage(windowed_root::<MainPreview>(), storage, Clock::system());
    app.press("id:nav-oled_care")?;
    app.wait_for("id:panel-protect-reminders")?;

    // Emit reminders for two distinct monitors: monitor-a and monitor-b MUST both stay active.
    backend.push_event(DaemonEvent::ReminderDue(make_pending_for(
        101,
        "/fake/monitor-a",
        Some("SN-A"),
        ReminderEvent::ShortTime,
    )));
    backend.push_event(DaemonEvent::ReminderDue(make_pending_for(
        102,
        "/fake/monitor-b",
        Some("SN-B"),
        ReminderEvent::LongTime,
    )));

    app.wait_for("id:pending-reminder-banner-101")?;
    app.wait_for("id:pending-reminder-banner-102")?;
    assert!(app.shows("Panel Protect recommended — MPG 322UR X24 (SN-A)"), "{}", shot(&app));
    assert!(app.shows("Extended Panel Protect recommended — MPG 322UR X24 (SN-B)"), "{}", shot(&app));
    app.wait_until("both notifications shown", Duration::from_secs(3), |_| notifier.shown().len() == 2)?;
    // The fake shows each on its own blocking task, so they may arrive in either order.
    for monitor in ["MPG 322UR X24 (SN-A)", "MPG 322UR X24 (SN-B)"] {
        assert_eq!(notifier.shown().iter().filter(|n| n.body.contains(monitor)).count(), 1, "{monitor}");
    }

    // Pre-send transient error (Busy) on monitor B keeps banner 102 reviewable (no premature clear!).
    backend.set_reply_error_once(Some(DeviceError::Busy));
    app.on_dialog(|d| {
        assert!(d.message.as_deref().is_some_and(|m| m.contains("SN-B")));
        DialogAnswer::Press("Cancel".to_owned())
    });
    app.press("id:pending-reminder-banner-102 >> text:Review reminder")?;
    app.wait_for("text:/MSI Gaming Intelligence is using the monitor/")?;
    app.idle(Duration::from_millis(150))?;
    assert!(
        app.screen().count("id:pending-reminder-banner-102")? == 1,
        "transient error must not drop pending reminder before worker clears it"
    );
    assert!(app.screen().count("id:pending-reminder-banner-101")? == 1);

    // Retrying monitor B succeeds and clears only banner 102 while keeping monitor A (101) active.
    app.press("id:pending-reminder-banner-102 >> text:Review reminder")?;
    app.wait_for("text:Panel Protect reminder canceled")?;
    app.wait_for_gone("id:pending-reminder-banner-102", Duration::from_secs(3))?;
    assert_eq!(app.screen().count("id:pending-reminder-banner-101")?, 1);

    // Resolving monitor A afterwards sends Execute to monitor A and clears all banners.
    app.on_dialog(|d| {
        assert!(d.message.as_deref().is_some_and(|m| m.contains("SN-A")));
        DialogAnswer::Press("Run Panel Protect".to_owned())
    });
    app.press("id:pending-reminder-banner-101 >> text:Review reminder")?;
    app.wait_for("text:/Panel Protect request sent/")?;
    app.wait_for_gone("id:pending-reminder-banner", Duration::from_secs(3))?;
    assert_eq!(
        backend.replies(),
        vec![
            (102, "/fake/monitor-b".into(), ReminderEvent::LongTime, ReminderReply::Cancel),
            (101, "/fake/monitor-a".into(), ReminderEvent::ShortTime, ReminderReply::Execute),
        ]
    );
    Ok(())
}

#[test]
fn cross_session_stale_notification_id_is_ignored() -> Result<(), String> {
    let (_guard, backend, notifier) = acquire_env();
    let storage = MemoryStorage::new([("prefs_v1".to_owned(), r#"{"language":"en"}"#.to_owned())]);
    let mut app = start_with_storage(windowed_root::<MainPreview>(), storage, Clock::system());
    app.press("id:nav-oled_care")?;
    app.wait_for("id:panel-protect-reminders")?;

    backend.push_event(DaemonEvent::ReminderDue(make_pending(1, ReminderEvent::ShortTime)));
    app.wait_for("id:pending-reminder-banner")?;

    app.answer_dialogs_myself();
    // Stale notification from a prior launch (different session tag) and legacy unscoped format.
    notifier.push_press("panel-reminder:other-session:1");
    notifier.push_press("panel-reminder:1");
    app.idle(Duration::from_millis(200))?;
    assert!(app.screen().dialogs().is_empty(), "stale cross-session notification ID must never open a dialog");
    assert!(backend.replies().is_empty());

    // Current session ID opens the dialog normally.
    notifier.push_press(reminder_notification_id(1));
    app.wait_until("current-session notification opens dialog", Duration::from_secs(3), |s| s.dialogs().len() == 1)?;
    app.answer_dialog(DialogAnswer::Press("Dismiss".to_owned()))?;
    app.wait_for_gone("id:pending-reminder-banner", Duration::from_secs(3))?;
    assert!(backend.replies().is_empty());
    Ok(())
}

#[nsh_core::prelude::component]
fn MainPreviewWithReminderOffProbe() -> impl nsh_core::prelude::IntoElement {
    use nsh_core::prelude::*;
    moncontrol_app::store::start();
    let s = moncontrol_app::store::store();
    view().flex_1().child(moncontrol_app::main_window::shell()).child(
        nsh_base::button()
            .test_id("probe-reminders-off")
            .w(px(4.0))
            .h(px(4.0))
            .on_press(move || s.set_panel_reminders(false)),
    )
}

#[test]
fn toggle_off_while_enable_or_permission_in_flight_wins_cleanly() -> Result<(), String> {
    let (_guard, backend, notifier) = acquire_env();
    let storage = MemoryStorage::new([("prefs_v1".to_owned(), r#"{"language":"en"}"#.to_owned())]);
    let mut app =
        start_with_storage(windowed_root::<MainPreviewWithReminderOffProbe>(), storage.clone(), Clock::system());
    app.press("id:nav-oled_care")?;
    app.wait_for("id:panel-protect-reminders")?;

    // Case A: Toggle Off while OS permission prompt (`request_permission`) is still in flight.
    let perm_gate = Arc::new(Gate::new());
    notifier.set_request_gate(Some(Arc::clone(&perm_gate)));
    app.press("label:Panel Protect notifications")?;
    assert!(perm_gate.wait_until_entered(Duration::from_secs(3)), "request_permission should have started");
    // Turn reminders off BEFORE permission resolves.
    app.press("id:probe-reminders-off")?;
    app.wait_until("off call sent", Duration::from_secs(3), |_| backend.enable_calls() == vec![false])?;
    perm_gate.release();
    app.idle(Duration::from_millis(200))?;
    assert_eq!(
        backend.enable_calls(),
        vec![false],
        "in-flight permission grant must NOT enable polling after user toggled Off"
    );
    assert_eq!(
        app.screen().accessibility_state("label:Panel Protect notifications")?.checked,
        Some(nsh_core::Checked::False)
    );
    let prefs_json: serde_json::Value = serde_json::from_str(&storage.entries()["prefs_v1"]).unwrap();
    assert_eq!(prefs_json["panel_reminders"], false);

    // Case B: Toggle Off via visible switch while `set_reminders_enabled(true)` is in flight.
    let enable_gate = Arc::new(Gate::new());
    backend.set_enable_true_gate(Some(Arc::clone(&enable_gate)));
    app.press("label:Panel Protect notifications")?;
    assert!(enable_gate.wait_until_entered(Duration::from_secs(3)), "set_reminders_enabled(true) should be in flight");
    // Switch now visibly shows On while enable is in flight; clicking it turns it Off immediately!
    app.wait_until("switch shows On while enable in flight", Duration::from_secs(3), |s| {
        s.accessibility_state("label:Panel Protect notifications").ok().and_then(|a| a.checked)
            == Some(nsh_core::Checked::True)
    })?;
    app.press("label:Panel Protect notifications")?;
    app.wait_until("switch immediately flips Off", Duration::from_secs(3), |s| {
        s.accessibility_state("label:Panel Protect notifications").ok().and_then(|a| a.checked)
            == Some(nsh_core::Checked::False)
    })?;
    // Now let the earlier in-flight enable(true) finish; follow-up disable(false) MUST win!
    enable_gate.release();
    // Follow-up disable(false) emits no UI change (switch is already Off), so poll backend calls directly.
    let deadline = std::time::Instant::now() + Duration::from_secs(3);
    loop {
        app.idle(Duration::from_millis(50))?;
        let calls = backend.enable_calls();
        if calls.contains(&true) && calls.last() == Some(&false) {
            break;
        }
        if std::time::Instant::now() >= deadline {
            return Err(format!("expected follow-up disable(false) after enable(true); got {calls:?}"));
        }
    }
    let prefs_json: serde_json::Value = serde_json::from_str(&storage.entries()["prefs_v1"]).unwrap();
    assert_eq!(prefs_json["panel_reminders"], false);
    Ok(())
}

#[test]
fn non_ipc_owner_and_busy_backend_refuse_reminder_polling() -> Result<(), String> {
    let (_guard, backend, notifier) = acquire_env();
    notifier.set_permissions(NotificationPermission::Granted, NotificationPermission::Granted);

    // Case A: Startup with persisted panel_reminders=true on non-IPC-owner resets to false and never polls.
    backend.set_ipc_owner(false);
    let storage =
        MemoryStorage::new([("prefs_v1".to_owned(), r#"{"language":"en","panel_reminders":true}"#.to_owned())]);
    let mut app = start_with_storage(windowed_root::<MainPreview>(), storage.clone(), Clock::system());
    app.press("id:nav-oled_care")?;
    app.wait_for("id:panel-protect-reminders")?;
    app.wait_until("startup resets non-owner panel_reminders", Duration::from_secs(3), |s| {
        s.accessibility_state("label:Panel Protect notifications").ok().and_then(|a| a.checked)
            == Some(nsh_core::Checked::False)
    })?;
    assert!(backend.enable_calls().is_empty());

    // Case B: User clicking On on non-IPC-owner shows primary-instance toast and never enables polling.
    app.press("label:Panel Protect notifications")?;
    app.wait_for("text:/only the primary instance can enable Panel Protect notifications/")?;
    assert!(backend.enable_calls().is_empty());
    assert_eq!(
        app.screen().accessibility_state("label:Panel Protect notifications")?.checked,
        Some(nsh_core::Checked::False)
    );

    // Case C: Even if is_ipc_owner is true, backend Busy error rolls back toggle to false.
    backend.set_ipc_owner(true);
    backend.set_enable_error(Some(DeviceError::Busy));
    app.press("label:Panel Protect notifications")?;
    app.wait_for("text:/MSI Gaming Intelligence is using the monitor/")?;
    app.wait_until("toggle rolled back to false on Busy", Duration::from_secs(3), |s| {
        s.accessibility_state("label:Panel Protect notifications").ok().and_then(|a| a.checked)
            == Some(nsh_core::Checked::False)
    })?;
    assert!(backend.enable_calls().is_empty());
    let prefs_json: serde_json::Value = serde_json::from_str(&storage.entries()["prefs_v1"]).unwrap();
    assert_eq!(prefs_json["panel_reminders"], false);
    Ok(())
}

#[test]
fn pinned_monitor_ignores_other_device_updates_and_reprompts_on_changed_effects() -> Result<(), String> {
    let (_guard, backend, _) = acquire_env();

    // Seed an imported RTS profile with brightness = 90 so switching to RTS has side effects.
    let seeded_profiles = serde_json::json!([
        {
            "profile": {
                "model": "mpg322ur_qd_oled_x24",
                "mode": "rts",
                "data": {
                    "cmds": { "Image.Brightness": [90, true, true] },
                    "nums": {}
                }
            },
            "source": "imported"
        }
    ])
    .to_string();
    let storage = MemoryStorage::new([
        ("prefs_v1".to_owned(), r#"{"language":"en"}"#.to_owned()),
        ("mode_profiles_v1".to_owned(), seeded_profiles),
    ]);
    let mut app = start_with_storage(windowed_root::<MainPreview>(), storage, Clock::system());
    app.press("label:Modes")?;
    app.wait_for("text:70")?;

    // 1. DeviceUpdated for a DIFFERENT monitor path MUST NOT overwrite the displayed monitor!
    let mut other_monitor = backend.daemon_read();
    other_monitor.path = "/fake/x24-other".into();
    other_monitor.serial = Some("SN999".into());
    other_monitor.values[72] = 0x30 + 12;
    backend.push_event(DaemonEvent::DeviceUpdated(other_monitor));
    app.idle(Duration::from_millis(200))?;
    assert!(app.shows("70"), "other monitor's DeviceUpdated must not hijack UI: {}", shot(&app));
    assert!(!app.shows("12"), "{}", shot(&app));

    // 2. Start mode switch to RTS (side effects include Brightness: 70 → 90).
    app.press("label:Modes")?;
    app.wait_for("id:tab-rts")?;
    app.answer_dialogs_myself();
    app.press("id:tab-rts")?;
    app.wait_until("first mode switch confirmation opened", Duration::from_secs(3), |s| s.dialogs().len() == 1)?;
    assert!(
        app.pending_dialog().and_then(|d| d.message.as_deref()).is_some_and(|m| m.contains("70 → 90")),
        "expected Brightness: 70 → 90 in first prompt, got {:?}",
        app.pending_dialog().and_then(|d| d.message.as_deref())
    );

    // 3. While the confirmation dialog is open, simulate a concurrent CLI write on the SAME monitor
    //    changing brightness from 70 to 42 and pushing DeviceUpdated.
    backend.set_raw_value_byte(72, 0x30 + 42);
    let concurrent_read = backend.daemon_read();
    backend.push_event(DaemonEvent::DeviceUpdated(concurrent_read));
    app.idle(Duration::from_millis(150))?;

    // 4. Approving the stale first prompt MUST NOT apply unreviewed effects; it MUST re-prompt
    //    with the updated side effect (Brightness: 42 → 90)!
    let writes_before = backend.write_count();
    app.answer_dialog(DialogAnswer::Press("Apply".to_owned()))?;
    app.wait_until("second re-prompt dialog opened with updated side effects", Duration::from_secs(3), |s| {
        s.dialogs().len() == 2
    })?;
    assert_eq!(
        backend.write_count(),
        writes_before,
        "stale confirmation must NOT write before user reviews updated effects"
    );
    assert!(
        app.pending_dialog().and_then(|d| d.message.as_deref()).is_some_and(|m| m.contains("42 → 90")),
        "expected updated Brightness: 42 → 90 in re-prompt, got {:?}",
        app.pending_dialog().and_then(|d| d.message.as_deref())
    );

    // 5. Approving the refreshed prompt applies once, targeting the pinned (path, serial).
    app.answer_dialog(DialogAnswer::Press("Apply".to_owned()))?;
    wait_selected(&mut app, "rts")?;
    assert_eq!(backend.write_count(), writes_before + 1);
    let expected_target = Some(DeviceTarget { path: "/fake/x24-0".into(), serial: Some("SN001".into()) });
    assert!(
        !backend.write_targets().is_empty() && backend.write_targets().iter().all(|t| t == &expected_target),
        "all writes must carry the pinned displayed monitor target: {:?}",
        backend.write_targets()
    );
    Ok(())
}

#[cfg(target_os = "macos")]
static MAIN_OPEN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

#[cfg(target_os = "macos")]
#[nsh_core::prelude::component]
fn DockProbe() -> impl nsh_core::prelude::IntoElement {
    nsh_core::prelude::effect(|| {
        MAIN_OPEN.store(moncontrol_app::store::store().main_window_open(), std::sync::atomic::Ordering::SeqCst);
    });
    App::element(())
}

#[cfg(target_os = "macos")]
#[test]
fn dock_follows_main_window_lifetime() -> Result<(), String> {
    use std::sync::atomic::Ordering::SeqCst;
    let (_guard, _backend) = acquire_backend();
    let storage = MemoryStorage::new(std::iter::empty::<(String, String)>());
    let mut app = start_with_storage(Root::of::<DockProbe>(), storage, Clock::system());
    app.wait_for("text:MPG 322UR X24")?;
    assert!(MAIN_OPEN.load(SeqCst));
    app.press_window_close("main")?;
    assert!(!MAIN_OPEN.load(SeqCst));
    app.reopen()?;
    app.wait_for("text:MPG 322UR X24")?;
    assert!(MAIN_OPEN.load(SeqCst));
    Ok(())
}

#[test]
fn app_window_model_v2_lifecycle() -> Result<(), String> {
    let (_guard, _backend) = acquire_backend();

    // 1. First launch (empty storage) opens the main window automatically and persists prefs.
    let storage = MemoryStorage::new(std::iter::empty::<(String, String)>());
    let mut app = start_with_storage(Root::of::<App>(), storage.clone(), Clock::system());
    app.wait_for("text:MPG 322UR X24")?;
    assert_eq!(app.window_ids()?, vec!["main".to_owned()]);
    assert!(storage.entries().contains_key("prefs_v1"));

    // 2. Closing the main window closes it without quitting the tray app (`QuitMode::Explicit`).
    app.press_window_close("main")?;
    assert!(app.window_ids()?.is_empty());
    assert!(!app.quit(), "closing the main window must keep the tray app running");

    // 3. Reopen opens the main window again.
    app.reopen()?;
    app.wait_for("text:MPG 322UR X24")?;
    assert_eq!(app.window_ids()?, vec!["main".to_owned()]);
    drop(app);

    // 4. Subsequent launch (existing prefs) starts tray-only on Windows too, and reopen shows main
    //    without quitting when closed.
    let mut config = EngineConfig {
        viewport: Size::new(px(1100.0), px(900.0)),
        storage: Some(storage),
        clock: Clock::system(),
        ..EngineConfig::new(Root::of::<App>())
    };
    config.environment.os = Os::Windows;
    let mut app2 = Headless::start(config).unwrap();
    app2.first_render().unwrap();
    assert!(app2.window_ids()?.is_empty(), "subsequent launch must start tray-only");
    app2.reopen()?;
    app2.wait_for("text:MPG 322UR X24")?;
    assert_eq!(app2.window_ids()?, vec!["main".to_owned()]);
    app2.press_window_close("main")?;
    assert!(app2.window_ids()?.is_empty());
    assert!(!app2.quit(), "Windows tray app must not quit when main window closes");
    Ok(())
}

/// Visible texts that stick out of a view around them, up to the nearest scroll view.
fn clipped_texts(app: &Headless) -> Vec<String> {
    let nodes = app.screen().layout_nodes();
    let by_id: std::collections::HashMap<_, _> = nodes.iter().map(|n| (n.id, n)).collect();
    let mut out = Vec::new();
    for (node, text) in nodes.iter().filter(|n| !n.hidden).filter_map(|n| Some((n, &n.text.as_ref()?.text.text))) {
        let (top, bottom) = (node.bounds.origin.y.0, node.bounds.origin.y.0 + node.bounds.size.height.0);
        let mut parent = by_id.get(&node.parent);
        while let Some(p) = parent.filter(|p| p.scroll.is_none()) {
            let (p_top, p_bottom) = (p.bounds.origin.y.0, p.bounds.origin.y.0 + p.bounds.size.height.0);
            if top < p_top - 0.5 || bottom > p_bottom + 0.5 {
                out.push(format!("{text:?} {top}..{bottom} in {:?} {p_top}..{p_bottom}", p.test_id));
                break;
            }
            parent = by_id.get(&p.parent);
        }
    }
    out
}

/// Windows' largest text size (225%) at the window's minimum size: controls grow with their
/// labels on every page and in the tray panel, so no text is cut.
#[test]
fn controls_grow_with_the_largest_text_size() -> Result<(), String> {
    let (_guard, _) = acquire_backend();
    let mut app = start_on(Os::Windows, windowed_root::<MainPreview>(), en_storage(None), Clock::system());
    app.set_viewport(Size::new(px(760.0), px(520.0)))?;
    app.wait_for("id:overview-mode")?;
    let height = |app: &Headless, sel: &str| app.screen().layout(sel).unwrap().unwrap().bounds.size.height.0;
    app.press("id:nav-modes")?;
    app.wait_for("id:tab-user")?;
    assert_eq!(height(&app, "id:tab-user"), 24.0, "the default size keeps its height");
    let middle = |sel: &str| {
        let b = app.screen().layout(sel).unwrap().unwrap_or_else(|| panic!("no {sel}")).bounds;
        b.origin.y.0 + b.size.height.0 / 2.0
    };
    let (row, label) = (middle("id:brightness"), middle("id:brightness >> text:Brightness"));
    assert!((row - label).abs() <= 1.0, "a row's label is centred: {label} in {row}");
    app.set_environment("text at 225%", |e| e.font_scale = 2.25)?;
    app.idle(Duration::from_millis(200))?;
    assert!(height(&app, "id:tab-user") > 24.0, "the tab grew");
    for (page, marker) in [
        ("dashboard", "id:overview-oled_care"),
        ("oled_care", "id:pixel_shift"),
        ("ai", "id:crosshair"),
        ("gaming", "id:alarm_clock_preset"),
        ("modes", "id:tab-user"),
        ("input", "id:input-2"),
        ("pip", "id:pbp"),
        ("general", "id:info_on_screen"),
        ("preferences", "id:keep-running"),
    ] {
        app.press(&format!("id:nav-{page}"))?;
        app.wait_for(marker)?;
        app.idle(Duration::from_millis(300))?;
        assert_eq!(clipped_texts(&app), Vec::<String>::new(), "{page}");
        assert_eq!(overlapping_texts(&app), Vec::<String>::new(), "{page}");
    }

    let mut panel = start_on(Os::Windows, windowed_root::<TrayPanelPreview>(), en_storage(None), Clock::system());
    panel.wait_for("label:Brightness")?;
    panel.set_environment("text at 225%", |e| e.font_scale = 2.25)?;
    panel.idle(Duration::from_millis(300))?;
    assert_eq!(clipped_texts(&panel), Vec::<String>::new(), "tray panel");
    assert_eq!(overlapping_texts(&panel), Vec::<String>::new(), "tray panel");
    Ok(())
}

/// Whether the views `a` and `b` name share any room.
fn overlap(app: &Headless, a: &str, b: &str) -> bool {
    let of = |sel: &str| app.screen().layout(sel).unwrap().unwrap_or_else(|| panic!("no {sel}")).bounds;
    let (a, b) = (of(a), of(b));
    let apart = |a0: f32, a1: f32, b0: f32, b1: f32| a0 + a1 <= b0 + 0.5 || b0 + b1 <= a0 + 0.5;
    !(apart(a.origin.x.0, a.size.width.0, b.origin.x.0, b.size.width.0)
        || apart(a.origin.y.0, a.size.height.0, b.origin.y.0, b.size.height.0))
}

/// Pairs of texts drawn over each other, anywhere on the page. A list that scrolls inside the
/// page hides what lies outside it, so only the part inside counts.
fn overlapping_texts(app: &Headless) -> Vec<String> {
    let nodes = app.screen().layout_nodes();
    let by_id: std::collections::HashMap<_, _> = nodes.iter().map(|n| (n.id, n)).collect();
    let shown = |n: &nsh_testing::LayoutNode| {
        let mut b = n.bounds;
        let (mut list, mut parent) = (None, by_id.get(&n.parent));
        while let Some(p) = parent {
            if p.scroll.is_some() {
                // `list` has a scroll around it, so it isn't the page's own.
                if let Some(l) = list.replace(p.bounds) {
                    let bottom = (b.origin.y.0 + b.size.height.0).min(l.origin.y.0 + l.size.height.0);
                    b.origin.y = px(b.origin.y.0.max(l.origin.y.0));
                    b.size.height = px((bottom - b.origin.y.0).max(0.0));
                }
            }
            parent = by_id.get(&p.parent);
        }
        b
    };
    let texts: Vec<_> = nodes
        .iter()
        .filter(|n| !n.hidden)
        .filter_map(|n| Some((shown(n), n.text.as_ref()?.text.text.to_string())))
        .filter(|(b, t)| !t.is_empty() && b.size.width.0 > 1.0)
        .collect();
    let mut out = Vec::new();
    for (i, (a, at)) in texts.iter().enumerate() {
        for (b, bt) in &texts[i + 1..] {
            let w = (a.origin.x.0 + a.size.width.0).min(b.origin.x.0 + b.size.width.0) - a.origin.x.0.max(b.origin.x.0);
            let h =
                (a.origin.y.0 + a.size.height.0).min(b.origin.y.0 + b.size.height.0) - a.origin.y.0.max(b.origin.y.0);
            if w > 1.0 && h > 1.0 {
                out.push(format!("{at:?} / {bt:?}: {w} x {h}"));
            }
        }
    }
    out
}

/// At 225% in the smallest window the wider digit fields still have room of their own: the
/// crosshair's Y field is clear of the preview, whose press would move the crosshair, and the
/// timer's fields are clear of their labels.
#[test]
fn digit_fields_keep_clear_of_their_neighbours_at_the_largest_text_size() -> Result<(), String> {
    let (_guard, backend) = acquire_backend();
    let mut app = start_on(Os::Windows, windowed_root::<MainPreview>(), en_storage(None), Clock::system());
    app.set_viewport(Size::new(px(760.0), px(520.0)))?;
    app.set_environment("text at 225%", |e| e.font_scale = 2.25)?;
    app.press("id:nav-ai")?;
    app.wait_for("id:crosshair")?;
    if !app.screen().matches("id:crosshair-position")? {
        app.press("id:crosshair >> role:switch")?;
    }
    app.wait_for("id:crosshair-position")?;
    app.idle(Duration::from_millis(400))?;
    let before = backend.write_count();
    for coord in ["id:crosshair-coord-x", "id:crosshair-coord-y"] {
        assert!(!overlap(&app, coord, "id:crosshair-preview"), "{coord} lies under the preview");
    }
    assert!(!overlap(&app, "id:crosshair-coord-x", "id:crosshair-coord-y"));
    app.press("id:crosshair-coord-y >> role:button")?;
    app.wait_for("id:crosshair-coord-y >> role:textbox")?;
    assert_eq!(backend.write_count(), before, "opening the field writes nothing");

    app.press("id:nav-gaming")?;
    app.press("id:alarm_clock_preset >> text:Edit durations…")?;
    app.wait_for("text:Duration 1")?;
    app.idle(Duration::from_millis(400))?;
    let fields: Vec<_> =
        app.screen().layout_nodes().into_iter().filter(|n| n.kind == nsh_core::ViewKind::Input && !n.hidden).collect();
    assert_eq!(fields.len(), 8, "four durations of two fields");
    for n in 1..=4 {
        let label = app.screen().layout(&format!("text:Duration {n}"))?.ok_or("no label")?.bounds;
        for f in &fields {
            let f = f.bounds;
            let same_line = f.origin.y.0 < label.origin.y.0 + label.size.height.0
                && label.origin.y.0 < f.origin.y.0 + f.size.height.0;
            assert!(!same_line || f.origin.x.0 >= label.origin.x.0 + label.size.width.0, "a field covers Duration {n}");
        }
    }
    let save = app.screen().layout("role:button[Save]")?.ok_or("no Save")?.bounds;
    assert!(save.origin.y.0 + save.size.height.0 <= 520.0, "Save is inside the window: {save:?}");
    Ok(())
}

/// The arrow keys show which item of a menu they are on.
#[test]
fn a_menu_highlights_the_item_the_arrow_keys_are_on() -> Result<(), String> {
    let (_guard, _) = acquire_backend();
    let mut app = start_with_storage(windowed_root::<MainPreview>(), en_storage(None), Clock::system());
    app.press("id:nav-modes")?;
    app.press("label:More profile actions")?;
    let fill = |app: &Headless, item: &str| {
        app.screen().view_style(&format!("role:menuitem[{item}]")).unwrap().unwrap().background_color
    };
    let (import, restore) = ("Import Gaming Intelligence profiles…", "Restore profiles…");
    app.wait_for(&format!("text:{import}"))?;
    app.press_key("down")?;
    app.idle(Duration::from_millis(200))?;
    assert_ne!(fill(&app, import), fill(&app, restore), "the first item is highlighted");
    let highlighted = fill(&app, import);
    app.press_key("down")?;
    app.idle(Duration::from_millis(200))?;
    assert_eq!(fill(&app, restore), highlighted, "the highlight moved to the second");
    assert_ne!(fill(&app, import), highlighted);
    Ok(())
}

/// A read-only model shows OLED Care levels as the OSD counts them, from 1.
#[test]
fn a_read_only_model_shows_one_based_levels() -> Result<(), String> {
    let (_guard, backend) = acquire_backend();
    *backend.model.lock().unwrap() = ModelId::Mpg271qrQdOledX50;
    *backend.state.lock().unwrap() = fixtures::mpg271qr_qd_oled_x50();
    let mut app = start_with_storage(windowed_root::<MainPreview>(), en_storage(None), Clock::system());
    app.press("id:nav-oled_care")?;
    app.wait_for("id:static_screen_level >> text:3")?;
    app.wait_for("id:auto_dim_level >> text:6")?;
    app.wait_for("id:multi_logo_level >> text:Level 1")?;
    assert_eq!(app.screen().count("id:static_screen_level >> role:adjustable")?, 0, "read-only");
    assert_eq!(backend.write_count(), 0);
    Ok(())
}

/// A read-only setting the monitor disables shows "—" and why, never the parser's default
/// (Brightness 80 here, though the report holds 70), in the window and the tray panel.
#[test]
fn a_disabled_read_only_setting_shows_no_value() -> Result<(), String> {
    let (_guard, backend) = acquire_backend();
    *backend.model.lock().unwrap() = ModelId::Mpg341cqrQdOledX36;
    *backend.state.lock().unwrap() = fixtures::mpg341cqr_qd_oled_x36_disabled();
    let (values, status) = fixtures::mpg341cqr_qd_oled_x36_disabled();
    let snap = ModelId::Mpg341cqrQdOledX36.snapshot(&values, &status).map_err(|e| e.to_string())?;
    let brightness = snap.settings.iter().find(|v| v.id == "brightness").ok_or("no brightness")?;
    assert_eq!((brightness.value, brightness.available), (80, false), "the default is what must not show");

    let mut app = start_with_storage(windowed_root::<MainPreview>(), en_storage(None), Clock::system());
    app.press("id:nav-modes")?;
    app.wait_for("id:brightness >> text:—")?;
    app.wait_for("id:brightness >> text:Unavailable while AI Brightness is Auto or Custom.")?;
    app.wait_for("id:contrast >> text:70")?;
    app.wait_for("id:contrast >> text:Change this on the monitor.")?;
    app.press("id:nav-pip")?;
    app.wait_for("id:pbp >> text:—")?;
    app.wait_for("id:pbp >> text:Not available right now.")?;
    app.press("id:nav-input")?;
    app.wait_for("id:input-2 >> text:Current")?;

    let mut panel = start_with_storage(windowed_root::<TrayPanelPreview>(), en_storage(None), Clock::system());
    panel.wait_for("id:brightness >> text:—")?;
    assert_eq!(panel.screen().count("id:brightness >> text:80")?, 0);
    assert_eq!(backend.write_count(), 0);
    Ok(())
}

/// A short-command model shows every setting it reported, by its own option names or as a plain
/// number, "—" for a silent one, and none of the MPG 322UR QD-OLED X24's names, notes or hiding.
#[test]
fn a_short_command_model_shows_only_what_it_reported() -> Result<(), String> {
    use moncontrol_protocol::{short, short_models::ShortModel};
    let (_guard, backend) = acquire_backend();
    let m = ShortModel::Mpg321urx;
    let mut values = b"5b00150V21\r".to_vec();
    for &id in m.reads(Some(21)) {
        let value: &[u8; 3] = match id {
            14 => {
                values.extend([0; 11]);
                continue;
            }
            16 => b"070",
            19 | 34 | 105 => b"001",
            125 => b"004",
            20 => b"002",
            40 => b"\x90\x91\x94",
            // sRGB, whose OSD menu hides Contrast on the MPG 322UR QD-OLED X24.
            50 => b"013",
            _ => b"000",
        };
        values.extend(b"5b");
        values.extend(&short::by_id(id).ok_or("unknown read")?.query[2..7]);
        values.extend(value);
        values.push(b'\r');
    }
    *backend.model.lock().unwrap() = ModelId::Short(m);
    *backend.state.lock().unwrap() = (values, Vec::new());

    let mut app = start_with_storage(windowed_root::<MainPreview>(), en_storage(None), Clock::system());
    // Overview: what it reported, no cleaning (it has no Panel Protect).
    app.wait_for("id:overview-brightness >> text:70")?;
    app.wait_for("id:overview-mode >> text:sRGB")?;
    app.wait_for("id:overview-input_source >> text:2")?;
    app.wait_for("id:overview-total_use")?;
    app.wait_for("text:MonControl can only read this model's settings for now")?;
    assert_eq!(app.screen().count("role:button[Clean screen]")?, 0);
    assert_eq!(app.screen().count("text:Since last cleaning")?, 0);
    assert_eq!(app.screen().count("id:overview-quick")?, 0, "nothing to control on a read-only model");
    app.press("id:nav-oled_care")?;
    // Static Screen Detection is off here; its level is still a value the monitor reported.
    app.wait_for("id:static_screen_detection >> text:Off")?;
    app.wait_for("id:static_screen_level >> text:5")?;
    assert_eq!(app.screen().count("text:Reducing effect depends on Brightness or DisplayHDR.")?, 0);
    app.press("id:nav-modes")?;
    app.wait_for("id:brightness >> text:70")?;
    app.wait_for("id:contrast >> text:0")?;
    app.wait_for("id:color_temperature >> text:1")?;
    app.wait_for("id:color_g >> text:97")?;
    app.wait_for("id:professional_mode >> text:User")?;
    assert_eq!(app.screen().count("text:6500K")?, 0, "another model's option");
    app.press("id:nav-ai")?;
    app.wait_for("id:crosshair_icon >> text:0")?;
    app.press("id:nav-gaming")?;
    app.wait_for("id:mprt >> text:—")?;
    app.wait_for("id:mprt >> text:Not available right now.")?;
    app.wait_for("id:kvm_upstream >> text:1")?;
    app.wait_for("id:refresh_rate_hz >> text:0")?;
    assert_eq!(app.screen().count("id:refresh_rate_hz >> text:Change this on the monitor.")?, 0, "a reading");
    app.press("id:nav-input")?;
    app.wait_for("id:input_source >> text:2")?;
    assert_eq!(app.screen().count("id:input-2")?, 0);
    app.press("id:nav-pip")?;
    app.wait_for("id:pip_pbp_mode >> text:PIP")?;
    app.press("id:nav-general")?;
    app.wait_for("id:navi_key_up >> text:0")?;
    assert_eq!(app.screen().count("role:adjustable")?, 0, "read-only");
    assert_eq!(app.screen().count("role:switch")?, 0, "read-only");
    assert_eq!(backend.write_count(), 0);
    Ok(())
}

/// Every page renders and shows its content on each desktop's platform tokens (Fluent on
/// Windows, GTK fallbacks on Linux) — a headless check of the shared layout, not a visual one.
#[test]
fn every_page_renders_on_each_desktop() -> Result<(), String> {
    let (_guard, _) = acquire_backend();
    let pages = [
        ("dashboard", "id:overview-oled_care"),
        ("oled_care", "id:pixel_shift"),
        ("ai", "id:crosshair"),
        ("gaming", "id:alarm_clock_preset"),
        ("modes", "id:tab-user"),
        ("input", "id:input-2"),
        ("pip", "id:pbp"),
        ("general", "id:info_on_screen"),
        ("preferences", "id:keep-running"),
    ];
    for os in [Os::MacOs, Os::Windows, Os::Linux] {
        let storage = MemoryStorage::new([("prefs_v1".to_owned(), r#"{"language":"en"}"#.to_owned())]);
        let mut app = start_on(os, windowed_root::<MainPreview>(), storage, Clock::system());
        for (page, marker) in pages {
            app.press(&format!("id:nav-{page}"))?;
            app.wait_for(marker).map_err(|e| format!("{os:?} {page}: {e}"))?;
        }
        // The read-only rows say so, and the Input Source list marks the current input (DP).
        app.press("id:nav-input")?;
        app.wait_for("id:input-2 >> text:Current")?;
        app.wait_for("id:type_c_pd_charge >> text:/^Change this on the monitor\\./")?;
    }
    Ok(())
}

/// The timer's durations are edited together: Cancel (or Escape) writes nothing; Save writes
/// only the slots that changed, each as its own planned and verified write.
#[test]
fn timer_durations_dialog_writes_only_on_save() -> Result<(), String> {
    let (_guard, backend) = acquire_backend();
    let storage = MemoryStorage::new([("prefs_v1".to_owned(), r#"{"language":"en"}"#.to_owned())]);
    let mut app = start_with_storage(windowed_root::<MainPreview>(), storage, Clock::system());
    app.press("id:nav-gaming")?;
    app.wait_for("id:alarm_clock_preset >> text:Edit durations…")?;
    let before = backend.write_count();

    // Cancel: no write.
    app.press("id:alarm_clock_preset >> text:Edit durations…")?;
    app.wait_for("text:Timer durations")?;
    app.wait_for("label:Alarm Slot 1: Minutes")?;
    app.press("text:Cancel")?;
    app.wait_for_gone("label:Alarm Slot 1: Minutes", Duration::from_secs(3))?;
    app.idle(Duration::from_millis(200))?;
    assert_eq!(backend.write_count(), before, "Cancel must not write");

    // Save after one step up on slot 1's minutes: exactly one write.
    app.press("id:alarm_clock_preset >> text:Edit durations…")?;
    app.wait_for("label:Alarm Slot 1: Minutes")?;
    // A screen reader's increment on the minutes field (the same step as Up).
    let field = app.screen().id("label:Alarm Slot 1: Minutes")?;
    app.engine().control().dispatch_event(
        field,
        nsh_core::EventKind::AccessibilityAction,
        nsh_core::EventPayload::Map(vec![("actionName", nsh_core::PayloadValue::Str("increment".into()))]),
    );
    app.idle(Duration::from_millis(100))?;
    app.press("text:Save")?;
    app.wait_until("one slot written", Duration::from_secs(3), |_| backend.write_count() == before + 1)?;
    app.idle(Duration::from_millis(200))?;
    assert_eq!(backend.write_count(), before + 1, "only the changed slot is written");
    Ok(())
}

/// What is greyed follows the monitor: with HDR on, the settings the planners refuse in HDR say
/// so and HDR brightness appears under DisplayHDR, writable; the rest stay writable. In SDR only DisplayHDR is off
/// for HDR's sake.
#[test]
fn hdr_and_sdr_grey_out_what_the_monitor_does() -> Result<(), String> {
    let (_guard, backend) = acquire_backend();
    let hdr_reason = "Not available while HDR is on.";
    let sdr_reason = "Only available while HDR is on.";

    // SDR: DisplayHDR is the one HDR-dependent row that is off; no ★ row mentions HDR.
    let storage = MemoryStorage::new([("prefs_v1".to_owned(), r#"{"language":"en"}"#.to_owned())]);
    let mut app = start_with_storage(windowed_root::<MainPreview>(), storage, Clock::system());
    app.press("id:nav-gaming")?;
    app.wait_for(&format!("id:display_hdr >> text:{sdr_reason}"))?;
    assert_eq!(app.screen().count(&format!("text:{hdr_reason}"))?, 0, "{}", shot(&app));
    assert_eq!(app.screen().count("id:hdr_brightness")?, 0, "HDR brightness is absent in SDR: {}", shot(&app));
    app.press("id:nav-modes")?;
    app.wait_for("id:brightness")?;
    assert_eq!(app.screen().count("id:hdr_brightness")?, 0, "HDR brightness is not on the Modes page: {}", shot(&app));
    drop(app);

    // HDR: the ★ rows say so; the rest stay writable and no banner says writes are off.
    backend.set_hdr_reports(true);
    let storage = en_storage(Some(serde_json::json!([imported_seed("fps", 55)])));
    let mut app = start_with_storage(windowed_root::<MainPreview>(), storage, Clock::system());
    app.press("id:nav-gaming")?;
    app.wait_for(&format!("id:optix_scope >> text:{hdr_reason}"))?;
    app.wait_for(&format!("id:sdr_brightness_mode >> text:{hdr_reason}"))?;
    assert_eq!(app.screen().count(&format!("id:adaptive_sync >> text:{hdr_reason}"))?, 0);
    assert_eq!(app.screen().count(&format!("text:{sdr_reason}"))?, 0, "DisplayHDR is no longer off for HDR's sake");
    assert!(!app.screen().accessibility_state("label:Adaptive-Sync")?.disabled, "writes work in HDR");
    assert_eq!(app.screen().count("text:HDR is on, so MonControl won't change monitor settings for safety.")?, 0);
    app.wait_for("id:hdr_brightness")?;
    let hdr_brightness = device_value(&backend, "hdr_brightness");
    let readout = format!("label:HDR Brightness, {hdr_brightness}, edit");
    app.wait_for(&readout)?;
    assert!(!app.screen().accessibility_state(&readout)?.disabled, "HDR brightness is writable in HDR: {}", shot(&app));
    app.press("id:nav-ai")?;
    for id in ["ai_vision", "ai_brightness", "ai_light_sensor"] {
        app.wait_for(&format!("id:{id} >> text:{hdr_reason}"))?;
    }
    assert_eq!(app.screen().count(&format!("id:crosshair >> text:{hdr_reason}"))?, 0);
    app.press("id:nav-pip")?;
    app.wait_for("text:PIP/PBP isn't available while HDR is on.")?;
    app.wait_for(&format!("id:pip >> text:{hdr_reason}"))?;
    app.press("id:nav-modes")?;
    for id in ["brightness", "contrast", "gamma"] {
        app.wait_for(&format!("id:{id} >> text:{hdr_reason}"))?;
    }
    assert_eq!(app.screen().count("id:hdr_brightness")?, 0, "HDR brightness is not on the Modes page: {}", shot(&app));
    for mode in ["srgb", "adobe_rgb", "display_p3", "black_white"] {
        let tab = format!("id:tab-{mode}");
        assert!(app.screen().accessibility_state(&tab)?.disabled, "{mode} is disabled in HDR: {}", shot(&app));
    }
    assert!(!app.screen().accessibility_state("id:tab-fps")?.disabled, "a normal mode is not disabled for HDR");
    drop(app);
    backend.set_hdr_reports(false);
    Ok(())
}

fn start_gaming_in_hdr(backend: &FakeBackend) -> Result<Headless, String> {
    backend.set_hdr_reports(true);
    let mut app = start_with_storage(windowed_root::<MainPreview>(), en_storage(None), Clock::system());
    app.press("id:nav-gaming")?;
    app.wait_for("id:display_hdr")?;
    Ok(app)
}

fn pick_peak_1000(app: &mut Headless) -> Result<(), String> {
    app.press("id:display_hdr >> text:True Black 500")?;
    app.press("text:Peak 1000 nits")
}

const MISMATCH_ONE: &str = "Sent, but 1 values read back differently";
const DISPLAY_HDR_OFF_REASON: &str = "Only available while HDR is on.";
const PEAK_1000: &str = "id:display_hdr >> text:Peak 1000 nits";
const DISPLAY_HDR_CONTROL: &str = "label:DisplayHDR";

#[test]
fn a_mismatch_on_display_hdr_keeps_the_row_enabled_and_shows_the_new_value() -> Result<(), String> {
    let (_guard, backend) = acquire_backend();
    let mut app = start_gaming_in_hdr(&backend)?;
    *backend.mismatch_once.lock().unwrap() = Some(vec![72]);
    pick_peak_1000(&mut app)?;
    app.wait_for(&format!("id:display_hdr >> text:{MISMATCH_ONE}"))?;
    assert_eq!(device_value(&backend, "display_hdr"), 1);
    assert_eq!(app.screen().count(&format!("id:display_hdr >> text:{DISPLAY_HDR_OFF_REASON}"))?, 0, "{}", shot(&app));
    assert!(!app.screen().accessibility_state(DISPLAY_HDR_CONTROL)?.disabled, "{}", shot(&app));
    app.wait_for(PEAK_1000)?;
    assert_eq!(backend.write_count(), 1);
    Ok(())
}

#[test]
fn a_write_whose_monitor_reconnects_recovers_without_a_focus_change() -> Result<(), String> {
    let (_guard, backend) = acquire_backend();
    let mut app = start_gaming_in_hdr(&backend)?;
    backend.unverified_once.store(true, Ordering::SeqCst);
    backend.read_failures.store(2, Ordering::SeqCst);
    let reads_before = backend.read_count();
    pick_peak_1000(&mut app)?;
    app.idle(Duration::from_millis(600))?;
    assert_eq!(app.screen().count("text:No supported monitor found")?, 0, "{}", shot(&app));
    assert!(app.screen().accessibility_state(DISPLAY_HDR_CONTROL)?.disabled, "{}", shot(&app));
    app.wait_until("the recovery reads the monitor again", Duration::from_secs(10), |s| {
        s.accessibility_state(DISPLAY_HDR_CONTROL).map(|a| a.disabled) == Ok(false)
            && s.count(PEAK_1000).unwrap_or(0) > 0
    })?;
    assert_eq!(device_value(&backend, "display_hdr"), 1);
    assert_eq!(app.screen().count("id:display_hdr >> text:Couldn't change this")?, 0, "{}", shot(&app));
    assert_eq!(backend.write_count(), 1);
    assert_eq!(backend.read_count() - reads_before, 3);
    Ok(())
}

#[test]
fn the_recovery_schedule_stops_after_a_success_and_does_not_stack() -> Result<(), String> {
    let (_guard, backend) = acquire_backend();
    let mut app = start_gaming_in_hdr(&backend)?;
    backend.emit_updates.store(true, Ordering::SeqCst);
    backend.unverified_once.store(true, Ordering::SeqCst);
    backend.read_failures.store(1, Ordering::SeqCst);
    let reads_before = backend.read_count();
    pick_peak_1000(&mut app)?;
    app.wait_until("the row is enabled with the new value", Duration::from_secs(6), |s| {
        s.accessibility_state(DISPLAY_HDR_CONTROL).map(|a| a.disabled) == Ok(false)
            && s.count(PEAK_1000).unwrap_or(0) > 0
    })?;
    app.idle(Duration::from_millis(4500))?;
    assert_eq!(backend.read_count() - reads_before, 2);
    assert_eq!(backend.write_count(), 1);
    Ok(())
}

#[test]
fn a_mismatch_reads_the_monitor_again_so_a_transient_status_does_not_leave_the_row_greyed() -> Result<(), String> {
    let (_guard, backend) = acquire_backend();
    let mut app = start_gaming_in_hdr(&backend)?;
    *backend.mismatch_once.lock().unwrap() = Some(vec![72]);
    backend.transient_status_once.store(true, Ordering::SeqCst);
    pick_peak_1000(&mut app)?;
    let greyed = |s: &nsh_testing::Screen| s.accessibility_state(DISPLAY_HDR_CONTROL).map(|a| a.disabled);
    app.wait_until("the transient read greys the row", Duration::from_secs(3), |s| greyed(s) == Ok(true))?;
    app.wait_until("the delayed re-read enables the row again", Duration::from_secs(5), |s| greyed(s) == Ok(false))?;
    assert_eq!(backend.write_count(), 1, "no further writes");
    Ok(())
}

#[test]
fn hdr_brightness_is_writable_on_the_gaming_page_under_eotf_boost() -> Result<(), String> {
    let (_guard, backend) = acquire_backend();
    backend.set_hdr_fixture(Some(fixtures::hdr(true)));
    backend.set_raw_status_byte(115, b'0');
    let mut app = start_with_storage(windowed_root::<MainPreview>(), en_storage(None), Clock::system());
    app.press("id:nav-gaming")?;
    app.wait_for("id:display_hdr")?;
    assert_eq!(device_value(&backend, "display_hdr"), 2);
    let readout = format!("label:HDR Brightness, {}, edit", device_value(&backend, "hdr_brightness"));
    app.wait_for(&readout)?;
    assert!(!app.screen().accessibility_state(&readout)?.disabled, "{}", shot(&app));
    let before = backend.write_count();
    app.press(&readout)?;
    app.type_text("label:HDR Brightness", "50")?;
    app.submit("label:HDR Brightness")?;
    app.wait_until("the write is sent", Duration::from_secs(3), |_| backend.write_count() == before + 1)?;
    assert_eq!(backend.written_offsets().last().map(Vec::as_slice), Some([180].as_slice()));
    assert_eq!(device_value(&backend, "hdr_brightness"), 50);
    let shown = "label:HDR Brightness, 50, edit";
    app.wait_for(shown)?;
    assert!(!app.screen().accessibility_state(shown)?.disabled, "{}", shot(&app));
    Ok(())
}

#[test]
fn writes_work_while_hdr_is_on_and_back_nothing_up() -> Result<(), String> {
    let (_guard, backend) = acquire_backend();
    backend.set_hdr_reports(true);
    let storage = en_storage(None);
    let mut app = start_with_storage(windowed_root::<MainPreview>(), storage.clone(), Clock::system());
    app.press("id:nav-general")?;
    app.wait_for("id:power_led >> role:switch")?;
    let old = device_value(&backend, "power_led");
    let before = backend.write_count();
    app.press("id:power_led >> role:switch")?;
    app.wait_until("the write is sent", Duration::from_secs(3), |_| backend.write_count() == before + 1)?;
    assert_eq!(device_value(&backend, "power_led"), 1 - old, "the monitor took the write");
    assert_eq!(backend.written_offsets().last().map(Vec::as_slice), Some([131].as_slice()));
    app.wait_until("the switch shows the new value", Duration::from_secs(3), |sc| {
        sc.accessibility_state("id:power_led >> role:switch").ok().and_then(|a| a.checked) == checked_of(old == 0)
    })?;
    assert!(stored_profiles(&storage).is_empty(), "an HDR read backs nothing up: {:?}", stored_profiles(&storage));
    drop(app);
    backend.set_hdr_reports(false);
    Ok(())
}

// ---- Auto-backup and per-mode sync status (#12 as redefined, UI round 2 Phase 2) ----------
//
// Mostly driven through the store itself (a probe component), so they don't depend on how the
// Modes page draws the status; `apply_offers_through_both_real_dialogs` and the GI step of
// `flows` drive the Modes page's own dialogs. The fake device is in the User mode.

const NOT_SAVED_HINT: &str =
    "Select this mode once on the monitor, or import or restore a backup. MonControl then saves it automatically.";
const SAVE_FAILED: &str = "Couldn't save: storage is full";
const ALREADY_SWITCHING: &str = "A mode switch is already in progress.";
const OFFER_STALE: &str =
    "The monitor or its mode changed, so nothing was applied. Import or restore again to apply it.";

type CopiesResult = Result<moncontrol_app::store::SavedCopies, moncontrol_app::store::PersistFailed>;

/// `mode_sync` and `mode_block` for every picture mode, as the probe last saw them (each in its
/// own effect, so one's subscriptions can't stand in for the other's).
static MODE_SYNC_SEEN: Mutex<Vec<(&'static str, moncontrol_app::store::ModeSync)>> = Mutex::new(Vec::new());
static MODE_BLOCK_SEEN: Mutex<Vec<(&'static str, Option<String>)>> = Mutex::new(Vec::new());
/// What the probe's "restore" button restores, and what the last import or restore returned.
static MODE_SYNC_COPIES: Mutex<Vec<ModeProfile>> = Mutex::new(Vec::new());
static MODE_SYNC_RESULT: Mutex<Option<CopiesResult>> = Mutex::new(None);

fn reset_mode_sync_probe() {
    MODE_SYNC_SEEN.lock().unwrap().clear();
    MODE_BLOCK_SEEN.lock().unwrap().clear();
    MODE_SYNC_COPIES.lock().unwrap().clear();
    *MODE_SYNC_RESULT.lock().unwrap() = None;
}

#[nsh_core::prelude::component]
fn ModeSyncProbe() -> impl nsh_core::prelude::IntoElement {
    use nsh_core::prelude::*;
    moncontrol_app::store::start();
    let s = moncontrol_app::store::store();
    effect(move || {
        *MODE_SYNC_SEEN.lock().unwrap() = MODEL.picture_modes().iter().map(|&m| (m, s.mode_sync(m))).collect();
    });
    effect(move || {
        *MODE_BLOCK_SEEN.lock().unwrap() = MODEL.picture_modes().iter().map(|&m| (m, s.mode_block(m))).collect();
    });
    let probe = |id: &'static str, f: Box<dyn Fn()>| nsh_base::button().test_id(id).w(px(4.0)).h(px(4.0)).on_press(f);
    view()
        .flex_1()
        .child(moncontrol_app::main_window::shell())
        .child(probe("probe-refresh", Box::new(move || s.refresh())))
        .child(probe("probe-switch-eco", Box::new(move || s.switch_mode("eco"))))
        .child(probe("probe-clean", Box::new(move || s.start_cleaning())))
        .child(probe("probe-set-red-200", Box::new(move || s.set_setting("crosshair_r", 200))))
        .child(probe("probe-set-brightness", Box::new(move || s.set_setting("brightness", 50))))
        .child(probe(
            // Two commits of the crosshair color field: from white to (10, 100, 200), then, from
            // the color shown once red had landed, to (30, 255, 40).
            "probe-color-first",
            Box::new(move || {
                s.set_color(["crosshair_r", "crosshair_g", "crosshair_b"], [255, 255, 255], [10, 100, 200])
            }),
        ))
        .child(probe(
            "probe-color-second",
            Box::new(move || s.set_color(["crosshair_r", "crosshair_g", "crosshair_b"], [10, 255, 255], [30, 255, 40])),
        ))
        .child(probe(
            // A color picked in a color field: its changed channels, in order.
            "probe-set-colors",
            Box::new(move || {
                s.set_settings(vec![("crosshair_r", 10), ("crosshair_g", 100), ("crosshair_b", 200)]);
                s.set_settings(vec![("color_r", 20), ("color_g", 40), ("color_b", 60)]);
            }),
        ))
        .child(probe(
            "probe-restore",
            Box::new(move || {
                let copies = MODE_SYNC_COPIES.lock().unwrap().clone();
                *MODE_SYNC_RESULT.lock().unwrap() = Some(s.restore_profiles(copies));
            }),
        ))
        .child(probe(
            "probe-import-gi",
            Box::new(move || {
                let text = fixtures::export();
                let items = moncontrol_protocol::profiles::import_gi_export(&text).unwrap();
                *MODE_SYNC_RESULT.lock().unwrap() = Some(s.save_imported(items));
            }),
        ))
        .child(probe(
            // "Apply now?" answered yes: the offer the last import or restore returned.
            "probe-apply",
            Box::new(move || {
                let offer = MODE_SYNC_RESULT.lock().unwrap().clone().and_then(|r| r.ok()).and_then(|r| r.current);
                s.apply_offer(offer.expect("an offer for the mode on screen"));
            }),
        ))
        .child(probe("probe-free-space", Box::new(|| nsh_core::storage::Storage::remove_item("filler"))))
}

fn sync_of(mode: &str) -> Option<moncontrol_app::store::ModeSync> {
    MODE_SYNC_SEEN.lock().unwrap().iter().find(|(m, _)| *m == mode).map(|(_, s)| *s)
}

fn block_of(mode: &str) -> Option<String> {
    MODE_BLOCK_SEEN.lock().unwrap().iter().find(|(m, _)| *m == mode).and_then(|(_, b)| b.clone())
}

/// An import / restore result as (saved, offered mode, skipped mode).
type CopiesSummary = Result<(usize, Option<&'static str>, Option<&'static str>), moncontrol_app::store::PersistFailed>;

/// The last import / restore result, summarised.
fn last_copies() -> Option<CopiesSummary> {
    MODE_SYNC_RESULT
        .lock()
        .unwrap()
        .clone()
        .map(|r| r.map(|c| (c.saved, c.current.as_ref().map(|o| o.mode()), c.skipped)))
}

fn wait_sync(app: &mut Headless, mode: &'static str, want: moncontrol_app::store::ModeSync) -> Result<(), String> {
    app.wait_until(&format!("{mode} is {want:?}"), Duration::from_secs(3), |_| sync_of(mode) == Some(want))
        .map_err(|e| format!("{e}; {mode} is {:?}", sync_of(mode)))
}

fn stored_profiles(storage: &MemoryStorage) -> Vec<serde_json::Value> {
    storage
        .entries()
        .get("mode_profiles_v1")
        .map(|text| serde_json::from_str::<serde_json::Value>(text).unwrap().as_array().unwrap().clone())
        .unwrap_or_default()
}

fn stored_copy(storage: &MemoryStorage, mode: &str) -> Option<serde_json::Value> {
    stored_profiles(storage).into_iter().find(|x| x["profile"]["mode"] == mode)
}

fn stored_brightness(storage: &MemoryStorage, mode: &str) -> Option<i64> {
    stored_copy(storage, mode).and_then(|c| c["profile"]["data"]["cmds"]["Image.Brightness"][0].as_i64())
}

fn imported_seed(mode: &str, brightness: i32) -> serde_json::Value {
    serde_json::json!({
        "profile": {
            "model": "mpg322ur_qd_oled_x24",
            "mode": mode,
            "data": { "cmds": { "Image.Brightness": [brightness, true, true] }, "nums": {} }
        },
        "source": "imported"
    })
}

fn live_capture(backend: &FakeBackend) -> ModeProfile {
    let r = backend.snapshot();
    MODEL.capture_profile(&r.values, &r.status).unwrap()
}

/// The live settings of the mode on screen with Brightness changed: a copy that differs from
/// the device, filed under `mode`.
fn copy_with_brightness(backend: &FakeBackend, mode: &'static str, brightness: i32) -> ModeProfile {
    let mut p = live_capture(backend);
    p.mode = mode;
    p.data["cmds"]["Image.Brightness"][0] = serde_json::json!(brightness);
    p
}

fn user_copy_with_brightness(backend: &FakeBackend, brightness: i32) -> ModeProfile {
    copy_with_brightness(backend, "user", brightness)
}

/// The fake device's values report with Brightness set to `brightness` (as if changed on the
/// monitor's OSD), planned by the protocol like any write.
fn values_with_brightness(backend: &FakeBackend, brightness: i32) -> Vec<u8> {
    let (v, s) = backend.state.lock().unwrap().clone();
    MODEL.plan_set(&v, &s, SDR, "brightness", brightness, true).unwrap().expected_values
}

fn en_storage(profiles: Option<serde_json::Value>) -> Arc<MemoryStorage> {
    let mut entries = vec![("prefs_v1".to_owned(), r#"{"language":"en"}"#.to_owned())];
    if let Some(p) = profiles {
        entries.push(("mode_profiles_v1".to_owned(), p.to_string()));
    }
    MemoryStorage::new(entries)
}

#[test]
fn legacy_hdr_nsh_storage_migrates_saves_canonical_and_canonical_wins() -> Result<(), String> {
    let (_guard, backend) = acquire_backend();
    let canonical = imported_seed("srgb", 60);
    let legacy = imported_seed("hdr", 30);
    for entries in [vec![legacy.clone()], vec![legacy.clone(), canonical.clone()], vec![canonical, legacy]] {
        let expected = if entries.len() == 1 { 30 } else { 60 };
        let storage = en_storage(Some(serde_json::json!(entries)));
        let mut app = start_with_storage(windowed_root::<MainPreview>(), storage.clone(), Clock::system());
        app.wait_until("auto-backup saves normalized entries", Duration::from_secs(3), |_| {
            stored_copy(&storage, "user").is_some()
        })?;
        assert_eq!(stored_brightness(&storage, "srgb"), Some(expected));
        assert!(stored_copy(&storage, "hdr").is_none(), "saves only canonical keys");
        assert_eq!(stored_profiles(&storage).len(), 2);
    }
    assert_eq!(backend.write_count(), 0);
    Ok(())
}

fn confirmation_pref(storage: &MemoryStorage) -> bool {
    serde_json::from_str::<moncontrol_app::prefs::Prefs>(&storage.entries()["prefs_v1"]).unwrap().confirm_mode_switch
}

#[test]
fn mode_switch_dont_ask_again_persists_and_preferences_reenables_it() -> Result<(), String> {
    let (_guard, backend) = acquire_backend();
    let seed =
        serde_json::json!([{ "profile": copy_with_brightness(&backend, "rts", 70).to_json(), "source": "imported" }]);
    let storage = en_storage(Some(seed));
    let mut app = start_with_storage(windowed_root::<MainPreview>(), storage.clone(), Clock::system());
    app.press("id:nav-modes")?;
    wait_hint(&mut app, "rts", "Saved")?;
    app.answer_dialogs_myself();
    app.press("id:tab-rts")?;
    app.wait_until("safe switch asks", Duration::from_secs(3), |s| s.dialogs().len() == 1)?;
    let d = app.pending_dialog().unwrap();
    assert_eq!(d.title.as_deref(), Some("Switch to “RTS”?"), "no count for an empty effects list");
    assert_eq!(
        d.buttons.iter().map(|b| b.text.as_str()).collect::<Vec<_>>(),
        ["Apply", "Apply & don't ask again", "Cancel"]
    );
    assert_eq!(d.buttons[2].style, DialogButtonStyle::Cancel, "Escape never sends");
    assert_eq!(backend.write_count(), 0);
    app.answer_dialog(DialogAnswer::Press("Apply & don't ask again".into()))?;
    wait_selected(&mut app, "rts")?;
    assert!(!confirmation_pref(&storage));
    assert_eq!(backend.write_count(), 1);
    app.press("id:tab-user")?;
    wait_selected(&mut app, "user")?;
    assert_eq!(app.screen().dialogs().len(), 1, "safe switch skips the prompt");
    assert_eq!(backend.write_count(), 2);
    drop(app);

    let mut app = start_with_storage(windowed_root::<MainPreview>(), storage.clone(), Clock::system());
    app.press("id:nav-modes")?;
    wait_hint(&mut app, "rts", "Saved")?;
    app.answer_dialogs_myself();
    app.press("id:tab-rts")?;
    wait_selected(&mut app, "rts")?;
    assert!(app.screen().dialogs().is_empty(), "skip persists after restarting");
    assert_eq!(backend.write_count(), 3);
    app.press("id:nav-preferences")?;
    let toggle = "id:confirm-mode-switch >> role:switch";
    app.wait_for(toggle)?;
    assert_eq!(app.screen().accessibility_state(toggle)?.checked, checked_of(false));
    // The named preference switch re-enables prompting without a monitor write.
    app.press(toggle)?;
    assert_eq!(app.screen().accessibility_state(toggle)?.checked, checked_of(true));
    assert!(confirmation_pref(&storage));
    app.press("id:nav-modes")?;
    for answer in [DialogAnswer::Press("Cancel".into()), DialogAnswer::Dismiss] {
        let n = app.screen().dialogs().len();
        app.press("id:tab-user")?;
        app.wait_until("re-enabled confirmation", Duration::from_secs(3), |s| s.dialogs().len() == n + 1)?;
        app.answer_dialog(answer)?;
        app.idle(Duration::from_millis(100))?;
        assert_eq!(backend.write_count(), 3, "Cancel and dismissal send nothing");
        assert!(confirmation_pref(&storage));
    }
    Ok(())
}

#[test]
fn mode_switch_still_prompts_for_side_effects_offers_and_plan_changed_when_skip_enabled() -> Result<(), String> {
    let (_guard, backend) = acquire_backend();
    let storage = MemoryStorage::new([
        ("prefs_v1".into(), r#"{"language":"en","confirm_mode_switch":false}"#.into()),
        (
            "mode_profiles_v1".into(),
            serde_json::json!([
                { "profile": copy_with_brightness(&backend, "srgb", 55).to_json(), "source": "imported" },
                { "profile": copy_with_brightness(&backend, "rts", 55).to_json(), "source": "imported" }
            ])
            .to_string(),
        ),
    ]);
    let mut app = start_probe(storage.clone());
    app.press("id:nav-modes")?;
    wait_hint(&mut app, "srgb", "Saved")?;
    app.answer_dialogs_myself();
    backend.set_raw_value_byte(29, b'1'); // AI Brightness Auto: a non-Safe effect.
    app.press("id:tab-srgb")?;
    app.wait_until("risky switch still asks", Duration::from_secs(3), |s| s.dialogs().len() == 1)?;
    let assert_two = |app: &Headless| {
        let d = app.pending_dialog().unwrap();
        assert_eq!(d.buttons.iter().map(|b| b.text.as_str()).collect::<Vec<_>>(), ["Cancel", "Apply"]);
        assert_eq!(d.buttons[0].style, DialogButtonStyle::Cancel);
    };
    assert_two(&app);
    assert!(app.pending_dialog().unwrap().message.as_ref().unwrap().contains("AI Brightness"));
    assert_eq!(backend.write_count(), 0);
    app.answer_dialog(DialogAnswer::Press("Cancel".into()))?;
    app.idle(Duration::from_millis(100))?;
    backend.set_raw_value_byte(29, b'0');

    // Offers always ask, even though the only effect is Safe Brightness.
    *MODE_SYNC_COPIES.lock().unwrap() = vec![user_copy_with_brightness(&backend, 33)];
    app.press("id:probe-restore")?;
    app.press("id:probe-apply")?;
    app.wait_until("offer still asks", Duration::from_secs(3), |s| s.dialogs().len() == 2)?;
    assert_two(&app);
    assert_eq!(backend.write_count(), 0);
    app.answer_dialog(DialogAnswer::Press("Cancel".into()))?;
    app.idle(Duration::from_millis(100))?;

    // Safe saved switch initially skips; a real re-plan after an unseen OSD edit must ask.
    *backend.switch_change_once.lock().unwrap() = Some((72, 0x30 + 42));
    app.press("id:tab-rts")?;
    app.wait_until("changed plan asks", Duration::from_secs(3), |s| s.dialogs().len() == 3)?;
    assert_two(&app);
    assert!(app.pending_dialog().unwrap().message.as_ref().unwrap().contains("42 → 55"));
    assert_eq!(backend.write_count(), 0, "stale fingerprint sends nothing");
    app.answer_dialog(DialogAnswer::Press("Apply".into()))?;
    wait_selected(&mut app, "rts")?;
    assert_eq!(backend.write_count(), 1);
    assert!(!confirmation_pref(&storage), "mandatory prompts don't change the preference");
    Ok(())
}

/// Waits for the monitor's state rather than the screen: `wait_until` looks again only when
/// something was drawn, and the page shown may not show what is written.
fn wait_device(app: &mut Headless, what: &str, done: impl Fn() -> bool) -> Result<(), String> {
    for _ in 0..100 {
        if done() {
            return Ok(());
        }
        app.idle(Duration::from_millis(50))?;
    }
    Err(format!("{what} never happened; on screen: {}", shot(app)))
}

fn start_probe(storage: Arc<MemoryStorage>) -> Headless {
    reset_mode_sync_probe();
    start_with_storage(windowed_root::<ModeSyncProbe>(), storage, Clock::system())
}

#[test]
fn live_read_replaces_the_current_modes_older_copy_and_marks_it_synced() -> Result<(), String> {
    use moncontrol_app::store::ModeSync;
    let (_guard, backend) = acquire_backend();

    // Copies imported in an earlier session: User (the device's mode) and RTS.
    let rts_seed = imported_seed("rts", 55);
    let storage = en_storage(Some(serde_json::json!([imported_seed("user", 55), rts_seed.clone()])));
    let mut app = start_probe(storage.clone());

    // The first live read replaces User's imported copy with the device's settings: Synced.
    wait_sync(&mut app, "user", ModeSync::Synced)?;
    let user = stored_copy(&storage, "user").ok_or("User was not backed up")?;
    assert_eq!(user["source"], "monitor");
    assert_eq!(user["profile"], live_capture(&backend).to_json(), "the saved copy is the live read");

    // RTS's imported copy stays as it is: saved, but not checked this session.
    assert_eq!(sync_of("rts"), Some(ModeSync::Saved));
    assert_eq!(stored_copy(&storage, "rts"), Some(rts_seed));
    assert_eq!(block_of("rts"), None, "a saved mode can be switched to");

    // Every other mode has no copy: Not saved, and switching to it is blocked with the hint.
    for mode in ["eco", "premium_color", "fps", "racing", "rpg"] {
        assert_eq!(sync_of(mode), Some(ModeSync::NotSaved), "{mode}");
        assert_eq!(block_of(mode).as_deref(), Some(NOT_SAVED_HINT), "{mode}");
    }
    assert_eq!(stored_profiles(&storage).len(), 2);

    // A change made on the monitor is followed by the next read; auto-backup only ever reads.
    let changed = values_with_brightness(&backend, 42);
    backend.state.lock().unwrap().0 = changed;
    app.press("id:probe-refresh")?;
    app.wait_until("User's copy follows the device", Duration::from_secs(3), |_| {
        stored_brightness(&storage, "user") == Some(42)
    })?;
    wait_sync(&mut app, "user", ModeSync::Synced)?;
    assert!(backend.write_targets().is_empty(), "auto-backup must never plan or send a write");
    assert_eq!(backend.write_count(), 0);
    Ok(())
}

#[test]
fn switching_to_a_not_saved_mode_is_refused_without_a_write() -> Result<(), String> {
    use moncontrol_app::store::ModeSync;
    let (_guard, backend) = acquire_backend();
    let mut app = start_probe(en_storage(None));
    wait_sync(&mut app, "user", ModeSync::Synced)?;
    assert_eq!(sync_of("eco"), Some(ModeSync::NotSaved));

    let hints_before = app.screen().count(&format!("text:{NOT_SAVED_HINT}"))?;
    app.press("id:probe-switch-eco")?;
    app.wait_until("the hint was shown", Duration::from_secs(3), |s| {
        s.count(&format!("text:{NOT_SAVED_HINT}")).unwrap_or(0) > hints_before
    })?;
    app.idle(Duration::from_millis(200))?;
    assert!(app.screen().dialogs().is_empty(), "no confirmation: {:?}", app.screen().dialogs());
    assert!(backend.write_targets().is_empty(), "nothing was planned or sent");
    assert_eq!(sync_of("eco"), Some(ModeSync::NotSaved));
    Ok(())
}

#[test]
fn the_four_modes_are_switchable_and_offered_in_sdr_but_blocked_in_hdr() -> Result<(), String> {
    use moncontrol_app::store::ModeSync;
    let (_guard, backend) = acquire_backend();
    let storage = en_storage(None);
    let mut app = start_probe(storage.clone());
    wait_sync(&mut app, "user", ModeSync::Synced)?;
    let modes = [("srgb", 0x38), ("adobe_rgb", 0x39), ("display_p3", 0x3a), ("black_white", 0x37)];
    for (mode, _) in modes {
        assert_eq!(block_of(mode).as_deref(), Some(NOT_SAVED_HINT), "{mode}");
    }
    app.answer_dialogs_myself();
    app.press("id:nav-modes")?;
    for (mode, byte) in modes {
        // That mode on screen: restoring its copy offers Apply without replacing the live copy.
        backend.set_raw_value_byte(71, byte);
        app.press("id:probe-refresh")?;
        wait_sync(&mut app, mode, ModeSync::Synced)?;
        let before = stored_copy(&storage, mode);
        *MODE_SYNC_COPIES.lock().unwrap() = vec![copy_with_brightness(&backend, mode, 33)];
        app.press("id:probe-restore")?;
        assert_eq!(last_copies(), Some(Ok((0, Some(mode), None))), "{mode}");
        assert_eq!(stored_copy(&storage, mode), before, "{mode}: its saved copy is the monitor's");
        assert_eq!(block_of(mode), None);
    }
    // Saved copies of all four now exist. Each tab previews and applies exactly one switch.
    for (writes, (mode, byte)) in modes.into_iter().enumerate() {
        app.press(&format!("id:tab-{mode}"))?;
        app.wait_until("switch asks", Duration::from_secs(3), |s| s.dialogs().len() == writes + 1)?;
        assert_eq!(backend.write_count(), writes);
        app.answer_dialog(DialogAnswer::Press("Apply".into()))?;
        wait_selected(&mut app, mode)?;
        assert_eq!(backend.snapshot().values[71], byte);
        assert_eq!(backend.write_count(), writes + 1);
    }
    backend.set_hdr_reports(true);
    app.press("id:probe-refresh")?;
    app.wait_until("HDR blocks sRGB", Duration::from_secs(3), |_| {
        block_of("srgb").as_deref() == Some("Not available while HDR is on.")
    })?;
    for (mode, _) in modes {
        assert!(app.screen().accessibility_state(&format!("id:tab-{mode}"))?.disabled);
    }
    Ok(())
}

#[test]
fn in_hdr_the_four_modes_say_hdr_is_the_reason() -> Result<(), String> {
    let (_guard, backend) = acquire_backend();
    backend.set_hdr_reports(true);
    let mut app = start_probe(en_storage(None));
    let hdr_reason = "Not available while HDR is on.";
    app.wait_until("the HDR read is seen", Duration::from_secs(3), |_| {
        block_of("srgb").as_deref() == Some(hdr_reason)
    })?;
    for mode in ["srgb", "adobe_rgb", "display_p3", "black_white"] {
        assert_eq!(block_of(mode).as_deref(), Some(hdr_reason), "{mode}");
    }
    assert_ne!(block_of("fps").as_deref(), Some(hdr_reason), "a normal mode is not blocked by HDR");
    drop(app);
    backend.set_hdr_reports(false);
    Ok(())
}

#[test]
fn missing_post_write_hdr_keeps_the_saved_copy_until_a_trusted_read() -> Result<(), String> {
    use moncontrol_app::store::ModeSync;
    let (_guard, backend) = acquire_backend();
    let storage = en_storage(None);
    let mut app = start_probe(storage.clone());
    wait_sync(&mut app, "user", ModeSync::Synced)?;
    let before = stored_profiles(&storage);
    assert_ne!(stored_brightness(&storage, "user"), Some(50));

    backend.missing_post_write_hdr_once.store(true, Ordering::SeqCst);
    app.press("id:probe-set-brightness")?;
    wait_sync(&mut app, "user", ModeSync::Saved)?;
    assert_eq!(stored_profiles(&storage), before);
    app.press("id:probe-refresh")?;
    wait_sync(&mut app, "user", ModeSync::Synced)?;
    assert_eq!(stored_brightness(&storage, "user"), Some(50));
    assert_eq!(backend.write_count(), 1);
    Ok(())
}

#[test]
fn hdr_reads_back_up_nothing_even_when_only_the_status_says_hdr() -> Result<(), String> {
    use moncontrol_app::store::ModeSync;
    let (_guard, backend) = acquire_backend();
    let storage = en_storage(None);
    let mut app = start_probe(storage.clone());
    wait_sync(&mut app, "user", ModeSync::Synced)?;
    let backed_up = stored_profiles(&storage);

    // The transport says SDR but the status report (read apart from it) says HDR: Synced ends,
    // and even with Brightness changed nothing is backed up.
    let sdr_status = backend.state.lock().unwrap().1.clone();
    let hdr_status = fixtures::hdr(false).1;
    assert_eq!(MODEL.hdr_from_status(&hdr_status), Ok(Some(true)), "the fixture reports HDR");
    let changed = values_with_brightness(&backend, 42);
    backend.state.lock().unwrap().0 = changed;
    backend.state.lock().unwrap().1 = hdr_status;
    app.press("id:probe-refresh")?;
    wait_sync(&mut app, "user", ModeSync::Saved)?;
    assert_eq!(stored_profiles(&storage), backed_up, "a read the status calls HDR backs up nothing");

    // HDR by the transport's check too.
    backend.set_hdr(true);
    app.press("id:probe-refresh")?;
    app.idle(Duration::from_millis(300))?;
    assert_eq!(sync_of("user"), Some(ModeSync::Saved));
    assert_eq!(stored_profiles(&storage), backed_up);

    // Both agree on SDR: the next read backs the change up.
    backend.set_hdr(false);
    backend.state.lock().unwrap().1 = sdr_status;
    app.press("id:probe-refresh")?;
    wait_sync(&mut app, "user", ModeSync::Synced)?;
    assert_eq!(stored_brightness(&storage, "user"), Some(42));
    assert!(backend.write_targets().is_empty());
    Ok(())
}

#[test]
fn an_unknown_mode_byte_is_not_backed_up_as_eco() -> Result<(), String> {
    use moncontrol_app::store::ModeSync;
    let (_guard, backend) = acquire_backend();
    let eco_seed = imported_seed("eco", 55);
    let storage = en_storage(Some(serde_json::json!([eco_seed.clone()])));
    backend.set_raw_value_byte(71, 0xff);
    assert_eq!(MODEL.recognized_mode(&backend.snapshot().values), None);

    let mut app = start_probe(storage.clone());
    // The snapshot decodes the byte as Eco, but nothing trusts it as Eco's live settings.
    wait_sync(&mut app, "eco", ModeSync::Saved)?;
    app.press("id:probe-refresh")?;
    app.idle(Duration::from_millis(300))?;
    assert_eq!(sync_of("eco"), Some(ModeSync::Saved));
    assert!(MODE_SYNC_SEEN.lock().unwrap().iter().all(|(_, s)| *s != ModeSync::Synced), "nothing is Synced");
    assert_eq!(stored_profiles(&storage), vec![eco_seed], "Eco's imported copy stays");
    // No mode is established on screen: a restored Eco copy is just saved, with no offer.
    *MODE_SYNC_COPIES.lock().unwrap() = vec![copy_with_brightness(&backend, "eco", 33)];
    app.press("id:probe-restore")?;
    assert_eq!(last_copies(), Some(Ok((1, None, None))));
    assert!(backend.write_targets().is_empty());
    Ok(())
}

#[test]
fn unavailable_settings_keep_the_saved_value_instead_of_a_decoder_default() -> Result<(), String> {
    use moncontrol_app::store::ModeSync;
    let (_guard, backend) = acquire_backend();
    // AI Brightness on (auto): the wire keeps manual Brightness 70, but the field is disabled
    // and decodes as its default 80.
    *backend.state.lock().unwrap() = fixtures::auto();
    let r = backend.snapshot();
    let mode = MODEL.recognized_mode(&r.values).ok_or("fixture mode")?;
    let snap = MODEL.snapshot(&r.values, &r.status).unwrap();
    assert!(
        !snap.settings.iter().find(|v| v.id == "brightness").unwrap().available,
        "premise: Brightness is unavailable"
    );
    let live = live_capture(&backend);
    assert_eq!(live.data["cmds"]["Image.Brightness"][0], 80, "premise: the decoder default");

    // An earlier copy of that mode observed the real 70; everything else as the device has it.
    let mut seed = live.clone();
    seed.data["cmds"]["Image.Brightness"] = serde_json::json!([70, true, true]);
    let storage = en_storage(Some(serde_json::json!([{ "profile": seed.to_json(), "source": "imported" }])));
    let mut app = start_probe(storage.clone());
    // Compared on what the monitor reports available, the copy is the live state: Synced, and
    // the backup keeps 70.
    wait_sync(&mut app, mode, ModeSync::Synced)?;
    app.wait_until("backed up", Duration::from_secs(3), |_| {
        stored_copy(&storage, mode).is_some_and(|c| c["source"] == "monitor")
    })?;
    let field = |storage: &MemoryStorage| {
        stored_copy(storage, mode).map(|c| c["profile"]["data"]["cmds"]["Image.Brightness"].clone())
    };
    // A decoder default never replaces a real value: the observed 70 stays, still applicable.
    assert_eq!(field(&storage), Some(serde_json::json!([70, true, true])));
    drop(app);

    // With no earlier copy, the capture's default is kept but marked unobserved (disabled), so a
    // mode switch never applies it (it keeps the device's value).
    let storage = en_storage(None);
    let mut app = start_probe(storage.clone());
    wait_sync(&mut app, mode, ModeSync::Synced)?;
    let f = field(&storage).ok_or("no copy")?;
    assert_eq!((f[0].clone(), f[1].clone()), (serde_json::json!(80), serde_json::json!(false)));
    let saved = ModeProfile::from_json(&stored_copy(&storage, mode).unwrap()["profile"]).map_err(|e| e.to_string())?;
    let (v, st) = fixtures::sdr();
    assert_eq!(v[72], 0x30 + 70);
    let plan = MODEL.plan_switch_mode(&v, &st, SDR, &saved, true).map_err(|e| e.to_string())?;
    assert_eq!(plan.payload[72], v[72], "the unobserved 80 is never applied");
    assert!(backend.write_targets().is_empty());
    Ok(())
}

#[test]
fn a_copy_of_the_mode_on_screen_is_only_saved_once_applied() -> Result<(), String> {
    use moncontrol_app::store::ModeSync;
    let (_guard, backend) = acquire_backend();
    let storage = en_storage(None);
    let mut app = start_probe(storage.clone());
    wait_sync(&mut app, "user", ModeSync::Synced)?;
    let live_user = stored_copy(&storage, "user").ok_or("User was not backed up")?;

    // Restore User (on screen) and RTS: RTS is saved; User's copy is offered, not saved.
    *MODE_SYNC_COPIES.lock().unwrap() =
        vec![user_copy_with_brightness(&backend, 33), copy_with_brightness(&backend, "rts", 55)];
    app.press("id:probe-restore")?;
    assert_eq!(last_copies(), Some(Ok((1, Some("user"), None))));
    assert_eq!(stored_copy(&storage, "rts").map(|r| r["source"].clone()), Some("imported".into()));

    // Not applied: a read that sees a change on the monitor follows the monitor, not the offer.
    let changed = values_with_brightness(&backend, 42);
    backend.state.lock().unwrap().0 = changed;
    app.press("id:probe-refresh")?;
    app.wait_until("User follows the device", Duration::from_secs(3), |_| {
        stored_brightness(&storage, "user") == Some(42)
    })?;
    assert_ne!(stored_copy(&storage, "user"), Some(live_user));
    assert!(backend.write_targets().is_empty());
    Ok(())
}

#[test]
fn apply_offers_through_both_real_dialogs() -> Result<(), String> {
    let (_guard, backend) = acquire_backend();
    let storage = en_storage(None);
    let mut app = start_with_storage(windowed_root::<MainPreview>(), storage.clone(), Clock::system());
    app.press("label:Modes")?;
    wait_hint(&mut app, "user", "Synced")?;

    // A backup holding User (on screen) with Brightness 33, and Adobe RGB.
    let backup_file = TempFile::new("apply-offer");
    let backup = moncontrol_protocol::profiles::export_profile_backup(&[
        user_copy_with_brightness(&backend, 33),
        copy_with_brightness(&backend, "adobe_rgb", 44),
    ])
    .map_err(|e| e.to_string())?;
    std::fs::write(&backup_file.0, backup).map_err(|e| e.to_string())?;

    app.answer_dialogs_myself();
    app.on_open_dialog(vec![backup_file.0.clone()])?;
    profile_menu(&mut app, "Restore profiles…")?;
    app.wait_for("text:Choose modes to restore")?;
    app.press("role:button[Restore]")?;
    app.wait_for("text:Restored 1 modes")?;
    // "Apply now?", then the switch's own confirmation, both answered Apply.
    app.wait_until("apply-now asked", Duration::from_secs(3), |s| s.dialogs().len() == 1)?;
    assert_eq!(app.pending_dialog().and_then(|d| d.title.clone()).as_deref(), Some("Apply “User” to the monitor now?"));
    assert!(backend.write_targets().is_empty(), "nothing is planned before Apply");
    app.answer_dialog(DialogAnswer::Press("Apply".to_owned()))?;
    app.wait_until("the switch confirmation", Duration::from_secs(3), |s| s.dialogs().len() == 2)?;
    assert_eq!(
        app.pending_dialog().and_then(|d| d.message.clone()).as_deref(),
        Some("Apply the saved settings of User\nBrightness: 70 → 33")
    );
    assert_eq!(backend.write_count(), 0);
    app.answer_dialog(DialogAnswer::Press("Apply".to_owned()))?;
    app.wait_until("User's copy is the applied one", Duration::from_secs(3), |_| {
        stored_brightness(&storage, "user") == Some(33)
    })?;
    assert_eq!(backend.write_count(), 1, "exactly one write");
    assert_eq!(backend.written_offsets(), vec![vec![72]], "only Brightness");
    assert_eq!(backend.snapshot().values[72], 0x30 + 33, "the device holds it");
    assert_eq!(
        stored_copy(&storage, "user").map(|u| u["source"].clone()),
        Some("monitor".into()),
        "the read-back is the copy"
    );
    Ok(())
}

#[test]
fn an_offer_of_the_mode_on_screen_applies_in_hdr_without_a_backup() -> Result<(), String> {
    let (_guard, backend) = acquire_backend();
    backend.set_hdr_reports(true);
    let storage = en_storage(None);
    let mut app = start_probe(storage.clone());
    let hdr_reason = "Not available while HDR is on.";
    app.wait_until("the HDR read is seen", Duration::from_secs(3), |_| {
        block_of("srgb").as_deref() == Some(hdr_reason)
    })?;
    let mode = MODEL.recognized_mode(&backend.snapshot().values).ok_or("the HDR fixture's mode")?;

    let mut copy = live_capture(&backend);
    let sharpness = &mut copy.data["cmds"]["Image.Sharpness"][0];
    *sharpness = serde_json::json!(sharpness.as_i64().unwrap() ^ 1);
    *MODE_SYNC_COPIES.lock().unwrap() = vec![copy];
    app.press("id:probe-restore")?;
    assert_eq!(last_copies(), Some(Ok((0, Some(mode), None))));

    app.answer_dialogs_myself();
    app.press("id:probe-apply")?;
    app.wait_until("the confirmation", Duration::from_secs(3), |s| s.dialogs().len() == 1)?;
    app.answer_dialog(DialogAnswer::Press("Apply".to_owned()))?;
    app.wait_until("the switch reached the monitor", Duration::from_secs(3), |_| backend.write_count() == 1)?;
    assert_eq!(app.screen().count(&format!("text:{OFFER_STALE}"))?, 0);
    assert!(stored_profiles(&storage).is_empty(), "HDR reads never back up");
    drop(app);
    backend.set_hdr_reports(false);
    Ok(())
}

#[test]
fn a_restore_of_an_hdr_blocked_mode_on_screen_says_it_was_skipped() -> Result<(), String> {
    let (_guard, backend) = acquire_backend();
    backend.set_hdr_reports(true);
    backend.set_raw_value_byte(71, 0x39); // Adobe RGB on screen
    let storage = en_storage(None);
    let mut app = start_with_storage(windowed_root::<MainPreview>(), storage.clone(), Clock::system());
    app.press("label:Modes")?;
    app.wait_for("id:tab-adobe_rgb")?;
    let before = stored_copy(&storage, "adobe_rgb");
    let backup_file = TempFile::new("skip-unsupported");
    let backup =
        moncontrol_protocol::profiles::export_profile_backup(&[copy_with_brightness(&backend, "adobe_rgb", 44)])
            .map_err(|e| e.to_string())?;
    std::fs::write(&backup_file.0, backup).map_err(|e| e.to_string())?;
    app.on_open_dialog(vec![backup_file.0.clone()])?;
    profile_menu(&mut app, "Restore profiles…")?;
    app.wait_for("text:Choose modes to restore")?;
    app.press("role:button[Restore]")?;
    app.wait_for(
        "text:Skipped “Adobe RGB”: this mode can't be applied while HDR is on, so it keeps the monitor's settings.",
    )?;
    app.idle(Duration::from_millis(200))?;
    assert!(app.screen().dialogs().is_empty(), "no Apply offer: {:?}", app.screen().dialogs());
    assert_eq!(stored_copy(&storage, "adobe_rgb"), before);
    assert!(backend.write_targets().is_empty());
    Ok(())
}

#[test]
fn an_offer_is_refused_once_the_monitor_or_its_mode_changed() -> Result<(), String> {
    use moncontrol_app::store::ModeSync;
    let (_guard, backend) = acquire_backend();
    let mut app = start_probe(en_storage(None));
    wait_sync(&mut app, "user", ModeSync::Synced)?;
    *MODE_SYNC_COPIES.lock().unwrap() = vec![user_copy_with_brightness(&backend, 33)];
    app.press("id:probe-restore")?;

    // The monitor now shows RTS: the User offer would be an offset-71 switch. Refused.
    backend.set_raw_value_byte(71, 0x35);
    app.press("id:probe-refresh")?;
    wait_sync(&mut app, "rts", ModeSync::Synced)?;
    app.press("id:probe-apply")?;
    app.wait_for(&format!("text:{OFFER_STALE}"))?;
    assert!(app.screen().dialogs().is_empty());
    assert!(backend.write_targets().is_empty(), "nothing was planned or sent");

    // Back on User, but another X24 (another serial) is the one connected now. Refused.
    backend.set_raw_value_byte(71, 0x31);
    *backend.identity.lock().unwrap() = ("/fake/x24-0".into(), Some("SN002".into()));
    app.press("id:probe-refresh")?;
    wait_sync(&mut app, "user", ModeSync::Synced)?;
    let shown = app.screen().count(&format!("text:{OFFER_STALE}"))?;
    app.press("id:probe-apply")?;
    app.wait_until("refused again", Duration::from_secs(3), |s| {
        s.count(&format!("text:{OFFER_STALE}")).unwrap_or(0) > shown
    })?;
    assert!(backend.write_targets().is_empty(), "nothing was planned or sent");
    Ok(())
}

#[test]
fn apply_while_a_read_is_in_flight_waits_for_it_and_then_asks() -> Result<(), String> {
    use moncontrol_app::store::ModeSync;
    let (_guard, backend) = acquire_backend();
    let storage = en_storage(None);
    let mut app = start_probe(storage.clone());
    wait_sync(&mut app, "user", ModeSync::Synced)?;
    *MODE_SYNC_COPIES.lock().unwrap() = vec![user_copy_with_brightness(&backend, 33)];
    app.press("id:probe-restore")?;

    // A refresh (as when the "Apply now?" dialog hands focus back) is still reading...
    let gate = Arc::new(Gate::new());
    *backend.read_gate.lock().unwrap() = Some(gate.clone());
    app.press("id:probe-refresh")?;
    assert!(gate.wait_until_entered(Duration::from_secs(3)), "the read started");
    *backend.read_gate.lock().unwrap() = None;

    // ...when Apply is pressed: the request waits instead of being dropped.
    app.answer_dialogs_myself();
    app.press("id:probe-apply")?;
    app.idle(Duration::from_millis(200))?;
    assert!(app.screen().dialogs().is_empty(), "nothing is asked while the read is in flight");
    assert!(backend.write_targets().is_empty());

    // Once the read is done, the switch confirmation follows and applies the copy.
    gate.release();
    app.wait_until("the switch confirmation is shown", Duration::from_secs(3), |s| s.dialogs().len() == 1)?;
    assert_eq!(backend.write_count(), 0, "nothing is sent before the answer");
    app.answer_dialog(DialogAnswer::Press("Apply".to_owned()))?;
    app.wait_until("applied", Duration::from_secs(3), |_| stored_brightness(&storage, "user") == Some(33))?;
    assert_eq!(backend.write_count(), 1);
    wait_sync(&mut app, "user", ModeSync::Synced)?;
    Ok(())
}

#[test]
fn a_refresh_during_the_switch_confirmation_never_drops_the_apply() -> Result<(), String> {
    use moncontrol_app::store::ModeSync;
    let (_guard, backend) = acquire_backend();
    let storage = en_storage(None);
    let mut app = start_probe(storage.clone());
    wait_sync(&mut app, "user", ModeSync::Synced)?;
    *MODE_SYNC_COPIES.lock().unwrap() = vec![user_copy_with_brightness(&backend, 33)];
    app.press("id:probe-restore")?;
    app.answer_dialogs_myself();
    app.press("id:probe-apply")?;
    app.wait_until("the switch confirmation is shown", Duration::from_secs(3), |s| s.dialogs().len() == 1)?;

    // While it is open, a refresh starts and is still reading when the user answers Apply.
    let gate = Arc::new(Gate::new());
    *backend.read_gate.lock().unwrap() = Some(gate.clone());
    app.press("id:probe-refresh")?;
    assert!(gate.wait_until_entered(Duration::from_secs(3)), "the read started");
    *backend.read_gate.lock().unwrap() = None;
    let planned = backend.write_targets().len();
    app.answer_dialog(DialogAnswer::Press("Apply".to_owned()))?;
    app.idle(Duration::from_millis(200))?;
    assert_eq!(backend.write_count(), 0, "the switch waits for the read");
    assert_eq!(backend.write_targets().len(), planned);

    // The read ends: the switch goes next, checks its effects again (unchanged) and sends once.
    gate.release();
    app.idle(Duration::from_millis(500))?;
    app.wait_until("applied", Duration::from_secs(3), |_| stored_brightness(&storage, "user") == Some(33))?;
    assert_eq!(backend.write_count(), 1);
    assert_eq!(app.screen().dialogs().len(), 1, "unchanged effects are not asked again");
    wait_sync(&mut app, "user", ModeSync::Synced)?;
    Ok(())
}

#[test]
fn a_second_switch_request_while_one_is_in_flight_is_refused() -> Result<(), String> {
    use moncontrol_app::store::ModeSync;
    let (_guard, backend) = acquire_backend();
    let storage = en_storage(Some(serde_json::json!([imported_seed("rts", 55)])));
    let mut app = start_probe(storage.clone());
    wait_sync(&mut app, "user", ModeSync::Synced)?;
    *MODE_SYNC_COPIES.lock().unwrap() = vec![user_copy_with_brightness(&backend, 33)];
    app.press("id:probe-restore")?;
    app.answer_dialogs_myself();
    app.press("id:probe-apply")?;
    app.wait_until("the switch confirmation is shown", Duration::from_secs(3), |s| s.dialogs().len() == 1)?;

    // Apply again (or switch elsewhere) while the first is waiting for its answer.
    app.press("id:probe-apply")?;
    app.wait_for(&format!("text:{ALREADY_SWITCHING}"))?;
    app.idle(Duration::from_millis(200))?;
    assert_eq!(app.screen().dialogs().len(), 1, "no second confirmation");

    app.answer_dialog(DialogAnswer::Press("Apply".to_owned()))?;
    app.wait_until("applied", Duration::from_secs(3), |_| stored_brightness(&storage, "user") == Some(33))?;
    app.idle(Duration::from_millis(200))?;
    assert_eq!(backend.write_count(), 1, "one write");
    Ok(())
}

#[test]
fn panel_protect_in_flight_ends_through_the_same_path_as_a_waiting_switch() -> Result<(), String> {
    use moncontrol_app::store::ModeSync;
    let (_guard, backend) = acquire_backend();
    let storage = en_storage(None);
    let mut app = start_probe(storage.clone());
    wait_sync(&mut app, "user", ModeSync::Synced)?;
    *MODE_SYNC_COPIES.lock().unwrap() = vec![user_copy_with_brightness(&backend, 33)];
    app.press("id:probe-restore")?;
    app.answer_dialogs_myself();

    // Clean screen is asked first, then the switch; answering Start runs Panel Protect, which
    // is still in flight when the switch is answered Apply.
    app.press("id:probe-clean")?;
    app.wait_until("clean asked", Duration::from_secs(3), |s| s.dialogs().len() == 1)?;
    app.press("id:probe-apply")?;
    app.wait_until("switch asked", Duration::from_secs(3), |s| s.dialogs().len() == 2)?;
    let gate = Arc::new(Gate::new());
    *backend.protect_gate.lock().unwrap() = Some(gate.clone());
    app.answer_dialog(DialogAnswer::Press("Start cleaning".to_owned()))?;
    assert!(gate.wait_until_entered(Duration::from_secs(3)), "Panel Protect started");
    app.answer_dialog(DialogAnswer::Press("Apply".to_owned()))?;
    app.idle(Duration::from_millis(200))?;
    assert_eq!(backend.write_count(), 0, "the switch waits for Panel Protect");

    // Panel Protect ends: the switch takes its turn, finds cleaning under way and says so; it
    // sends nothing and releases the monitor.
    gate.release();
    app.wait_for("text:/^Cleaning — controls return in about/")?;
    app.idle(Duration::from_millis(200))?;
    assert_eq!(backend.write_count(), 1, "only Panel Protect");
    assert!(stored_brightness(&storage, "user") != Some(33));
    // Nothing is left holding the monitor: a read runs (and the switch slot is free).
    let changed = values_with_brightness(&backend, 42);
    backend.state.lock().unwrap().0 = changed;
    app.press("id:probe-refresh")?;
    app.wait_until("a read ran", Duration::from_secs(3), |_| stored_brightness(&storage, "user") == Some(42))?;
    Ok(())
}

#[test]
fn a_delayed_device_event_never_overwrites_a_newer_restore() -> Result<(), String> {
    use moncontrol_app::store::ModeSync;
    let (_guard, backend, _) = acquire_env();
    let storage = en_storage(None);
    let mut app = start_probe(storage.clone());
    wait_sync(&mut app, "user", ModeSync::Synced)?;

    // A CLI update from when the monitor showed RTS, still queued...
    let mut stale = backend.daemon_read();
    stale.values[71] = 0x35;
    stale.values[72] = 0x30 + 12;
    // ...a newer read showed User (above), and the user restores RTS, saved as imported.
    let rts = copy_with_brightness(&backend, "rts", 44);
    *MODE_SYNC_COPIES.lock().unwrap() = vec![rts.clone()];
    app.press("id:probe-restore")?;
    assert_eq!(last_copies(), Some(Ok((1, None, None))));
    let restored = stored_copy(&storage, "rts").ok_or("RTS was not saved")?;

    // The old event arrives last: it only asks for a fresh read, which shows User.
    backend.push_event(DaemonEvent::DeviceUpdated(stale));
    app.idle(Duration::from_millis(300))?;
    assert_eq!(stored_copy(&storage, "rts"), Some(restored), "the restored RTS bytes survive");
    assert_eq!(stored_brightness(&storage, "rts"), Some(44));
    assert_eq!(sync_of("user"), Some(ModeSync::Synced));
    assert_eq!(sync_of("rts"), Some(ModeSync::Saved));
    // An event for another monitor on the same path (another serial) is ignored too.
    let mut other = backend.daemon_read();
    other.serial = Some("SN999".into());
    backend.push_event(DaemonEvent::DeviceUpdated(other));
    app.idle(Duration::from_millis(200))?;
    assert!(backend.write_targets().is_empty());
    Ok(())
}

#[test]
fn a_backup_storage_refused_is_never_synced_and_is_retried() -> Result<(), String> {
    use moncontrol_app::store::{ModeSync, PersistFailed};
    let (_guard, backend) = acquire_backend();
    let prefs = r#"{"language":"en"}"#.to_owned();
    let used = "prefs_v1".len() + prefs.len() + "filler".len();
    let filler = "x".repeat(nsh_core::storage::QUOTA - used - 50);
    let storage = MemoryStorage::new([("prefs_v1".to_owned(), prefs), ("filler".to_owned(), filler)]);
    let mut app = start_probe(storage.clone());

    // The first read's backup doesn't fit: the error shows, and User is not Synced (or saved).
    app.wait_for(&format!("text:{SAVE_FAILED}"))?;
    assert_eq!(sync_of("user"), Some(ModeSync::NotSaved));
    assert!(stored_profiles(&storage).is_empty());

    // The next read retries (and fails again) without repeating the error.
    app.press("id:probe-refresh")?;
    app.idle(Duration::from_millis(300))?;
    assert_eq!(app.screen().count(&format!("text:{SAVE_FAILED}"))?, 1, "{}", shot(&app));
    assert_eq!(sync_of("user"), Some(ModeSync::NotSaved));

    // A GI import that doesn't fit saves nothing and reports nothing saved.
    app.press("id:probe-import-gi")?;
    assert_eq!(last_copies(), Some(Err(PersistFailed)));
    assert!(stored_profiles(&storage).is_empty());
    assert_eq!(sync_of("eco"), Some(ModeSync::NotSaved));

    // With space again, the next read saves the backup.
    app.press("id:probe-free-space")?;
    app.press("id:probe-refresh")?;
    wait_sync(&mut app, "user", ModeSync::Synced)?;
    assert_eq!(stored_copy(&storage, "user").map(|u| u["profile"].clone()), Some(live_capture(&backend).to_json()));
    assert!(backend.write_targets().is_empty());
    Ok(())
}

#[test]
fn a_monitor_that_backs_nothing_up_leaves_saved_copies_alone() -> Result<(), String> {
    use moncontrol_app::store::ModeSync;
    // Like the debug demo monitor (`MONCONTROL_DEMO_SNAPSHOT`), whose reads may share the app's
    // real storage.
    let (_guard, backend) = acquire_backend();
    backend.backs_up.store(false, Ordering::SeqCst);
    let user_seed = imported_seed("user", 55);
    let storage = en_storage(Some(serde_json::json!([user_seed.clone()])));
    let storage_before = storage.entries()["mode_profiles_v1"].clone();
    let mut app = start_probe(storage.clone());
    wait_sync(&mut app, "user", ModeSync::Saved)?;
    app.press("id:probe-refresh")?;
    app.idle(Duration::from_millis(300))?;
    assert_eq!(sync_of("user"), Some(ModeSync::Saved));
    assert_eq!(storage.entries()["mode_profiles_v1"], storage_before);
    assert_eq!(sync_of("eco"), Some(ModeSync::NotSaved), "and nothing new is saved");
    Ok(())
}

#[test]
fn losing_the_monitor_ends_synced_and_offers_but_keeps_saved_copies() -> Result<(), String> {
    use moncontrol_app::store::ModeSync;
    let (_guard, backend, _) = acquire_env();
    let storage = en_storage(None);
    let mut app = start_probe(storage.clone());
    wait_sync(&mut app, "user", ModeSync::Synced)?;

    // Two monitors can't be told apart: no live comparison, the copy stays, and with nothing
    // established on screen a restore of User is just saved (no offer).
    *backend.read_error.lock().unwrap() = Some(DeviceError::MultipleDevices(2));
    app.press("id:probe-refresh")?;
    wait_sync(&mut app, "user", ModeSync::Saved)?;
    *MODE_SYNC_COPIES.lock().unwrap() = vec![user_copy_with_brightness(&backend, 33)];
    app.press("id:probe-restore")?;
    assert_eq!(last_copies(), Some(Ok((1, None, None))));
    assert_eq!(stored_brightness(&storage, "user"), Some(33));

    // Gone: without a model there is no copy to show, but storage keeps it.
    *backend.read_error.lock().unwrap() = Some(DeviceError::NotFound);
    app.press("id:probe-refresh")?;
    wait_sync(&mut app, "user", ModeSync::NotSaved)?;
    assert!(stored_copy(&storage, "user").is_some());

    // Back: the first read is the monitor's User again.
    *backend.read_error.lock().unwrap() = None;
    app.press("id:probe-refresh")?;
    wait_sync(&mut app, "user", ModeSync::Synced)?;

    // A write sent but not read back: the monitor's state is unknown.
    *backend.set_error_once.lock().unwrap() = Some(DeviceError::Unverified("read-back failed".into()));
    app.press("id:probe-set-brightness")?;
    wait_sync(&mut app, "user", ModeSync::Saved)?;
    app.press("id:probe-refresh")?;
    wait_sync(&mut app, "user", ModeSync::Synced)?;

    // The daemon reports the displayed monitor disconnected (through its pending reminder).
    backend.push_event(DaemonEvent::ReminderDue(make_pending(41, ReminderEvent::LongTime)));
    app.wait_for("id:pending-reminder-banner")?;
    backend.push_event(DaemonEvent::ReminderCleared { id: 41, reason: ReminderClearReason::Disconnected });
    wait_sync(&mut app, "user", ModeSync::Saved)?;
    assert_eq!(backend.write_count(), 0);
    Ok(())
}

/// Waits until mode tab `mode`'s hint (its accessibility description: the sync state, or why it
/// can't be switched to) reads `hint`.
fn wait_hint(app: &mut Headless, mode: &str, hint: &str) -> Result<(), String> {
    let sel = format!("id:tab-{mode}");
    app.wait_until(&format!("{mode}'s hint is {hint:?}"), Duration::from_secs(5), |s| {
        s.accessibility_description(&sel).ok().flatten().as_deref() == Some(hint)
    })
}

/// Waits until mode tab `mode` is the selected one (the monitor's mode).
fn wait_selected(app: &mut Headless, mode: &str) -> Result<(), String> {
    let sel = format!("id:tab-{mode}");
    app.wait_until(&format!("{mode} selected"), Duration::from_secs(5), |s| {
        s.accessibility_state(&sel).is_ok_and(|a| a.selected)
    })
}

/// Chooses `item` from the Modes page's "⋯" profile menu in the title bar.
fn profile_menu(app: &mut Headless, item: &str) -> Result<(), String> {
    let trigger = if item.is_ascii() || item.starts_with("Import") || item.starts_with("Restore") {
        "label:More profile actions"
    } else {
        "label:更多配置操作"
    };
    app.press(trigger)?;
    app.wait_for(&format!("text:{item}"))?;
    app.press(&format!("text:{item}"))
}

#[test]
fn every_channel_of_a_picked_color_is_written_even_as_the_daemon_reports_each_write() -> Result<(), String> {
    use moncontrol_app::store::ModeSync;
    // Device bug report: choosing (x, y, z) in the crosshair color field gave (x, 255, 255).
    let (_guard, backend, _) = acquire_env();
    backend.emit_updates.store(true, Ordering::SeqCst);
    let mut app = start_probe(en_storage(None));
    wait_sync(&mut app, "user", ModeSync::Synced)?;
    app.press("id:probe-set-colors")?;
    let values = |b: &FakeBackend, ids: [&str; 3]| {
        let r = b.snapshot();
        let snap = MODEL.snapshot(&r.values, &r.status).unwrap();
        ids.map(|id| snap.settings.iter().find(|v| v.id == id).unwrap().value)
    };
    app.wait_until("all six channels written", Duration::from_secs(5), |_| {
        values(&backend, ["crosshair_r", "crosshair_g", "crosshair_b"]) == [10, 100, 200]
            && values(&backend, ["color_r", "color_g", "color_b"]) == [20, 40, 60]
    })
    .map_err(|e| {
        format!(
            "{e}; crosshair {:?}, color {:?}",
            values(&backend, ["crosshair_r", "crosshair_g", "crosshair_b"]),
            values(&backend, ["color_r", "color_g", "color_b"])
        )
    })?;
    assert_eq!(backend.write_count(), 6, "one verified write per channel");
    Ok(())
}

#[test]
fn synced_compares_only_the_modes_own_settings() -> Result<(), String> {
    use moncontrol_app::store::ModeSync;
    // A monitor that backs nothing up, so the seeded copy stays what is compared.
    let (_guard, backend) = acquire_backend();
    backend.backs_up.store(false, Ordering::SeqCst);
    let live = live_capture(&backend);

    // Differs only in global settings (crosshair on, Adaptive-Sync off): still Synced.
    let mut globals_differ = live.clone();
    globals_differ.data["cmds"]["Gaming.AICrosshairSwitch"][0] = serde_json::json!(1);
    globals_differ.data["cmds"]["Gaming.AdaptiveSync"][0] = serde_json::json!(0);
    assert_ne!(globals_differ, live);
    let mut app = start_probe(en_storage(Some(
        serde_json::json!([{ "profile": globals_differ.to_json(), "source": "imported" }]),
    )));
    wait_sync(&mut app, "user", ModeSync::Synced)?;
    drop(app);

    // Differs in a picture setting (Gamma): Saved.
    let mut picture_differs = live.clone();
    let gamma = MODEL.profile_value_pointer("gamma").unwrap();
    let g = picture_differs.data.pointer(&gamma).unwrap().as_i64().unwrap();
    *picture_differs.data.pointer_mut(&gamma).unwrap() = serde_json::json!(if g == 0 { 1 } else { 0 });
    let mut app = start_probe(en_storage(Some(
        serde_json::json!([{ "profile": picture_differs.to_json(), "source": "imported" }]),
    )));
    wait_sync(&mut app, "user", ModeSync::Saved)?;
    Ok(())
}

#[test]
fn a_newer_color_commit_drops_the_older_commits_unsent_channels() -> Result<(), String> {
    use moncontrol_app::store::ModeSync;
    let (_guard, backend) = acquire_backend();
    let mut app = start_probe(en_storage(None));
    wait_sync(&mut app, "user", ModeSync::Synced)?;

    // The first commit's red is being written when the second commit comes.
    let gate = Arc::new(Gate::new());
    *backend.set_gate.lock().unwrap() = Some(gate.clone());
    app.press("id:probe-color-first")?;
    assert!(gate.wait_until_entered(Duration::from_secs(3)), "red is being written");
    app.press("id:probe-color-second")?;
    gate.release();

    let rgb = |b: &FakeBackend| {
        let r = b.snapshot();
        let snap = MODEL.snapshot(&r.values, &r.status).unwrap();
        ["crosshair_r", "crosshair_g", "crosshair_b"].map(|id| snap.settings.iter().find(|v| v.id == id).unwrap().value)
    };
    wait_device(&mut app, "the second color", || rgb(&backend) == [30, 255, 40])
        .map_err(|e| format!("{e}; {:?}", rgb(&backend)))?;
    app.idle(Duration::from_millis(300))?;
    assert_eq!(rgb(&backend), [30, 255, 40], "the second color wins");
    // Written: the first commit's red (already under way), then the second's red and blue.
    // Green, which the second commit didn't touch, is never written (not even the first's 100).
    let written = backend.written_offsets();
    assert_eq!(written.len(), 3, "{written:?}");
    assert!(written.iter().flatten().all(|o| !(155..158).contains(o)), "green untouched: {written:?}");
    Ok(())
}

// ---- UI round 2, Phase 1: shared `ui` pieces (disclosures, color field, tab strip, toast,
// ---- sidebar bottom bar). Kept together; other blocks belong to other work.

/// The color field and a persisted disclosure, bound to the store, alone on a page.
#[nsh_core::prelude::component]
fn Phase1Harness() -> impl nsh_core::prelude::IntoElement {
    use nsh_core::prelude::*;
    moncontrol_app::store::start();
    view()
        .flex_1()
        .gap(px(8.0))
        // Rows are made per model, once the monitor was read (as the pages do).
        .child(when(
            || moncontrol_app::store::store().model().is_some(),
            || {
                moncontrol_app::controls::color_setting(["crosshair_r", "crosshair_g", "crosshair_b"], || {
                    "Crosshair color".into()
                })
            },
        ))
        .child(moncontrol_app::controls::disclosure(
            "phase1_group",
            || "Persisted group".into(),
            false,
            text("Inside the group").test_id("phase1-inside"),
        ))
        .child(moncontrol_app::ui::toast_host(moncontrol_app::ui::ToastHost::Main))
}

/// A switch disclosure's rows leave while its switch is off and come back when it is on; a user
/// disclosure starts collapsed, says its expanded state, and opens and closes from its header.
#[test]
fn phase1_disclosures_reveal_and_hide_their_children() -> Result<(), String> {
    let (_guard, backend) = acquire_backend();
    let storage = MemoryStorage::new([("prefs_v1".to_owned(), r#"{"language":"en"}"#.to_owned())]);
    let mut app = start_with_storage(windowed_root::<MainPreview>(), storage, Clock::system());
    app.press("id:nav-gallery")?;
    app.wait_for("id:gallery-switch-disclosure")?;
    app.wait_for("text:Static Screen: Level")?;
    let switch = "id:gallery-switch-disclosure >> label:Static Screen Detection";
    app.press(switch)?;
    app.wait_for_gone("text:Static Screen: Level", Duration::from_secs(3))?;
    assert!(!app.shows("Static Screen: Area"), "{}", shot(&app));
    app.press(switch)?;
    app.wait_for("text:Static Screen: Area")?;

    let header = "role:button[Disclosure (starts collapsed)]";
    assert_eq!(app.screen().count("id:gallery-disclosed-row")?, 0, "starts collapsed: {}", shot(&app));
    assert_eq!(app.screen().accessibility_state(header)?.expanded, Some(false));
    app.press(header)?;
    app.wait_for("id:gallery-disclosed-row")?;
    assert_eq!(app.screen().accessibility_state(header)?.expanded, Some(true));
    app.press(header)?;
    app.wait_for_gone("id:gallery-disclosed-row", Duration::from_secs(3))?;
    assert_eq!(backend.write_count(), 0, "the gallery never writes the monitor");
    Ok(())
}

/// A persisted disclosure keeps the user's choice in the preferences, across launches.
#[test]
fn phase1_disclosure_state_persists() -> Result<(), String> {
    let (_guard, _) = acquire_backend();
    let storage = MemoryStorage::new([("prefs_v1".to_owned(), r#"{"language":"en"}"#.to_owned())]);
    let mut app = start_with_storage(windowed_root::<Phase1Harness>(), storage.clone(), Clock::system());
    app.wait_for("role:button[Persisted group]")?;
    assert_eq!(app.screen().count("id:phase1-inside")?, 0);
    app.press("role:button[Persisted group]")?;
    app.wait_for("id:phase1-inside")?;
    app.idle(Duration::from_millis(100))?;
    drop(app);
    let prefs: serde_json::Value = serde_json::from_str(&storage.entries()["prefs_v1"]).unwrap();
    assert_eq!(prefs["expanded_groups"], serde_json::json!(["phase1_group"]), "{prefs}");
    let mut app = start_with_storage(windowed_root::<Phase1Harness>(), storage, Clock::system());
    app.wait_for("id:phase1-inside")?;
    Ok(())
}

/// The color popover is a draft: Escape drops it (no write, even after a change); Done (or a
/// press outside) writes only the channels that changed, each one planned and verified write, the
/// planner's for that channel alone, in R, G, B order.
#[test]
fn phase1_color_field_writes_only_changed_channels() -> Result<(), String> {
    let (_guard, backend) = acquire_backend();
    let storage = MemoryStorage::new([("prefs_v1".to_owned(), r#"{"language":"en"}"#.to_owned())]);
    let mut app = start_with_storage(windowed_root::<Phase1Harness>(), storage, Clock::system());
    let swatch = "label:/^Crosshair color, #/";
    app.wait_for(swatch)?;
    let before = backend.write_count();

    // Open and close without a change: nothing is written.
    app.press(swatch)?;
    app.wait_for("label:Crosshair Red")?;
    app.press_key("escape")?;
    app.wait_for_gone("label:Crosshair Red", Duration::from_secs(3))?;
    app.idle(Duration::from_millis(200))?;
    assert_eq!(backend.write_count(), before, "an unchanged color writes nothing");

    // A change then Escape: dropped, nothing written, the swatch keeps the monitor's color.
    let label_before = app.screen().accessibility(Some(swatch))?.and_then(|n| n.label).unwrap_or_default();
    app.press(swatch)?;
    app.wait_for("label:Crosshair Red")?;
    app.clear("label:Crosshair Red")?;
    app.type_text("label:Crosshair Red", "200")?;
    app.submit("label:Crosshair Red")?;
    app.press_key("escape")?;
    app.wait_for_gone("label:Crosshair Red", Duration::from_secs(3))?;
    app.idle(Duration::from_millis(300))?;
    assert_eq!(backend.write_count(), before, "Escape drops the draft");
    assert_eq!(app.screen().accessibility(Some(swatch))?.and_then(|n| n.label).unwrap_or_default(), label_before);

    // Red typed as 200, then Done: exactly one write, red's.
    app.press(swatch)?;
    app.wait_for("label:Crosshair Red")?;
    app.clear("label:Crosshair Red")?;
    app.type_text("label:Crosshair Red", "200")?;
    app.submit("label:Crosshair Red")?;
    app.press("role:button[Done]")?;
    app.wait_for_gone("label:Crosshair Red", Duration::from_secs(3))?;
    app.wait_until("the red channel written", Duration::from_secs(3), |_| backend.write_count() == before + 1)?;
    app.idle(Duration::from_millis(300))?;
    assert_eq!(backend.write_count(), before + 1, "only the changed channel is written");
    // The bytes of that one write are exactly the planner's for red alone.
    let fresh = FakeBackend::new().snapshot();
    let red_only =
        MODEL.plan_set(&fresh.values, &fresh.status, SDR, "crosshair_r", 200, false).map_err(|e| format!("{e:?}"))?;
    let expected: Vec<usize> = red_only.wire_changes.iter().map(|c| c.offset).collect();
    assert_eq!(backend.written_offsets().last().cloned().unwrap_or_default(), expected, "red alone");
    app.wait_for("label:/^Crosshair color, #C8/")?;

    // Green and blue changed together: two writes, green first, red untouched.
    app.press(swatch)?;
    app.wait_for("label:Crosshair Green")?;
    for (field, value) in [("label:Crosshair Green", "10"), ("label:Crosshair Blue", "20")] {
        app.clear(field)?;
        app.type_text(field, value)?;
        app.submit(field)?;
    }
    app.press("role:button[Done]")?;
    app.wait_until("green and blue written", Duration::from_secs(5), |_| backend.write_count() == before + 3)?;
    app.idle(Duration::from_millis(300))?;
    assert_eq!(backend.write_count(), before + 3);
    let offsets = backend.written_offsets();
    let plan = |id: &str, v: i32| {
        MODEL
            .plan_set(&fresh.values, &fresh.status, SDR, id, v, false)
            .map(|p| p.wire_changes.iter().map(|c| c.offset).collect::<Vec<_>>())
    };
    assert_eq!(offsets[offsets.len() - 2], plan("crosshair_g", 10).map_err(|e| format!("{e:?}"))?, "green first");
    assert_eq!(offsets[offsets.len() - 1], plan("crosshair_b", 20).map_err(|e| format!("{e:?}"))?, "then blue");
    app.wait_for("label:/^Crosshair color, #C80A14/")?;
    Ok(())
}

fn quick_list(storage: &MemoryStorage) -> Vec<String> {
    serde_json::from_str::<moncontrol_app::prefs::Prefs>(&storage.entries()["prefs_v1"]).unwrap().quick_controls
}

/// Preferences with `quick_controls` seeded (`None`: the defaults), tall enough to show the
/// whole arranger.
fn quick_preferences(quick: Option<&[&str]>) -> Result<(Headless, Arc<MemoryStorage>), String> {
    let prefs = match quick {
        Some(q) => serde_json::json!({ "language": "en", "quick_controls": q }).to_string(),
        None => r#"{"language":"en"}"#.to_owned(),
    };
    let storage = MemoryStorage::new([("prefs_v1".to_owned(), prefs)]);
    let mut app = start_with_storage(windowed_root::<MainPreview>(), storage.clone(), Clock::system());
    app.set_viewport(Size { width: px(1100.0), height: px(1500.0) })?;
    app.press("id:nav-preferences")?;
    app.wait_for("id:quick-chosen >> role:adjustable")?;
    Ok((app, storage))
}

fn center(app: &Headless, selector: &str) -> Result<(f32, f32), String> {
    let b = app.screen().layout(selector)?.ok_or_else(|| format!("no {selector}"))?.bounds;
    Ok((b.origin.x.0 + b.size.width.0 / 2.0, b.origin.y.0 + b.size.height.0 / 2.0))
}

/// Drags from the middle of `from` to `to` (page coordinates) and lets go.
fn drag_to(app: &mut Headless, from: &str, to: (f32, f32)) -> Result<(), String> {
    let (x, y) = center(app, from)?;
    app.drag(from, nsh_core::Point { x: px(to.0 - x), y: px(to.1 - y) }, nsh_testing::DragOptions::default())?;
    app.idle(Duration::from_millis(400)).map(|_| ())
}

#[test]
fn adding_and_removing_a_tray_control_moves_it_between_the_panes() -> Result<(), String> {
    let (_guard, backend) = acquire_backend();
    let (mut app, storage) = quick_preferences(Some(&["sdr_brightness_mode", "low_blue_light"]))?;
    let add = "id:quick-available >> role:button[Add Brightness]";
    let remove = "id:quick-chosen >> role:button[Remove Brightness]";
    assert_eq!(app.screen().count(remove)?, 0);
    app.press(add)?;
    app.wait_for(remove)?;
    app.wait_for_gone(add, Duration::from_secs(3))?;
    assert_eq!(quick_list(&storage), ["sdr_brightness_mode", "low_blue_light", "brightness"]);
    app.press(remove)?;
    app.wait_for(add)?;
    assert_eq!(app.screen().count(remove)?, 0);
    assert_eq!(quick_list(&storage), ["sdr_brightness_mode", "low_blue_light"]);
    // Back in its OSD page's section, in OSD order.
    let y = |app: &Headless, sel: &str| center(app, sel).map(|c| c.1);
    let (modes, button, input) = (
        y(&app, "id:quick-available >> text:Modes")?,
        y(&app, add)?,
        y(&app, "id:quick-available >> text:Input Source")?,
    );
    assert!(modes < button && button < input, "{modes} < {button} < {input}");
    assert!(y(&app, "id:quick-available >> role:button[Add Contrast]")? > button, "Brightness comes before Contrast");
    assert_eq!(backend.write_count(), 0);
    Ok(())
}

#[test]
fn dragging_arranges_the_tray_controls() -> Result<(), String> {
    let (_guard, backend) = acquire_backend();
    let (mut app, storage) = quick_preferences(None)?;
    let handle = |name: &str| format!("id:quick-chosen >> role:adjustable[Move {name}]");

    // Within the tray pane: Brightness dropped just below Low Blue Light's middle.
    let (x, lbl) = center(&app, &handle("Low Blue Light"))?;
    drag_to(&mut app, &handle("Brightness"), (x, lbl + 6.0))?;
    assert_eq!(
        quick_list(&storage),
        ["sdr_brightness_mode", "low_blue_light", "brightness", "auto_dim", "static_screen_detection"]
    );

    // From Available to position 1 of the tray pane.
    let (_, first) = center(&app, &handle("SDR Brightness"))?;
    let (_, second) = center(&app, &handle("Low Blue Light"))?;
    let (pane_x, _) = center(&app, "id:quick-chosen")?;
    drag_to(&mut app, "id:quick-available >> text:Contrast", (pane_x, (first + second) / 2.0))?;
    assert_eq!(
        quick_list(&storage),
        ["sdr_brightness_mode", "contrast", "low_blue_light", "brightness", "auto_dim", "static_screen_detection"]
    );
    app.wait_for_gone("id:quick-available >> role:button[Add Contrast]", Duration::from_secs(3))?;

    // From the tray pane to Available: removed.
    let available = center(&app, "id:quick-available")?;
    drag_to(&mut app, &handle("Low Blue Light"), available)?;
    assert_eq!(
        quick_list(&storage),
        ["sdr_brightness_mode", "contrast", "brightness", "auto_dim", "static_screen_detection"]
    );
    app.wait_for("id:quick-available >> role:button[Add Low Blue Light]")?;

    // Onto the Language row: nothing changes, the row is back.
    let language = center(&app, "text:Language")?;
    drag_to(&mut app, &handle("Brightness"), language)?;
    assert_eq!(
        quick_list(&storage),
        ["sdr_brightness_mode", "contrast", "brightness", "auto_dim", "static_screen_detection"]
    );
    app.wait_for(&handle("Brightness"))?;
    assert_eq!(backend.write_count(), 0);
    Ok(())
}

#[test]
fn a_focused_handle_moves_its_row_with_the_arrow_keys_and_keeps_the_focus() -> Result<(), String> {
    let (_guard, backend) = acquire_backend();
    let (mut app, storage) = quick_preferences(None)?;
    app.press("id:quick-chosen >> role:adjustable[Move Brightness]")?;
    app.press_key("down")?;
    app.idle(Duration::from_millis(300))?;
    assert_eq!(
        quick_list(&storage),
        ["sdr_brightness_mode", "brightness", "low_blue_light", "auto_dim", "static_screen_detection"]
    );
    // The same handle still has the focus: the next press moves Brightness again.
    app.press_key("down")?;
    app.idle(Duration::from_millis(300))?;
    assert_eq!(
        quick_list(&storage),
        ["sdr_brightness_mode", "low_blue_light", "brightness", "auto_dim", "static_screen_detection"]
    );
    app.press_key("up")?;
    app.idle(Duration::from_millis(300))?;
    assert_eq!(
        quick_list(&storage),
        ["sdr_brightness_mode", "brightness", "low_blue_light", "auto_dim", "static_screen_detection"]
    );
    assert_eq!(backend.write_count(), 0);
    Ok(())
}

/// Escape returns a dragged row; Tab reaches a row's ×, Enter presses it, and the focus moves to
/// the next row's ×.
#[test]
fn escape_cancels_a_drag_and_the_keyboard_removes_rows_one_after_another() -> Result<(), String> {
    let (_guard, backend) = acquire_backend();
    let (mut app, storage) = quick_preferences(None)?;
    let defaults = ["brightness", "sdr_brightness_mode", "low_blue_light", "auto_dim", "static_screen_detection"];
    let handle = "id:quick-chosen >> role:adjustable[Move Brightness]";
    let (x, y) = center(&app, handle)?;
    let (ax, ay) = center(&app, "id:quick-available")?;
    app.drag_and_hold(handle, nsh_core::Point { x: px(ax - x), y: px(ay - y) }, nsh_testing::DragOptions::default())?;
    app.press_key("escape")?;
    app.drop_held()?;
    app.idle(Duration::from_millis(400))?;
    assert_eq!(quick_list(&storage), defaults, "over Available, but Escape cancelled");

    app.press(handle)?;
    app.press_key("tab")?;
    app.press_key("enter")?;
    app.idle(Duration::from_millis(400))?;
    assert_eq!(quick_list(&storage), defaults[1..]);
    app.press_key("enter")?;
    app.idle(Duration::from_millis(400))?;
    assert_eq!(quick_list(&storage), defaults[2..], "the focus moved to the next row's ×");
    drop(app);

    // The last row removed: the focus goes to its + in Available.
    let (mut app, storage) = quick_preferences(Some(&["brightness"]))?;
    app.press("id:quick-chosen >> role:adjustable[Move Brightness]")?;
    app.press_key("tab")?;
    app.press_key("enter")?;
    app.idle(Duration::from_millis(400))?;
    assert!(quick_list(&storage).is_empty());
    app.press_key("enter")?;
    app.idle(Duration::from_millis(400))?;
    assert_eq!(quick_list(&storage), ["brightness"], "Enter on the focused + adds it back");
    assert_eq!(backend.write_count(), 0);
    Ok(())
}

#[test]
fn groups_separators_and_spaces_get_distinct_tokens_and_groups_follow_their_first_setting() -> Result<(), String> {
    let (_guard, backend) = acquire_backend();
    let (mut app, storage) = quick_preferences(Some(&["brightness", "low_blue_light"]))?;
    for name in ["Group", "Separator", "Space"] {
        for _ in 0..2 {
            app.press(&format!("id:quick-available >> role:button[Add {name}]"))?;
            app.idle(Duration::from_millis(100))?;
        }
    }
    assert_eq!(
        quick_list(&storage),
        [
            "brightness",
            "low_blue_light",
            "@group:1",
            "@group:2",
            "@separator:1",
            "@separator:2",
            "@spacer:1",
            "@spacer:2"
        ]
    );
    // Nothing below either group but structure: both have the generic title.
    let handle = |name: &str| format!("id:quick-chosen >> role:adjustable[Move {name}]");
    assert_eq!(app.screen().count(&handle("Group"))?, 2);
    // The first group dragged to the top heads Brightness: it takes its OSD page's name.
    let (pane_x, top) = center(&app, &handle("Brightness"))?;
    drag_to(&mut app, &format!("{} >> nth=0", handle("Group")), (pane_x, top - 10.0))?;
    assert_eq!(quick_list(&storage)[..3], ["@group:1", "brightness", "low_blue_light"]);
    app.wait_for(&handle("Modes"))?;
    assert_eq!(app.screen().count(&handle("Group"))?, 1);
    // A setting from another page dropped first under the header renames it.
    let (_, header) = center(&app, &handle("Modes"))?;
    let (_, first) = center(&app, &handle("Brightness"))?;
    drag_to(&mut app, "id:quick-available >> text:Pixel Shift", (pane_x, (header + first) / 2.0))?;
    assert_eq!(quick_list(&storage)[..3], ["@group:1", "pixel_shift", "brightness"]);
    app.wait_for(&handle("OLED Care"))?;
    assert_eq!(app.screen().count(&handle("Modes"))?, 0);
    assert_eq!(backend.write_count(), 0);
    Ok(())
}

/// The tray draws groups (collapsible, named by their first setting), separators and spaces;
/// a group with no setting is not drawn, and a collapse is remembered.
#[test]
fn the_tray_draws_and_collapses_groups() -> Result<(), String> {
    let (_guard, backend) = acquire_backend();
    let prefs = serde_json::json!({
        "language": "en",
        "quick_controls": ["brightness", "@separator:1", "low_blue_light", "@group:1", "pixel_shift", "@spacer:1", "auto_dim", "@group:2", "other_model_setting", "@later:1"],
    })
    .to_string();
    let storage = MemoryStorage::new([("prefs_v1".to_owned(), prefs)]);
    let mut panel = start_with_storage(windowed_root::<TrayPanelPreview>(), storage.clone(), Clock::system());
    panel.wait_for("id:pixel_shift")?;
    assert_eq!(panel.screen().count("id:tray-separator")?, 1);
    assert_eq!(panel.screen().count("id:tray-spacer")?, 1);
    let header = "role:button[OLED Care]";
    assert_eq!(panel.screen().count(header)?, 1, "the group is named after Pixel Shift's menu");
    assert_eq!(panel.screen().count("role:button[Group]")?, 0, "a group with no setting is not drawn");
    assert_eq!(panel.screen().accessibility_state(header)?.expanded, Some(true));
    panel.press(header)?;
    panel.wait_for_gone("id:pixel_shift", Duration::from_secs(3))?;
    panel.wait_for_gone("id:auto_dim", Duration::from_secs(3))?;
    assert_eq!(panel.screen().count("id:brightness")?, 1, "{}", shot(&panel));
    let saved: moncontrol_app::prefs::Prefs = serde_json::from_str(&storage.entries()["prefs_v1"]).unwrap();
    assert_eq!(saved.collapsed_groups, ["@group:1"]);
    assert_eq!(
        saved.quick_controls,
        [
            "brightness",
            "@separator:1",
            "low_blue_light",
            "@group:1",
            "pixel_shift",
            "@spacer:1",
            "auto_dim",
            "@group:2",
            "other_model_setting",
            "@later:1"
        ],
        "hidden entries keep their place"
    );
    drop(panel);

    let mut panel = start_with_storage(windowed_root::<TrayPanelPreview>(), storage, Clock::system());
    panel.wait_for(header)?;
    panel.wait_for("id:brightness")?;
    assert_eq!(panel.screen().accessibility_state(header)?.expanded, Some(false));
    assert_eq!(panel.screen().count("id:pixel_shift")?, 0, "reopened collapsed");
    assert_eq!(backend.write_count(), 0);
    Ok(())
}

/// Preferences lives in the sidebar's bottom bar (a named gear, selected while shown) and is no
/// longer an entry of the list; the gallery's grid sits next to it in debug builds.
#[test]
fn phase1_preferences_opens_from_the_gear() -> Result<(), String> {
    let (_guard, _) = acquire_backend();
    let storage = MemoryStorage::new([("prefs_v1".to_owned(), r#"{"language":"en"}"#.to_owned())]);
    let mut app = start_with_storage(windowed_root::<MainPreview>(), storage, Clock::system());
    app.wait_for("id:nav-dashboard")?;
    assert_eq!(app.screen().count("role:tab[Preferences]")?, 0, "Preferences is not a list entry");
    assert_eq!(app.screen().count("role:tab[Components]")?, 0, "the gallery is not a list entry");
    assert!(!app.screen().accessibility_state("id:nav-preferences")?.selected);
    app.press("role:button[Preferences]")?;
    app.wait_for("id:keep-running")?;
    assert!(app.screen().accessibility_state("id:nav-preferences")?.selected, "the gear shows its page is open");
    app.press("id:nav-gallery")?;
    app.wait_for("text:IconButton")?;
    assert!(!app.screen().accessibility_state("id:nav-preferences")?.selected);
    assert!(app.screen().accessibility_state("id:nav-gallery")?.selected);
    // The gallery's commands sit in the title bar's trailing slot.
    app.wait_for("text:Back up profiles…")?;
    Ok(())
}

#[cfg(any(target_os = "macos", target_os = "windows"))]
fn start_preferences_updates(storage: Arc<MemoryStorage>, clock: Clock) -> Result<Headless, String> {
    let mut app = start_with_storage(windowed_root::<MainPreview>(), storage, clock);
    app.press("role:button[Preferences]")?;
    app.wait_for("id:update-version")?;
    Ok(app)
}

#[cfg(any(target_os = "macos", target_os = "windows"))]
fn stored_prefs(storage: &MemoryStorage) -> serde_json::Value {
    serde_json::from_str(&storage.entries()["prefs_v1"]).unwrap()
}

#[cfg(any(target_os = "macos", target_os = "windows"))]
#[test]
fn preferences_shows_updates_not_checked_yet() -> Result<(), String> {
    let (_guard, backend) = acquire_backend();
    let mut app = start_preferences_updates(en_storage(None), Clock::system())?;
    app.wait_for("text:Updates")?;
    app.wait_for("id:update-version >> text:Not checked yet")?;
    app.wait_for("id:update-check-now >> text:Check Now")?;
    app.wait_for("id:update-frequency")?;
    app.wait_for("id:update-channel")?;
    assert!(app.screen().accessibility_state("id:update-frequency >> role:tab[Daily]")?.selected, "Daily by default");
    let build_dev = moncontrol_app::updates::CHANNEL.is_some();
    assert_eq!(
        app.screen().accessibility_state("id:update-channel >> role:tab[Development]")?.selected,
        build_dev,
        "the build's channel"
    );
    assert_eq!(backend.write_count(), 0);
    Ok(())
}

#[cfg(any(target_os = "macos", target_os = "windows"))]
#[test]
fn update_frequency_and_channel_persist_in_prefs() -> Result<(), String> {
    let (_guard, backend) = acquire_backend();
    let storage = en_storage(None);
    let mut app = start_preferences_updates(storage.clone(), Clock::system())?;
    app.press("id:update-frequency >> role:tab[Weekly]")?;
    app.press("id:update-channel >> role:tab[Development]")?;
    app.idle(Duration::from_millis(100))?;
    let prefs = stored_prefs(&storage);
    assert_eq!(prefs["update_frequency"], "weekly");
    assert_eq!(prefs["update_channel"], "dev");
    assert!(prefs["update_last_checked_ms"].is_null(), "a choice starts no check");
    assert!(app.screen().accessibility_state("id:update-frequency >> role:tab[Weekly]")?.selected);
    assert!(app.screen().accessibility_state("id:update-channel >> role:tab[Development]")?.selected);
    app.press("id:update-channel >> role:tab[Stable]")?;
    app.idle(Duration::from_millis(100))?;
    assert_eq!(stored_prefs(&storage)["update_channel"], "stable");
    assert_eq!(backend.write_count(), 0);
    Ok(())
}

#[cfg(any(target_os = "macos", target_os = "windows"))]
#[test]
fn check_now_records_the_check_time_on_the_stores_clock() -> Result<(), String> {
    let (_guard, backend) = acquire_backend();
    let storage = en_storage(None);
    let clock = Clock::manual(SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000));
    let mut app = start_preferences_updates(storage.clone(), clock)?;
    app.wait_for("id:update-version >> text:Not checked yet")?;
    app.press("id:update-check-now")?;
    app.wait_for("id:update-version >> text:Last checked just now")?;
    app.idle(Duration::from_millis(200))?;
    assert_eq!(stored_prefs(&storage)["update_last_checked_ms"], 1_700_000_000_000u64);
    assert!(app.screen().dialogs().is_empty(), "no updater config headless: nothing to show");
    // The line follows the store's minute tick.
    app.fast_forward(Duration::from_secs(120))?;
    app.wait_for("id:update-version >> text:Last checked 2 min ago")?;
    assert_eq!(backend.write_count(), 0);
    Ok(())
}

fn start_preferences_with_cli(status: CliInstallStatus) -> Result<(Headless, Arc<FakeInstaller>), String> {
    let installer = Arc::new(FakeInstaller::new(status));
    set_installer(installer.clone());
    let storage = MemoryStorage::new([("prefs_v1".to_owned(), r#"{"language":"en"}"#.to_owned())]);
    let mut app = start_with_storage(windowed_root::<MainPreview>(), storage, Clock::system());
    app.press("role:button[Preferences]")?;
    app.wait_for("id:cli-tool-card")?;
    Ok((app, installer))
}

fn stale_cli() -> CliInstallStatus {
    CliInstallStatus::UpdateAvailable {
        source: PathBuf::from("/fake/app/moncontrol"),
        target: PathBuf::from("/fake/bin/moncontrol"),
        on_path: true,
    }
}

#[test]
fn a_stale_cli_copy_shows_update() -> Result<(), String> {
    let (_guard, _) = acquire_backend();
    let (mut app, installer) = start_preferences_with_cli(stale_cli())?;
    app.wait_for("id:cli-update >> text:Update")?;
    app.wait_for("text:The moncontrol command at /fake/bin/moncontrol is out of date and won't work with this version of MonControl.")?;
    app.wait_for("id:cli-uninstall")?;
    assert_eq!(installer.installs.load(Ordering::SeqCst), 0);
    Ok(())
}

#[test]
fn uninstall_removes_the_stale_cli_copy() -> Result<(), String> {
    let (_guard, _) = acquire_backend();
    let (mut app, installer) = start_preferences_with_cli(stale_cli())?;
    app.press("id:cli-uninstall")?;
    app.wait_for("id:cli-install")?;
    assert_eq!(installer.uninstalls.load(Ordering::SeqCst), 1);
    assert_eq!(installer.installs.load(Ordering::SeqCst), 0);
    app.wait_for("text:Uninstalled moncontrol CLI")?;
    Ok(())
}

#[test]
fn update_replaces_the_stale_cli_copy() -> Result<(), String> {
    let (_guard, _) = acquire_backend();
    let (mut app, installer) = start_preferences_with_cli(stale_cli())?;
    app.press("id:cli-update")?;
    app.wait_for("id:cli-uninstall")?;
    assert_eq!(installer.installs.load(Ordering::SeqCst), 1);
    assert_eq!(app.screen().count("id:cli-update")?, 0);
    app.wait_for("text:Updated the moncontrol command at /fake/bin/moncontrol")?;
    Ok(())
}

/// A toast hugs its text: a short one is narrower than the cap, a long one stops at it, and it
/// is centered in the content pane, never over the sidebar.
#[test]
fn phase1_toast_hugs_its_content_up_to_the_max_width() -> Result<(), String> {
    let (_guard, _) = acquire_backend();
    let storage = MemoryStorage::new([("prefs_v1".to_owned(), r#"{"language":"en"}"#.to_owned())]);
    let mut app = start_with_storage(windowed_root::<MainPreview>(), storage, Clock::system());
    app.press("id:nav-gallery")?;
    app.wait_for("text:IconButton")?;
    let max = moncontrol_app::ui::tokens::TOAST_MAX_W;
    // The main window's host (the gallery's embedded tray panel has its own, which shows it too).
    let toast = "id:main-toasts >> id:toast";
    app.press("role:button[Info]")?;
    app.wait_for(toast)?;
    app.idle(Duration::from_millis(100))?;
    let short = app.screen().layout(toast)?.ok_or("no toast")?.bounds.size.width.0;
    assert!(short < max, "a short toast hugs its text: {short}");
    app.wait_for_gone(toast, Duration::from_secs(8))?;
    app.press("role:button[Long]")?;
    app.wait_for(toast)?;
    app.idle(Duration::from_millis(100))?;
    let bounds = app.screen().layout(toast)?.ok_or("no toast")?.bounds;
    let long = bounds.size.width.0;
    assert!(long <= max + 0.5, "a long toast stops at the cap: {long}");
    assert!(long > short, "{long} vs {short}");
    // Centered in the content pane, clear of the sidebar.
    let sidebar = moncontrol_app::ui::tokens::SIDEBAR_W;
    let pane_center = sidebar + (1100.0 - sidebar) / 2.0;
    assert!(bounds.origin.x.0 >= sidebar, "{bounds:?}");
    assert!((bounds.origin.x.0 + long / 2.0 - pane_center).abs() < 1.0, "{bounds:?}");
    Ok(())
}

/// The tab strip reports each press once and leaves the selection to its owner. Arrow keys,
/// Home and End do nothing (a press is a confirmed monitor write). Roles: a named tab list of tabs with selected / disabled states and the
/// hint as the description. Labels are the app's mode names.
#[test]
fn phase1_tab_strip_selection_follows_its_owner() -> Result<(), String> {
    let (_guard, _) = acquire_backend();
    let storage = MemoryStorage::new([("prefs_v1".to_owned(), r#"{"language":"en"}"#.to_owned())]);
    let mut app = start_with_storage(windowed_root::<MainPreview>(), storage, Clock::system());
    app.press("id:nav-gallery")?;
    app.wait_for("id:tab-fps")?;
    app.wait_for("id:tab-eco >> text:Eco")?;
    assert_eq!(app.screen().count("role:tablist[Picture modes]")?, 1);
    assert_eq!(
        app.screen().accessibility(Some("id:tab-rts"))?.and_then(|n| n.role),
        Some(nsh_core::AccessibilityRole::Tab)
    );
    let selected =
        |app: &Headless, id: &str| app.screen().accessibility_state(&format!("id:tab-{id}")).map(|a| a.selected);
    assert!(selected(&app, "fps")?);

    // One press, one call; the selection follows the owner's value.
    app.press("id:tab-rts")?;
    app.wait_for("text:Selected: RTS · presses: 1")?;
    assert!(selected(&app, "rts")? && !selected(&app, "fps")?);

    // Arrows, Home and End call nothing and move nothing.
    for key in ["right", "left", "home", "end", "down", "up"] {
        app.press_key(key)?;
    }
    app.idle(Duration::from_millis(200))?;
    assert!(app.shows("Selected: RTS · presses: 1"), "arrow keys must not press: {}", shot(&app));

    // A second press: a second call.
    app.press("id:tab-rpg")?;
    app.wait_for("text:Selected: RPG · presses: 2")?;

    assert!(app.screen().accessibility_state("id:tab-srgb")?.disabled);
    assert_eq!(
        app.screen().accessibility_description("id:tab-srgb")?.as_deref(),
        Some("Not saved yet. Select this mode once on the monitor.")
    );
    let _ = app.press("id:tab-srgb");
    app.idle(Duration::from_millis(100))?;
    assert!(app.shows("Selected: RPG · presses: 2"), "a disabled tab presses nothing: {}", shot(&app));
    Ok(())
}

// ---- UI round 2, Phase 2: pages (OLED Care, Overview, AI Navigator's crosshair, the
// ---- Modes page's tabs and per-mode hiding). Kept together.

/// OLED Care is a page of the Monitor group, between PIP/PBP and General as on the OSD, and a
/// stored `oled_care` page opens it.
#[test]
fn oled_care_has_its_own_page_and_the_stored_page_opens_it() -> Result<(), String> {
    let (_guard, _) = acquire_backend();
    let storage = MemoryStorage::new([("prefs_v1".to_owned(), r#"{"language":"en","page":"oled_care"}"#.to_owned())]);
    let mut app = start_with_storage(windowed_root::<MainPreview>(), storage, Clock::system());
    app.wait_for("id:pixel_shift")?;
    assert!(app.screen().accessibility_state("id:nav-oled_care")?.selected);
    let top = |app: &Headless, sel: &str| {
        app.screen().layout(sel).unwrap().unwrap_or_else(|| panic!("no {sel}")).bounds.origin.y.0
    };
    assert!(
        top(&app, "id:nav-pip") < top(&app, "id:nav-oled_care")
            && top(&app, "id:nav-oled_care") < top(&app, "id:nav-general")
    );
    for id in [
        "clean-screen",
        "protect_notice",
        "panel-protect-reminders",
        "static_screen_detection",
        "static_screen_level",
        "multi_logo_detection",
        "multi_logo_level",
        "v_split_detection",
        "auto_dim",
        "auto_dim_level",
    ] {
        app.wait_for(&format!("id:{id}")).map_err(|e| format!("{id}: {e}"))?;
    }
    assert_eq!(app.screen().count("id:protect_notice")?, 1);
    assert!(app.shows("Reducing effect depends on Brightness or DisplayHDR."), "OSD notice footers stay");
    // At the smallest window the whole list still fits above the bottom bar.
    app.set_viewport(Size::new(px(760.0), px(520.0)))?;
    app.idle(Duration::from_millis(100))?;
    let general = app.screen().layout("id:nav-general")?.ok_or("no General")?.bounds;
    assert!(general.origin.y.0 + general.size.height.0 <= top(&app, "id:nav-preferences"), "{general:?}");
    Ok(())
}

fn overview_list(storage: &MemoryStorage) -> Vec<String> {
    serde_json::from_str::<moncontrol_app::prefs::Prefs>(&storage.entries()["prefs_v1"]).unwrap().overview_controls
}

/// Overview: the panel's care above the monitor's state above the quick controls; each fact opens
/// the page it comes from, and looking writes nothing.
#[test]
fn overview_leads_with_care_and_each_fact_opens_its_page() -> Result<(), String> {
    let (_guard, backend) = acquire_backend();
    let mut app = start_with_storage(windowed_root::<MainPreview>(), en_storage(None), Clock::system());
    app.wait_for("id:overview-since_clean >> role:button[Clean screen]")?;
    app.wait_for("id:overview-oled_care >> text:3 off")?;
    app.wait_for("id:overview-hdr >> text:Off")?;
    app.wait_for("id:overview-input_source >> text:DP")?;
    app.wait_for("role:button[Picture mode, User]")?;
    // Brightness is a control here, so it isn't repeated as a fact.
    app.wait_for("id:overview-quick >> id:brightness >> role:adjustable")?;
    assert_eq!(app.screen().count("id:overview-brightness")?, 0);
    let y = |app: &Headless, id: &str| center(app, &format!("id:{id}")).map(|c| c.1);
    let order =
        ["overview-since_clean", "overview-oled_care", "overview-hdr", "overview-quick"].map(|id| y(&app, id).unwrap());
    assert!(order.is_sorted(), "{order:?}");
    for (fact, page) in [
        ("mode", "modes"),
        ("hdr", "gaming"),
        ("adaptive_sync", "gaming"),
        ("input_source", "input"),
        ("oled_care", "oled_care"),
        ("pixel_shift", "oled_care"),
    ] {
        app.press(&format!("id:overview-{fact} >> role:button"))?;
        app.wait_until(page, Duration::from_secs(3), |s| {
            s.accessibility_state(&format!("id:nav-{page}")).is_ok_and(|a| a.selected)
        })?;
        app.press("id:nav-dashboard")?;
        app.wait_for("id:overview-mode")?;
    }
    assert_eq!(backend.write_count(), 0);

    // A protection turned off on its page counts here.
    app.press("id:nav-oled_care")?;
    app.press("label:Static Screen Detection")?;
    app.wait_for_gone("id:static_screen_level", Duration::from_secs(3))?;
    app.press("id:nav-dashboard")?;
    app.wait_for("id:overview-oled_care >> text:4 off")?;
    Ok(())
}

/// The facts keep one line each, unclipped, down to the smallest window.
#[test]
fn overview_facts_stay_on_one_line() -> Result<(), String> {
    let (_guard, _) = acquire_backend();
    let mut app = start_with_storage(windowed_root::<MainPreview>(), en_storage(None), Clock::system());
    app.wait_for("id:overview-total_use")?;
    let origin =
        |app: &Headless, id: &str| app.screen().layout(&format!("id:overview-{id}")).unwrap().unwrap().bounds.origin;
    for width in [1600.0, 960.0, 760.0] {
        app.set_viewport(Size::new(px(width), px(520.0)))?;
        app.idle(Duration::from_millis(100))?;
        for row in [
            ["oled_care", "pixel_shift", "protect_notice", "total_use"],
            ["hdr", "input_source", "adaptive_sync", "mode"],
        ] {
            let at = row.map(|id| origin(&app, id));
            assert!(at.iter().all(|o| o.y == at[0].y), "{width}: {row:?} {at:?}");
        }
        assert_eq!(clipped_texts(&app), Vec::<String>::new(), "{width}");
    }
    Ok(())
}

/// Overview's quick controls are its own list: picked in a dialog, usable at once, kept over a
/// restart, and apart from the tray's.
#[test]
fn overview_quick_controls_are_picked_by_the_user() -> Result<(), String> {
    let (_guard, backend) = acquire_backend();
    let storage = MemoryStorage::new([(
        "prefs_v1".to_owned(),
        r#"{"language":"en","quick_controls":["gamma"],"overview_controls":["brightness","other_model_setting"]}"#
            .to_owned(),
    )]);
    let mut app = start_with_storage(windowed_root::<MainPreview>(), storage.clone(), Clock::system());
    app.press("id:overview-quick >> role:button[Edit…]")?;
    app.wait_for("id:overview-available >> role:button[Add Low Blue Light]")?;
    assert_eq!(app.screen().count("role:button[Add Group]")?, 0, "no layout entries on Overview");
    app.press("id:overview-available >> role:button[Add Low Blue Light]")?;
    app.press("id:overview-available >> role:button[Add Picture mode]")?;
    app.press("id:overview-chosen >> role:button[Remove Brightness]")?;
    app.press("role:button[Done]")?;
    app.wait_for_gone("id:overview-chosen", Duration::from_secs(3))?;
    assert_eq!(
        overview_list(&storage),
        ["other_model_setting", "low_blue_light", "mode"],
        "another model's entry keeps its place"
    );
    assert_eq!(quick_list(&storage), ["gamma"], "the tray's list is its own");
    assert_eq!(backend.write_count(), 0, "picking writes nothing");
    assert_eq!(app.screen().count("id:overview-quick >> id:brightness")?, 0);
    app.wait_for("id:overview-quick >> id:quick-mode")?;
    app.press("id:overview-quick >> label:Low Blue Light")?;
    wait_device(&mut app, "the write", || backend.write_count() == 1)?;
    drop(app);

    let mut app = start_with_storage(windowed_root::<MainPreview>(), storage.clone(), Clock::system());
    app.wait_for("id:overview-quick >> id:low_blue_light")?;
    // From the keyboard: Escape closes the dialog.
    app.press("id:overview-quick >> role:button[Edit…]")?;
    app.press("role:button[Restore default]")?;
    app.wait_for("id:overview-chosen >> role:button[Remove Brightness]")?;
    assert_eq!(overview_list(&storage), ["brightness"]);
    app.press("id:overview-chosen >> role:button[Remove Brightness]")?;
    app.press_key("escape")?;
    app.wait_for_gone("id:overview-chosen", Duration::from_secs(3))?;
    app.wait_for("text:/No quick controls/")?;
    Ok(())
}

/// The list's dialog fits the smallest window with its commands in reach.
#[test]
fn overview_dialog_fits_the_smallest_window() -> Result<(), String> {
    let (_guard, _) = acquire_backend();
    let mut app = start_with_storage(windowed_root::<MainPreview>(), en_storage(None), Clock::system());
    app.set_viewport(Size::new(px(760.0), px(520.0)))?;
    app.press("id:overview-quick >> role:button[Edit…]")?;
    app.wait_for("id:overview-available")?;
    app.idle(Duration::from_millis(500))?;
    let done = app.screen().layout("role:button[Done]")?.ok_or("no Done")?.bounds;
    let list = app.screen().layout("id:overview-available")?.ok_or("no list")?.bounds;
    assert!(done.origin.y.0 + done.size.height.0 <= 520.0, "{done:?}");
    assert!(list.origin.y.0 + list.size.height.0 <= done.origin.y.0 && list.size.height.0 > 150.0, "{list:?} {done:?}");
    Ok(())
}

/// With HDR on the quick Brightness is HDR Brightness, which is what the monitor takes then; while
/// its reports disagree the HDR state is unknown, not guessed.
#[test]
fn overview_follows_hdr() -> Result<(), String> {
    let (_guard, backend) = acquire_backend();
    backend.set_hdr(true);
    let mut app = start_with_storage(windowed_root::<MainPreview>(), en_storage(None), Clock::system());
    app.wait_for("id:overview-hdr >> text:—")?;
    drop(app);
    backend.set_hdr_reports(true);
    let mut app = start_with_storage(windowed_root::<MainPreview>(), en_storage(None), Clock::system());
    app.wait_for("id:overview-hdr >> text:On")?;
    app.wait_for("id:overview-quick >> id:hdr_brightness")?;
    assert_eq!(app.screen().count("id:overview-quick >> id:brightness")?, 0);
    Ok(())
}

/// Without a monitor Overview says so once, with Retry, and shows no empty cards.
#[test]
fn overview_without_a_monitor_offers_retry() -> Result<(), String> {
    let (_guard, backend) = acquire_backend();
    *backend.read_error.lock().unwrap() = Some(DeviceError::NotFound);
    let mut app = start_with_storage(windowed_root::<MainPreview>(), en_storage(None), Clock::system());
    app.wait_for("text:No supported monitor found")?;
    app.wait_for("role:button[Retry]")?;
    assert!(!app.shows("Total use") && !app.shows("Since last cleaning"), "{}", shot(&app));
    Ok(())
}

/// AI Crosshair is a switch disclosure: its settings show only while it is on; its color is
/// Adaptive / Custom, with a color field for Custom (not three sliders).
#[test]
fn phase2_crosshair_disclosure_and_custom_color_field() -> Result<(), String> {
    let (_guard, _) = acquire_backend();
    let storage = MemoryStorage::new([("prefs_v1".to_owned(), r#"{"language":"en"}"#.to_owned())]);
    let mut app = start_with_storage(windowed_root::<MainPreview>(), storage, Clock::system());
    app.press("id:nav-ai")?;
    app.wait_for("id:crosshair")?;
    assert_eq!(app.screen().count("id:crosshair_icon")?, 0, "the crosshair is off: its settings are hidden");
    app.press("label:AI Crosshair")?;
    app.wait_for("id:crosshair_icon")?;
    app.wait_for("id:crosshair_color_mode")?;
    app.wait_for("id:crosshair_size")?;
    assert_eq!(app.screen().count("id:crosshair_r")?, 0, "no channel sliders");
    if app.screen().count("id:custom-color")? == 0 {
        app.press("id:crosshair_color_mode >> text:Custom")?;
    }
    app.wait_for("id:custom-color >> label:/^Custom color, #/")?;
    // The light sensor's note, as the plan words it.
    app.wait_for("id:ai_light_sensor >> text:Turning on disables Contrast, Color Temperature and Low Blue Light in every mode, and the sRGB, Adobe RGB and Display-P3 modes.")?;
    Ok(())
}

/// The Modes page: the 11 modes as tabs, the monitor's selected; a mode without a saved copy is
/// disabled with a dot and its reason; FPS hides Saturation; sRGB hides Contrast, Low Blue Light,
/// Saturation and six-axis color; six-axis starts collapsed. No "Picture mode" heading, no mode
/// rows, no source labels.
#[test]
fn phase2_modes_tabs_and_per_mode_hiding() -> Result<(), String> {
    let (_guard, backend) = acquire_backend();
    let storage = MemoryStorage::new([("prefs_v1".to_owned(), r#"{"language":"en"}"#.to_owned())]);
    let mut app = start_with_storage(windowed_root::<MainPreview>(), storage, Clock::system());
    app.press("id:nav-modes")?;
    wait_selected(&mut app, "user")?;
    assert_eq!(app.screen().count("id:mode-strip >> role:tab")?, 11, "{}", shot(&app));
    assert!(!app.shows("Picture mode") && !app.shows("Read from monitor") && !app.shows("Imported"), "{}", shot(&app));
    // RTS has no saved copy yet: disabled, with the reason.
    assert!(app.screen().accessibility_state("id:tab-rts")?.disabled);
    wait_hint(
        &mut app,
        "rts",
        "Select this mode once on the monitor, or import or restore a backup. MonControl then saves it automatically.",
    )?;
    wait_hint(&mut app, "user", "Synced")?;
    // User shows every picture setting; six-axis is collapsed.
    for id in ["contrast", "low_blue_light", "saturation"] {
        app.wait_for(&format!("id:{id}"))?;
    }
    app.wait_for("role:button[Six-axis color]")?;
    assert_eq!(app.screen().accessibility_state("role:button[Six-axis color]")?.expanded, Some(false));
    assert_eq!(app.screen().count("id:six_axis_r")?, 0);
    drop(app);

    // FPS (mode 3: ASCII "3" at offset 71): Saturation leaves; the rest stays.
    backend.set_raw_value_byte(71, 0x30 + 3);
    let storage = MemoryStorage::new([("prefs_v1".to_owned(), r#"{"language":"en","page":"modes"}"#.to_owned())]);
    let mut app = start_with_storage(windowed_root::<MainPreview>(), storage, Clock::system());
    wait_selected(&mut app, "fps")?;
    app.wait_for("id:contrast")?;
    assert_eq!(app.screen().count("id:saturation")?, 0, "FPS hides Saturation: {}", shot(&app));
    app.wait_for("id:six-axis")?;
    drop(app);

    // sRGB (`srgb`, mode 8: ASCII "8"): Contrast, Low Blue Light, Saturation and six-axis leave.
    backend.set_raw_value_byte(71, 0x30 + 8);
    let storage = MemoryStorage::new([("prefs_v1".to_owned(), r#"{"language":"en","page":"modes"}"#.to_owned())]);
    let mut app = start_with_storage(windowed_root::<MainPreview>(), storage, Clock::system());
    wait_selected(&mut app, "srgb")?;
    app.wait_for("id:brightness")?;
    for id in ["contrast", "low_blue_light", "saturation", "six-axis"] {
        assert_eq!(app.screen().count(&format!("id:{id}"))?, 0, "sRGB hides {id}: {}", shot(&app));
    }
    app.wait_for("id:color_temperature")?;
    backend.set_raw_value_byte(71, 0x30 + 1);
    Ok(())
}

/// Pressing a mode tab asks the monitor's own confirmation (the switch's), and only after it
/// does the selection move; arrows never switch.
#[test]
fn phase2_mode_tab_press_switches_after_the_confirmation() -> Result<(), String> {
    let (_guard, backend) = acquire_backend();
    let storage = MemoryStorage::new([("prefs_v1".to_owned(), r#"{"language":"en"}"#.to_owned())]);
    let mut app = start_with_storage(windowed_root::<MainPreview>(), storage, Clock::system());
    app.press("id:nav-modes")?;
    wait_selected(&mut app, "user")?;
    // Give RTS a saved copy by importing the GI export (User's copy is offered: cancel it).
    let export = fixtures::export_file();
    app.on_open_dialog(vec![export.0.clone()])?;
    profile_menu(&mut app, "Import Gaming Intelligence profiles…")?;
    app.wait_for("text:Choose modes to import")?;
    app.on_dialog(|_| DialogAnswer::Press("Cancel".to_owned()));
    app.press("role:button[Apply]")?;
    wait_hint(&mut app, "rts", "Saved")?;
    let before = backend.write_count();
    let dialogs = app.screen().dialogs().len();

    for key in ["right", "left", "home", "end"] {
        app.press_key(key)?;
    }
    app.idle(Duration::from_millis(200))?;
    assert_eq!(app.screen().dialogs().len(), dialogs, "arrow keys ask nothing");

    app.on_dialog(|_| DialogAnswer::Press("Apply".to_owned()));
    app.press("id:tab-rts")?;
    app.wait_until("the switch asked", Duration::from_secs(3), |s| s.dialogs().len() == dialogs + 1)?;
    wait_selected(&mut app, "rts")?;
    assert_eq!(backend.write_count(), before + 1, "one confirmed switch");
    backend.set_raw_value_byte(71, 0x30 + 1);
    Ok(())
}

/// Modes page with RTS saved (User's own copy not offered), on User, ready to press `id:tab-rts`.
fn modes_with_rts_saved() -> Result<Headless, String> {
    let storage = MemoryStorage::new([("prefs_v1".to_owned(), r#"{"language":"en"}"#.to_owned())]);
    let mut app = start_with_storage(windowed_root::<MainPreview>(), storage, Clock::system());
    app.press("id:nav-modes")?;
    wait_selected(&mut app, "user")?;
    let export = fixtures::export_file();
    app.on_open_dialog(vec![export.0.clone()])?;
    profile_menu(&mut app, "Import Gaming Intelligence profiles…")?;
    app.wait_for("text:Choose modes to import")?;
    app.on_dialog(|_| DialogAnswer::Press("Cancel".to_owned()));
    app.press("role:button[Apply]")?;
    wait_hint(&mut app, "rts", "Saved")?;
    app.on_dialog(|_| DialogAnswer::Press("Apply".to_owned()));
    Ok(app)
}

const SWITCH_TIMEOUT_TOAST: &str = "text:Couldn't switch to RTS. The monitor did not respond";

#[test]
fn a_switch_that_times_out_before_sending_says_so_after_recovery() -> Result<(), String> {
    let (_guard, backend) = acquire_backend();
    let mut app = modes_with_rts_saved()?;
    let before = backend.write_count();
    *backend.switch_error_once.lock().unwrap() = Some(DeviceError::Timeout);
    app.press("id:tab-rts")?;
    app.wait_until("the switch is reported as failed", Duration::from_secs(4), |s| {
        s.count(SWITCH_TIMEOUT_TOAST).unwrap_or(0) > 0
    })?;
    wait_selected(&mut app, "user")?;
    assert!(!app.shows(COMMUNICATING), "{}", shot(&app));
    assert_eq!(backend.write_count(), before);
    backend.set_raw_value_byte(71, 0x30 + 1);
    Ok(())
}

#[test]
fn a_switch_whose_read_back_times_out_but_reached_the_mode_is_a_success() -> Result<(), String> {
    let (_guard, backend) = acquire_backend();
    let mut app = modes_with_rts_saved()?;
    let before = backend.write_count();
    backend.switch_timeout_after_apply_once.store(true, Ordering::SeqCst);
    app.press("id:tab-rts")?;
    wait_selected(&mut app, "rts")?;
    app.idle(Duration::from_millis(1500))?;
    assert_eq!(app.screen().count(SWITCH_TIMEOUT_TOAST)?, 0, "{}", shot(&app));
    assert!(!app.shows("Couldn't switch"), "{}", shot(&app));
    assert_eq!(backend.write_count(), before + 1);
    backend.set_raw_value_byte(71, 0x30 + 1);
    Ok(())
}

// ---- UI round 2, Phase 3: write feedback (optimistic value, row error, busy rule, no layout shift).

const COMMUNICATING: &str = "Talking to the monitor…";

fn general_page() -> Result<Headless, String> {
    let mut app = start_with_storage(windowed_root::<MainPreview>(), en_storage(None), Clock::system());
    app.press("id:nav-general")?;
    app.wait_for("id:power_led >> role:switch")?;
    app.wait_for("id:hdmi_cec >> role:switch")?;
    Ok(app)
}

fn switch_checked(app: &Headless, row: &str) -> Option<nsh_core::Checked> {
    app.screen().accessibility_state(&format!("id:{row} >> role:switch")).ok().and_then(|a| a.checked)
}

fn checked_of(on: bool) -> Option<nsh_core::Checked> {
    Some(if on { nsh_core::Checked::True } else { nsh_core::Checked::False })
}

/// The monitor's own value of setting `id`.
fn device_value(backend: &FakeBackend, id: &str) -> i32 {
    let r = backend.snapshot();
    MODEL.snapshot(&r.values, &r.status).unwrap().settings.iter().find(|v| v.id == id).unwrap().value
}

#[test]
fn phase3_a_switch_shows_the_asked_value_while_its_write_is_in_flight() -> Result<(), String> {
    let (_guard, backend) = acquire_backend();
    let mut app = general_page()?;
    let old = device_value(&backend, "power_led");
    let want_on = old == 0;
    assert_eq!(switch_checked(&app, "power_led"), checked_of(!want_on));

    let gate = Arc::new(Gate::new());
    *backend.set_gate.lock().unwrap() = Some(gate.clone());
    app.press("id:power_led >> role:switch")?;
    assert!(gate.wait_until_entered(Duration::from_secs(3)), "the write is under way");
    app.wait_until("the switch shows the asked value", Duration::from_secs(3), |sc| {
        sc.accessibility_state("id:power_led >> role:switch").ok().and_then(|a| a.checked) == checked_of(want_on)
    })?;
    assert_eq!(device_value(&backend, "power_led"), old, "the device value is still the old one");

    gate.release();
    app.wait_until("the read-back", Duration::from_secs(3), |_| {
        device_value(&backend, "power_led") == i32::from(want_on)
    })?;
    app.idle(Duration::from_millis(300))?;
    assert_eq!(switch_checked(&app, "power_led"), checked_of(want_on));
    assert_eq!(app.screen().count("id:power_led >> role:progressbar")?, 0);
    Ok(())
}

#[test]
fn phase3_a_failed_write_returns_the_value_and_says_so_on_the_row_only() -> Result<(), String> {
    let (_guard, backend) = acquire_backend();
    let mut app = general_page()?;
    let old = device_value(&backend, "power_led");
    *backend.set_error_once.lock().unwrap() = Some(DeviceError::Hid("boom".into()));
    app.press("id:power_led >> role:switch")?;
    app.wait_for("id:power_led >> text:Couldn't change this. boom")?;
    assert_eq!(
        app.screen().count("id:hdmi_cec >> text:Couldn't change this. boom")?,
        0,
        "the error belongs to its row"
    );
    app.idle(Duration::from_millis(300))?;
    assert_eq!(device_value(&backend, "power_led"), old);
    assert_eq!(switch_checked(&app, "power_led"), checked_of(old == 1), "the control returned to the device value");
    assert_eq!(app.screen().count("id:power_led >> role:progressbar")?, 0);
    // The main window does not repeat the row's error as a toast (the tray panel would show it).
    assert_eq!(app.screen().count("id:main-toasts >> id:toast")?, 0, "no duplicate toast: {}", shot(&app));

    // The next write of the row clears the error.
    app.press("id:power_led >> role:switch")?;
    app.wait_until("the write went through", Duration::from_secs(3), |_| device_value(&backend, "power_led") != old)?;
    app.wait_for_gone("id:power_led >> text:Couldn't change this. boom", Duration::from_secs(3))?;
    Ok(())
}

#[test]
fn phase3_the_busy_toast_is_only_for_a_second_action_during_a_write() -> Result<(), String> {
    let (_guard, backend) = acquire_backend();
    let mut app = general_page()?;
    let cec = device_value(&backend, "hdmi_cec");
    let before = backend.write_count();
    let gate = Arc::new(Gate::new());
    *backend.set_gate.lock().unwrap() = Some(gate.clone());
    app.press("id:power_led >> role:switch")?;
    assert!(gate.wait_until_entered(Duration::from_secs(3)), "the write is under way");
    app.press("id:hdmi_cec >> role:switch")?;
    app.wait_for("id:main-toasts >> id:toast")?;
    assert!(app.shows(COMMUNICATING), "{}", shot(&app));
    assert_eq!(switch_checked(&app, "hdmi_cec"), checked_of(cec == 1), "the dropped request shows no asked value");
    gate.release();
    app.wait_until("the first write", Duration::from_secs(3), |_| backend.write_count() == before + 1)?;
    app.idle(Duration::from_millis(300))?;
    assert_eq!(backend.write_count(), before + 1, "the second action was never sent");
    assert_eq!(device_value(&backend, "hdmi_cec"), cec);
    assert_eq!(switch_checked(&app, "hdmi_cec"), checked_of(cec == 1));
    Ok(())
}

#[test]
fn phase3_a_write_requested_during_a_read_waits_silently_and_is_then_sent() -> Result<(), String> {
    let (_guard, backend) = acquire_backend();
    let mut app = general_page()?;
    let old = device_value(&backend, "power_led");
    let want_on = old == 0;
    let before = backend.write_count();

    // A background re-read (the daemon reported a change) is in flight.
    let gate = Arc::new(Gate::new());
    *backend.read_gate.lock().unwrap() = Some(gate.clone());
    backend.push_event(DaemonEvent::DeviceUpdated(backend.daemon_read()));
    assert!(gate.wait_until_entered(Duration::from_secs(3)), "a read is in flight");
    app.press("id:power_led >> role:switch")?;
    app.idle(Duration::from_millis(400))?;
    assert!(!app.shows(COMMUNICATING), "{}", shot(&app));
    assert_eq!(switch_checked(&app, "power_led"), checked_of(want_on), "the asked value shows while it waits");
    assert_eq!(app.screen().count("id:power_led >> role:progressbar")?, 1, "and the spinner");
    assert_eq!(backend.write_count(), before, "nothing is sent during the read");

    *backend.read_gate.lock().unwrap() = None;
    gate.release();
    app.wait_until("the write was sent and verified", Duration::from_secs(5), |_| {
        device_value(&backend, "power_led") == i32::from(want_on)
    })?;
    app.idle(Duration::from_millis(300))?;
    assert_eq!(backend.write_count(), before + 1);
    assert_eq!(switch_checked(&app, "power_led"), checked_of(want_on));
    assert!(!app.shows(COMMUNICATING), "{}", shot(&app));
    Ok(())
}

#[test]
fn phase3_a_write_shifts_no_layout_and_leaves_neighbours_usable() -> Result<(), String> {
    let (_guard, backend) = acquire_backend();
    let mut app = general_page()?;
    let metrics = |app: &Headless| -> Result<(f32, f32, f32), String> {
        let row = app.screen().layout("id:power_led")?.ok_or("no row")?.bounds;
        let control = app.screen().layout("id:power_led >> role:switch")?.ok_or("no switch")?.bounds;
        Ok((row.size.height.0, control.origin.x.0, control.size.width.0))
    };
    let idle = metrics(&app)?;
    let old = device_value(&backend, "power_led");

    let gate = Arc::new(Gate::new());
    *backend.set_gate.lock().unwrap() = Some(gate.clone());
    app.press("id:power_led >> role:switch")?;
    assert!(gate.wait_until_entered(Duration::from_secs(3)), "the write is under way");
    // Past the spinner's 150 ms delay.
    app.idle(Duration::from_millis(500))?;
    assert_eq!(app.screen().count("id:power_led >> role:progressbar")?, 1, "the spinner is mounted");
    let opacity =
        app.screen().view_style("id:power_led >> role:progressbar")?.ok_or("no spinner style")?.effective_opacity;
    assert!(opacity > 0.99, "the spinner has faded in: {opacity}");
    assert_eq!(metrics(&app)?, idle, "no shift while writing");
    assert!(app.screen().enabled("id:hdmi_cec >> role:switch")?, "a neighbour stays usable");
    assert!(app.screen().enabled("id:ultra_low_power >> role:switch")?, "a neighbour stays usable");

    gate.release();
    app.wait_until("the read-back", Duration::from_secs(3), |_| device_value(&backend, "power_led") != old)?;
    app.idle(Duration::from_millis(500))?;
    assert_eq!(app.screen().count("id:power_led >> role:progressbar")?, 0);
    assert_eq!(metrics(&app)?, idle, "no shift after");
    Ok(())
}

const TARGET_CHANGED: &str = "The monitor or its picture mode changed, so that change wasn't sent.";

/// A re-read (the daemon reported a change) held in `gate` while the test acts.
fn hold_a_read(backend: &FakeBackend) -> Result<Arc<Gate>, String> {
    let gate = Arc::new(Gate::new());
    *backend.read_gate.lock().unwrap() = Some(gate.clone());
    backend.push_event(DaemonEvent::DeviceUpdated(backend.daemon_read()));
    if gate.wait_until_entered(Duration::from_secs(3)) { Ok(gate) } else { Err("the read never started".into()) }
}

fn release_read(backend: &FakeBackend, gate: &Gate) {
    *backend.read_gate.lock().unwrap() = None;
    gate.release();
}

#[test]
fn phase3_a_queued_write_is_not_sent_to_another_monitor() -> Result<(), String> {
    let (_guard, backend) = acquire_backend();
    let mut app = general_page()?;
    let old = device_value(&backend, "power_led");
    let (writes, targets) = (backend.write_count(), backend.write_targets().len());

    let gate = hold_a_read(&backend)?;
    app.press("id:power_led >> role:switch")?;
    app.idle(Duration::from_millis(200))?;
    *backend.identity.lock().unwrap() = ("/fake/x24-other".into(), Some("SN999".into()));
    release_read(&backend, &gate);
    app.wait_for("id:main-toasts >> id:toast")?;
    app.idle(Duration::from_millis(400))?;
    assert!(app.shows(TARGET_CHANGED), "{}", shot(&app));
    assert_eq!(backend.write_count(), writes, "nothing was written");
    assert_eq!(backend.write_targets().len(), targets, "nothing was dispatched to either monitor");
    assert_eq!(device_value(&backend, "power_led"), old);
    assert_eq!(switch_checked(&app, "power_led"), checked_of(old == 1), "the switch shows the device value");
    Ok(())
}

#[test]
fn phase3_a_queued_mode_scoped_write_is_not_sent_in_another_mode() -> Result<(), String> {
    let (_guard, backend) = acquire_backend();
    let mut app = start_with_storage(windowed_root::<MainPreview>(), en_storage(None), Clock::system());
    app.press("id:nav-modes")?;
    app.wait_for("id:brightness")?;
    let (writes, targets) = (backend.write_count(), backend.write_targets().len());
    let user = backend.state.lock().unwrap().0[71];
    let rts = 0x30 + 5;
    assert_ne!(user, rts);

    // Brightness (mode-scoped) is asked in User while a read is in flight; the read shows RTS.
    let gate = hold_a_read(&backend)?;
    let thumb = app.screen().press_target("role:adjustable[Brightness]")?.ok_or("no brightness thumb")?;
    app.engine().control().dispatch_event(
        thumb,
        nsh_core::EventKind::AccessibilityAction,
        nsh_core::EventPayload::Map(vec![("actionName", nsh_core::PayloadValue::Str("increment".into()))]),
    );
    app.idle(Duration::from_millis(200))?;
    backend.set_raw_value_byte(71, rts);
    release_read(&backend, &gate);
    app.wait_for("id:main-toasts >> id:toast")?;
    app.idle(Duration::from_millis(400))?;
    assert!(app.shows(TARGET_CHANGED), "{}", shot(&app));
    assert_eq!(backend.write_count(), writes, "brightness was not sent to RTS");
    assert_eq!(backend.write_targets().len(), targets);

    // A setting that is not mode-scoped, queued across the same kind of mode change, is sent.
    app.press("id:nav-general")?;
    app.wait_for("id:power_led >> role:switch")?;
    let old = device_value(&backend, "power_led");
    let gate = hold_a_read(&backend)?;
    app.press("id:power_led >> role:switch")?;
    app.idle(Duration::from_millis(200))?;
    backend.set_raw_value_byte(71, user);
    release_read(&backend, &gate);
    app.wait_until("power_led written", Duration::from_secs(5), |_| device_value(&backend, "power_led") != old)?;
    assert_eq!(backend.write_count(), writes + 1);
    Ok(())
}

#[test]
fn phase3_an_unrelated_device_change_does_not_cost_the_confirmed_send_a_recheck() -> Result<(), String> {
    let (_guard, backend) = acquire_backend();
    let mut app = start_with_storage(windowed_root::<MainPreview>(), en_storage(None), Clock::system());
    app.press("id:nav-gaming")?;
    app.wait_for("id:mprt >> role:switch")?;
    // SLMB has a side effect (Adaptive-Sync turns off), so the write asks first.
    app.answer_dialogs_myself();
    app.press("id:mprt >> role:switch")?;
    app.wait_until("the confirmation opened", Duration::from_secs(3), |s| s.dialogs().len() == 1)?;

    // The device changes behind the app's back (not the reviewed plan); the update is read.
    backend.set_raw_value_byte(72, 0x30 + 42);
    backend.push_event(DaemonEvent::DeviceUpdated(backend.daemon_read()));
    app.idle(Duration::from_millis(300))?;

    let gate = Arc::new(Gate::new());
    *backend.set_gate.lock().unwrap() = Some(gate.clone());
    backend.calls.lock().unwrap().clear();
    let writes = backend.write_count();
    app.answer_dialog(DialogAnswer::Press("Apply".to_owned()))?;
    assert!(gate.wait_until_entered(Duration::from_secs(3)), "the confirmed send is in flight");
    // A refresh is asked for while the confirmed send is in flight.
    backend.push_event(DaemonEvent::DeviceUpdated(backend.daemon_read()));
    app.idle(Duration::from_millis(200))?;
    gate.release();
    app.wait_until("the confirmed write", Duration::from_secs(5), |_| backend.write_count() > writes)?;
    app.idle(Duration::from_millis(400))?;
    let calls = backend.calls.lock().unwrap().clone();
    assert_eq!(calls[0], "set-confirmed", "the reviewed plan is sent once, with no recheck first: {calls:?}");
    assert_eq!(calls.iter().filter(|c| **c == "set-confirmed").count(), 1, "{calls:?}");
    assert!(!calls.contains(&"set"), "{calls:?}");
    assert!(calls[1..].contains(&"read"), "the asked refresh runs after: {calls:?}");
    Ok(())
}

const MODE_CHANGED: &str = "The monitor's picture mode changed, so nothing was sent.";

#[test]
fn a_switch_confirmation_is_asked_again_when_the_monitor_changed_unseen() -> Result<(), String> {
    let (_guard, backend, _) = acquire_env();
    let seeded_profiles = serde_json::json!([{
        "profile": {
            "model": "mpg322ur_qd_oled_x24",
            "mode": "rts",
            "data": { "cmds": { "Image.Brightness": [90, true, true] }, "nums": {} }
        },
        "source": "imported"
    }])
    .to_string();
    let storage = MemoryStorage::new([
        ("prefs_v1".to_owned(), r#"{"language":"en"}"#.to_owned()),
        ("mode_profiles_v1".to_owned(), seeded_profiles),
    ]);
    let mut app = start_with_storage(windowed_root::<MainPreview>(), storage, Clock::system());
    app.press("label:Modes")?;
    app.wait_for("id:tab-rts")?;
    app.answer_dialogs_myself();
    app.press("id:tab-rts")?;
    app.wait_until("the switch confirmation", Duration::from_secs(3), |s| s.dialogs().len() == 1)?;
    assert!(app.pending_dialog().and_then(|d| d.message.clone()).is_some_and(|m| m.contains("70 → 90")));

    // The monitor changes (the OSD) and the app is not told: no DeviceUpdated, no read.
    backend.set_raw_value_byte(72, 0x30 + 42);
    let writes = backend.write_count();
    app.answer_dialog(DialogAnswer::Press("Apply".to_owned()))?;
    app.wait_until("asked again with the new effects", Duration::from_secs(3), |s| s.dialogs().len() == 2)?;
    assert_eq!(
        app.pending_dialog().unwrap().buttons.iter().map(|b| b.text.as_str()).collect::<Vec<_>>(),
        ["Cancel", "Apply"],
        "even with confirmation enabled, a changed-plan retry cannot opt out"
    );
    assert!(
        app.pending_dialog().and_then(|d| d.message.clone()).is_some_and(|m| m.contains("42 → 90")),
        "{:?}",
        app.pending_dialog()
    );
    assert_eq!(backend.write_count(), writes, "nothing was sent for the stale review");

    app.answer_dialog(DialogAnswer::Press("Apply".to_owned()))?;
    wait_selected(&mut app, "rts")?;
    assert_eq!(backend.write_count(), writes + 1, "the re-reviewed plan is sent once");
    Ok(())
}

#[test]
fn a_setting_confirmation_is_asked_again_when_the_monitor_changed_unseen() -> Result<(), String> {
    let (_guard, backend) = acquire_backend();
    let mut app = start_with_storage(windowed_root::<MainPreview>(), en_storage(None), Clock::system());
    app.press("id:nav-gaming")?;
    app.wait_for("id:mprt >> role:switch")?;
    app.answer_dialogs_myself();
    app.press("id:mprt >> role:switch")?;
    app.wait_until("the confirmation opened", Duration::from_secs(3), |s| s.dialogs().len() == 1)?;

    // Adaptive-Sync is switched off on the monitor, unseen: the reviewed effect no longer holds.
    backend.set_raw_value_byte(40, b'0');
    let writes = backend.write_count();
    app.answer_dialog(DialogAnswer::Press("Apply".to_owned()))?;
    app.wait_until("asked again", Duration::from_secs(3), |s| s.dialogs().len() == 2)?;
    assert_eq!(backend.write_count(), writes, "nothing was sent for the stale review");

    app.answer_dialog(DialogAnswer::Press("Apply".to_owned()))?;
    app.wait_until("the re-reviewed write", Duration::from_secs(5), |_| backend.write_count() > writes)?;
    app.idle(Duration::from_millis(300))?;
    assert_eq!(backend.write_count(), writes + 1);
    Ok(())
}

#[test]
fn adaptive_dim_is_read_only_and_its_side_effect_is_reviewed_in_both_languages() -> Result<(), String> {
    let (_guard, backend) = acquire_backend();
    for (lang, on, off, auto, apply, body, requested, reason) in [
        (
            "en",
            "On",
            "Off",
            "Auto",
            "Apply",
            "AI Brightness: Off → Auto\nAdaptive Dim: On → Off",
            "AI Brightness: Off → Auto",
            "Change this on the monitor.",
        ),
        (
            "zh",
            "开",
            "关",
            "自动",
            "应用",
            "AI 亮度: 关 → 自动\n自适应调暗: 开 → 关",
            "AI 亮度: 关 → 自动",
            "请在显示器上更改。",
        ),
    ] {
        *backend.state.lock().unwrap() = fixtures::adaptive_dim();
        let storage =
            MemoryStorage::new([("prefs_v1".to_owned(), serde_json::json!({ "language": lang }).to_string())]);
        let mut app = start_with_storage(windowed_root::<MainPreview>(), storage, Clock::system());
        app.press("id:nav-ai")?;
        app.wait_for(&format!("id:presence_sensing >> text:{on}"))?;
        app.wait_for(&format!("id:adaptive_dim >> text:{on}"))?;
        app.wait_for(&format!("id:adaptive_dim >> text:/^{reason}/"))?;
        assert_eq!(app.screen().count("id:adaptive_dim >> role:switch")?, 0, "no writable control");
        app.answer_dialogs_myself();
        app.press(&format!("id:ai_brightness >> text:{auto}"))?;
        app.wait_until("Adaptive Dim confirmation", Duration::from_secs(3), |s| s.dialogs().len() == 1)?;
        assert_eq!(app.pending_dialog().and_then(|d| d.message.clone()).as_deref(), Some(body));

        let writes = backend.write_count();
        backend.set_raw_value_byte(28, b'0');
        app.answer_dialog(DialogAnswer::Press(apply.into()))?;
        app.wait_until("stale review asks again without the effect", Duration::from_secs(3), |s| {
            s.dialogs().len() == 2
        })?;
        assert_eq!(backend.write_count(), writes);
        assert_eq!(app.pending_dialog().and_then(|d| d.message.clone()).as_deref(), Some(requested));

        // Turning it back on also needs a new review; neither stale fingerprint may send.
        backend.set_raw_value_byte(28, b'1');
        app.answer_dialog(DialogAnswer::Press(apply.into()))?;
        app.wait_until("Adaptive Dim effect reviewed again", Duration::from_secs(3), |s| s.dialogs().len() == 3)?;
        assert_eq!(backend.write_count(), writes);
        assert_eq!(app.pending_dialog().and_then(|d| d.message.clone()).as_deref(), Some(body));
        app.answer_dialog(DialogAnswer::Press(apply.into()))?;
        app.wait_until("one reviewed write", Duration::from_secs(5), |_| backend.write_count() == writes + 1)?;
        app.wait_for(&format!("id:adaptive_dim >> text:{off}"))?;
        assert_eq!(backend.write_count(), writes + 1);
        assert_eq!(backend.written_offsets().last(), Some(&vec![28, 29]));
        assert_eq!(backend.state.lock().unwrap().0[28], b'0');
    }
    Ok(())
}

#[test]
fn adaptive_dim_is_hidden_with_ai_care_off_and_omitted_from_quick_controls() -> Result<(), String> {
    let (_guard, backend) = acquire_backend();
    assert_eq!(backend.state.lock().unwrap().0[22], b'0');
    let mut app = start_with_storage(windowed_root::<MainPreview>(), en_storage(None), Clock::system());
    app.press("id:nav-ai")?;
    app.wait_for("id:presence_sensing >> text:Off")?;
    assert_eq!(app.screen().count("id:adaptive_dim")?, 0);
    app.press("id:nav-preferences")?;
    app.wait_for("text:Quick controls")?;
    app.wait_for("role:button[Add AI Brightness]")?;
    assert_eq!(app.screen().count("text:Adaptive Dim")?, 0);
    assert_eq!(app.screen().count("role:button[Add Adaptive Dim]")?, 0);
    assert_eq!(backend.write_count(), 0);
    Ok(())
}

#[test]
fn every_confirmation_dialog_names_the_requested_change() -> Result<(), String> {
    use moncontrol_app::store::ModeSync;
    let (_guard, backend) = acquire_backend();
    let mut app = start_with_storage(windowed_root::<MainPreview>(), en_storage(None), Clock::system());
    app.press("id:nav-gaming")?;
    app.wait_for("id:mprt >> role:switch")?;
    app.answer_dialogs_myself();
    app.press("id:mprt >> role:switch")?;
    app.wait_until("the confirmation opened", Duration::from_secs(3), |s| s.dialogs().len() == 1)?;
    let body = app.pending_dialog().and_then(|d| d.message.clone()).ok_or("no body")?;
    assert_eq!(body, "SLMB: Off → On\nAdaptive-Sync: On → Off");

    // Adaptive-Sync is switched off on the monitor, unseen: no side effect is left to list, but
    // the requested change still is.
    backend.set_raw_value_byte(40, b'0');
    let writes = backend.write_count();
    app.answer_dialog(DialogAnswer::Press("Apply".to_owned()))?;
    app.wait_until("asked again", Duration::from_secs(3), |s| s.dialogs().len() == 2)?;
    assert_eq!(app.pending_dialog().and_then(|d| d.message.clone()).as_deref(), Some("SLMB: Off → On"));
    assert_eq!(backend.write_count(), writes);
    app.answer_dialog(DialogAnswer::Press("Cancel".to_owned()))?;
    app.idle(Duration::from_millis(300))?;
    assert_eq!(backend.write_count(), writes, "canceled");

    // A copy equal to the monitor's own settings lists no effects: the body still says what is applied.
    let mut app = start_probe(en_storage(None));
    wait_sync(&mut app, "user", ModeSync::Synced)?;
    *MODE_SYNC_COPIES.lock().unwrap() = vec![user_copy_with_brightness(&backend, 70)];
    app.press("id:probe-restore")?;
    app.answer_dialogs_myself();
    app.press("id:probe-apply")?;
    app.wait_until("the confirmation", Duration::from_secs(3), |s| s.dialogs().len() == 1)?;
    assert_eq!(
        app.pending_dialog().and_then(|d| d.message.clone()).as_deref(),
        Some("Apply the saved settings of User")
    );
    Ok(())
}

#[test]
fn a_saved_switch_keeps_the_mode_it_was_asked_in_and_stops_when_the_monitor_moved() -> Result<(), String> {
    let (_guard, backend, _) = acquire_env();
    let seeded_profiles = serde_json::json!([{
        "profile": {
            "model": "mpg322ur_qd_oled_x24",
            "mode": "rts",
            "data": { "cmds": { "Image.Brightness": [90, true, true] }, "nums": {} }
        },
        "source": "imported"
    }])
    .to_string();
    let storage = MemoryStorage::new([
        ("prefs_v1".to_owned(), r#"{"language":"en"}"#.to_owned()),
        ("mode_profiles_v1".to_owned(), seeded_profiles),
    ]);
    let mut app = start_with_storage(windowed_root::<MainPreview>(), storage, Clock::system());
    app.press("id:nav-modes")?;
    app.wait_for("id:tab-rts")?;
    app.wait_for("id:brightness")?;
    app.answer_dialogs_myself();
    app.press("id:tab-rts")?;
    app.wait_until("the switch confirmation", Duration::from_secs(3), |s| s.dialogs().len() == 1)?;
    let body = app.pending_dialog().and_then(|d| d.message.clone()).ok_or("no body")?;
    assert!(body.starts_with("Picture mode: User → RTS\n"), "{body}");

    // The OSD moves the monitor to another mode and the app reads it while the dialog is open.
    let other = 0x32;
    assert_ne!(backend.state.lock().unwrap().0[71], other);
    backend.set_raw_value_byte(71, other);
    backend.push_event(DaemonEvent::DeviceUpdated(backend.daemon_read()));
    app.idle(Duration::from_millis(400))?;

    // The fresh read after the refusal is held, so the app has no established mode meanwhile.
    let writes = backend.write_count();
    let gate = Arc::new(Gate::new());
    *backend.read_gate.lock().unwrap() = Some(gate.clone());
    backend.calls.lock().unwrap().clear();
    app.answer_dialog(DialogAnswer::Press("Apply".to_owned()))?;
    assert!(gate.wait_until_entered(Duration::from_secs(3)), "a fresh read was requested");
    assert!(app.shows(MODE_CHANGED), "{}", shot(&app));
    assert_eq!(backend.write_count(), writes, "the switch carried the mode it was asked in and sent nothing");
    assert_eq!(app.screen().dialogs().len(), 1, "no second confirmation was asked");
    assert_eq!(backend.calls.lock().unwrap().iter().filter(|c| **c == "read").count(), 1);

    // A mode-scoped edit asked before that read lands is not sent.
    let targets = backend.write_targets().len();
    let thumb = app.screen().press_target("role:adjustable[Brightness]")?.ok_or("no brightness thumb")?;
    let nudge = |app: &Headless| {
        app.engine().control().dispatch_event(
            thumb,
            nsh_core::EventKind::AccessibilityAction,
            nsh_core::EventPayload::Map(vec![("actionName", nsh_core::PayloadValue::Str("increment".into()))]),
        );
    };
    nudge(&app);
    app.idle(Duration::from_millis(200))?;
    release_read(&backend, &gate);
    app.idle(Duration::from_millis(600))?;
    assert_eq!(backend.write_count(), writes, "brightness was not sent before the mode was read again");
    assert_eq!(backend.write_targets().len(), targets);

    // Once the read has re-established the mode, writes work again.
    nudge(&app);
    app.wait_until("brightness written", Duration::from_secs(5), |_| backend.write_count() > writes)?;
    assert_eq!(backend.write_count(), writes + 1);
    Ok(())
}

fn offer_then_change_mode_byte(byte: u8) -> Result<(), String> {
    use moncontrol_app::store::ModeSync;
    let (_guard, backend) = acquire_backend();
    let mut app = start_probe(en_storage(None));
    wait_sync(&mut app, "user", ModeSync::Synced)?;
    *MODE_SYNC_COPIES.lock().unwrap() = vec![user_copy_with_brightness(&backend, 33)];
    app.press("id:probe-restore")?;
    app.answer_dialogs_myself();
    app.press("id:probe-apply")?;
    app.wait_until("the confirmation", Duration::from_secs(3), |s| s.dialogs().len() == 1)?;

    // The OSD changes the mode and the app is not told.
    backend.set_raw_value_byte(71, byte);
    app.answer_dialog(DialogAnswer::Press("Apply".to_owned()))?;
    app.wait_for(&format!("text:{MODE_CHANGED}"))?;
    assert_eq!(backend.write_count(), 0, "the offer was not turned into a mode switch");
    assert_eq!(backend.snapshot().values[71], byte);
    Ok(())
}

#[test]
fn an_offer_is_not_sent_when_the_mode_changed_unseen() -> Result<(), String> {
    offer_then_change_mode_byte(0x35)
}

#[test]
fn an_offer_is_not_sent_when_the_mode_became_unrecognized_unseen() -> Result<(), String> {
    offer_then_change_mode_byte(0xff)
}

#[test]
fn phase3_only_the_newest_edit_of_a_setting_is_sent() -> Result<(), String> {
    let (_guard, backend) = acquire_backend();
    let mut app = start_probe(en_storage(None));
    app.wait_for("id:probe-refresh")?;
    app.idle(Duration::from_millis(300))?;
    let writes = backend.write_count();

    // Red is asked (200) while a read is in flight; a color commit then claims red (30) and blue.
    let gate = hold_a_read(&backend)?;
    app.press("id:probe-set-red-200")?;
    app.press("id:probe-color-second")?;
    app.idle(Duration::from_millis(200))?;
    release_read(&backend, &gate);
    wait_device(&mut app, "the color landed", || {
        let r = backend.snapshot();
        let snap = MODEL.snapshot(&r.values, &r.status).unwrap();
        ["crosshair_r", "crosshair_b"].map(|id| snap.settings.iter().find(|v| v.id == id).unwrap().value) == [30, 40]
    })?;
    app.idle(Duration::from_millis(400))?;
    assert_eq!(device_value(&backend, "crosshair_r"), 30);
    assert_eq!(
        backend.write_count(),
        writes + 2,
        "red once (the newer value) and blue: {:?}",
        backend.written_offsets()
    );
    Ok(())
}

// ---- Typed value entry on slider readouts ------------------------------------------------

const BRIGHTNESS_READOUT: &str = "label:Brightness, 70, edit";
const BRIGHTNESS_FIELD: &str = "role:textbox[Brightness]";

fn modes_page() -> Result<Headless, String> {
    let mut app = start_with_storage(windowed_root::<MainPreview>(), en_storage(None), Clock::system());
    app.press("id:nav-modes")?;
    app.wait_for("id:brightness")?;
    app.wait_for(BRIGHTNESS_READOUT)?;
    Ok(app)
}

fn brightness_offsets(value: i32) -> Result<Vec<usize>, String> {
    let fresh = FakeBackend::new().snapshot();
    let plan =
        MODEL.plan_set(&fresh.values, &fresh.status, SDR, "brightness", value, false).map_err(|e| format!("{e:?}"))?;
    Ok(plan.wire_changes.iter().map(|c| c.offset).collect())
}

fn open_field(app: &mut Headless, readout: &str) -> Result<(), String> {
    app.press(readout)?;
    app.idle(Duration::from_millis(300))?;
    app.wait_for(BRIGHTNESS_FIELD)
}

fn type_entry(app: &mut Headless, text: &str) -> Result<(), String> {
    app.clear(BRIGHTNESS_FIELD)?;
    if !text.is_empty() {
        app.type_text(BRIGHTNESS_FIELD, text)?;
    }
    Ok(())
}

fn field_gone(app: &mut Headless) -> Result<(), String> {
    app.wait_for_gone(BRIGHTNESS_FIELD, Duration::from_secs(3))
}

/// Focus is on the readout when Return opens its field again.
fn focus_is_on_readout(app: &mut Headless) -> Result<(), String> {
    app.press_key("enter")?;
    app.wait_for(BRIGHTNESS_FIELD)
}

#[test]
fn value_entry_enter_writes_the_typed_value_once() -> Result<(), String> {
    let (_guard, backend) = acquire_backend();
    let mut app = modes_page()?;
    let before = backend.write_count();
    open_field(&mut app, BRIGHTNESS_READOUT)?;
    type_entry(&mut app, "60")?;
    app.press_key("enter")?;
    field_gone(&mut app)?;
    app.wait_until("the write", Duration::from_secs(3), |_| backend.write_count() == before + 1)?;
    app.idle(Duration::from_millis(300))?;
    assert_eq!(backend.write_count(), before + 1, "exactly one write");
    assert_eq!(backend.written_offsets().last().cloned().unwrap_or_default(), brightness_offsets(60)?);
    app.wait_for("label:Brightness, 60, edit")?;
    Ok(())
}

#[test]
fn value_entry_escape_cancels_and_returns_focus() -> Result<(), String> {
    let (_guard, backend) = acquire_backend();
    let mut app = modes_page()?;
    let before = backend.write_count();
    open_field(&mut app, BRIGHTNESS_READOUT)?;
    type_entry(&mut app, "60")?;
    app.press_key("escape")?;
    field_gone(&mut app)?;
    app.idle(Duration::from_millis(300))?;
    assert_eq!(backend.write_count(), before, "Escape writes nothing");
    app.wait_for(BRIGHTNESS_READOUT)?;
    focus_is_on_readout(&mut app)?;
    app.press_key("escape")?;
    field_gone(&mut app)?;
    Ok(())
}

#[test]
fn value_entry_clamps_to_the_range() -> Result<(), String> {
    let (_guard, backend) = acquire_backend();
    let mut app = modes_page()?;
    let before = backend.write_count();
    open_field(&mut app, BRIGHTNESS_READOUT)?;
    type_entry(&mut app, "150")?;
    app.submit(BRIGHTNESS_FIELD)?;
    field_gone(&mut app)?;
    app.wait_until("the write", Duration::from_secs(3), |_| backend.write_count() == before + 1)?;
    app.idle(Duration::from_millis(300))?;
    assert_eq!(backend.write_count(), before + 1, "one write, of the end of the range");
    assert_eq!(backend.written_offsets().last().cloned().unwrap_or_default(), brightness_offsets(100)?);
    app.wait_for("label:Brightness, 100, edit")?;
    Ok(())
}

#[test]
fn value_entry_same_or_empty_value_writes_nothing() -> Result<(), String> {
    let (_guard, backend) = acquire_backend();
    let mut app = modes_page()?;
    let before = backend.write_count();
    open_field(&mut app, BRIGHTNESS_READOUT)?;
    type_entry(&mut app, "70")?;
    app.press_key("enter")?;
    field_gone(&mut app)?;
    focus_is_on_readout(&mut app)?;
    type_entry(&mut app, "")?;
    app.press_key("enter")?;
    field_gone(&mut app)?;
    focus_is_on_readout(&mut app)?;
    app.press_key("escape")?;
    field_gone(&mut app)?;
    app.idle(Duration::from_millis(300))?;
    assert_eq!(backend.write_count(), before, "the current value and an empty field write nothing");
    app.wait_for(BRIGHTNESS_READOUT)?;
    Ok(())
}

fn refresh_device(app: &mut Headless, backend: &FakeBackend) -> Result<(), String> {
    backend.push_event(DaemonEvent::DeviceUpdated(backend.daemon_read()));
    app.idle(Duration::from_millis(400))?;
    Ok(())
}

#[test]
fn value_entry_drops_a_draft_when_the_mode_changes() -> Result<(), String> {
    let (_guard, backend) = acquire_backend();
    let mut app = modes_page()?;
    open_field(&mut app, BRIGHTNESS_READOUT)?;
    type_entry(&mut app, "60")?;
    let before = backend.write_count();
    backend.set_raw_value_byte(71, 0x35);
    backend.set_raw_value_byte(72, 0x30 + 42);
    refresh_device(&mut app, &backend)?;
    assert_eq!(app.screen().count(BRIGHTNESS_FIELD)?, 1, "the field survives the refresh: {}", shot(&app));
    app.press_key("enter")?;
    field_gone(&mut app)?;
    app.idle(Duration::from_millis(400))?;
    assert_eq!(backend.write_count(), before, "a draft typed in another mode is not sent");
    assert_eq!(device_value(&backend, "brightness"), 42);
    assert_eq!(backend.snapshot().values[71], 0x35);
    assert!(app.shows("The monitor or its picture mode changed, so that change wasn't sent."), "{}", shot(&app));
    Ok(())
}

/// A slider commits when the drag (or held key) ends, so its aim is pinned at the first preview:
/// a picture mode changed meanwhile drops the commit instead of writing the new mode.
#[test]
fn slider_drops_a_drag_when_the_mode_changes_before_release() -> Result<(), String> {
    let (_guard, backend) = acquire_backend();
    let mut panel = start_with_storage(windowed_root::<TrayPanelPreview>(), en_storage(None), Clock::system());
    panel.wait_for(BRIGHTNESS_READOUT)?;
    let thumb = "role:adjustable[Brightness]";
    let left = nsh_core::Point { x: px(-40.0), y: px(0.0) };
    let before = backend.write_count();

    // Control: a drag in one mode writes once, on release.
    panel.drag_and_hold(thumb, left, nsh_testing::DragOptions::default())?;
    panel.idle(Duration::from_millis(300))?;
    assert_eq!(backend.write_count(), before, "a held drag only previews");
    panel.drop_held()?;
    panel.wait_until("the drag is written", Duration::from_secs(3), |_| backend.write_count() == before + 1)?;
    panel.idle(Duration::from_millis(300))?;
    let written = device_value(&backend, "brightness");
    assert!(written < 70, "the drag lowered brightness: {written}");

    // The monitor's menu switches mode while the next drag is held: its release sends nothing.
    panel.drag_and_hold(thumb, left, nsh_testing::DragOptions::default())?;
    backend.set_raw_value_byte(71, 0x35);
    backend.set_raw_value_byte(72, 0x30 + 42);
    refresh_device(&mut panel, &backend)?;
    panel.drop_held()?;
    panel.idle(Duration::from_millis(400))?;
    assert_eq!(backend.write_count(), before + 1, "a drag begun in another mode is not sent");
    assert_eq!(device_value(&backend, "brightness"), 42);
    assert_eq!(backend.snapshot().values[71], 0x35);
    assert!(panel.shows(TARGET_CHANGED), "{}", shot(&panel));
    Ok(())
}

#[test]
fn value_entry_untouched_text_never_overwrites_a_fresh_value() -> Result<(), String> {
    let (_guard, backend) = acquire_backend();
    let mut app = modes_page()?;
    open_field(&mut app, BRIGHTNESS_READOUT)?;
    let before = backend.write_count();
    backend.set_raw_value_byte(72, 0x30 + 42);
    refresh_device(&mut app, &backend)?;
    app.wait_for("label:Brightness, 42, edit")?;
    assert_eq!(app.screen().count(BRIGHTNESS_FIELD)?, 1, "{}", shot(&app));
    app.press_key("enter")?;
    field_gone(&mut app)?;
    app.idle(Duration::from_millis(400))?;
    assert_eq!(backend.write_count(), before, "no write");
    assert_eq!(device_value(&backend, "brightness"), 42);
    Ok(())
}

#[test]
fn value_entry_typed_value_is_written_after_a_refresh_in_the_same_mode() -> Result<(), String> {
    let (_guard, backend) = acquire_backend();
    let mut app = modes_page()?;
    open_field(&mut app, BRIGHTNESS_READOUT)?;
    let before = backend.write_count();
    backend.set_raw_value_byte(72, 0x30 + 42);
    refresh_device(&mut app, &backend)?;
    app.wait_for("label:Brightness, 42, edit")?;
    type_entry(&mut app, "55")?;
    app.press_key("enter")?;
    field_gone(&mut app)?;
    app.wait_until("the write", Duration::from_secs(3), |_| backend.write_count() == before + 1)?;
    app.idle(Duration::from_millis(400))?;
    assert_eq!(backend.write_count(), before + 1, "exactly one write");
    assert_eq!(device_value(&backend, "brightness"), 55);
    Ok(())
}

#[test]
fn value_entry_clamps_a_number_longer_than_the_range() -> Result<(), String> {
    let (_guard, backend) = acquire_backend();
    let mut app = modes_page()?;
    let before = backend.write_count();
    open_field(&mut app, BRIGHTNESS_READOUT)?;
    type_entry(&mut app, "999999")?;
    app.press_key("enter")?;
    field_gone(&mut app)?;
    app.wait_until("the write", Duration::from_secs(3), |_| backend.write_count() == before + 1)?;
    app.idle(Duration::from_millis(400))?;
    assert_eq!(backend.write_count(), before + 1, "one write");
    assert_eq!(device_value(&backend, "brightness"), 100);
    Ok(())
}

#[test]
fn value_entry_only_on_sliders_of_more_than_ten_steps() -> Result<(), String> {
    let (_guard, backend) = acquire_backend();
    let mut app = modes_page()?;
    let sharp = device_value(&backend, "sharpness");
    let before = backend.write_count();
    assert_eq!(
        app.screen().count(&format!("label:Sharpness, {sharp}, edit"))?,
        0,
        "no editable readout: {}",
        shot(&app)
    );
    assert_eq!(app.screen().count("id:sharpness >> role:button")?, 0, "{}", shot(&app));
    let number = format!("id:sharpness >> text:{sharp}");
    assert_eq!(app.screen().count(&number)?, 1, "the plain number is shown: {}", shot(&app));
    assert!(app.screen().press_target(&number)?.is_none(), "the number is not focusable");
    let _ = app.press(&number);
    app.idle(Duration::from_millis(300))?;
    assert_eq!(app.screen().count("role:textbox[Sharpness]")?, 0, "{}", shot(&app));
    assert_eq!(backend.write_count(), before);

    open_field(&mut app, BRIGHTNESS_READOUT)?;
    app.press_key("escape")?;
    field_gone(&mut app)?;
    app.idle(Duration::from_millis(300))?;
    assert_eq!(backend.write_count(), before, "no write");
    Ok(())
}

#[test]
fn value_entry_is_closed_on_a_disabled_row() -> Result<(), String> {
    let (_guard, backend) = acquire_backend();
    backend.set_hdr(true);
    let mut app = modes_page()?;
    let before = backend.write_count();
    assert!(app.screen().accessibility_state(BRIGHTNESS_READOUT)?.disabled, "HDR greys the readout");
    let _ = app.press(BRIGHTNESS_READOUT);
    app.idle(Duration::from_millis(200))?;
    let _ = app.press_key("enter");
    app.idle(Duration::from_millis(200))?;
    assert_eq!(app.screen().count(BRIGHTNESS_FIELD)?, 0, "{}", shot(&app));
    assert_eq!(backend.write_count(), before);
    drop(app);
    backend.set_hdr(false);
    Ok(())
}

#[test]
fn value_entry_return_and_space_open_the_field_in_the_panel() -> Result<(), String> {
    let (_guard, backend) = acquire_backend();
    for key in ["enter", "space"] {
        let mut panel = start_with_storage(windowed_root::<TrayPanelPreview>(), en_storage(None), Clock::system());
        panel.wait_for(BRIGHTNESS_READOUT)?;
        let before = backend.write_count();
        // Clean → Open → Quit → Mode → brightness thumb → its readout.
        for _ in 0..6 {
            panel.press_key("tab")?;
        }
        panel.press_key(key)?;
        panel.wait_for(BRIGHTNESS_FIELD)?;

        let readout = panel.screen().layout(BRIGHTNESS_READOUT)?.ok_or("no readout")?;
        let field = panel.screen().layout(BRIGHTNESS_FIELD)?.ok_or("no field")?;
        assert_eq!(field.bounds, readout.bounds, "the field takes the readout's box");
        assert_eq!(field.bounds.size.width, px(moncontrol_app::ui::tokens::VALUE_W));
        assert!(!field.clipped, "it fits the panel");

        panel.press_key("escape")?;
        field_gone(&mut panel)?;
        panel.idle(Duration::from_millis(300))?;
        assert!(panel.shows("Brightness"), "Escape did not close the panel: {}", shot(&panel));
        assert_eq!(backend.write_count(), before, "no write");
        focus_is_on_readout(&mut panel)?;
        panel.press_key("escape")?;
        field_gone(&mut panel)?;
    }
    Ok(())
}

/// Typing 60 in the brightness readout of `app` and pressing Enter writes once and leaves the
/// readout where it was, focused: Return reopens its field, Escape closes it without a write.
fn entry_write_keeps_the_readout(app: &mut Headless, backend: &FakeBackend) -> Result<(), String> {
    let before = backend.write_count();
    let id = app.screen().press_target(BRIGHTNESS_READOUT)?.ok_or("no readout")?;
    app.press_key("enter")?;
    app.wait_for(BRIGHTNESS_FIELD)?;
    type_entry(app, "60")?;
    app.press_key("enter")?;
    field_gone(app)?;
    app.wait_until("the write", Duration::from_secs(3), |_| backend.write_count() == before + 1)?;
    app.idle(Duration::from_millis(300))?;
    app.wait_for("label:Brightness, 60, edit")?;
    let after = app.screen().press_target("label:Brightness, 60, edit")?.ok_or("no readout after the write")?;
    assert_eq!(after, id, "the write leaves the readout's node in place");
    focus_is_on_readout(app)?;
    app.press_key("escape")?;
    field_gone(app)?;
    app.idle(Duration::from_millis(200))?;
    assert_eq!(backend.write_count(), before + 1, "exactly one write");
    Ok(())
}

#[test]
fn value_entry_keeps_focus_across_its_write_on_the_modes_page() -> Result<(), String> {
    let (_guard, backend) = acquire_backend();
    let mut app = modes_page()?;
    app.press(BRIGHTNESS_READOUT)?;
    app.wait_for(BRIGHTNESS_FIELD)?;
    app.press_key("escape")?;
    field_gone(&mut app)?;
    entry_write_keeps_the_readout(&mut app, &backend)
}

#[test]
fn value_entry_keeps_focus_across_its_write_in_the_panel() -> Result<(), String> {
    let (_guard, backend) = acquire_backend();
    let mut panel = start_with_storage(windowed_root::<TrayPanelPreview>(), en_storage(None), Clock::system());
    panel.wait_for(BRIGHTNESS_READOUT)?;
    for _ in 0..6 {
        panel.press_key("tab")?;
    }
    entry_write_keeps_the_readout(&mut panel, &backend)
}

#[test]
fn slider_keeps_focus_across_its_write() -> Result<(), String> {
    let (_guard, backend) = acquire_backend();
    // NSH 0.10 commits on key-up. Only the Linux headless driver delivers raw releases.
    let mut panel = start_on(Os::Linux, windowed_root::<TrayPanelPreview>(), en_storage(None), Clock::system());
    panel.wait_for(BRIGHTNESS_READOUT)?;
    let before = backend.write_count();
    // Clean → Open → Quit → Mode → the brightness thumb.
    for _ in 0..5 {
        panel.press_key("tab")?;
    }
    for (step, repeats) in [(1, 0), (2, 2)] {
        panel.hold_key("right", repeats)?;
        panel.wait_until("the step is written", Duration::from_secs(3), |_| backend.write_count() == before + step)?;
        panel.idle(Duration::from_millis(300))?;
    }
    assert_eq!(backend.write_count(), before + 2, "both steps were written: the thumb kept the focus");
    let offsets = backend.written_offsets();
    assert_eq!(offsets[offsets.len() - 2], brightness_offsets(71)?);
    assert_eq!(offsets[offsets.len() - 1], brightness_offsets(74)?);
    panel.wait_for("label:Brightness, 74, edit")?;
    Ok(())
}

#[test]
fn switch_keeps_focus_across_its_write() -> Result<(), String> {
    let (_guard, backend) = acquire_backend();
    let mut panel = start_with_storage(windowed_root::<TrayPanelPreview>(), en_storage(None), Clock::system());
    panel.wait_for(BRIGHTNESS_READOUT)?;
    let before = backend.write_count();
    let checked =
        |panel: &Headless| panel.screen().accessibility_state("label:Low Blue Light").ok().and_then(|a| a.checked);
    let start = checked(&panel);
    // … → brightness thumb → its readout → SDR Brightness → the Low Blue Light switch.
    for _ in 0..8 {
        panel.press_key("tab")?;
    }
    for step in 1..=2 {
        panel.press_key("space")?;
        panel
            .wait_until("the switch is written", Duration::from_secs(3), |_| backend.write_count() == before + step)?;
        panel.idle(Duration::from_millis(300))?;
    }
    assert_eq!(backend.write_count(), before + 2, "both presses were written: the switch kept the focus");
    assert_eq!(checked(&panel), start, "toggled twice");
    Ok(())
}

#[test]
fn value_entry_tab_commits_once() -> Result<(), String> {
    let (_guard, backend) = acquire_backend();
    let mut app = modes_page()?;
    let before = backend.write_count();
    open_field(&mut app, BRIGHTNESS_READOUT)?;
    type_entry(&mut app, "65")?;
    app.press_key("tab")?;
    field_gone(&mut app)?;
    app.wait_until("the write", Duration::from_secs(3), |_| backend.write_count() == before + 1)?;
    app.idle(Duration::from_millis(300))?;
    assert_eq!(backend.write_count(), before + 1, "exactly one write");
    assert_eq!(backend.written_offsets().last().cloned().unwrap_or_default(), brightness_offsets(65)?);
    Ok(())
}

/// The system's login item, as a platform backend would keep it: `set` moves it to `after_set`
/// (Enabled, or RequiresApproval as macOS can answer) and every call is counted.
struct FakeLoginItem {
    status: Mutex<nsh_core::desktop::LoginItemStatus>,
    after_enable: nsh_core::desktop::LoginItemStatus,
    sets: Mutex<Vec<bool>>,
}

impl FakeLoginItem {
    fn new(status: nsh_core::desktop::LoginItemStatus, after_enable: nsh_core::desktop::LoginItemStatus) -> Arc<Self> {
        Arc::new(Self { status: Mutex::new(status), after_enable, sets: Mutex::new(Vec::new()) })
    }
    fn sets(&self) -> Vec<bool> {
        self.sets.lock().unwrap().clone()
    }
}

impl nsh_core::desktop::LoginItemBackend for FakeLoginItem {
    fn status(&self) -> std::io::Result<nsh_core::desktop::LoginItemStatus> {
        Ok(*self.status.lock().unwrap())
    }
    fn set(&self, enabled: bool) -> std::io::Result<nsh_core::desktop::LoginItemStatus> {
        use nsh_core::desktop::LoginItemStatus;
        self.sets.lock().unwrap().push(enabled);
        let next = if enabled { self.after_enable } else { LoginItemStatus::Disabled };
        *self.status.lock().unwrap() = next;
        Ok(next)
    }
}

fn start_preferences_with_login_item(login_item: Option<Arc<FakeLoginItem>>) -> Result<Headless, String> {
    let storage = MemoryStorage::new([("prefs_v1".to_owned(), r#"{"language":"en"}"#.to_owned())]);
    let mut config = EngineConfig {
        viewport: Size::new(px(1100.0), px(900.0)),
        storage: Some(storage),
        clock: Clock::system(),
        login_item: login_item.map(|l| l as Arc<dyn nsh_core::desktop::LoginItemBackend>),
        ..EngineConfig::new(windowed_root::<MainPreview>())
    };
    config.environment.os = Os::MacOs;
    let mut app = Headless::start(config).unwrap();
    app.first_render().unwrap();
    app.press("role:button[Preferences]")?;
    app.wait_for("id:open-at-login")?;
    Ok(app)
}

fn open_at_login_checked(app: &Headless) -> Option<nsh_core::Checked> {
    app.screen().accessibility_state("id:open-at-login >> role:switch").ok().and_then(|a| a.checked)
}

fn wait_open_at_login(app: &mut Headless, want: nsh_core::Checked) -> Result<(), String> {
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while open_at_login_checked(app) != Some(want) {
        if std::time::Instant::now() > deadline {
            return Err(format!("open at login: want {want:?}, got {:?}", open_at_login_checked(app)));
        }
        app.idle(Duration::from_millis(20))?;
    }
    Ok(())
}

/// Open at login shows the system's state, and only the user's flips change it: opening
/// Preferences reads, never sets.
#[test]
fn open_at_login_reads_the_system_and_follows_the_switch() -> Result<(), String> {
    use nsh_core::desktop::LoginItemStatus;
    let (_guard, _) = acquire_backend();
    let item = FakeLoginItem::new(LoginItemStatus::Enabled, LoginItemStatus::Enabled);
    let mut app = start_preferences_with_login_item(Some(item.clone()))?;
    wait_open_at_login(&mut app, nsh_core::Checked::True)?;
    app.idle(Duration::from_millis(100))?;
    assert!(item.sets().is_empty(), "showing the setting must not change it");

    app.press("id:open-at-login >> role:switch")?;
    wait_open_at_login(&mut app, nsh_core::Checked::False)?;
    assert_eq!(*item.status.lock().unwrap(), LoginItemStatus::Disabled);

    app.press("id:open-at-login >> role:switch")?;
    wait_open_at_login(&mut app, nsh_core::Checked::True)?;
    assert_eq!(item.sets(), vec![false, true]);
    assert_eq!(app.screen().count("text:/Login Items/")?, 0, "no approval hint once enabled");
    Ok(())
}

/// macOS can hold the item for the user's approval: the switch reads off and says where to allow it.
#[test]
fn open_at_login_awaiting_approval_says_where_to_allow_it() -> Result<(), String> {
    use nsh_core::desktop::LoginItemStatus;
    let (_guard, _) = acquire_backend();
    let item = FakeLoginItem::new(LoginItemStatus::Disabled, LoginItemStatus::RequiresApproval);
    let mut app = start_preferences_with_login_item(Some(item.clone()))?;
    wait_open_at_login(&mut app, nsh_core::Checked::False)?;
    app.press("id:open-at-login >> role:switch")?;
    app.wait_for("text:/Login Items or Startup apps/")?;
    wait_open_at_login(&mut app, nsh_core::Checked::False)?;
    assert_eq!(item.sets(), vec![true]);
    Ok(())
}

/// A run without a login item (development, demo) says so and leaves the switch off.
#[test]
fn open_at_login_unavailable_explains_and_stays_off() -> Result<(), String> {
    let (_guard, _) = acquire_backend();
    let mut app = start_preferences_with_login_item(None)?;
    wait_open_at_login(&mut app, nsh_core::Checked::False)?;
    app.press("id:open-at-login >> role:switch")?;
    app.wait_for("text:Only the installed MonControl can open at login")?;
    wait_open_at_login(&mut app, nsh_core::Checked::False)?;
    Ok(())
}

/// The application menu last set.
fn app_menu(app: &Headless) -> Vec<nsh_core::desktop::MenuItem> {
    use nsh_core::{Command, desktop::DesktopCommand};
    app.screen()
        .commands()
        .iter()
        .rev()
        .find_map(|(_, c)| match c {
            Command::Desktop(d) => match &**d {
                DesktopCommand::SetMenu(Some(items)) => Some(items.to_vec()),
                _ => None,
            },
            _ => None,
        })
        .expect("an application menu")
}

/// Its actions as (menu, action).
fn app_menu_actions(app: &Headless) -> Vec<(String, nsh_core::desktop::MenuAction)> {
    use nsh_core::desktop::MenuItem;
    app_menu(app)
        .into_iter()
        .flat_map(|menu| {
            let MenuItem::Submenu { label, items, .. } = menu else { panic!("a top-level item that is no menu") };
            items
                .iter()
                .filter_map(|i| if let MenuItem::Action(a) = i { Some((label.clone(), a.clone())) } else { None })
                .collect::<Vec<_>>()
        })
        .collect()
}

fn choose_app_menu(app: &mut Headless, label: &str) {
    let (_, action) = app_menu_actions(app).into_iter().find(|(_, a)| a.label == label).expect(label);
    assert!(action.enabled, "{label} is disabled");
    app.engine().control().dispatch_event(
        nsh_core::ROOT_ID,
        nsh_core::EventKind::Menu,
        nsh_core::EventPayload::Map(vec![("id", nsh_core::PayloadValue::Number(f64::from(action.id)))]),
    );
}

#[test]
fn the_application_menu_is_complete_in_the_apps_language() -> Result<(), String> {
    let (_guard, _) = acquire_backend();
    for (language, menus) in [
        ("en", ["MonControl", "File", "Edit", "View", "Go", "Window", "Help"]),
        ("zh", ["MonControl", "文件", "编辑", "显示", "前往", "窗口", "帮助"]),
    ] {
        let storage = MemoryStorage::new([("prefs_v1".to_owned(), format!(r#"{{"language":"{language}"}}"#))]);
        let mut app = start_with_storage(Root::of::<App>(), storage, Clock::system());
        app.idle(Duration::from_millis(100))?;
        let actions = app_menu_actions(&app);
        let mut titles: Vec<&str> = actions.iter().map(|(m, _)| m.as_str()).collect();
        titles.dedup();
        assert_eq!(titles, menus);
        for (menu, a) in &actions {
            assert!(!a.label.is_empty(), "an item of {menu} has no label of the app's: {a:?}");
            if language == "zh" {
                assert!(!a.label.is_ascii(), "{menu} > {} is not translated", a.label);
            }
        }
        let go: Vec<_> = actions.iter().filter(|(m, _)| m == menus[4]).map(|(_, a)| a).collect();
        assert!(go.len() >= 8 && go.iter().all(|a| a.shortcut.is_some()), "every page has its shortcut");
        assert_eq!(go.iter().filter(|a| a.checked == Some(true)).count(), 1, "the page shown is checked");
    }
    Ok(())
}

#[test]
fn application_menu_commands_open_the_window_on_their_page() -> Result<(), String> {
    let (_guard, backend) = acquire_backend();
    // Existing preferences: the app starts in the tray, with no window.
    let mut app = start_with_storage(Root::of::<App>(), en_storage(None), Clock::system());
    assert!(app.window_ids()?.is_empty());
    // The first read saves User's copy, which enables Back up and rebuilds the menu. NSH gives the
    // rebuilt items new ids and drops a choice of an old one, so choose only after that.
    let deadline = std::time::Instant::now() + Duration::from_secs(30);
    while !app_menu_actions(&app).iter().any(|(_, a)| a.label == "Back up profiles…" && a.enabled) {
        assert!(std::time::Instant::now() < deadline, "Back up is never enabled");
        app.idle(Duration::from_millis(20))?;
    }
    choose_app_menu(&mut app, "Gaming Features");
    app.wait_for("id:alarm_clock_preset")?;
    assert_eq!(app.window_ids()?, vec!["main".to_owned()]);
    let checked =
        |app: &Headless| app_menu_actions(app).into_iter().find(|(_, a)| a.checked == Some(true)).map(|(_, a)| a.label);
    app.idle(Duration::from_millis(100))?;
    assert_eq!(checked(&app).as_deref(), Some("Gaming Features"));

    // User's own copy was saved by the first read: Back up opens its preview on Modes, once.
    choose_app_menu(&mut app, "Back up profiles…");
    app.wait_for("text:Choose modes to back up")?;
    assert_eq!(checked(&app).as_deref(), Some("Modes"));
    app.press("role:button[Cancel]")?;
    app.wait_for_gone("text:Choose modes to back up", Duration::from_secs(3))?;
    choose_app_menu(&mut app, "Overview");
    app.wait_for("id:overview-oled_care")?;
    choose_app_menu(&mut app, "Modes");
    app.wait_for("id:tab-user")?;
    app.idle(Duration::from_millis(200))?;
    assert!(!app.shows("Choose modes to back up"), "a command taken once does not come back");

    // Import and Restore each ask for their file once (nothing is picked).
    app.on_open_dialog(vec![])?;
    for (asked, item) in ["Import Gaming Intelligence profiles…", "Restore profiles…"].into_iter().enumerate() {
        choose_app_menu(&mut app, item);
        app.wait_until("the file dialog", Duration::from_secs(3), |s| s.file_requests().len() == asked + 1)?;
        app.idle(Duration::from_millis(200))?;
        assert_eq!(app.screen().file_requests().len(), asked + 1, "{item} asks once");
    }

    choose_app_menu(&mut app, "MonControl Website");
    app.wait_until("the website opened", Duration::from_secs(3), |s| {
        s.opened_urls() == ["https://github.com/gcnwm/moncontrol"]
    })?;
    assert_eq!(backend.write_count(), 0, "the menu writes nothing to the monitor");
    Ok(())
}

/// Preferences with the diagnostic report just asked for.
fn open_report() -> Result<Headless, String> {
    let mut app = start_with_storage(windowed_root::<MainPreview>(), en_storage(None), Clock::system());
    app.press("role:button[Preferences]")?;
    app.press("id:diagnostic-report")?;
    app.wait_for("text:/^Nothing is sent/")?;
    Ok(app)
}

fn report_text(app: &mut Headless) -> Result<String, String> {
    app.wait_for("id:diagnostic-text")?;
    Ok(app.screen().input_text("id:diagnostic-text")?.unwrap_or_default().to_string())
}

/// Nothing was sent to the monitor but the probe's reads, all from its list.
fn only_read(backend: &FakeBackend) {
    assert_eq!(backend.write_count(), 0);
    assert!(backend.calls.lock().unwrap().iter().all(|c| *c == "read"));
    let reads = moncontrol_protocol::short::READS;
    assert!(
        backend.probed.lock().unwrap().iter().all(|(_, ids)| ids.iter().all(|id| reads.iter().any(|r| r.id == *id)))
    );
}

#[test]
fn a_diagnostic_report_is_shown_whole_then_copied_saved_and_never_sent() -> Result<(), String> {
    let (_guard, backend) = acquire_backend();
    let mut app = open_report()?;
    let report = report_text(&mut app)?;
    for line in [
        "In the app:   MSI MPG 322UR QD-OLED X24, mode user",
        "USB:          1462:3FA4 interface 0",
        "Model index:  142",
        "Supported:    MSI MPG 322UR QD-OLED X24",
        "Read:         98 commands",
        "== Recent changes ==",
        "== App log ==",
    ] {
        assert!(report.contains(line), "{line}: {report}");
    }
    for secret in ["/fake/x24-0", "SN001"] {
        assert!(!report.contains(secret), "{secret}: {report}");
    }

    app.press("role:button[Copy]")?;
    app.wait_for("text:Copied")?;
    assert_eq!(app.screen().clipboard(), Some(report.as_str()), "the copy is the text on screen");

    let dir = TempDir::new("diagnostic-report");
    let path = dir.0.join("report.txt");
    app.on_save_dialog(Some(path.clone()))?;
    app.press("role:button[Save…]")?;
    app.wait_for("text:Saved")?;
    assert_eq!(std::fs::read_to_string(&path).map_err(|e| e.to_string())?, report);
    app.on_save_dialog(Some(dir.0.join("missing").join("report.txt")))?;
    app.press("role:button[Save…]")?;
    app.wait_for("text:/^Couldn't save: /")?;

    assert!(app.screen().opened_urls().is_empty(), "nothing opens by itself");
    app.press("role:button[Open GitHub issue]")?;
    app.idle(Duration::from_millis(100))?;
    assert_eq!(
        app.screen().opened_urls(),
        ["https://github.com/gcnwm/moncontrol/issues/new/choose"],
        "nothing from the report in the URL"
    );

    app.press_key("escape")?;
    app.wait_for_gone("id:diagnostic-text", Duration::from_secs(3))?;
    only_read(&backend);
    Ok(())
}

#[test]
fn a_diagnostic_report_covers_missing_unknown_and_failing_monitors() -> Result<(), String> {
    let (_guard, backend) = acquire_backend();
    // A monitor MonControl doesn't support.
    backend.probe_index.store(112, Ordering::SeqCst);
    let report = report_text(&mut open_report()?)?;
    assert!(report.contains("Model index:  112\nSupported:    no\n"), "{report}");

    // The probe fails after its first batch.
    backend.probed.lock().unwrap().clear();
    *backend.probe_error.lock().unwrap() = Some(DeviceError::Hid("lost /fake/x24-0".into()));
    let report = report_text(&mut open_report()?)?;
    assert!(report.contains("Read:         3 commands"), "{report}");
    assert!(report.contains("Stopped early: lost <removed>\n"), "{report}");
    assert_eq!(backend.probed.lock().unwrap().len(), 2, "no more reads after the failure");

    // No monitor at all.
    backend.probed.lock().unwrap().clear();
    backend.candidates.lock().unwrap().clear();
    *backend.read_error.lock().unwrap() = Some(DeviceError::NotFound);
    let report = report_text(&mut open_report()?)?;
    assert!(report.contains("In the app:   none (last error: no monitor found)"), "{report}");
    assert!(report.contains("No MSI monitor found."), "{report}");
    assert!(backend.probed.lock().unwrap().is_empty());
    only_read(&backend);
    Ok(())
}

#[test]
fn closing_the_diagnostic_report_stops_its_probe() -> Result<(), String> {
    let (_guard, backend) = acquire_backend();
    let gate = Arc::new(Gate::new());
    *backend.probe_gate.lock().unwrap() = Some(gate.clone());
    let mut app = open_report()?;
    assert!(gate.wait_until_entered(Duration::from_secs(3)));
    app.wait_for("text:Reading the monitor: 0 of 98")?;
    assert!(!app.screen().enabled("role:button[Copy]")?, "nothing to copy yet");
    app.press("role:button[Close]")?;
    app.wait_for_gone("text:/^Nothing is sent/", Duration::from_secs(3))?;
    gate.release();
    app.idle(Duration::from_millis(300))?;
    assert_eq!(backend.probed.lock().unwrap().len(), 1, "only the batch already under way");
    Ok(())
}

#[test]
fn a_diagnostic_report_lists_recent_writes_with_their_read_back() -> Result<(), String> {
    let (_guard, backend) = acquire_backend();
    *backend.mismatch_once.lock().unwrap() = Some(vec![72]);
    let mut app = start_with_storage(windowed_root::<MainPreview>(), en_storage(None), Clock::system());
    app.press("id:nav-modes")?;
    app.wait_for("id:brightness")?;
    let thumb = app.screen().press_target("role:adjustable[Brightness]")?.ok_or("no brightness thumb")?;
    for _ in 0..2 {
        let writes = backend.write_count();
        app.engine().control().dispatch_event(
            thumb,
            nsh_core::EventKind::AccessibilityAction,
            nsh_core::EventPayload::Map(vec![("actionName", nsh_core::PayloadValue::Str("increment".into()))]),
        );
        app.wait_until("the write", Duration::from_secs(3), |_| backend.write_count() > writes)?;
        app.idle(Duration::from_millis(1500))?;
    }
    app.press("role:button[Preferences]")?;
    app.press("id:diagnostic-report")?;
    let report = report_text(&mut app)?;
    let changes = report.split("== Recent changes ==").nth(1).unwrap_or_default();
    assert!(changes.contains("set brightness = 71: read back differently at offsets [72]"), "{report}");
    assert!(changes.contains("set brightness = 72: read back as sent"), "{report}");
    Ok(())
}

#[test]
fn a_diagnostic_report_lists_panel_protect_and_reminder_replies() -> Result<(), String> {
    let (_guard, backend) = acquire_backend();
    let mut app = start_with_storage(windowed_root::<MainPreview>(), en_storage(None), Clock::system());
    app.press("id:nav-dashboard")?;
    app.on_dialog(|_| DialogAnswer::Press("Cancel".to_owned()));
    backend.push_event(DaemonEvent::ReminderDue(make_pending(7, ReminderEvent::ShortTime)));
    app.wait_for("id:pending-reminder-banner-7")?;
    app.press("id:pending-reminder-banner-7 >> text:Review reminder")?;
    app.wait_for("text:Panel Protect reminder canceled")?;

    app.on_dialog(|_| DialogAnswer::Press("Start cleaning".to_owned()));
    *backend.protect_error_once.lock().unwrap() = Some(DeviceError::Hid("lost /fake/x24-0".into()));
    app.press("role:button[Clean screen]")?;
    app.wait_for("text:lost /fake/x24-0")?;
    app.idle(Duration::from_millis(300))?;
    app.press("role:button[Clean screen]")?;
    app.wait_until("Panel Protect sent", Duration::from_secs(3), |_| backend.write_count() == 1)?;
    app.press("role:button[Preferences]")?;
    app.press("id:diagnostic-report")?;
    let report = report_text(&mut app)?;
    for line in [
        "start Panel Protect: failed: lost <removed>",
        "start Panel Protect: sent",
        "answer the Panel Protect reminder: Cancel: sent, accepted",
    ] {
        assert!(report.contains(&format!("{line}\n")), "{line}: {report}");
    }
    Ok(())
}

/// A read-only MPG 271QRX QD-OLED in User mode, brightness and contrast 70, with `hdr`'s answer.
fn short_monitor(backend: &FakeBackend, hdr: &[u8; 3]) {
    short_monitor_of(backend, moncontrol_protocol::short_models::ShortModel::Mpg271qrx, hdr);
}

fn short_monitor_of(backend: &FakeBackend, m: moncontrol_protocol::short_models::ShortModel, hdr: &[u8; 3]) {
    let mut values = b"5b00150V21\r".to_vec();
    for &id in m.reads(Some(21)) {
        values.extend(b"5b");
        values.extend(&moncontrol_protocol::short::by_id(id).unwrap().query[2..7]);
        values.extend(match id {
            16 | 17 => b"070",
            83 => hdr,
            _ => b"000",
        });
        values.push(b'\r');
    }
    *backend.model.lock().unwrap() = ModelId::Short(m);
    *backend.state.lock().unwrap() = (values, Vec::new());
}

fn experimental_storage(on: bool) -> Arc<MemoryStorage> {
    let models = if on { r#"["mpg271qrx_qd_oled"]"# } else { "[]" };
    MemoryStorage::new([("prefs_v1".to_owned(), format!(r#"{{"language":"en","experimental_models":{models}}}"#))])
}

fn step_up(app: &mut Headless, id: &str) -> Result<(), String> {
    let slider = app.screen().press_target(&format!("id:{id} >> role:adjustable"))?.ok_or("no slider")?;
    app.engine().control().dispatch_event(
        slider,
        nsh_core::EventKind::AccessibilityAction,
        nsh_core::EventPayload::Map(vec![("actionName", nsh_core::PayloadValue::Str("increment".into()))]),
    );
    app.idle(Duration::from_millis(100)).map(|_| ())
}

#[test]
fn experimental_writes_wait_for_a_confirmed_warning() -> Result<(), String> {
    let (_guard, backend) = acquire_backend();
    short_monitor(&backend, b"000");
    let storage = experimental_storage(false);
    let mut app = start_with_storage(windowed_root::<MainPreview>(), storage.clone(), Clock::system());
    app.press("id:nav-modes")?;
    app.wait_for("id:brightness >> text:70")?;
    assert_eq!(app.screen().count("role:adjustable")?, 0, "off by default");

    app.press("id:nav-preferences")?;
    app.on_dialog(|d| {
        assert!(
            d.message
                .as_deref()
                .is_some_and(|m| m.contains("MPG 271QRX") && !m.contains("OLED") && m.contains("never changed")),
            "{:?}",
            d.message
        );
        DialogAnswer::Press("Cancel".to_owned())
    });
    app.press("id:experimental-writes >> role:switch")?;
    app.idle(Duration::from_millis(200))?;
    app.press("id:nav-modes")?;
    app.wait_for("id:brightness >> text:70")?;
    assert_eq!(app.screen().count("role:adjustable")?, 0, "canceled");

    app.press("id:nav-preferences")?;
    app.on_dialog(|_| DialogAnswer::Press("Turn on".to_owned()));
    app.press("id:experimental-writes >> role:switch")?;
    app.idle(Duration::from_millis(200))?;
    app.press("id:nav-modes")?;
    app.wait_for("id:brightness >> role:adjustable")?;
    assert_eq!(app.screen().count("role:adjustable")?, 2, "brightness and contrast only");
    assert!(backend.experiments.lock().unwrap().is_empty());

    step_up(&mut app, "brightness")?;
    app.wait_until("one write", Duration::from_secs(3), |_| backend.experiments.lock().unwrap().len() == 1)?;
    app.wait_for("id:brightness >> text:71")?;
    assert_eq!(*backend.experiments.lock().unwrap(), [("brightness".to_owned(), 71)]);
    assert_eq!(backend.write_count(), 0, "the combined-report path is never used");

    app.press("role:button[Preferences]")?;
    app.press("id:diagnostic-report")?;
    let report = report_text(&mut app)?;
    assert!(
        report.contains(
            "experimental: set brightness = 71 in mode user: was 70, acknowledged, read back 71, as expected\n"
        ),
        "{report}"
    );
    assert!(report.contains("mode user, experimental writes on\n"), "{report}");
    Ok(())
}

#[test]
fn an_experiment_that_goes_wrong_turns_itself_off() -> Result<(), String> {
    for (experiment, found) in [
        (Experiment::Ignored, "text:/Sent 71, but the monitor reads 70/"),
        (Experiment::Unverified, "id:brightness >> text:71"),
    ] {
        let (_guard, backend) = acquire_backend();
        short_monitor(&backend, b"000");
        *backend.experiment.lock().unwrap() = experiment;
        let mut app = start_with_storage(windowed_root::<MainPreview>(), experimental_storage(true), Clock::system());
        app.press("id:nav-modes")?;
        app.wait_for("id:brightness >> role:adjustable")?;
        step_up(&mut app, "brightness")?;
        app.wait_for("text:/Trying changes is now off/")?;
        app.wait_for_gone("role:adjustable", Duration::from_secs(3))?;
        app.wait_for(found)?;
        assert_eq!(backend.experiments.lock().unwrap().len(), 1, "never resent");
        app.press("id:nav-preferences")?;
        app.press("id:diagnostic-report")?;
        let report = report_text(&mut app)?;
        let line = if experiment == Experiment::Ignored {
            "read back 70, NOT as expected: Brightness"
        } else {
            "sent, but not read back: no answer"
        };
        assert!(report.contains(line), "{report}");
        drop(app);
    }
    Ok(())
}

#[test]
fn experimental_writes_need_hdr_known_and_off() -> Result<(), String> {
    for (hdr, reason) in
        [(b"001", "Not available while HDR is on."), (b"009", "The monitor doesn't report its HDR state.")]
    {
        let (_guard, backend) = acquire_backend();
        short_monitor(&backend, hdr);
        let mut app = start_with_storage(windowed_root::<MainPreview>(), experimental_storage(true), Clock::system());
        app.press("id:nav-modes")?;
        app.wait_for(&format!("id:brightness >> text:{reason}"))?;
        assert!(app.screen().press_target("id:brightness >> role:adjustable")?.is_none(), "disabled");
        assert!(step_up(&mut app, "brightness").is_err());
        assert!(backend.experiments.lock().unwrap().is_empty());
        drop(app);
    }
    Ok(())
}

#[test]
fn experimental_writes_need_a_recognized_mode() -> Result<(), String> {
    let (_guard, backend) = acquire_backend();
    short_monitor(&backend, b"000");
    let mode = moncontrol_protocol::short::by_id(50).unwrap().query;
    backend.state.lock().unwrap().0.as_chunks_mut::<11>().0.iter_mut().find(|c| c[2..7] == mode[2..7]).unwrap()[7..10]
        .copy_from_slice(b"999");
    let mut app = start_with_storage(windowed_root::<MainPreview>(), experimental_storage(true), Clock::system());
    app.press("id:nav-modes")?;
    app.wait_for("id:brightness >> text:The monitor's current mode isn't recognized.")?;
    assert!(step_up(&mut app, "brightness").is_err(), "disabled");
    assert!(backend.experiments.lock().unwrap().is_empty());
    Ok(())
}

/// Gaming Intelligence never reads HDR from the MPG27C, so the switch could never work there. The
/// MPG341CQR, as old, reports it.
#[test]
fn only_models_that_report_hdr_are_offered_experimental_writes() -> Result<(), String> {
    use moncontrol_protocol::short_models::ShortModel;
    for (model, offered) in [(ShortModel::Mpg27c, 0), (ShortModel::Mpg341cqr, 1)] {
        let (_guard, backend) = acquire_backend();
        short_monitor_of(&backend, model, b"000");
        let mut app = start_with_storage(windowed_root::<MainPreview>(), en_storage(None), Clock::system());
        app.press("id:nav-preferences")?;
        app.wait_for("id:diagnostic-report")?;
        assert_eq!(app.screen().count("id:experimental-writes")?, offered, "{model:?}");
        drop(app);
    }
    Ok(())
}

/// Combined-report models rewrite 256 bytes on every change: they are never offered this.
#[test]
fn other_models_are_not_offered_experimental_writes() -> Result<(), String> {
    let (_guard, backend) = acquire_backend();
    *backend.model.lock().unwrap() = ModelId::Mpg271qrQdOledX50;
    *backend.state.lock().unwrap() = fixtures::mpg271qr_qd_oled_x50();
    let mut app = start_with_storage(windowed_root::<MainPreview>(), en_storage(None), Clock::system());
    app.press("id:nav-preferences")?;
    app.wait_for("id:diagnostic-report")?;
    assert_eq!(app.screen().count("id:experimental-writes")?, 0);
    Ok(())
}
