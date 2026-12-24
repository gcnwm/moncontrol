//! The device layer: every call is blocking and runs inside `blocking(..)`. Writes always go
//! through the embedded `moncontrol-daemon` -> `moncontrol-protocol` planners
//! (`ModelId::plan_set` / `plan_switch_mode`) and are verified by re-reading; there is no
//! byte-level path.

use moncontrol_daemon::{
    DaemonConfig, DaemonDeviceRead, DaemonError, DaemonEvent, DaemonHandle, DaemonHost, DaemonPlanOutcome,
    ExperimentalFailure, ExperimentalWrite, HardwareTransport, HidTransport, IpcClient, IpcClientError,
    IpcConnectError, IpcEndpoint, IpcStartError, PlanExecResult, ProbeBatch, ProbeCandidate, Request, Response,
    WatchMode,
};
use moncontrol_protocol::model::ModelId;
use moncontrol_protocol::plan::{Refusal, Reviewed};
use moncontrol_protocol::profiles::ModeProfile;
use moncontrol_protocol::reminder::{ReminderEvent, ReminderReply};
use std::sync::{Arc, Mutex, RwLock, mpsc};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InstanceClaim {
    Primary,
    Secondary { activated: bool },
    DegradedNoIpc,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActivateOutcome {
    Activated,
    RunningOtherVersion,
    NotRunning,
    Failed,
}

/// Release builds never honor the debug demo environment.
pub fn is_demo_mode() -> bool {
    #[cfg(debug_assertions)]
    {
        std::env::var_os("MONCONTROL_DEMO_SNAPSHOT").is_some()
    }
    #[cfg(not(debug_assertions))]
    {
        false
    }
}

pub fn try_activate_endpoint(endpoint: &IpcEndpoint) -> ActivateOutcome {
    activate_endpoint_with_timeout(endpoint, Duration::from_secs(2))
}

fn activate_endpoint_with_timeout(endpoint: &IpcEndpoint, timeout: Duration) -> ActivateOutcome {
    #[cfg(windows)]
    {
        use windows_sys::Win32::UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow};
        // SAFETY: Grants the existing app permission to focus its own window; no pointers.
        unsafe {
            AllowSetForegroundWindow(ASFW_ANY);
        }
    }
    let mut client = match IpcClient::connect_with_timeout(endpoint, timeout) {
        Ok(client) => client,
        Err(IpcConnectError::NotRunning) => return ActivateOutcome::NotRunning,
        Err(err) => {
            log::debug!("could not connect to existing app: {err}");
            return ActivateOutcome::Failed;
        }
    };
    match client.request(Request::Activate) {
        Ok(Response::Activated) => ActivateOutcome::Activated,
        Err(IpcClientError::Daemon(DaemonError::VersionMismatch { .. } | DaemonError::InvalidRequest { .. })) => {
            ActivateOutcome::RunningOtherVersion
        }
        other => {
            log::debug!("existing app activation failed: {other:?}");
            ActivateOutcome::Failed
        }
    }
}

pub fn try_activate_existing_default() -> bool {
    matches!(
        try_activate_endpoint(&moncontrol_daemon::default_endpoint()),
        ActivateOutcome::Activated | ActivateOutcome::RunningOtherVersion
    )
}

