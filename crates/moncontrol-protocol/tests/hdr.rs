//! Writes while HDR is on: conformance with the Gaming Intelligence capture and the HDR rules.

use moncontrol_protocol::catalog::{Domain, Risk};
use moncontrol_protocol::fixtures::mpg322ur_qd_oled_x24::Payload;
use moncontrol_protocol::fixtures::mpg322ur_qd_oled_x24::codec::{VALUES_HEADER, status_item_enabled};
use moncontrol_protocol::fixtures::mpg322ur_qd_oled_x24::plan::{MODE_OFFSET, PROTECTED_OFFSETS, verify};
use moncontrol_protocol::fixtures::mpg322ur_qd_oled_x24::settings::{SETTINGS, find, wire_span};
use moncontrol_protocol::model::ModelId;
use moncontrol_protocol::plan::{Change, Context, Refusal};
use moncontrol_protocol::profiles::ModeProfile;
use std::collections::BTreeMap;
use std::ops::Range;
use std::path::PathBuf;

const MPG322UR_QD_OLED_X24: ModelId = ModelId::Mpg322urQdOledX24;
const HDR: Context = Context { hdr_active: Some(true) };
const SDR: Context = Context { hdr_active: Some(false) };
const HDR_FIXTURES: [&str; 5] =
    ["x24-hdr-on", "x24-hdr-second-on", "x24-hdr-brightness99", "x24-hdr-peak1000", "x24-hdr-eotf-boost"];

const DISPLAY_HDR_OFFSET: usize = 37;
const EOTF_BOOST: u8 = b'2';

fn research() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../research")
}

fn report(name: &str) -> Payload {
    let text = std::fs::read_to_string(research().join("snapshots").join(name)).unwrap();
    let rx = text.lines().rfind(|l| l.starts_with("RX=")).expect("RX line");
    let bytes: Vec<u8> = rx[3..].split('-').map(|h| u8::from_str_radix(h, 16).unwrap()).collect();
    assert_eq!(bytes.len(), 257);
    bytes[1..].try_into().unwrap()
}

fn pair(base: &str) -> (Payload, Payload) {
    (report(&format!("{base}-values.txt")), report(&format!("{base}-status.txt")))
}

fn unhex(hex: &str) -> Payload {
    let bytes: Vec<u8> = (2..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
    bytes.try_into().unwrap()
}

/// Every record of the GI capture that carries a full report, by call number.
fn capture() -> BTreeMap<u64, Payload> {
    let text =
        std::fs::read_to_string(research().join("captures/hdr-live-2026-11-09/msi-hdr-admin-capture.jsonl")).unwrap();
    let mut calls = BTreeMap::new();
    for line in text.lines() {
        let v: serde_json::Value = serde_json::from_str(line).unwrap();
        let p = &v["message"]["payload"];
        if let (Some(call), Some(hex)) = (p["call"].as_u64(), p["hex"].as_str())
            && hex.len() == 514
        {
            calls.insert(call, unhex(hex));
        }
    }
    calls
}

fn candidates(d: &Domain) -> Vec<i32> {
    match *d {
        Domain::Bool => vec![0, 1],
        Domain::Range { min, max } => vec![min, (min + max) / 2, max],
        Domain::Enum { options } => options.iter().map(|(v, _)| *v).collect(),
        Domain::Position { max } => vec![0, max / 2, max],
        Domain::Numeric => panic!("no unbounded numbers in the write catalog"),
        Domain::Color => vec![0, 128, 255],
    }
}

fn span_of(id: &str) -> Range<usize> {
    wire_span(find(id).unwrap().1)
}

const CUSTOM_RGB: [&str; 3] = ["color_r", "color_g", "color_b"];

/// What a write of a setting may change besides itself: the values and the availability the
/// rules of `behavior.rs` (`update_behavior`) set for it, restricted to catalogued settings.
const INTERLOCKS: &[(&str, &[&str])] = &[
    ("adaptive_sync", &["mprt", "optix_scope", "pip", "screen_size", "dsc", "hdmi_cec"]),
    ("mprt", &["adaptive_sync"]),
    ("optix_scope", &["adaptive_sync", "pip", "screen_size", "dsc", "hdmi_cec"]),
    ("pip", &["adaptive_sync", "optix_scope", "screen_size", "dsc", "hdmi_cec", "display_hdr", "ai_vision"]),
    ("dsc", &["pip", "screen_size", "hdmi_cec", "display_hdr"]),
    ("screen_size", &["pip", "adaptive_sync", "optix_scope", "dsc", "hdmi_cec"]),
    ("ai_brightness", &["brightness", "adaptive_dim"]),
    ("ai_light_sensor", &["contrast", "color_temperature", "low_blue_light"]),
];

fn interlocks(id: &str) -> &'static [&'static str] {
    INTERLOCKS.iter().find(|(i, _)| *i == id).map_or(&[], |(_, l)| *l)
}

