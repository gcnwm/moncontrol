//! The model registry identifies the MPG 322UR QD-OLED X24 and its dispatch matches the mpg322ur_qd_oled_x24 module.

use moncontrol_protocol::error::CodecError;
use moncontrol_protocol::fixtures::mpg322ur_qd_oled_x24;
use moncontrol_protocol::model::{ModelId, by_gi_index, by_usb};
use std::path::PathBuf;

fn report(name: &str) -> Vec<u8> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../research/snapshots").join(name);
    let text = std::fs::read_to_string(path).unwrap();
    let rx = text.lines().rfind(|l| l.starts_with("RX=")).expect("RX line");
    let bytes: Vec<u8> = rx[3..].split('-').map(|h| u8::from_str_radix(h, 16).unwrap()).collect();
    assert_eq!(bytes.len(), 257);
    bytes[1..].to_vec()
}

const MPG322UR_QD_OLED_X24: ModelId = ModelId::Mpg322urQdOledX24;

#[test]
fn mode_alias_resolution_and_srgb_catalog_label() {
    use moncontrol_protocol::catalog::Domain;
    use mpg322ur_qd_oled_x24::Mode;
    assert_eq!(MPG322UR_QD_OLED_X24.picture_modes()[8], "srgb");
    assert_eq!(MPG322UR_QD_OLED_X24.mode_aliases(), &[("hdr", "srgb")]);
    for input in ["srgb", "sRGB", "SRGB", "hdr", "HDR"] {
        assert_eq!(MPG322UR_QD_OLED_X24.resolve_mode_key(input), Some("srgb"), "{input}");
    }
    assert_eq!(MPG322UR_QD_OLED_X24.resolve_mode_key("nope"), None);
    assert_eq!(Mode::from_key("hdr"), None, "internal lookup stays canonical");
    assert_eq!(Mode::from_key("sRGB"), None);
    assert_eq!(Mode::Srgb.index(), 8);
    assert_eq!(Mode::Srgb.app_value(), 8);
    assert_eq!(Mode::from_uart(0x38), Mode::Srgb);
    let Domain::Enum { options } = MPG322UR_QD_OLED_X24.catalog().iter().find(|s| s.id == "mode").unwrap().domain
    else {
        panic!("mode enum");
    };
    assert!(options.contains(&(8, "sRGB")));
}

#[test]
fn registry_lookups() {
    assert_eq!(by_usb(0x1462, 0x3FA4, 0).map(|m| m.id), Some(MPG322UR_QD_OLED_X24));
    assert!(by_usb(0x1462, 0x3FA4, 1).is_none());
    assert_eq!(by_gi_index(142).map(|m| m.id), Some(MPG322UR_QD_OLED_X24));
    assert_eq!(MPG322UR_QD_OLED_X24.picture_modes().len(), 11);
    assert_eq!(MPG322UR_QD_OLED_X24.catalog().len(), mpg322ur_qd_oled_x24::settings::SETTINGS.len());
}

#[test]
fn snapshot_dispatch_matches_mpg322ur_qd_oled_x24() {
    let (v, s) = (report("x24-presence-all-restored-values.txt"), report("x24-presence-all-restored-status.txt"));
    let snap = MPG322UR_QD_OLED_X24.snapshot(&v, &s).unwrap();
    let direct =
        mpg322ur_qd_oled_x24::plan::snapshot(v.as_slice().try_into().unwrap(), s.as_slice().try_into().unwrap())
            .unwrap();
    let key = |x: &moncontrol_protocol::SettingView| (x.id, x.value, x.available, x.writable);
    assert_eq!(snap.settings.iter().map(key).collect::<Vec<_>>(), direct.iter().map(key).collect::<Vec<_>>());
    assert!(snap.available_modes.contains(&snap.mode));
}

#[test]
fn wrong_length_is_rejected() {
    let (v, s) = (report("x24-presence-all-restored-values.txt"), report("x24-presence-all-restored-status.txt"));
    assert_eq!(
        MPG322UR_QD_OLED_X24.snapshot(&v[..255], &s).unwrap_err(),
        CodecError::BadLength { expected: 256, got: 255 }
    );
}

