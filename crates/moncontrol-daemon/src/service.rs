//! Single-threaded HID worker service and Panel Protect reminder state machine.
//!
//! All [`HardwareTransport`] calls run on one dedicated thread (`moncontrol-hid-worker`),
//! preserving macOS `IOHIDManager` run-loop thread affinity and preventing HID contention
//! between IPC clients, app controls, and opt-in reminder polling.

use crate::transport::{
    AppliedDeviceRead, HardwareTransport, PlanTxError, PlanTxOutcome, RawDeviceRead,
};
use crate::wire::{
    DaemonDeviceInfo, DaemonDeviceRead, DaemonError, DaemonPlanOutcome, PlanExecResult, Request,
    Response, WireReviewed,
};
use crate::{DaemonConfig, DEFAULT_WATCH_ERROR_MAX_BACKOFF};
use crate::{ExperimentalFailure, ExperimentalOutcome};
use moncontrol_hid::{DeviceInfo, ExperimentalError, HidError, ReminderReplyOutcome, PROBE_BATCH};
use moncontrol_protocol::model::ModelId;
use moncontrol_protocol::plan::{Confirmation, Context, Plan, Refusal};
use moncontrol_protocol::reminder::{ReminderEvent, ReminderPoll, ReminderReply};
use moncontrol_protocol::short;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, VecDeque};
use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, TryRecvError};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Active Panel Protect reminder awaiting an explicit user decision.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PendingReminder {
    pub id: u64,
    pub device_path: String,
    pub serial: Option<String>,
    pub model: ModelId,
    pub event: ReminderEvent,
    pub choices: Vec<ReminderReply>,
    pub seen_at_ms: u64,
}

/// Why a pending Panel Protect reminder was cleared.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReminderClearReason {
    Replied(ReminderReply),
    Dismissed,
    Expired,
    Disconnected,
    Disabled,
    Superseded,
}

/// Host visibility policy. Reminders remain independently opt-in in every mode.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum WatchMode {
    /// No periodic watching; cancels pending topology probes.
    #[default]
    Off,
    /// No periodic I/O; explicit topology probes may still run.
    Background,
    /// Poll topology and, for a single monitor, its state.
    Active,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RequestOrigin {
    InProcess,
    Ipc,
}

/// Asynchronous notifications pushed from the worker to its host, not over IPC.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DaemonEvent {
    Activate,
    ReminderDue(PendingReminder),
    ReminderCleared {
        id: u64,
        reason: ReminderClearReason,
    },
    DeviceUpdated(DaemonDeviceRead),
    DevicesChanged(Vec<DaemonDeviceInfo>),
}

enum WorkerCmd {
    Request {
        req: Request,
        deadline: Option<Instant>,
        origin: RequestOrigin,
        reply: mpsc::SyncSender<Result<Response, DaemonError>>,
    },
    SetWatchMode {
        mode: WatchMode,
        reply: mpsc::SyncSender<()>,
    },
    ProbeDevices {
        reply: mpsc::SyncSender<()>,
    },
    /// In-process-only manual Panel Protect maintenance trigger (not exposed over IPC).
    PanelProtectManual {
        path: Option<String>,
        expected_serial: Option<String>,
        reply: mpsc::SyncSender<Result<Option<Vec<u8>>, DaemonError>>,
    },
    /// In-process-only experimental write (not exposed over IPC).
    ExperimentalWrite {
        path: String,
        expected_serial: Option<String>,
        model: ModelId,
        id: String,
        value: i32,
        from_mode: String,
        reply: mpsc::SyncSender<Result<ExperimentalOutcome, ExperimentalFailure>>,
    },
    SetRemindersEnabled {
        enabled: bool,
        reply: mpsc::SyncSender<Result<(), DaemonError>>,
    },
    PauseReminderPolling {
        reply: mpsc::SyncSender<()>,
    },
    ReplyReminder {
        id: u64,
        device_path: String,
        event: ReminderEvent,
        reply_choice: ReminderReply,
        reply: mpsc::SyncSender<Result<ReminderReplyOutcome, DaemonError>>,
    },
    DismissReminder {
        id: u64,
        reply: mpsc::SyncSender<bool>,
    },
    Shutdown {
        reply: mpsc::SyncSender<()>,
    },
}

/// Cloneable channel handle for submitting work to the HID worker thread.
#[derive(Clone)]
pub(crate) struct ServiceSender {
    tx: mpsc::Sender<WorkerCmd>,
    poll_active: Arc<AtomicBool>,
    on_event: Arc<dyn Fn(DaemonEvent) + Send + Sync>,
}

impl ServiceSender {
    pub(crate) fn emit_activate(&self) {
        (self.on_event)(DaemonEvent::Activate);
    }

    fn stopped_err() -> DaemonError {
        DaemonError::Hid {
            message: "daemon HID worker thread is stopped".into(),
        }
    }

    pub(crate) fn send_request(&self, req: Request) -> Result<Response, DaemonError> {
        self.request(req, None, RequestOrigin::InProcess)
    }

    pub(crate) fn send_request_with_deadline(
        &self,
        req: Request,
        deadline: Option<Instant>,
    ) -> Result<Response, DaemonError> {
        self.request(req, deadline, RequestOrigin::Ipc)
    }

    fn request(
        &self,
        req: Request,
        deadline: Option<Instant>,
        origin: RequestOrigin,
    ) -> Result<Response, DaemonError> {
        if !matches!(req, Request::Ping | Request::Activate) && deadline.is_some_and(|d| Instant::now() >= d) {
            return Err(DaemonError::Timeout {
                message: "request deadline expired before dispatch".into(),
            });
        }
        let (reply_tx, reply_rx) = mpsc::sync_channel(1);
        self.tx
            .send(WorkerCmd::Request {
                req,
                deadline,
                origin,
                reply: reply_tx,
            })
            .map_err(|_| Self::stopped_err())?;
        reply_rx.recv().map_err(|_| Self::stopped_err())?
    }

    pub(crate) fn set_watch_mode(&self, mode: WatchMode) -> Result<(), DaemonError> {
        let (reply, rx) = mpsc::sync_channel(1);
        self.tx.send(WorkerCmd::SetWatchMode { mode, reply })
            .map_err(|_| Self::stopped_err())?;
        rx.recv().map_err(|_| Self::stopped_err())
    }

