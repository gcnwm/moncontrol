//! Safety properties of the write planner, checked on real captured device states.

use std::path::PathBuf;
use moncontrol_protocol::catalog::{Domain, Risk};
use moncontrol_protocol::models::mpg322ur_x24::plan::{plan_set, snapshot, verify, PROTECTED_OFFSETS};
use moncontrol_protocol::models::mpg322ur_x24::{settings::SETTINGS, Payload};
use moncontrol_protocol::plan::{Context, Refusal};

fn research() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../research")
}

fn report(name: &str) -> Payload {
    let text = std::fs::read_to_string(research().join(name)).unwrap();
    let rx = text.lines().rfind(|l| l.starts_with("RX=")).expect("RX line");
    let bytes: Vec<u8> = rx[3..].split('-').map(|h| u8::from_str_radix(h, 16).unwrap()).collect();
    assert_eq!(bytes.len(), 257);
    bytes[1..].try_into().unwrap()
}

fn pair(base: &str) -> (Payload, Payload) {
    (report(&format!("{base}-values.txt")), report(&format!("{base}-status.txt")))
}

const SDR: Context = Context { hdr_active: Some(false) };

fn candidates(d: &Domain) -> Vec<i32> {
    match *d {
        Domain::Bool => vec![0, 1],
        Domain::Range { min, max } => vec![min, (min + max) / 2, max],
        Domain::Enum { options } => options.iter().map(|(v, _)| *v).collect(),
        Domain::Position { max } => vec![0, max / 2, max],
        Domain::Color => vec![0, 128, 255],
    }
}

#[test]
fn every_planned_write_never_touches_protected_bytes() {
    let mut planned = 0;
    for base in ["x24-presence-all-restored", "x24-pip-on", "x24-dsc-on", "x24-ai-light-sensor-on", "x24-screen-size-1610"] {
        let (v, s) = pair(base);
        for st in SETTINGS.iter().filter(|s| s.risk != Risk::Blocked) {
            for val in candidates(&st.domain) {
                match plan_set(&v, &s, SDR, st.id, val, true) {
                    Ok(plan) => {
                        planned += 1;
                        for &(off, name) in PROTECTED_OFFSETS {
                            let sent = plan.payload[off];
                            assert!(sent == 0xFF || sent == v[off], "{base} {}={val} changes {name}", st.id);
                        }
                        // Verification of a perfect device echo must succeed.
                        assert!(verify(&plan, &plan.expected_values).is_empty());
                    }
                    Err(Refusal::NotAvailable { .. })
                    | Err(Refusal::PreliminaryWriteRequired)
                    | Err(Refusal::ProtectedFieldTouched { .. }) => {}
                    Err(e) => panic!("{base} {}={val}: unexpected refusal {e}", st.id),
                }
            }
        }
    }
    assert!(planned > 500, "only {planned} plans");
}

#[test]
fn safe_settings_change_only_their_own_bytes() {
    let (v, s) = pair("x24-presence-all-restored");
    for st in SETTINGS.iter().filter(|s| s.risk == Risk::Safe) {
        for val in candidates(&st.domain) {
            let Ok(plan) = plan_set(&v, &s, SDR, st.id, val, false) else { continue };
            assert!(plan.effects.is_empty(), "{}={val} has effects {:?}", st.id, plan.effects);
            // Multi-byte fields (positions / colours) span up to 4 consecutive bytes.
            if let Some(first) = plan.wire_changes.first() {
                let last = plan.wire_changes.last().unwrap();
                assert!(last.offset - first.offset < 4, "{}={val} touches {:?}", st.id, plan.wire_changes);
            }
        }
    }
}

#[test]
fn noop_write_is_byte_identical_to_device_for_written_fields() {
    let (v, s) = pair("x24-presence-all-restored");
    let plan = plan_set(&v, &s, SDR, "brightness", snapshot(&v, &s).unwrap()
        .iter().find(|x| x.id == "brightness").unwrap().value, false).unwrap();
    assert!(plan.wire_changes.is_empty(), "{:?}", plan.wire_changes);
}

#[test]
fn brightness_write_matches_known_device_behaviour() {
    let (v, s) = pair("x24-presence-all-restored");
    let plan = plan_set(&v, &s, SDR, "brightness", 69, false).unwrap();
    assert_eq!(plan.wire_changes.len(), 1);
    assert_eq!(plan.wire_changes[0].offset, 72);
    assert_eq!(plan.wire_changes[0].to, 0x30 + 69);
}