#[test]
fn hdr_disabled_and_parent_gate_metadata_dispatch() {
    // OSD-marked HDR-disabled settings exist in the catalog; others are not marked.
    for id in ["ai_vision", "ai_brightness", "ai_light_sensor", "optix_scope", "sdr_brightness_mode", "pip", "pbp"] {
        assert!(MPG322UR_QD_OLED_X24.disabled_in_hdr(id), "{id}");
        assert!(MPG322UR_QD_OLED_X24.catalog().iter().any(|s| s.id == id), "{id} not catalogued");
    }
    for id in ["brightness", "crosshair", "adaptive_sync", "dsc", "corner_uniformity", "pixel_shift"] {
        assert!(!MPG322UR_QD_OLED_X24.disabled_in_hdr(id), "{id}");
    }
    // The marked set is exactly these catalogued ids (no stale names, nothing extra).
    let marked: Vec<&str> = MPG322UR_QD_OLED_X24
        .catalog()
        .iter()
        .map(|s| s.id)
        .filter(|id| MPG322UR_QD_OLED_X24.disabled_in_hdr(id))
        .collect();
    assert_eq!(marked.len(), 14, "{marked:?}");
    assert_eq!(MPG322UR_QD_OLED_X24.parent_gates("multi_icon_level"), &[("multi_icon_detection", 1)]);
    assert_eq!(MPG322UR_QD_OLED_X24.parent_gates("pip_x"), &[("pip", 1), ("pip_position", 4)]);
    assert!(MPG322UR_QD_OLED_X24.parent_gates("brightness").is_empty());
    for s in MPG322UR_QD_OLED_X24.catalog() {
        for (parent, _) in MPG322UR_QD_OLED_X24.parent_gates(s.id) {
            assert!(MPG322UR_QD_OLED_X24.catalog().iter().any(|x| x.id == *parent), "{} gate parent {parent}", s.id);
        }
    }
}

#[test]
fn recognized_mode_rejects_unknown_mode_bytes() {
    let (mut v, s) = (report("x24-presence-all-restored-values.txt"), report("x24-presence-all-restored-status.txt"));
    assert_eq!(MPG322UR_QD_OLED_X24.recognized_mode(&v), Some("user"));
    // Every known byte names the mode that snapshots and captured profiles report.
    for (i, key) in MPG322UR_QD_OLED_X24.picture_modes().iter().enumerate() {
        v[71] = 0x30 + i as u8;
        assert_eq!(MPG322UR_QD_OLED_X24.recognized_mode(&v), Some(*key));
        assert_eq!(MPG322UR_QD_OLED_X24.capture_profile(&v, &s).unwrap().mode, *key);
    }
    // An unknown byte decodes as Eco, but is not recognized.
    for b in [0xff, 0x00, 0x2f, 0x3b] {
        v[71] = b;
        assert_eq!(MPG322UR_QD_OLED_X24.recognized_mode(&v), None, "{b:#04x}");
        assert_eq!(MPG322UR_QD_OLED_X24.snapshot(&v, &s).unwrap().mode, "eco", "{b:#04x}: the fallback is unchanged");
    }
    assert_eq!(MPG322UR_QD_OLED_X24.recognized_mode(&v[..10]), None, "a short report is not recognized");
}

