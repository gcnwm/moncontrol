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
    let text = std::fs::read_to_string(path).unwrap();
    text.lines().rfind(|line| line.starts_with("RX=")).unwrap()[3..]
        .split('-')
        .skip(1)
        .map(|hex| u8::from_str_radix(hex, 16).unwrap())
        .collect()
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

#[derive(Default)]
pub struct State {
    pub devices: Vec<RawDeviceRead>,
    pub lists: Vec<Instant>,
    pub reads: Vec<Instant>,
    pub read_errors: VecDeque<HidError>,
    pub reverse_order: bool,
    pub detach_on_read: bool,
    pub disconnect_after_write: bool,
    pub detached: Option<RawDeviceRead>,
    pub writes: usize,
    pub polls: usize,
    pub model_on_open: Option<ModelId>,
    /// Monitors not opened yet: the model each reports, or `None` if it can't be opened.
    pub unidentified: HashMap<String, Option<ModelId>>,
    pub identify_opens: usize,
    pub replies: usize,
    pub reminder: bool,
}

#[derive(Clone, Default)]
pub struct Fake(pub Arc<Mutex<State>>);

impl Fake {
    pub fn single() -> Self {
        let fake = Self::default();
        fake.edit(|state| state.devices.push(device("one")));
        fake
    }

    pub fn edit<R>(&self, f: impl FnOnce(&mut State) -> R) -> R {
        f(&mut self.0.lock().unwrap())
    }

    pub fn counts(&self) -> (usize, usize) {
        self.edit(|state| (state.lists.len(), state.reads.len()))
    }
}

impl HardwareTransport for Fake {
    type ReminderHandle = DeviceInfo;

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
            state.devices.iter_mut().find(|d| d.info.path == device.path).unwrap().info.model = model;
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
            state.devices.iter().find(|read| read.info.path == path).map(copy_read).ok_or(HidError::NotFound)
        })
    }

    fn read_reports(&self, path: &str) -> Result<RawReportsRead, HidError> {
        let read = self.read_device(path)?;
        Ok(RawReportsRead { info: read.info, values: read.values, status: read.status })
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
            if deadline.is_some_and(|deadline| Instant::now() >= deadline) {
                return Err(PlanTxError::DeadlineExceeded);
            }
            let read = state
                .devices
                .iter_mut()
                .find(|read| {
                    read.info.path == path && serial.is_none_or(|serial| read.info.serial.as_deref() == Some(serial))
                })
                .ok_or(PlanTxError::Hid(HidError::NotFound))?;
            let plan = plan_fn(read.info.model, &read.values, &read.status, read.hdr).map_err(PlanTxError::Refused)?;
            if plan.wire_changes.is_empty() {
                return Ok(PlanTxOutcome::NoChange { plan: plan.into_preview(), read: copy_read(read) });
            }
            if !apply {
                return Ok(PlanTxOutcome::DryRun { plan: plan.into_preview(), read: copy_read(read) });
            }
            read.values = plan.expected_values().to_vec();
            state.writes += 1;
            if state.disconnect_after_write {
                state.disconnect_after_write = false;
                state.detached = Some(copy_read(read));
                state.devices.clear();
                return Err(PlanTxError::PostWriteRead {
                    model: MODEL,
                    plan: Box::new(plan.into_preview()),
                    error: HidError::NotFound,
                });
            }
            Ok(PlanTxOutcome::Applied {
                plan: plan.into_preview(),
                read: AppliedDeviceRead {
                    info: read.info.clone(),
                    values: read.values.clone(),
                    status: read.status.clone(),
                    hdr: read.hdr,
                    mismatched: Vec::new(),
                },
            })
        })
    }

    fn panel_protect_short(&self, _: &str, _: Option<&str>) -> Result<Option<Vec<u8>>, HidError> {
        panic!("sync must not start maintenance");
    }

    fn poll_reminder(&self, path: &str) -> Result<(Vec<u8>, Self::ReminderHandle), HidError> {
        self.edit(|state| {
            state.polls += 1;
            if let Some(model) = state.model_on_open
                && let Some(device) = state.devices.iter_mut().find(|d| d.info.path == path)
            {
                device.info.model = model;
            }
            let info = state.devices.iter().find(|read| read.info.path == path).ok_or(HidError::NotFound)?.info.clone();
            if !info.model.info().panel_protect {
                return Err(HidError::Unsupported);
            }
            let frame = if std::mem::take(&mut state.reminder) { b"6b00;30001\r" } else { b"6b00;30000\r" };
            let mut raw = vec![0; 63];
            raw[..frame.len()].copy_from_slice(frame);
            Ok((raw, info))
        })
    }

    fn send_reminder_reply_on(
        &self,
        handle: Self::ReminderHandle,
        _: ReminderEvent,
        _: ReminderReply,
    ) -> Result<ReminderReplyOutcome, HidError> {
        self.edit(|state| {
            if !state.devices.iter().any(|read| read.info.path == handle.path && read.info.serial == handle.serial) {
                return Err(HidError::NotFound);
            }
            state.replies += 1;
            Ok(ReminderReplyOutcome { accepted: true, raw: None })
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