#[test]
fn blocked_and_invalid_requests_are_refused() {
    let (v, s) = pair("x24-presence-all-restored");
    for id in ["input_source", "type_c_pd_charge", "kvm_upstream", "pbp", "presence_sensing", "mode"] {
        assert!(matches!(plan_set(&v, &s, SDR, id, 1, true), Err(Refusal::Blocked { .. })), "{id}");
    }
    assert!(matches!(plan_set(&v, &s, SDR, "nope", 1, true), Err(Refusal::UnknownSetting { .. })));
    assert!(matches!(plan_set(&v, &s, SDR, "brightness", 101, true), Err(Refusal::OutOfDomain { .. })));
    assert!(matches!(plan_set(&v, &s, SDR, "screen_size", 3, true), Err(Refusal::OutOfDomain { .. })));
    assert!(matches!(plan_set(&v, &s, SDR, "display_hdr", 3, true), Err(Refusal::OutOfDomain { .. })));
    assert!(matches!(plan_set(&v, &s, SDR, "gamma", -1, true), Err(Refusal::OutOfDomain { .. })));
}

#[test]
fn hdr_unknown_or_active_refuses_writes() {
    let (v, s) = pair("x24-presence-all-restored");
    let unknown = Context { hdr_active: None };
    assert!(matches!(plan_set(&v, &s, unknown, "brightness", 50, false), Err(Refusal::HdrActive)));
    let (hv, hs) = pair("x24-hdr-on");
    // Even if the caller claims SDR, the availability report says HDR.
    assert!(matches!(plan_set(&hv, &hs, SDR, "brightness", 50, false), Err(Refusal::HdrActive)));
}

#[test]
fn side_effects_require_confirmation_and_are_reported() {
    let (v, s) = pair("x24-presence-all-restored");
    match plan_set(&v, &s, SDR, "mprt", 1, false) {
        Err(Refusal::NeedsConfirmation { effects, .. }) => {
            assert!(effects.iter().any(|e| e.id == "adaptive_sync" && e.from == 1 && e.to == 0), "{effects:?}");
        }
        other => panic!("{other:?}"),
    }
    let plan = plan_set(&v, &s, SDR, "mprt", 1, true).unwrap();
    let offs: Vec<usize> = plan.wire_changes.iter().map(|c| c.offset).collect();
    assert_eq!(offs, vec![34, 40]);
}

#[test]
fn disabled_fields_are_refused_not_silently_dropped() {
    // AI Light Sensor on disables Contrast in the availability report.
    let (v, s) = pair("x24-ai-light-sensor-on");
    assert!(matches!(plan_set(&v, &s, SDR, "contrast", 50, true), Err(Refusal::NotAvailable { .. })));
}

#[test]
fn verify_detects_device_disagreement() {
    let (v, s) = pair("x24-presence-all-restored");
    let plan = plan_set(&v, &s, SDR, "gamma", 4, false).unwrap();
    // Device ignored the write: still reports the old values.
    assert_eq!(verify(&plan, &v), vec![88]);
}

#[test]
fn snapshot_exposes_ui_values() {
    let (v, s) = pair("x24-presence-all-restored");
    let snap = snapshot(&v, &s).unwrap();
    let corner = snap.iter().find(|x| x.id == "corner_uniformity").unwrap();
    assert_eq!(corner.ui_value, corner.value + 1);
    assert!(snap.iter().filter(|x| x.group == "blocked").all(|x| !x.writable));
}

fn imported_profiles() -> Vec<moncontrol_protocol::profiles::ModeProfile> {
    let text = std::fs::read_to_string(research().join("backup/current_config.txt")).unwrap();
    moncontrol_protocol::profiles::import_gi_export(&text).unwrap().into_iter().map(|i| i.profile).collect()
}