#[derive(Debug, Clone, PartialEq)]
pub struct DeviceRead {
    pub path: String,
    pub serial: Option<String>,
    pub model: ModelId,
    pub values: Vec<u8>,
    pub status: Vec<u8>,
    pub hdr: Option<bool>,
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
        DeviceTarget { path: self.path.clone(), serial: self.serial.clone() }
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

/// An experimental write to a read-only model that was read back.
#[derive(Debug, Clone, PartialEq)]
pub struct ExperimentalSet {
    pub write: ExperimentalWrite,
    /// The whole state afterwards, unless that read failed.
    pub read: Option<DeviceRead>,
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
    /// A write was sent but its stable read-back failed: the monitor's state is unknown.
    Unverified(String),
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
            e @ DaemonError::PostWriteRead { .. } => DeviceError::Unverified(e.to_string()),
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
    fn claim_instance(&self) -> InstanceClaim {
        InstanceClaim::Primary
    }
    fn set_watch_mode(&self, _mode: WatchMode) -> Result<(), DeviceError> {
        Ok(())
    }
    fn probe_devices(&self) -> Result<(), DeviceError> {
        Ok(())
    }
    /// Devices a diagnostic report may probe, including monitors no model supports.
    fn probe_candidates(&self) -> Result<Vec<ProbeCandidate>, DeviceError>;
    /// Read one batch of a probe, by `CommandType`. Reads only.
    fn probe(&self, path: &str, ids: &[u16], pause: bool) -> Result<ProbeBatch, DeviceError>;
    fn read(&self) -> Result<DeviceRead, DeviceError>;
    fn set(
        &self,
        target: Option<&DeviceTarget>,
        id: &str,
        value: i32,
        reviewed: Option<&Reviewed>,
    ) -> Result<WriteOutcome, DeviceError>;
    fn switch_mode(
        &self,
        target: Option<&DeviceTarget>,
        profile: &ModeProfile,
        reviewed: Option<&Reviewed>,
    ) -> Result<WriteOutcome, DeviceError>;
    /// Try setting `id` of a read-only short-command model (development builds only). `model`
    /// is the one it was turned on for, `from_mode` the picture mode the user saw.
    fn experimental_set(
        &self,
        _target: &DeviceTarget,
        _model: ModelId,
        _id: &str,
        _value: i32,
        _from_mode: &str,
    ) -> Result<ExperimentalSet, DeviceError> {
        Err(DeviceError::Unsupported)
    }
    fn panel_protect(&self, target: Option<&DeviceTarget>) -> Result<(), DeviceError>;
    /// Whether this backend's reads are a real monitor whose current mode the store may back up
    /// into the saved profiles (auto-backup). The debug demo monitor is not: its captured state
    /// must never replace the user's saved copies.
    fn backs_up_profiles(&self) -> bool {
        true
    }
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
    Secondary { activated: bool },
    Stopped,
}

type StartHost = dyn Fn(DaemonConfig, mpsc::Sender<DaemonEvent>) -> Result<DaemonHost, IpcStartError> + Send + Sync;

/// Real device backend hosting `moncontrol_daemon::DaemonHost` in-process.
///
/// The daemon owns the single dedicated HID worker thread (preserving macOS `IOHIDManager`
/// run-loop thread affinity), the opt-in Panel Protect reminder state machine, and the local
/// owner-private IPC server for `moncontrol` CLI routing.
pub struct DaemonBackend {
    state: Mutex<DaemonState>,
    config: DaemonConfig,
    start_host: Box<StartHost>,
    start_lock: Mutex<()>,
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
        Self::with_config_and_transport(DaemonConfig::default(), HidTransport::default)
    }

    /// Supply a fake transport and isolated endpoint without ever opening real hardware.
    pub fn with_config_and_transport<F, T>(config: DaemonConfig, make_transport: F) -> Self
    where
        F: Fn() -> T + Send + Sync + 'static,
        T: HardwareTransport,
    {
        let (event_tx, event_rx) = mpsc::channel();
        Self {
            state: Mutex::new(DaemonState::Unstarted),
            config,
            start_host: Box::new(move |config, sender| {
                DaemonHost::start(config, make_transport(), move |ev| {
                    let _ = sender.send(ev);
                })
            }),
            start_lock: Mutex::new(()),
            event_tx: Mutex::new(Some(event_tx)),
            event_rx: Mutex::new(event_rx),
        }
    }

    fn handle(&self) -> Result<DaemonHandle, DeviceError> {
        self.claim_instance();
        match &*self.state.lock().unwrap_or_else(|p| p.into_inner()) {
            DaemonState::Running(host) => Ok(host.handle()),
            DaemonState::Secondary { .. } => {
                Err(DeviceError::Hid("another MonControl instance is already running".into()))
            }
            DaemonState::Unstarted | DaemonState::Stopped => {
                Err(DeviceError::Hid("embedded daemon is shut down".into()))
            }
        }
    }
}

