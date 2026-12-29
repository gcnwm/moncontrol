//! Crosshair position flows on the real headless engine, with only a planner-backed fake.
use moncontrol_app::device::{DeviceBackend, DeviceError, DeviceRead, DeviceTarget, WriteOutcome, set_backend};
use moncontrol_daemon::{DaemonDeviceRead, DaemonEvent};
use moncontrol_protocol::model::ModelId;
use moncontrol_protocol::plan::{Context, Reviewed};
use moncontrol_protocol::profiles::ModeProfile;
use moncontrol_protocol::reminder::{ReminderEvent, ReminderReply};
use nsh_core::prelude::*;
use nsh_core::{Point, Size, platform::Os, prelude::px};
use nsh_engine::EngineConfig;
use nsh_testing::{DragOptions, Headless, MemoryStorage, windowed_root};
use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::Duration;

const MODEL: ModelId = moncontrol_protocol::model::MODELS[0].id;
const PAD: &str = "id:crosshair-preview";
const X: &str = "id:crosshair-coord-x";
const Y: &str = "id:crosshair-coord-y";
const WAIT: Duration = Duration::from_secs(4);

#[component]
fn PickerPreview() -> impl IntoElement {
    moncontrol_app::store::start();
    // A read-only test command: refresh without blurring an open coordinate editor.
    on_key_with("mod+r", KeyOptions { when: nsh_core::keymap::When::Always, ..Default::default() }, |_| {
        moncontrol_app::store::store().refresh();
    });
    moncontrol_app::main_window::shell()
}

fn report(snapshot: &str, kind: &str) -> Vec<u8> {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../research/snapshots");
    let file = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .find(|p| {
            let name = p.file_name().unwrap().to_string_lossy();
            name.contains(snapshot) && name.contains(kind)
        })
        .unwrap_or_else(|| panic!("missing {snapshot} {kind} in {dir:?}"));
    let text = std::fs::read_to_string(file).unwrap();
    let rx = text.lines().rfind(|l| l.starts_with("RX=")).unwrap();
    let bytes = rx[3..].split('-').map(|h| u8::from_str_radix(h, 16).unwrap()).collect::<Vec<_>>();
    assert_eq!(bytes.len(), 257);
    bytes[1..].to_vec()
}

#[derive(Default)]
struct Gate {
    state: Mutex<(bool, bool)>,
    cv: Condvar,
}
impl Gate {
    fn block(&self) {
        let mut state = self.state.lock().unwrap();
        state.0 = true;
        self.cv.notify_all();
        while !state.1 {
            state = self.cv.wait(state).unwrap();
        }
    }
    fn entered(&self) -> bool {
        self.state.lock().unwrap().0
    }
    fn release(&self) {
        self.state.lock().unwrap().1 = true;
        self.cv.notify_all();
    }
}
impl Drop for Gate {
    fn drop(&mut self) {
        self.release();
    }
}

#[derive(Clone, Debug)]
struct Write {
    id: String,
    value: i32,
    offsets: Vec<usize>,
}

