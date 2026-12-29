//! MPG 271QR QD-OLED X50 (GI model 135): read-only support. The parser is checked against the field
//! table extracted from GI 0.1.4.9's `MPG271QR_QD_OLED_X50.SyncDataToProfile` IL (2026-12-12,
//! `research/tools/ilx.py` + `oracle/extract_parse.py`), and every write path refuses.
//! Needs no research data: fixtures are built from the documented layout.

use moncontrol_protocol::error::CodecError;
use moncontrol_protocol::fixtures::mpg271qr_qd_oled_x50::codec;
use moncontrol_protocol::fixtures::mpg322ur_qd_oled_x24::settings::{SETTINGS, TARGETS, wire_span};
use moncontrol_protocol::fixtures::mpg322ur_qd_oled_x24::{self as mpg322ur, Mode, ModeList, Profile};
use moncontrol_protocol::model::{ModelId, UsbId, by_gi_index, by_usb};
use moncontrol_protocol::plan::{Confirmation, Context, PlanFingerprint, Refusal, Reviewed};
use moncontrol_protocol::profiles::{ImportError, ModeProfile, import_gi_export};

const MPG271QR_QD_OLED_X50: ModelId = ModelId::Mpg271qrQdOledX50;

// ---- IL-derived field table of `SyncDataToProfile` ------------------------------------
// Single-byte fields: CheckUnDefineValue(values[n]).
const ONE: &[(&str, usize)] = &[
    ("Gaming.AICrosshairSwitch", 6),
    ("Gaming.Crosshair", 7),
    ("Gaming.AICrosshairColor", 8),
    ("Gaming.AICrosshairIconSize", 12),
    ("Gaming.AI_Vision", 21),
    ("Gaming.AICareSensor", 22),
    ("Gaming.AICareSensorActiveMode", 23),
    ("Gaming.AICareSensorWoA", 24),
    ("Gaming.WOATimeSetting", 25),
    ("Gaming.AICareSensorLoL", 26),
    ("Gaming.LOLTimeSetting", 27),
    ("Gaming.AICareSensorAdaptiveDim", 28),
    ("Gaming.AIBrightness", 29),
    ("Gaming.AIBrightnessCustom", 30),
    ("Gaming.AILightSensor", 31),
    ("Gaming.KVM_Upstream", 32),
    ("Gaming.KVM_TypeC", 33),
    ("Perfessional.ImageAntiBlur", 34),
    ("Gaming.OptixScope", 35),
    ("Gaming.OptixScopeRatio", 36),
    ("Image.DisplayHDR", 37),
    ("Gaming.DSC", 38),
    ("Global.HDMI2_1", 39),
    ("Gaming.AdaptiveSync", 40),
    ("Gaming.GameTimer", 41),
    ("Gaming.GameTimerSelectedIndex", 50),
    ("Gaming.GameTimerCounterLoc", 51),
    ("Gaming.FPSCounter", 60),
    ("Gaming.FPSCounterLoc", 61),
    ("Image.ScreenSize", 70),
    ("CurMode", 71),
    ("Image.Brightness", 72),
    ("Image.Contrast", 73),
    ("Image.Sharpness", 74),
    ("Perfessional.ContrastEnhance", 75),
    ("Image.ColorTemperauter", 76),
    ("Image.ColorR", 77),
    ("Image.ColorG", 78),
    ("Image.ColorB", 79),
    ("Perfessional.EyeCare", 80),
    ("Image.Saturation", 81),
    ("Image.SixAxisColorR", 82),
    ("Image.SixAxisColorG", 83),
    ("Image.SixAxisColorB", 84),
    ("Image.SixAxisColorC", 85),
    ("Image.SixAxisColorM", 86),
    ("Image.SixAxisColorY", 87),
    ("Image.Gamma", 88),
    ("Global.InputSource", 89),
    ("Global.TypeCPDCharge", 90),
    ("Global.Autoscan", 91),
    ("PIPPBP.PIPSwitch", 92),
    ("PIPPBP.PIPSource", 93),
    ("PIPPBP.PIPSize", 94),
    ("PIPPBP.PIPRatio", 95),
    ("PIPPBP.PIPLoc", 96),
    ("PIPPBP.PBPSwitch", 107),
    ("PIPPBP.PBPMode", 108),
    ("PIPPBP.PBPSource", 110),
    ("MSIOLEDCare.PixelShift", 113),
    ("MSIOLEDCare.ProtectNotice", 114),
    ("MSIOLEDCare.StaticScreenDetection", 115),
    ("MSIOLEDCare.StaticScreenDetectionStartin", 116),
    ("MSIOLEDCare.StaticScreenDetectionTimerequired", 117),
    ("MSIOLEDCare.StaticScreenDetectionReducingLevel", 118),
    ("MSIOLEDCare.MultiLogoDetection", 119),
    ("MSIOLEDCare.MultiLogoDetectionReducingLevel", 120),
    ("MSIOLEDCare.TaskbarDetection", 121),
    ("MSIOLEDCare.TaskbarDetectionReducingLevel", 122),
    ("MSIOLEDCare.BoundaryDetection", 123),
    ("MSIOLEDCare.BoundaryDetectionReducingLevel", 124),
    ("MSIOLEDCare.V_SplitDetection", 125),
    ("MSIOLEDCare.V_SplitDetectionReducingLevel", 126),
    ("MSIOLEDCare.AutoDIMControl", 127),
    ("MSIOLEDCare.AutoDIMControlStartingSpeed", 128),
    ("MSIOLEDCare.AutoDIMControlReducingSpeed", 129),
    ("MSIOLEDCare.AutoDIMControlReducingLevel", 130),
    ("Global.PowerLED", 131),
    ("Global.MysticLight", 132),
    ("Global.RGBBrightness", 133),
    ("Global.OSDRotate", 142),
    ("Global.Transparency", 143),
    ("Global.OSDTimerOut", 144),
    ("Global.UltraLowPower", 145),
    ("Global.HDMICEC", 146),
    ("Global.FiveWayHotkeyUp", 147),
    ("Global.FiveWayHotkeyDown", 148),
    ("Global.FiveWayHotkeyLeft", 149),
    ("Global.FiveWayHotkeyRight", 150),
    ("Global.Information", 151),
];
// CheckUnMinTimeDefineValue / CheckUnSecTimeDefineValue.
const MIN_SEC: &[(&str, usize, bool)] = &[
    ("Gaming.GameMinTime1", 42, true),
    ("Gaming.GameSecTime1", 43, false),
    ("Gaming.GameMinTime2", 44, true),
    ("Gaming.GameSecTime2", 45, false),
    ("Gaming.GameMinTime3", 46, true),
    ("Gaming.GameSecTime3", 47, false),
    ("Gaming.GameMinTime4", 48, true),
    ("Gaming.GameSecTime4", 49, false),
];
// Four-digit decimal fields starting at n.
const FOUR: &[(&str, usize)] = &[
    ("Gaming.ScreenAssistancePX", 13),
    ("Gaming.ScreenAssistancePY", 17),
    ("Gaming.AlarmClockPX", 52),
    ("Gaming.AlarmClockPY", 56),
    ("Gaming.RefreshRatePX", 62),
    ("Gaming.RefreshRatePY", 66),
    ("PIPPBP.PIPPX", 97),
    ("PIPPBP.PIPPY", 101),
    ("Global.OSDPositionX", 134),
    ("Global.OSDPositionY", 138),
];
// Three-digit decimal fields starting at n.
const THREE: &[(&str, usize)] =
    &[("Gaming.AICrosshairColorR", 152), ("Gaming.AICrosshairColorG", 155), ("Gaming.AICrosshairColorB", 158)];
