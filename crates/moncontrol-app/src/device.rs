//! The device layer: every call is blocking and runs inside `blocking(..)`. Writes always go
//! through the embedded `moncontrol-daemon` -> `moncontrol-protocol` planners
//! (`ModelId::plan_set` / `plan_switch_mode`) and are verified by re-reading; there is no
//! byte-level path.

use moncontrol_daemon::{
    DaemonConfig, DaemonDeviceRead, DaemonError, DaemonEvent, DaemonHandle, DaemonHost,
    DaemonPlanOutcome, IpcStartError, PlanExecResult,
};
use moncontrol_protocol::model::ModelId;
use moncontrol_protocol::plan::Refusal;
use moncontrol_protocol::profiles::ModeProfile;
use moncontrol_protocol::reminder::{ReminderEvent, ReminderReply};
use std::sync::{mpsc, Arc, Mutex, RwLock};

#[derive(Debug, Clone, PartialEq)]
pub struct DeviceRead {
    pub path: String,
    pub serial: Option<String>,
    pub model: ModelId,
    pub values: Vec<u8>,
    pub status: Vec<u8>,
    pub hdr: bool,
    pub product: Option<String>,
}

/// Pinned monitor identity preserved across display, confirmation, and write dispatch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceTarget {
    pub path: String,
    pub serial: Option<String>,
}

impl DeviceRead {
    pub fn target(&self) -> DeviceTarget {
        DeviceTarget {
            path: self.path.clone(),
            serial: self.serial.clone(),
        }
    }
}