fn hdr_disabled_offsets() -> Vec<usize> {
    let mut offs = vec![21, 28, 29, 30, 31, 35, 36, 72, 73, 76, 174];
    offs.extend(80..=88);
    offs
}

fn imported_profiles() -> Vec<ModeProfile> {
    let text = std::fs::read_to_string(research().join("backup/current_config.txt")).unwrap();
    moncontrol_protocol::profiles::import_gi_export(&text).unwrap().into_iter().map(|i| i.profile).collect()
}

#[test]
fn gi_capture_conformance() {
    let calls = capture();
    let status_header = b"5b00<1";
    let statuses: Vec<&Payload> = calls.values().filter(|p| &p[..6] == status_header).collect();
    assert!(statuses.len() >= 4, "{} status reads", statuses.len());
    assert!(statuses.iter().all(|s| **s == *statuses[0]), "captured status reads differ");
    let status = *statuses[0];

    let (hv, hs) = pair("x24-hdr-on");
    assert_eq!(calls[&8], hv);
    assert_eq!(calls[&12], hs);
    assert_eq!(status, hs);

    for (name, values, id, value, sent) in [
        ("call 50", 45, "hdr_brightness", 100, 50),
        ("call 87", 81, "display_hdr", 1, 87),
        ("call 139", 134, "display_hdr", 2, 139),
    ] {
        let plan = moncontrol_protocol::ModelId::Mpg322urQdOledX24
            .plan_set_with(&calls[&values], &status, HDR, id, value, moncontrol_protocol::plan::Confirmation::None)
            .unwrap_or_else(|e| panic!("{name}: {e}"));
        let gi = &calls[&sent];
        assert_eq!(plan.payload(), gi.as_slice(), "{name}");
    }

    // The last values read before call 615 (GI's own writes send offset 72 as 0xFF in HDR).
    let (call, before) = calls
        .range(..615)
        .rev()
        .find(|(_, p)| &p[..6] == VALUES_HEADER && p[72] != 0xFF)
        .map(|(n, p)| (*n, *p))
        .unwrap();
    assert_eq!(call, 609);
    let plan = moncontrol_protocol::ModelId::Mpg322urQdOledX24
        .plan_set_with(&before, &status, HDR, "display_hdr", 0, moncontrol_protocol::plan::Confirmation::None)
        .unwrap();
    let gi = &calls[&615];
    let diff: Vec<(usize, u8, u8, u8)> =
        (0..256).filter(|&i| plan.payload()[i] != gi[i]).map(|i| (i, plan.payload()[i], gi[i], before[i])).collect();
    assert!(diff.is_empty(), "call 615 differs at (offset, ours, GI, device): {diff:?}");

    let (values, gi) = (&calls[&8], &calls[&13]);
    let plan = moncontrol_protocol::ModelId::Mpg322urQdOledX24
        .plan_set_with(values, &status, HDR, "hdr_brightness", 99, moncontrol_protocol::plan::Confirmation::None)
        .unwrap();
    for i in 0..256 {
        if i == 30 {
            assert_eq!((plan.payload()[i], gi[i], values[i]), (0xFF, 0x76, 0x76));
        } else {
            assert_eq!(plan.payload()[i], gi[i], "call 13 offset {i}");
        }
    }
    let changes: Vec<(usize, u8, u8)> = plan.wire_changes.iter().map(|c| (c.offset, c.from, c.to)).collect();
    assert_eq!(changes, vec![(180, 0x94, 0x93)]);
    assert!(plan.effects.is_empty(), "{:?}", plan.effects);
    assert_eq!(plan.expected_values(), calls[&32].as_slice());
    assert!(verify(&plan, &calls[&32]).is_empty());
    let mut stale_mirror = calls[&32];
    stale_mirror[72] = values[72];
    assert_ne!(stale_mirror[72], calls[&32][72]);
    assert_eq!(verify(&plan, &stale_mirror), vec![72], "the HDR Brightness mirror is verified");
}