impl DaemonState {
    fn claim(&self) -> Option<InstanceClaim> {
        match self {
            Self::Unstarted => None,
            Self::Running(host) if host.is_ipc_owner() => Some(InstanceClaim::Primary),
            Self::Running(_) => Some(InstanceClaim::DegradedNoIpc),
            Self::Secondary { activated } => Some(InstanceClaim::Secondary { activated: *activated }),
            Self::Stopped => Some(InstanceClaim::Secondary { activated: false }),
        }
    }
}

fn outcome_from_daemon(o: DaemonPlanOutcome) -> Result<WriteOutcome, DeviceError> {
    let read: DeviceRead =
        o.read.ok_or_else(|| DeviceError::Hid("daemon returned plan outcome without snapshot".into()))?.into();
    match o.result {
        PlanExecResult::Verified => Ok(WriteOutcome::Applied(read)),
        PlanExecResult::NoChange => Ok(WriteOutcome::NoChange(read)),
        PlanExecResult::Mismatch => Ok(WriteOutcome::Mismatch { read, offsets: o.mismatched }),
        PlanExecResult::DryRun => Err(DeviceError::Hid("unexpected dry-run outcome for applied write".into())),
    }
}

impl DeviceBackend for DaemonBackend {
    fn claim_instance(&self) -> InstanceClaim {
        if let Some(claim) = self.state.lock().unwrap_or_else(|p| p.into_inner()).claim() {
            return claim;
        }
        // Serialize first claims (including lazy handle() calls) and shutdown.
        let _start = self.start_lock.lock().unwrap_or_else(|p| p.into_inner());
        let mut state = self.state.lock().unwrap_or_else(|p| p.into_inner());
        if let Some(claim) = state.claim() {
            return claim;
        }
        let tx = self.event_tx.lock().unwrap_or_else(|p| p.into_inner()).clone();
        let Some(tx) = tx else {
            *state = DaemonState::Stopped;
            return InstanceClaim::Secondary { activated: false };
        };
        let endpoint = self.config.endpoint.clone().unwrap_or_else(moncontrol_daemon::default_endpoint);
        let deadline = Instant::now() + Duration::from_secs(1);
        let mut activated = false;
        loop {
            match (self.start_host)(self.config.clone(), tx.clone()) {
                Ok(host) => {
                    *state = DaemonState::Running(Arc::new(host));
                    return state.claim().expect("started");
                }
                Err(IpcStartError::AlreadyRunning) => {
                    let remaining = deadline.saturating_duration_since(Instant::now());
                    if remaining.is_zero() {
                        break;
                    }
                    match activate_endpoint_with_timeout(&endpoint, remaining.min(Duration::from_secs(2))) {
                        ActivateOutcome::Activated => {
                            activated = true;
                            break;
                        }
                        ActivateOutcome::RunningOtherVersion => break,
                        ActivateOutcome::NotRunning | ActivateOutcome::Failed => {
                            let remaining = deadline.saturating_duration_since(Instant::now());
                            if remaining.is_zero() {
                                break;
                            }
                            std::thread::sleep(Duration::from_millis(25).min(remaining));
                        }
                    }
                }
                Err(IpcStartError::Io(err)) => {
                    log::warn!(
                        "failed to start local IPC server ({err}); continuing without IPC server or reminder polling"
                    );
                    let fallback = DaemonConfig { enable_ipc: false, allow_reminders: false, ..self.config.clone() };
                    match (self.start_host)(fallback, tx.clone()) {
                        Ok(host) => {
                            *state = DaemonState::Running(Arc::new(host));
                            return InstanceClaim::DegradedNoIpc;
                        }
                        Err(err) => log::warn!("failed to start embedded daemon: {err}"),
                    }
                    // Do not start the store after a total startup failure either.
                    break;
                }
            }
        }
        *state = DaemonState::Secondary { activated };
        self.event_tx.lock().unwrap_or_else(|p| p.into_inner()).take();
        InstanceClaim::Secondary { activated }
    }

    fn set_watch_mode(&self, mode: WatchMode) -> Result<(), DeviceError> {
        self.handle()?.set_watch_mode(mode)?;
        Ok(())
    }

