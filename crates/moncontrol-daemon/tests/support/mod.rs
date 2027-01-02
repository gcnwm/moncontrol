//! Shared offline transport for daemon and full-stack app sync tests.
#![allow(dead_code)]

use moncontrol_daemon::{
    AppliedDeviceRead, DaemonConfig, DeviceInfo, HardwareTransport, HidError, PlanTxError, PlanTxOutcome,
    RawDeviceRead, RawReportsRead, ReminderReplyOutcome,
};
use moncontrol_protocol::{
    model::ModelId,
    plan::{ExecutablePlan, Refusal},
    reminder::{ReminderEvent, ReminderReply},
};
use std::{
    collections::{HashMap, VecDeque},
    path::PathBuf,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

pub const PATH: &str = "/fake/mpg322ur_qd_oled_x24";
pub const MODEL: ModelId = ModelId::Mpg322urQdOledX24;

pub fn config() -> DaemonConfig {
    DaemonConfig {
        enable_ipc: false,
        state_sync_interval: Duration::from_millis(30),
        hotplug_interval: Duration::from_millis(20),
        hotplug_max_interval: Duration::from_millis(60),
        poll_interval: Duration::from_millis(25),
        ..DaemonConfig::default()
    }
}

pub fn report(base: &str, kind: &str) -> Vec<u8> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("../../research/snapshots/{base}-{kind}.txt"));
    let text = std::fs::read_to_string(path).expect("read research report");
    let rx = text.lines().rfind(|line| line.starts_with("RX=")).expect("RX line");
    let bytes: Vec<u8> = rx[3..].split('-').map(|hex| u8::from_str_radix(hex, 16).unwrap()).collect();
    assert_eq!(bytes.len(), 257);
    bytes[1..].to_vec()
}

pub fn pad_short_frame(prefix: &[u8]) -> Vec<u8> {
    let mut frame = vec![0u8; 63];
    frame[..prefix.len()].copy_from_slice(prefix);
    frame
}

pub fn device(serial: &str) -> RawDeviceRead {
    RawDeviceRead {
        info: DeviceInfo {
            path: PATH.into(),
            serial: Some(serial.into()),
            product: Some("Offline monitor".into()),
            model: MODEL,
        },
        values: report("x24-presence-all-restored", "values"),
        status: report("x24-presence-all-restored", "status"),
        hdr: Some(false),
    }
}

pub fn copy_read(read: &RawDeviceRead) -> RawDeviceRead {
    RawDeviceRead { info: read.info.clone(), values: read.values.clone(), status: read.status.clone(), hdr: read.hdr }
}

pub struct PlanTxParams<'a> {
    pub expected_serial: Option<&'a str>,
    pub apply: bool,
    pub deadline: Option<Instant>,
}

pub struct PlanTxPreRead {
    pub info: DeviceInfo,
    pub model: ModelId,
    pub values: Vec<u8>,
    pub status: Vec<u8>,
    pub read_hdr: Option<bool>,
    pub plan_hdr: Option<bool>,
}

pub struct PlanTxApplied {
    pub values: Vec<u8>,
    pub status: Vec<u8>,
    pub hdr: Option<bool>,
    pub mismatched: Vec<usize>,
}

pub enum PlanTxApplyError {
    Hid(HidError),
    PostWriteRead(HidError),
}

