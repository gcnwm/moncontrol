//! MPGOLED322URDY24 (GI model 149): synthetic reports against the GI 0.1.4.9 IL and write refusals.

use moncontrol_protocol::catalog::{Domain, Evidence, Risk};
use moncontrol_protocol::error::CodecError;
use moncontrol_protocol::model::{ModelId, UsbId, by_gi_index, by_key, by_usb};
use moncontrol_protocol::models::mpg322ur_x24::{Mode, Payload, Profile};
use moncontrol_protocol::models::mpgoled322urdy24::{codec, load_state as load};
use moncontrol_protocol::plan::{Confirmation, Context, PlanFingerprint, Refusal, Reviewed};
use moncontrol_protocol::profiles::{ImportError, ModeProfile, import_gi_export};
use moncontrol_protocol::reminder::{ReminderEvent, ReminderReply, ReminderReplyError};

const MPGOLED322URDY24: ModelId = ModelId::Mpgoled322urdy24;
const X24: ModelId = ModelId::Mpg322urQdOledX24;

// SyncDataToProfile by field path. RGB Brightness (133) map separately.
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
    ("MSIOLEDCare.MultiLogoDetection", 119),
    ("MSIOLEDCare.TaskbarDetection", 121),
    ("MSIOLEDCare.BoundaryDetection", 123),
    ("MSIOLEDCare.AutoDIMControl", 127),
    ("Global.PowerLED", 131),
    ("Global.MysticLight", 132),
    ("Global.Transparency", 143),
    ("Global.OSDTimerOut", 144),
    ("Global.UltraLowPower", 145),
    ("Global.HDMICEC", 146),
    ("Global.FiveWayHotkeyUp", 147),
    ("Global.FiveWayHotkeyDown", 148),
    ("Global.FiveWayHotkeyLeft", 149),
    ("Global.FiveWayHotkeyRight", 150),
    ("Global.Information", 151),
    ("Gaming.SDRBrightness", 174),
    ("Global.AudioVolume", 176),
    ("Global.AudioMute", 177),
    ("Image.HDRBrightness", 180),
    ("Gaming.FlickerReduction", 194),
    ("Global.AI_DualMode", 195),
    ("Gaming.UltraLowLatency", 245),
    ("Gaming.UltraDeepBlack", 246),
    ("Image.BrightnessUniformity", 247),
    ("MSIOLEDCare.CrosshairDetection", 249),
    ("MSIOLEDCare.TextDetection", 250),
];
const SELECTED_INDEX: &[(&str, usize)] = &[("Gaming.GameTimerSelectedIndex", 50)];
const MIN_SEC: &[(&str, usize, i32)] = &[
    ("Gaming.GameMinTime1", 42, 99),
    ("Gaming.GameSecTime1", 43, 59),
    ("Gaming.GameMinTime2", 44, 99),
    ("Gaming.GameSecTime2", 45, 59),
    ("Gaming.GameMinTime3", 46, 99),
    ("Gaming.GameSecTime3", 47, 59),
    ("Gaming.GameMinTime4", 48, 99),
    ("Gaming.GameSecTime4", 49, 59),
];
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
const THREE: &[(&str, usize)] = &[
    ("Gaming.AICrosshairColorR", 152),
    ("Gaming.AICrosshairColorG", 155),
    ("Gaming.AICrosshairColorB", 158),
];
const ZERO: &[&str] = &[
    "PIPPBP.AudioSwitch",
    "PIPPBP.DisplaySwitch",
    "PIPPBP.PBPCustomizeAdjustment",
];

fn values() -> Payload {
    let mut v = [0; 256];
    v[..6].copy_from_slice(b"5b001q");
    v[6..253].fill(b'0');
    v[253] = b'\r';
    v
}

fn status() -> Payload {
    let mut s = [0; 256];
    s[..6].copy_from_slice(b"5b00<1");
    s[6..162].fill(b'1');
    s[162] = b'\r';
    s
}

fn get(p: &Profile, path: &str) -> i32 {
    match Profile::find_cmd(path) {
        Some(c) => p.value(c),
        None => p.num(Profile::find_num(path).unwrap_or_else(|| panic!("unknown field {path}"))),
    }
}