#[test]
fn every_hdr_write_is_reviewed_and_bounded() {
    let (mut planned, mut refused) = (0, 0);
    for base in HDR_FIXTURES {
        let (v, s) = pair(base);
        for st in SETTINGS.iter().filter(|s| s.risk != Risk::Blocked) {
            for val in candidates(&st.domain) {
                let result = moncontrol_protocol::ModelId::Mpg322urQdOledX24.plan_set_with(
                    &v,
                    &s,
                    HDR,
                    st.id,
                    val,
                    moncontrol_protocol::plan::Confirmation::Preview,
                );
                let custom_rgb_off =
                    CUSTOM_RGB.contains(&st.id) && !(status_item_enabled(s[57]) && status_item_enabled(s[98]));
                if MPG322UR_QD_OLED_X24.refused_in_hdr(st.id) || custom_rgb_off {
                    assert_eq!(result.unwrap_err(), Refusal::NotAvailableInHdr { id: st.id }, "{base} {}={val}", st.id);
                    refused += 1;
                    continue;
                }
                if st.id == "screen_size" && matches!(val, 7 | 8) {
                    assert_eq!(result.unwrap_err(), Refusal::NotAvailableInHdr { id: st.id }, "{base} {}={val}", st.id);
                    refused += 1;
                    continue;
                }
                let plan = match result {
                    Ok(plan) => plan,
                    Err(Refusal::NotAvailable { .. })
                    | Err(Refusal::PreliminaryWriteRequired)
                    | Err(Refusal::ProtectedFieldTouched { .. }) => continue,
                    Err(e) => panic!("{base} {}={val}: unexpected refusal {e}", st.id),
                };
                planned += 1;
                let tag = format!("{base} {}={val}", st.id);
                for &(off, name) in PROTECTED_OFFSETS {
                    assert!(plan.payload()[off] == 0xFF || plan.payload()[off] == v[off], "{tag} changes {name}");
                }
                for off in hdr_disabled_offsets() {
                    assert_eq!(plan.payload()[off], 0xFF, "{tag}: offset {off}");
                }
                let mut spans = vec![span_of(st.id)];
                spans.extend(interlocks(st.id).iter().map(|id| span_of(id)));
                for e in &plan.effects {
                    assert!(interlocks(st.id).contains(&e.id), "{tag}: effect on {} is not an interlock", e.id);
                }
                for ch in &plan.wire_changes {
                    assert!(
                        spans.iter().any(|r| r.contains(&ch.offset)),
                        "{tag}: offset {} outside {spans:?}",
                        ch.offset
                    );
                }
                if st.risk == Risk::Safe && plan.effects.is_empty() {
                    assert!(plan.wire_changes.iter().all(|c| span_of(st.id).contains(&c.offset)), "{tag}");
                }
                assert!(verify(&plan, plan.expected_values()).is_empty(), "{tag}");
                if st.id == "hdr_brightness" && v[DISPLAY_HDR_OFFSET] != EOTF_BOOST {
                    assert_eq!(plan.payload()[180], plan.expected_values()[72], "{tag}");
                    assert_eq!(plan.verify_mirrored(), vec![72], "{tag}");
                } else {
                    assert_eq!(plan.expected_values()[72], v[72], "{tag}");
                    assert!(plan.verify_mirrored().is_empty(), "{tag}");
                }
            }
        }
    }
    assert!(planned > 100, "only {planned} plans");
    assert!(refused > 100, "only {refused} refusals");

    let (v, s) = pair("x24-hdr-on");
    for (id, val) in [("power_led", 0), ("sharpness", 2), ("display_hdr", 1), ("hdr_brightness", 50)] {
        let r = moncontrol_protocol::ModelId::Mpg322urQdOledX24.plan_set_with(
            &v,
            &s,
            HDR,
            id,
            val,
            moncontrol_protocol::plan::Confirmation::Preview,
        );
        assert!(r.is_ok(), "{id}: {r:?}");
    }
}

