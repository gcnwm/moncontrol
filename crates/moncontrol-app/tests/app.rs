//! The app's flows on the real engine, headless, against a fake device built from a captured
//! MPG322UR X24 state. Writes go through the protocol planner exactly as on the device.

use moncontrol_app::device::{
    set_backend, DeviceBackend, DeviceError, DeviceRead, DeviceTarget, WriteOutcome,
};
use moncontrol_app::notifications::{
    set_notifier, Notification, NotificationPermission, NotifierBackend,
};
use moncontrol_app::store::reminder_notification_id;
use moncontrol_app::{App, MainPreview, TrayPanelPreview};
use moncontrol_daemon::{DaemonDeviceRead, DaemonEvent, PendingReminder, ReminderClearReason};
use moncontrol_protocol::model::ModelId;
use moncontrol_protocol::plan::Context;
use moncontrol_protocol::profiles::{import_profile_backup, ModeProfile};
use moncontrol_protocol::reminder::{ReminderEvent, ReminderReply};
use nsh_core::{element::Root, platform::Os, prelude::px, time::Clock, DialogButtonStyle, Size};
use nsh_engine::EngineConfig;
use nsh_testing::{windowed_root, DialogAnswer, Headless, MemoryStorage};
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, SystemTime};

fn research() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../research")
}

fn report(name: &str) -> Vec<u8> {
    let text = std::fs::read_to_string(research().join("snapshots").join(name)).unwrap();
    let rx = text.lines().rfind(|l| l.starts_with("RX=")).expect("RX line");
    let bytes: Vec<u8> = rx[3..].split('-').map(|h| u8::from_str_radix(h, 16).unwrap()).collect();
    assert_eq!(bytes.len(), 257);
    bytes[1..].to_vec()
}

struct EventQueue {
    events: VecDeque<DaemonEvent>,
    closed: bool,
}

struct Gate {
    entered: Mutex<bool>,
    entered_cv: Condvar,
    released: Mutex<bool>,
    released_cv: Condvar,
}

impl Gate {
    fn new() -> Self {
        Self {
            entered: Mutex::new(false),
            entered_cv: Condvar::new(),
            released: Mutex::new(false),
            released_cv: Condvar::new(),
        }
    }
    fn wait_inside(&self) {
        {
            let mut e = self.entered.lock().unwrap();
            *e = true;
            self.entered_cv.notify_all();
        }
        let mut r = self.released.lock().unwrap();
        while !*r {
            r = self.released_cv.wait(r).unwrap();
        }
    }
    fn wait_until_entered(&self, timeout: Duration) -> bool {
        let mut e = self.entered.lock().unwrap();
        let deadline = std::time::Instant::now() + timeout;
        while !*e {
            let Some(rem) = deadline.checked_duration_since(std::time::Instant::now()) else {
                return false;
            };
            let (guard, res) = self.entered_cv.wait_timeout(e, rem).unwrap();
            e = guard;
            if res.timed_out() {
                return *e;
            }
        }
        true
    }
    fn release(&self) {
        let mut r = self.released.lock().unwrap();
        *r = true;
        self.released_cv.notify_all();
    }
}

/// A monitor in memory: writes are planned by the protocol crate and their expected values
/// become the new state.
struct FakeBackend {
    state: Mutex<(Vec<u8>, Vec<u8>)>,
    writes: AtomicUsize,
    written_offsets: Mutex<Vec<Vec<usize>>>,
    write_targets: Mutex<Vec<Option<DeviceTarget>>>,
    ipc_owner: AtomicBool,
    enable_error: Mutex<Option<DeviceError>>,
    enable_true_gate: Mutex<Option<Arc<Gate>>>,
    enable_calls: Mutex<Vec<bool>>,
    pause_calls: AtomicUsize,
    reply_error_once: Mutex<Option<DeviceError>>,
    replies: Mutex<Vec<(u64, String, ReminderEvent, ReminderReply)>>,
    dismissals: Mutex<Vec<u64>>,
    reply_accepted: AtomicBool,
    event_queue: Mutex<EventQueue>,
    event_cv: Condvar,
}

const MODEL: ModelId = ModelId::Mpg322urQdOledX24;
const SDR: Context = Context { hdr_active: Some(false) };

impl FakeBackend {
    fn new() -> Self {
        let values = report("x24-presence-all-restored-values.txt");
        let status = report("x24-presence-all-restored-status.txt");
        FakeBackend {
            state: Mutex::new((values, status)),
            writes: AtomicUsize::new(0),
            written_offsets: Mutex::new(Vec::new()),
            write_targets: Mutex::new(Vec::new()),
            ipc_owner: AtomicBool::new(true),
            enable_error: Mutex::new(None),
            enable_true_gate: Mutex::new(None),
            enable_calls: Mutex::new(Vec::new()),
            pause_calls: AtomicUsize::new(0),
            reply_error_once: Mutex::new(None),
            replies: Mutex::new(Vec::new()),
            dismissals: Mutex::new(Vec::new()),
            reply_accepted: AtomicBool::new(true),
            event_queue: Mutex::new(EventQueue {
                events: VecDeque::new(),
                closed: false,
            }),
            event_cv: Condvar::new(),
        }
    }
    fn write_count(&self) -> usize {
        self.writes.load(Ordering::SeqCst)
    }
    fn written_offsets(&self) -> Vec<Vec<usize>> {
        self.written_offsets.lock().unwrap().clone()
    }
    fn write_targets(&self) -> Vec<Option<DeviceTarget>> {
        self.write_targets.lock().unwrap().clone()
    }
    fn set_ipc_owner(&self, owner: bool) {
        self.ipc_owner.store(owner, Ordering::SeqCst);
    }
    fn set_enable_error(&self, err: Option<DeviceError>) {
        *self.enable_error.lock().unwrap() = err;
    }
    fn set_enable_true_gate(&self, gate: Option<Arc<Gate>>) {
        *self.enable_true_gate.lock().unwrap() = gate;
    }
    fn set_reply_error_once(&self, err: Option<DeviceError>) {
        *self.reply_error_once.lock().unwrap() = err;
    }
    fn enable_calls(&self) -> Vec<bool> {
        self.enable_calls.lock().unwrap().clone()
    }
    fn pause_calls(&self) -> usize {
        self.pause_calls.load(Ordering::SeqCst)
    }
    fn replies(&self) -> Vec<(u64, String, ReminderEvent, ReminderReply)> {
        self.replies.lock().unwrap().clone()
    }
    fn dismissals(&self) -> Vec<u64> {
        self.dismissals.lock().unwrap().clone()
    }
    fn set_reply_accepted(&self, accepted: bool) {
        self.reply_accepted.store(accepted, Ordering::SeqCst);
    }
    fn push_event(&self, ev: DaemonEvent) {
        let mut q = self.event_queue.lock().unwrap();
        q.events.push_back(ev);
        self.event_cv.notify_all();
    }
    fn set_raw_value_byte(&self, offset: usize, byte: u8) {
        self.state.lock().unwrap().0[offset] = byte;
    }
    fn snapshot(&self) -> DeviceRead {
        let (v, s) = self.state.lock().unwrap().clone();
        DeviceRead {
            path: "/fake/x24-0".into(),
            serial: Some("SN001".into()),
            model: MODEL,
            values: v,
            status: s,
            hdr: false,
            product: Some("Fake".into()),
        }
    }
    fn daemon_read(&self) -> DaemonDeviceRead {
        let (v, s) = self.state.lock().unwrap().clone();
        DaemonDeviceRead {
            path: "/fake/x24-0".into(),
            serial: Some("SN001".into()),
            product: Some("Fake".into()),
            model: MODEL,
            values: v,
            status: s,
            hdr: false,
        }
    }
    fn apply(&self, plan: moncontrol_protocol::Plan) -> WriteOutcome {
        if plan.wire_changes.is_empty() {
            return WriteOutcome::NoChange(self.snapshot());
        }
        let offsets: Vec<usize> = plan.wire_changes.iter().map(|c| c.offset).collect();
        self.written_offsets.lock().unwrap().push(offsets);
        self.writes.fetch_add(1, Ordering::SeqCst);
        self.state.lock().unwrap().0 = plan.expected_values.clone();
        WriteOutcome::Applied(self.snapshot())
    }
}

impl DeviceBackend for FakeBackend {
    fn read(&self) -> Result<DeviceRead, DeviceError> {
        Ok(self.snapshot())
    }
    fn set(
        &self,
        target: Option<&DeviceTarget>,
        id: &str,
        value: i32,
        confirm: bool,
    ) -> Result<WriteOutcome, DeviceError> {
        self.write_targets.lock().unwrap().push(target.cloned());
        let (v, s) = self.state.lock().unwrap().clone();
        let plan = MODEL.plan_set(&v, &s, SDR, id, value, confirm)?;
        Ok(self.apply(plan))
    }
    fn switch_mode(
        &self,
        target: Option<&DeviceTarget>,
        profile: &ModeProfile,
        confirm: bool,
    ) -> Result<WriteOutcome, DeviceError> {
        self.write_targets.lock().unwrap().push(target.cloned());
        let (v, s) = self.state.lock().unwrap().clone();
        let plan = MODEL.plan_switch_mode(&v, &s, SDR, profile, confirm)?;
        Ok(self.apply(plan))
    }
    fn panel_protect(&self, target: Option<&DeviceTarget>) -> Result<(), DeviceError> {
        self.write_targets.lock().unwrap().push(target.cloned());
        self.writes.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }
    fn is_ipc_owner(&self) -> bool {
        self.ipc_owner.load(Ordering::SeqCst)
    }
    fn set_reminders_enabled(&self, enabled: bool) -> Result<(), DeviceError> {
        if enabled {
            if let Some(gate) = self.enable_true_gate.lock().unwrap().take() {
                gate.wait_inside();
            }
            if let Some(err) = self.enable_error.lock().unwrap().clone() {
                return Err(err);
            }
        }
        self.enable_calls.lock().unwrap().push(enabled);
        Ok(())
    }
    fn pause_reminder_polling(&self) -> Result<(), DeviceError> {
        self.pause_calls.fetch_add(1, Ordering::SeqCst);
        self.enable_calls.lock().unwrap().push(false);
        Ok(())
    }
    fn reply_reminder(
        &self,
        id: u64,
        device_path: &str,
        event: ReminderEvent,
        reply: ReminderReply,
    ) -> Result<bool, DeviceError> {
        if let Some(err) = self.reply_error_once.lock().unwrap().take() {
            return Err(err);
        }
        self.replies
            .lock()
            .unwrap()
            .push((id, device_path.to_owned(), event, reply));
        Ok(self.reply_accepted.load(Ordering::SeqCst))
    }
    fn dismiss_reminder(&self, id: u64) -> Result<(), DeviceError> {
        self.dismissals.lock().unwrap().push(id);
        Ok(())
    }
    fn next_event(&self) -> Option<DaemonEvent> {
        let mut q = self.event_queue.lock().unwrap();
        loop {
            if let Some(ev) = q.events.pop_front() {
                return Some(ev);
            }
            if q.closed {
                return None;
            }
            q = self.event_cv.wait(q).unwrap();
        }
    }
    fn shutdown(&self) {
        let mut q = self.event_queue.lock().unwrap();
        q.closed = true;
        self.event_cv.notify_all();
    }
}

