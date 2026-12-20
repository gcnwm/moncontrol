//! MPG 341CQR QD-OLED X36 (GI model 137): read-only support. Synthetic reports check the field
//! table from GI 0.1.4.9's `MPG341CQR_QD_OLED_X36.SyncDataToProfile` IL and every write refusal.

use moncontrol_protocol::catalog::{Evidence, Risk};
use moncontrol_protocol::error::CodecError;
use moncontrol_protocol::model::{MODELS, ModelId, UsbId, by_gi_index, by_usb};
use moncontrol_protocol::models::mpg322ur_x24::settings::{SETTINGS, TARGETS, wire_span};
use moncontrol_protocol::models::mpg322ur_x24::{Mode, Payload, Profile};
use moncontrol_protocol::models::mpg341cqr_qd_oled_x36::{codec, load_state};
use moncontrol_protocol::plan::{Confirmation, Context, PlanFingerprint, Refusal, Reviewed};
use moncontrol_protocol::profiles::{ImportError, ModeProfile, import_gi_export};
use moncontrol_protocol::reminder::{ReminderEvent, ReminderReply, ReminderReplyError};

const MPG341CQR_QD_OLED_X36: ModelId = ModelId::Mpg341cqrQdOledX36;

// ---- IL-derived field table of `SyncDataToProfile` ------------------------------------
// Status-gated single-byte fields: CheckDataStatusForSync(field, CheckUnDefineValue(values[n])).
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
    ("Global.AudioVolume", 176),
    ("Global.AudioMute", 177),
    ("MSIOLEDCare.MultiIconDetection", 178),
    ("MSIOLEDCare.MultiIconDetectionReducingLevel", 179),
    ("Image.HDRBrightness", 180),
];
// Ungated single-byte field.
const SELECTED_INDEX: &[(&str, usize)] = &[("Gaming.GameTimerSelectedIndex", 50)];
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
const THREE: &[(&str, usize)] = &[
    ("Gaming.AICrosshairColorR", 152),
    ("Gaming.AICrosshairColorG", 155),
    ("Gaming.AICrosshairColorB", 158),
];
// Action buttons the parser always resets.
const ZERO: &[&str] = &[
    "PIPPBP.AudioSwitch",
    "PIPPBP.DisplaySwitch",
    "PIPPBP.PBPCustomizeAdjustment",
];

/// Expected values layout from GI's `SetLongCommand`: header, CR at 185, zeros after.
fn values() -> [u8; 256] {
    let mut v = [0u8; 256];
    v[..6].copy_from_slice(b"5b001q");
    v[6..185].fill(b'0');
    v[185] = b'\r';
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
    load_state(v, s).unwrap().0
}

fn get(p: &Profile, path: &str) -> i32 {
    match Profile::find_cmd(path) {
        Some(c) => p.value(c),
        None => p.num(
            Profile::find_num(path).unwrap_or_else(|| panic!("{path} is not a profile field")),
        ),
    }
}