#[test]
fn unknown_or_disagreeing_hdr_refuses_everything() {
    let (hv, hs) = pair("x24-hdr-on");
    let (sv, ss) = pair("x24-presence-all-restored");
    let fps = imported_profiles().into_iter().find(|p| p.mode == "fps").unwrap();
    for (name, v, s, ctx) in [
        ("unknown", &hv, &hs, Context { hdr_active: None }),
        ("hdr claimed on sdr", &sv, &ss, HDR),
        ("sdr claimed on hdr", &hv, &hs, SDR),
    ] {
        for st in SETTINGS.iter().filter(|s| s.risk != Risk::Blocked) {
            let val = candidates(&st.domain)[0];
            assert_eq!(
                moncontrol_protocol::ModelId::Mpg322urQdOledX24
                    .plan_set_with(v, s, ctx, st.id, val, moncontrol_protocol::plan::Confirmation::Preview)
                    .unwrap_err(),
                Refusal::HdrUnknown,
                "{name} {}",
                st.id
            );
        }
        assert_eq!(
            MPG322UR_QD_OLED_X24
                .plan_switch_mode_with(v, s, ctx, &fps, moncontrol_protocol::plan::Confirmation::Preview)
                .unwrap_err(),
            Refusal::HdrUnknown,
            "{name}"
        );
    }
}

#[test]
fn hdr_mode_switches() {
    let (v, s) = pair("x24-hdr-on");
    let profiles = imported_profiles();
    for key in ["black_white", "srgb", "adobe_rgb", "display_p3"] {
        let Some(target) = profiles.iter().find(|p| p.mode == key) else { continue };
        assert_eq!(
            MPG322UR_QD_OLED_X24
                .plan_switch_mode_with(&v, &s, HDR, target, moncontrol_protocol::plan::Confirmation::Preview)
                .unwrap_err(),
            Refusal::ModeNotAvailableInHdr { mode: target.mode },
            "{key}"
        );
    }
    assert!(
        profiles
            .iter()
            .any(|p| p.mode == "srgb" || p.mode == "black_white" || p.mode == "adobe_rgb" || p.mode == "display_p3")
    );

    let fps = profiles.iter().find(|p| p.mode == "fps").unwrap();
    let plan = MPG322UR_QD_OLED_X24
        .plan_switch_mode_with(&v, &s, HDR, fps, moncontrol_protocol::plan::Confirmation::Preview)
        .unwrap();
    let mut allowed: Vec<usize> = vec![MODE_OFFSET];
    for id in ["sharpness", "image_enhancement"] {
        allowed.extend(span_of(id));
    }
    for ch in &plan.wire_changes {
        assert!(allowed.contains(&ch.offset), "offset {} changed", ch.offset);
    }
    let rgb_bytes = || CUSTOM_RGB.iter().flat_map(|id| span_of(id));
    for i in rgb_bytes() {
        assert!(plan.payload()[i] == 0xFF || plan.payload()[i] == v[i], "custom RGB byte {i} is kept");
    }

    let mut other_rgb = fps.clone();
    for (key, value) in [("Image.ColorR", 1), ("Image.ColorG", 99), ("Image.ColorB", 2)] {
        other_rgb.data["cmds"][key][0] = serde_json::json!(value);
    }
    let plan = MPG322UR_QD_OLED_X24
        .plan_switch_mode_with(&v, &s, HDR, &other_rgb, moncontrol_protocol::plan::Confirmation::Preview)
        .unwrap();
    for i in rgb_bytes() {
        assert!(plan.payload()[i] == 0xFF || plan.payload()[i] == v[i], "custom RGB byte {i} is kept");
        assert!(!plan.wire_changes.iter().any(|c| c.offset == i), "custom RGB byte {i} changed");
    }
    assert!(plan.effects.iter().all(|e| !CUSTOM_RGB.contains(&e.id)), "{:?}", plan.effects);
    for off in [72, 73, 76].into_iter().chain(80..=88) {
        assert_eq!(plan.payload()[off], 0xFF, "offset {off}");
    }
    for &(off, name) in PROTECTED_OFFSETS {
        if off != MODE_OFFSET {
            assert!(plan.payload()[off] == 0xFF || plan.payload()[off] == v[off], "{name}");
        }
    }
    assert!(plan.payload()[180] == 0xFF || plan.payload()[180] == v[180]);
    assert!(!plan.wire_changes.iter().any(|c| c.offset == 180));
    assert!(MPG322UR_QD_OLED_X24.verify(&plan, plan.expected_values()).is_empty());
}