struct PressQueue {
    presses: VecDeque<String>,
    closed: bool,
}

struct FakeNotifier {
    permission: Mutex<NotificationPermission>,
    request_permission: Mutex<NotificationPermission>,
    request_gate: Mutex<Option<Arc<Gate>>>,
    show_result: AtomicBool,
    shown: Mutex<Vec<Notification>>,
    closed: Mutex<Vec<String>>,
    press_queue: Mutex<PressQueue>,
    press_cv: Condvar,
}

impl FakeNotifier {
    fn new(perm: NotificationPermission) -> Self {
        Self {
            permission: Mutex::new(perm),
            request_permission: Mutex::new(perm),
            request_gate: Mutex::new(None),
            show_result: AtomicBool::new(true),
            shown: Mutex::new(Vec::new()),
            closed: Mutex::new(Vec::new()),
            press_queue: Mutex::new(PressQueue {
                presses: VecDeque::new(),
                closed: false,
            }),
            press_cv: Condvar::new(),
        }
    }
    fn set_permissions(&self, current: NotificationPermission, on_request: NotificationPermission) {
        *self.permission.lock().unwrap() = current;
        *self.request_permission.lock().unwrap() = on_request;
    }
    fn set_request_gate(&self, gate: Option<Arc<Gate>>) {
        *self.request_gate.lock().unwrap() = gate;
    }
    fn set_show_result(&self, ok: bool) {
        self.show_result.store(ok, Ordering::SeqCst);
    }
    fn shown(&self) -> Vec<Notification> {
        self.shown.lock().unwrap().clone()
    }
    fn closed_ids(&self) -> Vec<String> {
        self.closed.lock().unwrap().clone()
    }
    fn push_press(&self, id: impl Into<String>) {
        let mut q = self.press_queue.lock().unwrap();
        q.presses.push_back(id.into());
        self.press_cv.notify_all();
    }
}

impl NotifierBackend for FakeNotifier {
    fn permission(&self) -> NotificationPermission {
        *self.permission.lock().unwrap()
    }
    fn request_permission(&self) -> NotificationPermission {
        if let Some(gate) = self.request_gate.lock().unwrap().take() {
            gate.wait_inside();
        }
        *self.request_permission.lock().unwrap()
    }
    fn show(&self, notification: Notification) -> bool {
        self.shown.lock().unwrap().push(notification);
        self.show_result.load(Ordering::SeqCst)
    }
    fn close(&self, id: &str) {
        self.closed.lock().unwrap().push(id.to_owned());
    }
    fn next_press(&self) -> Option<String> {
        let mut q = self.press_queue.lock().unwrap();
        loop {
            if let Some(id) = q.presses.pop_front() {
                return Some(id);
            }
            if q.closed {
                return None;
            }
            q = self.press_cv.wait(q).unwrap();
        }
    }
    fn shutdown(&self) {
        let mut q = self.press_queue.lock().unwrap();
        q.closed = true;
        self.press_cv.notify_all();
    }
}

struct TestGuard {
    _lock: MutexGuard<'static, ()>,
    backend: Arc<FakeBackend>,
    notifier: Arc<FakeNotifier>,
}

impl Drop for TestGuard {
    fn drop(&mut self) {
        self.backend.shutdown();
        self.notifier.shutdown();
    }
}

fn acquire_env() -> (TestGuard, Arc<FakeBackend>, Arc<FakeNotifier>) {
    static TEST_LOCK: Mutex<()> = Mutex::new(());
    let lock = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let backend = Arc::new(FakeBackend::new());
    let notifier = Arc::new(FakeNotifier::new(NotificationPermission::Granted));
    set_backend(backend.clone());
    set_notifier(notifier.clone());
    let guard = TestGuard {
        _lock: lock,
        backend: backend.clone(),
        notifier: notifier.clone(),
    };
    (guard, backend, notifier)
}

fn acquire_backend() -> (TestGuard, Arc<FakeBackend>) {
    let (guard, backend, _) = acquire_env();
    (guard, backend)
}

fn start(root: Root) -> Headless {
    let prefs = r#"{"language":"zh"}"#.to_owned();
    start_with_storage(root, MemoryStorage::new([("prefs_v1".to_owned(), prefs)]), Clock::system())
}

fn start_with_storage(root: Root, storage: Arc<MemoryStorage>, clock: Clock) -> Headless {
    let mut config = EngineConfig {
        viewport: Size::new(px(1100.0), px(900.0)),
        storage: Some(storage),
        clock,
        ..EngineConfig::new(root)
    };
    config.environment.os = Os::MacOs;
    let mut app = Headless::start(config).unwrap();
    app.first_render().unwrap();
    app
}

fn shot(app: &Headless) -> String {
    app.screen().texts().join(" | ")
}

#[test]
fn flows() -> Result<(), String> {
    let (_guard, _) = acquire_backend();

    // 1–2. The panel names the monitor, shows no HDR badge, and offers brightness.
    let mut panel = start(windowed_root::<TrayPanelPreview>());
    panel.wait_for("text:322UR X24")?;
    panel.wait_for("label:亮度")?;
    assert!(!panel.shows("HDR"), "{}", shot(&panel));

    // A step on the brightness slider (a screen reader's increment, the same path as an arrow
    // key) commits one write: 70 → 71.
    let thumb = panel.screen().press_target("role:adjustable[亮度]")?.ok_or("no brightness thumb")?;
    panel.engine().control().dispatch_event(
        thumb,
        nsh_core::EventKind::AccessibilityAction,
        nsh_core::EventPayload::Map(vec![("actionName", nsh_core::PayloadValue::Str("increment".into()))]),
    );
    panel.wait_for("text:71")?;
    // The keyboard, in the panel's Tab order (Clean → Open → Quit → Mode → Brightness):
    // Left on the brightness thumb steps back to 70.
    for _ in 0..5 {
        panel.press_key("tab")?;
    }
    panel.press_key("left")?;
    panel.wait_for("text:70")?;

    // 3–6 on the main window.
    let mut app = start(windowed_root::<MainPreview>());
    app.press("label:显示器设置")?;
    app.wait_for("label:OLED 护理")?;

    // 3. OLED care collapses and expands.
    app.wait_for("label:静态画面检测")?;
    app.press("label:OLED 护理")?;
    app.wait_for_gone("label:静态画面检测", Duration::from_secs(3))?;
    app.press("label:OLED 护理")?;
    app.wait_for("label:静态画面检测")?;

    // 4. Turning static screen detection off hides its children; on shows them again.
    app.wait_for("text:静态画面：开始时间")?;
    app.press("label:静态画面检测")?;
    app.wait_for_gone("text:静态画面：开始时间", Duration::from_secs(3))?;
    app.press("label:静态画面检测")?;
    app.wait_for("text:静态画面：开始时间")?;

    // 6. MPRT has side effects: cancel leaves it off; apply turns Adaptive-Sync off.
    let checked = |app: &Headless, sel: &str| app.screen().accessibility_state(sel).ok().and_then(|a| a.checked);
    app.wait_for("label:MPRT")?;
    assert_eq!(checked(&app, "label:Adaptive-Sync"), Some(nsh_core::Checked::True), "{}", shot(&app));
    app.on_dialog(|_| DialogAnswer::Press("取消".to_owned()));
    app.press("label:MPRT")?;
    app.wait_until("the confirmation was asked", Duration::from_secs(3), |s| s.dialogs().len() == 1)?;
    app.idle(Duration::from_millis(300))?;
    assert_eq!(checked(&app, "label:MPRT"), Some(nsh_core::Checked::False), "{}", shot(&app));
    assert_eq!(checked(&app, "label:Adaptive-Sync"), Some(nsh_core::Checked::True));
    app.on_dialog(|_| DialogAnswer::Press("应用".to_owned()));
    app.press("label:MPRT")?;
    app.wait_until("Adaptive-Sync turned off", Duration::from_secs(3), |s| {
        s.accessibility_state("label:Adaptive-Sync").ok().and_then(|a| a.checked) == Some(nsh_core::Checked::False)
    })?;
    assert_eq!(checked(&app, "label:MPRT"), Some(nsh_core::Checked::True));

    // 5. Importing the GI export stores a profile for all 11 modes.
    let export = research().join("backup/current_config.txt");
    app.press("label:模式与导入")?;
    app.on_pick_paths(vec![export])?;
    app.press("text:导入 Gaming Intelligence 配置…")?;
    app.wait_for("text:选择要导入的模式")?;
    app.press("text:应用")?;
    app.wait_for("text:已导入 11 个模式")?;
    app.wait_until("every mode imported", Duration::from_secs(3), |s| s.count("text:导入").unwrap_or(0) >= 11)?;
    assert_eq!(app.screen().count("text:无")?, 0, "{}", shot(&app));
    Ok(())
}

