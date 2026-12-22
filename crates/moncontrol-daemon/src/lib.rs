//! Embedded HID daemon, opt-in Panel Protect reminder watcher, and local IPC for MonControl.
//!
//! `moncontrol-daemon` owns:
//! * A single dedicated HID worker thread (`moncontrol-hid-worker`), preserving macOS
//!   `IOHIDManager` thread affinity and eliminating HID contention between the desktop app,
//!   CLI commands, and opt-in Panel Protect reminder polling.
//! * The opt-in Panel Protect reminder state machine (disabled by default; zero polling
//!   until explicitly enabled; bound to the opened device handle; bounded freshness TTL;
//!   atomic single-use reply dispatch).
//! * A local, owner-private NDJSON IPC server and client ([`ipc`]) with explicit protocol
//!   version checking, peer credential verification, and zero raw-byte write paths.

pub mod ipc;
pub mod service;
pub mod transport;
pub mod wire;

pub use ipc::{
    default_endpoint, IpcClient, IpcClientError, IpcConnectError, IpcEndpoint, IpcStartError,
    ENV_IPC_ENDPOINT,
};
pub use moncontrol_hid::{DeviceInfo, ExperimentalError, ExperimentalWrite, HidError, ProbeBatch, ProbeCandidate, ProbeReply, ProbeReport, ReminderReplyOutcome};
pub use service::{DaemonEvent, PendingReminder, ReminderClearReason, WatchMode};
pub use transport::{
    AppliedDeviceRead, HardwareTransport, HidReminderHandle, HidTransport, PlanTxError,
    PlanTxOutcome, RawDeviceRead, RawReportsRead,
};
pub use wire::{
    DaemonDeviceInfo, DaemonDeviceRead, DaemonError, DaemonPlanOutcome, DaemonProbeBatch,
    DaemonProbeCandidate, PlanExecResult, Request, RequestEnvelope, Response, ResponseEnvelope,
    WireReviewed, MAX_FRAME_BYTES, PROTOCOL_VERSION,
};

use ipc::IpcServer;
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

/// An experimental write that was read back ([`DaemonHandle::experimental_write`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExperimentalOutcome {
    pub write: ExperimentalWrite,
    /// The whole state afterwards; `None` when only this last read failed.
    pub read: Option<DaemonDeviceRead>,
}

#[derive(Debug, Clone)]
pub enum ExperimentalFailure {
    NotSent(DaemonError),
    /// Sent, or possibly sent, and not read back.
    Unverified(String),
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
    pub fn start<T, F>(
        config: DaemonConfig,
        transport: T,
        on_event: F,
    ) -> Result<Self, IpcStartError>
    where
        T: HardwareTransport,
        F: Fn(DaemonEvent) + Send + Sync + 'static,
    {
        let (mut worker, sender) = ServiceWorker::spawn(
            transport,
            &config,
            on_event,
        )?;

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

        let runtime = Arc::new(SharedRuntime {
            ipc: Mutex::new(ipc_server),
            worker: Mutex::new(Some(worker)),
        });
        let handle = DaemonHandle {
            sender,
            endpoint,
            runtime: Arc::clone(&runtime),
        };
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
        match self.sender.send_request(Request::ListDevices)? {
            Response::Devices { devices } => Ok(devices),
            other => Err(DaemonError::BadResponse {
                message: format!("unexpected daemon response to ListDevices: {other:?}"),
            }),
        }
    }

    pub fn read(&self, path: Option<&str>) -> Result<DaemonDeviceRead, DaemonError> {
        match self.sender.send_request(Request::ReadDevice {
            path: path.map(str::to_owned),
        })? {
            Response::DeviceRead { read } => Ok(read),
            other => Err(DaemonError::BadResponse {
                message: format!("unexpected daemon response to ReadDevice: {other:?}"),
            }),
        }
    }

    pub fn read_reports(
        &self,
        path: Option<&str>,
    ) -> Result<(ModelId, Vec<u8>, Vec<u8>), DaemonError> {
        match self.sender.send_request(Request::ReadReports {
            path: path.map(str::to_owned),
        })? {
            Response::Reports {
                model,
                values,
                status,
            } => Ok((model, values, status)),
            other => Err(DaemonError::BadResponse {
                message: format!("unexpected daemon response to ReadReports: {other:?}"),
            }),
        }
    }

    /// Devices [`probe`](Self::probe) accepts, including monitors no model supports.
    pub fn probe_candidates(&self) -> Result<Vec<ProbeCandidate>, DaemonError> {
        match self.sender.send_request(Request::ProbeCandidates)? {
            Response::ProbeCandidates { candidates } => Ok(candidates.into_iter().map(Into::into).collect()),
            other => Err(DaemonError::BadResponse {
                message: format!("unexpected daemon response to ProbeCandidates: {other:?}"),
            }),
        }
    }

    /// Read one batch of a probe ([`ProbeReport::next_batch`]).
    pub fn probe(&self, path: &str, ids: &[u16], pause: bool) -> Result<ProbeBatch, DaemonError> {
        match self.sender.send_request(Request::Probe { path: path.to_owned(), ids: ids.to_vec(), pause })? {
            Response::Probed { batch } => Ok(batch.into()),
            other => Err(DaemonError::BadResponse {
                message: format!("unexpected daemon response to Probe: {other:?}"),
            }),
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
        match self.sender.send_request(Request::PlanSet {
            path: path.map(str::to_owned),
            expected_serial: expected_serial.map(str::to_owned),
            id: id.to_owned(),
            value,
            confirm,
            reviewed: reviewed.map(WireReviewed::from),
            apply,
        })? {
            Response::PlanOutcome { outcome } => Ok(*outcome),
            other => Err(DaemonError::BadResponse {
                message: format!("unexpected daemon response to PlanSet: {other:?}"),
            }),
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
        match self.sender.send_request(Request::PlanSwitchMode {
            path: path.map(str::to_owned),
            expected_serial: expected_serial.map(str::to_owned),
            profile,
            confirm,
            reviewed: reviewed.map(WireReviewed::from),
            apply,
        })? {
            Response::PlanOutcome { outcome } => Ok(*outcome),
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
        self.sender.panel_protect_manual(
            path.map(str::to_owned),
            expected_serial.map(str::to_owned),
        )
    }

    /// Try one setting on a read-only short-command model, in development builds only
    /// (in-process only; not exposed over IPC). `model` is the one the owner turned this on for, and
    /// `from_mode` the picture mode they saw; another monitor or mode is refused.
    pub fn experimental_write(
        &self,
        path: &str,
        expected_serial: Option<&str>,
        model: ModelId,
        id: &str,
        value: i32,
        from_mode: &str,
    ) -> Result<ExperimentalOutcome, ExperimentalFailure> {
        self.sender.experimental_write(
            path.to_owned(),
            expected_serial.map(str::to_owned),
            model,
            id.to_owned(),
            value,
            from_mode.to_owned(),
        )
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
        self.sender
            .reply_reminder(id, device_path.to_owned(), event, reply)
    }

    pub fn dismiss_reminder(&self, id: u64) -> Result<bool, DaemonError> {
        self.sender.dismiss_reminder(id)
    }

    /// Shut down the owning [`DaemonHost`] cleanly (idempotent).
    pub fn shutdown(&self) {
        self.runtime.shutdown();
    }
}
