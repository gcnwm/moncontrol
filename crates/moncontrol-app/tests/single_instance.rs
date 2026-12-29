//! App ownership and launch maintenance on real IPC + headless engines, never real hardware.
use moncontrol_app::App;
use moncontrol_app::cli_install::{self, CliInstallError, CliInstallStatus, CliInstaller};
use moncontrol_app::device::{self, DaemonBackend, DeviceBackend, InstanceClaim};
use moncontrol_app::notifications::{self, Notification, NotificationPermission, NotifierBackend};
use moncontrol_daemon::{
    DaemonConfig, DaemonHost, DeviceInfo, HardwareTransport, HidError, IpcClient, IpcEndpoint, PlanTxError,
    PlanTxOutcome, RawDeviceRead, RawReportsRead, ReminderReplyOutcome, Request, Response,
};
use moncontrol_protocol::model::ModelId;
use moncontrol_protocol::plan::{ExecutablePlan, Refusal};
use moncontrol_protocol::reminder::{ReminderEvent, ReminderReply};
use nsh_core::{element::Root, platform::Os};
use nsh_engine::EngineConfig;
use nsh_testing::{Headless, MemoryStorage};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

const PROFILES: &str = "mode_profiles_v1";

struct TestEndpoint {
    dir: PathBuf,
    endpoint: IpcEndpoint,
}

impl TestEndpoint {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..").canonicalize().unwrap();
        let dir =
            root.join("target").join(format!("si-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::SeqCst),));
        #[cfg(unix)]
        let endpoint = IpcEndpoint::unix_socket(dir.join("s"));
        #[cfg(windows)]
        let endpoint = IpcEndpoint::named_pipe(format!(
            r"\\.\pipe\moncontrol-si-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::SeqCst),
        ));
        Self { dir, endpoint }
    }

    fn config(&self) -> DaemonConfig {
        DaemonConfig { endpoint: Some(self.endpoint.clone()), ..DaemonConfig::default() }
    }
}

impl Drop for TestEndpoint {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

#[cfg(unix)]
struct RefusingPrimary {
    owner: DaemonHost,
    stop: Arc<AtomicBool>,
    server: Option<std::thread::JoinHandle<()>>,
}

#[cfg(unix)]
impl RefusingPrimary {
    fn new(endpoint: &TestEndpoint, error: moncontrol_daemon::DaemonError) -> Self {
        use moncontrol_daemon::{PROTOCOL_VERSION, ResponseEnvelope};
        use std::io::{BufRead, BufReader, Write};
        use std::os::unix::net::UnixListener;

        // Retain endpoint ownership while substituting a refusing/older app at its socket.
        let owner = DaemonHost::start(endpoint.config(), FakeTransport::default(), |_| {}).unwrap();
        let IpcEndpoint::UnixSocket(path) = &endpoint.endpoint;
        std::fs::remove_file(path).unwrap();
        let listener = UnixListener::bind(path).unwrap();
        listener.set_nonblocking(true).unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let stop_server = stop.clone();
        let server = std::thread::spawn(move || {
            while !stop_server.load(Ordering::SeqCst) {
                let (mut stream, _) = match listener.accept() {
                    Ok(pair) => pair,
                    Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(5));
                        continue;
                    }
                    Err(err) => panic!("{err}"),
                };
                // On macOS an accepted stream inherits the listener's non-blocking mode. Reading before the
                // client has written would then fail at once, and closing would break the client's write.
                stream.set_nonblocking(false).unwrap();
                // macOS refuses this (EINVAL) once the client has hung up, as one does when its
                // attempt times out: nobody is left to answer.
                if stream.set_read_timeout(Some(Duration::from_millis(200))).is_err() {
                    continue;
                }
                let mut line = String::new();
                let _ = BufReader::new(stream.try_clone().unwrap()).read_line(&mut line);
                let mut response = serde_json::to_vec(&ResponseEnvelope::Err {
                    protocol_version: if matches!(error, moncontrol_daemon::DaemonError::VersionMismatch { .. }) {
                        17
                    } else {
                        PROTOCOL_VERSION
                    },
                    error: if matches!(error, moncontrol_daemon::DaemonError::InvalidRequest { .. }) {
                        moncontrol_daemon::RemoteError::unsupported()
                    } else {
                        error.clone().into()
                    },
                })
                .unwrap();
                response.push(b'\n');
                let _ = stream.write_all(&response);
            }
        });
        Self { owner, stop, server: Some(server) }
    }
}