pub fn execute_plan_tx<C, F>(
    ctx: &mut C,
    params: PlanTxParams<'_>,
    lookup_info: impl FnOnce(&mut C) -> Result<DeviceInfo, HidError>,
    read_pre: impl FnOnce(&mut C, DeviceInfo) -> Result<PlanTxPreRead, HidError>,
    plan_fn: F,
    apply_fn: impl FnOnce(&mut C, &ExecutablePlan) -> Result<PlanTxApplied, PlanTxApplyError>,
) -> Result<PlanTxOutcome, PlanTxError>
where
    F: FnOnce(ModelId, &[u8], &[u8], Option<bool>) -> Result<ExecutablePlan, Refusal>,
{
    if params.deadline.is_some_and(|d| Instant::now() >= d) {
        return Err(PlanTxError::DeadlineExceeded);
    }
    let info = lookup_info(ctx).map_err(PlanTxError::Hid)?;
    if let Some(exp) = params.expected_serial
        && info.serial.as_deref() != Some(exp)
    {
        return Err(PlanTxError::Hid(HidError::NotFound));
    }
    let pre = read_pre(ctx, info).map_err(PlanTxError::Hid)?;
    let model = pre.model;
    let plan = plan_fn(model, &pre.values, &pre.status, pre.plan_hdr).map_err(PlanTxError::Refused)?;
    let pre_read = RawDeviceRead { info: pre.info, values: pre.values, status: pre.status, hdr: pre.read_hdr };
    if plan.wire_changes.is_empty() {
        return Ok(PlanTxOutcome::NoChange { plan: plan.into_preview(), read: pre_read });
    }
    if !params.apply {
        return Ok(PlanTxOutcome::DryRun { plan: plan.into_preview(), read: pre_read });
    }
    if params.deadline.is_some_and(|d| Instant::now() >= d) {
        return Err(PlanTxError::DeadlineExceeded);
    }
    let info = pre_read.info;
    match apply_fn(ctx, &plan) {
        Ok(applied) => Ok(PlanTxOutcome::Applied {
            plan: plan.into_preview(),
            read: AppliedDeviceRead {
                info,
                values: applied.values,
                status: applied.status,
                hdr: applied.hdr,
                mismatched: applied.mismatched,
            },
        }),
        Err(PlanTxApplyError::PostWriteRead(error)) => {
            Err(PlanTxError::PostWriteRead { model, plan: Box::new(plan.into_preview()), error })
        }
        Err(PlanTxApplyError::Hid(error)) => Err(PlanTxError::Hid(error)),
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum PanelProtectBehavior {
    #[default]
    Panic,
    Accept,
}

#[derive(Default)]
pub struct DeviceConfig {
    pub connection_id: u64,
    pub fail_hdr: bool,
    pub unknown_hdr: bool,
    pub mismatch_offsets: Vec<usize>,
    pub fail_post_write_read: bool,
    pub poll_queue: VecDeque<Vec<u8>>,
}

#[derive(Debug)]
pub struct FakeReminderHandle {
    pub path: String,
    pub serial: Option<String>,
    pub connection_id: u64,
}

pub type PollHook = Arc<dyn Fn(&str) + Send + Sync>;

#[derive(Default)]
pub struct State {
    pub next_conn_id: u64,
    pub devices: Vec<RawDeviceRead>,
    pub device_config: HashMap<String, DeviceConfig>,
    pub panel_protect: PanelProtectBehavior,
    pub lists: Vec<Instant>,
    pub reads: Vec<Instant>,
    pub read_errors: VecDeque<HidError>,
    pub reverse_order: bool,
    pub detach_on_read: bool,
    pub disconnect_after_write: bool,
    pub detached: Option<RawDeviceRead>,
    pub plan_tx_calls: usize,
    pub writes: usize,
    pub polls: usize,
    pub polled_paths: Vec<String>,
    pub panel_protect_calls: usize,
    pub model_on_open: Option<ModelId>,
    /// Monitors not opened yet: the model each reports, or `None` if it can't be opened.
    pub unidentified: HashMap<String, Option<ModelId>>,
    pub identify_opens: usize,
    pub replies: usize,
    pub sent_replies: Vec<(String, ReminderEvent, ReminderReply, Vec<u8>)>,
    pub reminder: bool,
    pub on_poll: Option<PollHook>,
}

impl State {
    pub fn device(&self, path: &str) -> &RawDeviceRead {
        self.devices.iter().find(|d| d.info.path == path).unwrap()
    }

    pub fn device_mut(&mut self, path: &str) -> &mut RawDeviceRead {
        self.devices.iter_mut().find(|d| d.info.path == path).unwrap()
    }
}

#[derive(Clone, Default)]
pub struct Fake(pub Arc<Mutex<State>>);

impl Fake {
    pub fn single() -> Self {
        let fake = Self::default();
        fake.edit(|state| state.devices.push(device("one")));
        fake
    }

    pub fn empty() -> Self {
        let fake = Self::default();
        fake.edit(|state| state.panel_protect = PanelProtectBehavior::Accept);
        fake
    }

    pub fn single_mpg322ur_qd_oled_x24() -> Self {
        let fake = Self::empty();
        fake.add_mpg322ur_qd_oled_x24("/fake/mpg322ur_qd_oled_x24-0", Some("SN001"));
        fake
    }

    pub fn add_mpg322ur_qd_oled_x24(&self, path: &str, serial: Option<&str>) {
        let read = RawDeviceRead {
            info: DeviceInfo {
                path: path.to_owned(),
                serial: serial.map(str::to_owned),
                product: Some("MPG 322UR X24".to_owned()),
                model: MODEL,
            },
            values: report("x24-presence-all-restored", "values"),
            status: report("x24-presence-all-restored", "status"),
            hdr: Some(false),
        };
        self.edit(|state| {
            state.next_conn_id += 1;
            let connection_id = state.next_conn_id;
            if let Some(existing) = state.devices.iter_mut().find(|d| d.info.path == path) {
                *existing = read;
            } else {
                state.devices.push(read);
            }
            state.device_config.insert(path.to_owned(), DeviceConfig { connection_id, ..Default::default() });
        });
    }

    pub fn remove_device(&self, path: &str) {
        self.edit(|state| {
            state.devices.retain(|d| d.info.path != path);
            state.device_config.remove(path);
        });
    }

    pub fn set_serial(&self, path: &str, serial: Option<&str>) {
        self.edit(|state| state.device_mut(path).info.serial = serial.map(str::to_owned));
    }

    pub fn set_value_byte(&self, path: &str, offset: usize, byte: u8) {
        self.edit(|state| state.device_mut(path).values[offset] = byte);
    }

    pub fn set_fail_hdr(&self, path: &str, fail: bool) {
        self.edit(|state| state.device_config.entry(path.to_owned()).or_default().fail_hdr = fail);
    }

    pub fn set_unknown_hdr(&self, path: &str, unknown: bool) {
        self.edit(|state| state.device_config.entry(path.to_owned()).or_default().unknown_hdr = unknown);
    }

    pub fn push_poll(&self, path: &str, frame: Vec<u8>) {
        self.edit(|state| state.device_config.entry(path.to_owned()).or_default().poll_queue.push_back(frame));
    }

    pub fn set_mismatch_offsets(&self, path: &str, offsets: Vec<usize>) {
        self.edit(|state| state.device_config.entry(path.to_owned()).or_default().mismatch_offsets = offsets);
    }

    pub fn set_fail_post_write_read(&self, path: &str, fail: bool) {
        self.edit(|state| state.device_config.entry(path.to_owned()).or_default().fail_post_write_read = fail);
    }

    pub fn set_on_poll(&self, hook: impl Fn(&str) + Send + Sync + 'static) {
        self.edit(|state| state.on_poll = Some(Arc::new(hook)));
    }

    pub fn edit<R>(&self, f: impl FnOnce(&mut State) -> R) -> R {
        f(&mut self.0.lock().unwrap())
    }

    pub fn counts(&self) -> (usize, usize) {
        self.edit(|state| (state.lists.len(), state.reads.len()))
    }

    pub fn plan_tx_calls(&self) -> usize {
        self.edit(|state| state.plan_tx_calls)
    }

    pub fn apply_calls(&self) -> usize {
        self.edit(|state| state.writes)
    }

    pub fn poll_calls(&self) -> usize {
        self.edit(|state| state.polls)
    }

    pub fn polled_paths(&self) -> Vec<String> {
        self.edit(|state| state.polled_paths.clone())
    }

    pub fn panel_protect_calls(&self) -> usize {
        self.edit(|state| state.panel_protect_calls)
    }

    pub fn sent_replies(&self) -> Vec<(String, ReminderEvent, ReminderReply, Vec<u8>)> {
        self.edit(|state| state.sent_replies.clone())
    }
}

impl HardwareTransport for Fake {
    type ReminderHandle = FakeReminderHandle;

    fn list(&self) -> Result<Vec<DeviceInfo>, HidError> {
        self.edit(|state| {
            state.lists.push(Instant::now());
            if state.reverse_order {
                state.devices.reverse();
            }
            Ok(state.devices.iter().map(|read| read.info.clone()).collect())
        })
    }

    fn identify(&self, device: &DeviceInfo) -> Result<ModelId, HidError> {
        self.edit(|state| {
            let Some(&reported) = state.unidentified.get(&device.path) else { return Ok(device.model) };
            state.identify_opens += 1;
            let model = reported.ok_or(HidError::Busy)?;
            state.unidentified.remove(&device.path);
            state.device_mut(&device.path).info.model = model;
            Ok(model)
        })
    }

    fn read_device(&self, path: &str) -> Result<RawDeviceRead, HidError> {
        self.edit(|state| {
            state.reads.push(Instant::now());
            if let Some(model) = state.model_on_open
                && let Some(device) = state.devices.iter_mut().find(|d| d.info.path == path)
            {
                device.info.model = model;
            }
            if state.detach_on_read {
                state.detach_on_read = false;
                state.devices.clear();
            }
            if let Some(error) = state.read_errors.pop_front() {
                return Err(error);
            }
            let read = state.devices.iter().find(|read| read.info.path == path).ok_or(HidError::NotFound)?;
            if state.device_config.get(path).is_some_and(|c| c.fail_hdr) {
                return Err(HidError::Timeout { what: "HDR status" });
            }
            Ok(copy_read(read))
        })
    }

    fn read_reports(&self, path: &str) -> Result<RawReportsRead, HidError> {
        self.edit(|state| {
            let read = state.devices.iter().find(|read| read.info.path == path).ok_or(HidError::NotFound)?;
            Ok(RawReportsRead { info: read.info.clone(), values: read.values.clone(), status: read.status.clone() })
        })
    }

    fn execute_plan_tx<F>(
        &self,
        path: &str,
        serial: Option<&str>,
        apply: bool,
        deadline: Option<Instant>,
        plan_fn: F,
    ) -> Result<PlanTxOutcome, PlanTxError>
    where
        F: FnOnce(ModelId, &[u8], &[u8], Option<bool>) -> Result<ExecutablePlan, Refusal>,
    {
        self.edit(|state| {
            execute_plan_tx(
                state,
                PlanTxParams { expected_serial: serial, apply, deadline },
                |state| {
                    state.plan_tx_calls += 1;
                    state
                        .devices
                        .iter()
                        .find(|read| read.info.path == path)
                        .map(|read| read.info.clone())
                        .ok_or(HidError::NotFound)
                },
                |state, info| {
                    let cfg = state.device_config.get(path);
                    if cfg.is_some_and(|c| c.fail_hdr) {
                        return Err(HidError::Timeout { what: "HDR status" });
                    }
                    let unknown_hdr = cfg.is_some_and(|c| c.unknown_hdr);
                    let read = state.devices.iter().find(|read| read.info.path == path).ok_or(HidError::NotFound)?;
                    Ok(PlanTxPreRead {
                        model: info.model,
                        info,
                        values: read.values.clone(),
                        status: read.status.clone(),
                        read_hdr: read.hdr,
                        plan_hdr: if unknown_hdr { None } else { read.hdr },
                    })
                },
                plan_fn,
                |state, plan| {
                    state.writes += 1;
                    if state.device_config.get(path).is_some_and(|c| c.fail_post_write_read) {
                        return Err(PlanTxApplyError::PostWriteRead(HidError::PostWriteRead(Box::new(
                            HidError::Timeout { what: "a stable snapshot" },
                        ))));
                    }
                    let mismatch_offsets =
                        state.device_config.get(path).map(|c| c.mismatch_offsets.clone()).unwrap_or_default();
                    let read = state
                        .devices
                        .iter_mut()
                        .find(|read| read.info.path == path)
                        .ok_or(PlanTxApplyError::Hid(HidError::NotFound))?;
                    let mut after_values = plan.expected_values().to_vec();
                    for &off in &mismatch_offsets {
                        if let Some(old) = read.values.get(off).copied() {
                            after_values[off] = old;
                        }
                    }
                    let mismatched = read.info.model.verify(plan, &after_values);
                    if mismatched.is_empty() {
                        read.values = after_values.clone();
                    }
                    let status = read.status.clone();
                    let hdr = read.hdr;
                    if state.disconnect_after_write {
                        state.disconnect_after_write = false;
                        state.detached = Some(copy_read(read));
                        state.devices.clear();
                        return Err(PlanTxApplyError::PostWriteRead(HidError::NotFound));
                    }
                    Ok(PlanTxApplied { values: after_values, status, hdr, mismatched })
                },
            )
        })
    }

    fn panel_protect_short(&self, path: &str, expected_serial: Option<&str>) -> Result<Option<Vec<u8>>, HidError> {
        self.edit(|state| {
            if state.panel_protect == PanelProtectBehavior::Panic {
                panic!("sync must not start maintenance");
            }
            let dev = state.devices.iter().find(|read| read.info.path == path).ok_or(HidError::NotFound)?;
            if let Some(exp) = expected_serial
                && dev.info.serial.as_deref() != Some(exp)
            {
                return Err(HidError::NotFound);
            }
            state.panel_protect_calls += 1;
            Ok(Some(b"5600+\r".to_vec()))
        })
    }

    fn poll_reminder(&self, path: &str) -> Result<(Vec<u8>, Self::ReminderHandle), HidError> {
        let (frame, handle, hook) = self.edit(|state| {
            state.polls += 1;
            state.polled_paths.push(path.to_owned());
            let hook = state.on_poll.clone();
            if let Some(model) = state.model_on_open
                && let Some(device) = state.devices.iter_mut().find(|d| d.info.path == path)
            {
                device.info.model = model;
            }
            let info = state.devices.iter().find(|read| read.info.path == path).ok_or(HidError::NotFound)?.info.clone();
            if !info.model.info().panel_protect {
                return Err(HidError::Unsupported);
            }
            let queued = state.device_config.get_mut(path).and_then(|c| c.poll_queue.pop_front());
            let frame = queued.unwrap_or_else(|| {
                if std::mem::take(&mut state.reminder) {
                    pad_short_frame(b"6b00;30001\r")
                } else {
                    pad_short_frame(b"6b00;30000\r")
                }
            });
            let connection_id = state.device_config.get(path).map_or(0, |c| c.connection_id);
            let handle = FakeReminderHandle { path: info.path, serial: info.serial, connection_id };
            Ok((frame, handle, hook))
        })?;
        if let Some(h) = hook {
            h(path);
        }
        Ok((frame, handle))
    }

    fn send_reminder_reply_on(
        &self,
        handle: Self::ReminderHandle,
        event: ReminderEvent,
        reply: ReminderReply,
    ) -> Result<ReminderReplyOutcome, HidError> {
        self.edit(|state| {
            let dev = state
                .devices
                .iter()
                .find(|read| read.info.path == handle.path && read.info.serial == handle.serial)
                .ok_or(HidError::NotFound)?;
            // Enforce handle identity: if the monitor disconnected and a replacement plugged into
            // the same path (even with `serial: None`), the old handle is invalid!
            let current_conn_id = state.device_config.get(&handle.path).map_or(0, |c| c.connection_id);
            if current_conn_id != handle.connection_id {
                return Err(HidError::NotFound);
            }
            let wire =
                dev.info.model.encode_reminder_reply(event, reply).map_err(HidError::InvalidReminderReply)?.to_vec();
            state.replies += 1;
            state.sent_replies.push((handle.path, event, reply, wire));
            Ok(ReminderReplyOutcome { accepted: true, raw: Some(pad_short_frame(b"5600+\r")) })
        })
    }
}

pub fn wait(mut predicate: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(3);
    while !predicate() {
        assert!(Instant::now() < deadline, "offline condition timed out");
        std::thread::sleep(Duration::from_millis(2));
    }
}