    fn probe_devices(&self) -> Result<(), DeviceError> {
        self.handle()?.probe_devices()?;
        Ok(())
    }

    fn probe_candidates(&self) -> Result<Vec<ProbeCandidate>, DeviceError> {
        Ok(self.handle()?.probe_candidates()?)
    }

    fn probe(&self, path: &str, ids: &[u16], pause: bool) -> Result<ProbeBatch, DeviceError> {
        Ok(self.handle()?.probe(path, ids, pause)?)
    }

    fn read(&self) -> Result<DeviceRead, DeviceError> {
        let read = self.handle()?.read(None)?;
        Ok(read.into())
    }

    fn set(
        &self,
        target: Option<&DeviceTarget>,
        id: &str,
        value: i32,
        reviewed: Option<&Reviewed>,
    ) -> Result<WriteOutcome, DeviceError> {
        let path = target.map(|t| t.path.as_str());
        let serial = target.and_then(|t| t.serial.as_deref());
        let outcome = self.handle()?.plan_set(path, serial, id, value, reviewed.is_some(), reviewed.copied(), true)?;
        outcome_from_daemon(outcome)
    }

    fn switch_mode(
        &self,
        target: Option<&DeviceTarget>,
        profile: &ModeProfile,
        reviewed: Option<&Reviewed>,
    ) -> Result<WriteOutcome, DeviceError> {
        let path = target.map(|t| t.path.as_str());
        let serial = target.and_then(|t| t.serial.as_deref());
        let outcome = self.handle()?.plan_switch_mode(
            path,
            serial,
            profile.clone(),
            reviewed.is_some(),
            reviewed.copied(),
            true,
        )?;
        outcome_from_daemon(outcome)
    }

    fn experimental_set(
        &self,
        target: &DeviceTarget,
        model: ModelId,
        id: &str,
        value: i32,
        from_mode: &str,
    ) -> Result<ExperimentalSet, DeviceError> {
        match self.handle()?.experimental_write(&target.path, target.serial.as_deref(), model, id, value, from_mode) {
            Ok(done) => Ok(ExperimentalSet { write: done.write, read: done.read.map(Into::into) }),
            Err(ExperimentalFailure::NotSent(e)) => Err(e.into()),
            Err(ExperimentalFailure::Unverified(m)) => Err(DeviceError::Unverified(m)),
        }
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
        let outcome = self.handle()?.reply_reminder(id, device_path, event, reply)?;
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
        let _start = self.start_lock.lock().unwrap_or_else(|p| p.into_inner());
        let running = {
            let mut guard = self.state.lock().unwrap_or_else(|p| p.into_inner());
            let prev = std::mem::replace(&mut *guard, DaemonState::Stopped);
            match prev {
                DaemonState::Running(host) => Some(host),
                DaemonState::Unstarted | DaemonState::Secondary { .. } | DaemonState::Stopped => None,
            }
        };
        if let Some(host) = running {
            host.shutdown();
        }
        let _ = self.event_tx.lock().unwrap_or_else(|p| p.into_inner()).take();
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
    slot.get_or_insert_with(|| {
        // A configured demo that fails to load must never fall back to the real monitor.
        #[cfg(debug_assertions)]
        if let Some(base) = std::env::var_os("MONCONTROL_DEMO_SNAPSHOT") {
            match demo::DemoBackend::from_env() {
                Some(demo) => return Arc::new(demo),
                None => panic!(
                    "MONCONTROL_DEMO_SNAPSHOT={} is set but its -values.txt / -status.txt could not be read; refusing to fall back to the real monitor",
                    base.to_string_lossy()
                ),
            }
        }
        Arc::new(DaemonBackend::new())
    })
    .clone()
}

/// What the debug demo monitor adds to its write path (`MONCONTROL_DEMO_LATENCY_MS`,
/// `MONCONTROL_DEMO_FAIL_WRITES`), for the component gallery to say; `None` otherwise and in
/// release builds.
pub fn demo_write_feedback() -> Option<String> {
    #[cfg(debug_assertions)]
    {
        demo::DemoBackend::write_feedback()
    }
    #[cfg(not(debug_assertions))]
    {
        None
    }
}

/// Debug builds only: a monitor in memory for screenshots and design review without the
/// hardware, started from a captured state given at run time —
/// `MONCONTROL_DEMO_SNAPSHOT=<dir>/x24-presence-all-restored` reads `<…>-values.txt` and
/// `<…>-status.txt` (the `RX=` lines of `research/snapshots/`); `MONCONTROL_DEMO_HDR=1` shows it
/// with HDR on. Writes are planned by the protocol exactly as on the device and their expected
/// values become the new state. `MONCONTROL_DEMO_LATENCY_MS=<n>` makes every read, write and mode
/// switch take n ms (to see the write feedback); `MONCONTROL_DEMO_FAIL_WRITES=1` makes every
/// write and mode switch fail after that latency, state unchanged. Release builds never read
/// these variables.
#[cfg(debug_assertions)]
mod demo {
    use super::*;
    use moncontrol_daemon::ProbeReply;
    use moncontrol_protocol::plan::{Confirmation, Context};