#[cfg(unix)]
impl Drop for RefusingPrimary {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(server) = self.server.take() {
            server.join().unwrap();
        }
        self.owner.shutdown();
    }
}

#[derive(Clone, Default)]
struct FakeTransport {
    calls: Arc<AtomicUsize>,
}

impl HardwareTransport for FakeTransport {
    type ReminderHandle = ();

    fn list(&self) -> Result<Vec<DeviceInfo>, HidError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        Ok(Vec::new())
    }
    fn identify(&self, _: &DeviceInfo) -> Result<ModelId, HidError> {
        panic!("no fake device is connected")
    }
    fn read_device(&self, _: &str) -> Result<RawDeviceRead, HidError> {
        panic!("no fake device is connected")
    }
    fn read_reports(&self, _: &str) -> Result<RawReportsRead, HidError> {
        panic!("no fake device is connected")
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
        F: FnOnce(ModelId, &[u8], &[u8], Option<bool>) -> Result<ExecutablePlan, Refusal>,
    {
        panic!("startup must never write")
    }
    fn panel_protect_short(&self, _: &str, _: Option<&str>) -> Result<Option<Vec<u8>>, HidError> {
        panic!("startup must never clean the panel")
    }
    fn poll_reminder(&self, _: &str) -> Result<(Vec<u8>, ()), HidError> {
        panic!("startup must never poll reminders without opt-in")
    }
    fn send_reminder_reply_on(
        &self,
        _: (),
        _: ReminderEvent,
        _: ReminderReply,
    ) -> Result<ReminderReplyOutcome, HidError> {
        panic!("startup must never reply to reminders")
    }
}

struct NoNotifications;
impl NotifierBackend for NoNotifications {
    fn permission(&self) -> NotificationPermission {
        NotificationPermission::Unavailable
    }
    fn request_permission(&self) -> NotificationPermission {
        panic!("no launch permission prompt")
    }
    fn show(&self, _: Notification) -> bool {
        panic!("no launch notification")
    }
    fn close(&self, _: &str) {}
    fn next_press(&self) -> Option<String> {
        None
    }
}

struct FakeInstaller {
    status: Mutex<CliInstallStatus>,
    checks: AtomicUsize,
    installs: AtomicUsize,
    completed: AtomicBool,
    fail: bool,
    status_entered: AtomicBool,
    status_gate: (Mutex<bool>, Condvar),
}

impl FakeInstaller {
    fn new(status: CliInstallStatus) -> Self {
        Self {
            status: Mutex::new(status),
            checks: AtomicUsize::new(0),
            installs: AtomicUsize::new(0),
            completed: AtomicBool::new(false),
            fail: false,
            status_entered: AtomicBool::new(false),
            status_gate: (Mutex::new(true), Condvar::new()),
        }
    }
    fn release(&self) {
        *self.status_gate.0.lock().unwrap() = true;
        self.status_gate.1.notify_all();
    }
}

impl CliInstaller for FakeInstaller {
    fn status(&self) -> CliInstallStatus {
        self.status_entered.store(true, Ordering::SeqCst);
        let gate = self.status_gate.0.lock().unwrap();
        let (gate, timeout) =
            self.status_gate.1.wait_timeout_while(gate, Duration::from_secs(5), |open| !*open).unwrap();
        assert!(!timeout.timed_out(), "CLI check must not block UI startup");
        drop(gate);
        self.checks.fetch_add(1, Ordering::SeqCst);
        self.status.lock().unwrap().clone()
    }
    fn install(&self) -> Result<CliInstallStatus, CliInstallError> {
        self.installs.fetch_add(1, Ordering::SeqCst);
        let mut status = self.status.lock().unwrap();
        let CliInstallStatus::UpdateAvailable { source, target, on_path } = status.clone() else {
            panic!("only a stale managed CLI may be installed at startup")
        };
        let result = if self.fail {
            Err(CliInstallError::Io("simulated update failure".into()))
        } else {
            *status = CliInstallStatus::Installed { source, target, on_path };
            Ok(status.clone())
        };
        self.completed.store(true, Ordering::SeqCst);
        result
    }
    fn uninstall(&self) -> Result<(), CliInstallError> {
        panic!("no startup uninstall")
    }
}

