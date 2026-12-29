//! Full app -> embedded daemon -> fake transport regressions. No HID or installed app storage.
#[path = "support/endpoint.rs"]
mod endpoint;
#[path = "../../moncontrol-daemon/tests/support/mod.rs"]
mod support;
use moncontrol_app::{
    App,
    device::{DaemonBackend, DeviceBackend, DeviceError, set_backend},
    store::{self, ModeSync},
};
use moncontrol_daemon::WatchMode;
use nsh_core::{
    desktop::{Display, DisplayId},
    element::Root,
    platform::{Lifecycle, Os},
    prelude::*,
    time::Clock,
};
use nsh_engine::EngineConfig;
use nsh_testing::{DialogAnswer, Headless, MemoryStorage};
use std::{
    sync::{Arc, Mutex, MutexGuard},
    time::{Duration, Instant, SystemTime},
};
use support::*;

#[derive(Clone, Default, Debug)]
struct Seen {
    loaded: bool,
    value: Option<i32>,
    hdr: bool,
    mode: Option<&'static str>,
    block: Option<String>,
    error: Option<DeviceError>,
    sync: Option<ModeSync>,
    usage: Option<(u64, u64)>,
}
static SEEN: Mutex<Seen> = Mutex::new(Seen {
    loaded: false,
    value: None,
    hdr: false,
    mode: None,
    block: None,
    error: None,
    sync: None,
    usage: None,
});
static SERIAL: Mutex<()> = Mutex::new(());

#[component]
fn Harness() -> impl IntoElement {
    let app = App::element(());
    let s = store::store();
    effect(move || {
        *SEEN.lock().unwrap() = Seen {
            loaded: s.loaded(),
            value: s.value("brightness"),
            hdr: s.hdr(),
            mode: s.mode(),
            block: s.write_block(),
            error: s.error(),
            sync: Some(s.mode_sync("user")),
            usage: s.usage().map(|usage| (usage.total_seconds, usage.since_clean_seconds)),
        };
    });
    view().child(app)
}

struct Session {
    app: Headless,
    backend: Arc<DaemonBackend>,
    fake: Fake,
    storage: Arc<MemoryStorage>,
    _guard: MutexGuard<'static, ()>,
}
impl Drop for Session {
    fn drop(&mut self) {
        self.backend.shutdown();
    }
}

fn start(fake: Fake, os: Os) -> Session {
    start_with_clock(fake, os, Clock::system())
}

fn start_with_clock(fake: Fake, os: Os, clock: Clock) -> Session {
    start_configured(fake, os, clock, config())
}