// Action buttons the parser always resets.
const ZERO: &[&str] = &["PIPPBP.AudioSwitch", "PIPPBP.DisplaySwitch", "PIPPBP.PBPCustomizeAdjustment"];

/// A values report as the MPG 271QR QD-OLED X50 sends it: header, CR at 161, zeros after.
fn values() -> [u8; 256] {
    let mut v = [0u8; 256];
    v[..6].copy_from_slice(b"5b001q");
    v[6..161].fill(b'0');
    v[161] = b'\r';
    v
}

/// A status report with every item enabled (`'1'`) and the CR where the MPG 322UR QD-OLED X24 puts it.
fn status() -> [u8; 256] {
    let mut s = [0u8; 256];
    s[..6].copy_from_slice(b"5b00<1");
    s[6..138].fill(b'1');
    s[138] = b'\r';
    s
}

fn put_digits(v: &mut [u8; 256], at: usize, n: i32, digits: usize) {
    for i in 0..digits {
        v[at + digits - 1 - i] = b'0' + ((n / 10_i32.pow(i as u32)) % 10) as u8;
    }
}

fn parse(v: &[u8; 256], s: &[u8; 256]) -> Profile {
    let mut p = Profile::new(Mode::from_uart(v[71]));
    let mut modes = ModeList::default();
    codec::parse_status(&mut p, &mut modes, s).unwrap();
    codec::parse_values(&mut p, v).unwrap();
    p
}

