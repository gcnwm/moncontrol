//! Screen Size 24.5" / 27" (values 7 / 8) on states captured from the OSD (2026-11-29).

use moncontrol_protocol::catalog::Domain;
use moncontrol_protocol::fixtures::mpg322ur_qd_oled_x24::Payload;
use moncontrol_protocol::fixtures::mpg322ur_qd_oled_x24::plan::verify;
use moncontrol_protocol::model::{MODELS, ModelId};
use moncontrol_protocol::plan::{Context, ExecutablePlan, Refusal};
use std::path::PathBuf;

const MPG322UR_QD_OLED_X24: ModelId = ModelId::Mpg322urQdOledX24;
const SDR: Context = Context { hdr_active: Some(false) };
const HDR: Context = Context { hdr_active: Some(true) };

fn research() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../research")
}

fn unhex(hex: &str) -> Payload {
    (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
        .collect::<Vec<_>>()
        .try_into()
        .expect("256-byte captured report")
}

fn screensize_capture(name: &str) -> (Payload, Payload) {
    let path = research().join("captures/gi-capture-2026-11-29/flicker-screensize").join(format!("{name}.json"));
    let json: serde_json::Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    (unhex(json["values"].as_str().unwrap()), unhex(json["status"].as_str().unwrap()))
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

fn fps_profile() -> moncontrol_protocol::profiles::ModeProfile {
    let text = std::fs::read_to_string(research().join("backup/current_config.txt")).unwrap();
    moncontrol_protocol::profiles::import_gi_export(&text)
        .unwrap()
        .into_iter()
        .map(|i| i.profile)
        .find(|p| p.mode == "fps")
        .unwrap()
}

fn changes(plan: &ExecutablePlan) -> Vec<(usize, u8, u8)> {
    plan.wire_changes.iter().map(|c| (c.offset, c.from, c.to)).collect()
}

fn effects(plan: &ExecutablePlan) -> Vec<(&'static str, i32, i32)> {
    plan.effects.iter().map(|e| (e.id, e.from, e.to)).collect()
}

#[test]
fn sizes_7_and_8_write_only_offset_70_from_sync_off() {
    for (name, value, byte) in [("screensize-1to1-unavailable", 7, 0x37), ("screensize-245-restored", 8, 0x38)] {
        let (v, s) = screensize_capture(name);
        assert_eq!((v[70], v[40]), (0x30, 0x30), "{name}");
        assert!(matches!(
            moncontrol_protocol::ModelId::Mpg322urQdOledX24.plan_set_with(
                &v,
                &s,
                SDR,
                "screen_size",
                value,
                moncontrol_protocol::plan::Confirmation::None
            ),
            Err(Refusal::NeedsConfirmation { .. })
        ));
        let plan = moncontrol_protocol::ModelId::Mpg322urQdOledX24
            .plan_set_with(&v, &s, SDR, "screen_size", value, moncontrol_protocol::plan::Confirmation::Preview)
            .unwrap();
        assert_eq!(changes(&plan), vec![(70, 0x30, byte)], "{name}");
        assert!(plan.effects.is_empty(), "{name}: {:?}", plan.effects);
        assert_eq!(plan.expected_values()[70], byte);
        assert!(verify(&plan, plan.expected_values()).is_empty());
    }
}

#[test]
fn size_8_turns_adaptive_sync_off_like_gi() {
    let (v, s) = screensize_capture("screensize-27-sync-on-before");
    assert_eq!((v[70], v[40]), (0x30, 0x31));
    let plan = moncontrol_protocol::ModelId::Mpg322urQdOledX24
        .plan_set_with(&v, &s, SDR, "screen_size", 8, moncontrol_protocol::plan::Confirmation::Preview)
        .unwrap();
    assert!(effects(&plan).contains(&("adaptive_sync", 1, 0)), "{:?}", plan.effects);
    assert!(changes(&plan).contains(&(40, 0x31, 0x30)), "{:?}", plan.wire_changes);
    assert!(changes(&plan).contains(&(70, 0x30, 0x38)));
    assert_eq!(plan.expected_values()[40], 0x30);
}

#[test]
fn every_screen_size_option_needs_its_status_flag() {
    let (v, s) = screensize_capture("screensize-1to1-unavailable");
    for (offset, value) in [(39, 7), (40, 8), (37, 5), (32, 0), (33, 1), (34, 2)] {
        let mut tampered = s;
        tampered[offset] = 0x30;
        assert_eq!(
            moncontrol_protocol::ModelId::Mpg322urQdOledX24
                .plan_set_with(
                    &v,
                    &tampered,
                    SDR,
                    "screen_size",
                    value,
                    moncontrol_protocol::plan::Confirmation::Preview
                )
                .unwrap_err(),
            Refusal::NotAvailable { id: "screen_size" },
            "status {offset} off, value {value}"
        );
        assert!(
            moncontrol_protocol::ModelId::Mpg322urQdOledX24
                .plan_set_with(&v, &s, SDR, "screen_size", value, moncontrol_protocol::plan::Confirmation::Preview)
                .is_ok(),
            "value {value} with status intact"
        );
    }
}

#[test]
fn pip_on_state_refuses_7_and_8() {
    let (v, s) = pair("x24-pip-on");
    for value in [7, 8] {
        // PIP clears the 24.5" / 27" option flags (status 39 / 40), so the option gate refuses.
        assert_eq!(
            moncontrol_protocol::ModelId::Mpg322urQdOledX24
                .plan_set_with(&v, &s, SDR, "screen_size", value, moncontrol_protocol::plan::Confirmation::Preview)
                .unwrap_err(),
            Refusal::NotAvailable { id: "screen_size" },
            "{value}"
        );
    }
}

#[test]
fn sizes_7_and_8_are_refused_while_hdr_is_on() {
    let (v, s) = pair("x24-hdr-on");
    for value in [7, 8] {
        assert_eq!(
            moncontrol_protocol::ModelId::Mpg322urQdOledX24
                .plan_set_with(&v, &s, HDR, "screen_size", value, moncontrol_protocol::plan::Confirmation::Preview)
                .unwrap_err(),
            Refusal::NotAvailableInHdr { id: "screen_size" }
        );
    }
    for value in [0, 5] {
        assert!(
            moncontrol_protocol::ModelId::Mpg322urQdOledX24
                .plan_set_with(&v, &s, HDR, "screen_size", value, moncontrol_protocol::plan::Confirmation::Preview)
                .is_ok(),
            "{value}"
        );
    }
}

#[test]
fn size_27_state_keeps_adaptive_sync_and_size_through_other_writes_and_mode_switch() {
    let (v, s) = screensize_capture("screensize-27-sync-on-after");
    assert_eq!((v[70], v[40]), (0x38, 0x31));

    let led = moncontrol_protocol::ModelId::Mpg322urQdOledX24
        .plan_set_with(&v, &s, SDR, "power_led", 0, moncontrol_protocol::plan::Confirmation::Preview)
        .unwrap();
    assert!(led.wire_changes.iter().all(|c| c.offset != 40 && c.offset != 70), "{:?}", led.wire_changes);
    assert!(led.effects.iter().all(|e| e.id != "adaptive_sync" && e.id != "screen_size"), "{:?}", led.effects);

    let plan = MPG322UR_QD_OLED_X24
        .plan_switch_mode_with(&v, &s, SDR, &fps_profile(), moncontrol_protocol::plan::Confirmation::Preview)
        .unwrap();
    assert!(plan.wire_changes.iter().all(|c| c.offset != 40 && c.offset != 70), "{:?}", plan.wire_changes);
    assert!(plan.effects.iter().all(|e| e.id != "adaptive_sync" && e.id != "screen_size"), "{:?}", plan.effects);
    assert_eq!((plan.expected_values()[40], plan.expected_values()[70]), (0x31, 0x38));
}

#[test]
fn adaptive_sync_on_from_27_resets_screen_size() {
    let (v, s) = screensize_capture("screensize-27-after");
    assert_eq!((v[70], v[40]), (0x38, 0x30));
    assert!(matches!(
        moncontrol_protocol::ModelId::Mpg322urQdOledX24.plan_set_with(
            &v,
            &s,
            SDR,
            "adaptive_sync",
            1,
            moncontrol_protocol::plan::Confirmation::None
        ),
        Err(Refusal::NeedsConfirmation { .. })
    ));
    let plan = moncontrol_protocol::ModelId::Mpg322urQdOledX24
        .plan_set_with(&v, &s, SDR, "adaptive_sync", 1, moncontrol_protocol::plan::Confirmation::Preview)
        .unwrap();
    assert!(effects(&plan).contains(&("screen_size", 8, 0)), "{:?}", plan.effects);
    assert_eq!(plan.expected_values()[70], 0x30);
}

/// GI 0.1.4.11's `ScreenSizeItemConverter.ScreenSizeItemList` and `ItemConvertToValue`, per model.
/// The MPG 322UR QD-OLED X24 is the exception: its list is what may be written, without 1:1.
#[test]
fn every_model_lists_its_own_screen_sizes() {
    for m in MODELS {
        let expected: &[i32] = match m.gi_model_index {
            0 | 2..=5 | 12 | 16 => {
                assert!(m.id.catalog().iter().all(|s| s.id != "screen_size"));
                &[0, 1]
            }
            1 | 6 | 9..=11 | 13 | 30 | 34 | 62 | 67 | 80 => &[0, 1, 2, 3],
            14 | 17 | 50 | 55 | 58 => &[0, 1, 2, 3, 4],
            76 => &[0, 1, 2, 3, 5],
            18..=24
            | 26..=29
            | 31..=33
            | 36..=38
            | 41
            | 42
            | 48
            | 52..=54
            | 56
            | 60
            | 61
            | 63
            | 64
            | 66
            | 68
            | 69
            | 72
            | 75
            | 77..=79
            | 81
            | 43
            | 45
            | 82 => &[0, 1, 2],
            49 | 106 | 118 => &[0, 1, 2, 3],
            94 | 98 | 99 => &[0, 1, 2, 5],
            44 | 70 | 71 | 83 | 95 | 97 | 100 | 101 | 104 | 109 | 114 | 115 | 119 | 123 | 134 => &[0, 1, 2, 3, 5],
            65 | 91 | 105 | 120 | 131 => &[0, 1, 2, 3, 4],
            107 => &[0, 1, 2, 3, 6],
            130 | 132 | 110 | 127 => &[0, 1, 2, 3, 5, 7],
            111 | 125 | 126 | 128 | 129 => &[0, 1, 2, 3, 5, 7, 8],
            96 | 117 => &[0, 1, 2, 3, 4, 7, 8],
            124 => &[0, 1, 2, 3, 6, 7, 8],
            135 | 144 => &[0, 1, 2, 3, 7],
            137 | 145 | 153 => &[0, 1, 2, 3, 4],
            147 | 149 => &[0, 1, 2, 3, 5, 7, 8],
            142 => &[0, 1, 2, 5, 7, 8],
            other => panic!("add GI's screen sizes for model {other}"),
        };
        let size = m.id.catalog().iter().find(|s| matches!(s.id, "screen_size" | "aspect_ratio")).unwrap();
        let Domain::Enum { options } = size.domain else { panic!("{}: not an enum", m.key) };
        assert_eq!(options.iter().map(|&(v, _)| v).collect::<Vec<_>>(), expected, "{}", m.key);
        for &(v, label) in options {
            let name = ["Auto", "4:3", "16:9", "1:1", "21:9", "16:10 (forced)", "", "24.5\"", "27\""][v as usize];
            let name = match (m.id, v) {
                (ModelId::Short(_), 5) => "16:10",
                (ModelId::Short(_), 6) => "32:9",
                _ => name,
            };
            let name = match m.gi_model_index {
                0 | 2..=5 | 12 | 16 => ["4:3", "16:9"][v as usize],
                1 | 6 | 9..=11 | 30 => ["19\"", "24\"", "4:3", "16:9"][v as usize],
                14 | 17 | 50 | 55 | 58 | 34 | 62 | 67 => ["Auto", "4:3", "16:9", "21:9", "1:1"][v as usize],
                _ => name,
            };
            assert_eq!(label, name, "{}", m.key);
        }
    }
}