#[test]
fn hdr_brightness_is_writable_under_eotf_boost() {
    let (v, s) = pair("x24-hdr-eotf-boost");
    assert_eq!(v[DISPLAY_HDR_OFFSET], EOTF_BOOST);
    let plan = moncontrol_protocol::ModelId::Mpg322urQdOledX24
        .plan_set_with(&v, &s, HDR, "hdr_brightness", 50, moncontrol_protocol::plan::Confirmation::Preview)
        .unwrap();
    let changes: Vec<(usize, u8, u8)> = plan.wire_changes.iter().map(|c| (c.offset, c.from, c.to)).collect();
    assert_eq!(changes, vec![(180, v[180], 0x30 + 50)]);
    assert_eq!(plan.payload()[180], 0x30 + 50);
    for off in hdr_disabled_offsets() {
        assert_eq!(plan.payload()[off], 0xFF, "offset {off}");
    }
    assert!(plan.verify_mirrored().is_empty());
    assert_eq!(plan.expected_values()[72], v[72]);
    assert!(plan.effects.is_empty(), "{:?}", plan.effects);

    let mut enabled = s;
    enabled[115] = b'1';
    let gi_path = moncontrol_protocol::ModelId::Mpg322urQdOledX24
        .plan_set_with(&v, &enabled, HDR, "hdr_brightness", 50, moncontrol_protocol::plan::Confirmation::Preview)
        .unwrap();
    assert_eq!(plan.payload(), gi_path.payload(), "the bytes GI's non-EOTF path builds");
    let mut disabled = s;
    disabled[115] = b'0';
    let from_disabled = moncontrol_protocol::ModelId::Mpg322urQdOledX24
        .plan_set_with(&v, &disabled, HDR, "hdr_brightness", 50, moncontrol_protocol::plan::Confirmation::Preview)
        .unwrap();
    assert_eq!(from_disabled.payload(), gi_path.payload(), "even when the status disables the field");

    let snap = MPG322UR_QD_OLED_X24.snapshot(&v, &s).unwrap();
    let view = snap.settings.iter().find(|x| x.id == "hdr_brightness").unwrap();
    assert!(view.available && view.writable);
    assert!(
        moncontrol_protocol::ModelId::Mpg322urQdOledX24
            .plan_set_with(&v, &s, HDR, "display_hdr", 0, moncontrol_protocol::plan::Confirmation::Preview)
            .is_ok()
    );

    let (sv, ss) = pair("x24-presence-all-restored");
    assert_eq!(
        moncontrol_protocol::ModelId::Mpg322urQdOledX24
            .plan_set_with(&sv, &ss, SDR, "display_hdr", 1, moncontrol_protocol::plan::Confirmation::Preview)
            .unwrap_err(),
        Refusal::NotAvailable { id: "display_hdr" }
    );
}

#[test]
fn hdr_brightness_reads_the_device_value_under_eotf_boost_when_the_status_disables_it() {
    let (v, mut s) = pair("x24-hdr-eotf-boost");
    s[115] = b'0';
    let plan = moncontrol_protocol::ModelId::Mpg322urQdOledX24
        .plan_set_with(&v, &s, HDR, "hdr_brightness", 50, moncontrol_protocol::plan::Confirmation::Preview)
        .unwrap();
    let readback: Payload = plan.expected_values().to_vec().try_into().unwrap();
    assert!(MPG322UR_QD_OLED_X24.verify(&plan, &readback).is_empty());

    let snap = MPG322UR_QD_OLED_X24.snapshot(&readback, &s).unwrap();
    let view = snap.settings.iter().find(|x| x.id == "hdr_brightness").unwrap();
    assert_eq!(view.value, 50);
    assert!(view.available && view.writable);

    let next = moncontrol_protocol::ModelId::Mpg322urQdOledX24
        .plan_set_with(&readback, &s, HDR, "hdr_brightness", 60, moncontrol_protocol::plan::Confirmation::Preview)
        .unwrap();
    assert_eq!(next.change, Change::Setting { id: "hdr_brightness", from: 50, to: 60 });

    let other = moncontrol_protocol::ModelId::Mpg322urQdOledX24
        .plan_set_with(
            &readback,
            &s,
            HDR,
            "power_led",
            1 - snap.settings.iter().find(|x| x.id == "power_led").unwrap().value,
            moncontrol_protocol::plan::Confirmation::Preview,
        )
        .unwrap();
    assert_eq!(other.payload()[180], 0xFF);
    assert!(!other.effects.iter().any(|e| format!("{e:?}").contains("hdr_brightness")), "{:?}", other.effects);
}