    pub(crate) fn probe_devices(&self) -> Result<(), DaemonError> {
        let (reply, rx) = mpsc::sync_channel(1);
        self.tx.send(WorkerCmd::ProbeDevices { reply })
            .map_err(|_| Self::stopped_err())?;
        rx.recv().map_err(|_| Self::stopped_err())
    }

    pub(crate) fn panel_protect_manual(
        &self,
        path: Option<String>,
        expected_serial: Option<String>,
    ) -> Result<Option<Vec<u8>>, DaemonError> {
        let (reply_tx, reply_rx) = mpsc::sync_channel(1);
        self.tx
            .send(WorkerCmd::PanelProtectManual {
                path,
                expected_serial,
                reply: reply_tx,
            })
            .map_err(|_| Self::stopped_err())?;
        reply_rx.recv().map_err(|_| Self::stopped_err())?
    }

    pub(crate) fn experimental_write(
        &self,
        path: String,
        expected_serial: Option<String>,
        model: ModelId,
        id: String,
        value: i32,
        from_mode: String,
    ) -> Result<ExperimentalOutcome, ExperimentalFailure> {
        let stopped = |_| ExperimentalFailure::NotSent(Self::stopped_err());
        let (reply, rx) = mpsc::sync_channel(1);
        self.tx
            .send(WorkerCmd::ExperimentalWrite { path, expected_serial, model, id, value, from_mode, reply })
            .map_err(|_| stopped(()))?;
        rx.recv().map_err(|_| stopped(()))?
    }

    pub(crate) fn set_reminders_enabled(&self, enabled: bool) -> Result<(), DaemonError> {
        if !enabled {
            // Stop any in-progress multi-monitor poll loop BEFORE queuing the command.
            self.poll_active.store(false, Ordering::Release);
        }
        let (reply_tx, reply_rx) = mpsc::sync_channel(1);
        self.tx
            .send(WorkerCmd::SetRemindersEnabled {
                enabled,
                reply: reply_tx,
            })
            .map_err(|_| Self::stopped_err())?;
        reply_rx.recv().map_err(|_| Self::stopped_err())?
    }

    pub(crate) fn pause_reminder_polling(&self) -> Result<(), DaemonError> {
        self.poll_active.store(false, Ordering::Release);
        let (reply_tx, reply_rx) = mpsc::sync_channel(1);
        self.tx
            .send(WorkerCmd::PauseReminderPolling { reply: reply_tx })
            .map_err(|_| Self::stopped_err())?;
        reply_rx.recv().map_err(|_| Self::stopped_err())
    }

    pub(crate) fn reply_reminder(
        &self,
        id: u64,
        device_path: String,
        event: ReminderEvent,
        reply_choice: ReminderReply,
    ) -> Result<ReminderReplyOutcome, DaemonError> {
        let (reply_tx, reply_rx) = mpsc::sync_channel(1);
        self.tx
            .send(WorkerCmd::ReplyReminder {
                id,
                device_path,
                event,
                reply_choice,
                reply: reply_tx,
            })
            .map_err(|_| Self::stopped_err())?;
        reply_rx.recv().map_err(|_| Self::stopped_err())?
    }

    pub(crate) fn dismiss_reminder(&self, id: u64) -> Result<bool, DaemonError> {
        let (reply_tx, reply_rx) = mpsc::sync_channel(1);
        self.tx
            .send(WorkerCmd::DismissReminder {
                id,
                reply: reply_tx,
            })
            .map_err(|_| Self::stopped_err())?;
        reply_rx.recv().map_err(|_| Self::stopped_err())
    }

    pub(crate) fn shutdown(&self) {
        self.poll_active.store(false, Ordering::Release);
        let (reply_tx, reply_rx) = mpsc::sync_channel(1);
        if self
            .tx
            .send(WorkerCmd::Shutdown { reply: reply_tx })
            .is_ok()
        {
            let _ = reply_rx.recv();
        }
    }
}

/// Owned handle to the running HID worker thread.
pub(crate) struct ServiceWorker {
    sender: ServiceSender,
    handle: Option<JoinHandle<()>>,
}

impl ServiceWorker {
    pub(crate) fn spawn<T, F>(
        transport: T,
        config: &DaemonConfig,
        on_event: F,
    ) -> io::Result<(Self, ServiceSender)>
    where
        T: HardwareTransport,
        F: Fn(DaemonEvent) + Send + Sync + 'static,
    {
        let (tx, rx) = mpsc::channel::<WorkerCmd>();
        let poll_active = Arc::new(AtomicBool::new(false));
        let worker_poll_active = Arc::clone(&poll_active);
        let on_event: Arc<dyn Fn(DaemonEvent) + Send + Sync> = Arc::new(on_event);
        let worker_on_event = Arc::clone(&on_event);
        let config = config.clone();
        let handle = thread::Builder::new()
            .name("moncontrol-hid-worker".into())
            .spawn(move || {
                let mut state = WorkerState {
                    transport,
                    on_event: worker_on_event,
                    poll_interval: config.poll_interval.max(Duration::from_millis(1)),
                    reminder_ttl: config.reminder_ttl.max(Duration::from_millis(1)),
                    allow_reminders: config.allow_reminders,
                    state_sync_interval: config.state_sync_interval.max(Duration::from_millis(1)),
                    hotplug_interval: config.hotplug_interval.max(Duration::from_millis(1)),
                    hotplug_max_interval: config.hotplug_max_interval.max(config.hotplug_interval).max(Duration::from_millis(1)),
                    hotplug_backoff: config.hotplug_interval.max(Duration::from_millis(1)),
                    read_error_backoff: None,
                    watch_mode: WatchMode::Off,
                    next_watch: None,
                    probe_schedule: VecDeque::new(),
                    known_devices: None,
                    last_observed: HashMap::new(),
                    short_sync_after: None,
                    poll_active: worker_poll_active,
                    reminder_enabled: false,
                    next_poll: Instant::now(),
                    pending: HashMap::new(),
                    next_reminder_id: 1,
                };
                state.run(rx);
            })?;
        let sender = ServiceSender { tx, poll_active, on_event };
        Ok((
            Self {
                sender: sender.clone(),
                handle: Some(handle),
            },
            sender,
        ))
    }