fn get(p: &Profile, path: &str) -> i32 {
    match Profile::find_cmd(path) {
        Some(c) => p.value(c),
        None => p.num(Profile::find_num(path).unwrap_or_else(|| panic!("{path} is not a profile field"))),
    }
}

#[test]
fn parser_reads_every_il_field_at_its_offset() {
    let mut v = values();
    // AI Care Sensor = 1, so Active Mode (23) is read too; every other field gets its own value.
    let value_of = |path: &str, i: usize| if path == "Gaming.AICareSensor" { 1 } else { 2 + i as i32 };
    for (i, &(path, at)) in ONE.iter().enumerate() {
        v[at] = 0x30 + value_of(path, i) as u8;
    }
    for (i, &(_, at, _)) in MIN_SEC.iter().enumerate() {
        v[at] = 0x30 + 10 + i as u8;
    }
    for (i, &(_, at)) in FOUR.iter().enumerate() {
        put_digits(&mut v, at, 1234 + i as i32, 4);
    }
    for (i, &(_, at)) in THREE.iter().enumerate() {
        put_digits(&mut v, at, 201 + i as i32, 3);
    }
    let p = parse(&v, &status());
    for (i, &(path, _)) in ONE.iter().enumerate() {
        assert_eq!(get(&p, path), value_of(path, i), "{path}");
    }
    for (i, &(path, _, _)) in MIN_SEC.iter().enumerate() {
        assert_eq!(get(&p, path), 10 + i as i32, "{path}");
    }
    for (i, &(path, _)) in FOUR.iter().enumerate() {
        assert_eq!(get(&p, path), 1234 + i as i32, "{path}");
    }
    for (i, &(path, _)) in THREE.iter().enumerate() {
        assert_eq!(get(&p, path), 201 + i as i32, "{path}");
    }
    for path in ZERO {
        assert_eq!(get(&p, path), 0, "{path}");
    }
}

#[test]
fn bytes_outside_the_il_table_are_never_read() {
    let mut read = [false; 256];
    for &(_, at) in ONE {
        read[at] = true;
    }
    for &(_, at, _) in MIN_SEC {
        read[at] = true;
    }
    for &(_, at) in FOUR {
        read[at..at + 4].fill(true);
    }
    for &(_, at) in THREE {
        read[at..at + 3].fill(true);
    }
    let base = parse(&values(), &status());
    let mut noisy = values();
    for at in 6..161 {
        if !read[at] {
            noisy[at] = 0x37;
        }
    }
    noisy[162..].fill(0x35);
    assert_eq!(parse(&noisy, &status()), base);
}

#[test]
fn values_do_not_depend_on_the_status_flags() {
    // Unlike the MPG 322UR QD-OLED X24 there is no CheckDataStatusForSync: a disabled field keeps
    // the device value.
    let mut v = values();
    v[72] = 0x30 + 42; // Brightness
    let mut s = status();
    s[53] = b'0'; // Brightness item disabled
    let p = parse(&v, &s);
    assert_eq!(get(&p, "Image.Brightness"), 42);
    assert!(!p.enabled(Profile::find_cmd("Image.Brightness").unwrap()));
}

#[test]
fn ai_care_active_mode_is_read_only_with_the_sensor_on() {
    let mut v = values();
    v[23] = 0x32;
    let default = Profile::new(Mode::Eco).value(Profile::find_cmd("Gaming.AICareSensorActiveMode").unwrap());
    assert_eq!(get(&parse(&v, &status()), "Gaming.AICareSensorActiveMode"), default);
    v[22] = 0x31;
    assert_eq!(get(&parse(&v, &status()), "Gaming.AICareSensorActiveMode"), 2);
}

#[test]
fn catalog_is_the_mpg322ur_catalog_on_fields_the_mpg271qr_reads_and_all_blocked() {
    let mut read = std::collections::BTreeSet::new();
    read.extend(ONE.iter().map(|&(_, at)| at));
    read.extend(MIN_SEC.iter().map(|&(_, at, _)| at));
    read.extend(FOUR.iter().map(|&(_, at)| at));
    read.extend(THREE.iter().map(|&(_, at)| at));
    let catalog: Vec<_> = MPG271QR_QD_OLED_X50.catalog().iter().map(|s| s.id).collect();
    for (s, &t) in SETTINGS.iter().zip(TARGETS) {
        let reads = read.contains(&wire_span(t).start);
        assert_eq!(catalog.contains(&s.id), reads, "{} at {:?}", s.id, wire_span(t));
    }
    for s in MPG271QR_QD_OLED_X50.catalog() {
        assert_eq!(s.risk, moncontrol_protocol::catalog::Risk::Blocked, "{}", s.id);
    }
    for missing in
        ["sdr_brightness_mode", "hdr_brightness", "corner_uniformity", "audio_volume", "multi_icon_detection"]
    {
        assert!(!catalog.contains(&missing), "{missing}");
    }
}