#[test]
fn migration_clears_exposure_and_preserves_state() -> Result<(), String> {
    let (_guard, _) = acquire_backend();

    let legacy_prefs = r#"{"language":"en","quick_controls":["brightness","low_blue_light"],"exposure_enabled":true}"#.to_owned();
    let legacy_exposure = serde_json::json!({
        "mpg322ur_qd_oled_x24": {
            "schema": 1,
            "cols": 24,
            "rows": 10,
            "cells": vec![1.0_f64; 240],
            "sample_count": 35,
            "first_sample_unix_ms": 1000,
            "last_sample_unix_ms": 2000,
        }
    })
    .to_string();
    let seeded_usage = r#"{"mpg322ur_qd_oled_x24":{"total_seconds":120,"since_clean_seconds":60,"last_clean_unix_ms":null}}"#.to_owned();
    let seeded_profiles = serde_json::json!([
        {
            "profile": {
                "model": "mpg322ur_qd_oled_x24",
                "mode": "user",
                "data": {
                    "cmds": { "Image.Brightness": [55, true, true] },
                    "nums": {}
                }
            },
            "source": "imported"
        }
    ])
    .to_string();

    let storage = MemoryStorage::new([
        ("prefs_v1".to_owned(), legacy_prefs),
        ("exposure_v1".to_owned(), legacy_exposure),
        ("usage_v1".to_owned(), seeded_usage),
        ("mode_profiles_v1".to_owned(), seeded_profiles),
    ]);

    let clock = Clock::manual(SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000));
    let mut app = start_with_storage(windowed_root::<MainPreview>(), storage.clone(), clock.clone());

    // 1. exposure_v1 is cleared on Store startup.
    app.wait_for("text:Total use")?;
    app.wait_for("text:Pixel Shift")?;
    assert!(!storage.entries().contains_key("exposure_v1"));

    // 2. Overview shows seeded usage and panel care, and does not show burn-in heatmap.
    app.wait_for("text:0h 02min")?;
    app.wait_for("text:0h 01min")?;
    assert!(app.shows("Panel care"), "{}", shot(&app));
    assert!(!app.shows("Burn-in heatmap"), "{}", shot(&app));
    assert!(!app.shows("Start recording"), "{}", shot(&app));
    assert!(!app.shows("Collecting data"), "{}", shot(&app));

    // 3. Preferences omits "Heatmap recording" and preserves "en" + quick_controls.
    app.press("label:Preferences")?;
    app.wait_for("text:Quick controls")?;
    assert!(!app.shows("Heatmap recording"), "{}", shot(&app));
    assert!(app.shows("Language"), "{}", shot(&app));
    assert!(app.shows("Brightness"), "{}", shot(&app));
    assert!(app.shows("Low Blue Light"), "{}", shot(&app));

    // 4. Minute tick still increments usage seconds and persists on quit.
    app.press("label:Overview")?;
    app.wait_for("text:0h 02min")?;
    app.fast_forward(Duration::from_secs(60))?;
    app.wait_for("text:0h 03min")?;
    assert!(app.shows("0h 02min"), "{}", shot(&app));
    app.idle(Duration::from_millis(100))?;
    drop(app);

    let after_first = storage.entries();
    assert!(!after_first.contains_key("exposure_v1"));
    let usage_json: serde_json::Value = serde_json::from_str(&after_first["usage_v1"]).unwrap();
    assert_eq!(usage_json["mpg322ur_qd_oled_x24"]["total_seconds"], 180);
    assert_eq!(usage_json["mpg322ur_qd_oled_x24"]["since_clean_seconds"], 120);

    // 5. Restarting with the resulting storage preserves prefs, updated usage, and mode profile.
    let mut app2 = start_with_storage(windowed_root::<MainPreview>(), storage.clone(), Clock::manual(SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_001_000)));
    app2.wait_for("text:0h 03min")?;
    app2.wait_for("text:0h 02min")?;
    app2.wait_for("text:Pixel Shift")?;
    assert!(!app2.shows("Burn-in heatmap"), "{}", shot(&app2));

    app2.press("label:Preferences")?;
    app2.wait_for("text:Quick controls")?;
    assert!(!app2.shows("Heatmap recording"), "{}", shot(&app2));
    assert!(app2.shows("Brightness"), "{}", shot(&app2));
    assert!(app2.shows("Low Blue Light"), "{}", shot(&app2));

    app2.press("label:Modes & import")?;
    app2.wait_for("text:Imported")?;
    drop(app2);

    let after_second = storage.entries();
    assert!(!after_second.contains_key("exposure_v1"));
    let prefs_json: serde_json::Value = serde_json::from_str(&after_second["prefs_v1"]).unwrap();
    assert_eq!(prefs_json["language"], "en");
    assert_eq!(prefs_json["quick_controls"], serde_json::json!(["brightness", "low_blue_light"]));
    let profiles_json: serde_json::Value = serde_json::from_str(&after_second["mode_profiles_v1"]).unwrap();
    assert_eq!(profiles_json[0]["profile"]["mode"], "user");
    assert_eq!(profiles_json[0]["profile"]["data"]["cmds"]["Image.Brightness"][0], 55);
    assert_eq!(profiles_json[0]["source"], "imported");
    Ok(())
}

struct TempFile(PathBuf);

impl TempFile {
    fn new(tag: &str) -> Self {
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let id = SEQ.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("moncontrol-{tag}-{}-{id}.json", std::process::id()));
        let _ = std::fs::remove_file(&path);
        Self(path)
    }
}

impl Drop for TempFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

#[test]
fn backup_and_restore_two_modes_and_switch_confirmation() -> Result<(), String> {
    let (_guard, backend) = acquire_backend();

    let en_prefs = r#"{"language":"en"}"#.to_owned();
    let mut app = start_with_storage(
        windowed_root::<MainPreview>(),
        MemoryStorage::new([("prefs_v1".to_owned(), en_prefs.clone())]),
        Clock::system(),
    );
    app.press("label:Modes & import")?;
    app.wait_for("text:Back up profiles…")?;

    // Before importing GI, the connected monitor's current mode ("User") is stored as Read from monitor.
    app.wait_for("id:user >> text:Read from monitor")?;
    app.press("text:Back up profiles…")?;
    app.wait_for("text:Choose modes to back up")?;
    app.wait_for("text:Read from monitor")?;
    app.press("role:button[Cancel]")?;
    app.wait_for_gone("text:Choose modes to back up", Duration::from_secs(3))?;

    // Import all 11 modes from GI export.
    let export = research().join("backup/current_config.txt");
    app.on_pick_paths(vec![export])?;
    app.press("text:Import Gaming Intelligence profiles…")?;
    app.wait_for("text:Choose modes to import")?;
    app.on_dialog(|_| DialogAnswer::Press("Cancel".to_owned()));
    app.press("role:button[Apply]")?;
    app.wait_for("text:Imported 11 modes")?;
    app.wait_until("all modes imported", Duration::from_secs(3), |s| s.count("text:Imported").unwrap_or(0) >= 11)?;

    // Open Backup dialog, verify confirm disables when 0 checked, then select only User & RTS.
    app.press("text:Back up profiles…")?;
    app.wait_for("text:Choose modes to back up")?;

    let all_labels = [
        "ECO",
        "User",
        "Premium Color",
        "FPS",
        "Racing",
        "RTS",
        "RPG",
        "Black White",
        "HDR",
        "AdobeRGB",
        "DisplayP3",
    ];
    for label in all_labels {
        app.press(&format!("role:checkbox[{label}]"))?;
    }
    assert!(app.screen().accessibility_state("role:button[Back up…]")?.disabled);

    app.press("role:checkbox[User]")?;
    app.press("role:checkbox[RTS]")?;
    assert!(!app.screen().accessibility_state("role:button[Back up…]")?.disabled);

    let backup_file = TempFile::new("two-modes-backup");
    app.on_pick_save_path(Some(backup_file.0.clone()))?;
    app.press("role:button[Back up…]")?;
    app.wait_for("text:Backed up 2 modes")?;

    let raw_backup = std::fs::read_to_string(&backup_file.0).map_err(|e| e.to_string())?;
    let parsed_backup = import_profile_backup(&raw_backup, Some(MODEL)).map_err(|e| e.to_string())?;
    let modes: Vec<&str> = parsed_backup.iter().map(|p| p.mode).collect();
    assert_eq!(modes, vec!["user", "rts"]);
    drop(app);

    // Fresh instance with clean storage: restore the 2-mode backup.
    let storage2 = MemoryStorage::new([("prefs_v1".to_owned(), en_prefs)]);
    let mut app2 = start_with_storage(windowed_root::<MainPreview>(), storage2.clone(), Clock::system());
    app2.press("label:Modes & import")?;
    app2.wait_for("id:user >> text:Read from monitor")?;
    app2.wait_for("id:rts >> text:None")?;

    let writes_before_restore = backend.write_count();
    app2.on_pick_paths(vec![backup_file.0.clone()])?;
    app2.press("text:Restore profiles…")?;
    app2.wait_for("text:Choose modes to restore")?;
    app2.wait_for("text:Replace")?;
    app2.wait_for("text:Add")?;

    // Restoring includes the active "User" mode, so it prompts ApplyNow; decline first so no write occurs yet.
    app2.on_dialog(|_| DialogAnswer::Press("Cancel".to_owned()));
    app2.press("role:button[Restore]")?;
    app2.wait_for("text:Restored 2 modes")?;
    app2.wait_until("apply-now dialog was asked", Duration::from_secs(3), |s| s.dialogs().len() == 1)?;
    assert_eq!(app2.screen().dialogs()[0].title.as_deref(), Some("Apply “User” to the monitor now?"));
    app2.wait_for("id:user >> text:Imported")?;
    app2.wait_for("id:rts >> text:Imported")?;
    assert_eq!(backend.write_count(), writes_before_restore);

    let stored: serde_json::Value = serde_json::from_str(&storage2.entries()["mode_profiles_v1"]).unwrap();
    let arr = stored.as_array().unwrap();
    assert_eq!(arr.len(), 2);
    assert!(arr.iter().any(|x| x["profile"]["mode"] == "user" && x["source"] == "imported"));
    assert!(arr.iter().any(|x| x["profile"]["mode"] == "rts" && x["source"] == "imported"));

    // Subsequent switch to restored "RTS" mode must prompt confirmation and apply via plan_switch_mode.
    app2.on_dialog(|_| DialogAnswer::Press("Cancel".to_owned()));
    app2.press("id:rts >> text:Switch")?;
    app2.wait_until("switch confirmation was asked", Duration::from_secs(3), |s| s.dialogs().len() == 2)?;
    assert!(app2.screen().dialogs()[1].title.as_deref().is_some_and(|t| t.starts_with("Switching to “RTS”")));
    app2.idle(Duration::from_millis(300))?;
    assert_eq!(backend.write_count(), writes_before_restore);
    assert!(!app2.shows("Current") || app2.screen().count("id:user >> text:Current")? == 1);

    app2.on_dialog(|_| DialogAnswer::Press("Apply".to_owned()));
    app2.press("id:rts >> text:Switch")?;
    app2.wait_until("second switch confirmation was asked", Duration::from_secs(3), |s| s.dialogs().len() == 3)?;
    app2.wait_for("id:rts >> text:Current")?;
    assert_eq!(backend.write_count(), writes_before_restore + 1);
    Ok(())
}

