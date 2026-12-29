//! Embedded HID daemon, opt-in Panel Protect reminder watcher, and local IPC for MonControl.
//!
//! `moncontrol-daemon` owns:
//! * A single dedicated HID worker thread (`moncontrol-hid-worker`), preserving macOS
//!   `IOHIDManager` thread affinity and eliminating HID contention between the desktop app,
//!   CLI commands, and opt-in Panel Protect reminder polling.
//! * The opt-in Panel Protect reminder state machine (disabled by default; zero polling
//!   until explicitly enabled; bound to the opened device handle; bounded freshness TTL;
//!   atomic single-use reply dispatch).
//! * A local, owner-private NDJSON IPC server ([`ipc`]) with explicit protocol
//!   version checking, peer credential verification, and zero raw-byte write paths.

mod conversion;
pub mod ipc;
pub mod service;
pub mod transport;
pub use conversion::{decode_batch, decode_candidate};
mod boundary;
mod local;
mod probe;

pub use ipc::{
    ENV_IPC_ENDPOINT, IpcClient, IpcClientError, IpcConnectError, IpcEndpoint, IpcStartError, default_endpoint,
};
pub use local::{
    DaemonDeviceInfo, DaemonDeviceRead, DaemonError, DaemonPlanOutcome, DaemonProbeBatch, DaemonProbeCandidate,
};
pub use moncontrol_hid::{
    Applied, DeviceInfo, HidError, PROBE_BATCH, ProbeAnswer, ProbeBatch, ProbeCandidate, ProbeReply, ProbeReport,
    ReminderReplyOutcome,
};
pub use service::{DaemonEvent, PendingReminder, ReminderClearReason, WatchMode};
pub use transport::{
    AppliedDeviceRead, HardwareTransport, HidReminderHandle, HidTransport, PlanTxError, PlanTxOutcome, RawDeviceRead,
    RawReportsRead,
};

use ipc::IpcServer;
use local::{Request as LocalRequest, Response as LocalResponse};
pub use moncontrol_ipc::{
    MAX_FRAME_BYTES, MAX_REQUEST_BYTES, PROTOCOL_VERSION, PlanExecResult, RemoteError, Request, RequestEnvelope,
    Response, ResponseEnvelope, WireReviewed,
};
use moncontrol_protocol::model::ModelId;
use moncontrol_protocol::plan::Reviewed;
use moncontrol_protocol::profiles::ModeProfile;
use moncontrol_protocol::reminder::{ReminderEvent, ReminderReply};
use service::{ServiceSender, ServiceWorker};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Default host-side decision freshness lifetime for an unanswered Panel Protect reminder.
pub const DEFAULT_REMINDER_TTL: Duration = Duration::from_secs(120);
pub const DEFAULT_STATE_SYNC_INTERVAL: Duration = Duration::from_secs(2);
pub const DEFAULT_HOTPLUG_INTERVAL: Duration = Duration::from_secs(1);
pub const DEFAULT_HOTPLUG_MAX_INTERVAL: Duration = Duration::from_secs(3);
pub const DEFAULT_WATCH_ERROR_MAX_BACKOFF: Duration = Duration::from_secs(10);

/// Configuration for [`DaemonHost::start`].
#[derive(Debug, Clone)]
pub struct DaemonConfig {
    /// Local IPC endpoint; `None` uses [`default_endpoint()`].
    pub endpoint: Option<IpcEndpoint>,
    /// Start the local IPC server so `moncontrol` CLI routes through this daemon.
    pub enable_ipc: bool,
    /// Interval between Panel Protect reminder polls while reminders are enabled.
    pub poll_interval: Duration,
    /// Maximum lifetime of a pending Panel Protect reminder before the daemon expires it
    /// locally with zero HID sends.
    pub reminder_ttl: Duration,
    /// Whether Panel Protect reminder polling may be enabled on this daemon.
    ///
    /// Defaults to `true`. Hosts that fell back after failing to bind the local IPC server
    /// should set this to `false` so secondary instances cannot compete on consume-on-read
    /// reminder polling.
    pub allow_reminders: bool,
    /// State reads while a host window is visible.
    pub state_sync_interval: Duration,
    /// Initial disconnected enumeration delay and probe-burst time unit.
    pub hotplug_interval: Duration,
    /// Maximum disconnected enumeration delay.
    pub hotplug_max_interval: Duration,
}

impl Default for DaemonConfig {
    fn default() -> Self {
        Self {
            endpoint: None,
            enable_ipc: true,
            poll_interval: Duration::from_secs(1),
            reminder_ttl: DEFAULT_REMINDER_TTL,
            allow_reminders: true,
            state_sync_interval: DEFAULT_STATE_SYNC_INTERVAL,
            hotplug_interval: DEFAULT_HOTPLUG_INTERVAL,
            hotplug_max_interval: DEFAULT_HOTPLUG_MAX_INTERVAL,
        }
    }
}