    pub struct DemoBackend {
        model: ModelId,
        state: Mutex<(Vec<u8>, Vec<u8>)>,
        hdr: bool,
        latency: std::time::Duration,
        fail_writes: bool,
    }

    fn report(path: &str) -> Option<Vec<u8>> {
        let text = std::fs::read_to_string(path).ok()?;
        let rx = text.lines().rfind(|l| l.starts_with("RX="))?;
        let bytes: Vec<u8> = rx[3..].split('-').filter_map(|h| u8::from_str_radix(h, 16).ok()).collect();
        (bytes.len() == 257).then(|| bytes[1..].to_vec())
    }

    impl DemoBackend {
        pub fn from_env() -> Option<Self> {
            let base = std::env::var("MONCONTROL_DEMO_SNAPSHOT").ok()?;
            Self::from_snapshot(&base)
        }

        fn from_snapshot(base: &str) -> Option<Self> {
            // Any short-command model by its key, on firmware past GI's last version branch.
            let short = moncontrol_protocol::MODELS.iter().filter(|m| m.key == base).find_map(|m| match m.id {
                ModelId::Short(short) => Some(short),
                _ => None,
            });
            if let Some(m) = short {
                let mut values = b"5b00150V70\r".to_vec();
                for &id in m.reads(Some(70)) {
                    // Made up: no reply of these models has been captured. MPRT and HDCR stay silent.
                    let value: &[u8; 3] = match id {
                        5 | 14 => {
                            values.extend_from_slice(&[0; 11]);
                            continue;
                        }
                        16 | 17 => b"070",
                        20 | 150 => b"002",
                        25 | 120 => b"020",
                        40 => b"\x90\x91\x94",
                        // One raw byte per color, 50 above the 0x30 offset.
                        158 | 159 | 161 | 162 => b"\x62\x62\x62",
                        157 | 160 => b"050",
                        50 | 1 | 3 | 19 | 92 | 94 | 105 | 118 | 136 | 138 | 140 => b"001",
                        65 => b"360",
                        125 => b"006",
                        _ => b"000",
                    };
                    let query = moncontrol_protocol::short::by_id(id)?.query;
                    values.extend_from_slice(b"5b");
                    values.extend_from_slice(&query[2..7]);
                    values.extend_from_slice(value);
                    values.push(b'\r');
                }
                return Some(Self {
                    model: ModelId::Short(m),
                    state: Mutex::new((values, vec![])),
                    hdr: false,
                    latency: Default::default(),
                    fail_writes: false,
                });
            }
            let values = report(&format!("{base}-values.txt"))?;
            let status = report(&format!("{base}-status.txt"))?;
            let hdr = std::env::var("MONCONTROL_DEMO_HDR").is_ok_and(|v| v == "1");
            let latency_ms = std::env::var("MONCONTROL_DEMO_LATENCY_MS").ok().and_then(|v| v.parse().ok()).unwrap_or(0);
            let fail_writes = std::env::var("MONCONTROL_DEMO_FAIL_WRITES").is_ok_and(|v| v == "1");
            log::warn!(
                "demo monitor from {base} (hdr: {hdr}, latency: {latency_ms} ms, fail writes: {fail_writes}); no hardware is used"
            );
            Some(Self {
                model: ModelId::Mpg322urQdOledX24,
                state: Mutex::new((values, status)),
                hdr,
                latency: std::time::Duration::from_millis(latency_ms),
                fail_writes,
            })
        }