fn start_configured(fake: Fake, os: Os, clock: Clock, daemon: moncontrol_daemon::DaemonConfig) -> Session {
    let guard = SERIAL.lock().unwrap_or_else(|error| error.into_inner());
    *SEEN.lock().unwrap() = Seen::default();
    let transport = fake.clone();
    let backend = Arc::new(DaemonBackend::with_config_and_transport(daemon, move || transport.clone()));
    set_backend(backend.clone());
    let storage = MemoryStorage::new([("prefs_v1".into(), r#"{"language":"en","keep_running":true}"#.into())]);
    let mut config = EngineConfig { storage: Some(storage.clone()), clock, ..EngineConfig::new(Root::of::<Harness>()) };
    config.environment.os = os;
    let mut app = Headless::start(config).unwrap();
    app.first_render().unwrap();
    app.reopen().unwrap();
    Session { app, backend, fake, storage, _guard: guard }
}

fn seen() -> Seen {
    SEEN.lock().unwrap().clone()
}
fn until(app: &mut Headless, name: &str, predicate: impl Fn(&Seen) -> bool) -> Result<(), String> {
    // The probe is not rendered UI: inspect after draining the engine, not only on mount batches.
    let deadline = Instant::now() + Duration::from_secs(4);
    loop {
        app.idle(Duration::from_millis(10))?;
        if predicate(&seen()) {
            return Ok(());
        }
        if Instant::now() >= deadline {
            return Err(format!("{name} timed out; observed {:?}", seen()));
        }
    }
}
fn profiles(storage: &MemoryStorage) -> String {
    storage.entries().get("mode_profiles_v1").cloned().unwrap_or_default()
}

#[test]
fn disconnected_launch_attaches_detaches_and_reattaches_without_restart() -> Result<(), String> {
    let mut session = start(Fake::default(), Os::MacOs);
    until(&mut session.app, "disconnected launch", |s| s.loaded && s.error == Some(DeviceError::NotFound))?;
    session.fake.edit(|state| state.devices.push(device("one")));
    until(&mut session.app, "attached", |s| s.value.is_some() && s.error.is_none())?;
    session.fake.edit(|state| state.devices.clear());
    until(&mut session.app, "detached", |s| s.value.is_none() && s.error == Some(DeviceError::NotFound))?;
    session.fake.edit(|state| state.devices.push(device("two")));
    until(&mut session.app, "reattached", |s| s.value.is_some() && s.error.is_none())?;
    assert_eq!(session.fake.edit(|state| state.writes), 0);
    Ok(())
}

#[test]
fn osd_and_hdr_sync_but_auto_backup_remains_sdr_only() -> Result<(), String> {
    let mut session = start(Fake::single(), Os::MacOs);
    until(&mut session.app, "SDR auto-backup", |s| s.sync == Some(ModeSync::Synced))?;
    session.fake.edit(|state| state.devices[0].values[72] = 0x30 + 61);
    until(&mut session.app, "OSD value auto-sync", |s| s.value == Some(61))?;
    let sdr_profiles = profiles(&session.storage);
    assert!(sdr_profiles.contains("Image.Brightness"));
    session.fake.edit(|state| {
        state.devices[0].values = report("x24-hdr-on", "values");
        state.devices[0].status = report("x24-hdr-on", "status");
        state.devices[0].hdr = Some(true);
    });
    until(&mut session.app, "HDR auto-sync", |s| s.hdr && s.sync == Some(ModeSync::Saved))?;
    assert_eq!(profiles(&session.storage), sdr_profiles, "HDR must not overwrite the SDR backup");
    session.fake.edit(|state| {
        state.devices[0] = device("one");
        state.devices[0].values[72] = 0x30 + 62;
    });
    until(&mut session.app, "SDR restored", |s| !s.hdr && s.value == Some(62) && s.sync == Some(ModeSync::Synced))?;
    assert_ne!(profiles(&session.storage), sdr_profiles);
    assert_eq!(session.fake.edit(|state| state.writes), 0);
    Ok(())
}

#[test]
fn visibility_lifecycle_display_and_wake_control_polling_including_linux() -> Result<(), String> {
    for os in [Os::MacOs, Os::Linux] {
        let clock = Clock::manual(SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000));
        let mut session = start_with_clock(Fake::single(), os, clock);
        until(&mut session.app, "initial read", |s| s.value.is_some())?;
        session.app.set_environment("background lifecycle", |env| env.lifecycle = Lifecycle::Background)?;
        session.app.idle(Duration::from_millis(100))?;
        let counts = session.fake.counts();
        session.app.idle(Duration::from_millis(150))?;
        if os == Os::Linux {
            assert!(session.fake.counts().1 > counts.1, "visible Linux windows ignore lifecycle");
        } else {
            assert_eq!(session.fake.counts(), counts, "hidden macOS app must not poll");
        }
        session.app.press_window_close("main")?;
        session.app.idle(Duration::from_millis(100))?;
        let counts = session.fake.counts();
        session.app.idle(Duration::from_secs(5))?;
        assert_eq!(session.fake.counts(), counts, "closing the last window stops periodic daemon watch polls");

        // The existing minute refresh still counts on-time and backs up SDR OSD changes.
        for minute in 1..=3 {
            let previous_profiles = profiles(&session.storage);
            let brightness = 60 + minute as i32;
            session.fake.edit(|state| state.devices[0].values[72] = 0x30 + brightness as u8);
            session.app.fast_forward(Duration::from_secs(60))?;
            until(&mut session.app, "hidden minute refresh", |s| {
                s.usage == Some((minute * 60, minute * 60)) && s.value == Some(brightness)
            })?;
            assert_ne!(profiles(&session.storage), previous_profiles, "hidden minute refresh must auto-back up SDR");
        }
        session.fake.edit(|state| state.devices.clear());
        // This tick counts the last successfully observed minute, then detects the detach.
        session.app.fast_forward(Duration::from_secs(60))?;
        until(&mut session.app, "hidden detach", |s| s.error == Some(DeviceError::NotFound) && s.usage.is_none())?;
        for _ in 0..2 {
            session.app.fast_forward(Duration::from_secs(60))?;
            session.app.idle(Duration::from_millis(100))?;
            assert_eq!(seen().error, Some(DeviceError::NotFound));
        }
        session.fake.edit(|state| state.devices.push(device("one")));
        session.app.fast_forward(Duration::from_secs(60))?;
        // usage() is unavailable while detached; reconnect to inspect its retained counters.
        until(&mut session.app, "hidden reattach without counting disconnected minutes", |s| {
            s.error.is_none() && s.usage == Some((240, 240))
        })?;
        let counts = session.fake.counts();
        let area = Bounds { origin: point(px(0.0), px(0.0)), size: size(px(1440.0), px(900.0)) };
        session.app.engine().control().set_displays(vec![Display::new(DisplayId(99), area, area, true)]);
        session.app.idle(Duration::from_millis(250))?;
        assert_eq!(session.fake.counts(), (counts.0 + 3, counts.1), "background topology burst enumerates only");
        let counts = session.fake.counts();
        session.app.set_environment("wake", |env| env.wake_count += 1)?;
        session.app.idle(Duration::from_millis(250))?;
        assert_eq!(session.fake.counts(), (counts.0 + 3, counts.1), "background wake burst is bounded");
        session.fake.edit(|state| state.devices[0].values[72] = 0x30 + 63);
        session.app.set_environment("foreground", |env| env.lifecycle = Lifecycle::Active)?;
        session.app.reopen()?;
        until(&mut session.app, "resume refresh", |s| s.value == Some(63))?;
    }
    Ok(())
}

#[test]
fn disconnect_during_post_write_recovery_keeps_reconnecting_until_attach() -> Result<(), String> {
    let mut session = start(Fake::single(), Os::MacOs);
    until(&mut session.app, "initial read", |s| s.value.is_some())?;
    let initial = seen().value;
    session.fake.edit(|state| state.disconnect_after_write = true);
    session.app.press("id:nav-general")?;
    session.app.press("id:power_led >> role:switch")?;
    until(&mut session.app, "reconnecting after unverified write", |s| {
        s.block.as_deref().is_some_and(|text| text.contains("Reconnecting"))
    })?;
    // The watch's empty topology event must neither clear the last values nor end recovery.
    session.app.idle(Duration::from_millis(250))?;
    assert_eq!(seen().value, initial);
    assert!(seen().block.as_deref().is_some_and(|text| text.contains("Reconnecting")), "{:?}", seen());
    session.fake.edit(|state| {
        let read = state.detached.take().unwrap();
        state.devices.push(read);
    });
    until(&mut session.app, "attach completes recovery", |s| s.value == initial && s.block.is_none())?;
    // A later unplug within RECENT_WRITE_MS must go through refresh's same protection.
    session.fake.edit(|state| state.devices.clear());
    until(&mut session.app, "recent successful write reconnects", |s| {
        s.block.as_deref().is_some_and(|text| text.contains("Reconnecting"))
    })?;
    assert_eq!(seen().value, initial);
    assert_eq!(session.fake.edit(|state| state.writes), 1, "recovery only reads");
    Ok(())
}

#[test]
fn osd_mode_change_while_confirmation_is_open_refuses_the_stale_write() -> Result<(), String> {
    let mut session = start(Fake::single(), Os::MacOs);
    until(&mut session.app, "initial user mode", |s| s.mode == Some("user"))?;
    session.app.press("id:nav-gaming")?;
    session.app.answer_dialogs_myself();
    session.app.press("id:mprt >> role:switch")?;
    session.app.wait_until("confirmation", Duration::from_secs(3), |screen| !screen.dialogs().is_empty())?;
    let changed_mode = session.fake.edit(|state| {
        state.devices[0].values[71] = b'2';
        MODEL.recognized_mode(&state.devices[0].values).unwrap()
    });
    assert_ne!(changed_mode, "user");
    session.app.idle(Duration::from_millis(200))?;
    assert!(session.app.pending_dialog().is_some(), "the stale review must still be pending");
    session.app.answer_dialog(DialogAnswer::Press("Apply".into()))?;
    until(&mut session.app, "read the external mode", |s| s.mode == Some(changed_mode))?;
    assert_eq!(session.fake.edit(|state| state.writes), 0, "a stale reviewed plan must never send");
    // Explicitly stop on the fake; shutdown must not wake an idle watch again.
    session.backend.set_watch_mode(WatchMode::Off).unwrap();
    Ok(())
}

#[test]
fn cli_saved_switch_refreshes_the_app_without_watch_polling() -> Result<(), String> {
    let endpoint = endpoint::TestEndpoint::new();
    let mut daemon = endpoint.config();
    daemon.state_sync_interval = Duration::from_secs(3600);
    let mut session = start_configured(Fake::single(), Os::MacOs, Clock::system(), daemon);
    until(&mut session.app, "saved User", |s| s.sync == Some(ModeSync::Synced))?;
    let initial = seen().value;
    let from = session.fake.edit(|state| {
        state.devices[0].values[71] = b'2';
        state.devices[0].values[72] = 0x30 + 41;
        MODEL.recognized_mode(&state.devices[0].values).unwrap()
    });
    let run = |args: &[&str]| {
        let args = args.iter().map(std::ffi::OsString::from).collect::<Vec<_>>();
        let out = moncontrol_cli::execute_with_endpoint(&args, &endpoint.endpoint);
        assert_eq!(out.code, 0, "{:?} {:?}", out.stdout, out.stderr);
        serde_json::from_str::<serde_json::Value>(&out.stdout).unwrap()
    };
    run(&["show", "--json"]);
    until(&mut session.app, "external mode", |s| s.mode == Some(from) && s.value == Some(41))?;
    let preview = run(&["mode", "user", "--confirm", "--json"]);
    assert_eq!(preview["from_mode"], from);
    let fp = preview["fingerprint"].as_str().unwrap();
    assert_eq!(session.fake.edit(|state| state.writes), 0);
    let applied = run(&["mode", "user", "--confirm-plan", fp, "--from-mode", from, "--apply", "--json"]);
    assert_eq!(applied["result"], "verified");
    until(&mut session.app, "saved mode after CLI apply", |s| {
        s.mode == Some("user") && s.value == initial && s.sync == Some(ModeSync::Synced)
    })?;
    assert_eq!(session.fake.edit(|state| state.writes), 1);
    Ok(())
}