struct Fake {
    read: Mutex<DeviceRead>,
    writes: Mutex<Vec<Write>>,
    attempts: Mutex<Vec<String>>,
    fail: Mutex<Option<&'static str>>,
    gate: Mutex<Option<Arc<Gate>>>,
    gates: Mutex<Vec<Arc<Gate>>>,
    events: Mutex<(Vec<DaemonEvent>, bool)>,
    cv: Condvar,
}
impl Fake {
    fn new(hdr: bool) -> Self {
        let snapshot = if hdr { "x24-hdr-on" } else { "x24-presence-all-restored" };
        let this = Self {
            read: Mutex::new(DeviceRead {
                path: "fake:crosshair".into(),
                serial: Some("one".into()),
                model: MODEL,
                values: report(snapshot, "values"),
                status: report(snapshot, "status"),
                hdr: Some(hdr),
                product: None,
            }),
            writes: Mutex::new(Vec::new()),
            attempts: Mutex::new(Vec::new()),
            fail: Mutex::new(None),
            gate: Mutex::new(None),
            gates: Mutex::new(Vec::new()),
            events: Mutex::new((Vec::new(), false)),
            cv: Condvar::new(),
        };
        for (id, value) in [("crosshair", 1), ("crosshair_x", 1920), ("crosshair_y", 1080)] {
            this.set_fixture(id, value);
        }
        this
    }
    fn set_fixture(&self, id: &str, value: i32) {
        let mut read = self.read.lock().unwrap();
        let plan = MODEL
            .plan_set_with(
                &read.values,
                &read.status,
                Context { hdr_active: read.hdr },
                id,
                value,
                moncontrol_protocol::plan::Confirmation::None,
            )
            .unwrap();
        read.values = plan.expected_values().to_vec();
    }
    fn position(&self) -> [i32; 2] {
        let r = self.read.lock().unwrap();
        let snap = MODEL.snapshot(&r.values, &r.status).unwrap();
        ["crosshair_x", "crosshair_y"].map(|id| snap.settings.iter().find(|s| s.id == id).unwrap().value)
    }
    fn update(&self) {
        let r = self.read.lock().unwrap().clone();
        let read = DaemonDeviceRead {
            path: r.path,
            serial: r.serial,
            model: r.model,
            values: r.values,
            status: r.status,
            hdr: r.hdr,
            product: r.product,
        };
        self.events.lock().unwrap().0.push(DaemonEvent::DeviceUpdated(read));
        self.cv.notify_all();
    }
    fn count(&self) -> usize {
        self.writes.lock().unwrap().len()
    }
    fn pause_next(&self) -> Arc<Gate> {
        let gate = Arc::new(Gate::default());
        self.gates.lock().unwrap().push(gate.clone());
        *self.gate.lock().unwrap() = Some(gate.clone());
        gate
    }
}
impl DeviceBackend for Fake {
    fn probe_candidates(&self) -> Result<Vec<moncontrol_daemon::ProbeCandidate>, DeviceError> {
        Ok(Vec::new())
    }
    fn probe(&self, _: &str, _: &[u16], _: bool) -> Result<moncontrol_daemon::ProbeBatch, DeviceError> {
        Err(DeviceError::Unsupported)
    }
    fn read(&self) -> Result<DeviceRead, DeviceError> {
        Ok(self.read.lock().unwrap().clone())
    }
    fn set(
        &self,
        target: Option<&DeviceTarget>,
        id: &str,
        value: i32,
        _reviewed: Option<&Reviewed>,
    ) -> Result<WriteOutcome, DeviceError> {
        self.attempts.lock().unwrap().push(id.to_string());
        let gate = self.gate.lock().unwrap().take();
        if let Some(gate) = gate {
            gate.block();
        }
        let mut r = self.read.lock().unwrap();
        assert_eq!(target, Some(&r.target()), "the displayed monitor is pinned");
        if *self.fail.lock().unwrap() == Some(id) {
            self.fail.lock().unwrap().take();
            return Err(DeviceError::Unsupported);
        }
        let plan = MODEL.plan_set_with(
            &r.values,
            &r.status,
            Context { hdr_active: r.hdr },
            id,
            value,
            moncontrol_protocol::plan::Confirmation::None,
        )?;
        let offsets = plan.wire_changes.iter().map(|c| c.offset).collect();
        r.values = plan.expected_values().to_vec();
        assert!(MODEL.verify(&plan, &r.values).is_empty());
        self.writes.lock().unwrap().push(Write { id: id.into(), value, offsets });
        Ok(WriteOutcome::Applied(r.clone()))
    }
    fn switch_mode(
        &self,
        _: Option<&DeviceTarget>,
        _: &ModeProfile,
        _: Option<&Reviewed>,
    ) -> Result<WriteOutcome, DeviceError> {
        Err(DeviceError::Unsupported)
    }
    fn panel_protect(&self, _: Option<&DeviceTarget>) -> Result<(), DeviceError> {
        Err(DeviceError::Unsupported)
    }
    fn backs_up_profiles(&self) -> bool {
        false
    }
    fn set_reminders_enabled(&self, _: bool) -> Result<(), DeviceError> {
        Ok(())
    }
    fn reply_reminder(&self, _: u64, _: &str, _: ReminderEvent, _: ReminderReply) -> Result<bool, DeviceError> {
        Ok(false)
    }
    fn dismiss_reminder(&self, _: u64) -> Result<(), DeviceError> {
        Ok(())
    }
    fn next_event(&self) -> Option<DaemonEvent> {
        let mut events = self.events.lock().unwrap();
        while events.0.is_empty() && !events.1 {
            events = self.cv.wait(events).unwrap();
        }
        if events.0.is_empty() { None } else { Some(events.0.remove(0)) }
    }
    fn shutdown(&self) {
        self.events.lock().unwrap().1 = true;
        self.cv.notify_all();
        for gate in self.gates.lock().unwrap().iter() {
            gate.release();
        }
        if let Some(gate) = self.gate.lock().unwrap().take() {
            gate.release();
        }
    }
}

