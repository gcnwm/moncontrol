//! Experimental writes to read-only short-command models: in-process only, never over IPC.

use moncontrol_daemon::{
    DaemonConfig, DaemonError, DaemonEvent, DaemonHost, ExperimentalError, ExperimentalFailure, ExperimentalWrite,
    HardwareTransport, PlanTxError, PlanTxOutcome, RawDeviceRead, RawReportsRead, ReminderReplyOutcome,
};
use moncontrol_hid::{DeviceInfo, HidError};
use moncontrol_protocol::model::ModelId;
use moncontrol_protocol::plan::{Plan, Refusal};
use moncontrol_protocol::reminder::{ReminderEvent, ReminderReply};
use moncontrol_protocol::short_models::ShortModel;
use std::sync::{Arc, Mutex, mpsc};
use std::time::Instant;

const SHORT: ModelId = ModelId::Short(ShortModel::Mpg271qrx);

struct Fake {
    model: ModelId,
    result: Mutex<Option<Result<ExperimentalWrite, ExperimentalError>>>,
    writes: Arc<Mutex<Vec<(String, i32, String)>>>,
    read_fails: bool,
}

impl HardwareTransport for Fake {
    type ReminderHandle = ();

    fn list(&self) -> Result<Vec<DeviceInfo>, HidError> {
        Ok(vec![DeviceInfo { path: "/fake/0".into(), serial: Some("SN1".into()), product: None, model: self.model }])
    }
    fn read_device(&self, _: &str) -> Result<RawDeviceRead, HidError> {
        if self.read_fails {
            return Err(HidError::Timeout { what: "values" });
        }
        Ok(RawDeviceRead { info: self.list()?.remove(0), values: vec![0; 11], status: Vec::new(), hdr: None })
    }
    fn read_reports(&self, _: &str) -> Result<RawReportsRead, HidError> {
        Err(HidError::Unsupported)
    }
    fn experimental_write(
        &self,
        _: &str,
        serial: Option<&str>,
        model: ModelId,
        id: &str,
        value: i32,
        mode: &str,
    ) -> Result<ExperimentalWrite, ExperimentalError> {
        assert_eq!((serial, model), (Some("SN1"), self.model));
        self.writes.lock().unwrap().push((id.into(), value, mode.into()));
        self.result.lock().unwrap().take().expect("one write only")
    }
    fn execute_plan_tx<F>(
        &self,
        _: &str,
        _: Option<&str>,
        _: bool,
        _: Option<Instant>,
        _: F,
    ) -> Result<PlanTxOutcome, PlanTxError>
    where
        F: FnOnce(ModelId, &[u8], &[u8], Option<bool>) -> Result<Plan, Refusal>,
    {
        Err(PlanTxError::Refused(Refusal::ReadOnlyModel { model: self.model }))
    }
    fn panel_protect_short(&self, _: &str, _: Option<&str>) -> Result<Option<Vec<u8>>, HidError> {
        Err(HidError::Unsupported)
    }
    fn poll_reminder(&self, _: &str) -> Result<(Vec<u8>, ()), HidError> {
        Err(HidError::Unsupported)
    }
    fn send_reminder_reply_on(
        &self,
        _: (),
        _: ReminderEvent,
        _: ReminderReply,
    ) -> Result<ReminderReplyOutcome, HidError> {
        Err(HidError::Unsupported)
    }
}

type Writes = Arc<Mutex<Vec<(String, i32, String)>>>;

fn start(
    model: ModelId,
    result: Result<ExperimentalWrite, ExperimentalError>,
    read_fails: bool,
) -> (DaemonHost, Writes, mpsc::Receiver<DaemonEvent>) {
    let writes = Writes::default();
    let fake = Fake { model, result: Mutex::new(Some(result)), writes: writes.clone(), read_fails };
    let (tx, rx) = mpsc::channel();
    let config = DaemonConfig { enable_ipc: false, ..DaemonConfig::default() };
    let host = DaemonHost::start(config, fake, move |e| {
        let _ = tx.send(e);
    })
    .unwrap();
    (host, writes, rx)
}

fn done() -> ExperimentalWrite {
    ExperimentalWrite { from: 70, to: 60, read_back: Some(60), acknowledged: true, unexpected: Vec::new() }
}

#[test]
fn a_write_reaches_the_monitor_once_and_the_new_state_is_announced() {
    let (host, writes, events) = start(SHORT, Ok(done()), false);
    let outcome = host.handle().experimental_write("/fake/0", Some("SN1"), SHORT, "brightness", 60, "user").unwrap();
    assert_eq!(outcome.write, done());
    assert_eq!(*writes.lock().unwrap(), [("brightness".to_owned(), 60, "user".to_owned())]);
    let read = outcome.read.unwrap();
    assert!(events.try_iter().any(|e| e == DaemonEvent::DeviceUpdated(read.clone())));
}

#[test]
fn a_failed_display_read_keeps_the_verified_result() {
    let (host, _, _events) = start(SHORT, Ok(done()), true);
    let outcome = host.handle().experimental_write("/fake/0", Some("SN1"), SHORT, "brightness", 60, "user").unwrap();
    assert_eq!((outcome.write, outcome.read), (done(), None));
}

#[test]
fn other_settings_models_and_monitors_never_reach_the_transport() {
    let refused = |model: ModelId, serial, id| {
        let (host, writes, _events) = start(model, Ok(done()), false);
        let err = host.handle().experimental_write("/fake/0", Some(serial), model, id, 1, "user").unwrap_err();
        assert!(writes.lock().unwrap().is_empty());
        err
    };
    for id in [
        "input_source",
        "kvm_upstream",
        "type_c_pd_charge",
        "pixel_shift",
        "static_screen_detection",
        "professional_mode",
    ] {
        assert!(
            matches!(
                refused(SHORT, "SN1", id),
                ExperimentalFailure::NotSent(DaemonError::Refused(Refusal::ReadOnlyModel { .. }))
            ),
            "{id}"
        );
    }
    for model in [ModelId::Mpg271qrQdOledX50, ModelId::Mpg322urQdOledX24] {
        assert!(matches!(refused(model, "SN1", "brightness"), ExperimentalFailure::NotSent(DaemonError::Refused(_))));
    }
    assert!(matches!(refused(SHORT, "SN2", "brightness"), ExperimentalFailure::NotSent(DaemonError::NotFound { .. })));
}

/// The owner turned this on for one model; another one now sits at the same path.
#[test]
fn a_monitor_of_another_model_gets_nothing() {
    let (host, writes, _events) = start(ModelId::Short(ShortModel::Mpg321urx), Ok(done()), false);
    let err = host.handle().experimental_write("/fake/0", Some("SN1"), SHORT, "brightness", 60, "user").unwrap_err();
    assert!(matches!(err, ExperimentalFailure::NotSent(DaemonError::ModelMismatch { .. })));
    assert!(writes.lock().unwrap().is_empty());
}

#[test]
fn an_unverified_write_is_told_apart_from_one_not_sent() {
    let lost = || HidError::Timeout { what: "UART version" };
    let run = |result| {
        start(SHORT, Err(result), false)
            .0
            .handle()
            .experimental_write("/fake/0", Some("SN1"), SHORT, "contrast", 60, "user")
            .unwrap_err()
    };
    assert!(matches!(run(ExperimentalError::Unverified(lost())), ExperimentalFailure::Unverified(_)));
    assert!(matches!(run(ExperimentalError::Hid(lost())), ExperimentalFailure::NotSent(DaemonError::Timeout { .. })));
}