/// HDR Brightness (180) and the old SDR brightness (72) are independent until an HDR Brightness
/// write: the device left 72 at 80 with 180 at 100 after a DisplayHDR write (2026-11-28).
#[test]
fn only_hdr_brightness_writes_expect_the_72_mirror() {
    let (mut v, s) = pair("x24-hdr-on");
    v[DISPLAY_HDR_OFFSET] = b'0';
    v[72] = 0x30 + 80;
    v[180] = 0x30 + 100;

    let plan = moncontrol_protocol::ModelId::Mpg322urQdOledX24
        .plan_set_with(&v, &s, HDR, "display_hdr", 1, moncontrol_protocol::plan::Confirmation::Preview)
        .unwrap();
    let changes: Vec<(usize, u8, u8)> = plan.wire_changes.iter().map(|c| (c.offset, c.from, c.to)).collect();
    assert_eq!(changes, vec![(DISPLAY_HDR_OFFSET, b'0', b'1')]);
    assert_eq!(plan.payload()[72], 0xFF);
    assert!(plan.verify_mirrored().is_empty());
    let mut readback = v;
    readback[DISPLAY_HDR_OFFSET] = b'1';
    assert!(verify(&plan, &readback).is_empty());

    let plan = moncontrol_protocol::ModelId::Mpg322urQdOledX24
        .plan_set_with(&v, &s, HDR, "hdr_brightness", 99, moncontrol_protocol::plan::Confirmation::Preview)
        .unwrap();
    assert_eq!(plan.verify_mirrored(), vec![72]);
    assert_eq!(plan.expected_values()[72], 0x30 + 99);
}

#[test]
fn the_72_mirror_follows_only_hdr_brightness_writes_in_the_capture() {
    let calls = capture();
    let is_read = |p: &&Payload| &p[..6] == VALUES_HEADER && p[72] != 0xFF;
    let mut table = Vec::new();
    for (call, hdr_brightness) in [(13, true), (50, true), (87, false), (139, false), (615, false)] {
        let (prev_call, prev) = calls.range(..call).rev().find(|(_, p)| is_read(p)).unwrap();
        let (next_call, next) = calls.range(call + 1..).find(|(_, p)| is_read(p)).unwrap();
        table.push((call, prev_call, prev[72], prev[180], next_call, next[72], next[180]));
        if hdr_brightness {
            assert_eq!(next[72], next[180], "call {call}: {table:?}");
        } else {
            assert_eq!(next[72], prev[72], "call {call}: {table:?}");
        }
    }
}

#[test]
fn hdr_brightness_and_byte_72_agree_in_the_hdr_fixtures_after_a_brightness_write() {
    for base in HDR_FIXTURES {
        let (v, s) = pair(base);
        if status_item_enabled(s[115]) {
            assert_eq!(v[72], v[180], "{base}");
        }
    }
}

#[test]
fn custom_rgb_is_not_writable_in_hdr_while_the_status_disables_it() {
    let (v, s) = pair("x24-hdr-on");
    assert!(
        !status_item_enabled(s[57]) && !status_item_enabled(s[98]),
        "premise: Color Temperature and Custom are disabled"
    );
    for id in CUSTOM_RGB {
        assert_eq!(
            moncontrol_protocol::ModelId::Mpg322urQdOledX24
                .plan_set_with(&v, &s, HDR, id, 50, moncontrol_protocol::plan::Confirmation::Preview)
                .unwrap_err(),
            Refusal::NotAvailableInHdr { id },
            "{id}"
        );
    }
    let snap = MPG322UR_QD_OLED_X24.snapshot(&v, &s).unwrap();
    for id in CUSTOM_RGB {
        let view = snap.settings.iter().find(|x| x.id == id).unwrap();
        assert!(!view.available && !view.writable, "{id}");
    }
}