#[test]
fn corrupt_backups_leave_storage_and_device_untouched() -> Result<(), String> {
    let (_guard, backend) = acquire_backend();

    let en_prefs = r#"{"language":"en"}"#.to_owned();
    let seeded_profiles = serde_json::json!([
        {
            "profile": {
                "model": "mpg322ur_qd_oled_x24",
                "mode": "user",
                "data": {
                    "cmds": { "Image.Brightness": [55, true, true] },
                    "nums": {}
                }
            },
            "source": "imported"
        }
    ])
    .to_string();

    let storage = MemoryStorage::new([
        ("prefs_v1".to_owned(), en_prefs),
        ("mode_profiles_v1".to_owned(), seeded_profiles.clone()),
    ]);
    let mut app = start_with_storage(windowed_root::<MainPreview>(), storage.clone(), Clock::system());
    app.set_viewport(Size::new(px(760.0), px(520.0)))?;
    app.press("label:Modes & import")?;
    app.wait_for("text:Restore profiles…")?;

    let initial_stored = storage.entries()["mode_profiles_v1"].clone();
    let writes_before = backend.write_count();

    let corrupt_entry_file = TempFile::new("corrupt-entry");
    let corrupt_json = serde_json::json!({
        "version": 1,
        "profiles": [
            {
                "model": "mpg322ur_qd_oled_x24",
                "mode": "rts",
                "data": { "cmds": { "Image.Brightness": [65, true, true] }, "nums": {} }
            },
            {
                "model": "mpg322ur_qd_oled_x24",
                "mode": "fps",
                "data": { "cmds": "corrupted", "nums": {} }
            }
        ]
    })
    .to_string();
    std::fs::write(&corrupt_entry_file.0, corrupt_json).map_err(|e| e.to_string())?;
    app.on_pick_paths(vec![corrupt_entry_file.0.clone()])?;
    app.press("text:Restore profiles…")?;
    app.wait_for("text:Profile #2 in the backup is damaged")?;
    assert_eq!(storage.entries()["mode_profiles_v1"], initial_stored);
    assert_eq!(backend.write_count(), writes_before);

    let duplicate_file = TempFile::new("duplicate-mode");
    let dup_json = serde_json::json!({
        "version": 1,
        "profiles": [
            {
                "model": "mpg322ur_qd_oled_x24",
                "mode": "user",
                "data": { "cmds": { "Image.Brightness": [70, true, true] }, "nums": {} }
            },
            {
                "model": "mpg322ur_qd_oled_x24",
                "mode": "user",
                "data": { "cmds": { "Image.Brightness": [80, true, true] }, "nums": {} }
            }
        ]
    })
    .to_string();
    std::fs::write(&duplicate_file.0, dup_json).map_err(|e| e.to_string())?;
    app.on_pick_paths(vec![duplicate_file.0.clone()])?;
    app.press("text:Restore profiles…")?;
    app.wait_for("text:The backup has duplicate profiles for “User”")?;
    assert_eq!(storage.entries()["mode_profiles_v1"], initial_stored);
    assert_eq!(backend.write_count(), writes_before);

    let bad_version_file = TempFile::new("bad-version");
    let bad_ver_json = serde_json::json!({
        "version": 99,
        "profiles": [
            {
                "model": "mpg322ur_qd_oled_x24",
                "mode": "rts",
                "data": { "cmds": { "Image.Brightness": [65, true, true] }, "nums": {} }
            }
        ]
    })
    .to_string();
    std::fs::write(&bad_version_file.0, bad_ver_json).map_err(|e| e.to_string())?;
    app.on_pick_paths(vec![bad_version_file.0.clone()])?;
    app.press("text:Restore profiles…")?;
    app.wait_for("text:Unsupported backup version (v99)")?;
    assert_eq!(storage.entries()["mode_profiles_v1"], initial_stored);
    assert_eq!(backend.write_count(), writes_before);

    // Feeding a GI export into Restore profiles… tells the user to use GI import instead.
    app.on_pick_paths(vec![research().join("backup/current_config.txt")])?;
    app.press("text:Restore profiles…")?;
    app.wait_for("text:This looks like a Gaming Intelligence export — use “Import Gaming Intelligence profiles…” instead")?;
    assert_eq!(storage.entries()["mode_profiles_v1"], initial_stored);
    assert_eq!(backend.write_count(), writes_before);

    Ok(())
}

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let id = SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("moncontrol-dir-{tag}-{}-{id}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn overwriting_existing_backup_is_atomic_and_leaves_no_temp_files() -> Result<(), String> {
    let (_guard, _) = acquire_backend();

    let en_prefs = r#"{"language":"en"}"#.to_owned();
    let mut app = start_with_storage(
        windowed_root::<MainPreview>(),
        MemoryStorage::new([("prefs_v1".to_owned(), en_prefs)]),
        Clock::system(),
    );
    app.press("label:Modes & import")?;
    app.wait_for("id:user >> text:Read from monitor")?;

    let dir = TempDir::new("overwrite-backup");
    let backup_path = dir.0.join("backup.json");
    std::fs::write(&backup_path, "sentinel-existing-backup").map_err(|e| e.to_string())?;

    app.press("text:Back up profiles…")?;
    app.wait_for("text:Choose modes to back up")?;
    app.on_pick_save_path(Some(backup_path.clone()))?;
    app.press("role:button[Back up…]")?;
    app.wait_for("text:Backed up 1 modes")?;

    let raw = std::fs::read_to_string(&backup_path).map_err(|e| e.to_string())?;
    let parsed = import_profile_backup(&raw, Some(MODEL)).map_err(|e| e.to_string())?;
    assert_eq!(parsed.iter().map(|p| p.mode).collect::<Vec<_>>(), vec!["user"]);

    let siblings: Vec<String> = std::fs::read_dir(&dir.0)
        .map_err(|e| e.to_string())?
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    assert_eq!(siblings, vec!["backup.json"]);
    Ok(())
}

#[test]
fn restore_persistence_failure_leaves_memory_and_storage_untouched() -> Result<(), String> {
    let (_guard, backend) = acquire_backend();

    let en_prefs = r#"{"language":"en"}"#.to_owned();
    let seeded_profiles = serde_json::json!([
        {
            "profile": {
                "model": "mpg322ur_qd_oled_x24",
                "mode": "user",
                "data": {
                    "cmds": { "Image.Brightness": [55, true, true] },
                    "nums": {}
                }
            },
            "source": "imported"
        }
    ])
    .to_string();
    let used = "prefs_v1".len()
        + en_prefs.len()
        + "mode_profiles_v1".len()
        + seeded_profiles.len()
        + "filler".len();
    let filler = "x".repeat(nsh_core::storage::QUOTA - used - 50);

    let storage = MemoryStorage::new([
        ("prefs_v1".to_owned(), en_prefs),
        ("mode_profiles_v1".to_owned(), seeded_profiles.clone()),
        ("filler".to_owned(), filler),
    ]);
    let mut app = start_with_storage(windowed_root::<MainPreview>(), storage.clone(), Clock::system());
    app.press("label:Modes & import")?;
    app.wait_for("id:user >> text:Imported")?;
    app.wait_for("id:rts >> text:None")?;

    let backup_file = TempFile::new("quota-restore");
    let backup_json = serde_json::json!({
        "version": 1,
        "profiles": [
            {
                "model": "mpg322ur_qd_oled_x24",
                "mode": "rts",
                "data": { "cmds": { "Image.Brightness": [65, true, true] }, "nums": {} }
            }
        ]
    })
    .to_string();
    std::fs::write(&backup_file.0, backup_json).map_err(|e| e.to_string())?;

    let writes_before = backend.write_count();
    app.on_pick_paths(vec![backup_file.0.clone()])?;
    app.press("text:Restore profiles…")?;
    app.wait_for("text:Choose modes to restore")?;
    app.press("role:button[Restore]")?;
    app.wait_for("text:Couldn't save: storage is full")?;
    app.idle(Duration::from_millis(200))?;

    assert!(!app.shows("Restored 1 modes"), "{}", shot(&app));
    assert!(app.screen().dialogs().is_empty(), "{:?}", app.screen().dialogs());
    assert_eq!(app.screen().count("id:rts >> text:None")?, 1, "{}", shot(&app));
    assert_eq!(storage.entries()["mode_profiles_v1"], seeded_profiles);
    assert_eq!(backend.write_count(), writes_before);
    Ok(())
}

#[test]
fn file_picker_errors_surface_danger_toasts_and_cancel_stays_quiet() -> Result<(), String> {
    let (_guard, _) = acquire_backend();

    let en_prefs = r#"{"language":"en"}"#.to_owned();
    let mut app = start_with_storage(
        windowed_root::<MainPreview>(),
        MemoryStorage::new([("prefs_v1".to_owned(), en_prefs)]),
        Clock::system(),
    );
    app.press("label:Modes & import")?;
    app.wait_for("id:user >> text:Read from monitor")?;

    // File requests are unavailable in the default headless environment, so pickers return Err(..).
    app.press("text:Import Gaming Intelligence profiles…")?;
    app.wait_for("text:/^Couldn't read backup:/")?;

    app.press("text:Restore profiles…")?;
    app.wait_for("text:/^Couldn't read backup:/ >> nth=1")?;

    app.press("text:Back up profiles…")?;
    app.wait_for("text:Choose modes to back up")?;
    app.press("role:button[Back up…]")?;
    app.wait_for("text:/^Couldn't save backup:/")?;

    // Cancelling an open dialog (Ok(None)) returns quietly with no preview or new error toast.
    let err_count = app.screen().count("text:/^Couldn't read backup:/")?;
    app.on_pick_paths(vec![])?;
    app.press("text:Restore profiles…")?;
    app.idle(Duration::from_millis(200))?;
    assert!(!app.shows("Choose modes to restore"), "{}", shot(&app));
    assert_eq!(app.screen().count("text:/^Couldn't read backup:/")?, err_count);
    Ok(())
}

static LAST_MULTI_ICON_LEVEL: Mutex<Option<moncontrol_protocol::SettingView>> = Mutex::new(None);

#[nsh_core::prelude::component]
fn MainPreviewWithMultiIconProbe() -> impl nsh_core::prelude::IntoElement {
    use nsh_core::prelude::*;
    moncontrol_app::store::start();
    let s = moncontrol_app::store::store();
    effect(move || {
        *LAST_MULTI_ICON_LEVEL.lock().unwrap() = s.setting("multi_icon_level");
    });
    view()
        .flex_1()
        .child(moncontrol_app::main_window::shell())
        .child(
            nsh_base::button()
                .test_id("probe-set-multi-icon-level-1")
                .w(px(4.0))
                .h(px(4.0))
                .on_press(move || s.set_setting("multi_icon_level", 1)),
        )
}

#[test]
fn multi_icon_detection_nesting_and_parent_gate() -> Result<(), String> {
    let (_guard, backend) = acquire_backend();
    *LAST_MULTI_ICON_LEVEL.lock().unwrap() = None;

    let en_prefs = r#"{"language":"en"}"#.to_owned();
    let mut app = start_with_storage(
        windowed_root::<MainPreviewWithMultiIconProbe>(),
        MemoryStorage::new([("prefs_v1".to_owned(), en_prefs)]),
        Clock::system(),
    );

    // 1. Overview (Panel care) exposes multi_icon_detection and its burn-in warning.
    app.wait_for("text:Panel care")?;
    app.wait_for("id:multi_icon_detection")?;
    assert!(app.shows("Multi Icon Detection"), "{}", shot(&app));
    app.wait_for("id:multi_icon_detection >> text:Off reduces burn-in protection.")?;

    // 2. Monitor settings (OLED care) exposes multi_icon_detection with multi_icon_level underneath it while on.
    app.press("label:Monitor settings")?;
    app.wait_for("label:OLED care")?;
    app.wait_for("id:multi_icon_detection")?;
    app.wait_for("id:multi_icon_detection >> text:Off reduces burn-in protection.")?;
    app.wait_for("id:multi_icon_level")?;
    assert!(app.shows("Multi Icon: Reducing Level"), "{}", shot(&app));
    app.wait_until("initial multi_icon_level snapshot available and writable", Duration::from_secs(3), |_| {
        LAST_MULTI_ICON_LEVEL
            .lock()
            .unwrap()
            .as_ref()
            .is_some_and(|v| v.value == 0 && v.available && v.writable)
    })?;

    // 3. Turning multi_icon_detection off (0) touches only offset 178, hides multi_icon_level,
    //    marks multi_icon_level !available && !writable in the snapshot, and blocks direct writes.
    let writes_before = backend.write_count();
    app.press("label:Multi Icon Detection")?;
    app.wait_for_gone("id:multi_icon_level", Duration::from_secs(3))?;
    app.wait_until("multi_icon_level gated off in snapshot", Duration::from_secs(3), |_| {
        LAST_MULTI_ICON_LEVEL
            .lock()
            .unwrap()
            .as_ref()
            .is_some_and(|v| !v.available && !v.writable)
    })?;
    assert_eq!(backend.write_count(), writes_before + 1);
    assert_eq!(backend.written_offsets(), vec![vec![178]]);

    // Calling store.set_setting("multi_icon_level", 1) while multi_icon_detection == 0 performs zero device writes.
    app.press("id:probe-set-multi-icon-level-1")?;
    app.wait_for("text:“Multi Icon: Reducing Level” is not available right now")?;
    assert_eq!(backend.write_count(), writes_before + 1);
    assert_eq!(backend.written_offsets(), vec![vec![178]]);

    // 4. Turning multi_icon_detection back on (1) touches only offset 178 and reveals multi_icon_level again.
    app.press("label:Multi Icon Detection")?;
    app.wait_for("id:multi_icon_level")?;
    app.wait_until("multi_icon_level available and writable again", Duration::from_secs(3), |_| {
        LAST_MULTI_ICON_LEVEL
            .lock()
            .unwrap()
            .as_ref()
            .is_some_and(|v| v.available && v.writable)
    })?;
    assert_eq!(backend.write_count(), writes_before + 2);
    assert_eq!(backend.written_offsets(), vec![vec![178], vec![178]]);

    // 5. Writing multi_icon_level to 1 ("Level 2") succeeds and touches only offset 179.
    app.press("id:multi_icon_level >> text:Level 2")?;
    app.wait_until("multi_icon_level written to 1", Duration::from_secs(3), |_| {
        LAST_MULTI_ICON_LEVEL
            .lock()
            .unwrap()
            .as_ref()
            .is_some_and(|v| v.value == 1 && v.available && v.writable)
    })?;
    assert_eq!(backend.write_count(), writes_before + 3);
    assert_eq!(backend.written_offsets(), vec![vec![178], vec![178], vec![179]]);
    Ok(())
}