struct TestGuard {
    _lock: MutexGuard<'static, ()>,
    backends: Vec<Arc<DaemonBackend>>,
    installers: Vec<Arc<FakeInstaller>>,
}

impl TestGuard {
    fn new() -> Self {
        static LOCK: Mutex<()> = Mutex::new(());
        let lock = LOCK.lock().unwrap_or_else(|p| p.into_inner());
        assert!(!device::is_demo_mode(), "these tests inject fake backends, not demo mode");
        notifications::set_notifier(Arc::new(NoNotifications));
        Self { _lock: lock, backends: Vec::new(), installers: Vec::new() }
    }
    fn backend(&mut self, endpoint: &TestEndpoint) -> (Arc<DaemonBackend>, FakeTransport) {
        let fake = FakeTransport::default();
        let transport = fake.clone();
        let backend = Arc::new(DaemonBackend::with_config_and_transport(endpoint.config(), move || transport.clone()));
        device::set_backend(backend.clone());
        self.backends.push(backend.clone());
        (backend, fake)
    }
    fn installer(&mut self, installer: FakeInstaller) -> Arc<FakeInstaller> {
        let installer = Arc::new(installer);
        cli_install::set_installer(installer.clone());
        self.installers.push(installer.clone());
        installer
    }
}

impl Drop for TestGuard {
    fn drop(&mut self) {
        for installer in &self.installers {
            installer.release();
        }
        for backend in &self.backends {
            backend.shutdown();
        }
        cli_install::clear_installer();
        notifications::clear_notifier();
    }
}

fn stale_cli() -> CliInstallStatus {
    CliInstallStatus::UpdateAvailable {
        source: "/fake/app/moncontrol".into(),
        target: "/fake/bin/moncontrol".into(),
        on_path: true,
    }
}