#[test]
fn mode_switch_only_touches_catalogued_bytes_and_mode() {
    use moncontrol_protocol::model::ModelId;
    use moncontrol_protocol::models::mpg322ur_x24::{load_state, plan::MODE_OFFSET, Mode};
    use std::collections::BTreeSet;
    const MPG322UR_X24: ModelId = ModelId::Mpg322urQdOledX24;

    let (v, s) = pair("x24-presence-all-restored");
    // Every byte some single catalogued, non-blocked write may change, plus the mode byte.
    let mut allowed: BTreeSet<usize> = BTreeSet::from([MODE_OFFSET]);
    for st in SETTINGS.iter().filter(|s| s.risk != Risk::Blocked) {
        for val in candidates(&st.domain) {
            if let Ok(plan) = plan_set(&v, &s, SDR, st.id, val, true) {
                allowed.extend(plan.wire_changes.iter().map(|c| c.offset));
            }
        }
    }

    let (_, modes) = load_state(&v, &s).unwrap();
    let mut switched = 0;
    for target in imported_profiles() {
        let mode = Mode::from_key(target.mode).unwrap();
        if !modes.get(mode) || !mode.allowed_while_hdr() {
            assert!(matches!(MPG322UR_X24.plan_switch_mode(&v, &s, SDR, &target, true), Err(Refusal::ModeUnavailable { .. })), "{}", target.mode);
            continue;
        }
        match MPG322UR_X24.plan_switch_mode(&v, &s, SDR, &target, true) {
            Ok(plan) => {
                switched += 1;
                assert_eq!(plan.payload[MODE_OFFSET], 0x30 + mode.index() as u8, "{}", target.mode);
                for ch in &plan.wire_changes {
                    assert!(
                        ch.offset == MODE_OFFSET || PROTECTED_OFFSETS.iter().all(|(o, _)| *o != ch.offset),
                        "{} touches protected offset {}", target.mode, ch.offset
                    );
                    assert!(allowed.contains(&ch.offset), "{} touches uncatalogued offset {}", target.mode, ch.offset);
                }
                assert!(MPG322UR_X24.verify(&plan, &plan.expected_values).is_empty());
            }
            Err(Refusal::PreliminaryWriteRequired) => {}
            Err(e) => panic!("{}: unexpected refusal {e}", target.mode),
        }
        match MPG322UR_X24.plan_switch_mode(&v, &s, SDR, &target, false) {
            Err(Refusal::NeedsConfirmation { id: "mode", .. }) | Err(Refusal::PreliminaryWriteRequired) => {}
            other => panic!("{}: switching without confirmation must be refused, got {other:?}", target.mode),
        }
    }
    assert!(switched > 0, "no mode could be switched");

    let (hv, hs) = pair("x24-hdr-on");
    let user = imported_profiles().into_iter().find(|p| p.mode == "user").unwrap();
    assert!(matches!(MPG322UR_X24.plan_switch_mode(&hv, &hs, SDR, &user, true), Err(Refusal::HdrActive)));
}

#[test]
fn mode_switch_enforces_catalog_domains() {
    use moncontrol_protocol::model::ModelId;
    use serde_json::json;
    const MPG322UR_X24: ModelId = ModelId::Mpg322urQdOledX24;

    let (v, s) = pair("x24-presence-all-restored");
    let fps = imported_profiles().into_iter().find(|p| p.mode == "fps").unwrap();
    assert_eq!(fps.data["cmds"]["Image.SixAxisColorG"][0], 90);

    // 1. Real FPS preset (SixAxisG = 90) switches cleanly; 90 is allowed and 91 is refused.
    let plan = MPG322UR_X24.plan_switch_mode(&v, &s, SDR, &fps, true).unwrap();
    assert_eq!(plan.payload[83], 0x30 + 90);
    assert!(plan_set(&v, &s, SDR, "six_axis_g", 90, false).is_ok());
    assert_eq!(plan_set(&v, &s, SDR, "six_axis_g", 91, false).unwrap_err(), Refusal::OutOfDomain { id: "six_axis_g", value: 91 });

    // 2. Tampered FPS profiles with out-of-domain enabled fields are refused, including fields
    // that only become enabled after update_all_behavior clears an interlock.
    for (path, val, expected_id) in [
        ("Image.Brightness", 101, "brightness"),
        ("Image.ScreenSize", 3, "screen_size"),
    ] {
        let mut tampered = fps.clone();
        tampered.data["cmds"][path] = json!([val, true, true]);
        match MPG322UR_X24.plan_switch_mode(&v, &s, SDR, &tampered, true) {
            Err(err) => assert_eq!(err, Refusal::OutOfDomain { id: expected_id, value: val }, "{path}={val}"),
            Ok(_) => panic!("{path}={val} must be refused"),
        }
    }
    let (av, as_) = pair("x24-ai-light-sensor-on");
    let mut user_bad_contrast = imported_profiles().into_iter().find(|p| p.mode == "user").unwrap();
    user_bad_contrast.data["cmds"]["Image.Contrast"] = json!([101, true, true]);
    match MPG322UR_X24.plan_switch_mode(&av, &as_, SDR, &user_bad_contrast, true) {
        Err(err) => assert_eq!(err, Refusal::OutOfDomain { id: "contrast", value: 101 }),
        Ok(_) => panic!("post-interlock out-of-domain contrast must be refused"),
    }

    // 3. Disabled DisplayHDR = [3, false, true] in SDR mode switches cleanly without touching offset 37.
    let mut disabled_hdr = fps.clone();
    disabled_hdr.data["cmds"]["Image.DisplayHDR"] = json!([3, false, true]);
    let plan = MPG322UR_X24.plan_switch_mode(&v, &s, SDR, &disabled_hdr, true).unwrap();
    assert_eq!(plan.payload[37], 0xFF);
    assert!(plan.wire_changes.iter().all(|c| c.offset != 37), "{:?}", plan.wire_changes);
}