        pub fn write_feedback() -> Option<String> {
            let demo = Self::from_env()?;
            let mut notes = Vec::new();
            if !demo.latency.is_zero() {
                notes.push(format!("calls take {} ms", demo.latency.as_millis()));
            }
            if demo.fail_writes {
                notes.push("writes fail".to_string());
            }
            (!notes.is_empty()).then(|| format!("Demo monitor: {}", notes.join(", ")))
        }

        fn wait(&self) {
            if !self.latency.is_zero() {
                std::thread::sleep(self.latency);
            }
        }

        fn write_gate(&self) -> Result<(), DeviceError> {
            self.wait();
            if self.fail_writes {
                return Err(DeviceError::Hid("demo: write failed (MONCONTROL_DEMO_FAIL_WRITES)".into()));
            }
            Ok(())
        }

        fn snapshot(&self) -> DeviceRead {
            self.read_of(&self.state.lock().expect("demo state"))
        }

        fn read_of(&self, state: &(Vec<u8>, Vec<u8>)) -> DeviceRead {
            let (values, status) = state.clone();
            DeviceRead {
                path: "demo".into(),
                serial: Some("DEMO".into()),
                model: self.model,
                values,
                status,
                hdr: self.ctx().hdr_active,
                product: Some(if self.model.info().writable { "MPG 322U X24" } else { self.model.info().name }.into()),
            }
        }

        fn ctx(&self) -> Context {
            Context { hdr_active: self.model.info().writable.then_some(self.hdr) }
        }

        /// Plan from the current state, compare, update and build the returned read under one
        /// lock, so a concurrent write can't land in between and be overwritten.
        fn plan_and_apply(
            &self,
            plan: impl FnOnce(&[u8], &[u8], Context) -> Result<moncontrol_protocol::Plan, Refusal>,
        ) -> Result<WriteOutcome, DeviceError> {
            self.write_gate()?;
            let mut state = self.state.lock().expect("demo state");
            let plan = plan(&state.0, &state.1, self.ctx())?;
            if plan.wire_changes.is_empty() {
                return Ok(WriteOutcome::NoChange(self.read_of(&state)));
            }
            state.0 = plan.expected_values;
            Ok(WriteOutcome::Applied(self.read_of(&state)))
        }
    }