fn storage() -> Arc<MemoryStorage> {
    MemoryStorage::new([
        ("prefs_v1".to_owned(), r#"{"language":"en","keep_running":true}"#.to_owned()),
        (
            PROFILES.to_owned(),
            serde_json::to_string_pretty(&serde_json::json!([
                {
                    "profile": {
                        "model": "mpg322ur_qd_oled_x24", "mode": "user",
                        "data": { "cmds": { "Image.Brightness": [55, true, true] }, "nums": {} }
                    },
                    "source": "imported"
                },
                {
                    "profile": {
                        "model": "mpg322ur_qd_oled_x24", "mode": "rts",
                        "data": { "cmds": { "Image.Brightness": [44, true, true] }, "nums": {} }
                    },
                    "source": "imported"
                }
            ]))
            .unwrap(),
        ),
    ])
}

fn start(storage: Arc<MemoryStorage>) -> Headless {
    let mut config = EngineConfig { storage: Some(storage), ..EngineConfig::new(Root::of::<App>()) };
    config.environment.os = Os::MacOs;
    let mut app = Headless::start(config).unwrap();
    app.first_render().unwrap();
    app
}

fn wait_background(mut ready: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(3);
    while !ready() {
        assert!(Instant::now() < deadline, "background task did not finish");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn second_app_instance_exits_without_starting_store_or_mutating_profiles_and_focuses_first() -> Result<(), String> {
    let endpoint = TestEndpoint::new();
    let mut guard = TestGuard::new();
    let (primary, primary_fake) = guard.backend(&endpoint);
    let first_installer = guard.installer(FakeInstaller::new(CliInstallStatus::NotInstalled {
        source: None,
        target: "/fake/bin/moncontrol".into(),
    }));
    let shared_storage = storage();
    let mut first = start(shared_storage.clone());
    wait_background(|| {
        primary_fake.calls.load(Ordering::SeqCst) > 0 && first_installer.checks.load(Ordering::SeqCst) == 1
    });
    assert_eq!(primary.claim_instance(), InstanceClaim::Primary);
    assert!(first.window_ids()?.is_empty(), "primary starts tray-only");
    let before = shared_storage.entries();

    let (secondary, secondary_fake) = guard.backend(&endpoint);
    let installer = guard.installer(FakeInstaller::new(stale_cli()));
    let mut second = start(shared_storage.clone());
    assert!(second.quit());
    assert!(second.window_ids()?.is_empty());
    assert_eq!(secondary.claim_instance(), InstanceClaim::Secondary { activated: true });
    assert_eq!(secondary_fake.calls.load(Ordering::SeqCst), 0);
    assert_eq!(installer.checks.load(Ordering::SeqCst), 0);
    assert_eq!(installer.installs.load(Ordering::SeqCst), 0);
    assert_eq!(shared_storage.entries(), before, "secondary must not save preferences or profiles");
    drop(second);
    assert_eq!(shared_storage.entries(), before, "no secondary quit-persist hook");

    device::set_backend(primary);
    cli_install::set_installer(first_installer);
    first.wait_for("role:button[Preferences]")?;
    assert_eq!(first.window_ids()?, vec!["main".to_owned()], "activation opens the primary window");
    Ok(())
}

#[cfg(unix)]
#[test]
fn secondary_instance_never_falls_back_when_primary_refuses_activate() -> Result<(), String> {
    let endpoint = TestEndpoint::new();
    let mut guard = TestGuard::new();
    let _owner =
        RefusingPrimary::new(&endpoint, moncontrol_daemon::DaemonError::Busy { message: "activation refused".into() });
    let (secondary, fake) = guard.backend(&endpoint);
    let installer = guard.installer(FakeInstaller::new(stale_cli()));
    let saved = storage();
    let before = saved.entries();
    let started = Instant::now();
    let mut second = start(saved.clone());
    assert!(started.elapsed() < Duration::from_secs(3), "bounded contention retry");
    assert!(second.quit());
    assert_eq!(secondary.claim_instance(), InstanceClaim::Secondary { activated: false });
    assert!(!secondary.is_ipc_owner());
    assert!(secondary.read().is_err());
    assert_eq!(fake.calls.load(Ordering::SeqCst), 0, "no non-IPC worker may service the secondary");
    assert_eq!(installer.checks.load(Ordering::SeqCst), 0);
    assert_eq!(installer.installs.load(Ordering::SeqCst), 0);
    assert_eq!(saved.entries(), before);
    drop(second);
    Ok(())
}

#[cfg(unix)]
#[test]
fn an_older_primary_also_prevents_a_second_store() {
    use device::ActivateOutcome;
    use moncontrol_daemon::DaemonError;
    let endpoint = TestEndpoint::new();
    let mut guard = TestGuard::new();
    for error in [
        DaemonError::InvalidRequest { message: "unknown operation activate".into() },
        DaemonError::VersionMismatch { daemon: 17, client: moncontrol_daemon::PROTOCOL_VERSION },
    ] {
        let _owner = RefusingPrimary::new(&endpoint, error);
        assert_eq!(device::try_activate_endpoint(&endpoint.endpoint), ActivateOutcome::RunningOtherVersion);
        let (secondary, fake) = guard.backend(&endpoint);
        assert_eq!(secondary.claim_instance(), InstanceClaim::Secondary { activated: false });
        assert_eq!(fake.calls.load(Ordering::SeqCst), 0);
    }
}

#[cfg(unix)]
#[test]
fn non_contention_io_errors_alone_allow_degraded_startup() {
    let endpoint = TestEndpoint::new();
    let mut guard = TestGuard::new();
    std::fs::create_dir_all(&endpoint.dir).unwrap();
    let IpcEndpoint::UnixSocket(path) = &endpoint.endpoint;
    std::fs::write(path, b"foreign file: must not be removed").unwrap();
    let (backend, fake) = guard.backend(&endpoint);
    assert_eq!(backend.claim_instance(), InstanceClaim::DegradedNoIpc);
    assert!(!backend.is_ipc_owner());
    assert!(backend.read().is_err());
    assert_eq!(fake.calls.load(Ordering::SeqCst), 1, "degraded primary may read the fake");
    assert!(backend.set_reminders_enabled(true).is_err());
    assert_eq!(std::fs::read(path).unwrap(), b"foreign file: must not be removed");
}

#[test]
fn concurrent_claims_start_only_one_host() {
    let endpoint = TestEndpoint::new();
    let _guard = TestGuard::new();
    let starts = Arc::new(AtomicUsize::new(0));
    let count = starts.clone();
    let backend = Arc::new(DaemonBackend::with_config_and_transport(endpoint.config(), move || {
        count.fetch_add(1, Ordering::SeqCst);
        FakeTransport::default()
    }));
    std::thread::scope(|scope| {
        let claims: Vec<_> = (0..8).map(|_| scope.spawn(|| backend.claim_instance())).collect();
        for claim in claims {
            assert_eq!(claim.join().unwrap(), InstanceClaim::Primary);
        }
    });
    assert_eq!(starts.load(Ordering::SeqCst), 1);
    backend.shutdown();
}

#[test]
fn bare_binary_second_launch_activates_running_daemon_and_exits_zero() {
    let endpoint = TestEndpoint::new();
    let _guard = TestGuard::new();
    let (tx, rx) = std::sync::mpsc::channel();
    let fake = FakeTransport::default();
    let host = DaemonHost::start(endpoint.config(), fake.clone(), move |event| {
        let _ = tx.send(event);
    })
    .unwrap();
    let mut child = std::process::Command::new(env!("CARGO_BIN_EXE_moncontrol-app"))
        .env(moncontrol_daemon::ENV_IPC_ENDPOINT, endpoint.endpoint.to_string())
        .env_remove("MONCONTROL_DEMO_SNAPSHOT")
        .spawn()
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status;
        }
        if Instant::now() >= deadline {
            child.kill().unwrap();
            child.wait().unwrap();
            panic!("secondary binary did not exit before starting a platform app");
        }
        std::thread::sleep(Duration::from_millis(10));
    };
    assert!(status.success(), "{status}");
    assert_eq!(rx.recv_timeout(Duration::from_secs(1)).unwrap(), moncontrol_daemon::DaemonEvent::Activate);
    assert_eq!(fake.calls.load(Ordering::SeqCst), 0);
    host.shutdown();
}

#[test]
fn nsh_json_enables_single_instance() {
    let manifest: serde_json::Value = serde_json::from_str(include_str!("../nsh.json")).unwrap();
    assert_eq!(manifest["singleInstance"], true);
    assert_eq!(manifest["id"], "dev.zois.moncontrol");
}

#[test]
fn primary_startup_silently_updates_stale_managed_cli_only() -> Result<(), String> {
    let mut guard = TestGuard::new();
    let cli_files = TestEndpoint::new();
    std::fs::create_dir_all(&cli_files.dir).unwrap();
    let copy = cli_files.dir.join("moncontrol-copy");
    std::fs::write(&copy, b"stale managed CLI copy").unwrap();
    let statuses = [
        CliInstallStatus::UpdateAvailable { source: "/fake/app/moncontrol".into(), target: copy, on_path: true },
        CliInstallStatus::NotInstalled { source: None, target: "/fake/bin/moncontrol".into() },
        CliInstallStatus::Installed {
            source: "/fake/app/moncontrol".into(),
            target: "/fake/bin/moncontrol".into(),
            on_path: true,
        },
        CliInstallStatus::Conflict { target: "/fake/bin/moncontrol".into() },
    ];
    for (index, status) in statuses.into_iter().enumerate() {
        assert_eq!(cli_install::can_silent_update(&status), index == 0);
        let endpoint = TestEndpoint::new();
        let (backend, _) = guard.backend(&endpoint);
        let installer = FakeInstaller::new(status);
        *installer.status_gate.0.lock().unwrap() = false;
        let installer = guard.installer(installer);
        let mut app = start(storage());
        wait_background(|| installer.status_entered.load(Ordering::SeqCst));
        // The installer is still blocked, but the engine started and can open a window.
        app.reopen()?;
        app.wait_for("role:button[Preferences]")?;
        assert_eq!(installer.checks.load(Ordering::SeqCst), 0);
        installer.release();
        // Silent completion deliberately doesn't invalidate the screen, so wait on the
        // blocking task directly rather than Headless's screen-change-driven wait_until.
        wait_background(|| {
            installer.checks.load(Ordering::SeqCst) == 1 && (index != 0 || installer.completed.load(Ordering::SeqCst))
        });
        assert_eq!(installer.installs.load(Ordering::SeqCst), usize::from(index == 0));
        assert!(app.screen().dialogs().is_empty());
        assert_eq!(app.screen().count("id:toast")?, 0, "startup must be silent");
        drop(app);
        backend.shutdown();
    }
    Ok(())
}

#[cfg(unix)]
#[test]
fn unix_symlink_cli_update_requires_explicit_preferences_update() -> Result<(), String> {
    let endpoint = TestEndpoint::new();
    let cli_files = TestEndpoint::new();
    let mut guard = TestGuard::new();
    guard.backend(&endpoint);
    std::fs::create_dir_all(&cli_files.dir).unwrap();
    let installed_source = cli_files.dir.join("installed-app-cli");
    let temporary_source = cli_files.dir.join("temporary-app-cli");
    let target = cli_files.dir.join("moncontrol");
    std::fs::write(&installed_source, b"installed app CLI").unwrap();
    std::fs::write(&temporary_source, b"temporary app CLI").unwrap();
    std::os::unix::fs::symlink(&installed_source, &target).unwrap();
    let status = CliInstallStatus::UpdateAvailable { source: temporary_source, target: target.clone(), on_path: true };
    assert!(!cli_install::can_silent_update(&status));
    let installer = guard.installer(FakeInstaller::new(status));

    // A completed call proves the negative without racing the asynchronous startup task.
    cli_install::maybe_silent_update_on_startup();
    assert_eq!(installer.checks.load(Ordering::SeqCst), 1);
    assert_eq!(installer.installs.load(Ordering::SeqCst), 0);

    let mut app = start(storage());
    wait_background(|| installer.checks.load(Ordering::SeqCst) == 2);
    assert_eq!(installer.installs.load(Ordering::SeqCst), 0);
    assert_eq!(std::fs::read_link(&target).unwrap(), installed_source);
    app.reopen()?;
    app.press("role:button[Preferences]")?;
    app.wait_for("id:cli-update")?;
    assert_eq!(installer.installs.load(Ordering::SeqCst), 0);
    assert_eq!(app.screen().count("id:toast")?, 0, "startup must be silent");

    app.press("id:cli-update")?;
    app.wait_until("explicit CLI update completes", Duration::from_secs(3), |_| {
        installer.completed.load(Ordering::SeqCst)
    })?;
    assert_eq!(installer.installs.load(Ordering::SeqCst), 1);
    Ok(())
}

#[test]
fn failed_silent_cli_update_leaves_preferences_update_available() -> Result<(), String> {
    let endpoint = TestEndpoint::new();
    let mut guard = TestGuard::new();
    guard.backend(&endpoint);
    let mut installer = FakeInstaller::new(stale_cli());
    installer.fail = true;
    let installer = guard.installer(installer);
    let mut app = start(storage());
    wait_background(|| installer.completed.load(Ordering::SeqCst));
    app.reopen()?;
    app.press("role:button[Preferences]")?;
    app.wait_for("id:cli-update")?;
    assert_eq!(installer.installs.load(Ordering::SeqCst), 1);
    assert_eq!(app.screen().count("id:toast")?, 0, "failure must leave Update, not a toast");
    Ok(())
}

#[test]
fn activation_still_answers_after_a_secondary_exits() {
    let endpoint = TestEndpoint::new();
    let mut guard = TestGuard::new();
    let (primary, _) = guard.backend(&endpoint);
    assert_eq!(primary.claim_instance(), InstanceClaim::Primary);
    let (secondary, _) = guard.backend(&endpoint);
    assert_eq!(secondary.claim_instance(), InstanceClaim::Secondary { activated: true });
    secondary.shutdown();
    let mut client = IpcClient::connect(&endpoint.endpoint).unwrap();
    assert!(matches!(client.request(Request::Ping {}).unwrap(), Response::Pong));
}