#[test]
fn parser_reads_every_il_field_at_its_offset() {
    assert_eq!(ONE.len(), 94);
    let mut v = values();
    // Enable Active Mode (23) and HDR Brightness (180); every other field gets its own value.
    let value_of = |path: &str, i: usize| match path {
        "Gaming.AICareSensor" | "Image.DisplayHDR" => 1,
        _ => 101 + i as i32,
    };
    for (i, &(path, at)) in ONE.iter().chain(SELECTED_INDEX).enumerate() {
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
    for (i, &(path, _)) in ONE.iter().chain(SELECTED_INDEX).enumerate() {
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
    for &(_, at) in ONE.iter().chain(SELECTED_INDEX) {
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
    for at in 6..185 {
        if !read[at] {
            noisy[at] = 0x37;
        }
    }
    noisy[186..].fill(0x35);
    assert_eq!(parse(&noisy, &status()), base);
}

#[test]
fn values_follow_the_status_flags() {
    let mut v = values();
    v[72] = 0x30 + 42; // Brightness
    let mut s = status();
    s[53] = b'0'; // Brightness item disabled
    let p = parse(&v, &s);
    let brightness = Profile::find_cmd("Image.Brightness").unwrap();
    assert_eq!(
        p.value(brightness),
        Profile::new(Mode::Eco).value(brightness)
    );
    assert!(!p.enabled(brightness));
}

#[test]
fn hdr_brightness_follows_display_hdr() {
    let mut v = values();
    v[37] = b'1';
    v[180] = 0x30 + 55;
    let mut s = status();
    let hdr = Profile::find_cmd("Image.HDRBrightness").unwrap();
    let available = |v: &Payload, s: &Payload| {
        let snap = MPG341CQR_QD_OLED_X36.snapshot(v, s).unwrap();
        snap.settings
            .iter()
            .find(|x| x.id == "hdr_brightness")
            .unwrap()
            .available
    };
    let p = parse(&v, &s);
    assert!(p.enabled(hdr));
    assert_eq!(p.value(hdr), 55);
    assert!(available(&v, &s));

    s[26] = b'0';
    let p = parse(&v, &s);
    assert!(!p.enabled(hdr));
    assert_eq!(p.value(hdr), 100);
    assert!(!available(&v, &s));

    // Only the second status pass sees EOTF Boost instead of the profile default.
    v[37] = b'2';
    assert!(!parse(&v, &status()).enabled(hdr));
    assert!(!available(&v, &status()));
}

#[test]
fn status_is_the_shared_part_plus_optix_scope_ratio() {
    let v = values();
    let mut s = status();
    let base = parse(&v, &s);
    s[25] = b'0';
    let p = parse(&v, &s);
    for path in ["Gaming.OptixScope", "Gaming.OptixScopeRatio"] {
        let cmd = Profile::find_cmd(path).unwrap();
        assert!(base.enabled(cmd), "{path}");
        assert!(!p.enabled(cmd), "{path}");
    }
    for at in [115, 99] {
        let mut s = status();
        s[at] = b'0';
        assert_eq!(parse(&v, &s), base, "status[{at}]");
    }
}

#[test]
fn ai_care_active_mode_is_read_only_with_the_sensor_on() {
    let mut v = values();
    v[23] = 0x32;
    let default =
        Profile::new(Mode::Eco).value(Profile::find_cmd("Gaming.AICareSensorActiveMode").unwrap());
    assert_eq!(
        get(&parse(&v, &status()), "Gaming.AICareSensorActiveMode"),
        default
    );
    v[22] = 0x31;
    assert_eq!(
        get(&parse(&v, &status()), "Gaming.AICareSensorActiveMode"),
        2
    );
}

#[test]
fn catalog_is_the_mpg322ur_catalog_on_fields_the_mpg341cqr_reads_and_all_blocked() {
    let mut read = std::collections::BTreeSet::new();
    read.extend(ONE.iter().chain(SELECTED_INDEX).map(|&(_, at)| at));
    read.extend(MIN_SEC.iter().map(|&(_, at, _)| at));
    read.extend(FOUR.iter().map(|&(_, at)| at));
    read.extend(THREE.iter().map(|&(_, at)| at));
    let catalog: Vec<_> = MPG341CQR_QD_OLED_X36
        .catalog()
        .iter()
        .map(|s| s.id)
        .collect();
    for (s, &t) in SETTINGS.iter().zip(TARGETS) {
        let reads = read.contains(&wire_span(t).start);
        assert_eq!(
            catalog.contains(&s.id),
            reads,
            "{} at {:?}",
            s.id,
            wire_span(t)
        );
    }
    for s in MPG341CQR_QD_OLED_X36.catalog() {
        assert_eq!(s.risk, Risk::Blocked, "{}", s.id);
        assert_eq!(s.evidence, Evidence::UiDomain, "{}", s.id);
        assert!(s.notes.is_empty(), "{}", s.id);
    }
    for missing in ["sdr_brightness_mode", "corner_uniformity"] {
        assert!(!catalog.contains(&missing), "{missing}");
    }
    for present in [
        "hdr_brightness",
        "audio_volume",
        "audio_mute",
        "multi_icon_detection",
        "multi_icon_level",
        "optix_scope_ratio",
    ] {
        assert!(catalog.contains(&present), "{present}");
    }
}

#[test]
fn registry_identifies_the_mpg341cqr_by_its_reported_index_only() {
    let id = MPG341CQR_QD_OLED_X36;
    let info = id.info();
    assert_eq!(
        (info.key, info.gi_model_index),
        ("mpg341cqr_qd_oled_x36", 137)
    );
    assert_eq!(info.name, "MSI MPG 341CQR QD-OLED X36");
    assert_eq!(info.short_name, "MPG 341CQR QD-OLED X36");
    assert_eq!(serde_json::to_value(id).unwrap(), info.key);
    let shared = UsbId {
        vid: 0x1462,
        pid: 0x3FA4,
        interface: 0,
    };
    assert_eq!(
        info.usb_ids,
        [
            UsbId {
                vid: 0x1462,
                pid: 0x3FA3,
                interface: 0
            },
            shared,
        ]
    );
    assert!(!info.writable && !info.panel_protect);
    assert_eq!(by_gi_index(137).map(|m| m.id), Some(id));
    assert_eq!(by_usb(0x1462, 0x3FA3, 0).map(|m| m.id), Some(id));
    assert!(by_usb(0x1462, 0x3FA3, 1).is_none());
    assert_eq!(
        by_usb(0x1462, 0x3FA4, 0).map(|m| m.id),
        Some(ModelId::Mpg322urQdOledX24)
    );
    for model in [ModelId::Mpg322urQdOledX24, ModelId::Mpg271qrQdOledX50] {
        assert_eq!(model.info().usb_ids, [shared]);
    }
    assert_eq!(id.reminder_poll_command(), None);
    assert_eq!(id.decode_reminder(b"\x016b00;30000\r"), None);
    assert_eq!(
        id.encode_reminder_reply(ReminderEvent::ShortTime, ReminderReply::Execute),
        Err(ReminderReplyError::UnsupportedModel { model: id })
    );
    assert!(!id.is_reminder_ack(b"5600+\r"));
}

#[test]
fn non_msi_gi_usb_ids_are_not_candidates_for_any_model() {
    for (vid, pid) in [(0x0416, 0x5020), (0x1038, 0x1126)] {
        for interface in [0, 1] {
            assert!(by_usb(vid, pid, interface).is_none());
            for model in MODELS {
                assert!(!model.matches_usb(vid, pid, interface), "{}", model.name);
            }
        }
    }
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
    let snap = MPG341CQR_QD_OLED_X36.snapshot(&v, &s).unwrap();
    assert_eq!(snap.mode, "fps");
    assert!(!snap.available_modes.contains(&"fps") && snap.available_modes.contains(&"user"));
    let view = |id: &str| snap.settings.iter().find(|x| x.id == id).unwrap().clone();
    assert_eq!(view("brightness").value, 80);
    assert_eq!(view("gamma").value, 3);
    assert!(view("brightness").available && !view("contrast").available);
    assert!(snap.settings.iter().all(|x| !x.writable));
    assert_eq!(snap.settings.len(), MPG341CQR_QD_OLED_X36.catalog().len());
    let mut p = Profile::new(Mode::Fps);
    codec::parse_values(&mut p, &v).unwrap();
    assert_eq!(get(&p, "Global.HDMI2_1"), 1);
    assert_eq!(MPG341CQR_QD_OLED_X36.recognized_mode(&v), Some("fps"));
    v[71] = 0x40;
    assert_eq!(MPG341CQR_QD_OLED_X36.recognized_mode(&v), None);
}

#[test]
fn reports_are_checked_per_model() {
    let id = MPG341CQR_QD_OLED_X36;
    assert_eq!(id.check_values_report(&values()), Ok(()));
    assert_eq!(id.check_status_report(&status()), Ok(()));
    for (other, offset) in [
        (ModelId::Mpg322urQdOledX24, 197),
        (ModelId::Mpg271qrQdOledX50, 161),
    ] {
        let mut v = [0u8; 256];
        v[..6].copy_from_slice(b"5b001q");
        v[offset] = b'\r';
        assert_eq!(
            id.check_values_report(&v),
            Err(CodecError::MissingTerminator { offset: 185 })
        );
        assert_eq!(
            other.check_values_report(&values()),
            Err(CodecError::MissingTerminator { offset })
        );
    }
    let mut s = status();
    s[138] = b'1';
    s[98] = b'\r';
    assert_eq!(
        id.check_status_report(&s),
        Err(CodecError::MissingTerminator { offset: 99 })
    );
    s[99] = b'\r';
    assert_eq!(id.check_status_report(&s), Ok(()));
    let mut bad = values();
    bad[5] = b'x';
    assert!(matches!(
        id.check_values_report(&bad),
        Err(CodecError::BadHeader { .. })
    ));
    assert!(matches!(
        id.check_status_report(&values()),
        Err(CodecError::BadHeader { .. })
    ));
    assert!(matches!(
        id.snapshot(&values()[..200], &status()),
        Err(CodecError::BadLength { .. })
    ));
    // No HDR evidence in this model's status report.
    assert_eq!(id.hdr_from_status(&status()), Ok(None));
    assert!(matches!(
        id.hdr_from_status(&status()[..200]),
        Err(CodecError::BadLength { .. })
    ));
}

#[test]
fn every_write_path_refuses() {
    let (v, s) = (values(), status());
    let ctx = Context {
        hdr_active: Some(false),
    };
    let id = MPG341CQR_QD_OLED_X36;
    let read_only = Some(Refusal::ReadOnlyModel { model: id });
    assert_eq!(
        id.plan_set(&v, &s, ctx, "brightness", 50, false).err(),
        read_only
    );
    assert_eq!(
        id.plan_set(&v, &s, ctx, "brightness", 50, true).err(),
        read_only
    );
    assert_eq!(id.plan_set(&v, &s, ctx, "nope", 1, true).err(), read_only);
    let profile = ModeProfile {
        model: id,
        mode: "user",
        data: serde_json::json!({}),
    };
    assert_eq!(
        id.plan_switch_mode(&v, &s, ctx, &profile, true).err(),
        read_only
    );
    let reviewed = Reviewed {
        fingerprint: PlanFingerprint(1),
        from_mode: Some("eco"),
    };
    for c in [
        Confirmation::None,
        Confirmation::Preview,
        Confirmation::Reviewed(reviewed),
    ] {
        assert_eq!(
            id.plan_set_with(&v, &s, ctx, "brightness", 50, c).err(),
            read_only
        );
        assert_eq!(
            id.plan_switch_mode_with(&v, &s, ctx, &profile, c).err(),
            read_only
        );
    }
    // A profile of another model is refused as read-only first, not as a mismatch.
    let mpg322ur_profile = ModeProfile {
        model: ModelId::Mpg322urQdOledX24,
        ..profile.clone()
    };
    assert_eq!(
        id.plan_switch_mode(&v, &s, ctx, &mpg322ur_profile, true)
            .err(),
        read_only
    );
    assert!(id.protected_offsets().is_empty());

    // The transport's last check refuses any payload, even a well-formed one.
    let plan = moncontrol_plan_stub();
    for payload in [v.as_slice(), &plan.payload, &[]] {
        assert_eq!(
            id.check_write_payload(payload),
            Err(CodecError::Unsupported { what: "writing" })
        );
    }
    assert_eq!(id.verify(&plan, &v), (0..v.len()).collect::<Vec<_>>());

    // No profiles: nothing to switch to, nothing to import.
    assert_eq!(
        id.capture_profile(&v, &s),
        Err(CodecError::Unsupported {
            what: "profile capture"
        })
    );
    assert_eq!(
        id.validate_profile(&profile),
        Err(ImportError::UnknownModel(137))
    );
    assert_eq!(
        import_gi_export(r#"[{"ModelIndex": 137}]"#).unwrap_err(),
        ImportError::UnknownModel(137)
    );
    assert_eq!(id.profile_value_pointer("brightness"), None);
    assert_eq!(id.profile_field_pointer("brightness"), None);
}

/// A plan for the MPG 322UR QD-OLED X24 to hand to the MPG 341CQR QD-OLED X36's `verify`.
fn moncontrol_plan_stub() -> moncontrol_protocol::Plan {
    let mpg322ur = ModelId::Mpg322urQdOledX24;
    let mut v = [0u8; 256];
    v[..6].copy_from_slice(b"5b001q");
    v[6..197].fill(b'0');
    v[197] = b'\r';
    v[71] = 0x31;
    let mut s = status();
    s[115] = b'0';
    s[26] = b'0';
    mpg322ur
        .plan_set(
            &v,
            &s,
            Context {
                hdr_active: Some(false),
            },
            "sharpness",
            2,
            true,
        )
        .expect("the MPG 322UR QD-OLED X24 plans")
}
