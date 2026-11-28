//! The model registry identifies the MPG322UR X24 and its dispatch matches the mpg322ur_x24 module.

use moncontrol_protocol::error::CodecError;
use moncontrol_protocol::model::{by_gi_index, by_usb, ModelId};
use moncontrol_protocol::models::mpg322ur_x24;
use std::path::PathBuf;

fn report(name: &str) -> Vec<u8> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../research/snapshots").join(name);
    let text = std::fs::read_to_string(path).unwrap();
    let rx = text.lines().rfind(|l| l.starts_with("RX=")).expect("RX line");
    let bytes: Vec<u8> = rx[3..].split('-').map(|h| u8::from_str_radix(h, 16).unwrap()).collect();
    assert_eq!(bytes.len(), 257);
    bytes[1..].to_vec()
}

const MPG322UR_X24: ModelId = ModelId::Mpg322urQdOledX24;

#[test]
fn registry_lookups() {
    assert_eq!(by_usb(0x1462, 0x3FA4, 0).map(|m| m.id), Some(MPG322UR_X24));
    assert!(by_usb(0x1462, 0x3FA4, 1).is_none());
    assert_eq!(by_gi_index(142).map(|m| m.id), Some(MPG322UR_X24));
    assert_eq!(MPG322UR_X24.picture_modes().len(), 11);
    assert_eq!(MPG322UR_X24.catalog().len(), mpg322ur_x24::settings::SETTINGS.len());
}

#[test]
fn snapshot_dispatch_matches_mpg322ur_x24() {
    let (v, s) = (report("x24-presence-all-restored-values.txt"), report("x24-presence-all-restored-status.txt"));
    let snap = MPG322UR_X24.snapshot(&v, &s).unwrap();
    let direct = mpg322ur_x24::plan::snapshot(v.as_slice().try_into().unwrap(), s.as_slice().try_into().unwrap()).unwrap();
    let key = |x: &moncontrol_protocol::SettingView| (x.id, x.value, x.available, x.writable);
    assert_eq!(snap.settings.iter().map(key).collect::<Vec<_>>(), direct.iter().map(key).collect::<Vec<_>>());
    assert!(snap.available_modes.contains(&snap.mode));
}

#[test]
fn wrong_length_is_rejected() {
    let (v, s) = (report("x24-presence-all-restored-values.txt"), report("x24-presence-all-restored-status.txt"));
    assert_eq!(MPG322UR_X24.snapshot(&v[..255], &s).unwrap_err(), CodecError::BadLength { expected: 256, got: 255 });
}

#[test]
fn hdr_disabled_and_parent_gate_metadata_dispatch() {
    // OSD-marked HDR-disabled settings exist in the catalog; others are not marked.
    for id in ["ai_vision", "ai_brightness", "ai_light_sensor", "optix_scope", "sdr_brightness_mode", "pip", "pbp"] {
        assert!(MPG322UR_X24.disabled_in_hdr(id), "{id}");
        assert!(MPG322UR_X24.catalog().iter().any(|s| s.id == id), "{id} not catalogued");
    }
    for id in ["brightness", "crosshair", "adaptive_sync", "dsc", "corner_uniformity", "pixel_shift"] {
        assert!(!MPG322UR_X24.disabled_in_hdr(id), "{id}");
    }
    // The marked set is exactly these catalogued ids (no stale names, nothing extra).
    let marked: Vec<&str> = MPG322UR_X24.catalog().iter().map(|s| s.id).filter(|id| MPG322UR_X24.disabled_in_hdr(id)).collect();
    assert_eq!(marked.len(), 14, "{marked:?}");
    assert_eq!(MPG322UR_X24.parent_gates("multi_icon_level"), &[("multi_icon_detection", 1)]);
    assert_eq!(MPG322UR_X24.parent_gates("pip_x"), &[("pip", 1), ("pip_position", 4)]);
    assert!(MPG322UR_X24.parent_gates("brightness").is_empty());
    for s in MPG322UR_X24.catalog() {
        for (parent, _) in MPG322UR_X24.parent_gates(s.id) {
            assert!(MPG322UR_X24.catalog().iter().any(|x| x.id == *parent), "{} gate parent {parent}", s.id);
        }
    }
}

#[test]
fn recognized_mode_rejects_unknown_mode_bytes() {
    let (mut v, s) = (report("x24-presence-all-restored-values.txt"), report("x24-presence-all-restored-status.txt"));
    assert_eq!(MPG322UR_X24.recognized_mode(&v), Some("user"));
    // Every known byte names the mode that snapshots and captured profiles report.
    for (i, key) in MPG322UR_X24.picture_modes().iter().enumerate() {
        v[71] = 0x30 + i as u8;
        assert_eq!(MPG322UR_X24.recognized_mode(&v), Some(*key));
        assert_eq!(MPG322UR_X24.capture_profile(&v, &s).unwrap().mode, *key);
    }
    // An unknown byte decodes as Eco, but is not recognized.
    for b in [0xff, 0x00, 0x2f, 0x3b] {
        v[71] = b;
        assert_eq!(MPG322UR_X24.recognized_mode(&v), None, "{b:#04x}");
        assert_eq!(MPG322UR_X24.snapshot(&v, &s).unwrap().mode, "eco", "{b:#04x}: the fallback is unchanged");
    }
    assert_eq!(MPG322UR_X24.recognized_mode(&v[..10]), None, "a short report is not recognized");
}

#[test]
fn every_catalogued_setting_has_a_profile_value_pointer() {
    let (v, s) = (report("x24-presence-all-restored-values.txt"), report("x24-presence-all-restored-status.txt"));
    let p = MPG322UR_X24.capture_profile(&v, &s).unwrap();
    for setting in MPG322UR_X24.catalog() {
        let ptr = MPG322UR_X24.profile_value_pointer(setting.id).unwrap_or_else(|| panic!("{}", setting.id));
        assert!(p.data.pointer(&ptr).is_some_and(|x| x.is_i64() || x.is_u64()), "{} -> {ptr}", setting.id);
    }
    assert_eq!(MPG322UR_X24.profile_value_pointer("brightness").as_deref(), Some("/cmds/Image.Brightness/0"));
    assert_eq!(MPG322UR_X24.profile_value_pointer("no_such_setting"), None);
    assert_eq!(MPG322UR_X24.profile_field_pointer("brightness").as_deref(), Some("/cmds/Image.Brightness"));
    assert_eq!(p.data.pointer("/cmds/Image.Brightness").and_then(|f| f.as_array()).map(Vec::len), Some(3));
    // The pointer names the setting's own value: available settings read back as the snapshot.
    let snap = MPG322UR_X24.snapshot(&v, &s).unwrap();
    for view in snap.settings.iter().filter(|x| x.available) {
        let ptr = MPG322UR_X24.profile_value_pointer(view.id).unwrap();
        assert_eq!(p.data.pointer(&ptr).and_then(|x| x.as_i64()), Some(i64::from(view.value)), "{}", view.id);
    }
}