struct Session {
    // Drop the engine before releasing the shared backend lock.
    app: Headless,
    fake: Arc<Fake>,
    _lock: MutexGuard<'static, ()>,
}
impl Drop for Session {
    fn drop(&mut self) {
        self.fake.shutdown();
    }
}
fn start(lang: &str, hdr: bool, reduced: bool) -> Result<Session, String> {
    static LOCK: Mutex<()> = Mutex::new(());
    let lock = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let fake = Arc::new(Fake::new(hdr));
    set_backend(fake.clone());
    let storage = MemoryStorage::new([("prefs_v1".into(), format!(r#"{{"language":"{lang}"}}"#))]);
    let mut config = EngineConfig::new(windowed_root::<PickerPreview>());
    config.storage = Some(storage);
    config.viewport = Size { width: px(960.0), height: px(680.0) };
    config.environment.os = Os::MacOs;
    config.environment.reduce_motion = reduced;
    let mut app = Headless::start(config).map_err(|e| e.to_string())?;
    app.wait_for("id:nav-ai")?;
    app.press("id:nav-ai")?;
    app.wait_for(PAD)?;
    app.idle(Duration::from_millis(400))?;
    Ok(Session { app, fake, _lock: lock })
}
fn drag(app: &mut Headless, dx: f32, dy: f32) -> Result<(), String> {
    let size = app.screen().layout(PAD)?.unwrap().bounds.size;
    app.drag_and_hold(
        PAD,
        Point { x: px(dx * size.width.0 / 280.0), y: px(dy * size.height.0 / 157.5) },
        DragOptions::default(),
    )
}
fn focus_pad(app: &mut Headless) -> Result<(), String> {
    drag(app, 0.0, 0.0)?;
    app.drop_held()
}
fn value(app: &Headless) -> String {
    format!("{:?}", app.screen().accessibility(Some(PAD)).unwrap())
}
fn enter(app: &mut Headless, axis: &str, text: &str) -> Result<(), String> {
    app.press(&format!("{axis} >> role:button"))?;
    app.wait_for(&format!("{axis} >> role:textbox"))?;
    app.clear(&format!("{axis} >> role:textbox"))?;
    app.type_text(&format!("{axis} >> role:textbox"), text)
}
fn settled(app: &mut Headless, fake: &Fake, point: [i32; 2]) -> Result<(), String> {
    app.wait_until("verified position", WAIT, |_| fake.position() == point)?;
    app.idle(Duration::from_millis(250))?;
    Ok(())
}

#[test]
fn replaces_sliders_with_a_screen_and_localized_adjustable() -> Result<(), String> {
    for lang in ["en", "zh"] {
        let mut s = start(lang, false, false)?;
        let (app, fake) = (&mut s.app, &s.fake);
        app.wait_for("id:crosshair-position")?;
        assert!(!app.screen().matches("id:crosshair_x >> role:adjustable")?);
        assert!(!app.screen().matches("id:crosshair_y >> role:adjustable")?);
        let a11y = value(app);
        assert!(a11y.contains("Adjustable"), "{a11y}");
        assert!(a11y.contains(if lang == "en" { "Crosshair position preview" } else { "准星位置预览" }), "{a11y}");
        assert!(a11y.contains(if lang == "en" { "X 1920, Y 1080" } else { "X 1920，Y 1080" }), "{a11y}");
        let layout = app.screen().layout(PAD)?.unwrap();
        assert!((layout.bounds.size.width.0 / layout.bounds.size.height.0 - 16.0 / 9.0).abs() < 0.01);
        assert_eq!(fake.count(), 0);
        fake.shutdown();
    }
    Ok(())
}

#[test]
fn drag_is_local_until_release_then_plans_and_verifies_both_axes() -> Result<(), String> {
    let mut s = start("en", false, false)?;
    drag(&mut s.app, 70.0, 39.375)?;
    assert_eq!(s.fake.count(), 0, "holding a drag must never send");
    assert!(s.fake.attempts.lock().unwrap().is_empty(), "not even a planner/apply call during a drag");
    assert!(value(&s.app).contains("X 2880, Y 1620"), "{}", value(&s.app));
    s.app.wait_for("id:crosshair-coord-x >> text:2880")?;
    s.app.wait_for("id:crosshair-coord-y >> text:1620")?;
    s.app.drop_held()?;
    settled(&mut s.app, &s.fake, [2880, 1620])?;
    let writes = s.fake.writes.lock().unwrap();
    assert_eq!(
        writes.iter().map(|w| (w.id.as_str(), w.value)).collect::<Vec<_>>(),
        [("crosshair_x", 2880), ("crosshair_y", 1620)]
    );
    assert!(writes.iter().all(|w| !w.offsets.is_empty()), "each real protocol plan changed bytes and passed verify");
    Ok(())
}

#[test]
fn edges_clamp_and_escape_discards_the_entire_drag() -> Result<(), String> {
    let mut s = start("en", false, false)?;
    drag(&mut s.app, -180.0, 130.0)?;
    assert!(value(&s.app).contains("X 0, Y 2160"), "{}", value(&s.app));
    s.app.press_key("escape")?;
    s.app.drop_held()?;
    s.app.idle(Duration::from_millis(250))?;
    assert_eq!(s.fake.count(), 0);
    assert!(value(&s.app).contains("X 1920, Y 1080"));
    drag(&mut s.app, 180.0, -130.0)?;
    s.app.drop_held()?;
    settled(&mut s.app, &s.fake, [3840, 0])
}

#[test]
fn responder_termination_discards_a_drag_without_writing() -> Result<(), String> {
    let mut s = start("en", false, false)?;
    drag(&mut s.app, 70.0, 39.375)?;
    let pad = s.app.screen().press_target(PAD)?.unwrap();
    s.app.engine().control().dispatch_event(
        nsh_core::ROOT_ID,
        nsh_core::EventKind::Touch,
        nsh_core::EventPayload::Touch(Box::new(nsh_core::TouchEvent {
            phase: nsh_core::TouchPhase::Cancel,
            timestamp: 1000.0,
            points: vec![nsh_core::TouchPoint {
                id: 0,
                target: pad,
                path: vec![pad],
                page: Point::default(),
                location: Point::default(),
                changed: true,
                pointer_type: nsh_core::PointerType::Mouse,
                pressure: 0.0,
                tilt_x: 0.0,
                tilt_y: 0.0,
                coalesced: Vec::new(),
                eraser: false,
                barrel: false,
            }],
            activated: None,
            modifiers: Default::default(),
        })),
    );
    s.app.idle(Duration::from_millis(100))?;
    s.app.drop_held()?;
    assert_eq!(s.fake.count(), 0);
    assert!(value(&s.app).contains("X 1920, Y 1080"));
    Ok(())
}

#[test]
fn assistive_adjustments_use_the_same_one_pixel_commit_path() -> Result<(), String> {
    let mut s = start("en", false, false)?;
    let pad = s.app.screen().press_target(PAD)?.unwrap();
    for (action, point) in [("increment", [1921, 1080]), ("decrement", [1920, 1080])] {
        s.app.engine().control().dispatch_event(
            pad,
            nsh_core::EventKind::AccessibilityAction,
            nsh_core::EventPayload::Map(vec![("actionName", nsh_core::PayloadValue::Str(action.into()))]),
        );
        settled(&mut s.app, &s.fake, point)?;
    }
    assert_eq!(s.fake.count(), 2);
    Ok(())
}

#[test]
fn keyboard_fine_coarse_and_bounds_only_write_changed_axes() -> Result<(), String> {
    let mut s = start("en", false, false)?;
    focus_pad(&mut s.app)?;
    for (key, point, expected_write) in [
        ("right", [1921, 1080], ("crosshair_x", 1921)),
        ("left", [1920, 1080], ("crosshair_x", 1920)),
        ("up", [1920, 1079], ("crosshair_y", 1079)),
        ("down", [1920, 1080], ("crosshair_y", 1080)),
        ("shift+right", [2020, 1080], ("crosshair_x", 2020)),
        ("shift+left", [1920, 1080], ("crosshair_x", 1920)),
        ("shift+up", [1920, 980], ("crosshair_y", 980)),
        ("shift+down", [1920, 1080], ("crosshair_y", 1080)),
        ("pageup", [1920, 980], ("crosshair_y", 980)),
        ("pagedown", [1920, 1080], ("crosshair_y", 1080)),
    ] {
        let before = s.fake.count();
        s.app.press_key(key)?;
        settled(&mut s.app, &s.fake, point)?;
        let writes = s.fake.writes.lock().unwrap();
        assert_eq!(
            writes[before..].iter().map(|w| (w.id.as_str(), w.value)).collect::<Vec<_>>(),
            [expected_write],
            "{key} must write only the changed axis",
        );
    }
    drag(&mut s.app, 180.0, -130.0)?;
    s.app.drop_held()?;
    settled(&mut s.app, &s.fake, [3840, 0])?;
    let before = s.fake.count();
    let attempts_before = s.fake.attempts.lock().unwrap().len();
    s.app.press_keys(&["right", "shift+right", "up", "shift+up", "pageup"])?;
    s.app.idle(Duration::from_millis(250))?;
    assert_eq!(s.fake.attempts.lock().unwrap().len(), attempts_before, "nudging past an edge must not attempt a write");
    assert_eq!(s.fake.count(), before, "nudging past an edge writes nothing");
    assert_eq!(s.fake.position(), [3840, 0]);
    assert!(!s.app.screen().matches("id:crosshair-position >> role:alert")?);
    Ok(())
}

#[test]
fn rapid_nudges_coalesce_while_a_write_is_in_flight() -> Result<(), String> {
    let mut s = start("en", false, false)?;
    focus_pad(&mut s.app)?;
    let gate = s.fake.pause_next();
    s.app.press_key("right")?;
    s.app.wait_until("write entered", WAIT, |_| gate.entered())?;
    s.app.press_keys(&["right", "right", "right", "right"])?;
    assert!(value(&s.app).contains("X 1925, Y 1080"), "{}", value(&s.app));
    gate.release();
    settled(&mut s.app, &s.fake, [1925, 1080])?;
    assert_eq!(s.fake.count(), 2, "first and newest requests only");
    Ok(())
}

#[test]
fn later_x_edit_preserves_a_diagonal_drags_pending_y() -> Result<(), String> {
    let mut s = start("en", false, false)?;
    let gate = s.fake.pause_next();
    drag(&mut s.app, 70.0, 39.375)?;
    s.app.drop_held()?;
    s.app.wait_until("first axis entered", WAIT, |_| gate.entered())?;
    s.app.press_key("right")?;
    gate.release();
    settled(&mut s.app, &s.fake, [2881, 1620])?;
    assert!(s.fake.writes.lock().unwrap().iter().any(|w| w.id == "crosshair_y" && w.value == 1620));
    Ok(())
}

#[test]
fn coordinate_entries_clamp_and_escape_cancels() -> Result<(), String> {
    let mut s = start("en", false, false)?;
    enter(&mut s.app, X, "4000")?;
    s.app.press_key("enter")?;
    settled(&mut s.app, &s.fake, [3840, 1080])?;
    enter(&mut s.app, Y, "0")?;
    s.app.press_key("enter")?;
    settled(&mut s.app, &s.fake, [3840, 0])?;
    let before = s.fake.count();
    enter(&mut s.app, X, "1234")?;
    s.app.press_key("escape")?;
    s.app.idle(Duration::from_millis(250))?;
    assert_eq!(s.fake.count(), before);
    assert_eq!(s.fake.position(), [3840, 0]);
    let attempts_before = s.fake.attempts.lock().unwrap().len();
    enter(&mut s.app, X, "4000")?;
    s.app.press_key("enter")?;
    s.app.idle(Duration::from_millis(250))?;
    assert_eq!(
        s.fake.attempts.lock().unwrap().len(),
        attempts_before,
        "an entry clamped to the current coordinate must not attempt a write"
    );
    assert_eq!(s.fake.count(), before, "an entry clamped to the current coordinate writes nothing");
    enter(&mut s.app, Y, "1234")?;
    s.app.press_key("tab")?;
    settled(&mut s.app, &s.fake, [3840, 1234])?;
    Ok(())
}

#[test]
fn first_and_second_axis_failures_return_to_last_verified_values_and_alert() -> Result<(), String> {
    for axis in ["crosshair_x", "crosshair_y"] {
        let mut s = start("en", false, false)?;
        *s.fake.fail.lock().unwrap() = Some(axis);
        drag(&mut s.app, 70.0, 39.375)?;
        s.app.drop_held()?;
        s.app.wait_for("id:crosshair-position >> role:alert")?;
        s.app.idle(Duration::from_millis(250))?;
        let expected = if axis == "crosshair_x" { [1920, 1080] } else { [2880, 1080] };
        assert_eq!(s.fake.position(), expected);
        assert!(value(&s.app).contains(&format!("X {}, Y {}", expected[0], expected[1])), "{}", value(&s.app));
        assert_eq!(
            s.fake.count(),
            usize::from(axis == "crosshair_y"),
            "stop at the first failed axis, never roll back with extra writes"
        );
    }
    Ok(())
}

#[test]
fn monitor_change_mid_drag_or_coordinate_edit_drops_the_write() -> Result<(), String> {
    for typed in [false, true] {
        let mut s = start("en", false, false)?;
        if typed {
            enter(&mut s.app, X, "1234")?;
        } else {
            drag(&mut s.app, 70.0, 39.375)?;
        }
        s.fake.read.lock().unwrap().serial = Some("two".into());
        s.fake.update();
        s.app.press_key("mod+r")?;
        s.app.idle(Duration::from_millis(400))?;
        if typed {
            s.app.press_key("enter")?;
        } else {
            s.app.drop_held()?;
        }
        s.app.wait_for(&format!(
            "text:{}",
            moncontrol_app::i18n::text(moncontrol_app::i18n::Key::WriteTargetChanged, moncontrol_app::i18n::Lang::En)
        ))?;
        assert_eq!(s.fake.count(), 0, "an opening-time aim never follows another monitor");
    }
    Ok(())
}

#[test]
fn hdr_and_reduced_motion_keep_position_writable() -> Result<(), String> {
    let mut s = start("en", true, true)?;
    drag(&mut s.app, 70.0, 39.375)?;
    assert_eq!(s.fake.count(), 0);
    s.app.drop_held()?;
    settled(&mut s.app, &s.fake, [2880, 1620])?;
    s.app.press_key("down")?;
    settled(&mut s.app, &s.fake, [2880, 1621])
}

#[test]
fn disabled_picker_blocks_drag_keyboard_and_precision_entry() -> Result<(), String> {
    let mut s = start("en", false, false)?;
    s.app.press("id:nav-gallery")?;
    let pad = "id:gallery-position-disabled >> id:crosshair-preview";
    let x = "id:gallery-position-disabled >> id:crosshair-coord-x";
    s.app.wait_for(pad)?;
    let before = s.app.screen().accessibility(Some(pad))?.unwrap();
    assert!(before.disabled, "{before:?}");
    assert!(s.app.press(&format!("{x} >> role:button")).is_err());
    if s.app.drag_and_hold(pad, Point { x: px(70.0), y: px(40.0) }, DragOptions::default()).is_ok() {
        s.app.drop_held()?;
    }
    s.app.press_key("right")?;
    assert_eq!(s.app.screen().accessibility(Some(pad))?.unwrap().value, before.value);
    assert_eq!(s.fake.count(), 0);
    Ok(())
}