#[test]
fn every_catalogued_setting_has_a_profile_value_pointer() {
    let (v, s) = (report("x24-presence-all-restored-values.txt"), report("x24-presence-all-restored-status.txt"));
    let p = MPG322UR_QD_OLED_X24.capture_profile(&v, &s).unwrap();
    for setting in MPG322UR_QD_OLED_X24.catalog() {
        let ptr = MPG322UR_QD_OLED_X24.profile_value_pointer(setting.id).unwrap_or_else(|| panic!("{}", setting.id));
        assert!(p.data.pointer(&ptr).is_some_and(|x| x.is_i64() || x.is_u64()), "{} -> {ptr}", setting.id);
    }
    assert_eq!(MPG322UR_QD_OLED_X24.profile_value_pointer("brightness").as_deref(), Some("/cmds/Image.Brightness/0"));
    assert_eq!(MPG322UR_QD_OLED_X24.profile_value_pointer("no_such_setting"), None);
    assert_eq!(MPG322UR_QD_OLED_X24.profile_field_pointer("brightness").as_deref(), Some("/cmds/Image.Brightness"));
    assert_eq!(p.data.pointer("/cmds/Image.Brightness").and_then(|f| f.as_array()).map(Vec::len), Some(3));
    // The pointer names the setting's own value: available settings read back as the snapshot.
    let snap = MPG322UR_QD_OLED_X24.snapshot(&v, &s).unwrap();
    for view in snap.settings.iter().filter(|x| x.available) {
        let ptr = MPG322UR_QD_OLED_X24.profile_value_pointer(view.id).unwrap();
        assert_eq!(p.data.pointer(&ptr).and_then(|x| x.as_i64()), Some(i64::from(view.value)), "{}", view.id);
    }
}

mod reviewed_plans {
    use super::*;
    use moncontrol_protocol::plan::{Change, Confirmation, Context, PlanFingerprint, Refusal, Reviewed};
    use moncontrol_protocol::profiles::{ModeProfile, import_gi_export};

    fn gi_profile(mode: &str) -> ModeProfile {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../research/backup/current_config.txt");
        import_gi_export(&std::fs::read_to_string(path).unwrap())
            .unwrap()
            .into_iter()
            .map(|i| i.profile)
            .find(|p| p.mode == mode)
            .unwrap()
    }

    const SDR: Context = Context { hdr_active: Some(false) };

    fn pair() -> (Vec<u8>, Vec<u8>) {
        (report("x24-presence-all-restored-values.txt"), report("x24-presence-all-restored-status.txt"))
    }