struct SharedRuntime {
    ipc: Mutex<Option<IpcServer>>,
    worker: Mutex<Option<ServiceWorker>>,
}

impl SharedRuntime {
    fn shutdown(&self) {
        // Stop IPC first so no new requests enter while the worker finishes in-flight work.
        if let Some(mut ipc) = self.ipc.lock().unwrap_or_else(|p| p.into_inner()).take() {
            ipc.shutdown();
        }
        if let Some(mut worker) = self.worker.lock().unwrap_or_else(|p| p.into_inner()).take() {
            worker.shutdown();
        }
    }
}

/// Running embedded daemon instance (worker thread + optional local IPC server).
///
/// Dropping `DaemonHost` cleanly stops the IPC server, unlinks the Unix socket, clears
/// pending reminders, and joins the HID worker thread.
pub struct DaemonHost {
    runtime: Arc<SharedRuntime>,
    handle: DaemonHandle,
}

impl DaemonHost {
    /// Start the daemon with a custom [`HardwareTransport`] and event callback.
    pub fn start<T, F>(config: DaemonConfig, transport: T, on_event: F) -> Result<Self, IpcStartError>
    where
        T: HardwareTransport,
        F: Fn(DaemonEvent) + Send + Sync + 'static,
    {
        let (mut worker, sender) = ServiceWorker::spawn(transport, &config, on_event)?;

        let (ipc_server, endpoint) = if config.enable_ipc {
            let ep = config.endpoint.unwrap_or_else(default_endpoint);
            match IpcServer::start(ep, sender.clone()) {
                Ok(server) => {
                    let bound = server.endpoint().clone();
                    (Some(server), Some(bound))
                }
                Err(err) => {
                    worker.shutdown();
                    return Err(err);
                }
            }
        } else {
            (None, None)
        };

        let runtime = Arc::new(SharedRuntime { ipc: Mutex::new(ipc_server), worker: Mutex::new(Some(worker)) });
        let handle = DaemonHandle { sender, endpoint, runtime: Arc::clone(&runtime) };
        Ok(Self { runtime, handle })
    }

    /// Return a cloneable handle for interacting with the daemon in-process.
    pub fn handle(&self) -> DaemonHandle {
        self.handle.clone()
    }

    /// Bound local IPC endpoint, if IPC was enabled and bound.
    pub fn ipc_endpoint(&self) -> Option<&IpcEndpoint> {
        self.handle.ipc_endpoint()
    }

    /// Returns `true` if this daemon successfully bound and owns the local IPC endpoint.
    pub fn is_ipc_owner(&self) -> bool {
        self.handle.is_ipc_owner()
    }

    /// Stop the IPC server and HID worker thread cleanly (idempotent).
    pub fn shutdown(&self) {
        self.runtime.shutdown();
    }
}

impl Drop for DaemonHost {
    fn drop(&mut self) {
        self.shutdown();
    }
}

/// Cloneable in-process handle to a running [`DaemonHost`].
#[derive(Clone)]
pub struct DaemonHandle {
    sender: ServiceSender,
    endpoint: Option<IpcEndpoint>,
    runtime: Arc<SharedRuntime>,
}

impl DaemonHandle {
    /// Publish only loaded or successfully persisted copies. No file or UI access on the worker.
    pub fn publish_profiles(&self, profiles: Vec<ModeProfile>) {
        self.sender.publish_profiles(profiles);
    }

    /// Control host-visible state watching (independent of reminder polling).
    pub fn set_watch_mode(&self, mode: WatchMode) -> Result<(), DaemonError> {
        self.sender.set_watch_mode(mode)
    }

    /// Schedule a bounded enumeration burst, including while in background mode.
    pub fn probe_devices(&self) -> Result<(), DaemonError> {
        self.sender.probe_devices()
    }

    pub fn ipc_endpoint(&self) -> Option<&IpcEndpoint> {
        self.endpoint.as_ref()
    }

    /// Returns `true` iff this daemon successfully bound the local IPC server.
    pub fn is_ipc_owner(&self) -> bool {
        self.endpoint.is_some()
    }

    pub fn list(&self) -> Result<Vec<DaemonDeviceInfo>, DaemonError> {
        match self.sender.send_request(LocalRequest::ListDevices)? {
            LocalResponse::Devices { devices } => Ok(devices),
            other => Err(DaemonError::BadResponse {
                message: format!("unexpected daemon response to ListDevices: {other:?}"),
            }),
        }
    }