#[test]
fn unknown_hdr_encodings_in_either_source_refuse_every_write() {
    let fps = imported_profiles().into_iter().find(|p| p.mode == "fps").unwrap();
    for base in ["x24-hdr-on", "x24-presence-all-restored"] {
        let (v, s) = pair(base);
        for at in [26, 115] {
            for byte in [0xFF, 0x35] {
                let mut s = s;
                s[at] = byte;
                for ctx in [HDR, SDR] {
                    let tag = format!("{base} status[{at}]={byte:#x} {ctx:?}");
                    assert_eq!(
                        moncontrol_protocol::ModelId::Mpg322urQdOledX24
                            .plan_set_with(
                                &v,
                                &s,
                                ctx,
                                "power_led",
                                0,
                                moncontrol_protocol::plan::Confirmation::Preview
                            )
                            .unwrap_err(),
                        Refusal::HdrUnknown,
                        "{tag}"
                    );
                    assert_eq!(
                        MPG322UR_QD_OLED_X24
                            .plan_switch_mode_with(&v, &s, ctx, &fps, moncontrol_protocol::plan::Confirmation::Preview)
                            .unwrap_err(),
                        Refusal::HdrUnknown,
                        "{tag}"
                    );
                }
            }
        }
    }
}

#[test]
fn every_captured_status_report_has_a_known_hdr_state() {
    let dir = research().join("snapshots");
    let mut seen = 0;
    for entry in std::fs::read_dir(dir).unwrap() {
        let name = entry.unwrap().file_name().into_string().unwrap();
        if name.ends_with("-status.txt")
            && std::fs::read_to_string(research().join("snapshots").join(&name)).unwrap().contains("\nRX=")
        {
            let status = report(&name);
            assert!(
                MPG322UR_QD_OLED_X24.hdr_from_status(&status).unwrap().is_some(),
                "{name}: {:#x} {:#x}",
                status[26],
                status[115]
            );
            seen += 1;
        }
    }
    assert!(seen > 100, "{seen} status reports");
}

#[test]
fn sixteen_ten_in_hdr_does_not_lock_out_later_writes() {
    let (v, s) = pair("x24-hdr-on");
    let sixteen_ten = moncontrol_protocol::ModelId::Mpg322urQdOledX24
        .plan_set_with(&v, &s, HDR, "screen_size", 5, moncontrol_protocol::plan::Confirmation::Preview)
        .unwrap();
    assert_eq!(sixteen_ten.expected_values()[70], 0x35);
    let on: Payload = sixteen_ten.expected_values().to_vec().try_into().unwrap();
    assert!(
        moncontrol_protocol::ModelId::Mpg322urQdOledX24
            .plan_set_with(&on, &s, HDR, "power_led", 0, moncontrol_protocol::plan::Confirmation::Preview)
            .is_ok()
    );
    assert!(
        moncontrol_protocol::ModelId::Mpg322urQdOledX24
            .plan_set_with(&on, &s, HDR, "screen_size", 0, moncontrol_protocol::plan::Confirmation::Preview)
            .is_ok()
    );
    let fps = imported_profiles().into_iter().find(|p| p.mode == "fps").unwrap();
    assert!(
        MPG322UR_QD_OLED_X24
            .plan_switch_mode_with(&on, &s, HDR, &fps, moncontrol_protocol::plan::Confirmation::Preview)
            .is_ok()
    );

    let (sv, ss) = pair("x24-presence-all-restored");
    let sdr_on: Payload = moncontrol_protocol::ModelId::Mpg322urQdOledX24
        .plan_set_with(&sv, &ss, SDR, "screen_size", 5, moncontrol_protocol::plan::Confirmation::Preview)
        .unwrap()
        .expected_values()
        .try_into()
        .unwrap();
    assert_eq!(
        moncontrol_protocol::ModelId::Mpg322urQdOledX24
            .plan_set_with(&sdr_on, &ss, SDR, "power_led", 0, moncontrol_protocol::plan::Confirmation::Preview)
            .unwrap_err(),
        Refusal::PreliminaryWriteRequired
    );
}

#[test]
fn custom_hdr_is_named_only_in_the_reading() {
    let (mut values, status) = pair(HDR_FIXTURES[0]);
    let catalog = MPG322UR_QD_OLED_X24.catalog().iter().find(|s| s.id == "display_hdr").unwrap();
    for (v, label) in [(3, "Cust. (True Black 500)"), (4, "Cust. (Peak 1000)")] {
        values[DISPLAY_HDR_OFFSET] = b'0' + v as u8;
        let snapshot = MPG322UR_QD_OLED_X24.snapshot(&values, &status).unwrap();
        let read = snapshot.settings.iter().find(|s| s.id == "display_hdr").unwrap();
        assert_eq!(read.value, v);
        assert!(matches!(read.domain,Domain::Enum{options} if options.contains(&(v,label))));
        assert!(!catalog.domain.contains(v));
    }
}
