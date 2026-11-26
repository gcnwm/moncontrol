//! The app's flows on the real engine, headless, against a fake device built from a captured
//! MPG322UR X24 state. Writes go through the protocol planner exactly as on the device.

use moncontrol_app::device::{set_backend, DeviceBackend, DeviceError, DeviceRead, WriteOutcome};
use moncontrol_app::{MainPreview, TrayPanelPreview};
use moncontrol_protocol::model::ModelId;
use moncontrol_protocol::plan::Context;
use moncontrol_protocol::profiles::{import_profile_backup, ModeProfile};
use nsh_core::{element::Root, platform::Os, prelude::px, time::Clock, Size};
use nsh_engine::EngineConfig;
use nsh_testing::{DialogAnswer, Headless, MemoryStorage};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, SystemTime};

fn research() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../research")
}

fn report(name: &str) -> Vec<u8> {
    let text = std::fs::read_to_string(research().join(name)).unwrap();
    let rx = text.lines().rfind(|l| l.starts_with("RX=")).expect("RX line");
    let bytes: Vec<u8> = rx[3..].split('-').map(|h| u8::from_str_radix(h, 16).unwrap()).collect();
    assert_eq!(bytes.len(), 257);
    bytes[1..].to_vec()
}

/// A monitor in memory: writes are planned by the protocol crate and their expected values
/// become the new state.
struct FakeBackend {
    state: Mutex<(Vec<u8>, Vec<u8>)>,
    writes: AtomicUsize,
    written_offsets: Mutex<Vec<Vec<usize>>>,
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
        }
    }
    fn reset(&self) {
        let values = report("x24-presence-all-restored-values.txt");
        let status = report("x24-presence-all-restored-status.txt");
        *self.state.lock().unwrap() = (values, status);
        self.written_offsets.lock().unwrap().clear();
    }
    fn write_count(&self) -> usize {
        self.writes.load(Ordering::SeqCst)
    }
    fn written_offsets(&self) -> Vec<Vec<usize>> {
        self.written_offsets.lock().unwrap().clone()
    }
    fn snapshot(&self) -> DeviceRead {
        let (v, s) = self.state.lock().unwrap().clone();
        DeviceRead { model: MODEL, values: v, status: s, hdr: false, product: Some("Fake".into()) }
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
    fn set(&self, id: &str, value: i32, confirm: bool) -> Result<WriteOutcome, DeviceError> {
        let (v, s) = self.state.lock().unwrap().clone();
        let plan = MODEL.plan_set(&v, &s, SDR, id, value, confirm)?;
        Ok(self.apply(plan))
    }
    fn switch_mode(&self, target: &ModeProfile, confirm: bool) -> Result<WriteOutcome, DeviceError> {
        let (v, s) = self.state.lock().unwrap().clone();
        let plan = MODEL.plan_switch_mode(&v, &s, SDR, target, confirm)?;
        Ok(self.apply(plan))
    }
    fn panel_protect(&self) -> Result<(), DeviceError> {
        self.writes.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }
}

fn ensure_backend() -> &'static Arc<FakeBackend> {
    static INIT: OnceLock<Arc<FakeBackend>> = OnceLock::new();
    INIT.get_or_init(|| {
        let backend = Arc::new(FakeBackend::new());
        set_backend(backend.clone());
        backend
    })
}

fn acquire_backend() -> (MutexGuard<'static, ()>, &'static Arc<FakeBackend>) {
    static TEST_LOCK: Mutex<()> = Mutex::new(());
    let guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let backend = ensure_backend();
    backend.reset();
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
    let mut panel = start(Root::of::<TrayPanelPreview>());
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
    let mut app = start(Root::of::<MainPreview>());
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
    let mut app = start_with_storage(Root::of::<MainPreview>(), storage.clone(), clock.clone());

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
    let mut app2 = start_with_storage(Root::of::<MainPreview>(), storage.clone(), Clock::manual(SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_001_000)));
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
        Root::of::<MainPreview>(),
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
    let mut app2 = start_with_storage(Root::of::<MainPreview>(), storage2.clone(), Clock::system());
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
    let mut app = start_with_storage(Root::of::<MainPreview>(), storage.clone(), Clock::system());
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
        Root::of::<MainPreview>(),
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
    let mut app = start_with_storage(Root::of::<MainPreview>(), storage.clone(), Clock::system());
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
        Root::of::<MainPreview>(),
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
        Root::of::<MainPreviewWithMultiIconProbe>(),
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
        Root::of::<MainPreview>(),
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
