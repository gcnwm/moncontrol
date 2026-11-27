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
