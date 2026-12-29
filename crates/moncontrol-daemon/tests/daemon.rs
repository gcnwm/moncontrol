#[cfg(unix)]
use moncontrol_daemon::ResponseEnvelope;
use moncontrol_daemon::{
    AppliedDeviceRead, DaemonConfig, DaemonError, DaemonEvent, DaemonHost, HardwareTransport, IpcClient,
    IpcClientError, IpcEndpoint, IpcStartError, MAX_REQUEST_BYTES, PROTOCOL_VERSION, PlanExecResult, PlanTxError,
    PlanTxOutcome, RawDeviceRead, RawReportsRead, ReminderClearReason, ReminderReplyOutcome, Request, Response,
};
use moncontrol_hid::{DeviceInfo, HidError, PROBE_BATCH};
use moncontrol_protocol::model::ModelId;
use moncontrol_protocol::plan::{Change, Effect, ExecutablePlan, PlanFingerprint, Refusal, Reviewed};
use moncontrol_protocol::profiles::import_gi_export;
use moncontrol_protocol::reminder::{ReminderEvent, ReminderReply};
use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

fn research() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../research")
}

fn load_report(name: &str) -> Vec<u8> {
    let text = std::fs::read_to_string(research().join("snapshots").join(name)).expect("read research report");
    let rx = text.lines().rfind(|l| l.starts_with("RX=")).expect("RX line");
    let bytes: Vec<u8> = rx[3..].split('-').map(|h| u8::from_str_radix(h, 16).unwrap()).collect();
    assert_eq!(bytes.len(), 257);
    bytes[1..].to_vec()
}

fn load_fps_profile() -> moncontrol_protocol::profiles::ModeProfile {
    let raw = std::fs::read_to_string(research().join("backup/current_config.txt")).expect("read GI export");
    import_gi_export(&raw)
        .expect("import GI export")
        .into_iter()
        .find(|p| p.profile.mode == "fps")
        .expect("fps profile")
        .profile
}

fn pad_short_frame(prefix: &[u8]) -> Vec<u8> {
    let mut frame = vec![0u8; 63];
    frame[..prefix.len()].copy_from_slice(prefix);
    frame
}

#[derive(Clone)]
struct FakeDevice {
    connection_id: u64,
    info: DeviceInfo,
    values: Vec<u8>,
    status: Vec<u8>,
    hdr: bool,
    fail_hdr: bool,
    unknown_hdr: bool,
    mismatch_offsets: Vec<usize>,
    fail_post_write_read: bool,
    poll_queue: VecDeque<Vec<u8>>,
    default_poll: Vec<u8>,
}

type PollHook = Arc<dyn Fn(&str) + Send + Sync>;

#[derive(Default)]
struct FakeState {
    next_conn_id: u64,
    order: Vec<String>,
    devices: HashMap<String, FakeDevice>,
    plan_tx_calls: usize,
    apply_calls: usize,
    poll_calls: usize,
    polled_paths: Vec<String>,
    panel_protect_calls: usize,
    sent_replies: Vec<(String, ReminderEvent, ReminderReply, Vec<u8>)>,
    on_poll: Option<PollHook>,
}

#[derive(Debug)]
struct FakeReminderHandle {
    path: String,
    connection_id: u64,
}

#[derive(Clone)]
struct FakeTransport {
    state: Arc<Mutex<FakeState>>,
}

impl FakeTransport {
    fn empty() -> Self {
        Self { state: Arc::new(Mutex::new(FakeState::default())) }
    }

    fn single_mpg322ur_qd_oled_x24() -> Self {
        let t = Self::empty();
        t.add_mpg322ur_qd_oled_x24("/fake/mpg322ur_qd_oled_x24-0", Some("SN001"));
        t
    }

    fn add_mpg322ur_qd_oled_x24(&self, path: &str, serial: Option<&str>) {
        let values = load_report("x24-presence-all-restored-values.txt");
        let status = load_report("x24-presence-all-restored-status.txt");
        let info = DeviceInfo {
            path: path.to_owned(),
            serial: serial.map(str::to_owned),
            product: Some("MPG 322UR X24".to_owned()),
            model: ModelId::Mpg322urQdOledX24,
        };
        let mut st = self.state.lock().unwrap();
        st.next_conn_id += 1;
        let connection_id = st.next_conn_id;
        if !st.devices.contains_key(path) {
            st.order.push(path.to_owned());
        }
        st.devices.insert(
            path.to_owned(),
            FakeDevice {
                connection_id,
                info,
                values,
                status,
                hdr: false,
                fail_hdr: false,
                unknown_hdr: false,
                mismatch_offsets: Vec::new(),
                fail_post_write_read: false,
                poll_queue: VecDeque::new(),
                default_poll: pad_short_frame(b"6b00;30000\r"),
            },
        );
    }

    fn remove_device(&self, path: &str) {
        let mut st = self.state.lock().unwrap();
        st.order.retain(|p| p != path);
        st.devices.remove(path);
    }

    fn set_serial(&self, path: &str, serial: Option<&str>) {
        let mut st = self.state.lock().unwrap();
        st.devices.get_mut(path).unwrap().info.serial = serial.map(str::to_owned);
    }

    fn set_value_byte(&self, path: &str, offset: usize, byte: u8) {
        let mut st = self.state.lock().unwrap();
        st.devices.get_mut(path).unwrap().values[offset] = byte;
    }

    fn set_fail_hdr(&self, path: &str, fail: bool) {
        let mut st = self.state.lock().unwrap();
        st.devices.get_mut(path).unwrap().fail_hdr = fail;
    }

    fn set_unknown_hdr(&self, path: &str, unknown: bool) {
        let mut st = self.state.lock().unwrap();
        st.devices.get_mut(path).unwrap().unknown_hdr = unknown;
    }

    fn push_poll(&self, path: &str, frame: Vec<u8>) {
        let mut st = self.state.lock().unwrap();
        st.devices.get_mut(path).unwrap().poll_queue.push_back(frame);
    }

    fn set_mismatch_offsets(&self, path: &str, offsets: Vec<usize>) {
        let mut st = self.state.lock().unwrap();
        st.devices.get_mut(path).unwrap().mismatch_offsets = offsets;
    }

    fn set_fail_post_write_read(&self, path: &str, fail: bool) {
        let mut st = self.state.lock().unwrap();
        st.devices.get_mut(path).unwrap().fail_post_write_read = fail;
    }

    fn set_on_poll(&self, hook: impl Fn(&str) + Send + Sync + 'static) {
        let mut st = self.state.lock().unwrap();
        st.on_poll = Some(Arc::new(hook));
    }

    fn plan_tx_calls(&self) -> usize {
        self.state.lock().unwrap().plan_tx_calls
    }

    fn apply_calls(&self) -> usize {
        self.state.lock().unwrap().apply_calls
    }

    fn poll_calls(&self) -> usize {
        self.state.lock().unwrap().poll_calls
    }

    fn polled_paths(&self) -> Vec<String> {
        self.state.lock().unwrap().polled_paths.clone()
    }

    fn panel_protect_calls(&self) -> usize {
        self.state.lock().unwrap().panel_protect_calls
    }

    fn sent_replies(&self) -> Vec<(String, ReminderEvent, ReminderReply, Vec<u8>)> {
        self.state.lock().unwrap().sent_replies.clone()
    }
}

impl HardwareTransport for FakeTransport {
    type ReminderHandle = FakeReminderHandle;

    fn list(&self) -> Result<Vec<DeviceInfo>, HidError> {
        let st = self.state.lock().unwrap();
        Ok(st.order.iter().map(|p| st.devices[p].info.clone()).collect())
    }

    fn identify(&self, device: &DeviceInfo) -> Result<ModelId, HidError> {
        Ok(device.model)
    }

    fn read_device(&self, path: &str) -> Result<RawDeviceRead, HidError> {
        let st = self.state.lock().unwrap();
        let dev = st.devices.get(path).ok_or(HidError::NotFound)?;
        if dev.fail_hdr {
            return Err(HidError::Timeout { what: "HDR status" });
        }
        Ok(RawDeviceRead {
            info: dev.info.clone(),
            values: dev.values.clone(),
            status: dev.status.clone(),
            hdr: Some(dev.hdr),
        })
    }

    fn read_reports(&self, path: &str) -> Result<RawReportsRead, HidError> {
        let st = self.state.lock().unwrap();
        let dev = st.devices.get(path).ok_or(HidError::NotFound)?;
        Ok(RawReportsRead { info: dev.info.clone(), values: dev.values.clone(), status: dev.status.clone() })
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
        let mut st = self.state.lock().unwrap();
        st.plan_tx_calls += 1;
        let dev = st.devices.get_mut(path).ok_or(PlanTxError::Hid(HidError::NotFound))?;
        if let Some(exp) = expected_serial
            && dev.info.serial.as_deref() != Some(exp)
        {
            return Err(PlanTxError::Hid(HidError::NotFound));
        }
        if dev.fail_hdr {
            return Err(PlanTxError::Hid(HidError::Timeout { what: "HDR status" }));
        }
        let model = dev.info.model;
        let pre_read = RawDeviceRead {
            info: dev.info.clone(),
            values: dev.values.clone(),
            status: dev.status.clone(),
            hdr: Some(dev.hdr),
        };
        let hdr = (!dev.unknown_hdr).then_some(dev.hdr);
        let plan = plan_fn(model, &pre_read.values, &pre_read.status, hdr).map_err(PlanTxError::Refused)?;

        if plan.wire_changes.is_empty() {
            return Ok(PlanTxOutcome::NoChange { plan: plan.into_preview(), read: pre_read });
        }
        if !apply {
            return Ok(PlanTxOutcome::DryRun { plan: plan.into_preview(), read: pre_read });
        }
        if deadline.is_some_and(|d| Instant::now() >= d) {
            return Err(PlanTxError::DeadlineExceeded);
        }

        st.apply_calls += 1;
        let dev = st.devices.get_mut(path).ok_or(PlanTxError::Hid(HidError::NotFound))?;
        if dev.fail_post_write_read {
            return Err(PlanTxError::PostWriteRead {
                model,
                plan: Box::new(plan.into_preview()),
                error: HidError::PostWriteRead(Box::new(HidError::Timeout { what: "a stable snapshot" })),
            });
        }
        let mut after_values = plan.expected_values().to_vec();
        for &off in &dev.mismatch_offsets {
            if let Some(old) = dev.values.get(off).copied() {
                after_values[off] = old;
            }
        }
        let mismatched = model.verify(&plan, &after_values);
        if mismatched.is_empty() {
            dev.values = after_values.clone();
        }
        Ok(PlanTxOutcome::Applied {
            plan: plan.into_preview(),
            read: AppliedDeviceRead {
                info: dev.info.clone(),
                values: after_values,
                status: dev.status.clone(),
                hdr: Some(dev.hdr),
                mismatched,
            },
        })
    }

    fn panel_protect_short(&self, path: &str, expected_serial: Option<&str>) -> Result<Option<Vec<u8>>, HidError> {
        let mut st = self.state.lock().unwrap();
        let dev = st.devices.get(path).ok_or(HidError::NotFound)?;
        if let Some(exp) = expected_serial
            && dev.info.serial.as_deref() != Some(exp)
        {
            return Err(HidError::NotFound);
        }
        st.panel_protect_calls += 1;
        Ok(Some(b"5600+\r".to_vec()))
    }