#[test]
fn phase_6_2_nested_controls_and_rgb_parent_gate() -> Result<(), String> {
    let (_guard, backend) = acquire_backend();

    let en_prefs = r#"{"language":"en"}"#.to_owned();
    let mut app = start_with_storage(
        windowed_root::<MainPreview>(),
        MemoryStorage::new([("prefs_v1".to_owned(), en_prefs)]),
        Clock::system(),
    );

    app.press("label:Monitor settings")?;
    app.wait_for("id:rgb_led")?;
    app.wait_for("id:rgb_brightness")?;

    // Baseline state has ai_brightness == 0, alarm_clock == 0, refresh_rate_overlay == 0, pip == 0.
    assert_eq!(app.screen().count("id:ai_brightness_custom")?, 0, "{}", shot(&app));
    assert_eq!(app.screen().count("id:alarm_clock_min_1")?, 0, "{}", shot(&app));
    assert_eq!(app.screen().count("id:alarm_clock_x")?, 0, "{}", shot(&app));
    assert_eq!(app.screen().count("id:refresh_rate_x")?, 0, "{}", shot(&app));
    assert_eq!(app.screen().count("id:pip_x")?, 0, "{}", shot(&app));

    // Toggling rgb_led off (0) triggers 1 write touching only offset 132 and hides rgb_brightness.
    let writes_before = backend.write_count();
    app.press("label:RGB LED")?;
    app.wait_for_gone("id:rgb_brightness", Duration::from_secs(3))?;
    assert_eq!(backend.write_count(), writes_before + 1);
    assert_eq!(backend.written_offsets(), vec![vec![132]]);

    // Toggling rgb_led back on (1) restores rgb_brightness.
    app.press("label:RGB LED")?;
    app.wait_for("id:rgb_brightness")?;
    assert_eq!(backend.write_count(), writes_before + 2);
    assert_eq!(backend.written_offsets(), vec![vec![132], vec![132]]);

    // Turning alarm_clock on (1) touches only offset 41 and reveals slot 1 (min/sec) while keeping slot 2 and X hidden.
    app.press("label:Alarm Clock")?;
    app.wait_for("id:alarm_clock_min_1")?;
    app.wait_for("id:alarm_clock_sec_1")?;
    assert_eq!(app.screen().count("id:alarm_clock_min_2")?, 0, "{}", shot(&app));
    assert_eq!(app.screen().count("id:alarm_clock_x")?, 0, "{}", shot(&app));
    assert_eq!(backend.write_count(), writes_before + 3);
    assert_eq!(backend.written_offsets(), vec![vec![132], vec![132], vec![41]]);
    Ok(())
}

fn make_pending_for(id: u64, path: &str, serial: Option<&str>, event: ReminderEvent) -> PendingReminder {
    PendingReminder {
        id,
        device_path: path.into(),
        serial: serial.map(str::to_owned),
        model: MODEL,
        event,
        choices: event.allowed_replies().to_vec(),
        seen_at_ms: 1_700_000_000_000 + id,
    }
}

fn make_pending(id: u64, event: ReminderEvent) -> PendingReminder {
    make_pending_for(id, "/fake/x24-0", Some("SN001"), event)
}

#[test]
fn panel_reminders_default_off_and_opt_in_permission_matrix() -> Result<(), String> {
    let (_guard, backend, notifier) = acquire_env();
    let en_prefs = r#"{"language":"en"}"#.to_owned();
    let storage = MemoryStorage::new([("prefs_v1".to_owned(), en_prefs)]);
    let mut app = start_with_storage(windowed_root::<MainPreview>(), storage.clone(), Clock::system());

    // 1. Default panel_reminders is false: zero enable calls on startup, switch visible & off on Overview.
    app.wait_for("id:panel-protect-reminders")?;
    assert!(app.shows("Panel Protect notifications"), "{}", shot(&app));
    assert!(app.shows("Off: your monitor's own OSD handles reminders"), "{}", shot(&app));
    assert_eq!(
        app.screen()
            .accessibility_state("label:Panel Protect notifications")?
            .checked,
        Some(nsh_core::Checked::False)
    );
    assert!(backend.enable_calls().is_empty());

    // 2. Denied permission keeps switch off, persists false, never enables polling, zero replies.
    notifier.set_permissions(NotificationPermission::Denied, NotificationPermission::Denied);
    app.press("label:Panel Protect notifications")?;
    app.wait_for("text:/Notification permission denied/")?;
    assert_eq!(
        app.screen()
            .accessibility_state("label:Panel Protect notifications")?
            .checked,
        Some(nsh_core::Checked::False)
    );
    assert!(backend.enable_calls().is_empty());
    assert!(backend.replies().is_empty());

    // 3. Unavailable permission keeps switch off, persists false, never enables polling, zero replies.
    notifier.set_permissions(NotificationPermission::Unavailable, NotificationPermission::Unavailable);
    app.press("label:Panel Protect notifications")?;
    app.wait_for("text:/System notifications are unavailable/")?;
    assert_eq!(
        app.screen()
            .accessibility_state("label:Panel Protect notifications")?
            .checked,
        Some(nsh_core::Checked::False)
    );
    assert!(backend.enable_calls().is_empty());
    assert!(backend.replies().is_empty());

    // 4. Granted permission persists panel_reminders = true and enables daemon polling.
    notifier.set_permissions(NotificationPermission::Granted, NotificationPermission::Granted);
    app.press("label:Panel Protect notifications")?;
    app.wait_until("switch checked true", Duration::from_secs(3), |s| {
        s.accessibility_state("label:Panel Protect notifications")
            .ok()
            .and_then(|a| a.checked)
            == Some(nsh_core::Checked::True)
    })?;
    assert!(app.shows("On: MonControl delivers reminders via system notifications"), "{}", shot(&app));
    assert_eq!(backend.enable_calls(), vec![true]);
    let prefs_json: serde_json::Value = serde_json::from_str(&storage.entries()["prefs_v1"]).unwrap();
    assert_eq!(prefs_json["panel_reminders"], true);

    // 5. Toggling off disables polling and persists panel_reminders = false.
    app.press("label:Panel Protect notifications")?;
    app.wait_until("switch checked false", Duration::from_secs(3), |s| {
        s.accessibility_state("label:Panel Protect notifications")
            .ok()
            .and_then(|a| a.checked)
            == Some(nsh_core::Checked::False)
    })?;
    assert_eq!(backend.enable_calls(), vec![true, false]);
    let prefs_json: serde_json::Value = serde_json::from_str(&storage.entries()["prefs_v1"]).unwrap();
    assert_eq!(prefs_json["panel_reminders"], false);
    Ok(())
}

#[test]
fn startup_with_revoked_permission_resets_persisted_opt_in() -> Result<(), String> {
    let (_guard, backend, notifier) = acquire_env();
    notifier.set_permissions(NotificationPermission::Denied, NotificationPermission::Denied);

    let seeded_prefs = r#"{"language":"en","panel_reminders":true}"#.to_owned();
    let storage = MemoryStorage::new([("prefs_v1".to_owned(), seeded_prefs)]);
    let mut app = start_with_storage(windowed_root::<MainPreview>(), storage.clone(), Clock::system());

    app.wait_for("id:panel-protect-reminders")?;
    app.wait_until("panel_reminders reset to false", Duration::from_secs(3), |s| {
        s.accessibility_state("label:Panel Protect notifications")
            .ok()
            .and_then(|a| a.checked)
            == Some(nsh_core::Checked::False)
    })?;
    assert!(
        backend.enable_calls().is_empty(),
        "must never enable polling when permission was revoked: {:?}",
        backend.enable_calls()
    );
    let prefs_json: serde_json::Value = serde_json::from_str(&storage.entries()["prefs_v1"]).unwrap();
    assert_eq!(prefs_json["panel_reminders"], false);
    Ok(())
}