    impl DeviceBackend for DemoBackend {
        fn probe_candidates(&self) -> Result<Vec<ProbeCandidate>, DeviceError> {
            let info = self.model.info();
            let usb = info.usb_ids[0];
            Ok(vec![ProbeCandidate {
                path: "demo".into(),
                product: self.snapshot().product,
                vendor_id: usb.vid,
                product_id: usb.pid,
                interface: usb.interface,
                msi: true,
            }])
        }
        /// Made-up answers: every setting is 0.
        fn probe(&self, _: &str, ids: &[u16], _: bool) -> Result<ProbeBatch, DeviceError> {
            self.wait();
            let replies = ids
                .iter()
                .filter_map(|&id| {
                    let query = moncontrol_protocol::short::by_id(id)?.query;
                    Some(ProbeReply { id, raw: [b"5b", &query[2..7], b"000\r"].concat() })
                })
                .collect();
            Ok(ProbeBatch {
                model_index: u8::try_from(self.model.info().gi_model_index).ok(),
                uart_version: Some(20),
                replies,
                elapsed: std::time::Duration::from_millis(30),
            })
        }
        fn read(&self) -> Result<DeviceRead, DeviceError> {
            self.wait();
            Ok(self.snapshot())
        }
        fn set(
            &self,
            _: Option<&DeviceTarget>,
            id: &str,
            value: i32,
            reviewed: Option<&Reviewed>,
        ) -> Result<WriteOutcome, DeviceError> {
            let confirmation = Confirmation::for_request(false, reviewed.copied(), true)?;
            self.plan_and_apply(|v, s, ctx| self.model.plan_set_with(v, s, ctx, id, value, confirmation))
        }
        fn switch_mode(
            &self,
            _: Option<&DeviceTarget>,
            profile: &ModeProfile,
            reviewed: Option<&Reviewed>,
        ) -> Result<WriteOutcome, DeviceError> {
            let confirmation = Confirmation::for_request(false, reviewed.copied(), true)?;
            self.plan_and_apply(|v, s, ctx| self.model.plan_switch_mode_with(v, s, ctx, profile, confirmation))
        }
        fn experimental_set(
            &self,
            _: &DeviceTarget,
            model: ModelId,
            id: &str,
            value: i32,
            from_mode: &str,
        ) -> Result<ExperimentalSet, DeviceError> {
            self.write_gate()?;
            let ModelId::Short(m) = self.model else { return Err(DeviceError::Unsupported) };
            if model != self.model {
                return Err(DeviceError::Unsupported);
            }
            let mut state = self.state.lock().expect("demo state");
            let write = m.plan_experimental(&state.0, id, value, from_mode)?;
            let frame = write.frame();
            if let Some(slot) = state.0.as_chunks_mut::<11>().0.iter_mut().find(|slot| slot[..7] == frame[..7]) {
                *slot = frame;
            }
            let write = ExperimentalWrite {
                from: write.from(),
                to: value,
                read_back: write.read_back(&state.0),
                acknowledged: true,
                unexpected: Vec::new(),
            };
            Ok(ExperimentalSet { write, read: Some(self.read_of(&state)) })
        }
        fn panel_protect(&self, _: Option<&DeviceTarget>) -> Result<(), DeviceError> {
            Ok(())
        }
        fn backs_up_profiles(&self) -> bool {
            // A captured fixture, not the user's monitor: it may share the app's real storage.
            false
        }
        fn set_reminders_enabled(&self, _: bool) -> Result<(), DeviceError> {
            Ok(())
        }
        fn reply_reminder(&self, _: u64, _: &str, _: ReminderEvent, _: ReminderReply) -> Result<bool, DeviceError> {
            Ok(true)
        }
        fn dismiss_reminder(&self, _: u64) -> Result<(), DeviceError> {
            Ok(())
        }
        fn next_event(&self) -> Option<DaemonEvent> {
            // Nothing arrives from a demo monitor: the event pump ends.
            None
        }
        fn shutdown(&self) {}
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn short_demo_is_read_only() {
            let demo = DemoBackend::from_snapshot("mpg271qrx_qd_oled").unwrap();
            let read = demo.read().unwrap();
            assert_eq!(read.hdr, None);
            let snap = read.model.snapshot(&read.values, &read.status).unwrap();
            assert_eq!(snap.mode, "fps");
            assert_eq!(snap.settings.iter().find(|s| s.id == "brightness").unwrap().value, 70);
            assert!(demo.set(None, "brightness", 60, None).is_err());
            assert_eq!(demo.read().unwrap().values, read.values);
            let done = demo.experimental_set(&read.target(), read.model, "brightness", 60, "fps").unwrap();
            assert_eq!((done.write.read_back, done.write.unexpected.len()), (Some(60), 0));
            assert!(demo.experimental_set(&read.target(), read.model, "input_source", 1, "fps").is_err());
            for m in moncontrol_protocol::MODELS.iter().filter(|m| matches!(m.id, ModelId::Short(_))) {
                let read = DemoBackend::from_snapshot(m.key).unwrap().read().unwrap();
                assert_eq!(read.model, m.id);
                assert_eq!(m.id.snapshot(&read.values, &read.status).unwrap().mode, "fps", "{}", m.key);
            }
        }

        #[test]
        fn the_demo_monitor_is_never_backed_up() {
            let demo = DemoBackend {
                model: ModelId::Mpg322urQdOledX24,
                state: Mutex::new((Vec::new(), Vec::new())),
                hdr: false,
                latency: Default::default(),
                fail_writes: false,
            };
            assert!(!demo.backs_up_profiles());
        }
    }
}