#[test]
fn parser_reads_every_il_field_at_its_offset() {
    let mut v = values();
    let value_of = |path: &str, i: usize| match path {
        "Gaming.AICareSensor" => 1,
        _ => 10 + i as i32,
    };
    for (i, &(path, at)) in ONE.iter().chain(SELECTED_INDEX).enumerate() {
        v[at] = b'0' + value_of(path, i) as u8;
    }
    for (i, &(_, at, _)) in MIN_SEC.iter().enumerate() {
        v[at] = b'0' + 10 + i as u8;
    }
    for (i, &(_, at)) in FOUR.iter().enumerate() {
        v[at..at + 4].copy_from_slice((1234 + i).to_string().as_bytes());
    }
    for (i, &(_, at)) in THREE.iter().enumerate() {
        v[at..at + 3].copy_from_slice((201 + i).to_string().as_bytes());
    }
    let mut p = Profile::new(Mode::Eco);
    codec::parse_status(&mut p, &mut Default::default(), &status()).unwrap();
    for path in ZERO {
        p.set_value(Profile::find_cmd(path).unwrap(), 1);
    }
    codec::parse_values(&mut p, &v).unwrap();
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
    v[42..50].fill(0xff);
    codec::parse_values(&mut p, &v).unwrap();
    for &(path, _, limit) in MIN_SEC {
        assert_eq!(get(&p, path), limit, "{path}");
    }
}

fn snapshot_value(v: &Payload, id: &str) -> i32 {
    MPGOLED322URDY24
        .snapshot(v, &status())
        .unwrap()
        .settings
        .iter()
        .find(|s| s.id == id)
        .unwrap()
        .value
}

fn snapshot_available(v: &Payload, s: &Payload, id: &str) -> bool {
    MPGOLED322URDY24
        .snapshot(v, s)
        .unwrap()
        .settings
        .iter()
        .find(|x| x.id == id)
        .unwrap()
        .available
}

#[test]
fn hdr_brightness_is_unavailable_when_its_status_disables_it_even_under_eotf_boost() {
    let mut v = values();
    v[37] = b'2'; // DisplayHDR: EOTF Boost
    v[180] = b'0' + 65; // never read while disabled
    let mut s = status();
    s[115] = b'0';
    assert!(!snapshot_available(&v, &s, "hdr_brightness"));
    s[115] = b'1';
    assert!(snapshot_available(&v, &s, "hdr_brightness"));
    assert_eq!(snapshot_value(&v, "hdr_brightness"), 65);
}

#[test]
fn rgb_brightness_maps_the_device_step_to_percent() {
    for (byte, percent) in [
        (b'0', 20),
        (b'1', 40),
        (b'2', 60),
        (b'3', 80),
        (b'4', 100),
        (b'5', 20),
        (0xff, 20),
    ] {
        let mut v = values();
        v[133] = byte;
        assert_eq!(
            get(&load_state(&v, &status()).unwrap(), "Global.RGBBrightness"),
            percent
        );
        assert_eq!(snapshot_value(&v, "rgb_brightness"), percent);
    }
}

#[test]
fn screen_position_depends_on_screen_size() {
    for size in [0, 3, 7, 8] {
        let mut v = values();
        v[70] = b'0' + size;
        v[241..245].copy_from_slice(b"1234");
        let p = load_state(&v, &status()).unwrap();
        for (i, path) in [
            (3, "Image.ScreenSize11_PositionY"),
            (7, "Image.ScreenSize245_PositionY"),
            (8, "Image.ScreenSize27_PositionY"),
        ] {
            assert_eq!(get(&p, path), if size == i { 1234 } else { 0 });
        }
    }
}
#[test]
fn ai_care_active_mode_is_read_only_with_the_sensor_on() {
    let mut v = values();
    v[23] = b'2';
    let path = "Gaming.AICareSensorActiveMode";
    assert_eq!(
        get(&load_state(&v, &status()).unwrap(), path),
        get(&Profile::new(Mode::Eco), path)
    );
    v[22] = b'1';
    assert_eq!(get(&load_state(&v, &status()).unwrap(), path), 2);
}

#[test]
fn bytes_outside_the_il_table_are_never_read() {
    let mut read = [false; 256];
    read[..6].fill(true);
    read[133] = true; // RGB brightness
    read[241..245].fill(true); // screen position
    read[253] = true; // terminator
    for &(_, at) in ONE.iter().chain(SELECTED_INDEX) {
        read[at] = true;
    }
    for &(_, at, _) in MIN_SEC {
        read[at] = true;
    }
    for &(_, at) in THREE {
        read[at..at + 3].fill(true);
    }
    for &(_, at) in FOUR {
        read[at..at + 4].fill(true);
    }
    let mut noisy = values();
    for (byte, used) in noisy.iter_mut().zip(read) {
        if !used {
            *byte = b'7';
        }
    }
    assert_eq!(
        load_state(&noisy, &status()).unwrap(),
        load_state(&values(), &status()).unwrap()
    );
}