#[test]
fn registry_identifies_the_mpg271qr_by_its_reported_index_only() {
    let info = MPG271QR_QD_OLED_X50.info();
    assert_eq!((info.key, info.gi_model_index), ("mpg271qr_qd_oled_x50", 135));
    assert_eq!(info.usb_ids, [UsbId { vid: 0x1462, pid: 0x3FA4, interface: 0 }]);
    assert!(!info.writable && !info.panel_protect);
    assert_eq!(by_gi_index(135).map(|m| m.id), Some(MPG271QR_QD_OLED_X50));
    // Same USB identity as the MPG 322UR QD-OLED X24: the USB ID alone still yields the MPG 322UR
    // QD-OLED X24 candidate.
    assert_eq!(by_usb(0x1462, 0x3FA4, 0).map(|m| m.id), Some(ModelId::Mpg322urQdOledX24));
    assert!(ModelId::Mpg322urQdOledX24.info().writable);
    assert_eq!(MPG271QR_QD_OLED_X50.reminder_poll_command(), None);
    assert_eq!(MPG271QR_QD_OLED_X50.decode_reminder(b"\x016b00;30000\r"), None);
}

#[test]
fn snapshot_reads_the_documented_layout() {
    let mut v = values();
    v[71] = 0x33; // FPS
    v[72] = 0x30 + 80; // Brightness 80
    v[88] = 0x33; // Gamma 2.2
    v[39] = 0x31; // HDMI 2.1 (read, not catalogued)
    let mut s = status();
    s[45] = b'0'; // FPS mode item disabled
    s[54] = b'0'; // Contrast disabled
    let snap = MPG271QR_QD_OLED_X50.snapshot(&v, &s).unwrap();
    assert_eq!(snap.mode, "fps");
    assert!(!snap.available_modes.contains(&"fps") && snap.available_modes.contains(&"user"));
    let view = |id: &str| snap.settings.iter().find(|x| x.id == id).unwrap().clone();
    assert_eq!(view("brightness").value, 80);
    assert_eq!(view("gamma").value, 3);
    assert!(view("brightness").available && !view("contrast").available);
    assert!(snap.settings.iter().all(|x| !x.writable));
    assert_eq!(snap.settings.len(), MPG271QR_QD_OLED_X50.catalog().len());
    assert_eq!(MPG271QR_QD_OLED_X50.recognized_mode(&v), Some("fps"));
    v[71] = 0x40;
    assert_eq!(MPG271QR_QD_OLED_X50.recognized_mode(&v), None);
}

#[test]
fn reports_are_checked_per_model() {
    assert_eq!(MPG271QR_QD_OLED_X50.check_values_report(&values()), Ok(()));
    assert_eq!(MPG271QR_QD_OLED_X50.check_status_report(&status()), Ok(()));
    // A values report of the MPG 322UR QD-OLED X24 ends at 197, not 161.
    let mut mpg322ur_values = [0u8; 256];
    mpg322ur_values[..6].copy_from_slice(b"5b001q");
    mpg322ur_values[mpg322ur::codec::VALUES_CR] = b'\r';
    assert_eq!(
        MPG271QR_QD_OLED_X50.check_values_report(&mpg322ur_values),
        Err(CodecError::MissingTerminator { offset: 161 })
    );
    assert_eq!(
        ModelId::Mpg322urQdOledX24.check_values_report(&values()),
        Err(CodecError::MissingTerminator { offset: 197 })
    );
    let mut s = status();
    s[138] = b'1';
    assert_eq!(MPG271QR_QD_OLED_X50.check_status_report(&s), Err(CodecError::MissingTerminator { offset: 99 }));
    let mut bad = values();
    bad[5] = b'x';
    assert!(matches!(MPG271QR_QD_OLED_X50.check_values_report(&bad), Err(CodecError::BadHeader { .. })));
    assert!(matches!(MPG271QR_QD_OLED_X50.snapshot(&values()[..200], &status()), Err(CodecError::BadLength { .. })));
    // No HDR evidence in this model's status report.
    assert_eq!(MPG271QR_QD_OLED_X50.hdr_from_status(&status()), Ok(None));
}