impl From<DaemonDeviceRead> for DeviceRead {
    fn from(r: DaemonDeviceRead) -> Self {
        Self {
            path: r.path,
            serial: r.serial,
            model: r.model,
            values: r.values,
            status: r.status,
            hdr: r.hdr,
            product: r.product,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum WriteOutcome {
    Applied(DeviceRead),
    NoChange(DeviceRead),
    Mismatch { read: DeviceRead, offsets: Vec<usize> },
}

#[derive(Debug, Clone, PartialEq)]
pub enum DeviceError {
    NotFound,
    MultipleDevices(usize),
    Busy,
    Timeout,
    Unsupported,
    StaleReminder,
    InvalidReply(String),
    Hid(String),
    Refused(Refusal),
}

impl From<DaemonError> for DeviceError {
    fn from(e: DaemonError) -> Self {
        match e {
            DaemonError::NotFound { .. } => DeviceError::NotFound,
            DaemonError::MultipleDevices { devices } => DeviceError::MultipleDevices(devices.len()),
            DaemonError::Busy { .. } => DeviceError::Busy,
            DaemonError::Timeout { .. } => DeviceError::Timeout,
            DaemonError::Unsupported { .. } => DeviceError::Unsupported,
            DaemonError::StaleReminder { .. } => DeviceError::StaleReminder,
            DaemonError::InvalidReply { message } => DeviceError::InvalidReply(message),
            DaemonError::Refused(r) => DeviceError::Refused(r),
            other => DeviceError::Hid(other.to_string()),
        }
    }
}

impl From<Refusal> for DeviceError {
    fn from(r: Refusal) -> Self {
        DeviceError::Refused(r)
    }
}

pub trait DeviceBackend: Send + Sync + 'static {
    fn read(&self) -> Result<DeviceRead, DeviceError>;
    fn set(
        &self,
        target: Option<&DeviceTarget>,
        id: &str,
        value: i32,
        confirm: bool,
    ) -> Result<WriteOutcome, DeviceError>;
    fn switch_mode(
        &self,
        target: Option<&DeviceTarget>,
        profile: &ModeProfile,
        confirm: bool,
    ) -> Result<WriteOutcome, DeviceError>;
    fn panel_protect(&self, target: Option<&DeviceTarget>) -> Result<(), DeviceError>;
    /// Whether this app instance exclusively owns the local daemon IPC endpoint.
    ///
    /// Reminder polling requires IPC ownership so a secondary instance cannot compete on
    /// consume-on-read Panel Protect reminders.
    fn is_ipc_owner(&self) -> bool {
        true
    }
    fn set_reminders_enabled(&self, enabled: bool) -> Result<(), DeviceError>;
    /// Stop future reminder polling without clearing any already-consumed pending reminder.
    fn pause_reminder_polling(&self) -> Result<(), DeviceError> {
        self.set_reminders_enabled(false)
    }
    fn reply_reminder(
        &self,
        id: u64,
        device_path: &str,
        event: ReminderEvent,
        reply: ReminderReply,
    ) -> Result<bool, DeviceError>;
    fn dismiss_reminder(&self, id: u64) -> Result<(), DeviceError>;
    fn next_event(&self) -> Option<DaemonEvent>;
    fn shutdown(&self);
}

enum DaemonState {
    Unstarted,
    Running(Arc<DaemonHost>),
    Stopped,
}

/// Real device backend hosting `moncontrol_daemon::DaemonHost` in-process.
///
/// The daemon owns the single dedicated HID worker thread (preserving macOS `IOHIDManager`
/// run-loop thread affinity), the opt-in Panel Protect reminder state machine, and the local
/// owner-private IPC server for `moncontrol` CLI routing.
pub struct DaemonBackend {
    state: Mutex<DaemonState>,
    event_tx: Mutex<Option<mpsc::Sender<DaemonEvent>>>,
    event_rx: Mutex<mpsc::Receiver<DaemonEvent>>,
}

impl Default for DaemonBackend {
    fn default() -> Self {
        Self::new()
    }
}

impl DaemonBackend {
    pub fn new() -> Self {
        let (event_tx, event_rx) = mpsc::channel();
        Self {
            state: Mutex::new(DaemonState::Unstarted),
            event_tx: Mutex::new(Some(event_tx)),
            event_rx: Mutex::new(event_rx),
        }
    }

    fn handle(&self) -> Result<DaemonHandle, DeviceError> {
        let mut guard = self.state.lock().unwrap_or_else(|p| p.into_inner());
        match &*guard {
            DaemonState::Running(host) => return Ok(host.handle()),
            DaemonState::Stopped => {
                return Err(DeviceError::Hid("embedded daemon is shut down".into()));
            }
            DaemonState::Unstarted => {}
        }

        let Some(tx) = self
            .event_tx
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
        else {
            *guard = DaemonState::Stopped;
            return Err(DeviceError::Hid("embedded daemon is shut down".into()));
        };

        let make_cb = |sender: mpsc::Sender<DaemonEvent>| move |ev: DaemonEvent| {
            let _ = sender.send(ev);
        };

        let host = match DaemonHost::start_hid(DaemonConfig::default(), make_cb(tx.clone())) {
            Ok(host) => host,
            Err(err) => {
                match &err {
                    IpcStartError::AlreadyRunning => {
                        log::warn!(
                            "local IPC endpoint already in use ({err}); continuing without IPC server or reminder polling"
                        );
                    }
                    IpcStartError::Io(io_err) => {
                        log::warn!(
                            "failed to start local IPC server ({io_err}); continuing without IPC server or reminder polling"
                        );
                    }
                }
                let fallback = DaemonConfig {
                    enable_ipc: false,
                    allow_reminders: false,
                    ..DaemonConfig::default()
                };
                DaemonHost::start_hid(fallback, make_cb(tx))
                    .map_err(|e| DeviceError::Hid(format!("failed to start embedded daemon: {e}")))?
            }
        };

        let host = Arc::new(host);
        let handle = host.handle();
        *guard = DaemonState::Running(host);
        Ok(handle)
    }
}

fn outcome_from_daemon(o: DaemonPlanOutcome) -> Result<WriteOutcome, DeviceError> {
    let read: DeviceRead = o
        .read
        .ok_or_else(|| DeviceError::Hid("daemon returned plan outcome without snapshot".into()))?
        .into();
    match o.result {
        PlanExecResult::Verified => Ok(WriteOutcome::Applied(read)),
        PlanExecResult::NoChange => Ok(WriteOutcome::NoChange(read)),
        PlanExecResult::Mismatch => Ok(WriteOutcome::Mismatch {
            read,
            offsets: o.mismatched,
        }),
        PlanExecResult::DryRun => Err(DeviceError::Hid(
            "unexpected dry-run outcome for applied write".into(),
        )),
    }
}

impl DeviceBackend for DaemonBackend {
    fn read(&self) -> Result<DeviceRead, DeviceError> {
        let read = self.handle()?.read(None)?;
        Ok(read.into())
    }

    fn set(
        &self,
        target: Option<&DeviceTarget>,
        id: &str,
        value: i32,
        confirm: bool,
    ) -> Result<WriteOutcome, DeviceError> {
        let path = target.map(|t| t.path.as_str());
        let serial = target.and_then(|t| t.serial.as_deref());
        let outcome = self
            .handle()?
            .plan_set(path, serial, id, value, confirm, true)?;
        outcome_from_daemon(outcome)
    }

    fn switch_mode(
        &self,
        target: Option<&DeviceTarget>,
        profile: &ModeProfile,
        confirm: bool,
    ) -> Result<WriteOutcome, DeviceError> {
        let path = target.map(|t| t.path.as_str());
        let serial = target.and_then(|t| t.serial.as_deref());
        let outcome = self
            .handle()?
            .plan_switch_mode(path, serial, profile.clone(), confirm, true)?;
        outcome_from_daemon(outcome)
    }

    fn panel_protect(&self, target: Option<&DeviceTarget>) -> Result<(), DeviceError> {
        let path = target.map(|t| t.path.as_str());
        let serial = target.and_then(|t| t.serial.as_deref());
        let raw = self.handle()?.panel_protect_manual(path, serial)?;
        log::info!("panel protect sent; first input report: {raw:02X?}");
        Ok(())
    }

    fn is_ipc_owner(&self) -> bool {
        self.handle().map(|h| h.is_ipc_owner()).unwrap_or(false)
    }

    fn set_reminders_enabled(&self, enabled: bool) -> Result<(), DeviceError> {
        self.handle()?.set_reminders_enabled(enabled)?;
        Ok(())
    }

    fn pause_reminder_polling(&self) -> Result<(), DeviceError> {
        self.handle()?.pause_reminder_polling()?;
        Ok(())
    }

    fn reply_reminder(
        &self,
        id: u64,
        device_path: &str,
        event: ReminderEvent,
        reply: ReminderReply,
    ) -> Result<bool, DeviceError> {
        let outcome = self
            .handle()?
            .reply_reminder(id, device_path, event, reply)?;
        Ok(outcome.accepted)
    }

    fn dismiss_reminder(&self, id: u64) -> Result<(), DeviceError> {
        let _ = self.handle()?.dismiss_reminder(id)?;
        Ok(())
    }

    fn next_event(&self) -> Option<DaemonEvent> {
        // Ensure the embedded daemon (and its local IPC server) is running before waiting.
        if self.handle().is_err() {
            return None;
        }
        let rx = self.event_rx.lock().unwrap_or_else(|p| p.into_inner());
        rx.recv().ok()
    }

    fn shutdown(&self) {
        let running = {
            let mut guard = self.state.lock().unwrap_or_else(|p| p.into_inner());
            let prev = std::mem::replace(&mut *guard, DaemonState::Stopped);
            match prev {
                DaemonState::Running(host) => Some(host),
                DaemonState::Unstarted | DaemonState::Stopped => None,
            }
        };
        if let Some(host) = running {
            host.shutdown();
        }
        let _ = self
            .event_tx
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .take();
    }
}

static BACKEND: RwLock<Option<Arc<dyn DeviceBackend>>> = RwLock::new(None);

/// Replace the device backend for the whole process (tests use a fake one).
pub fn set_backend(backend: Arc<dyn DeviceBackend>) {
    *BACKEND.write().expect("backend lock") = Some(backend);
}

/// The backend in use: the one set with [`set_backend`], else [`DaemonBackend`].
pub fn backend() -> Arc<dyn DeviceBackend> {
    if let Some(b) = BACKEND.read().expect("backend lock").as_ref() {
        return b.clone();
    }
    let mut slot = BACKEND.write().expect("backend lock");
    slot.get_or_insert_with(|| Arc::new(DaemonBackend::new()))
        .clone()
}
