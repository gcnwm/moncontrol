//! MAG401QR20 (GI model 153): synthetic reports against the GI 0.1.4.11 IL and write refusals.

use moncontrol_protocol::catalog::{Domain, Evidence, Risk};
use moncontrol_protocol::error::CodecError;
use moncontrol_protocol::model::{ModelId, UsbId, by_gi_index, by_key, by_usb};
use moncontrol_protocol::models::mag401qr20::{MODE_KEYS, codec, load_state};
use moncontrol_protocol::models::mpg322ur_x24::settings::{SETTINGS, TARGETS, wire_span};
use moncontrol_protocol::models::mpg322ur_x24::{Mode, Payload, Profile};
use moncontrol_protocol::plan::{Confirmation, Context, PlanFingerprint, Refusal, Reviewed};
use moncontrol_protocol::profiles::{ImportError, ModeProfile, import_gi_export};
use moncontrol_protocol::reminder::{ReminderEvent, ReminderReply, ReminderReplyError};

const MAG401QR20: ModelId = ModelId::Mag401qr20;

// SyncDataToProfile, by field path rather than the codec's command constants.
const ONE: &[(&str, usize)] = &[
    ("Gaming.AICrosshairSwitch", 6),
    ("Gaming.Crosshair", 7),
    ("Gaming.AICrosshairColor", 8),
    ("Gaming.AICrosshairIconSize", 12),
    ("Gaming.AI_Vision", 21),
    ("Gaming.KVM_Upstream", 32),
    ("Gaming.KVM_TypeC", 33),
    ("Perfessional.ImageAntiBlur", 34),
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
    ("Global.AudioVolume", 176),
    ("Global.AudioMute", 177),
    ("Gaming.ResponseTime", 197),
    ("Perfessional.HDCR", 198),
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
    s[6..167].fill(b'1');
    s[167] = b'\r';
    s
}

fn read_offsets() -> [bool; 256] {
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
    read[133] = true;
    read[248] = true;
    read
}

fn get(p: &Profile, path: &str) -> i32 {
    match Profile::find_cmd(path) {
        Some(c) => p.value(c),
        None => p.num(Profile::find_num(path).unwrap_or_else(|| panic!("unknown field {path}"))),
    }
}

#[test]
fn parser_reads_every_il_field_at_its_offset() {
    assert_parsed_fields(Profile::new(Mode::Eco));
}