#[test]
fn values_follow_the_status_flags() {
    let defaults = Profile::new(Mode::Eco);
    for (at, flag, path) in [
        (72, 53, "Image.Brightness"),
        (30, 20, "Gaming.AIBrightnessCustom"),
        (245, 159, "Gaming.UltraLowLatency"),
    ] {
        let mut v = values();
        v[at] = b'1';
        let mut s = status();
        s[flag] = b'0';
        let p = load_state(&v, &s).unwrap();
        assert!(!p.enabled(Profile::find_cmd(path).unwrap()));
        assert_eq!(get(&p, path), get(&defaults, path), "{path}");
    }
}

#[test]
fn status_reads_exactly_the_il_items() {
    let v = values();
    let base = load_state(&v, &status()).unwrap();
    for (at, path) in [
        (14, "Gaming.AI_Vision"),
        (16, "Gaming.AICareSensorActiveMode"),
        (17, "Gaming.AICareSensorWoA"),
        (18, "Gaming.AICareSensorLoL"),
        (19, "Gaming.AICareSensorAdaptiveDim"),
        (20, "Gaming.AIBrightness"),
        (21, "Gaming.AILightSensor"),
        (24, "Perfessional.ImageAntiBlur"),
        (25, "Gaming.OptixScope"),
        (25, "Gaming.OptixScopeRatio"),
        (26, "Image.DisplayHDR"),
        (27, "Gaming.DSC"),
        (29, "Gaming.AdaptiveSync"),
        (30, "Gaming.GameTimer"),
        (31, "Gaming.FPSCounter"),
        (53, "Image.Brightness"),
        (54, "Image.Contrast"),
        (55, "Image.Sharpness"),
        (56, "Perfessional.ContrastEnhance"),
        (57, "Image.ColorTemperauter"),
        (58, "Perfessional.EyeCare"),
        (59, "Image.Saturation"),
        (60, "Image.SixAxisColorR"),
        (60, "Image.SixAxisColorG"),
        (60, "Image.SixAxisColorB"),
        (60, "Image.SixAxisColorC"),
        (60, "Image.SixAxisColorM"),
        (60, "Image.SixAxisColorY"),
        (61, "Image.Gamma"),
        (64, "Global.TypeCPDCharge"),
        (66, "PIPPBP.PIPSwitch"),
        (66, "PIPPBP.PBPSwitch"),
        (88, "Global.PowerLED"),
        (89, "Global.MysticLight"),
        (20, "Gaming.AIBrightnessCustom"),
        (66, "PIPPBP.PIPPBPOff"),
        (95, "Global.HDMICEC"),
        (137, "Gaming.FlickerReduction"),
        (138, "Global.AI_DualMode"),
        (159, "Gaming.UltraLowLatency"),
        (160, "Gaming.UltraDeepBlack"),
        (161, "Image.BrightnessUniformity"),
        (94, "Global.UltraLowPower"),
        (97, "Global.Information"),
        (99, "Gaming.SDRBrightness"),
        (115, "Image.HDRBrightness"),
    ] {
        let mut s = status();
        s[at] = b'0';
        let cmd = Profile::find_cmd(path).unwrap();
        assert!(base.enabled(cmd), "{path}");
        assert!(!load_state(&v, &s).unwrap().enabled(cmd), "{path} at {at}");
    }
    for (at, path) in [
        (32, "Image.Screensize_Auto"),
        (33, "Image.Screensize_43"),
        (34, "Image.Screensize_169"),
        (35, "Image.Screensize_11"),
        (36, "Image.Screensize_219"),
        (37, "Image.Screensize_1610"),
        (38, "Image.Screensize_329"),
        (39, "Image.Screensize_245"),
        (40, "Image.Screensize_27"),
        (98, "Image.ColorTemperatureCustomEnable"),
    ] {
        let mut s = status();
        s[at] = b'0';
        assert_eq!(get(&base, path), 1, "{path}");
        assert_eq!(get(&load_state(&v, &s).unwrap(), path), 0, "{path}");
    }
    let mut s = status();
    s[15] = b'0';
    let disabled = load_state(&v, &s).unwrap();
    for &(path, at) in ONE {
        if (22..=28).contains(&at) {
            let cmd = Profile::find_cmd(path).unwrap();
            assert!(base.enabled(cmd), "{path}");
            assert!(!disabled.enabled(cmd), "{path}");
        }
    }
    for at in (6..=13)
        .chain([22, 23, 28, 41, 62, 63, 65])
        .chain(67..=87)
        .chain([90, 91, 92, 93, 96])
        .chain(100..=114)
        .chain(116..=136)
        .chain(139..=158)
        .chain(163..256)
    {
        let mut s = status();
        s[at] = b'0';
        assert_eq!(load_state(&v, &s).unwrap(), base, "status[{at}]");
    }
    // Only the second status pass sees the device's PIP switch and source.
    let mut pip = v;
    pip[92] = b'1';
    pip[93] = b'1';
    let p = load_state(&pip, &status()).unwrap();
    for path in ["PIPPBP.AudioSwitch", "PIPPBP.DisplaySwitch"] {
        let cmd = Profile::find_cmd(path).unwrap();
        assert!(!base.enabled(cmd) && p.enabled(cmd), "{path}");
    }
}