    fn poll_reminder(&self, path: &str) -> Result<(Vec<u8>, Self::ReminderHandle), HidError> {
        let (frame, handle, hook) = {
            let mut st = self.state.lock().unwrap();
            st.poll_calls += 1;
            st.polled_paths.push(path.to_owned());
            let hook = st.on_poll.clone();
            let dev = st.devices.get_mut(path).ok_or(HidError::NotFound)?;
            let frame = dev.poll_queue.pop_front().unwrap_or_else(|| dev.default_poll.clone());
            let handle = FakeReminderHandle { path: path.to_owned(), connection_id: dev.connection_id };
            (frame, handle, hook)
        };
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
        let mut st = self.state.lock().unwrap();
        let dev = st.devices.get(&handle.path).ok_or(HidError::NotFound)?;
        // Enforce handle identity: if the monitor disconnected and a replacement plugged into
        // the same path (even with `serial: None`), the old handle is invalid!
        if dev.connection_id != handle.connection_id {
            return Err(HidError::NotFound);
        }
        let wire = dev.info.model.encode_reminder_reply(event, reply).map_err(HidError::InvalidReminderReply)?.to_vec();
        st.sent_replies.push((handle.path, event, reply, wire));
        Ok(ReminderReplyOutcome { accepted: true, raw: Some(pad_short_frame(b"5600+\r")) })
    }
}

static NEXT_ENDPOINT_ID: AtomicU64 = AtomicU64::new(0);

struct TempEndpoint {
    #[cfg(unix)]
    dir: PathBuf,
    endpoint: IpcEndpoint,
}

impl TempEndpoint {
    fn new(tag: &str) -> Self {
        let id = NEXT_ENDPOINT_ID.fetch_add(1, Ordering::Relaxed);
        #[cfg(unix)]
        {
            let dir = PathBuf::from(format!("/tmp/mc-d-{}-{}-{id}", std::process::id(), tag));
            let _ = std::fs::remove_dir_all(&dir);
            let sock = dir.join("d.sock");
            Self { dir, endpoint: IpcEndpoint::unix_socket(sock) }
        }
        #[cfg(windows)]
        {
            let name = format!(r"\\.\pipe\moncontrol-test-{}-{}-{id}", std::process::id(), tag);
            Self { endpoint: IpcEndpoint::named_pipe(name) }
        }
    }
}