    pub(crate) fn shutdown(&mut self) {
        if let Some(handle) = self.handle.take() {
            self.sender.shutdown();
            let _ = handle.join();
        }
    }
}

impl Drop for ServiceWorker {
    fn drop(&mut self) {
        self.shutdown();
    }
}

struct ActivePending<H> {
    reminder: PendingReminder,
    handle: H,
    expires_at: Instant,
}

struct WorkerState<T: HardwareTransport> {
    transport: T,
    on_event: Arc<dyn Fn(DaemonEvent) + Send + Sync>,
    poll_interval: Duration,
    reminder_ttl: Duration,
    allow_reminders: bool,
    poll_active: Arc<AtomicBool>,
    reminder_enabled: bool,
    next_poll: Instant,
    pending: HashMap<String, ActivePending<T::ReminderHandle>>,
    next_reminder_id: u64,
    state_sync_interval: Duration,
    hotplug_interval: Duration,
    hotplug_max_interval: Duration,
    hotplug_backoff: Duration,
    read_error_backoff: Option<Duration>,
    watch_mode: WatchMode,
    next_watch: Option<Instant>,
    probe_schedule: VecDeque<Instant>,
    known_devices: Option<Vec<DaemonDeviceInfo>>,
    last_observed: HashMap<String, ObservedDevice>,
    short_sync_after: Option<Instant>,
}

#[derive(PartialEq, Eq)]
struct ObservedDevice {
    serial: Option<String>,
    model: ModelId,
    values: Vec<u8>,
    status: Vec<u8>,
    hdr: Option<bool>,
}

impl From<&DaemonDeviceRead> for ObservedDevice {
    fn from(read: &DaemonDeviceRead) -> Self {
        Self {
            serial: read.serial.clone(),
            model: read.model,
            values: read.values.clone(),
            status: read.status.clone(),
            hdr: read.hdr,
        }
    }
}

impl<T: HardwareTransport> WorkerState<T> {
    fn earliest_expiry(&self) -> Option<Instant> {
        self.pending.values().map(|p| p.expires_at).min()
    }