#[test]
fn picture_modes_follow_gis_mode_list_for_149() {
    let id = MPGOLED322URDY24;
    let mut v = values();
    assert_eq!(id.picture_modes(), Mode::KEYS);
    assert_eq!(
        id.snapshot(&v, &status()).unwrap().available_modes,
        Mode::KEYS
    );
    for (index, at, key) in [
        (0, 42, "eco"),
        (1, 43, "user"),
        (2, 44, "premium_color"),
        (3, 45, "fps"),
        (4, 46, "racing"),
        (5, 47, "rts"),
        (6, 48, "rpg"),
        (7, 49, "black_white"),
        (8, 50, "srgb"),
        (9, 51, "adobe_rgb"),
        (10, 52, "display_p3"),
    ] {
        v[71] = b'0' + index;
        assert_eq!(id.recognized_mode(&v), Some(key));
        let mut s = status();
        s[at] = b'0';
        let snap = id.snapshot(&v, &s).unwrap();
        assert_eq!(snap.mode, key);
        assert_eq!(
            snap.available_modes,
            Mode::KEYS
                .into_iter()
                .filter(|&k| k != key)
                .collect::<Vec<_>>()
        );
        assert_eq!(
            id.mode_blocked_while_hdr(key),
            matches!(key, "srgb" | "adobe_rgb" | "display_p3" | "black_white")
        );
    }
    for byte in [b';', b'<', b'=', b'>', b'B', 0x2f, 0xff] {
        v[71] = byte;
        assert_eq!(id.recognized_mode(&v), None);
        assert_eq!(id.snapshot(&v, &status()).unwrap().mode, "eco");
    }
    assert_eq!(id.resolve_mode_key("hdr"), Some("srgb"));
    let mode = id.catalog().iter().find(|s| s.id == "mode").unwrap();
    let Domain::Enum { options } = mode.domain else {
        panic!("mode must be an enum");
    };
    assert_eq!(
        options.iter().map(|&(i, _)| i).collect::<Vec<_>>(),
        [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10]
    );
}

#[test]
fn catalog_contains_only_read_fields_and_is_blocked() {
    assert_eq!(MPGOLED322URDY24.catalog().len(), 89);
    for s in MPGOLED322URDY24.catalog() {
        let shared = X24.catalog().iter().find(|x| x.id == s.id).unwrap();
        assert_eq!(s.domain, shared.domain);
        assert_eq!(s.risk, Risk::Blocked, "{}", s.id);
        assert_eq!(s.evidence, Evidence::UiDomain, "{}", s.id);
        assert!(s.notes.is_empty(), "{}", s.id);
    }
}