impl Drop for TempEndpoint {
    fn drop(&mut self) {
        #[cfg(unix)]
        {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }
}

fn wait_for_event(rx: &mpsc::Receiver<DaemonEvent>, timeout: Duration) -> DaemonEvent {
    rx.recv_timeout(timeout).expect("expected DaemonEvent before timeout")
}

fn wait_until(timeout: Duration, mut pred: impl FnMut() -> bool) {
    let start = Instant::now();
    while !pred() {
        assert!(start.elapsed() < timeout, "condition timed out");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn ipc_roundtrip_ping_list_read_set_apply_events_and_single_instance_guard() {
    let tmp = TempEndpoint::new("rt");
    let transport = FakeTransport::single_mpg322ur_qd_oled_x24();
    let (ev_tx, ev_rx) = mpsc::channel();

    let host = DaemonHost::start(
        DaemonConfig {
            endpoint: Some(tmp.endpoint.clone()),
            enable_ipc: true,
            poll_interval: Duration::from_secs(60),
            ..DaemonConfig::default()
        },
        transport.clone(),
        move |ev| {
            let _ = ev_tx.send(ev);
        },
    )
    .expect("start daemon host");

    assert!(host.is_ipc_owner());
    assert!(host.handle().is_ipc_owner());

    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let IpcEndpoint::UnixSocket(ref sock_path) = tmp.endpoint;
        let dir_meta = std::fs::symlink_metadata(&tmp.dir).expect("dir meta");
        assert_eq!(dir_meta.mode() & 0o777, 0o700);
        let sock_meta = std::fs::symlink_metadata(sock_path).expect("sock meta");
        assert_eq!(sock_meta.mode() & 0o777, 0o600);
    }

    // Second daemon on same live endpoint must fail with AlreadyRunning without hijacking.
    let second = DaemonHost::start(
        DaemonConfig {
            endpoint: Some(tmp.endpoint.clone()),
            enable_ipc: true,
            poll_interval: Duration::from_secs(60),
            ..DaemonConfig::default()
        },
        FakeTransport::empty(),
        |_| {},
    );
    assert!(matches!(second, Err(IpcStartError::AlreadyRunning)));

    let mut client = IpcClient::connect(&tmp.endpoint).expect("connect ipc client");
    assert!(matches!(client.request(Request::Ping {}).unwrap(), Response::Pong));

    let devices = match client.request(Request::ListDevices {}).unwrap() {
        Response::Devices { devices } => devices,
        other => panic!("unexpected response: {other:?}"),
    };
    assert_eq!(devices.len(), 1);
    assert_eq!(devices[0].path, "/fake/mpg322ur_qd_oled_x24-0");
    assert_eq!(devices[0].serial.as_deref(), Some("SN001"));
    assert_eq!(devices[0].product.as_deref(), Some("MPG 322UR X24"));
    assert_eq!(devices[0].model.as_ref().unwrap().key, "mpg322ur_qd_oled_x24");

    let read = match client.request(Request::ReadDevice { path: None }).unwrap() {
        Response::DeviceRead { read } => read,
        other => panic!("unexpected response: {other:?}"),
    };
    assert_eq!(read.device.model.unwrap().key, "mpg322ur_qd_oled_x24");
    assert_eq!(read.hdr, Some(false));
    assert!(!read.settings.is_empty());

    // Dry-run does zero writes and emits no DeviceUpdated.
    let dry = match client
        .request(Request::PlanSet {
            path: None,
            expected_serial: None,
            id: "brightness".into(),
            value: 69,
            confirm: false,
            reviewed: None,
            apply: false,
        })
        .unwrap()
    {
        Response::PlanOutcome { outcome } => outcome,
        other => panic!("unexpected response: {other:?}"),
    };
    assert_eq!(dry.result, PlanExecResult::DryRun);
    assert_eq!(dry.plan["wire_changes"].as_array().unwrap().len(), 1);
    assert_eq!(transport.apply_calls(), 0);
    assert!(ev_rx.try_recv().is_err());

    // Confirmation refusal on side-effect setting.
    let refused = client.request(Request::PlanSet {
        path: None,
        expected_serial: None,
        id: "mprt".into(),
        value: 1,
        confirm: false,
        reviewed: None,
        apply: true,
    });
    assert!(matches!(
            refused,
    Err(IpcClientError::Daemon(e)) if e.data["code"]=="needs_confirmation" && e.data["id"]=="mprt"
        ));
    assert_eq!(transport.apply_calls(), 0);

    // Confirmed apply succeeds and pushes DaemonEvent::DeviceUpdated to host.
    let applied = match client
        .request(Request::PlanSet {
            path: None,
            expected_serial: None,
            id: "brightness".into(),
            value: 69,
            confirm: false,
            reviewed: None,
            apply: true,
        })
        .unwrap()
    {
        Response::PlanOutcome { outcome } => outcome,
        other => panic!("unexpected response: {other:?}"),
    };
    assert_eq!(applied.result, PlanExecResult::Verified);
    assert!(applied.mismatched.is_empty());
    assert_eq!(transport.apply_calls(), 1);
    let ev = wait_for_event(&ev_rx, Duration::from_secs(1));
    match ev {
        DaemonEvent::DeviceUpdated(updated) => {
            assert_eq!(updated.values[72], 0x30 + 69);
        }
        other => panic!("expected DeviceUpdated, got {other:?}"),
    }

    // Clean shutdown works quickly even with `client` still open and unlinks Unix socket.
    let shutdown_start = Instant::now();
    host.shutdown();
    assert!(shutdown_start.elapsed() < Duration::from_secs(1), "shutdown should not hang waiting on idle IPC clients");
    #[cfg(unix)]
    {
        let IpcEndpoint::UnixSocket(ref sock_path) = tmp.endpoint;
        assert!(!sock_path.exists(), "Unix socket must be unlinked on shutdown");
    }
}

#[cfg(unix)]
#[test]
fn ipc_recovers_stale_socket_and_refuses_regular_file() {
    use std::os::unix::net::UnixListener;

    // Stale socket: bound and dropped without unlinking.
    let tmp = TempEndpoint::new("stale");
    std::fs::create_dir_all(&tmp.dir).expect("create dir");
    let IpcEndpoint::UnixSocket(ref sock_path) = tmp.endpoint;
    let stale_listener = UnixListener::bind(sock_path).expect("bind stale listener");
    drop(stale_listener);
    assert!(sock_path.exists());

    let host = DaemonHost::start(
        DaemonConfig {
            endpoint: Some(tmp.endpoint.clone()),
            enable_ipc: true,
            poll_interval: Duration::from_secs(60),
            ..DaemonConfig::default()
        },
        FakeTransport::empty(),
        |_| {},
    )
    .expect("daemon should recover stale socket");
    let mut client = IpcClient::connect(&tmp.endpoint).expect("connect recovered socket");
    assert!(matches!(client.request(Request::Ping {}).unwrap(), Response::Pong));
    host.shutdown();

    // Regular file at socket path: must be refused and NOT deleted.
    let tmp_file = TempEndpoint::new("regfile");
    std::fs::create_dir_all(&tmp_file.dir).expect("create dir");
    let IpcEndpoint::UnixSocket(ref reg_path) = tmp_file.endpoint;
    std::fs::write(reg_path, b"do not delete").expect("write regular file");
    let err = DaemonHost::start(
        DaemonConfig {
            endpoint: Some(tmp_file.endpoint.clone()),
            enable_ipc: true,
            poll_interval: Duration::from_secs(60),
            ..DaemonConfig::default()
        },
        FakeTransport::empty(),
        |_| {},
    );
    assert!(matches!(err, Err(IpcStartError::Io(_))));
    assert_eq!(std::fs::read(reg_path).unwrap(), b"do not delete");
}

#[test]
fn ipc_mismatch_post_write_read_and_switch_mode() {
    let tmp = TempEndpoint::new("plan");
    let transport = FakeTransport::single_mpg322ur_qd_oled_x24();
    let (ev_tx, ev_rx) = mpsc::channel();

    let host = DaemonHost::start(
        DaemonConfig {
            endpoint: Some(tmp.endpoint.clone()),
            enable_ipc: true,
            poll_interval: Duration::from_secs(60),
            ..DaemonConfig::default()
        },
        transport.clone(),
        move |ev| {
            let _ = ev_tx.send(ev);
        },
    )
    .expect("start daemon");

    let mut client = IpcClient::connect(&tmp.endpoint).expect("connect");

    // Verification mismatch returns Mismatch with offsets and emits DeviceUpdated.
    transport.set_mismatch_offsets("/fake/mpg322ur_qd_oled_x24-0", vec![72]);
    let mm = match client
        .request(Request::PlanSet {
            path: None,
            expected_serial: None,
            id: "brightness".into(),
            value: 69,
            confirm: false,
            reviewed: None,
            apply: true,
        })
        .unwrap()
    {
        Response::PlanOutcome { outcome } => outcome,
        other => panic!("unexpected response: {other:?}"),
    };
    assert_eq!(mm.result, PlanExecResult::Mismatch);
    assert_eq!(mm.mismatched, vec![72]);
    assert_eq!(transport.apply_calls(), 1);
    assert!(matches!(wait_for_event(&ev_rx, Duration::from_secs(1)), DaemonEvent::DeviceUpdated(_)));

    // PostWriteRead preserves model, plan, and message over IPC.
    transport.set_mismatch_offsets("/fake/mpg322ur_qd_oled_x24-0", Vec::new());
    transport.set_fail_post_write_read("/fake/mpg322ur_qd_oled_x24-0", true);
    let pwr = client.request(Request::PlanSet {
        path: None,
        expected_serial: None,
        id: "brightness".into(),
        value: 69,
        confirm: false,
        reviewed: None,
        apply: true,
    });
    match pwr {
        Err(IpcClientError::Daemon(e)) => {
            assert_eq!(e.kind, "verification_read_failed");
            assert_eq!(e.data["model"], "mpg322ur_qd_oled_x24");
            assert_eq!(e.data["plan"]["id"], "brightness");
            assert_eq!(e.data["plan"]["wire_changes"].as_array().unwrap().len(), 1);
            assert!(e.message.contains("post-write read-back failed"));
        }
        other => panic!("expected PostWriteRead, got {other:?}"),
    }
    assert_eq!(transport.apply_calls(), 2);

    // PlanSwitchMode requires confirm, dry-runs with confirm, and applies cleanly.
    transport.set_fail_post_write_read("/fake/mpg322ur_qd_oled_x24-0", false);
    let gi = std::fs::read_to_string(research().join("backup/current_config.txt")).unwrap();
    let unconfirmed = client.request(Request::PlanSwitchMode {
        path: None,
        expected_serial: None,
        mode: "fps".into(),
        gi: gi.clone(),
        confirm: false,
        reviewed: None,
        apply: true,
    });
    let mode_fp = match unconfirmed {
        Err(IpcClientError::Daemon(e)) if e.data["code"] == "needs_confirmation" && e.data["id"] == "mode" => {
            e.data["fingerprint"].as_str().unwrap().to_owned()
        }
        other => panic!("expected NeedsConfirmation with a fingerprint, got {other:?}"),
    };
    assert_eq!(transport.apply_calls(), 2);

    // A bare `confirm` on an apply is refused: only a reviewed fingerprint confirms a send.
    let bare = client.request(Request::PlanSwitchMode {
        path: None,
        expected_serial: None,
        mode: "fps".into(),
        gi: gi.clone(),
        confirm: true,
        reviewed: None,
        apply: true,
    });
    assert!(matches!(bare,Err(IpcClientError::Daemon(ref e)) if e.data["code"]=="unreviewed_confirm"), "{bare:?}");
    assert_eq!(transport.apply_calls(), 2);

    let dry_mode = match client
        .request(Request::PlanSwitchMode {
            path: None,
            expected_serial: None,
            mode: "fps".into(),
            gi: gi.clone(),
            confirm: true,
            reviewed: None,
            apply: false,
        })
        .unwrap()
    {
        Response::PlanOutcome { outcome } => outcome,
        other => panic!("unexpected response: {other:?}"),
    };
    assert_eq!(dry_mode.result, PlanExecResult::DryRun);
    assert_eq!(dry_mode.plan["id"], "mode");
    assert_eq!(transport.apply_calls(), 2);

    let applied_mode = match client
        .request(Request::PlanSwitchMode {
            path: None,
            expected_serial: None,
            mode: "fps".into(),
            gi: gi.clone(),
            confirm: true,
            reviewed: Some(moncontrol_daemon::WireReviewed { fingerprint: mode_fp, from_mode: Some("user".into()) }),
            apply: true,
        })
        .unwrap()
    {
        Response::PlanOutcome { outcome } => outcome,
        other => panic!("unexpected response: {other:?}"),
    };
    assert_eq!(applied_mode.result, PlanExecResult::Verified);
    assert_eq!(transport.apply_calls(), 3);
    assert!(matches!(wait_for_event(&ev_rx, Duration::from_secs(1)), DaemonEvent::DeviceUpdated(_)));

    host.shutdown();
}

#[test]
fn ipc_version_mismatch_oversized_frame_and_multiple_devices() {
    let tmp = TempEndpoint::new("guard");
    let transport = FakeTransport::empty();
    transport.add_mpg322ur_qd_oled_x24("/fake/mon-a", Some("AAA"));
    transport.add_mpg322ur_qd_oled_x24("/fake/mon-b", Some("BBB"));

    let host = DaemonHost::start(
        DaemonConfig {
            endpoint: Some(tmp.endpoint.clone()),
            enable_ipc: true,
            poll_interval: Duration::from_secs(60),
            ..DaemonConfig::default()
        },
        transport,
        |_| {},
    )
    .expect("start daemon");

    let mut client = IpcClient::connect(&tmp.endpoint).expect("connect");

    // Version mismatch returns structured VersionMismatch error.
    let vm = client.request_with_version(17, Request::Ping {});
    assert!(matches!(
            vm,
    Err(IpcClientError::Daemon(e)) if e.kind=="daemon_version_mismatch" && e.data["daemon"]==PROTOCOL_VERSION && e.data["client"]==17
        ));

    let oversized = Request::PlanSwitchMode {
        path: None,
        expected_serial: None,
        mode: "fps".into(),
        gi: "\"".repeat(MAX_REQUEST_BYTES / 2),
        confirm: false,
        reviewed: None,
        apply: false,
    };
    assert!(matches!(client.request(oversized),Err(IpcClientError::Protocol(e)) if e.contains("request exceeds")));
    // The same connection must still be usable after local rejection.
    // Multiple devices selection rules.
    let multi = client.request(Request::ReadDevice { path: None });
    match multi {
        Err(IpcClientError::Daemon(e)) if e.kind == "multiple_devices" => {
            let devices = e.data.as_array().unwrap();
            assert_eq!(devices.len(), 2);
            assert_eq!(devices[0]["path"], "/fake/mon-a");
            assert_eq!(devices[1]["path"], "/fake/mon-b");
        }
        other => panic!("expected MultipleDevices, got {other:?}"),
    }
    assert!(matches!(
            client.request(Request::ReadDevice { path: Some("/fake/nope".into()) }),
    Err(IpcClientError::Daemon(e)) if e.kind=="not_found"
        ));
    let selected = match client.request(Request::ReadDevice { path: Some("/fake/mon-b".into()) }).unwrap() {
        Response::DeviceRead { read } => read,
        other => panic!("unexpected response: {other:?}"),
    };
    assert_eq!(selected.device.path, "/fake/mon-b");

    // Oversized frame (> 2 MiB) is rejected cleanly without harming the daemon.
    #[cfg(unix)]
    {
        use std::io::{BufRead, BufReader, Write};
        use std::os::unix::net::UnixStream;
        let IpcEndpoint::UnixSocket(ref sock_path) = tmp.endpoint;
        let mut raw = UnixStream::connect(sock_path).expect("raw connect");
        let mut huge = vec![b'x'; MAX_REQUEST_BYTES + 1024];
        huge.push(b'\n');
        let _ = raw.write_all(&huge);
        let _ = raw.flush();
        let mut line = String::new();
        let mut reader = BufReader::new(raw);
        let n = reader.read_line(&mut line).expect("read error response");
        assert!(n > 0);
        let env: ResponseEnvelope = serde_json::from_str(&line).expect("valid error envelope");
        assert!(matches!(env,ResponseEnvelope::Err{error,..} if error.kind=="daemon_error"));
    }

    // Daemon still serves normal clients cleanly after oversized frame rejection.
    let mut fresh = IpcClient::connect(&tmp.endpoint).expect("reconnect");
    assert!(matches!(fresh.request(Request::Ping {}).unwrap(), Response::Pong));

    host.shutdown();
}

#[test]
fn atomic_plan_tx_serial_pinning_read_reports_without_hdr_and_manual_maintenance_in_process_only() {
    let tmp = TempEndpoint::new("txpin");
    let transport = FakeTransport::single_mpg322ur_qd_oled_x24();
    let host = DaemonHost::start(
        DaemonConfig {
            endpoint: Some(tmp.endpoint.clone()),
            enable_ipc: true,
            poll_interval: Duration::from_secs(60),
            ..DaemonConfig::default()
        },
        transport.clone(),
        |_| {},
    )
    .expect("start daemon");
    let handle = host.handle();

    // Wrong expected_serial is rejected before touching any write.
    let wrong_sn = handle.plan_set(
        Some("/fake/mpg322ur_qd_oled_x24-0"),
        Some("WRONG-SERIAL"),
        "brightness",
        69,
        false,
        None,
        true,
    );
    assert!(matches!(wrong_sn, Err(DaemonError::NotFound { .. })));
    assert_eq!(transport.apply_calls(), 0);

    // Matching (path, serial) executes in one atomic plan_tx call.
    let ok = handle
        .plan_set(Some("/fake/mpg322ur_qd_oled_x24-0"), Some("SN001"), "brightness", 69, false, None, true)
        .expect("matching serial apply");
    assert_eq!(ok.result, PlanExecResult::Verified);
    assert_eq!(transport.plan_tx_calls(), 1);
    assert_eq!(transport.apply_calls(), 1);

    // In-process manual Panel Protect enforces expected_serial too.
    assert!(matches!(
        handle.panel_protect_manual(Some("/fake/mpg322ur_qd_oled_x24-0"), Some("WRONG")),
        Err(DaemonError::NotFound { .. })
    ));
    assert_eq!(transport.panel_protect_calls(), 0);
    handle
        .panel_protect_manual(Some("/fake/mpg322ur_qd_oled_x24-0"), Some("SN001"))
        .expect("in-process manual panel protect");
    assert_eq!(transport.panel_protect_calls(), 1);

    // A new constraint must never be silently ignored by an older service.
    #[cfg(unix)]
    {
        use serde_json::json;
        use std::io::{BufRead, BufReader, Write};
        let before = (transport.plan_tx_calls(), transport.apply_calls());
        let IpcEndpoint::UnixSocket(ref path) = tmp.endpoint;
        for (pointer, value) in [
            ("/extra", json!(true)),
            ("/request/extra", json!(true)),
            ("/request/reviewed", json!({"fingerprint":"invalid","extra":true})),
            ("/request/op", json!("future_write")),
        ] {
            let mut env = json!({"protocol_version":PROTOCOL_VERSION,"request":{"op":"plan_set","id":"brightness","value":51,"apply":true}});
            let (parent, key) = pointer.rsplit_once('/').unwrap();
            env.pointer_mut(parent).unwrap()[key] = value;
            let mut stream = std::os::unix::net::UnixStream::connect(path).unwrap();
            writeln!(stream, "{env}").unwrap();
            let mut line = String::new();
            BufReader::new(stream).read_line(&mut line).unwrap();
            assert_eq!(
                serde_json::from_str::<serde_json::Value>(&line).unwrap()["error"]["kind"],
                "unsupported_request"
            );
        }
        assert_eq!((transport.plan_tx_calls(), transport.apply_calls()), before);
    }
    // Manual panel protection is in-process only.
    #[cfg(unix)]
    {
        use std::io::{BufRead, BufReader, Write};
        use std::os::unix::net::UnixStream;
        let IpcEndpoint::UnixSocket(ref sock_path) = tmp.endpoint;
        let mut raw = UnixStream::connect(sock_path).expect("raw connect");
        raw.write_all(
            format!(
                r#"{{"protocol_version":{PROTOCOL_VERSION},"request":{{"op":"panel_protect_manual","path":null}}}}"#
            )
            .as_bytes(),
        )
        .unwrap();
        raw.write_all(b"\n").unwrap();
        raw.flush().unwrap();
        let mut line = String::new();
        BufReader::new(raw).read_line(&mut line).unwrap();
        let env: ResponseEnvelope = serde_json::from_str(&line).expect("error envelope");
        assert!(matches!(env,ResponseEnvelope::Err{error,..} if error.kind=="unsupported_request"));
        assert_eq!(transport.panel_protect_calls(), 1);
    }

    // ReadReports succeeds even when HDR exchange fails (parity with direct `moncontrol dump`).
    transport.set_fail_hdr("/fake/mpg322ur_qd_oled_x24-0", true);
    let mut client = IpcClient::connect(&tmp.endpoint).expect("connect");
    assert!(matches!(
            client.request(Request::ReadDevice { path: None }),
    Err(IpcClientError::Daemon(e)) if e.kind=="timeout"
        ));
    match client.request(Request::ReadReports { path: None }).unwrap() {
        Response::Reports { model, values, status } => {
            assert_eq!(model, "mpg322ur_qd_oled_x24");
            assert_eq!(values.len(), 256);
            assert_eq!(status.len(), 256);
        }
        other => panic!("expected Reports, got {other:?}"),
    }

    // A probe takes only a small batch of `CommandType`s from the read list: no writes (28),
    // identifiers (51) or unknown IDs. A valid one reaches this transport, which can't probe.
    for (ids, valid) in [
        (vec![16], true),
        (vec![], false),
        (vec![16; PROBE_BATCH + 1], false),
        (vec![16, 28], false),
        (vec![51], false),
        (vec![9999], false),
    ] {
        let path = "/fake/mpg322ur_qd_oled_x24-0".to_owned();
        match client.request(Request::Probe { path, ids: ids.clone(), pause: true }) {
            Err(IpcClientError::Daemon(e)) if e.kind == if valid { "unsupported" } else { "daemon_error" } => {}
            other => panic!("{ids:?}: {other:?}"),
        }
    }
    // The app asks in-process, under the same rule.
    assert!(matches!(host.handle().probe_candidates(), Err(DaemonError::Unsupported { .. })));
    assert!(matches!(
        host.handle().probe("/fake/mpg322ur_qd_oled_x24-0", &[16], true),
        Err(DaemonError::Unsupported { .. })
    ));
    assert!(matches!(
        host.handle().probe("/fake/mpg322ur_qd_oled_x24-0", &[28], true),
        Err(DaemonError::InvalidRequest { .. })
    ));

    host.shutdown();
}

#[cfg(unix)]
#[test]
fn ipc_rejects_unterminated_frame_and_authoritative_version_mismatch() {
    use std::io::{BufRead, BufReader, Write};
    use std::net::Shutdown;
    use std::os::unix::net::{UnixListener, UnixStream};

    // 1. Unterminated frame at EOF must NOT be dispatched.
    let tmp = TempEndpoint::new("eof");
    let host = DaemonHost::start(
        DaemonConfig {
            endpoint: Some(tmp.endpoint.clone()),
            enable_ipc: true,
            poll_interval: Duration::from_secs(60),
            ..DaemonConfig::default()
        },
        FakeTransport::single_mpg322ur_qd_oled_x24(),
        |_| {},
    )
    .expect("start daemon");

    let IpcEndpoint::UnixSocket(ref sock_path) = tmp.endpoint;
    let mut raw = UnixStream::connect(sock_path).expect("raw connect");
    raw.write_all(format!(r#"{{"protocol_version":{PROTOCOL_VERSION},"request":{{"op":"ping"}}}}"#).as_bytes())
        .unwrap();
    raw.flush().unwrap();
    raw.shutdown(Shutdown::Write).unwrap();
    let mut resp = String::new();
    let _ = BufReader::new(raw).read_line(&mut resp);
    assert!(!resp.contains("pong"), "unterminated frame must never dispatch Ping: {resp:?}");
    if !resp.is_empty() {
        let env: ResponseEnvelope = serde_json::from_str(&resp).expect("valid error envelope");
        assert!(matches!(env,ResponseEnvelope::Err{error,..} if error.kind=="daemon_error"));
    }
    host.shutdown();

    // 2. Authoritative VersionMismatch even when server sends a different decodable error body.
    let tmp_ver = TempEndpoint::new("authver");
    std::fs::create_dir_all(&tmp_ver.dir).expect("create dir");
    let IpcEndpoint::UnixSocket(ref ver_sock) = tmp_ver.endpoint;
    let listener = UnixListener::bind(ver_sock).expect("bind mock listener");
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().expect("accept");
        let mut line = String::new();
        let _ = BufReader::new(stream.try_clone().unwrap()).read_line(&mut line);
        let env = ResponseEnvelope::Err {
            protocol_version: 99,
            error: moncontrol_daemon::RemoteError::runtime("busy", "some other error from v99 daemon"),
        };
        let mut out = serde_json::to_vec(&env).unwrap();
        out.push(b'\n');
        stream.write_all(&out).unwrap();
        stream.flush().unwrap();
    });

    let mut client = IpcClient::connect(&tmp_ver.endpoint).expect("connect mock");
    let err = client.request(Request::Ping {});
    server.join().unwrap();
    assert!(
        matches!(
                    err,
        Err(IpcClientError::Daemon(ref e)) if e.kind=="daemon_version_mismatch" && e.data["daemon"]==99 && e.data["client"]==PROTOCOL_VERSION
                ),
        "mismatched protocol_version header must always yield VersionMismatch, got {err:?}"
    );
}

#[cfg(unix)]
#[test]
fn ipc_unix_override_parent_preserves_safe_mode_rejects_writable_and_locks_instance() {
    use std::fs::Permissions;
    use std::os::unix::fs::{MetadataExt, PermissionsExt};

    // 1. Existing user-owned 0o755 override directory must NOT be silently chmodded to 0o700.
    let tmp_safe = TempEndpoint::new("parent755");
    std::fs::create_dir_all(&tmp_safe.dir).expect("create dir");
    std::fs::set_permissions(&tmp_safe.dir, Permissions::from_mode(0o755)).expect("set 0755");
    let host = DaemonHost::start(
        DaemonConfig {
            endpoint: Some(tmp_safe.endpoint.clone()),
            enable_ipc: true,
            poll_interval: Duration::from_secs(60),
            ..DaemonConfig::default()
        },
        FakeTransport::empty(),
        |_| {},
    )
    .expect("0755 user-owned parent should be accepted");
    assert_eq!(
        std::fs::symlink_metadata(&tmp_safe.dir).unwrap().mode() & 0o777,
        0o755,
        "override parent directory permissions must not be silently changed"
    );

    // Instance lock rejects a second starter before it can touch or unlink the socket.
    let IpcEndpoint::UnixSocket(ref sock_path) = tmp_safe.endpoint;
    let orig_ino = std::fs::symlink_metadata(sock_path).unwrap().ino();
    let second = DaemonHost::start(
        DaemonConfig {
            endpoint: Some(tmp_safe.endpoint.clone()),
            enable_ipc: true,
            poll_interval: Duration::from_secs(60),
            ..DaemonConfig::default()
        },
        FakeTransport::empty(),
        |_| {},
    );
    assert!(matches!(second, Err(IpcStartError::AlreadyRunning)));
    assert_eq!(
        std::fs::symlink_metadata(sock_path).unwrap().ino(),
        orig_ino,
        "live socket inode must be untouched after refused second start"
    );
    let mut client = IpcClient::connect(&tmp_safe.endpoint).expect("connect still works");
    assert!(matches!(client.request(Request::Ping {}).unwrap(), Response::Pong));

    // Inode-checked cleanup: if the path was externally replaced, shutdown must not unlink the other inode.
    let backup = tmp_safe.dir.join("other.sock");
    let other_listener = std::os::unix::net::UnixListener::bind(&backup).expect("bind other");
    std::fs::rename(&backup, sock_path).expect("swap path with different inode");
    let swapped_ino = std::fs::symlink_metadata(sock_path).unwrap().ino();
    assert_ne!(swapped_ino, orig_ino);
    host.shutdown();
    assert!(sock_path.exists(), "shutdown must not unlink a socket belonging to a different inode");
    assert_eq!(std::fs::symlink_metadata(sock_path).unwrap().ino(), swapped_ino);
    drop(other_listener);

    // 2. Existing group-writable override directory (0o775) must be rejected without chmod.
    let tmp_bad = TempEndpoint::new("parent775");
    std::fs::create_dir_all(&tmp_bad.dir).expect("create dir");
    std::fs::set_permissions(&tmp_bad.dir, Permissions::from_mode(0o775)).expect("set 0775");
    let bad_res = DaemonHost::start(
        DaemonConfig {
            endpoint: Some(tmp_bad.endpoint.clone()),
            enable_ipc: true,
            poll_interval: Duration::from_secs(60),
            ..DaemonConfig::default()
        },
        FakeTransport::empty(),
        |_| {},
    );
    match bad_res {
        Err(IpcStartError::Io(err)) => assert_eq!(err.kind(), std::io::ErrorKind::PermissionDenied),
        Err(other) => panic!("expected PermissionDenied for 0775 parent, got {other:?}"),
        Ok(_) => panic!("expected PermissionDenied for 0775 parent, got Ok"),
    }
    assert_eq!(
        std::fs::symlink_metadata(&tmp_bad.dir).unwrap().mode() & 0o777,
        0o775,
        "rejected override parent must not have its permissions mutated"
    );
}

#[test]
fn reminder_default_disabled_does_zero_polls() {
    let transport = FakeTransport::single_mpg322ur_qd_oled_x24();
    transport.push_poll("/fake/mpg322ur_qd_oled_x24-0", pad_short_frame(b"6b00;30001\r"));
    let (ev_tx, ev_rx) = mpsc::channel();

    let host = DaemonHost::start(
        DaemonConfig {
            endpoint: None,
            enable_ipc: false,
            poll_interval: Duration::from_millis(10),
            ..DaemonConfig::default()
        },
        transport.clone(),
        move |ev| {
            let _ = ev_tx.send(ev);
        },
    )
    .expect("start daemon");

    assert!(!host.is_ipc_owner());
    std::thread::sleep(Duration::from_millis(80));
    assert_eq!(transport.poll_calls(), 0, "polling must stay off by default");
    assert!(transport.sent_replies().is_empty());
    assert!(ev_rx.try_recv().is_err());

    host.shutdown();
}

#[test]
fn reminder_disallowed_without_ownership_refuses_enabling() {
    let transport = FakeTransport::single_mpg322ur_qd_oled_x24();
    let host = DaemonHost::start(
        DaemonConfig {
            endpoint: None,
            enable_ipc: false,
            poll_interval: Duration::from_millis(10),
            allow_reminders: false,
            ..DaemonConfig::default()
        },
        transport.clone(),
        |_| {},
    )
    .expect("start secondary daemon");

    assert!(!host.is_ipc_owner());
    let err = host.handle().set_reminders_enabled(true);
    assert!(matches!(err, Err(DaemonError::Busy { .. })));
    std::thread::sleep(Duration::from_millis(40));
    assert_eq!(transport.poll_calls(), 0);
    host.shutdown();
}

#[test]
fn reminder_zero_unknown_and_malformed_frames_produce_no_prompt_and_no_reply() {
    let transport = FakeTransport::single_mpg322ur_qd_oled_x24();
    let frames = vec![
        pad_short_frame(b"6b00;30000\r"), // Zero
        pad_short_frame(b"6b00;30005\r"), // unverified
        pad_short_frame(b"6b00;3000:\r"), // code 10
        pad_short_frame(b"6b00;3000;\r"), // code 11 UI-only
        pad_short_frame(b"6b00;3000<\r"), // code 12 UI-only
        pad_short_frame(b"6b00;3000>\r"), // code 14
        pad_short_frame(b"6b00;3000?\r"), // code 15
        pad_short_frame(b"6b00;3000@\r"), // out of range
        pad_short_frame(b"5b00110000\r"), // wrong header
        b"6b00;3000".to_vec(),            // truncated
        {
            let mut bad_pad = pad_short_frame(b"6b00;30001\r");
            bad_pad[20] = 0x01; // non-zero trailing padding -> Malformed
            bad_pad
        },
    ];
    let expected_polls = frames.len();
    for frame in frames {
        transport.push_poll("/fake/mpg322ur_qd_oled_x24-0", frame);
    }

    let (ev_tx, ev_rx) = mpsc::channel();
    let host = DaemonHost::start(
        DaemonConfig {
            endpoint: None,
            enable_ipc: false,
            poll_interval: Duration::from_millis(5),
            ..DaemonConfig::default()
        },
        transport.clone(),
        move |ev| {
            let _ = ev_tx.send(ev);
        },
    )
    .expect("start daemon");

    host.handle().set_reminders_enabled(true).unwrap();
    wait_until(Duration::from_secs(2), || transport.poll_calls() >= expected_polls);
    host.handle().set_reminders_enabled(false).unwrap();

    assert!(ev_rx.try_recv().is_err(), "no prompt must be emitted");
    assert!(transport.sent_replies().is_empty(), "zero replies must be sent");
    host.shutdown();
}

#[test]
fn reminder_dedup_consume_on_read_invalid_reply_explicit_reply_and_stale_second_click() {
    let transport = FakeTransport::single_mpg322ur_qd_oled_x24();
    // Repeated ShortTime followed by consume-on-read Zero must emit exactly 1 ReminderDue
    // and keep the pending reminder alive across Zero.
    transport.push_poll("/fake/mpg322ur_qd_oled_x24-0", pad_short_frame(b"6b00;30001\r"));
    transport.push_poll("/fake/mpg322ur_qd_oled_x24-0", pad_short_frame(b"6b00;30001\r"));
    transport.push_poll("/fake/mpg322ur_qd_oled_x24-0", pad_short_frame(b"6b00;30000\r"));

    let (ev_tx, ev_rx) = mpsc::channel();
    let host = DaemonHost::start(
        DaemonConfig {
            endpoint: None,
            enable_ipc: false,
            poll_interval: Duration::from_millis(10),
            ..DaemonConfig::default()
        },
        transport.clone(),
        move |ev| {
            let _ = ev_tx.send(ev);
        },
    )
    .expect("start daemon");

    let handle = host.handle();
    handle.set_reminders_enabled(true).unwrap();

    let pending = match wait_for_event(&ev_rx, Duration::from_secs(1)) {
        DaemonEvent::ReminderDue(p) => p,
        other => panic!("expected ReminderDue, got {other:?}"),
    };
    assert_eq!(pending.event, ReminderEvent::ShortTime);
    assert_eq!(pending.choices, vec![ReminderReply::Execute, ReminderReply::Cancel]);

    // Wait for duplicate ShortTime + Zero polls to pass; neither duplicates nor clears.
    wait_until(Duration::from_secs(2), || transport.poll_calls() >= 4);
    assert!(ev_rx.try_recv().is_err(), "duplicate ShortTime and Zero must not emit extra events");

    // ShortTime + Later is disallowed -> InvalidReply, 0 sends, pending stays alive.
    let bad = handle.reply_reminder(pending.id, &pending.device_path, ReminderEvent::ShortTime, ReminderReply::Later);
    assert!(matches!(bad, Err(DaemonError::InvalidReply { .. })));
    assert!(transport.sent_replies().is_empty());

    // Explicit Cancel sends exact wire command once and emits ReminderCleared(Replied(Cancel)).
    let outcome = handle
        .reply_reminder(pending.id, &pending.device_path, ReminderEvent::ShortTime, ReminderReply::Cancel)
        .expect("cancel reply");
    assert!(outcome.accepted);
    assert_eq!(
        wait_for_event(&ev_rx, Duration::from_secs(1)),
        DaemonEvent::ReminderCleared { id: pending.id, reason: ReminderClearReason::Replied(ReminderReply::Cancel) }
    );
    let replies = transport.sent_replies();
    assert_eq!(replies.len(), 1);
    assert_eq!(replies[0].3, b"5b00;30000\r");

    // Second click with same id is refused as StaleReminder with 0 additional sends.
    let stale =
        handle.reply_reminder(pending.id, &pending.device_path, ReminderEvent::ShortTime, ReminderReply::Cancel);
    assert!(matches!(stale, Err(DaemonError::StaleReminder { .. })));
    assert_eq!(transport.sent_replies().len(), 1);

    // Also verify ShortTimeWithLater ('=') accepts Later and sends exact `5b00;30002\r` once.
    transport.push_poll("/fake/mpg322ur_qd_oled_x24-0", pad_short_frame(b"6b00;3000=\r"));
    let later_rem = match wait_for_event(&ev_rx, Duration::from_secs(1)) {
        DaemonEvent::ReminderDue(p) => p,
        other => panic!("expected ReminderDue(ShortTimeWithLater), got {other:?}"),
    };
    assert_eq!(later_rem.event, ReminderEvent::ShortTimeWithLater);
    assert_eq!(later_rem.choices, vec![ReminderReply::Execute, ReminderReply::Later, ReminderReply::Cancel,]);
    let later_out = handle
        .reply_reminder(later_rem.id, &later_rem.device_path, ReminderEvent::ShortTimeWithLater, ReminderReply::Later)
        .expect("later reply");
    assert!(later_out.accepted);
    assert_eq!(
        wait_for_event(&ev_rx, Duration::from_secs(1)),
        DaemonEvent::ReminderCleared { id: later_rem.id, reason: ReminderClearReason::Replied(ReminderReply::Later) }
    );
    let replies = transport.sent_replies();
    assert_eq!(replies.len(), 2);
    assert_eq!(replies[1].3, b"5b00;30002\r");

    // Verify Execute sends exact `5b00;30001\r` once.
    transport.push_poll("/fake/mpg322ur_qd_oled_x24-0", pad_short_frame(b"6b00;30002\r"));
    let exec_rem = match wait_for_event(&ev_rx, Duration::from_secs(1)) {
        DaemonEvent::ReminderDue(p) => p,
        other => panic!("expected ReminderDue(LongTime), got {other:?}"),
    };
    assert_eq!(exec_rem.event, ReminderEvent::LongTime);
    handle
        .reply_reminder(exec_rem.id, &exec_rem.device_path, ReminderEvent::LongTime, ReminderReply::Execute)
        .expect("execute reply");
    assert_eq!(
        wait_for_event(&ev_rx, Duration::from_secs(1)),
        DaemonEvent::ReminderCleared { id: exec_rem.id, reason: ReminderClearReason::Replied(ReminderReply::Execute) }
    );
    assert_eq!(transport.sent_replies().len(), 3);
    assert_eq!(transport.sent_replies()[2].3, b"5b00;30001\r");

    host.shutdown();
}

#[test]
fn reminder_bound_to_opened_handle_blocks_replacement_even_without_serial() {
    let transport = FakeTransport::empty();
    // Monitor with NO serial number at all.
    transport.add_mpg322ur_qd_oled_x24("/fake/mpg322ur_qd_oled_x24-0", None);
    transport.push_poll("/fake/mpg322ur_qd_oled_x24-0", pad_short_frame(b"6b00;30001\r"));

    let (ev_tx, ev_rx) = mpsc::channel();
    let host = DaemonHost::start(
        DaemonConfig {
            endpoint: None,
            enable_ipc: false,
            poll_interval: Duration::from_secs(60),
            ..DaemonConfig::default()
        },
        transport.clone(),
        move |ev| {
            let _ = ev_tx.send(ev);
        },
    )
    .expect("start daemon");
    let handle = host.handle();
    handle.set_reminders_enabled(true).unwrap();

    let rem = match wait_for_event(&ev_rx, Duration::from_secs(1)) {
        DaemonEvent::ReminderDue(p) => p,
        other => panic!("expected ReminderDue, got {other:?}"),
    };

    // Disconnect original monitor and plug a DIFFERENT monitor into the exact same USB path,
    // also with `serial: None` so enumeration metadata `(path, serial, model)` looks identical!
    transport.remove_device("/fake/mpg322ur_qd_oled_x24-0");
    transport.add_mpg322ur_qd_oled_x24("/fake/mpg322ur_qd_oled_x24-0", None);

    // Sending Execute MUST fail on the original bound handle and deliver ZERO bytes to the replacement.
    let err = handle.reply_reminder(rem.id, &rem.device_path, ReminderEvent::ShortTime, ReminderReply::Execute);
    assert!(matches!(err, Err(DaemonError::NotFound { .. })));
    assert_eq!(
        wait_for_event(&ev_rx, Duration::from_secs(1)),
        DaemonEvent::ReminderCleared { id: rem.id, reason: ReminderClearReason::Disconnected }
    );
    assert!(transport.sent_replies().is_empty(), "replacement monitor must receive ZERO bytes");

    host.shutdown();
}

#[test]
fn reminder_ttl_expires_with_zero_sends_and_rejects_late_reply() {
    let transport = FakeTransport::single_mpg322ur_qd_oled_x24();
    transport.push_poll("/fake/mpg322ur_qd_oled_x24-0", pad_short_frame(b"6b00;30001\r"));

    let (ev_tx, ev_rx) = mpsc::channel();
    let host = DaemonHost::start(
        DaemonConfig {
            endpoint: None,
            enable_ipc: false,
            poll_interval: Duration::from_secs(60),
            reminder_ttl: Duration::from_millis(60),
            ..DaemonConfig::default()
        },
        transport.clone(),
        move |ev| {
            let _ = ev_tx.send(ev);
        },
    )
    .expect("start daemon");
    let handle = host.handle();
    handle.set_reminders_enabled(true).unwrap();

    let rem = match wait_for_event(&ev_rx, Duration::from_secs(1)) {
        DaemonEvent::ReminderDue(p) => p,
        other => panic!("expected ReminderDue, got {other:?}"),
    };

    // Even with a 60 s poll interval, the reminder expires promptly after `reminder_ttl`.
    assert_eq!(
        wait_for_event(&ev_rx, Duration::from_secs(1)),
        DaemonEvent::ReminderCleared { id: rem.id, reason: ReminderClearReason::Expired }
    );
    assert!(transport.sent_replies().is_empty());

    // Late reply returns StaleReminder and sends ZERO bytes.
    let late = handle.reply_reminder(rem.id, &rem.device_path, ReminderEvent::ShortTime, ReminderReply::Execute);
    assert!(matches!(late, Err(DaemonError::StaleReminder { .. })));
    assert!(transport.sent_replies().is_empty());

    host.shutdown();
}

#[test]
fn ipc_activate_emits_event_without_blocking_behind_hid() {
    let tmp = TempEndpoint::new("activate");
    let transport = FakeTransport::single_mpg322ur_qd_oled_x24();
    let (entered_tx, entered_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel();
    let release_rx = Mutex::new(release_rx);
    transport.set_on_poll(move |_| {
        let _ = entered_tx.send(());
        let _ = release_rx.lock().unwrap().recv_timeout(Duration::from_secs(5));
    });
    let (event_tx, event_rx) = mpsc::channel();
    let host = DaemonHost::start(
        DaemonConfig {
            endpoint: Some(tmp.endpoint.clone()),
            poll_interval: Duration::from_secs(60),
            ..DaemonConfig::default()
        },
        transport.clone(),
        move |event| {
            let _ = event_tx.send(event);
        },
    )
    .unwrap();
    host.handle().set_reminders_enabled(true).unwrap();
    entered_rx.recv_timeout(Duration::from_secs(1)).expect("worker is blocked in HID");

    let mut client = IpcClient::connect_with_timeout(&tmp.endpoint, Duration::from_millis(500)).unwrap();
    let result = client.request(Request::Activate {});
    let event = event_rx.recv_timeout(Duration::from_millis(500));
    // Release even if the assertions fail, so teardown never waits on the fake.
    release_tx.send(()).unwrap();
    assert!(matches!(result, Ok(Response::Activated)), "{result:?}");
    assert_eq!(event.unwrap(), DaemonEvent::Activate);
    assert_eq!(transport.apply_calls(), 0);
    assert!(transport.sent_replies().is_empty());
    host.shutdown();
}

#[test]
fn ipc_activate_version_mismatch_is_rejected() {
    let tmp = TempEndpoint::new("actver");
    let transport = FakeTransport::single_mpg322ur_qd_oled_x24();
    let (event_tx, event_rx) = mpsc::channel();
    let host = DaemonHost::start(
        DaemonConfig { endpoint: Some(tmp.endpoint.clone()), ..DaemonConfig::default() },
        transport.clone(),
        move |event| {
            let _ = event_tx.send(event);
        },
    )
    .unwrap();
    let mut client = IpcClient::connect(&tmp.endpoint).unwrap();
    assert!(matches!(
            client.request_with_version(PROTOCOL_VERSION - 1, Request::Activate {}),
    Err(IpcClientError::Daemon(e)) if e.kind=="daemon_version_mismatch"
        ));
    assert!(event_rx.recv_timeout(Duration::from_millis(100)).is_err());
    assert_eq!(transport.apply_calls(), 0);
    host.shutdown();
}

#[cfg(unix)]
#[test]
fn ipc_client_custom_timeout_bounds_a_silent_peer() {
    use std::io::{BufRead, BufReader};
    use std::os::unix::net::UnixListener;
    let tmp = TempEndpoint::new("timeout");
    std::fs::create_dir_all(&tmp.dir).unwrap();
    let IpcEndpoint::UnixSocket(path) = &tmp.endpoint;
    let listener = UnixListener::bind(path).unwrap();
    let (release_tx, release_rx) = mpsc::channel();
    let peer = std::thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        stream.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        let mut reader = BufReader::new(stream);
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        let _ = release_rx.recv_timeout(Duration::from_secs(2));
    });
    let mut client = IpcClient::connect_with_timeout(&tmp.endpoint, Duration::from_millis(50)).unwrap();
    let start = Instant::now();
    let result = client.request(Request::Activate {});
    let elapsed = start.elapsed();
    release_tx.send(()).unwrap();
    peer.join().unwrap();
    assert!(
        matches!(result, Err(IpcClientError::Io(ref err)) if err.kind() == std::io::ErrorKind::TimedOut),
        "{result:?}"
    );
    assert!(elapsed < Duration::from_secs(1), "client used the default timeout: {elapsed:?}");
}

#[test]
fn multi_monitor_disable_halts_remaining_device_polls_immediately() {
    let transport = FakeTransport::empty();
    transport.add_mpg322ur_qd_oled_x24("/fake/mon-a", Some("AAA"));
    transport.add_mpg322ur_qd_oled_x24("/fake/mon-b", Some("BBB"));

    let (polled_a_tx, polled_a_rx) = mpsc::channel();
    let (resume_a_tx, resume_a_rx) = mpsc::channel();
    let resume_a_rx = Arc::new(Mutex::new(resume_a_rx));
    let polled_a_tx = Arc::new(Mutex::new(Some(polled_a_tx)));

    transport.set_on_poll(move |path| {
        if path == "/fake/mon-a"
            && let Some(tx) = polled_a_tx.lock().unwrap().take()
        {
            let _ = tx.send(());
            let _ = resume_a_rx.lock().unwrap().recv_timeout(Duration::from_secs(2));
        }
    });

    let host = DaemonHost::start(
        DaemonConfig {
            endpoint: None,
            enable_ipc: false,
            poll_interval: Duration::from_secs(60),
            ..DaemonConfig::default()
        },
        transport.clone(),
        |_| {},
    )
    .expect("start daemon");
    let handle = host.handle();
    handle.set_reminders_enabled(true).unwrap();

    // Wait until worker is inside device A's poll.
    polled_a_rx.recv_timeout(Duration::from_secs(1)).expect("mon-a poll started");

    // Disable reminders from another thread while worker is still polling mon-a.
    let disabler_handle = handle.clone();
    let disabler = std::thread::spawn(move || {
        disabler_handle.set_reminders_enabled(false).unwrap();
    });
    // Give `set_reminders_enabled(false)` a moment to flip `poll_active = false`.
    std::thread::sleep(Duration::from_millis(20));
    resume_a_tx.send(()).unwrap();
    disabler.join().unwrap();

    assert_eq!(
        transport.polled_paths(),
        vec!["/fake/mon-a".to_string()],
        "disabling reminders mid-tick must prevent polling mon-b"
    );

    host.shutdown();
}

#[test]
fn reminder_dismiss_disable_shutdown_and_disconnect_safety() {
    let transport = FakeTransport::single_mpg322ur_qd_oled_x24();
    let (ev_tx, ev_rx) = mpsc::channel();
    let host = DaemonHost::start(
        DaemonConfig {
            endpoint: None,
            enable_ipc: false,
            poll_interval: Duration::from_millis(15),
            ..DaemonConfig::default()
        },
        transport.clone(),
        move |ev| {
            let _ = ev_tx.send(ev);
        },
    )
    .expect("start daemon");
    let handle = host.handle();

    // 1. Dismiss clears pending with 0 HID sends.
    transport.push_poll("/fake/mpg322ur_qd_oled_x24-0", pad_short_frame(b"6b00;30001\r"));
    handle.set_reminders_enabled(true).unwrap();
    let rem1 = match wait_for_event(&ev_rx, Duration::from_secs(1)) {
        DaemonEvent::ReminderDue(p) => p,
        other => panic!("expected ReminderDue, got {other:?}"),
    };
    assert!(handle.dismiss_reminder(rem1.id).unwrap());
    assert_eq!(
        wait_for_event(&ev_rx, Duration::from_secs(1)),
        DaemonEvent::ReminderCleared { id: rem1.id, reason: ReminderClearReason::Dismissed }
    );
    assert!(transport.sent_replies().is_empty());

    // 2. Disable stops polling immediately.
    handle.set_reminders_enabled(false).unwrap();
    let polls_after_disable = transport.poll_calls();
    std::thread::sleep(Duration::from_millis(60));
    assert_eq!(transport.poll_calls(), polls_after_disable, "disabling reminders must stop polling immediately");

    // Re-enable with pending reminder then disable -> ReminderCleared(Disabled).
    transport.push_poll("/fake/mpg322ur_qd_oled_x24-0", pad_short_frame(b"6b00;30003\r"));
    handle.set_reminders_enabled(true).unwrap();
    let rem2 = match wait_for_event(&ev_rx, Duration::from_secs(1)) {
        DaemonEvent::ReminderDue(p) => p,
        other => panic!("expected ReminderDue, got {other:?}"),
    };
    handle.set_reminders_enabled(false).unwrap();
    assert_eq!(
        wait_for_event(&ev_rx, Duration::from_secs(1)),
        DaemonEvent::ReminderCleared { id: rem2.id, reason: ReminderClearReason::Disabled }
    );

    // Automatic disconnect clear during active polling.
    transport.push_poll("/fake/mpg322ur_qd_oled_x24-0", pad_short_frame(b"6b00;30001\r"));
    handle.set_reminders_enabled(true).unwrap();
    let rem3 = match wait_for_event(&ev_rx, Duration::from_secs(1)) {
        DaemonEvent::ReminderDue(p) => p,
        other => panic!("expected ReminderDue, got {other:?}"),
    };
    transport.remove_device("/fake/mpg322ur_qd_oled_x24-0");
    assert_eq!(
        wait_for_event(&ev_rx, Duration::from_secs(1)),
        DaemonEvent::ReminderCleared { id: rem3.id, reason: ReminderClearReason::Disconnected }
    );
    assert!(transport.sent_replies().is_empty());
    host.shutdown();

    // 3. Serial change before reply refuses reply with StaleReminder + Disconnected, 0 sends.
    let transport2 = FakeTransport::single_mpg322ur_qd_oled_x24();
    transport2.push_poll("/fake/mpg322ur_qd_oled_x24-0", pad_short_frame(b"6b00;30001\r"));
    let (ev_tx2, ev_rx2) = mpsc::channel();
    let host2 = DaemonHost::start(
        DaemonConfig {
            endpoint: None,
            enable_ipc: false,
            poll_interval: Duration::from_secs(60),
            ..DaemonConfig::default()
        },
        transport2.clone(),
        move |ev| {
            let _ = ev_tx2.send(ev);
        },
    )
    .expect("start daemon 2");
    let h2 = host2.handle();
    h2.set_reminders_enabled(true).unwrap();
    let rem4 = match wait_for_event(&ev_rx2, Duration::from_secs(1)) {
        DaemonEvent::ReminderDue(p) => p,
        other => panic!("expected ReminderDue, got {other:?}"),
    };
    transport2.set_serial("/fake/mpg322ur_qd_oled_x24-0", Some("SN-DIFFERENT"));
    let serial_err = h2.reply_reminder(rem4.id, &rem4.device_path, ReminderEvent::ShortTime, ReminderReply::Execute);
    assert!(matches!(serial_err, Err(DaemonError::StaleReminder { .. })));
    assert_eq!(
        wait_for_event(&ev_rx2, Duration::from_secs(1)),
        DaemonEvent::ReminderCleared { id: rem4.id, reason: ReminderClearReason::Disconnected }
    );
    assert!(transport2.sent_replies().is_empty());

    // Shutdown with a new pending reminder emits ReminderCleared(Disabled) cleanly.
    transport2.push_poll("/fake/mpg322ur_qd_oled_x24-0", pad_short_frame(b"6b00;30004\r"));
    h2.set_reminders_enabled(false).unwrap();
    h2.set_reminders_enabled(true).unwrap();
    let rem5 = match wait_for_event(&ev_rx2, Duration::from_secs(1)) {
        DaemonEvent::ReminderDue(p) => p,
        other => panic!("expected ReminderDue, got {other:?}"),
    };
    host2.shutdown();
    assert_eq!(
        wait_for_event(&ev_rx2, Duration::from_secs(1)),
        DaemonEvent::ReminderCleared { id: rem5.id, reason: ReminderClearReason::Disabled }
    );

    // 4. pause_reminder_polling stops future polls immediately while keeping an already-consumed
    //    pending reminder answerable once (used on OS notification delivery failure).
    let transport3 = FakeTransport::single_mpg322ur_qd_oled_x24();
    transport3.push_poll("/fake/mpg322ur_qd_oled_x24-0", pad_short_frame(b"6b00;30001\r"));
    let (ev_tx3, ev_rx3) = mpsc::channel();
    let host3 = DaemonHost::start(
        DaemonConfig {
            endpoint: None,
            enable_ipc: false,
            poll_interval: Duration::from_millis(10),
            ..DaemonConfig::default()
        },
        transport3.clone(),
        move |ev| {
            let _ = ev_tx3.send(ev);
        },
    )
    .expect("start daemon 3");
    let h3 = host3.handle();
    h3.set_reminders_enabled(true).unwrap();
    let rem6 = match wait_for_event(&ev_rx3, Duration::from_secs(1)) {
        DaemonEvent::ReminderDue(p) => p,
        other => panic!("expected ReminderDue, got {other:?}"),
    };
    h3.pause_reminder_polling().unwrap();
    let polls_after_pause = transport3.poll_calls();
    std::thread::sleep(Duration::from_millis(60));
    assert_eq!(transport3.poll_calls(), polls_after_pause, "pause_reminder_polling must stop polling immediately");
    assert!(ev_rx3.try_recv().is_err(), "pause_reminder_polling must not clear already-consumed pending reminder");
    let out = h3
        .reply_reminder(rem6.id, &rem6.device_path, ReminderEvent::ShortTime, ReminderReply::Cancel)
        .expect("already-consumed reminder stays answerable after pause");
    assert!(out.accepted);
    assert_eq!(
        wait_for_event(&ev_rx3, Duration::from_secs(1)),
        DaemonEvent::ReminderCleared { id: rem6.id, reason: ReminderClearReason::Replied(ReminderReply::Cancel) }
    );
    assert_eq!(transport3.sent_replies().len(), 1);
    host3.shutdown();
}

const MPG322UR_QD_OLED_X24_PATH: &str = "/fake/mpg322ur_qd_oled_x24-0";

fn start_in_process(transport: &FakeTransport) -> DaemonHost {
    DaemonHost::start(
        DaemonConfig { enable_ipc: false, poll_interval: Duration::from_secs(60), ..DaemonConfig::default() },
        transport.clone(),
        |_| {},
    )
    .expect("start daemon")
}

fn needs_confirmation(
    result: Result<moncontrol_daemon::DaemonPlanOutcome, DaemonError>,
) -> (Vec<Effect>, PlanFingerprint) {
    match result {
        Err(DaemonError::Refused(Refusal::NeedsConfirmation { effects, fingerprint: Some(fp), .. })) => (effects, fp),
        other => panic!("expected NeedsConfirmation with a fingerprint, got {other:?}"),
    }
}

fn reviewed(fingerprint: PlanFingerprint, from_mode: Option<&'static str>) -> Option<Reviewed> {
    Some(Reviewed { fingerprint, from_mode })
}

#[test]
fn confirmed_set_sends_only_the_reviewed_plan() {
    let transport = FakeTransport::single_mpg322ur_qd_oled_x24();
    let host = start_in_process(&transport);
    let handle = host.handle();
    let set = |confirm, rev| handle.plan_set(Some(MPG322UR_QD_OLED_X24_PATH), None, "mprt", 1, confirm, rev, true);

    let (effects, fp) = needs_confirmation(set(false, None));
    assert!(effects.iter().any(|e| e.id == "adaptive_sync" && e.from == 1 && e.to == 0), "{effects:?}");
    assert_eq!(transport.apply_calls(), 0);

    // A bare confirm on an apply is refused before the device is touched.
    match set(true, None) {
        Err(DaemonError::Refused(Refusal::UnreviewedConfirm)) => {}
        other => panic!("expected UnreviewedConfirm, got {other:?}"),
    }
    assert_eq!(transport.apply_calls(), 0);

    // The monitor changes after review (adaptive sync already off): nothing is sent.
    transport.set_value_byte(MPG322UR_QD_OLED_X24_PATH, 40, b'0');
    let (new_effects, new_fp) = match set(true, reviewed(fp, None)) {
        Err(DaemonError::Refused(Refusal::PlanChanged { id: "mprt", effects, fingerprint, change, from_mode })) => {
            assert_eq!(change, Change::Setting { id: "mprt", from: 0, to: 1 });
            assert_eq!(from_mode, "user");
            (effects, fingerprint)
        }
        other => panic!("expected PlanChanged, got {other:?}"),
    };
    assert_ne!(new_fp, fp);
    assert_ne!(new_effects, effects);
    assert_eq!(transport.apply_calls(), 0);

    let applied = set(true, reviewed(new_fp, None)).expect("reviewed plan is sent");
    assert_eq!(applied.result, PlanExecResult::Verified);
    assert_eq!(transport.apply_calls(), 1);
    host.shutdown();
}

#[test]
fn confirmed_set_on_an_unchanged_device_sends_once() {
    let transport = FakeTransport::single_mpg322ur_qd_oled_x24();
    let host = start_in_process(&transport);
    let handle = host.handle();
    let (_, fp) =
        needs_confirmation(handle.plan_set(Some(MPG322UR_QD_OLED_X24_PATH), None, "mprt", 1, false, None, true));
    let dry = handle.plan_set(Some(MPG322UR_QD_OLED_X24_PATH), None, "mprt", 1, true, None, false).expect("preview");
    assert_eq!(dry.result, PlanExecResult::DryRun);
    assert_eq!(ModelId::Mpg322urQdOledX24.plan_fingerprint(&dry.read.unwrap().values, &dry.plan), fp);
    assert_eq!(transport.apply_calls(), 0);

    let applied =
        handle.plan_set(Some(MPG322UR_QD_OLED_X24_PATH), None, "mprt", 1, true, reviewed(fp, None), true).unwrap();
    assert_eq!(applied.result, PlanExecResult::Verified);
    assert_eq!(transport.apply_calls(), 1);
    host.shutdown();
}

#[test]
fn screen_size_27_is_reviewed_then_sent_and_verified() {
    let transport = FakeTransport::single_mpg322ur_qd_oled_x24();
    let host = start_in_process(&transport);
    let handle = host.handle();
    let set =
        |confirm, rev| handle.plan_set(Some(MPG322UR_QD_OLED_X24_PATH), None, "screen_size", 8, confirm, rev, true);

    let (_, fp) = needs_confirmation(set(false, None));
    assert_eq!(transport.apply_calls(), 0);
    match set(true, None) {
        Err(DaemonError::Refused(Refusal::UnreviewedConfirm)) => {}
        other => panic!("expected UnreviewedConfirm, got {other:?}"),
    }
    assert_eq!(transport.apply_calls(), 0);

    let applied = set(true, reviewed(fp, None)).expect("reviewed plan is sent");
    assert_eq!(applied.result, PlanExecResult::Verified);
    assert_eq!(applied.read.expect("re-read").values[70], 0x38);
    assert_eq!(transport.apply_calls(), 1);
    host.shutdown();
}

#[test]
fn sdr_switches_for_srgb_adobe_rgb_display_p3_and_black_white_and_hdr_refusal() {
    let raw = std::fs::read_to_string(research().join("backup/current_config.txt")).unwrap();
    let profiles = import_gi_export(&raw).unwrap();
    for (mode, byte) in [("srgb", 0x38), ("adobe_rgb", 0x39), ("display_p3", 0x3a), ("black_white", 0x37)] {
        let transport = FakeTransport::single_mpg322ur_qd_oled_x24();
        let host = start_in_process(&transport);
        let handle = host.handle();
        let profile = profiles.iter().find(|p| p.profile.mode == mode).unwrap().profile.clone();
        let (_, fp) = needs_confirmation(handle.plan_switch_mode(
            Some(MPG322UR_QD_OLED_X24_PATH),
            None,
            profile.clone(),
            false,
            None,
            true,
        ));
        assert_eq!(transport.apply_calls(), 0);
        let result = handle
            .plan_switch_mode(
                Some(MPG322UR_QD_OLED_X24_PATH),
                None,
                profile.clone(),
                true,
                reviewed(fp, Some("user")),
                true,
            )
            .unwrap();
        assert_eq!(result.result, PlanExecResult::Verified);
        assert_eq!(result.read.unwrap().values[71], byte);
        assert_eq!(transport.apply_calls(), 1);
        {
            let mut state = transport.state.lock().unwrap();
            let device = state.devices.get_mut(MPG322UR_QD_OLED_X24_PATH).unwrap();
            device.values = load_report("x24-hdr-on-values.txt");
            device.status = load_report("x24-hdr-on-status.txt");
            device.hdr = true;
        }
        assert!(matches!(handle.plan_switch_mode(Some(MPG322UR_QD_OLED_X24_PATH), None, profile, false, None, true),
            Err(DaemonError::Refused(Refusal::ModeNotAvailableInHdr { mode: m })) if m == mode));
        assert_eq!(transport.apply_calls(), 1, "HDR refusal sends nothing");
        host.shutdown();
    }
}

#[test]
fn confirmed_mode_switch_sends_only_the_reviewed_plan() {
    let transport = FakeTransport::single_mpg322ur_qd_oled_x24();
    let host = start_in_process(&transport);
    let handle = host.handle();
    let fps = load_fps_profile();
    let switch =
        |confirm, rev| handle.plan_switch_mode(Some(MPG322UR_QD_OLED_X24_PATH), None, fps.clone(), confirm, rev, true);

    let (effects, fp) = needs_confirmation(switch(false, None));
    assert_eq!(transport.apply_calls(), 0);

    // A reviewed switch must name the mode it started from.
    match switch(true, reviewed(fp, None)) {
        Err(DaemonError::Refused(Refusal::StartingModeUnknown)) => {}
        other => panic!("expected StartingModeUnknown, got {other:?}"),
    }
    assert_eq!(transport.apply_calls(), 0);

    // The OSD changed brightness meanwhile: the effects differ, so the review is void.
    transport.set_value_byte(MPG322UR_QD_OLED_X24_PATH, 72, 0x30 + 42);
    let (new_effects, new_fp) = match switch(true, reviewed(fp, Some("user"))) {
        Err(DaemonError::Refused(Refusal::PlanChanged { id: "mode", effects, fingerprint, change, from_mode })) => {
            assert_eq!(change, Change::Mode { from: "user", to: "fps" });
            assert_eq!(from_mode, "user");
            (effects, fingerprint)
        }
        other => panic!("expected PlanChanged, got {other:?}"),
    };
    assert_ne!(new_fp, fp);
    assert_ne!(new_effects, effects);
    assert!(new_effects.iter().any(|e| e.id == "brightness" && e.from == 42), "{new_effects:?}");
    assert_eq!(transport.apply_calls(), 0);

    let applied = switch(true, reviewed(new_fp, Some("user"))).expect("reviewed switch is sent");
    assert_eq!(applied.result, PlanExecResult::Verified);
    assert_eq!(transport.apply_calls(), 1);
    host.shutdown();
}

#[test]
fn reviewed_starting_mode_must_still_match() {
    let transport = FakeTransport::single_mpg322ur_qd_oled_x24();
    let host = start_in_process(&transport);
    let handle = host.handle();
    let model = ModelId::Mpg322urQdOledX24;
    let fps = load_fps_profile();
    let start = model.recognized_mode(&load_report("x24-presence-all-restored-values.txt")).unwrap();
    let switch = |rev| handle.plan_switch_mode(Some(MPG322UR_QD_OLED_X24_PATH), None, fps.clone(), true, rev, true);

    let (_, fp) = needs_confirmation(handle.plan_switch_mode(
        Some(MPG322UR_QD_OLED_X24_PATH),
        None,
        fps.clone(),
        false,
        None,
        true,
    ));

    let other_byte = 0x30 + model.picture_modes().iter().position(|m| *m != start && *m != "fps").unwrap() as u8;
    transport.set_value_byte(MPG322UR_QD_OLED_X24_PATH, 71, other_byte);
    let mut dev = [0u8; 256];
    dev[71] = other_byte;
    let found = model.recognized_mode(&dev);
    assert!(found.is_some());
    match switch(reviewed(fp, Some(start))) {
        Err(DaemonError::Refused(Refusal::ModeChanged { expected, found: f })) => {
            assert_eq!(expected, start);
            assert_eq!(f, found);
        }
        other => panic!("expected ModeChanged, got {other:?}"),
    }

    transport.set_value_byte(MPG322UR_QD_OLED_X24_PATH, 71, 0xff);
    match switch(reviewed(fp, Some(start))) {
        Err(DaemonError::Refused(Refusal::ModeChanged { found: None, .. })) => {}
        other => panic!("expected ModeChanged with an unknown mode, got {other:?}"),
    }
    assert_eq!(transport.apply_calls(), 0);
    host.shutdown();
}

fn ipc_daemon(name: &str, transport: &FakeTransport) -> (TempEndpoint, DaemonHost) {
    let tmp = TempEndpoint::new(name);
    let host = DaemonHost::start(
        DaemonConfig {
            endpoint: Some(tmp.endpoint.clone()),
            enable_ipc: true,
            poll_interval: Duration::from_secs(60),
            ..DaemonConfig::default()
        },
        transport.clone(),
        |_| {},
    )
    .expect("start daemon");
    (tmp, host)
}

fn plan_set_request(confirm: bool, reviewed: Option<moncontrol_daemon::WireReviewed>, apply: bool) -> Request {
    Request::PlanSet {
        path: Some(MPG322UR_QD_OLED_X24_PATH.into()),
        expected_serial: None,
        id: "mprt".into(),
        value: 1,
        confirm,
        reviewed,
        apply,
    }
}

#[test]
fn ipc_bare_confirm_on_an_apply_is_refused_without_touching_the_device() {
    let transport = FakeTransport::single_mpg322ur_qd_oled_x24();
    let (tmp, host) = ipc_daemon("bareconfirm", &transport);
    let mut client = IpcClient::connect(&tmp.endpoint).expect("connect");
    match client.request(plan_set_request(true, None, true)) {
        Err(IpcClientError::Daemon(e)) if e.data["code"] == "unreviewed_confirm" => {}
        other => panic!("expected UnreviewedConfirm, got {other:?}"),
    }
    assert_eq!(transport.apply_calls(), 0);
    host.shutdown();
}

#[test]
fn ipc_unknown_hdr_refuses_a_write_without_touching_the_device() {
    let transport = FakeTransport::single_mpg322ur_qd_oled_x24();
    transport.set_unknown_hdr(MPG322UR_QD_OLED_X24_PATH, true);
    let (tmp, host) = ipc_daemon("unknownhdr", &transport);
    let mut client = IpcClient::connect(&tmp.endpoint).expect("connect");
    match client.request(plan_set_request(false, None, true)) {
        Err(IpcClientError::Daemon(e)) if e.data["code"] == "hdr_unknown" => {}
        other => panic!("expected HdrUnknown, got {other:?}"),
    }
    assert_eq!(transport.apply_calls(), 0);
    host.shutdown();
}

#[test]
fn ipc_refusals_carry_the_change_and_starting_mode() {
    use moncontrol_daemon::WireReviewed;
    let transport = FakeTransport::single_mpg322ur_qd_oled_x24();
    let (tmp, host) = ipc_daemon("refusalchange", &transport);
    let mut client = IpcClient::connect(&tmp.endpoint).expect("connect");

    let fp = match client.request(plan_set_request(false, None, true)) {
        Err(IpcClientError::Daemon(e)) if e.data["code"] == "needs_confirmation" => {
            assert_eq!(e.data["from_mode"], "user");
            assert_eq!(e.data["change"], serde_json::json!(Change::Setting { id: "mprt", from: 0, to: 1 }));
            e.data["fingerprint"].as_str().unwrap().to_owned()
        }
        other => panic!("expected NeedsConfirmation with change and mode, got {other:?}"),
    };

    transport.set_value_byte(MPG322UR_QD_OLED_X24_PATH, 40, b'0');
    let reviewed = WireReviewed { fingerprint: fp.to_string(), from_mode: None };
    match client.request(plan_set_request(true, Some(reviewed), true)) {
        Err(IpcClientError::Daemon(e)) if e.data["code"] == "plan_changed" => {
            assert_eq!(e.data["change"], serde_json::json!(Change::Setting { id: "mprt", from: 0, to: 1 }));
            assert_eq!(e.data["from_mode"], "user");
            assert_ne!(e.data["fingerprint"], fp);
        }
        other => panic!("expected PlanChanged, got {other:?}"),
    }
    assert_eq!(transport.apply_calls(), 0);
    host.shutdown();
}

#[test]
fn ipc_adaptive_dim_effect_must_be_reviewed_and_is_verified() {
    let transport = FakeTransport::single_mpg322ur_qd_oled_x24();
    {
        let mut state = transport.state.lock().unwrap();
        let dev = state.devices.get_mut(MPG322UR_QD_OLED_X24_PATH).unwrap();
        dev.values = load_report("x24-presence-adaptive-dim-on-values.txt");
        dev.status = load_report("x24-presence-adaptive-dim-on-status.txt");
    }
    let (tmp, host) = ipc_daemon("adaptivedim", &transport);
    let mut client = IpcClient::connect(&tmp.endpoint).expect("connect");
    let request = |id: &str, reviewed: Option<Reviewed>| Request::PlanSet {
        path: Some(MPG322UR_QD_OLED_X24_PATH.into()),
        expected_serial: None,
        id: id.into(),
        value: if id == "adaptive_dim" { 0 } else { 1 },
        confirm: reviewed.is_some(),
        reviewed: reviewed.map(|r| moncontrol_daemon::WireReviewed {
            fingerprint: r.fingerprint.to_string(),
            from_mode: r.from_mode.map(str::to_owned),
        }),
        apply: true,
    };
    let fp = match client.request(request("ai_brightness", None)) {
        Err(IpcClientError::Daemon(e)) if e.data["code"] == "needs_confirmation" => {
            assert_eq!(e.data["from_mode"], "user");
            assert_eq!(e.data["effects"], serde_json::json!([Effect { id: "adaptive_dim", from: 1, to: 0 }]));
            assert_eq!(e.data["change"], serde_json::json!(Change::Setting { id: "ai_brightness", from: 0, to: 1 }));
            e.data["fingerprint"].as_str().unwrap().parse().unwrap()
        }
        other => panic!("expected Adaptive Dim confirmation, got {other:?}"),
    };
    assert_eq!(transport.apply_calls(), 0);
    let reviewed = Some(Reviewed { fingerprint: fp, from_mode: Some("user") });

    // An unseen monitor edit invalidates the review, even though it removes the side effect.
    transport.set_value_byte(MPG322UR_QD_OLED_X24_PATH, 28, b'0');
    match client.request(request("ai_brightness", reviewed)) {
        Err(IpcClientError::Daemon(e)) if e.data["code"] == "plan_changed" => {
            assert_eq!(e.data["effects"], serde_json::json!([]));
            assert_ne!(e.data["fingerprint"], fp.to_string());
        }
        other => panic!("expected PlanChanged, got {other:?}"),
    }
    assert_eq!(transport.apply_calls(), 0);

    // Restore the reviewed starting state: one transaction sends and verifies both bytes.
    transport.set_value_byte(MPG322UR_QD_OLED_X24_PATH, 28, b'1');
    match client.request(request("ai_brightness", reviewed)).unwrap() {
        Response::PlanOutcome { outcome } => {
            assert_eq!(outcome.result, PlanExecResult::Verified);
            assert!(outcome.mismatched.is_empty());
            assert_eq!(outcome.plan["effects"], serde_json::json!([Effect { id: "adaptive_dim", from: 1, to: 0 }]));
            let offsets: Vec<_> = outcome.plan["wire_changes"]
                .as_array()
                .unwrap()
                .iter()
                .map(|ch| ch["offset"].as_u64().unwrap())
                .collect();
            assert_eq!(offsets, vec![28, 29]);
            let state = transport.state.lock().unwrap();
            let read = &state.devices[MPG322UR_QD_OLED_X24_PATH];
            assert_eq!((read.values[28], read.values[29]), (b'0', b'1'));
        }
        other => panic!("expected verified plan, got {other:?}"),
    }
    assert_eq!(transport.apply_calls(), 1);
    assert!(matches!(
            client.request(request("adaptive_dim", None)),
    Err(IpcClientError::Daemon(e)) if e.data["code"]=="blocked" && e.data["id"]=="adaptive_dim"
        ));
    assert_eq!(transport.apply_calls(), 1);
    host.shutdown();
}

#[test]
fn a_reviewed_switch_over_an_unknown_mode_is_refused() {
    let transport = FakeTransport::single_mpg322ur_qd_oled_x24();
    let host = start_in_process(&transport);
    let handle = host.handle();
    let fps = load_fps_profile();
    let (_, fp) = needs_confirmation(handle.plan_switch_mode(
        Some(MPG322UR_QD_OLED_X24_PATH),
        None,
        fps.clone(),
        false,
        None,
        true,
    ));
    transport.set_value_byte(MPG322UR_QD_OLED_X24_PATH, 71, 0xff);
    for from in [None, Some("user")] {
        let r =
            handle.plan_switch_mode(Some(MPG322UR_QD_OLED_X24_PATH), None, fps.clone(), true, reviewed(fp, from), true);
        match (from, r) {
            (None, Err(DaemonError::Refused(Refusal::StartingModeUnknown)))
            | (Some(_), Err(DaemonError::Refused(Refusal::ModeChanged { found: None, .. }))) => {}
            (_, other) => panic!("{from:?}: {other:?}"),
        }
    }
    assert!(matches!(
        handle.plan_switch_mode(Some(MPG322UR_QD_OLED_X24_PATH), None, fps, false, None, true),
        Err(DaemonError::Refused(Refusal::StartingModeUnknown))
    ));
    assert_eq!(transport.apply_calls(), 0);
    host.shutdown();
}

#[test]
fn invalid_reviewed_is_an_invalid_request() {
    use moncontrol_daemon::WireReviewed;
    let tmp = TempEndpoint::new("badreviewed");
    let transport = FakeTransport::single_mpg322ur_qd_oled_x24();
    let host = DaemonHost::start(
        DaemonConfig {
            endpoint: Some(tmp.endpoint.clone()),
            enable_ipc: true,
            poll_interval: Duration::from_secs(60),
            ..DaemonConfig::default()
        },
        transport.clone(),
        |_| {},
    )
    .expect("start daemon");
    let mut client = IpcClient::connect(&tmp.endpoint).expect("connect");
    let mut send = |reviewed: WireReviewed| {
        client.request(Request::PlanSet {
            path: Some(MPG322UR_QD_OLED_X24_PATH.into()),
            expected_serial: None,
            id: "mprt".into(),
            value: 1,
            confirm: true,
            reviewed: Some(reviewed),
            apply: true,
        })
    };
    for bad in [
        WireReviewed { fingerprint: "not-a-fingerprint".into(), from_mode: None },
        WireReviewed { fingerprint: "00000000000000ab".into(), from_mode: Some("nope".into()) },
    ] {
        assert!(matches!(send(bad),Err(IpcClientError::Daemon(e)) if e.kind=="usage"));
    }
    assert_eq!(transport.apply_calls(), 0);
    host.shutdown();
}