#[test]
fn every_write_path_refuses() {
    let (v, s) = (values(), status());
    let ctx = Context { hdr_active: Some(false) };
    let read_only = Some(Refusal::ReadOnlyModel { model: MPG271QR_QD_OLED_X50 });
    assert_eq!(
        MPG271QR_QD_OLED_X50
            .plan_set_with(&v, &s, ctx, "brightness", 50, moncontrol_protocol::plan::Confirmation::None)
            .err(),
        read_only
    );
    assert_eq!(
        MPG271QR_QD_OLED_X50
            .plan_set_with(&v, &s, ctx, "brightness", 50, moncontrol_protocol::plan::Confirmation::Preview)
            .err(),
        read_only
    );
    assert_eq!(
        MPG271QR_QD_OLED_X50
            .plan_set_with(&v, &s, ctx, "nope", 1, moncontrol_protocol::plan::Confirmation::Preview)
            .err(),
        read_only
    );
    let reviewed = Reviewed { fingerprint: PlanFingerprint(1), from_mode: Some("eco") };
    for c in [Confirmation::None, Confirmation::Preview, Confirmation::Reviewed(reviewed)] {
        assert_eq!(MPG271QR_QD_OLED_X50.plan_set_with(&v, &s, ctx, "brightness", 50, c).err(), read_only);
    }
    let profile = ModeProfile { model: MPG271QR_QD_OLED_X50, mode: "user", data: serde_json::json!({}) };
    assert_eq!(
        MPG271QR_QD_OLED_X50
            .plan_switch_mode_with(&v, &s, ctx, &profile, moncontrol_protocol::plan::Confirmation::Preview)
            .err(),
        read_only
    );
    assert_eq!(
        MPG271QR_QD_OLED_X50.plan_switch_mode_with(&v, &s, ctx, &profile, Confirmation::Reviewed(reviewed)).err(),
        read_only
    );
    // A profile of another model is refused as read-only first, not as a mismatch.
    let mpg322ur_profile = ModeProfile { model: ModelId::Mpg322urQdOledX24, ..profile.clone() };
    assert_eq!(
        MPG271QR_QD_OLED_X50
            .plan_switch_mode_with(&v, &s, ctx, &mpg322ur_profile, moncontrol_protocol::plan::Confirmation::Preview)
            .err(),
        read_only
    );
    assert!(MPG271QR_QD_OLED_X50.protected_offsets().is_empty());

    // The transport's last check refuses any payload, even a well-formed one.
    assert_eq!(MPG271QR_QD_OLED_X50.check_write_payload(&v), Err(CodecError::Unsupported { what: "writing" }));
    assert!(!MPG271QR_QD_OLED_X50.verify(&moncontrol_plan_stub(), &v).is_empty());

    // No profiles: nothing to switch to, nothing to import.
    assert_eq!(MPG271QR_QD_OLED_X50.capture_profile(&v, &s), Err(CodecError::Unsupported { what: "profile capture" }));
    assert_eq!(MPG271QR_QD_OLED_X50.validate_profile(&profile), Err(ImportError::UnknownModel(135)));
    assert_eq!(import_gi_export(r#"[{"ModelIndex": 135}]"#).unwrap_err(), ImportError::UnknownModel(135));
    assert_eq!(MPG271QR_QD_OLED_X50.profile_value_pointer("brightness"), None);
}

/// Any plan of the MPG 322UR QD-OLED X24 (the only model that plans) to hand to the MPG 271QR
/// QD-OLED X50's `verify`.
fn moncontrol_plan_stub() -> moncontrol_protocol::ExecutablePlan {
    let mpg322ur = ModelId::Mpg322urQdOledX24;
    let mut v = [0u8; 256];
    v[..6].copy_from_slice(b"5b001q");
    v[6..197].fill(b'0');
    v[197] = b'\r';
    v[71] = 0x31;
    let mut s = [0u8; 256];
    s[..6].copy_from_slice(b"5b00<1");
    s[6..138].fill(b'1');
    s[138] = b'\r';
    s[115] = b'0';
    s[26] = b'0';
    mpg322ur
        .plan_set_with(
            &v,
            &s,
            Context { hdr_active: Some(false) },
            "sharpness",
            2,
            moncontrol_protocol::plan::Confirmation::Preview,
        )
        .expect("the MPG 322UR QD-OLED X24 plans")
}