#[test]
fn registry_identifies_the_mpgoled322urdy24_by_its_reported_index_only() {
    let id = MPGOLED322URDY24;
    let info = id.info();
    assert_eq!((info.key, info.gi_model_index), ("mpgoled322urdy24", 149));
    assert_eq!(info.name, "MSI MPGOLED322URDY24");
    assert_eq!(info.short_name, "MPGOLED322URDY24");
    assert_eq!(serde_json::to_value(id).unwrap(), info.key);
    let usb = [0x3FA3, 0x3FA4].map(|pid| UsbId {
        vid: 0x1462,
        pid,
        interface: 0,
    });
    assert_eq!(info.usb_ids, usb);
    assert!(!info.writable && !info.panel_protect);
    assert_eq!(by_gi_index(149).map(|m| m.id), Some(id));
    assert_eq!(by_key("mpgoled322urdy24").map(|m| m.id), Some(id));
    assert_eq!(
        by_usb(0x1462, 0x3FA3, 0).map(|m| m.id),
        Some(ModelId::Mpg341cqrQdOledX36)
    );
    assert_eq!(by_usb(0x1462, 0x3FA4, 0).map(|m| m.id), Some(X24));
    for model in [X24, ModelId::Mpg271qrQdOledX50] {
        assert_eq!(model.info().usb_ids, [usb[1]]);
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
fn snapshot_reads_the_documented_layout() {
    let mut v = values();
    v[71] = b'3';
    v[72] = b'0' + 65;
    v[88] = b'3';
    let mut s = status();
    s[54] = b'0';
    let snap = MPGOLED322URDY24.snapshot(&v, &s).unwrap();
    assert_eq!(snap.mode, "fps");
    let view = |id: &str| snap.settings.iter().find(|x| x.id == id).unwrap();
    assert_eq!(view("mode").value, 3);
    assert_eq!(view("brightness").value, 65);
    assert_eq!(view("gamma").value, 3);
    assert!(view("brightness").available && !view("contrast").available);
    assert!(snap.settings.iter().all(|x| !x.writable));
    assert!(
        snap.settings
            .iter()
            .map(|s| s.id)
            .eq(MPGOLED322URDY24.catalog().iter().map(|s| s.id))
    );
}

#[test]
fn reports_are_checked_per_model() {
    let id = MPGOLED322URDY24;
    assert_eq!(id.check_values_report(&values()), Ok(()));
    assert_eq!(id.check_status_report(&status()), Ok(()));
    for (other, offset) in [
        (X24, 197),
        (ModelId::Mpg271qrQdOledX50, 161),
        (ModelId::Mpg341cqrQdOledX36, 185),
    ] {
        let mut v = values();
        v[offset..].fill(0);
        v[offset] = b'\r';
        assert_eq!(other.check_values_report(&v), Ok(()));
        assert_eq!(
            id.check_values_report(&v),
            Err(CodecError::MissingTerminator { offset: 253 })
        );
        assert_eq!(
            other.check_values_report(&values()),
            Err(CodecError::MissingTerminator { offset })
        );
    }
    for at in 6..=161 {
        let mut s = status();
        s[162] = 0;
        s[at] = b'\r';
        assert_eq!(
            id.check_status_report(&s),
            Err(CodecError::MissingTerminator { offset: 162 })
        );
    }
    let mut s = status();
    s[162] = 0;
    s[255] = b'\r';
    assert_eq!(id.check_status_report(&s), Ok(()));
    assert!(matches!(
        id.check_values_report(&status()),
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
    assert!(matches!(
        id.snapshot(&values(), &status()[..200]),
        Err(CodecError::BadLength { .. })
    ));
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
    let id = MPGOLED322URDY24;
    let read_only = Some(Refusal::ReadOnlyModel { model: id });
    let profile = ModeProfile {
        model: id,
        mode: "user",
        data: serde_json::json!({}),
    };
    for confirm in [false, true] {
        assert_eq!(
            id.plan_set(&v, &s, ctx, "brightness", 50, confirm).err(),
            read_only
        );
        assert_eq!(
            id.plan_switch_mode(&v, &s, ctx, &profile, confirm).err(),
            read_only
        );
    }
    assert_eq!(id.plan_set(&v, &s, ctx, "nope", 1, true).err(), read_only);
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
    let other_profile = ModeProfile {
        model: X24,
        ..profile.clone()
    };
    assert_eq!(
        id.plan_switch_mode(&v, &s, ctx, &other_profile, true).err(),
        read_only
    );
    assert!(id.protected_offsets().is_empty());

    // Even a valid plan from the MPG 322UR QD-OLED X24 must not pass the transport check.
    let mut other_values = values();
    other_values[197..].fill(0);
    other_values[197] = b'\r';
    other_values[71] = b'1';
    let mut other_status = status();
    other_status[138..].fill(0);
    other_status[138] = b'\r';
    other_status[115] = b'0';
    other_status[26] = b'0';
    let plan = X24
        .plan_set(&other_values, &other_status, ctx, "sharpness", 2, true)
        .unwrap();
    for payload in [v.as_slice(), &plan.payload, &[]] {
        assert_eq!(
            id.check_write_payload(payload),
            Err(CodecError::Unsupported { what: "writing" })
        );
    }
    assert_eq!(id.verify(&plan, &v), (0..v.len()).collect::<Vec<_>>());
    assert_eq!(
        id.capture_profile(&v, &s),
        Err(CodecError::Unsupported {
            what: "profile capture"
        })
    );
    assert_eq!(
        id.validate_profile(&profile),
        Err(ImportError::UnknownModel(149))
    );
    assert_eq!(
        import_gi_export(r#"[{"ModelIndex": 149}]"#).unwrap_err(),
        ImportError::UnknownModel(149)
    );
    assert_eq!(id.profile_value_pointer("brightness"), None);
    assert_eq!(id.profile_field_pointer("brightness"), None);
}

fn load_state(v: &Payload, s: &Payload) -> Result<Profile, CodecError> {
    load(v, s).map(|(p, _)| p)
}