fn assert_parsed_fields(mut p: Profile) {
    assert_eq!(ONE.len(), 59);
    let mut v = values();
    for (i, &(_, at)) in ONE.iter().chain(SELECTED_INDEX).enumerate() {
        v[at] = b'0' + 101 + i as u8;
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
    for path in ZERO {
        p.set_value(Profile::find_cmd(path).unwrap(), 1);
    }
    codec::parse_values(&mut p, &v).unwrap();
    for (i, &(path, _)) in ONE.iter().chain(SELECTED_INDEX).enumerate() {
        assert_eq!(get(&p, path), 101 + i as i32, "{path}");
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

#[test]
fn bytes_outside_the_il_table_are_never_read() {
    let read = read_offsets();
    let mut noisy = values();
    for at in 6..253 {
        if !read[at] {
            noisy[at] = b'7';
        }
    }
    noisy[254..].fill(b'5');
    assert_eq!(
        load_state(&noisy, &status()).unwrap(),
        load_state(&values(), &status()).unwrap()
    );
}

#[test]
fn status_gates_commands_but_not_plain_fields_or_crosshair_digits() {
    let mut v = values();
    v[72] = b'0' + 42;
    v[248] = b'3';
    let mut s = status();
    s[53] = b'0';
    s[162] = b'2';
    let (mut p, _) = load_state(&v, &s).unwrap();
    let brightness = Profile::find_cmd("Image.Brightness").unwrap();
    assert_eq!(p.value(brightness), Profile::new(Mode::Eco).value(brightness));
    assert!(!p.hdmi_console_mode.enabled && !p.hdmi_console_mode.visible);
    assert_eq!(p.hdmi_console_mode.value, 0);
    assert_eq!(load_state(&v, &status()).unwrap().0.hdmi_console_mode.value, 3);
    for &(path, _) in ONE.iter().chain(THREE).chain(&[("Global.RGBBrightness", 133)]) {
        let cmd = Profile::find_cmd(path).unwrap();
        p.set_enabled(cmd, false);
        p.set_value(cmd, 999);
    }
    v[50] = b'3';
    v[13..17].copy_from_slice(b"1234");
    codec::parse_values(&mut p, &v).unwrap();
    for &(path, _) in ONE.iter().chain(&[("Global.RGBBrightness", 133)]) {
        assert_eq!(get(&p, path), 999, "{path}");
    }
    for &(path, _) in THREE {
        assert_eq!(get(&p, path), 0, "{path}");
    }
    assert_eq!(get(&p, SELECTED_INDEX[0].0), 3);
    assert_eq!(get(&p, FOUR[0].0), 1234);
}

#[test]
fn rgb_steps_decode_to_percentages() {
    for (step, expected) in [20, 40, 60, 80, 100, 20].into_iter().enumerate() {
        let mut v = values();
        v[133] = b'0' + step as u8;
        assert_eq!(get(&load_state(&v, &status()).unwrap().0, "Global.RGBBrightness"), expected);
    }
}

#[test]
fn status_reads_exactly_the_il_items() {
    let v = values();
    let base = load_state(&v, &status()).unwrap();
    for (at, path) in [
        (14, "Gaming.AI_Vision"),
        (24, "Perfessional.ImageAntiBlur"),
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
        (66, "PIPPBP.PIPPBPOff"),
        (66, "PIPPBP.PIPSwitch"),
        (66, "PIPPBP.PBPSwitch"),
        (88, "Global.PowerLED"),
        (89, "Global.MysticLight"),
        (94, "Global.UltraLowPower"),
        (95, "Global.HDMICEC"),
        (97, "Global.Information"),
        (140, "Gaming.ResponseTime"),
        (141, "Perfessional.HDCR"),
    ] {
        let mut s = status();
        s[at] = b'0';
        let (p, _) = load_state(&v, &s).unwrap();
        let cmd = Profile::find_cmd(path).unwrap();
        assert!(base.0.enabled(cmd), "{path}");
        assert!(!p.enabled(cmd), "{path} at {at}");
    }
    for (at, path) in [
        (32, "Image.Screensize_Auto"),
        (33, "Image.Screensize_43"),
        (34, "Image.Screensize_169"),
        (35, "Image.Screensize_11"),
        (36, "Image.Screensize_219"),
        (166, "Image.GammaNative"),
        (98, "Image.ColorTemperatureCustomEnable"),
    ] {
        let mut s = status();
        s[at] = b'0';
        assert_eq!(get(&base.0, path), 1, "{path}");
        assert_eq!(get(&load_state(&v, &s).unwrap().0, path), 0, "{path}");
    }
    // GI iterates the offered modes, so 44 and 51 have no corresponding item.
    for at in 6..256 {
        if matches!(at, 14 | 24 | 29..=36 | 42..=43 | 45..=50 | 52..=61 | 64
            | 66 | 88..=89 | 94..=95 | 97..=98 | 140..=141 | 162 | 166..=167)
        {
            continue;
        }
        let mut s = status();
        s[at] = b'0';
        assert_eq!(load_state(&v, &s).unwrap(), base, "status[{at}]");
    }
}

/// GI's `ScreenSizeItemConverter.ScreenSizeItemList(153)`. The status report flags the same five.
#[test]
fn screen_size_names_every_ratio_this_model_offers() {
    let catalog = MAG401QR20.catalog();
    let size = catalog.iter().find(|s| s.id == "screen_size").unwrap();
    let Domain::Enum { options } = size.domain else {
        panic!("screen_size must be an enum");
    };
    assert_eq!(
        options,
        [(0, "Auto"), (1, "4:3"), (2, "16:9"), (3, "1:1"), (4, "21:9")]
    );
}

#[test]
fn pip_action_buttons_follow_the_device_switches() {
    let swap = Profile::find_cmd("PIPPBP.DisplaySwitch").unwrap();
    for (pip, source, on) in [(b'1', b'2', true), (b'1', b'0', false), (b'0', b'2', false)] {
        let mut v = values();
        v[92] = pip;
        v[93] = source;
        assert_eq!(load_state(&v, &status()).unwrap().0.enabled(swap), on);
    }
}

#[test]
fn picture_modes_follow_gis_mode_list_for_153() {
    let id = MAG401QR20;
    let mut v = values();
    assert_eq!(id.picture_modes(), MODE_KEYS);
    assert_eq!(
        id.snapshot(&v, &status()).unwrap().available_modes,
        MODE_KEYS
    );
    for (at, mode) in [
        (42, "eco"),
        (43, "user"),
        (45, "fps"),
        (46, "racing"),
        (47, "rts"),
        (48, "rpg"),
        (49, "black_white"),
        (50, "srgb"),
        (52, "display_p3"),
    ] {
        let mut s = status();
        v[71] = b'0' + (at - 42) as u8;
        assert_eq!(id.recognized_mode(&v), Some(mode));
        s[at] = b'0';
        let available = id.snapshot(&v, &s).unwrap().available_modes;
        assert_eq!(available.len(), 8);
        assert!(!available.contains(&mode), "{mode} at {at}");
        assert_eq!(
            id.mode_blocked_while_hdr(mode),
            matches!(mode, "srgb" | "display_p3" | "black_white")
        );
    }
    for byte in [b'2', b'9', 0x40] {
        v[71] = byte;
        assert_eq!(id.recognized_mode(&v), None);
    }
    v[71] = b'3';
    assert_eq!(id.recognized_mode(&v), Some("fps"));
    assert_eq!(id.resolve_mode_key("premium_color"), None);
    assert_eq!(id.resolve_mode_key("adobe_rgb"), None);
    assert_eq!(id.resolve_mode_key("HDR"), Some("srgb"));
    let mode = id.catalog().iter().find(|s| s.id == "mode").unwrap();
    let Domain::Enum { options } = mode.domain else {
        panic!("mode must be an enum");
    };
    assert_eq!(
        options.iter().map(|&(i, _)| i).collect::<Vec<_>>(),
        [0, 1, 3, 4, 5, 6, 7, 8, 10]
    );
}

#[test]
fn catalog_is_the_mpg322ur_qd_oled_x24_catalog_on_fields_the_mag401qr20_reads_and_all_blocked() {
    let read = read_offsets();
    let catalog: Vec<_> = MAG401QR20.catalog().iter().map(|s| s.id).collect();
    assert_eq!(catalog.len(), 70);
    for (s, &t) in SETTINGS.iter().zip(TARGETS) {
        assert_eq!(
            catalog.contains(&s.id),
            wire_span(t).all(|at| read[at]),
            "{} at {:?}",
            s.id,
            wire_span(t)
        );
    }
    for s in MAG401QR20.catalog() {
        assert_eq!(s.risk, Risk::Blocked, "{}", s.id);
        assert_eq!(s.evidence, Evidence::UiDomain, "{}", s.id);
        assert!(s.notes.is_empty(), "{}", s.id);
    }
    for missing in [
        "hdr_brightness",
        "display_hdr",
        "pixel_shift",
        "ai_light_sensor",
        "optix_scope",
        "pip_x",
    ] {
        assert!(!catalog.contains(&missing), "{missing}");
    }
    for present in ["hdmi_cec", "audio_volume", "rgb_led", "mprt"] {
        assert!(catalog.contains(&present), "{present}");
    }
}

#[test]
fn registry_identifies_the_mag401qr20_by_its_reported_index_only() {
    let id = MAG401QR20;
    let info = id.info();
    assert_eq!((info.key, info.gi_model_index), ("mag401qr20", 153));
    assert_eq!(info.name, "MSI MAG401QR20");
    assert_eq!(info.short_name, "MAG 401QR20");
    assert_eq!(serde_json::to_value(id).unwrap(), info.key);
    assert_eq!(
        info.usb_ids,
        [0x3FA3, 0x3FA4].map(|pid| UsbId {
            vid: 0x1462,
            pid,
            interface: 0,
        })
    );
    assert!(!info.writable && !info.panel_protect);
    assert_eq!(by_gi_index(153).map(|m| m.id), Some(id));
    assert_eq!(by_key("mag401qr20").map(|m| m.id), Some(id));
    assert_eq!(
        by_usb(0x1462, 0x3FA3, 0).map(|m| m.id),
        Some(ModelId::Mpg341cqrQdOledX36)
    );
    assert_eq!(
        by_usb(0x1462, 0x3FA4, 0).map(|m| m.id),
        Some(ModelId::Mpg322urQdOledX24)
    );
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
    v[72] = b'0' + 80;
    v[88] = b'3';
    v[146] = b'1';
    let mut s = status();
    s[95] = b'0';
    let snap = MAG401QR20.snapshot(&v, &s).unwrap();
    assert_eq!(snap.mode, "fps");
    let view = |id: &str| snap.settings.iter().find(|x| x.id == id).unwrap();
    assert_eq!(view("brightness").value, 80);
    assert_eq!(view("gamma").value, 3);
    assert_eq!(view("hdmi_cec").value, 0);
    assert!(!view("hdmi_cec").available);
    assert!(snap.settings.iter().all(|x| !x.writable));
    assert_eq!(snap.settings.len(), MAG401QR20.catalog().len());
}

#[test]
fn reports_are_checked_per_model() {
    let id = MAG401QR20;
    assert_eq!(id.check_values_report(&values()), Ok(()));
    assert_eq!(id.check_status_report(&status()), Ok(()));
    for (other, offset) in [
        (ModelId::Mpg322urQdOledX24, 197),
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
    let mut s = status();
    s[167] = 0;
    s[166] = b'\r';
    assert_eq!(
        id.check_status_report(&s),
        Err(CodecError::MissingTerminator { offset: 167 })
    );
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
    let id = MAG401QR20;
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
        model: ModelId::Mpg322urQdOledX24,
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
    let plan = ModelId::Mpg322urQdOledX24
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
        Err(ImportError::UnknownModel(153))
    );
    assert_eq!(
        import_gi_export(r#"[{"ModelIndex": 153}]"#).unwrap_err(),
        ImportError::UnknownModel(153)
    );
    assert_eq!(id.profile_value_pointer("brightness"), None);
    assert_eq!(id.profile_field_pointer("brightness"), None);
}