#[test]
fn reminder_short_time_dedup_cancel_and_stale_click() -> Result<(), String> {
    let (_guard, backend, notifier) = acquire_env();
    let storage = MemoryStorage::new([("prefs_v1".to_owned(), r#"{"language":"en"}"#.to_owned())]);
    let mut app = start_with_storage(windowed_root::<MainPreview>(), storage, Clock::system());
    app.wait_for("id:panel-protect-reminders")?;

    // Emit ShortTime twice with same id -> deduplicated to 1 OS notification.
    let pending = make_pending(10, ReminderEvent::ShortTime);
    backend.push_event(DaemonEvent::ReminderDue(pending.clone()));
    backend.push_event(DaemonEvent::ReminderDue(pending));

    app.wait_for("id:pending-reminder-banner")?;
    app.wait_until("one OS notification shown", Duration::from_secs(3), |_| {
        notifier.shown().len() == 1
    })?;
    let expected_notif_id = reminder_notification_id(10);
    assert_eq!(notifier.shown()[0].id, expected_notif_id);
    assert_eq!(notifier.shown()[0].title, "Panel Protect recommended");
    assert!(notifier.shown()[0].body.contains("322UR X24 (SN001)"));

    // Notification press opens native dialog with explicit Run Panel Protect + Cancel actions
    // (regular Default style) and dedicated Dismiss (native Cancel/Escape style), NO Later;
    // never sends Execute directly on click.
    app.answer_dialogs_myself();
    notifier.push_press(expected_notif_id.clone());
    app.wait_until("dialog opened from notification press", Duration::from_secs(3), |s| {
        s.dialogs().len() == 1
    })?;
    let dlg = app.pending_dialog().expect("pending dialog");
    let labels: Vec<String> = dlg.buttons.iter().map(|b| b.text.clone()).collect();
    assert_eq!(labels, vec!["Run Panel Protect", "Cancel", "Dismiss"]);
    // Escape binds to DialogButtonStyle::Cancel -> MUST be Dismiss, NEVER Cancel!
    assert_eq!(dlg.buttons[0].style, DialogButtonStyle::Default);
    assert_eq!(dlg.buttons[1].style, DialogButtonStyle::Default);
    assert_eq!(dlg.buttons[2].style, DialogButtonStyle::Cancel);
    assert!(
        backend.replies().is_empty(),
        "clicking OS notification must never transmit a reply directly"
    );
    app.answer_dialog(DialogAnswer::Press("Cancel".to_owned()))?;

    app.wait_for("text:Panel Protect reminder canceled")?;
    app.wait_for_gone("id:pending-reminder-banner", Duration::from_secs(3))?;
    assert_eq!(
        backend.replies(),
        vec![(10, "/fake/x24-0".into(), ReminderEvent::ShortTime, ReminderReply::Cancel)]
    );
    assert!(notifier.closed_ids().contains(&expected_notif_id));

    // Stale second notification press -> zero dialogs, zero additional sends.
    let dialogs_before = app.screen().dialogs().len();
    notifier.push_press(expected_notif_id);
    notifier.push_press("unrelated-id");
    app.idle(Duration::from_millis(200))?;
    assert_eq!(app.screen().dialogs().len(), dialogs_before);
    assert_eq!(backend.replies().len(), 1);
    Ok(())
}

#[test]
fn reminder_later_execute_request_sent_and_dismiss_zero_sends() -> Result<(), String> {
    let (_guard, backend, notifier) = acquire_env();
    let seeded_usage = r#"{"mpg322ur_qd_oled_x24":{"total_seconds":3600,"since_clean_seconds":3600,"last_clean_unix_ms":null}}"#.to_owned();
    let storage = MemoryStorage::new([
        ("prefs_v1".to_owned(), r#"{"language":"en"}"#.to_owned()),
        ("usage_v1".to_owned(), seeded_usage),
    ]);
    let mut app = start_with_storage(windowed_root::<MainPreview>(), storage.clone(), Clock::system());
    app.wait_for("text:No record yet")?;
    app.wait_for("text:1h 00min")?;

    // 1. ShortTimeWithLater offers Execute / Later / Cancel actions + native Dismiss; explicit Later sends Later once.
    backend.push_event(DaemonEvent::ReminderDue(make_pending(
        21,
        ReminderEvent::ShortTimeWithLater,
    )));
    app.wait_for("id:pending-reminder-banner")?;
    app.on_dialog(|d| {
        let labels: Vec<&str> = d.buttons.iter().map(|b| b.text.as_str()).collect();
        assert_eq!(labels, vec!["Run Panel Protect", "Later", "Cancel", "Dismiss"]);
        assert_eq!(d.buttons[2].style, DialogButtonStyle::Default);
        assert_eq!(d.buttons[3].style, DialogButtonStyle::Cancel);
        DialogAnswer::Press("Later".to_owned())
    });
    app.press("id:pending-reminder-banner >> text:Review reminder")?;
    app.wait_for("text:Panel Protect reminder postponed")?;
    assert_eq!(
        backend.replies(),
        vec![(
            21,
            "/fake/x24-0".into(),
            ReminderEvent::ShortTimeWithLater,
            ReminderReply::Later
        )]
    );

    // 2a. Un-ACKed Execute, Later, and Cancel report no device confirmation honestly, and
    //     un-ACKed Execute MUST NOT mark cleaning history or activate cleaning write-lock.
    app.answer_dialogs_myself();
    backend.set_reply_accepted(false);
    backend.push_event(DaemonEvent::ReminderDue(make_pending(
        24,
        ReminderEvent::LongTime,
    )));
    app.wait_for("id:pending-reminder-banner")?;
    notifier.push_press(reminder_notification_id(24));
    app.wait_until("un-acked execute dialog opened", Duration::from_secs(3), |s| s.dialogs().len() == 2)?;
    app.answer_dialog(DialogAnswer::Press("Run Panel Protect".to_owned()))?;
    app.wait_for("text:Panel Protect request sent without a device confirmation reply")?;
    app.idle(Duration::from_millis(150))?;
    assert!(app.shows("No record yet"), "un-ACKed Execute must not record last clean: {}", shot(&app));
    assert!(
        !app.screen().accessibility_state("role:button[Clean screen]")?.disabled,
        "un-ACKed Execute must not activate cleaning write-lock"
    );
    let usage_after_unacked: serde_json::Value = serde_json::from_str(&storage.entries()["usage_v1"]).unwrap();
    assert!(usage_after_unacked["mpg322ur_qd_oled_x24"]["last_clean_unix_ms"].is_null());
    assert_eq!(usage_after_unacked["mpg322ur_qd_oled_x24"]["since_clean_seconds"], 3600);

    backend.push_event(DaemonEvent::ReminderDue(make_pending(
        25,
        ReminderEvent::ShortTimeWithLater,
    )));
    app.wait_for("id:pending-reminder-banner")?;
    notifier.push_press(reminder_notification_id(25));
    app.wait_until("un-acked later dialog opened", Duration::from_secs(3), |s| s.dialogs().len() == 3)?;
    app.answer_dialog(DialogAnswer::Press("Later".to_owned()))?;
    app.wait_for("text:Panel Protect postpone request sent without a device confirmation reply")?;

    backend.push_event(DaemonEvent::ReminderDue(make_pending(
        26,
        ReminderEvent::ShortTime,
    )));
    app.wait_for("id:pending-reminder-banner")?;
    notifier.push_press(reminder_notification_id(26));
    app.wait_until("un-acked cancel dialog opened", Duration::from_secs(3), |s| s.dialogs().len() == 4)?;
    app.answer_dialog(DialogAnswer::Press("Cancel".to_owned()))?;
    app.wait_for("text:Panel Protect cancel request sent without a device confirmation reply")?;

    // 2b. ACKed Execute sends Execute once, shows the honest "request sent" toast, records
    //     last_clean_unix_ms, resets since_clean_seconds to 0, and activates cleaning_until.
    backend.set_reply_accepted(true);
    backend.push_event(DaemonEvent::ReminderDue(make_pending(
        22,
        ReminderEvent::ShortTime,
    )));
    app.wait_for("id:pending-reminder-banner")?;
    notifier.push_press(reminder_notification_id(22));
    app.wait_until("execute dialog opened", Duration::from_secs(3), |s| s.dialogs().len() == 5)?;
    app.answer_dialog(DialogAnswer::Press("Run Panel Protect".to_owned()))?;
    app.wait_for("text:/Panel Protect request sent \\(cleaning runs/")?;
    app.wait_until("cleaning write-lock activated", Duration::from_secs(3), |s| {
        s.accessibility_state("role:button[Clean screen]")
            .ok()
            .is_some_and(|a| a.disabled)
    })?;
    app.idle(Duration::from_millis(150))?;
    assert_eq!(backend.replies().len(), 5);
    assert_eq!(backend.replies()[4].3, ReminderReply::Execute);
    assert!(!app.shows("No record yet"), "ACKed Execute must record last_clean_unix_ms: {}", shot(&app));
    assert!(app.shows("0h 00min"), "ACKed Execute must reset since_clean_seconds to 0: {}", shot(&app));
    assert!(
        app.screen().accessibility_state("label:Static Screen Detection")?.disabled,
        "cleaning write-lock must disable monitor write controls"
    );
    let usage_after_acked: serde_json::Value = serde_json::from_str(&storage.entries()["usage_v1"]).unwrap();
    assert!(
        usage_after_acked["mpg322ur_qd_oled_x24"]["last_clean_unix_ms"].is_u64(),
        "ACKed Execute must persist last_clean_unix_ms: {usage_after_acked}"
    );
    assert_eq!(usage_after_acked["mpg322ur_qd_oled_x24"]["since_clean_seconds"], 0);

    // 3a. Pressing the native Cancel-role button ("Dismiss", triggered by Escape on macOS/Windows/Linux)
    //     calls dismiss_reminder with ZERO HID replies.
    backend.push_event(DaemonEvent::ReminderDue(make_pending(
        23,
        ReminderEvent::ForcedShortTime,
    )));
    app.wait_for("id:pending-reminder-banner")?;
    notifier.push_press(reminder_notification_id(23));
    app.wait_until("escape/dismiss button dialog opened", Duration::from_secs(3), |s| s.dialogs().len() == 6)?;
    app.answer_dialog(DialogAnswer::Press("Dismiss".to_owned()))?;
    app.wait_for_gone("id:pending-reminder-banner", Duration::from_secs(3))?;
    app.wait_until("dismiss_reminder recorded for Dismiss button", Duration::from_secs(3), |_| {
        backend.dismissals() == vec![23]
    })?;
    assert_eq!(backend.replies().len(), 5, "Dismiss button / Escape must send zero HID replies");

    // 3b. DialogAnswer::Dismiss (closing without a button) ALSO calls dismiss_reminder with ZERO HID replies.
    backend.push_event(DaemonEvent::ReminderDue(make_pending(
        27,
        ReminderEvent::ForcedLongTime,
    )));
    app.wait_for("id:pending-reminder-banner")?;
    notifier.push_press(reminder_notification_id(27));
    app.wait_until("dialog dismiss opened", Duration::from_secs(3), |s| s.dialogs().len() == 7)?;
    app.answer_dialog(DialogAnswer::Dismiss)?;
    app.wait_for_gone("id:pending-reminder-banner", Duration::from_secs(3))?;
    app.wait_until("dismiss_reminder recorded for DialogAnswer::Dismiss", Duration::from_secs(3), |_| {
        backend.dismissals() == vec![23, 27]
    })?;
    assert_eq!(backend.replies().len(), 5, "DialogAnswer::Dismiss must send zero HID replies");
    Ok(())
}

#[test]
fn reminder_cleared_on_disconnect_closes_notification_and_blocks_stale_click() -> Result<(), String> {
    let (_guard, backend, notifier) = acquire_env();
    let storage = MemoryStorage::new([("prefs_v1".to_owned(), r#"{"language":"en"}"#.to_owned())]);
    let mut app = start_with_storage(windowed_root::<MainPreview>(), storage, Clock::system());
    app.wait_for("id:panel-protect-reminders")?;

    // Case A: ReminderCleared(Disconnected) while pending closes OS notification & ignores stale click.
    backend.push_event(DaemonEvent::ReminderDue(make_pending(
        31,
        ReminderEvent::LongTime,
    )));
    app.wait_for("id:pending-reminder-banner")?;
    app.wait_until("notification shown", Duration::from_secs(3), |_| {
        notifier.shown().len() == 1
    })?;

    backend.push_event(DaemonEvent::ReminderCleared {
        id: 31,
        reason: ReminderClearReason::Disconnected,
    });
    app.wait_for_gone("id:pending-reminder-banner", Duration::from_secs(3))?;
    assert!(notifier.closed_ids().contains(&reminder_notification_id(31)));

    notifier.push_press(reminder_notification_id(31));
    app.idle(Duration::from_millis(200))?;
    assert!(app.screen().dialogs().is_empty());
    assert!(backend.replies().is_empty());

    // Case B: ReminderCleared(Disconnected) while dialog is ALREADY open auto-closes it with zero sends.
    app.answer_dialogs_myself();
    backend.push_event(DaemonEvent::ReminderDue(make_pending(
        32,
        ReminderEvent::ShortTime,
    )));
    app.wait_for("id:pending-reminder-banner")?;
    notifier.push_press(reminder_notification_id(32));
    app.wait_until("dialog opened", Duration::from_secs(3), |s| s.dialogs().len() == 1)?;
    assert!(app.pending_dialog().is_some());

    backend.push_event(DaemonEvent::ReminderCleared {
        id: 32,
        reason: ReminderClearReason::Disconnected,
    });
    app.wait_for_gone("id:pending-reminder-banner", Duration::from_secs(3))?;
    app.wait_until("dialog auto-closed", Duration::from_secs(3), |_| true)?;
    app.idle(Duration::from_millis(150))?;
    assert!(app.pending_dialog().is_none());
    assert!(backend.replies().is_empty());
    assert!(backend.dismissals().is_empty());
    Ok(())
}

#[test]
fn reminder_delivery_failure_opens_fallback_dialog_and_disables_future_polling() -> Result<(), String> {
    let (_guard, backend, notifier) = acquire_env();
    notifier.set_permissions(NotificationPermission::Granted, NotificationPermission::Granted);
    notifier.set_show_result(false);

    let seeded_prefs = r#"{"language":"en","panel_reminders":true}"#.to_owned();
    let storage = MemoryStorage::new([("prefs_v1".to_owned(), seeded_prefs)]);
    let mut app = start_with_storage(windowed_root::<MainPreview>(), storage.clone(), Clock::system());

    // Startup enables polling since permission is Granted.
    app.wait_until("startup enabled polling", Duration::from_secs(3), |_| {
        backend.enable_calls() == vec![true]
    })?;

    app.answer_dialogs_myself();
    backend.push_event(DaemonEvent::ReminderDue(make_pending(
        41,
        ReminderEvent::ShortTime,
    )));

    // 1. Delivery failure immediately disables future polling and resets prefs.panel_reminders = false.
    app.wait_for("text:/Couldn't deliver system notification/")?;
    app.wait_until("switch turned off", Duration::from_secs(3), |s| {
        s.accessibility_state("label:Panel Protect notifications")
            .ok()
            .and_then(|a| a.checked)
            == Some(nsh_core::Checked::False)
    })?;
    assert_eq!(backend.pause_calls(), 1);
    assert_eq!(backend.enable_calls(), vec![true, false]);
    let prefs_json: serde_json::Value = serde_json::from_str(&storage.entries()["prefs_v1"]).unwrap();
    assert_eq!(prefs_json["panel_reminders"], false);

    // 2. Fallback native decision dialog opened immediately and delivered user's Execute reply once.
    app.wait_until("fallback dialog opened", Duration::from_secs(3), |s| s.dialogs().len() == 1)?;
    assert_eq!(
        app.pending_dialog().and_then(|d| d.title.as_deref()),
        Some("Panel Protect recommended")
    );
    app.answer_dialog(DialogAnswer::Press("Run Panel Protect".to_owned()))?;
    app.wait_for("text:/Panel Protect request sent/")?;
    assert_eq!(
        backend.replies(),
        vec![(41, "/fake/x24-0".into(), ReminderEvent::ShortTime, ReminderReply::Execute)]
    );
    Ok(())
}

#[test]
fn external_device_updated_event_refreshes_ui_immediately() -> Result<(), String> {
    let (_guard, backend, _) = acquire_env();
    let mut panel = start(windowed_root::<TrayPanelPreview>());
    panel.wait_for("text:322UR X24")?;
    panel.wait_for("text:70")?;

    // Simulate an external CLI write changing brightness (offset 72) from 70 to 42.
    let mut updated = backend.daemon_read();
    updated.values[72] = 0x30 + 42;
    backend.push_event(DaemonEvent::DeviceUpdated(updated));

    panel.wait_for("text:42")?;
    Ok(())
}

#[test]
fn tray_shows_pending_reminder_banner_and_opens_dialog() -> Result<(), String> {
    let (_guard, backend, _) = acquire_env();
    let storage = MemoryStorage::new([("prefs_v1".to_owned(), r#"{"language":"en"}"#.to_owned())]);
    let mut panel = start_with_storage(windowed_root::<TrayPanelPreview>(), storage, Clock::system());
    panel.wait_for("text:322UR X24")?;

    backend.push_event(DaemonEvent::ReminderDue(make_pending(
        55,
        ReminderEvent::ShortTime,
    )));
    panel.wait_for("id:tray-pending-reminder-banner")?;
    panel.on_dialog(|_| DialogAnswer::Press("Cancel".to_owned()));
    panel.press("id:tray-pending-reminder-banner >> text:Review reminder")?;
    panel.wait_for("text:Panel Protect reminder canceled")?;
    panel.wait_for_gone("id:tray-pending-reminder-banner", Duration::from_secs(3))?;
    assert_eq!(
        backend.replies(),
        vec![(55, "/fake/x24-0".into(), ReminderEvent::ShortTime, ReminderReply::Cancel)]
    );
    Ok(())
}

#[test]
fn multi_monitor_reminders_stay_tracked_and_transient_error_preserves_banner() -> Result<(), String> {
    let (_guard, backend, notifier) = acquire_env();
    let storage = MemoryStorage::new([("prefs_v1".to_owned(), r#"{"language":"en"}"#.to_owned())]);
    let mut app = start_with_storage(windowed_root::<MainPreview>(), storage, Clock::system());
    app.wait_for("id:panel-protect-reminders")?;

    // Emit reminders for two distinct monitors: monitor-a and monitor-b MUST both stay active.
    backend.push_event(DaemonEvent::ReminderDue(make_pending_for(
        101,
        "/fake/monitor-a",
        Some("SN-A"),
        ReminderEvent::ShortTime,
    )));
    backend.push_event(DaemonEvent::ReminderDue(make_pending_for(
        102,
        "/fake/monitor-b",
        Some("SN-B"),
        ReminderEvent::LongTime,
    )));

    app.wait_for("id:pending-reminder-banner-101")?;
    app.wait_for("id:pending-reminder-banner-102")?;
    assert!(app.shows("Panel Protect recommended — 322UR X24 (SN-A)"), "{}", shot(&app));
    assert!(app.shows("Extended Panel Protect recommended — 322UR X24 (SN-B)"), "{}", shot(&app));
    app.wait_until("both notifications shown", Duration::from_secs(3), |_| {
        notifier.shown().len() == 2
    })?;
    assert!(notifier.shown()[0].body.contains("322UR X24 (SN-A)"));
    assert!(notifier.shown()[1].body.contains("322UR X24 (SN-B)"));

    // Pre-send transient error (Busy) on monitor B keeps banner 102 reviewable (no premature clear!).
    backend.set_reply_error_once(Some(DeviceError::Busy));
    app.on_dialog(|d| {
        assert!(d.message.as_deref().is_some_and(|m| m.contains("SN-B")));
        DialogAnswer::Press("Cancel".to_owned())
    });
    app.press("id:pending-reminder-banner-102 >> text:Review reminder")?;
    app.wait_for("text:/MSI Gaming Intelligence is using the monitor/")?;
    app.idle(Duration::from_millis(150))?;
    assert!(
        app.screen().count("id:pending-reminder-banner-102")? == 1,
        "transient error must not drop pending reminder before worker clears it"
    );
    assert!(app.screen().count("id:pending-reminder-banner-101")? == 1);

    // Retrying monitor B succeeds and clears only banner 102 while keeping monitor A (101) active.
    app.press("id:pending-reminder-banner-102 >> text:Review reminder")?;
    app.wait_for("text:Panel Protect reminder canceled")?;
    app.wait_for_gone("id:pending-reminder-banner-102", Duration::from_secs(3))?;
    assert_eq!(app.screen().count("id:pending-reminder-banner-101")?, 1);

    // Resolving monitor A afterwards sends Execute to monitor A and clears all banners.
    app.on_dialog(|d| {
        assert!(d.message.as_deref().is_some_and(|m| m.contains("SN-A")));
        DialogAnswer::Press("Run Panel Protect".to_owned())
    });
    app.press("id:pending-reminder-banner-101 >> text:Review reminder")?;
    app.wait_for("text:/Panel Protect request sent/")?;
    app.wait_for_gone("id:pending-reminder-banner", Duration::from_secs(3))?;
    assert_eq!(
        backend.replies(),
        vec![
            (102, "/fake/monitor-b".into(), ReminderEvent::LongTime, ReminderReply::Cancel),
            (101, "/fake/monitor-a".into(), ReminderEvent::ShortTime, ReminderReply::Execute),
        ]
    );
    Ok(())
}

#[test]
fn cross_session_stale_notification_id_is_ignored() -> Result<(), String> {
    let (_guard, backend, notifier) = acquire_env();
    let storage = MemoryStorage::new([("prefs_v1".to_owned(), r#"{"language":"en"}"#.to_owned())]);
    let mut app = start_with_storage(windowed_root::<MainPreview>(), storage, Clock::system());
    app.wait_for("id:panel-protect-reminders")?;

    backend.push_event(DaemonEvent::ReminderDue(make_pending(1, ReminderEvent::ShortTime)));
    app.wait_for("id:pending-reminder-banner")?;

    app.answer_dialogs_myself();
    // Stale notification from a prior launch (different session tag) and legacy unscoped format.
    notifier.push_press("panel-reminder:other-session:1");
    notifier.push_press("panel-reminder:1");
    app.idle(Duration::from_millis(200))?;
    assert!(
        app.screen().dialogs().is_empty(),
        "stale cross-session notification ID must never open a dialog"
    );
    assert!(backend.replies().is_empty());

    // Current session ID opens the dialog normally.
    notifier.push_press(reminder_notification_id(1));
    app.wait_until("current-session notification opens dialog", Duration::from_secs(3), |s| {
        s.dialogs().len() == 1
    })?;
    app.answer_dialog(DialogAnswer::Press("Dismiss".to_owned()))?;
    app.wait_for_gone("id:pending-reminder-banner", Duration::from_secs(3))?;
    assert!(backend.replies().is_empty());
    Ok(())
}

#[nsh_core::prelude::component]
fn MainPreviewWithReminderOffProbe() -> impl nsh_core::prelude::IntoElement {
    use nsh_core::prelude::*;
    moncontrol_app::store::start();
    let s = moncontrol_app::store::store();
    view()
        .flex_1()
        .child(moncontrol_app::main_window::shell())
        .child(
            nsh_base::button()
                .test_id("probe-reminders-off")
                .w(px(4.0))
                .h(px(4.0))
                .on_press(move || s.set_panel_reminders(false)),
        )
}

#[test]
fn toggle_off_while_enable_or_permission_in_flight_wins_cleanly() -> Result<(), String> {
    let (_guard, backend, notifier) = acquire_env();
    let storage = MemoryStorage::new([("prefs_v1".to_owned(), r#"{"language":"en"}"#.to_owned())]);
    let mut app = start_with_storage(
        windowed_root::<MainPreviewWithReminderOffProbe>(),
        storage.clone(),
        Clock::system(),
    );
    app.wait_for("id:panel-protect-reminders")?;

    // Case A: Toggle Off while OS permission prompt (`request_permission`) is still in flight.
    let perm_gate = Arc::new(Gate::new());
    notifier.set_request_gate(Some(Arc::clone(&perm_gate)));
    app.press("label:Panel Protect notifications")?;
    assert!(
        perm_gate.wait_until_entered(Duration::from_secs(3)),
        "request_permission should have started"
    );
    // Turn reminders off BEFORE permission resolves.
    app.press("id:probe-reminders-off")?;
    app.wait_until("off call sent", Duration::from_secs(3), |_| {
        backend.enable_calls() == vec![false]
    })?;
    perm_gate.release();
    app.idle(Duration::from_millis(200))?;
    assert_eq!(
        backend.enable_calls(),
        vec![false],
        "in-flight permission grant must NOT enable polling after user toggled Off"
    );
    assert_eq!(
        app.screen()
            .accessibility_state("label:Panel Protect notifications")?
            .checked,
        Some(nsh_core::Checked::False)
    );
    let prefs_json: serde_json::Value = serde_json::from_str(&storage.entries()["prefs_v1"]).unwrap();
    assert_eq!(prefs_json["panel_reminders"], false);

    // Case B: Toggle Off via visible switch while `set_reminders_enabled(true)` is in flight.
    let enable_gate = Arc::new(Gate::new());
    backend.set_enable_true_gate(Some(Arc::clone(&enable_gate)));
    app.press("label:Panel Protect notifications")?;
    assert!(
        enable_gate.wait_until_entered(Duration::from_secs(3)),
        "set_reminders_enabled(true) should be in flight"
    );
    // Switch now visibly shows On while enable is in flight; clicking it turns it Off immediately!
    app.wait_until("switch shows On while enable in flight", Duration::from_secs(3), |s| {
        s.accessibility_state("label:Panel Protect notifications")
            .ok()
            .and_then(|a| a.checked)
            == Some(nsh_core::Checked::True)
    })?;
    app.press("label:Panel Protect notifications")?;
    app.wait_until("switch immediately flips Off", Duration::from_secs(3), |s| {
        s.accessibility_state("label:Panel Protect notifications")
            .ok()
            .and_then(|a| a.checked)
            == Some(nsh_core::Checked::False)
    })?;
    // Now let the earlier in-flight enable(true) finish; follow-up disable(false) MUST win!
    enable_gate.release();
    // Follow-up disable(false) emits no UI change (switch is already Off), so poll backend calls directly.
    let deadline = std::time::Instant::now() + Duration::from_secs(3);
    loop {
        app.idle(Duration::from_millis(50))?;
        let calls = backend.enable_calls();
        if calls.contains(&true) && calls.last() == Some(&false) {
            break;
        }
        if std::time::Instant::now() >= deadline {
            return Err(format!("expected follow-up disable(false) after enable(true); got {calls:?}"));
        }
    }
    let prefs_json: serde_json::Value = serde_json::from_str(&storage.entries()["prefs_v1"]).unwrap();
    assert_eq!(prefs_json["panel_reminders"], false);
    Ok(())
}

#[test]
fn non_ipc_owner_and_busy_backend_refuse_reminder_polling() -> Result<(), String> {
    let (_guard, backend, notifier) = acquire_env();
    notifier.set_permissions(NotificationPermission::Granted, NotificationPermission::Granted);

    // Case A: Startup with persisted panel_reminders=true on non-IPC-owner resets to false and never polls.
    backend.set_ipc_owner(false);
    let storage = MemoryStorage::new([(
        "prefs_v1".to_owned(),
        r#"{"language":"en","panel_reminders":true}"#.to_owned(),
    )]);
    let mut app = start_with_storage(windowed_root::<MainPreview>(), storage.clone(), Clock::system());
    app.wait_for("id:panel-protect-reminders")?;
    app.wait_until("startup resets non-owner panel_reminders", Duration::from_secs(3), |s| {
        s.accessibility_state("label:Panel Protect notifications")
            .ok()
            .and_then(|a| a.checked)
            == Some(nsh_core::Checked::False)
    })?;
    assert!(backend.enable_calls().is_empty());

    // Case B: User clicking On on non-IPC-owner shows primary-instance toast and never enables polling.
    app.press("label:Panel Protect notifications")?;
    app.wait_for("text:/only the primary instance can enable Panel Protect notifications/")?;
    assert!(backend.enable_calls().is_empty());
    assert_eq!(
        app.screen()
            .accessibility_state("label:Panel Protect notifications")?
            .checked,
        Some(nsh_core::Checked::False)
    );

    // Case C: Even if is_ipc_owner is true, backend Busy error rolls back toggle to false.
    backend.set_ipc_owner(true);
    backend.set_enable_error(Some(DeviceError::Busy));
    app.press("label:Panel Protect notifications")?;
    app.wait_for("text:/MSI Gaming Intelligence is using the monitor/")?;
    app.wait_until("toggle rolled back to false on Busy", Duration::from_secs(3), |s| {
        s.accessibility_state("label:Panel Protect notifications")
            .ok()
            .and_then(|a| a.checked)
            == Some(nsh_core::Checked::False)
    })?;
    assert!(backend.enable_calls().is_empty());
    let prefs_json: serde_json::Value = serde_json::from_str(&storage.entries()["prefs_v1"]).unwrap();
    assert_eq!(prefs_json["panel_reminders"], false);
    Ok(())
}

#[test]
fn pinned_monitor_ignores_other_device_updates_and_reprompts_on_changed_effects() -> Result<(), String> {
    let (_guard, backend, _) = acquire_env();

    // Seed an imported RTS profile with brightness = 90 so switching to RTS has side effects.
    let seeded_profiles = serde_json::json!([
        {
            "profile": {
                "model": "mpg322ur_qd_oled_x24",
                "mode": "rts",
                "data": {
                    "cmds": { "Image.Brightness": [90, true, true] },
                    "nums": {}
                }
            },
            "source": "imported"
        }
    ])
    .to_string();
    let storage = MemoryStorage::new([
        ("prefs_v1".to_owned(), r#"{"language":"en"}"#.to_owned()),
        ("mode_profiles_v1".to_owned(), seeded_profiles),
    ]);
    let mut app = start_with_storage(windowed_root::<MainPreview>(), storage, Clock::system());
    app.press("label:Monitor settings")?;
    app.wait_for("text:70")?;

    // 1. DeviceUpdated for a DIFFERENT monitor path MUST NOT overwrite the displayed monitor!
    let mut other_monitor = backend.daemon_read();
    other_monitor.path = "/fake/x24-other".into();
    other_monitor.serial = Some("SN999".into());
    other_monitor.values[72] = 0x30 + 12;
    backend.push_event(DaemonEvent::DeviceUpdated(other_monitor));
    app.idle(Duration::from_millis(200))?;
    assert!(app.shows("70"), "other monitor's DeviceUpdated must not hijack UI: {}", shot(&app));
    assert!(!app.shows("12"), "{}", shot(&app));

    // 2. Start mode switch to RTS (side effects include Brightness: 70 → 90).
    app.press("label:Modes & import")?;
    app.wait_for("id:rts >> text:Switch")?;
    app.answer_dialogs_myself();
    app.press("id:rts >> text:Switch")?;
    app.wait_until("first mode switch confirmation opened", Duration::from_secs(3), |s| {
        s.dialogs().len() == 1
    })?;
    assert!(
        app.pending_dialog()
            .and_then(|d| d.message.as_deref())
            .is_some_and(|m| m.contains("70 → 90")),
        "expected Brightness: 70 → 90 in first prompt, got {:?}",
        app.pending_dialog().and_then(|d| d.message.as_deref())
    );

    // 3. While the confirmation dialog is open, simulate a concurrent CLI write on the SAME monitor
    //    changing brightness from 70 to 42 and pushing DeviceUpdated.
    backend.set_raw_value_byte(72, 0x30 + 42);
    let concurrent_read = backend.daemon_read();
    backend.push_event(DaemonEvent::DeviceUpdated(concurrent_read));
    app.idle(Duration::from_millis(150))?;

    // 4. Approving the stale first prompt MUST NOT apply unreviewed effects; it MUST re-prompt
    //    with the updated side effect (Brightness: 42 → 90)!
    let writes_before = backend.write_count();
    app.answer_dialog(DialogAnswer::Press("Apply".to_owned()))?;
    app.wait_until("second re-prompt dialog opened with updated side effects", Duration::from_secs(3), |s| {
        s.dialogs().len() == 2
    })?;
    assert_eq!(
        backend.write_count(),
        writes_before,
        "stale confirmation must NOT write before user reviews updated effects"
    );
    assert!(
        app.pending_dialog()
            .and_then(|d| d.message.as_deref())
            .is_some_and(|m| m.contains("42 → 90")),
        "expected updated Brightness: 42 → 90 in re-prompt, got {:?}",
        app.pending_dialog().and_then(|d| d.message.as_deref())
    );

    // 5. Approving the refreshed prompt applies once, targeting the pinned (path, serial).
    app.answer_dialog(DialogAnswer::Press("Apply".to_owned()))?;
    app.wait_for("id:rts >> text:Current")?;
    assert_eq!(backend.write_count(), writes_before + 1);
    let expected_target = Some(DeviceTarget {
        path: "/fake/x24-0".into(),
        serial: Some("SN001".into()),
    });
    assert!(
        !backend.write_targets().is_empty()
            && backend.write_targets().iter().all(|t| t == &expected_target),
        "all writes must carry the pinned displayed monitor target: {:?}",
        backend.write_targets()
    );
    Ok(())
}

#[test]
fn app_window_model_v2_lifecycle() -> Result<(), String> {
    let (_guard, _backend) = acquire_backend();

    // 1. First launch (empty storage) opens the main window automatically and persists prefs.
    let storage = MemoryStorage::new(std::iter::empty::<(String, String)>());
    let mut app = start_with_storage(Root::of::<App>(), storage.clone(), Clock::system());
    app.wait_for("text:322UR X24")?;
    assert_eq!(app.window_ids()?, vec!["main".to_owned()]);
    assert!(storage.entries().contains_key("prefs_v1"));

    // 2. Closing the main window closes it without quitting the tray app (`QuitMode::Explicit`).
    app.press_window_close("main")?;
    assert!(app.window_ids()?.is_empty());
    assert!(!app.quit(), "closing the main window must keep the tray app running");

    // 3. Reopen opens the main window again.
    app.reopen()?;
    app.wait_for("text:322UR X24")?;
    assert_eq!(app.window_ids()?, vec!["main".to_owned()]);
    drop(app);

    // 4. Subsequent launch (existing prefs) starts tray-only on Windows too, and reopen shows main
    //    without quitting when closed.
    let mut config = EngineConfig {
        viewport: Size::new(px(1100.0), px(900.0)),
        storage: Some(storage),
        clock: Clock::system(),
        ..EngineConfig::new(Root::of::<App>())
    };
    config.environment.os = Os::Windows;
    let mut app2 = Headless::start(config).unwrap();
    app2.first_render().unwrap();
    assert!(app2.window_ids()?.is_empty(), "subsequent launch must start tray-only");
    app2.reopen()?;
    app2.wait_for("text:322UR X24")?;
    assert_eq!(app2.window_ids()?, vec!["main".to_owned()]);
    app2.press_window_close("main")?;
    assert!(app2.window_ids()?.is_empty());
    assert!(!app2.quit(), "Windows tray app must not quit when main window closes");
    Ok(())
}