    pub fn read(&self, path: Option<&str>) -> Result<DaemonDeviceRead, DaemonError> {
        match self.sender.send_request(LocalRequest::ReadDevice { path: path.map(str::to_owned) })? {
            LocalResponse::DeviceRead { read } => Ok(read),
            other => Err(DaemonError::BadResponse {
                message: format!("unexpected daemon response to ReadDevice: {other:?}"),
            }),
        }
    }

    pub fn read_reports(&self, path: Option<&str>) -> Result<(ModelId, Vec<u8>, Vec<u8>), DaemonError> {
        match self.sender.send_request(LocalRequest::ReadReports { path: path.map(str::to_owned) })? {
            LocalResponse::Reports { model, values, status } => Ok((model, values, status)),
            other => Err(DaemonError::BadResponse {
                message: format!("unexpected daemon response to ReadReports: {other:?}"),
            }),
        }
    }

    /// Devices [`probe`](Self::probe) accepts, including monitors no model supports.
    pub fn probe_candidates(&self) -> Result<Vec<ProbeCandidate>, DaemonError> {
        match self.sender.send_request(LocalRequest::ProbeCandidates)? {
            LocalResponse::ProbeCandidates { candidates } => Ok(candidates.into_iter().map(decode_candidate).collect()),
            other => Err(DaemonError::BadResponse {
                message: format!("unexpected daemon response to ProbeCandidates: {other:?}"),
            }),
        }
    }

    /// Read one batch of a probe ([`ProbeReport::next_batch`]).
    pub fn probe(&self, path: &str, ids: &[u16], pause: bool) -> Result<ProbeBatch, DaemonError> {
        match self.sender.send_request(LocalRequest::Probe { path: path.to_owned(), ids: ids.to_vec(), pause })? {
            LocalResponse::Probed { batch } => Ok(decode_batch(batch)),
            other => {
                Err(DaemonError::BadResponse { message: format!("unexpected daemon response to Probe: {other:?}") })
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn plan_set(
        &self,
        path: Option<&str>,
        expected_serial: Option<&str>,
        id: &str,
        value: i32,
        confirm: bool,
        reviewed: Option<Reviewed>,
        apply: bool,
    ) -> Result<DaemonPlanOutcome, DaemonError> {
        match self.sender.send_request(LocalRequest::PlanSet {
            path: path.map(str::to_owned),
            expected_serial: expected_serial.map(str::to_owned),
            id: id.to_owned(),
            value,
            confirm,
            reviewed,
            apply,
        })? {
            LocalResponse::PlanOutcome { outcome } => Ok(*outcome),
            other => {
                Err(DaemonError::BadResponse { message: format!("unexpected daemon response to PlanSet: {other:?}") })
            }
        }
    }

    pub fn plan_switch_mode(
        &self,
        path: Option<&str>,
        expected_serial: Option<&str>,
        profile: ModeProfile,
        confirm: bool,
        reviewed: Option<Reviewed>,
        apply: bool,
    ) -> Result<DaemonPlanOutcome, DaemonError> {
        match self.sender.send_request(LocalRequest::PlanSwitchMode {
            path: path.map(str::to_owned),
            expected_serial: expected_serial.map(str::to_owned),
            profile: local::ModeSource::Provided(profile),
            confirm,
            reviewed,
            apply,
        })? {
            LocalResponse::PlanOutcome { outcome } => Ok(*outcome),
            other => Err(DaemonError::BadResponse {
                message: format!("unexpected daemon response to PlanSwitchMode: {other:?}"),
            }),
        }
    }

    /// Trigger manual short Panel Protect maintenance (in-process only; not exposed over IPC).
    pub fn panel_protect_manual(
        &self,
        path: Option<&str>,
        expected_serial: Option<&str>,
    ) -> Result<Option<Vec<u8>>, DaemonError> {
        self.sender.panel_protect_manual(path.map(str::to_owned), expected_serial.map(str::to_owned))
    }

    pub fn set_reminders_enabled(&self, enabled: bool) -> Result<(), DaemonError> {
        self.sender.set_reminders_enabled(enabled)
    }

    /// Stop future Panel Protect reminder polling immediately while keeping any
    /// already-consumed pending reminder alive so the host can finish presenting it.
    pub fn pause_reminder_polling(&self) -> Result<(), DaemonError> {
        self.sender.pause_reminder_polling()
    }

    pub fn reply_reminder(
        &self,
        id: u64,
        device_path: &str,
        event: ReminderEvent,
        reply: ReminderReply,
    ) -> Result<ReminderReplyOutcome, DaemonError> {
        self.sender.reply_reminder(id, device_path.to_owned(), event, reply)
    }

    pub fn dismiss_reminder(&self, id: u64) -> Result<bool, DaemonError> {
        self.sender.dismiss_reminder(id)
    }

    /// Shut down the owning [`DaemonHost`] cleanly (idempotent).
    pub fn shutdown(&self) {
        self.runtime.shutdown();
    }
}