    fn fingerprint_of(v: &[u8], s: &[u8]) -> PlanFingerprint {
        match MPG322UR_QD_OLED_X24.plan_set_with(v, s, SDR, "mprt", 1, Confirmation::None) {
            Err(Refusal::NeedsConfirmation { fingerprint: Some(fp), .. }) => fp,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn fingerprint_display_and_parse() {
        let fp = PlanFingerprint(0x00ab_cdef_0123_4567);
        assert_eq!(fp.to_string(), "00abcdef01234567");
        assert_eq!("00abcdef01234567".parse(), Ok(fp));
        assert_eq!("00ABCDEF01234567".parse(), Ok(fp));
        for bad in [
            "",
            "abc",
            "00abcdef0123456",
            "00abcdef012345678",
            "00abcdef0123456g",
            "+0abcdef01234567",
            " 0abcdef01234567",
        ] {
            assert!(bad.parse::<PlanFingerprint>().is_err(), "{bad:?}");
        }
    }

    #[test]
    fn fingerprint_is_stable_and_tracks_the_plan() {
        let (v, s) = pair();
        let plan = MPG322UR_QD_OLED_X24.plan_set_with(&v, &s, SDR, "mprt", 1, Confirmation::Preview).unwrap();
        assert_eq!(MPG322UR_QD_OLED_X24.plan_fingerprint(&v, &plan), MPG322UR_QD_OLED_X24.plan_fingerprint(&v, &plan));
        assert_eq!(fingerprint_of(&v, &s), MPG322UR_QD_OLED_X24.plan_fingerprint(&v, &plan));
        let mut other = plan.preview().clone();
        other.effects[0].from += 1;
        assert_ne!(MPG322UR_QD_OLED_X24.plan_fingerprint(&v, &plan), MPG322UR_QD_OLED_X24.plan_fingerprint(&v, &other));
        let mut other = plan.preview().clone();
        other.wire_changes[0].to ^= 1;
        assert_ne!(MPG322UR_QD_OLED_X24.plan_fingerprint(&v, &plan), MPG322UR_QD_OLED_X24.plan_fingerprint(&v, &other));
        let mut moved = v.clone();
        moved[71] = 0x30;
        assert_ne!(
            MPG322UR_QD_OLED_X24.plan_fingerprint(&v, &plan),
            MPG322UR_QD_OLED_X24.plan_fingerprint(&moved, &plan)
        );
        moved[71] = 0xff;
        assert_ne!(
            MPG322UR_QD_OLED_X24.plan_fingerprint(&v, &plan),
            MPG322UR_QD_OLED_X24.plan_fingerprint(&moved, &plan)
        );
    }

    #[test]
    fn for_request_table() {
        let r = Reviewed { fingerprint: PlanFingerprint(1), from_mode: None };
        for (confirm, reviewed, apply, want) in [
            (false, None, false, Ok(Confirmation::None)),
            (false, None, true, Ok(Confirmation::None)),
            (true, None, false, Ok(Confirmation::Preview)),
            (true, None, true, Err(Refusal::UnreviewedConfirm)),
            (false, Some(r), true, Ok(Confirmation::Reviewed(r))),
            (true, Some(r), false, Ok(Confirmation::Reviewed(r))),
            (true, Some(r), true, Ok(Confirmation::Reviewed(r))),
        ] {
            assert_eq!(Confirmation::for_request(confirm, reviewed, apply), want, "{confirm} {reviewed:?} {apply}");
        }
    }

    #[test]
    fn plan_set_with_branches() {
        let (v, s) = pair();
        let fp = fingerprint_of(&v, &s);
        let reviewed = |fingerprint, from_mode| Confirmation::Reviewed(Reviewed { fingerprint, from_mode });

        assert!(MPG322UR_QD_OLED_X24.plan_set_with(&v, &s, SDR, "mprt", 1, Confirmation::Preview).is_ok());
        let ok = MPG322UR_QD_OLED_X24.plan_set_with(&v, &s, SDR, "mprt", 1, reviewed(fp, Some("user"))).unwrap();
        assert_eq!(ok.id, "mprt");

        match MPG322UR_QD_OLED_X24.plan_set_with(&v, &s, SDR, "mprt", 1, reviewed(PlanFingerprint(fp.0 ^ 1), None)) {
            Err(Refusal::PlanChanged { id: "mprt", fingerprint, effects, change, from_mode }) => {
                assert_eq!(fingerprint, fp);
                assert!(!effects.is_empty());
                assert_eq!(change, Change::Setting { id: "mprt", from: 0, to: 1 });
                assert_eq!(from_mode, "user");
            }
            other => panic!("{other:?}"),
        }

        let mut moved = v.clone();
        moved[71] = 0x30;
        let now = MPG322UR_QD_OLED_X24.recognized_mode(&moved);
        assert_eq!(
            MPG322UR_QD_OLED_X24.plan_set_with(&moved, &s, SDR, "mprt", 1, reviewed(fp, Some("user"))).unwrap_err(),
            Refusal::ModeChanged { expected: "user", found: now }
        );
        moved[71] = 0xff;
        assert_eq!(
            MPG322UR_QD_OLED_X24.plan_set_with(&moved, &s, SDR, "mprt", 1, reviewed(fp, Some("user"))).unwrap_err(),
            Refusal::ModeChanged { expected: "user", found: None }
        );
        moved[71] = 0x32;
        let r = MPG322UR_QD_OLED_X24.plan_set_with(&moved, &s, SDR, "mprt", 1, reviewed(fp, None));
        assert!(matches!(r, Err(Refusal::PlanChanged { .. })), "{r:?}");
    }

    #[test]
    fn no_change_and_other_refusals_pass_through() {
        let (v, s) = pair();
        let cur = MPG322UR_QD_OLED_X24
            .snapshot(&v, &s)
            .unwrap()
            .settings
            .iter()
            .find(|x| x.id == "brightness")
            .unwrap()
            .value;
        let reviewed = Confirmation::Reviewed(Reviewed { fingerprint: PlanFingerprint(0), from_mode: None });
        let p = MPG322UR_QD_OLED_X24.plan_set_with(&v, &s, SDR, "brightness", cur, reviewed).unwrap();
        assert!(p.wire_changes.is_empty());
        assert!(matches!(
            MPG322UR_QD_OLED_X24.plan_set_with(&v, &s, SDR, "brightness", 101, Confirmation::None),
            Err(Refusal::OutOfDomain { .. })
        ));
        assert!(matches!(
            MPG322UR_QD_OLED_X24.plan_set_with(
                &v,
                &s,
                Context { hdr_active: Some(true) },
                "mprt",
                1,
                Confirmation::None
            ),
            Err(Refusal::HdrUnknown)
        ));
    }

    fn brightness(v: &[u8], s: &[u8]) -> i32 {
        MPG322UR_QD_OLED_X24.snapshot(v, s).unwrap().settings.iter().find(|x| x.id == "brightness").unwrap().value
    }

    #[test]
    fn needs_confirmation_carries_the_change_and_starting_mode() {
        let (v, s) = pair();
        match MPG322UR_QD_OLED_X24.plan_set_with(&v, &s, SDR, "mprt", 1, Confirmation::None) {
            Err(Refusal::NeedsConfirmation { id: "mprt", change, from_mode, fingerprint: Some(_), effects }) => {
                assert_eq!(change, Some(Change::Setting { id: "mprt", from: 0, to: 1 }));
                assert_eq!(from_mode, Some("user"));
                assert!(!effects.is_empty());
            }
            other => panic!("{other:?}"),
        }
        let fps = gi_profile("fps");
        match MPG322UR_QD_OLED_X24.plan_switch_mode_with(&v, &s, SDR, &fps, Confirmation::None) {
            Err(Refusal::NeedsConfirmation { id: "mode", change, from_mode, fingerprint: Some(_), .. }) => {
                assert_eq!(change, Some(Change::Mode { from: "user", to: "fps" }));
                assert_eq!(from_mode, Some("user"));
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn an_unrecognized_mode_byte_yields_no_fingerprint() {
        let (v, s) = pair();
        let mut unknown = v.clone();
        unknown[71] = 0xff;
        assert_eq!(MPG322UR_QD_OLED_X24.recognized_mode(&unknown), None);
        let fps = gi_profile("fps");
        // An unknown byte re-encodes to a known one, so an ordinary set is already refused by the
        // protected-field review before any fingerprint is issued.
        assert!(matches!(
            MPG322UR_QD_OLED_X24.plan_set_with(&unknown, &s, SDR, "mprt", 1, Confirmation::None),
            Err(Refusal::ProtectedFieldTouched { offset: 71, .. })
        ));
        assert_eq!(
            MPG322UR_QD_OLED_X24.plan_set_with(&unknown, &s, SDR, "mprt", 1, Confirmation::Preview).unwrap_err(),
            Refusal::StartingModeUnknown
        );
        for c in [Confirmation::None, Confirmation::Preview] {
            assert_eq!(
                MPG322UR_QD_OLED_X24.plan_switch_mode_with(&unknown, &s, SDR, &fps, c).unwrap_err(),
                Refusal::StartingModeUnknown,
                "{c:?}"
            );
        }
        let any = Reviewed { fingerprint: PlanFingerprint(1), from_mode: None };
        assert_eq!(
            MPG322UR_QD_OLED_X24.plan_set_with(&unknown, &s, SDR, "mprt", 1, Confirmation::Reviewed(any)).unwrap_err(),
            Refusal::StartingModeUnknown
        );
        let plain = MPG322UR_QD_OLED_X24.plan_set_with(
            &unknown,
            &s,
            SDR,
            "brightness",
            brightness(&v, &s) - 1,
            Confirmation::None,
        );
        assert!(!matches!(plain, Err(Refusal::StartingModeUnknown)), "{plain:?}");
    }

    #[test]
    fn a_reviewed_switch_must_name_its_starting_mode() {
        let (v, s) = pair();
        let fps = gi_profile("fps");
        let fp = match MPG322UR_QD_OLED_X24.plan_switch_mode_with(&v, &s, SDR, &fps, Confirmation::None) {
            Err(Refusal::NeedsConfirmation { fingerprint: Some(fp), .. }) => fp,
            other => panic!("{other:?}"),
        };
        let nameless = Confirmation::Reviewed(Reviewed { fingerprint: fp, from_mode: None });
        assert_eq!(
            MPG322UR_QD_OLED_X24.plan_switch_mode_with(&v, &s, SDR, &fps, nameless).unwrap_err(),
            Refusal::StartingModeUnknown
        );
        let named = Confirmation::Reviewed(Reviewed { fingerprint: fp, from_mode: Some("user") });
        assert_eq!(
            MPG322UR_QD_OLED_X24.plan_switch_mode_with(&v, &s, SDR, &fps, named).unwrap().change,
            Change::Mode { from: "user", to: "fps" }
        );
    }

    #[test]
    fn a_moved_value_is_reported_as_the_new_change() {
        let (v, s) = pair();
        let (old, new) = (brightness(&v, &s), brightness(&v, &s) - 1);
        let fp = {
            let plan =
                MPG322UR_QD_OLED_X24.plan_set_with(&v, &s, SDR, "brightness", new, Confirmation::Preview).unwrap();
            assert_eq!(plan.change, Change::Setting { id: "brightness", from: old, to: new });
            MPG322UR_QD_OLED_X24.plan_fingerprint(&v, &plan)
        };
        let moved = MPG322UR_QD_OLED_X24.plan_set_with(&v, &s, SDR, "brightness", 20, Confirmation::Preview).unwrap();
        let moved_values = moved.expected_values().to_vec();
        assert_eq!(brightness(&moved_values, &s), 20);
        let reviewed = Confirmation::Reviewed(Reviewed { fingerprint: fp, from_mode: Some("user") });
        match MPG322UR_QD_OLED_X24.plan_set_with(&moved_values, &s, SDR, "brightness", new, reviewed) {
            Err(Refusal::PlanChanged { change, from_mode, fingerprint, .. }) => {
                assert_eq!(change, Change::Setting { id: "brightness", from: 20, to: new });
                assert_eq!(from_mode, "user");
                assert_ne!(fingerprint, fp);
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn the_fingerprint_covers_the_change() {
        let (v, s) = pair();
        let plan = MPG322UR_QD_OLED_X24.plan_set_with(&v, &s, SDR, "mprt", 1, Confirmation::Preview).unwrap();
        let mut other = plan.preview().clone();
        let Change::Setting { from, .. } = &mut other.change else { panic!("{:?}", other.change) };
        *from += 1;
        assert_ne!(MPG322UR_QD_OLED_X24.plan_fingerprint(&v, &plan), MPG322UR_QD_OLED_X24.plan_fingerprint(&v, &other));
        let mut mode = plan.preview().clone();
        mode.change = Change::Mode { from: "user", to: "fps" };
        assert_ne!(MPG322UR_QD_OLED_X24.plan_fingerprint(&v, &plan), MPG322UR_QD_OLED_X24.plan_fingerprint(&v, &mode));
    }
}

/// Titles read as series, model, suffix; the panel type stays out, and no two models look the same.
#[test]
fn short_names_are_series_model_suffix() {
    let mut seen = std::collections::HashSet::new();
    for info in moncontrol_protocol::model::MODELS {
        let short = info.short_name;
        let (series, model) = short.split_once(' ').unwrap_or_else(|| panic!("{short}: no series"));
        assert!(["MPG", "MAG", "MEG", "PAG", "AG"].contains(&series), "{short}");
        assert!(!short.contains("OLED") && !model.is_empty(), "{short}");
        assert!(seen.insert(short), "{short} names two models");
    }
    let short = |id: ModelId| id.info().short_name;
    assert_eq!(short(ModelId::Mpg322urQdOledX24), "MPG 322UR X24");
}