    fn run(&mut self, rx: mpsc::Receiver<WorkerCmd>) {
        loop {
            // Requests always get priority; after ONE background action, drain again.
            loop {
                match rx.try_recv() {
                    Ok(cmd) => {
                        if self.handle_cmd(cmd) {
                            return;
                        }
                    }
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => {
                        self.clear_all_pending(ReminderClearReason::Disabled);
                        return;
                    }
                }
            }
            let now = Instant::now();
            self.expire_pending(now);
            if self.reminder_enabled && now >= self.next_poll {
                if self.poll_active.load(Ordering::Acquire) {
                    self.poll_reminders_tick();
                }
                self.next_poll = Instant::now() + self.poll_interval;
                continue;
            } else if self.probe_schedule.front().is_some_and(|t| now >= *t) {
                self.probe_tick();
                continue;
            } else if self.next_watch.is_some_and(|t| now >= t) {
                self.watch_tick();
                continue;
            }

            let command = match self.next_wakeup() {
                Some(at) => rx.recv_timeout(at.saturating_duration_since(Instant::now())),
                None => rx.recv().map_err(|_| RecvTimeoutError::Disconnected),
            };
            match command {
                Ok(cmd) => {
                    if self.handle_cmd(cmd) {
                        break;
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => {
                    self.clear_all_pending(ReminderClearReason::Disabled);
                    break;
                }
            }
        }
    }

    fn next_wakeup(&self) -> Option<Instant> {
        [
            self.earliest_expiry(),
            self.reminder_enabled.then_some(self.next_poll),
            self.probe_schedule.front().copied(),
            self.next_watch,
        ].into_iter().flatten().min()
    }

    /// Returns `true` when the worker should terminate.
    fn handle_cmd(&mut self, cmd: WorkerCmd) -> bool {
        match cmd {
            WorkerCmd::Request {
                req,
                deadline,
                origin,
                reply,
            } => {
                let res = self.handle_request(req, deadline, origin);
                let _ = reply.send(res);
                false
            }
            WorkerCmd::SetWatchMode { mode, reply } => {
                match mode {
                    WatchMode::Off => {
                        self.next_watch = None;
                        self.probe_schedule.clear();
                    }
                    WatchMode::Background => self.next_watch = None,
                    WatchMode::Active if self.watch_mode != WatchMode::Active => {
                        self.reset_backoffs();
                        let delay = if self.known_devices.as_ref().is_none_or(Vec::is_empty) {
                            self.hotplug_interval
                        } else {
                            self.state_sync_interval
                        };
                        self.next_watch = Some(Instant::now() + delay);
                    }
                    WatchMode::Active => {}
                }
                self.watch_mode = mode;
                let _ = reply.send(());
                false
            }
            WorkerCmd::ProbeDevices { reply } => {
                self.reset_backoffs();
                let now = Instant::now();
                self.probe_schedule = [now, now + self.hotplug_interval, now + self.hotplug_interval * 3].into();
                let _ = reply.send(());
                false
            }
            WorkerCmd::PanelProtectManual {
                path,
                expected_serial,
                reply,
            } => {
                let res = self.handle_panel_protect_manual(
                    path.as_deref(),
                    expected_serial.as_deref(),
                );
                let _ = reply.send(res);
                false
            }
            WorkerCmd::ExperimentalWrite { path, expected_serial, model, id, value, from_mode, reply } => {
                let _ = reply.send(self.handle_experimental_write(&path, expected_serial.as_deref(), model, &id, value, &from_mode));
                false
            }
            WorkerCmd::SetRemindersEnabled { enabled, reply } => {
                let res = if enabled {
                    if !self.allow_reminders {
                        Err(DaemonError::Busy {
                            message: "Panel Protect reminders require exclusive local daemon ownership".into(),
                        })
                    } else {
                        if !self.reminder_enabled {
                            self.reminder_enabled = true;
                            self.next_poll = Instant::now();
                        }
                        self.poll_active.store(true, Ordering::Release);
                        log::info!("panel protect reminder polling enabled (interval={:?}, ttl={:?})", self.poll_interval, self.reminder_ttl);
                        Ok(())
                    }
                } else {
                    self.reminder_enabled = false;
                    self.poll_active.store(false, Ordering::Release);
                    self.clear_all_pending(ReminderClearReason::Disabled);
                    log::info!("panel protect reminder polling disabled");
                    Ok(())
                };
                let _ = reply.send(res);
                false
            }
            WorkerCmd::PauseReminderPolling { reply } => {
                // Stop future reminder polling immediately without clearing any
                // already-consumed pending reminder that the host is currently
                // presenting via a fallback decision dialog.
                self.reminder_enabled = false;
                self.poll_active.store(false, Ordering::Release);
                log::info!("panel protect reminder polling paused (pending reminders retained)");
                let _ = reply.send(());
                false
            }
            WorkerCmd::ReplyReminder {
                id,
                device_path,
                event,
                reply_choice,
                reply,
            } => {
                let res = self.handle_reply_reminder(id, &device_path, event, reply_choice);
                let _ = reply.send(res);
                false
            }
            WorkerCmd::DismissReminder { id, reply } => {
                let removed = self.handle_dismiss_reminder(id);
                let _ = reply.send(removed);
                false
            }
            WorkerCmd::Shutdown { reply } => {
                self.watch_mode = WatchMode::Off;
                self.next_watch = None;
                self.probe_schedule.clear();
                self.reminder_enabled = false;
                self.poll_active.store(false, Ordering::Release);
                self.clear_all_pending(ReminderClearReason::Disabled);
                let _ = reply.send(());
                true
            }
        }
    }

    fn emit(&self, event: DaemonEvent) {
        (self.on_event)(event);
    }

    fn clear_all_pending(&mut self, reason: ReminderClearReason) {
        if self.pending.is_empty() {
            return;
        }
        let mut cleared: Vec<u64> = self
            .pending
            .drain()
            .map(|(_, active)| active.reminder.id)
            .collect();
        cleared.sort_unstable();
        for id in cleared {
            self.emit(DaemonEvent::ReminderCleared { id, reason });
        }
    }

    fn expire_pending(&mut self, now: Instant) {
        if self.pending.is_empty() {
            return;
        }
        let expired_keys: Vec<String> = self
            .pending
            .iter()
            .filter(|(_, active)| now >= active.expires_at)
            .map(|(k, _)| k.clone())
            .collect();
        if expired_keys.is_empty() {
            return;
        }
        let mut expired_ids = Vec::with_capacity(expired_keys.len());
        for key in expired_keys {
            // Removing drops the bound `ReminderHandle` immediately with zero HID sends.
            if let Some(active) = self.pending.remove(&key) {
                expired_ids.push(active.reminder.id);
            }
        }
        expired_ids.sort_unstable();
        for id in expired_ids {
            self.emit(DaemonEvent::ReminderCleared {
                id,
                reason: ReminderClearReason::Expired,
            });
        }
    }

    fn select_device(
        &mut self,
        requested_path: Option<&str>,
        expected_serial: Option<&str>,
        emit_changes: bool,
    ) -> Result<DeviceInfo, DaemonError> {
        let devices = self.transport.list().map_err(DaemonError::from_hid)?;
        self.reconcile_topology(&devices, emit_changes);
        let selected = match requested_path {
            Some(path) => devices
                .into_iter()
                .find(|d| d.path == path)
                .ok_or_else(|| DaemonError::NotFound {
                    message: format!("no supported MSI monitor found at device path {path:?}"),
                })?,
            None => match devices.len() {
                0 => {
                    return Err(DaemonError::NotFound {
                        message: "no supported MSI monitor found".into(),
                    });
                }
                1 => devices.into_iter().next().expect("single device"),
                _ => {
                    return Err(DaemonError::MultipleDevices {
                        devices: devices.into_iter().map(DaemonDeviceInfo::from).collect(),
                    });
                }
            },
        };
        if let Some(exp) = expected_serial
            && selected.serial.as_deref() != Some(exp)
        {
            return Err(DaemonError::NotFound {
                message: format!(
                    "connected monitor serial {:?} does not match expected serial {:?}",
                    selected.serial, exp
                ),
            });
        }
        Ok(selected)
    }

    fn handle_panel_protect_manual(
        &mut self,
        path: Option<&str>,
        expected_serial: Option<&str>,
    ) -> Result<Option<Vec<u8>>, DaemonError> {
        let selected = self.select_device(path, expected_serial, false)?;
        if !selected.model.info().panel_protect {
            return Err(DaemonError::Unsupported {
                message: format!(
                    "model {} does not support Panel Protect",
                    selected.model.info().key
                ),
            });
        }
        self.transport
            .panel_protect_short(&selected.path, expected_serial)
            .map_err(DaemonError::from_hid)
    }

    fn handle_experimental_write(
        &mut self,
        path: &str,
        expected_serial: Option<&str>,
        model: ModelId,
        id: &str,
        value: i32,
        from_mode: &str,
    ) -> Result<ExperimentalOutcome, ExperimentalFailure> {
        let selected = self.select_device(Some(path), expected_serial, false).map_err(ExperimentalFailure::NotSent)?;
        if selected.model != model {
            return Err(ExperimentalFailure::NotSent(DaemonError::from_hid(HidError::ModelMismatch)));
        }
        if !moncontrol_protocol::short_models::write::supports(selected.model, id) {
            return Err(ExperimentalFailure::NotSent(DaemonError::Refused(Refusal::ReadOnlyModel { model: selected.model })));
        }
        let write = self.transport.experimental_write(path, expected_serial, model, id, value, from_mode).map_err(|e| match e {
            ExperimentalError::Refused(r) => ExperimentalFailure::NotSent(DaemonError::Refused(r)),
            ExperimentalError::Hid(e) => ExperimentalFailure::NotSent(DaemonError::from_hid(e)),
            ExperimentalError::Unverified(e) => ExperimentalFailure::Unverified(e.to_string()),
        })?;
        // The whole state for display: the write itself read only what it checks.
        let read = match self.transport.read_device(path) {
            Ok(raw) => {
                let read = device_read_from_raw(raw);
                self.observe(&read, false);
                self.emit(DaemonEvent::DeviceUpdated(read.clone()));
                Some(read)
            }
            Err(e) => {
                log::warn!("reading the monitor after an experimental write failed: {e}");
                None
            }
        };
        self.defer_watch_after_write();
        Ok(ExperimentalOutcome { write, read })
    }

    fn handle_request(
        &mut self,
        req: Request,
        deadline: Option<Instant>,
        origin: RequestOrigin,
    ) -> Result<Response, DaemonError> {
        if matches!(req, Request::Ping) {
            return Ok(Response::Pong);
        }
        if matches!(req, Request::Activate) {
            self.emit(DaemonEvent::Activate);
            return Ok(Response::Activated);
        }
        if deadline.is_some_and(|d| Instant::now() >= d) {
            return Err(DaemonError::Timeout {
                message: "request deadline expired while queued in daemon".into(),
            });
        }
        let emit_changes = origin == RequestOrigin::Ipc && self.watch_mode != WatchMode::Off;
        match req {
            Request::Ping | Request::Activate => unreachable!("handled above"),
            Request::ListDevices => {
                let devices = self.transport.list().map_err(DaemonError::from_hid)?;
                self.reconcile_topology(&devices, emit_changes);
                let devices = devices
                    .into_iter()
                    .map(DaemonDeviceInfo::from)
                    .collect();
                Ok(Response::Devices { devices })
            }
            Request::ReadDevice { path } => {
                let selected = self.select_device(path.as_deref(), None, emit_changes)?;
                let raw = self
                    .transport
                    .read_device(&selected.path)
                    .map_err(DaemonError::from_hid)?;
                let read = device_read_from_raw(raw);
                self.observe(&read, emit_changes);
                Ok(Response::DeviceRead { read })
            }
            Request::ReadReports { path } => {
                let selected = self.select_device(path.as_deref(), None, emit_changes)?;
                let raw = self
                    .transport
                    .read_reports(&selected.path)
                    .map_err(DaemonError::from_hid)?;
                Ok(Response::Reports {
                    model: raw.info.model,
                    values: raw.values,
                    status: raw.status,
                })
            }
            Request::ProbeCandidates => {
                let candidates = self.transport.probe_candidates().map_err(DaemonError::from_hid)?;
                Ok(Response::ProbeCandidates {
                    candidates: candidates.into_iter().map(Into::into).collect(),
                })
            }
            Request::Probe { path, ids, pause } => {
                if ids.is_empty() || ids.len() > PROBE_BATCH || ids.iter().any(|&id| short::by_id(id).is_none()) {
                    return Err(DaemonError::InvalidRequest {
                        message: format!("a probe reads 1 to {PROBE_BATCH} commands from the read list"),
                    });
                }
                let batch = self.transport.probe(&path, &ids, pause).map_err(DaemonError::from_hid)?;
                Ok(Response::Probed { batch: batch.into() })
            }
            Request::PlanSet {
                path,
                expected_serial,
                id,
                value,
                confirm,
                reviewed,
                apply,
            } => {
                let confirmation = confirmation_for(confirm, reviewed.as_ref(), apply)?;
                self.handle_plan_tx(
                    path.as_deref(),
                    expected_serial.as_deref(),
                    apply,
                    deadline,
                    emit_changes,
                    move |model, values, status, hdr| {
                        model.plan_set_with(
                            values,
                            status,
                            Context { hdr_active: hdr },
                            &id,
                            value,
                            confirmation,
                        )
                    },
                )
            }
            Request::PlanSwitchMode {
                path,
                expected_serial,
                profile,
                confirm,
                reviewed,
                apply,
            } => {
                let confirmation = confirmation_for(confirm, reviewed.as_ref(), apply)?;
                self.handle_plan_tx(
                    path.as_deref(),
                    expected_serial.as_deref(),
                    apply,
                    deadline,
                    emit_changes,
                    move |model, values, status, hdr| {
                        model.plan_switch_mode_with(
                            values,
                            status,
                            Context { hdr_active: hdr },
                            &profile,
                            confirmation,
                        )
                    },
                )
            }
        }
    }

    fn handle_plan_tx<F>(
        &mut self,
        path: Option<&str>,
        expected_serial: Option<&str>,
        apply: bool,
        deadline: Option<Instant>,
        emit_changes: bool,
        plan_fn: F,
    ) -> Result<Response, DaemonError>
    where
        F: FnOnce(ModelId, &[u8], &[u8], Option<bool>) -> Result<Plan, Refusal>,
    {
        let selected = self.select_device(path, expected_serial, emit_changes)?;
        match self.transport.execute_plan_tx(
            &selected.path,
            expected_serial,
            apply,
            deadline,
            plan_fn,
        ) {
            Ok(PlanTxOutcome::NoChange { plan, read }) => {
                let model = read.info.model;
                let pre_read = device_read_from_raw(read);
                if apply {
                    self.observe(&pre_read, false);
                    self.defer_watch_after_write();
                    self.emit(DaemonEvent::DeviceUpdated(pre_read.clone()));
                } else if emit_changes {
                    self.observe(&pre_read, true);
                }
                Ok(Response::PlanOutcome {
                    outcome: Box::new(DaemonPlanOutcome {
                        model,
                        plan,
                        result: PlanExecResult::NoChange,
                        read: Some(pre_read),
                        mismatched: Vec::new(),
                    }),
                })
            }
            Ok(PlanTxOutcome::DryRun { plan, read }) => {
                let model = read.info.model;
                let pre_read = device_read_from_raw(read);
                if emit_changes {
                    self.observe(&pre_read, true);
                }
                Ok(Response::PlanOutcome {
                    outcome: Box::new(DaemonPlanOutcome {
                        model,
                        plan,
                        result: PlanExecResult::DryRun,
                        read: Some(pre_read),
                        mismatched: Vec::new(),
                    }),
                })
            }
            Ok(PlanTxOutcome::Applied { plan, read }) => {
                let model = read.info.model;
                let mismatched = read.mismatched.clone();
                let post_read = device_read_from_applied(read);
                self.observe(&post_read, false);
                self.defer_watch_after_write();
                let result = if mismatched.is_empty() {
                    PlanExecResult::Verified
                } else {
                    PlanExecResult::Mismatch
                };
                self.emit(DaemonEvent::DeviceUpdated(post_read.clone()));
                Ok(Response::PlanOutcome {
                    outcome: Box::new(DaemonPlanOutcome {
                        model,
                        plan,
                        result,
                        read: Some(post_read),
                        mismatched,
                    }),
                })
            }
            Err(PlanTxError::Refused(refusal)) => Err(DaemonError::Refused(refusal)),
            Err(PlanTxError::PostWriteRead { model, plan, error }) => {
                Err(DaemonError::PostWriteRead {
                    model,
                    plan,
                    message: error.to_string(),
                })
            }
            Err(PlanTxError::DeadlineExceeded) => Err(DaemonError::Timeout {
                message: "request deadline expired before sending write".into(),
            }),
            Err(PlanTxError::Hid(err)) => Err(DaemonError::from_hid(err)),
        }
    }

    fn observe(&mut self, read: &DaemonDeviceRead, emit_changes: bool) {
        if matches!(read.model, ModelId::Short(_)) {
            self.short_sync_after = Some(Instant::now() + Duration::from_secs(30));
        }
        let observed = ObservedDevice::from(read);
        if self.last_observed.get(&read.path) != Some(&observed) {
            self.last_observed.insert(read.path.clone(), observed);
            if emit_changes {
                self.emit(DaemonEvent::DeviceUpdated(read.clone()));
            }
        }
    }

    fn defer_watch_after_write(&mut self) {
        if self.watch_mode == WatchMode::Active {
            self.next_watch = Some(Instant::now() + self.state_sync_interval);
        }
    }

    fn clear_disconnected_pending(&mut self, devices: &[DeviceInfo]) {
        // Clear any pending reminder whose pinned (device_path, serial, model) disappeared.
        let mut disconnected_keys = Vec::new();
        for (key, active) in &self.pending {
            let p = &active.reminder;
            let still_present = devices
                .iter()
                .any(|d| d.path == p.device_path && d.serial == p.serial && d.model == p.model);
            if !still_present {
                disconnected_keys.push(key.clone());
            }
        }
        let mut disconnected_ids = Vec::with_capacity(disconnected_keys.len());
        for key in disconnected_keys {
            if let Some(active) = self.pending.remove(&key) {
                disconnected_ids.push(active.reminder.id);
            }
        }
        disconnected_ids.sort_unstable();
        for id in disconnected_ids {
            self.emit(DaemonEvent::ReminderCleared {
                id,
                reason: ReminderClearReason::Disconnected,
            });
        }
    }

    fn reconcile_topology(&mut self, devices: &[DeviceInfo], emit_changes: bool) -> bool {
        self.clear_disconnected_pending(devices);
        let mut canonical: Vec<_> = devices.iter().cloned().map(DaemonDeviceInfo::from).collect();
        canonical.sort_by(|a, b| (&a.path, &a.serial, a.model.info().key).cmp(&(&b.path, &b.serial, b.model.info().key)));
        let had_baseline = self.known_devices.is_some();
        let changed = self.known_devices.as_ref() != Some(&canonical);
        if changed {
            self.last_observed.retain(|path, old| devices.iter().any(|d| d.path == *path && d.serial == old.serial && d.model == old.model));
            if self.last_observed.is_empty() {
                self.short_sync_after = None;
            }
            self.known_devices = Some(canonical.clone());
            self.reset_backoffs();
            if had_baseline && emit_changes {
                self.emit(DaemonEvent::DevicesChanged(canonical));
            }
        }
        changed
    }

    fn reset_backoffs(&mut self) {
        self.hotplug_backoff = self.hotplug_interval;
        self.read_error_backoff = None;
    }

    fn watch_error(&mut self, err: &HidError) {
        log::debug!("device watch read/enumeration failed: {err}");
        self.read_error_backoff = Some(
            self.read_error_backoff.unwrap_or(self.state_sync_interval)
                .saturating_mul(2).min(DEFAULT_WATCH_ERROR_MAX_BACKOFF),
        );
    }

    fn sync_device_state(&mut self, dev: &DeviceInfo) {
        // Keep enumerating for hotplug at the usual cadence. Only throttle the costly sweep.
        if matches!(dev.model, ModelId::Short(_))
            && self.short_sync_after.is_some_and(|t| Instant::now() < t)
        {
            return;
        }
        match self.transport.read_device(&dev.path) {
            Ok(raw) => {
                self.read_error_backoff = None;
                self.observe(&device_read_from_raw(raw), true);
            }
            Err(err @ (HidError::NotFound | HidError::Hid(_))) => {
                self.watch_error(&err);
                match self.transport.list() {
                    Ok(devices) => { self.reconcile_topology(&devices, true); }
                    Err(err) => self.watch_error(&err),
                }
            }
            Err(err) => self.watch_error(&err),
        }
    }

    fn watch_tick(&mut self) {
        let was_connected = self.known_devices.as_ref().is_some_and(|devices| !devices.is_empty());
        match self.transport.list() {
            Ok(devices) => {
                let topology_changed = self.reconcile_topology(&devices, true);
                if devices.len() == 1 && !topology_changed {
                    self.sync_device_state(&devices[0]);
                }
            }
            Err(err) => self.watch_error(&err),
        }
        let disconnected = self.known_devices.as_ref().is_none_or(Vec::is_empty);
        let delay = if disconnected {
            // Active disconnect polling: 1 s, then 2 s, then a bounded 3 s.
            if !was_connected {
                self.hotplug_backoff = (self.hotplug_backoff + self.hotplug_interval).min(self.hotplug_max_interval);
            }
            self.hotplug_backoff
        } else {
            self.state_sync_interval
        };
        self.next_watch = Some(Instant::now() + self.read_error_backoff.unwrap_or(delay));
    }

    fn probe_tick(&mut self) {
        self.probe_schedule.pop_front();
        match self.transport.list() {
            Ok(devices) => {
                let changed = self.reconcile_topology(&devices, self.watch_mode != WatchMode::Off);
                if changed && self.watch_mode == WatchMode::Active {
                    self.next_watch = Some(Instant::now() + if devices.is_empty() {
                        self.hotplug_interval
                    } else {
                        self.state_sync_interval
                    });
                }
            }
            Err(err) => log::debug!("hotplug probe enumeration failed: {err}"),
        }
    }

    fn poll_reminders_tick(&mut self) {
        self.expire_pending(Instant::now());
        if !self.poll_active.load(Ordering::Acquire) {
            return;
        }
        let devices = match self.transport.list() {
            Ok(d) => d,
            Err(err) => {
                log::warn!("reminder poll device enumeration failed: {err}");
                return;
            }
        };
        self.reconcile_topology(&devices, self.watch_mode != WatchMode::Off);
        for d in &devices {
            // Check immediately before EACH device poll so disable/pause/shutdown halts
            // multi-monitor consume-on-read polling without waiting for the whole tick.
            if !self.poll_active.load(Ordering::Acquire) {
                return;
            }
            if !d.model.info().panel_protect || d.model.reminder_poll_command().is_none() {
                continue;
            }
            let (raw, handle) = match self.transport.poll_reminder(&d.path) {
                Ok(pair) => pair,
                Err(err) => {
                    log::warn!("panel protect reminder poll failed on {}: {err}", d.path);
                    continue;
                }
            };
            match d.model.decode_reminder(&raw) {
                None => {
                    drop(handle);
                }
                Some(ReminderPoll::Zero) => {
                    // Consume-on-read: keep any existing pending reminder alive and drop handle.
                    log::debug!(
                        "panel protect reminder poll zero on {}: raw={:02X?}",
                        d.path,
                        &raw[..raw.len().min(16)]
                    );
                    drop(handle);
                }
                Some(ReminderPoll::Event(ev)) => {
                    if let Some(existing) = self.pending.get(&d.path)
                        && existing.reminder.serial == d.serial
                        && existing.reminder.model == d.model
                        && existing.reminder.event == ev
                    {
                        // Deduplicate repeated observation of the same reminder event.
                        log::debug!(
                            "deduplicated repeated panel protect reminder event={ev:?} on {} (existing id={})",
                            d.path,
                            existing.reminder.id
                        );
                        drop(handle);
                        continue;
                    }
                    if let Some(old) = self.pending.remove(&d.path) {
                        self.emit(DaemonEvent::ReminderCleared {
                            id: old.reminder.id,
                            reason: ReminderClearReason::Superseded,
                        });
                    }
                    let id = self.next_reminder_id;
                    self.next_reminder_id += 1;
                    log::info!(
                        "panel protect reminder event received: id={id}, event={ev:?}, path={}, serial={:?}, raw={:02X?}",
                        d.path,
                        d.serial,
                        &raw[..raw.len().min(16)]
                    );
                    let pending = PendingReminder {
                        id,
                        device_path: d.path.clone(),
                        serial: d.serial.clone(),
                        model: d.model,
                        event: ev,
                        choices: ev.allowed_replies().to_vec(),
                        seen_at_ms: now_unix_ms(),
                    };
                    self.pending.insert(
                        d.path.clone(),
                        ActivePending {
                            reminder: pending.clone(),
                            handle,
                            expires_at: Instant::now() + self.reminder_ttl,
                        },
                    );
                    self.emit(DaemonEvent::ReminderDue(pending));
                }
                Some(ReminderPoll::UnknownCode { byte, code }) => {
                    drop(handle);
                    log::warn!(
                        "ignoring unknown panel protect reminder code on {}: byte=0x{byte:02X}, code={code:?}",
                        d.path
                    );
                }
                Some(ReminderPoll::Malformed) => {
                    drop(handle);
                    log::warn!(
                        "ignoring malformed panel protect reminder frame on {}: {:02X?}",
                        d.path,
                        &raw[..raw.len().min(16)]
                    );
                }
            }
        }
    }

    fn handle_reply_reminder(
        &mut self,
        id: u64,
        device_path: &str,
        event: ReminderEvent,
        reply_choice: ReminderReply,
    ) -> Result<ReminderReplyOutcome, DaemonError> {
        // Enforce host-side freshness boundary before acting on any reply (0 HID sends on expiry).
        self.expire_pending(Instant::now());

        let matched = self
            .pending
            .get(device_path)
            .filter(|a| {
                a.reminder.id == id
                    && a.reminder.device_path == device_path
                    && a.reminder.event == event
            })
            .map(|a| a.reminder.clone());
        let Some(pending) = matched else {
            return Err(DaemonError::StaleReminder {
                message: format!(
                    "no pending reminder matches id={id}, device={device_path:?}, event={event:?}"
                ),
            });
        };

        let devices = self.transport.list().map_err(DaemonError::from_hid)?;
        let still_connected = devices.iter().any(|d| {
            d.path == pending.device_path
                && d.serial == pending.serial
                && d.model == pending.model
        });
        if !still_connected {
            self.pending.remove(device_path);
            self.emit(DaemonEvent::ReminderCleared {
                id: pending.id,
                reason: ReminderClearReason::Disconnected,
            });
            return Err(DaemonError::StaleReminder {
                message: format!(
                    "monitor {:?} disconnected or changed before reminder reply",
                    pending.device_path
                ),
            });
        }

        // Validate against protocol reply matrix before mutating pending state or sending anything.
        if let Err(err) = pending.model.encode_reminder_reply(event, reply_choice) {
            return Err(DaemonError::InvalidReply {
                message: err.to_string(),
            });
        }

        // Remove pending atomically BEFORE transmitting: single-use, impossible to double-send.
        // We send on the exact opened handle bound at poll time — never reopening by path.
        let Some(active) = self.pending.remove(device_path) else {
            return Err(DaemonError::StaleReminder {
                message: format!("pending reminder id={id} was cleared concurrently"),
            });
        };

        match self
            .transport
            .send_reminder_reply_on(active.handle, event, reply_choice)
        {
            Ok(outcome) => {
                log::info!(
                    "panel protect reminder reply sent: id={}, event={event:?}, reply={reply_choice:?}, accepted={}, raw={:02X?}",
                    active.reminder.id,
                    outcome.accepted,
                    outcome.raw.as_deref().map(|r| &r[..r.len().min(16)])
                );
                self.emit(DaemonEvent::ReminderCleared {
                    id: active.reminder.id,
                    reason: ReminderClearReason::Replied(reply_choice),
                });
                Ok(outcome)
            }
            Err(err) => {
                let reason = if matches!(err, HidError::NotFound) {
                    ReminderClearReason::Disconnected
                } else {
                    ReminderClearReason::Dismissed
                };
                self.emit(DaemonEvent::ReminderCleared {
                    id: active.reminder.id,
                    reason,
                });
                Err(DaemonError::from_hid(err))
            }
        }
    }

    fn handle_dismiss_reminder(&mut self, id: u64) -> bool {
        let key = self
            .pending
            .iter()
            .find(|(_, a)| a.reminder.id == id)
            .map(|(k, _)| k.clone());
        let Some(key) = key else {
            return false;
        };
        if let Some(active) = self.pending.remove(&key) {
            self.emit(DaemonEvent::ReminderCleared {
                id: active.reminder.id,
                reason: ReminderClearReason::Dismissed,
            });
            return true;
        }
        false
    }
}

fn confirmation_for(
    confirm: bool,
    reviewed: Option<&WireReviewed>,
    apply: bool,
) -> Result<Confirmation, DaemonError> {
    let reviewed = reviewed
        .map(WireReviewed::decode)
        .transpose()
        .map_err(|message| DaemonError::InvalidRequest { message })?;
    Ok(Confirmation::for_request(confirm, reviewed, apply)?)
}

fn device_read_from_raw(raw: RawDeviceRead) -> DaemonDeviceRead {
    DaemonDeviceRead {
        path: raw.info.path,
        serial: raw.info.serial,
        product: raw.info.product,
        model: raw.info.model,
        values: raw.values,
        status: raw.status,
        hdr: raw.hdr,
    }
}

fn device_read_from_applied(applied: AppliedDeviceRead) -> DaemonDeviceRead {
    DaemonDeviceRead {
        path: applied.info.path,
        serial: applied.info.serial,
        product: applied.info.product,
        model: applied.info.model,
        values: applied.values,
        status: applied.status,
        hdr: Some(applied.hdr),
    }
}

fn now_unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis().min(u64::MAX as u128) as u64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::transport::{PlanTxError, PlanTxOutcome, RawReportsRead};
    use std::sync::atomic::AtomicUsize;

    struct BlockingListTransport {
        started_tx: mpsc::Sender<()>,
        release_rx: std::sync::Mutex<mpsc::Receiver<()>>,
        plan_calls: Arc<AtomicUsize>,
    }

    impl HardwareTransport for BlockingListTransport {
        type ReminderHandle = ();

        fn list(&self) -> Result<Vec<DeviceInfo>, HidError> {
            let _ = self.started_tx.send(());
            let _ = self
                .release_rx
                .lock()
                .unwrap()
                .recv_timeout(Duration::from_secs(2));
            Ok(vec![DeviceInfo {
                path: "/fake/x24-0".into(),
                serial: Some("SN001".into()),
                product: None,
                model: ModelId::Mpg322urQdOledX24,
            }])
        }

        fn read_device(&self, _path: &str) -> Result<RawDeviceRead, HidError> {
            Err(HidError::Unsupported)
        }

        fn read_reports(&self, _path: &str) -> Result<RawReportsRead, HidError> {
            Err(HidError::Unsupported)
        }

        fn execute_plan_tx<F>(
            &self,
            _path: &str,
            _expected_serial: Option<&str>,
            _apply: bool,
            _deadline: Option<Instant>,
            _plan_fn: F,
        ) -> Result<PlanTxOutcome, PlanTxError>
        where
            F: FnOnce(ModelId, &[u8], &[u8], Option<bool>) -> Result<Plan, Refusal>,
        {
            self.plan_calls.fetch_add(1, Ordering::SeqCst);
            Err(PlanTxError::Hid(HidError::Unsupported))
        }

        fn panel_protect_short(
            &self,
            _path: &str,
            _expected_serial: Option<&str>,
        ) -> Result<Option<Vec<u8>>, HidError> {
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

    #[test]
    fn queued_apply_request_rejected_after_deadline_with_zero_writes() {
        let (started_tx, started_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        let plan_calls = Arc::new(AtomicUsize::new(0));
        let transport = BlockingListTransport {
            started_tx,
            release_rx: std::sync::Mutex::new(release_rx),
            plan_calls: Arc::clone(&plan_calls),
        };
        let (mut worker, sender) = ServiceWorker::spawn(
            transport,
            &DaemonConfig { poll_interval: Duration::from_secs(60), ..DaemonConfig::default() },
            |_| {},
        )
        .expect("spawn worker");

        // Block the worker thread on an in-flight ListDevices call.
        let s1 = sender.clone();
        let blocker = thread::spawn(move || s1.send_request(Request::ListDevices));
        started_rx
            .recv_timeout(Duration::from_secs(1))
            .expect("worker entered list()");

        // Queue a PlanSet(apply=true) with a short deadline that will expire while queued.
        let s2 = sender.clone();
        let queued = thread::spawn(move || {
            s2.send_request_with_deadline(
                Request::PlanSet {
                    path: Some("/fake/x24-0".into()),
                    expected_serial: None,
                    id: "brightness".into(),
                    value: 69,
                    confirm: false,
                    reviewed: None,
                    apply: true,
                },
                Some(Instant::now() + Duration::from_millis(30)),
            )
        });

        // Wait until deadline expires, then release the blocking request.
        thread::sleep(Duration::from_millis(60));
        release_tx.send(()).unwrap();
        let _ = blocker.join().unwrap();
        let res = queued.join().unwrap();

        assert!(
            matches!(res, Err(DaemonError::Timeout { .. })),
            "expired queued write must fail with Timeout, got {res:?}"
        );
        assert_eq!(
            plan_calls.load(Ordering::SeqCst),
            0,
            "expired queued write must send ZERO bytes"
        );
        worker.shutdown();
    }
}
