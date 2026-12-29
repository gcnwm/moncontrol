use moncontrol_protocol::{
    model::{ModelId, by_gi_index},
    plan::{Context, Refusal},
    profiles::ModeProfile,
    short,
    short_models::{ShortModel, uart},
};

const INDICES: [i64; 8] = [110, 111, 117, 124, 125, 126, 127, 128];

const NEW: [i64; 34] = [
    43, 44, 45, 49, 65, 70, 71, 82, 83, 91, 94, 95, 96, 97, 98, 99, 100, 101, 104, 105, 106, 107, 109, 114, 115, 118,
    119, 120, 123, 129, 130, 131, 132, 134,
];

const OLDER: [i64; 61] = [
    0, 1, 2, 3, 4, 5, 6, 9, 10, 11, 12, 13, 14, 16, 17, 18, 19, 20, 21, 22, 23, 24, 26, 27, 28, 29, 30, 31, 32, 33, 34,
    36, 37, 38, 41, 42, 48, 50, 52, 53, 54, 55, 56, 58, 60, 61, 62, 63, 64, 66, 67, 68, 69, 72, 75, 76, 77, 78, 79, 80,
    81,
];

#[test]
fn every_uart_range_matches_the_gi_extraction() {
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../research/short-command-0.1.4.11/models_full.json");
    if !path.exists() {
        return;
    }
    let data: serde_json::Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    for index in INDICES.into_iter().chain(NEW).chain(OLDER) {
        let info = by_gi_index(index).unwrap();
        let ModelId::Short(m) = info.id else { panic!() };
        let row = &data[index.to_string()];
        assert_eq!(row["name"].as_str().unwrap().to_lowercase(), info.key);
        if INDICES.contains(&index) {
            assert_eq!(
                row["modes"],
                serde_json::json!([[
                    0,
                    [
                        [15, "#171"],
                        [0, "#105"],
                        [1, "#106"],
                        [2, "#107"],
                        [3, "#108"],
                        [4, "#109"],
                        [5, "#99"],
                        [6, "#100"],
                        [7, "#101"],
                        [8, "sRGB"],
                        [9, "#118"],
                        [10, "#119"],
                        [11, "#123"]
                    ]
                ]])
            );
        }
        for u in 0..=99 {
            let modes = row["modes"].as_array().unwrap().iter().rev().find(|r| r[0].as_u64().unwrap() <= u).unwrap();
            let expected: Vec<_> = modes[1]
                .as_array()
                .unwrap()
                .iter()
                .map(|v| if v[1] == "HDR" { "hdr_mode" } else { MODE_KEYS[v[0].as_u64().unwrap() as usize] })
                .collect();
            assert_eq!(m.modes_at(u as u8), expected, "{index} V{u}");
            let r = row["versions"]
                .as_array()
                .unwrap()
                .iter()
                .rev()
                .find(|r| r["from_uart"].as_u64().unwrap() <= u)
                .unwrap();
            assert_eq!(serde_json::json!(m.reads(Some(u as u8))), r["ids"], "{index} V{u}");
        }
    }
}

#[test]
fn fixed_reads_and_refusals() {
    for index in INDICES.into_iter().chain(NEW).chain(OLDER) {
        let info = by_gi_index(index).unwrap();
        let model = info.id;
        let ModelId::Short(m) = model else { panic!() };
        assert_eq!(serde_json::to_value(model).unwrap(), info.key);
        assert_eq!(serde_json::from_value::<ModelId>(serde_json::json!(info.key)).unwrap(), model);
        assert!(!info.writable && !info.panel_protect);
        assert!(model.reminder_poll_command().is_none());
        assert!(model.capture_profile(&[], &[]).is_err());
        assert!(model.check_write_payload(&[0; 256]).is_err());
        let ctx = Context { hdr_active: None };
        let profile = ModeProfile { model, mode: "user", data: serde_json::json!({}) };
        for confirm in [true, false] {
            let err = Some(Refusal::ReadOnlyModel { model });
            assert_eq!(
                model
                    .plan_set_with(
                        &[],
                        &[],
                        ctx,
                        "brightness",
                        1,
                        if confirm {
                            moncontrol_protocol::plan::Confirmation::Preview
                        } else {
                            moncontrol_protocol::plan::Confirmation::None
                        }
                    )
                    .err(),
                err
            );
            assert_eq!(
                model
                    .plan_switch_mode_with(
                        &[],
                        &[],
                        ctx,
                        &profile,
                        if confirm {
                            moncontrol_protocol::plan::Confirmation::Preview
                        } else {
                            moncontrol_protocol::plan::Confirmation::None
                        }
                    )
                    .err(),
                err
            );
        }
        for u in 0..=99 {
            let ids = m.reads(Some(u));
            assert!(ids.len() <= 67 && ids.first() == Some(&50));
            for &id in ids {
                let q = short::by_id(id).unwrap().query;
                assert!(q.starts_with(b"58") && q.ends_with(b"\r"));
                assert_ne!(id, 28);
            }
        }
        assert!(m.reads(None).is_empty());
        assert!(m.reads(Some(100)).is_empty());
        let unknown = m.snapshot(b"5b00150V?7\r", &[]).unwrap();
        assert_eq!(unknown.mode, "unknown");
        assert!(unknown.settings.iter().all(|s| !s.available && !s.writable && s.value == -1));
        if !INDICES.contains(&index) {
            continue;
        }
        assert_eq!(
            model.picture_modes(),
            &[
                "premium_color",
                "user",
                "fps",
                "racing",
                "rts",
                "rpg",
                "reader",
                "cinema",
                "designer",
                "srgb",
                "adobe_rgb",
                "display_p3",
                "eco"
            ]
        );
    }
}

fn fixture(m: ShortModel, replies: &[(u16, &[u8; 11])]) -> Vec<u8> {
    let mut v = b"5b00150V21\r".to_vec();
    for id in m.reads(uart(&v)) {
        v.extend_from_slice(replies.iter().find(|(n, _)| n == id).map_or(&[0; 11], |r| r.1));
    }
    v
}

#[test]
fn base_type_v2_modes_exclude_calibration_and_unrecognized_pairs() {
    for index in INDICES {
        let model = by_gi_index(index).unwrap().id;
        let ModelId::Short(m) = model else { panic!() };
        for (pair, key) in [
            ("00", "user"),
            ("01", "fps"),
            ("02", "racing"),
            ("03", "rts"),
            ("04", "rpg"),
            ("05", "reader"),
            ("10", "user"),
            ("11", "cinema"),
            ("12", "designer"),
            ("13", "srgb"),
            ("14", "adobe_rgb"),
            ("15", "display_p3"),
            ("16", "eco"),
            ("1:", "premium_color"),
            ("17", "unknown"),
            ("06", "unknown"),
            ("99", "unknown"),
        ] {
            let mut body = *b"5b00120000\r";
            body[8..10].copy_from_slice(pair.as_bytes());
            let v = fixture(m, &[(50, &body)]);
            assert_eq!(model.snapshot(&v, &[]).unwrap().mode, key);
            assert_eq!(model.recognized_mode(&v), (key != "unknown").then_some(key));
        }
    }
}

#[test]
fn decode_only_matching_well_formed_replies() {
    let m = ShortModel::Mpg271qrx;
    let v = fixture(
        m,
        &[
            (16, b"5b00400000\r"),
            (17, b"5b00400099\r"),
            (18, b"5b00402008!"),
            (9, b"5b00270123\r"),
            (40, b"5b00434123\r"),
            (83, b"5b00190001\r"),
        ],
    );
    assert_eq!(m.hdr(&v), Some(true));
    assert_eq!(m.hdr(&fixture(m, &[])), None);
    assert_eq!(m.hdr(&fixture(m, &[(83, b"5b00190002\r")])), None);
    let s = m.snapshot(&v, &[]).unwrap();
    let get = |id: &str| s.settings.iter().find(|x| x.id == id).unwrap();
    assert!(get("brightness").available);
    assert_eq!(get("brightness").value, 0);
    assert_eq!(get("crosshair_icon").value, 3);
    assert_eq!(["color_r", "color_g", "color_b"].map(|id| get(id).value), [1, 2, 3]);
    let absent = m.snapshot(&fixture(m, &[]), &[]).unwrap();
    for key in ["color_r", "color_g", "color_b"] {
        assert!(!absent.settings.iter().find(|s| s.id == key).unwrap().available);
    }
    for id in ["contrast", "sharpness", "color_temperature"] {
        assert!(!get(id).available);
        assert_eq!(get(id).value, -1);
    }
}

#[test]
fn shared_ids_keep_the_same_meaning_and_ui_units() {
    use moncontrol_protocol::catalog::Domain;
    let reference = ModelId::Mpg322urQdOledX24.catalog();
    for index in INDICES {
        let model = by_gi_index(index).unwrap().id;
        let ModelId::Short(m) = model else { panic!() };
        let catalog = model.catalog();
        let mut seen = std::collections::HashSet::new();
        for s in catalog {
            assert!(seen.insert(s.id));
            if let Some(base) = reference.iter().find(|x| x.id == s.id) {
                assert_eq!((s.label, s.group, s.ui_offset), (base.label, base.group, base.ui_offset));
            }
        }
        let domain = |id: &str| catalog.iter().find(|s| s.id == id).unwrap().domain;
        assert_eq!(domain("low_blue_light"), Domain::Bool);
        assert_eq!(domain("brightness"), Domain::Range { min: 0, max: 100 });
        assert_eq!(domain("color_temperature"), Domain::Numeric);
        let mut values = fixture(m, &[(125, b"5b00;23002\r")]);
        let snap = m.snapshot(&values, &[]).unwrap();
        let level = snap.settings.iter().find(|s| s.id == "static_screen_level").unwrap();
        assert_eq!((level.value, level.ui_value), (2, 3));
        if matches!(index, 110 | 111 | 117) {
            values = b"5b00150V20\r".to_vec();
            values.resize(11 * (1 + m.reads(Some(20)).len()), 0);
            let snap = m.snapshot(&values, &[]).unwrap();
            let size = snap.settings.iter().find(|s| s.id == "screen_size").unwrap();
            let Domain::Enum { options } = size.domain else { panic!() };
            assert_eq!(options.len(), 5);
        }
    }
}

#[test]
fn each_shared_setting_reads_its_own_command() {
    use moncontrol_protocol::fixtures::mpg322ur_qd_oled_x24::{
        fields::CMD_FIELDS,
        settings::{self, Target},
    };
    for index in INDICES {
        let ModelId::Short(m) = by_gi_index(index).unwrap().id else { panic!() };
        let mut values = fixture(m, &[]);
        for (id, slot) in m.reads(Some(21)).iter().zip(values[11..].as_chunks_mut::<11>().0) {
            let read = short::by_id(*id).unwrap();
            slot[..2].copy_from_slice(b"5b");
            slot[2..7].copy_from_slice(&read.query[2..7]);
            slot[7..].copy_from_slice(b"000\r");
            slot[9] += *id as u8;
        }
        for s in m.snapshot(&values, &[]).unwrap().settings {
            let Some((_, Target::Cmd(cmd))) = settings::find(s.id) else { continue };
            if !s.available {
                continue;
            }
            match s.id {
                "color_r" | "color_g" => assert_eq!(s.value, 0),
                "color_b" => assert_eq!(s.value, 40),
                // Global.KVM on short monitors, Gaming.KVM_Upstream on combined reports.
                "kvm_upstream" => assert_eq!(s.value, 105),
                _ => assert_eq!(s.value, i32::from(CMD_FIELDS[cmd.0 as usize].command_type), "{}", s.id),
            }
        }
    }
}

// MonitorMode enum order. Expected strings below are the explicit IL returns
// for 00..05 and 10..1:, filtered by GetModeList. Hex digits index MODE_KEYS.
const MODE_KEYS: [&str; 16] = [
    "user",
    "fps",
    "racing",
    "rts",
    "rpg",
    "reader",
    "cinema",
    "designer",
    "srgb",
    "adobe_rgb",
    "display_p3",
    "eco",
    "calibration_1",
    "calibration_2",
    "calibration_3",
    "premium_color",
];

#[test]
fn gi_converter_boundaries_and_screen_sizes() {
    use moncontrol_protocol::catalog::Domain;
    // GI index, first UART, mode replies, screen codes, ordered read count
    for (index, first, replies, sizes, count) in [
        (43, 0, "01234-05678------", "012", 38),
        (43, 17, "01234-05678------", "012", 40),
        (43, 49, "01234-05678------", "012", 41),
        (43, 50, "01234-05678------", "012", 40),
        (44, 0, "01234-056789abcde", "0123", 48),
        (44, 17, "01234-056789abcde", "0123", 50),
        (44, 49, "01234-056789abcde", "0123", 51),
        (44, 50, "01234-056789abcde", "0123", 50),
        (44, 56, "01234506789abcdef", "0123", 50),
        (44, 66, "01234506789abcdef", "01235", 50),
        (45, 0, "01234-05678------", "012", 38),
        (45, 17, "01234-05678------", "012", 40),
        (45, 49, "01234-05678------", "012", 41),
        (45, 50, "01234-05678------", "012", 40),
        (49, 0, "01234-05678--b---", "0123", 40),
        (49, 17, "01234-05678--b---", "0123", 42),
        (49, 49, "01234-05678--b---", "0123", 43),
        (49, 50, "01234-05678--b---", "0123", 42),
        (65, 0, "01234-05678------", "01234", 47),
        (65, 17, "01234-05678------", "01234", 49),
        (65, 49, "01234-05678------", "01234", 50),
        (65, 50, "01234-05678------", "01234", 49),
        (70, 0, "01234-056789ab---", "0123", 50),
        (70, 17, "01234-056789ab---", "0123", 52),
        (70, 49, "01234-056789ab---", "0123", 53),
        (70, 50, "01234-056789ab---", "0123", 52),
        (70, 54, "01234-056789ab---", "0123", 53),
        (70, 56, "01234506789abcdef", "0123", 53),
        (70, 66, "01234506789abcdef", "01235", 53),
        (71, 0, "01234-056789ab---", "0123", 50),
        (71, 17, "01234-056789ab---", "0123", 52),
        (71, 49, "01234-056789ab---", "0123", 53),
        (71, 50, "01234-056789ab---", "0123", 52),
        (71, 54, "01234-056789ab---", "0123", 53),
        (71, 56, "01234506789abcdef", "0123", 53),
        (71, 66, "01234506789abcdef", "01235", 53),
        (82, 0, "01234-056789abcde", "012", 38),
        (82, 17, "01234-056789abcde", "012", 40),
        (82, 49, "01234-056789abcde", "012", 41),
        (82, 50, "01234-056789abcde", "012", 40),
        (82, 56, "01234506789abcdef", "012", 40),
        (83, 0, "01234-056789ab---", "0123", 50),
        (83, 17, "01234-056789ab---", "0123", 52),
        (83, 49, "01234-056789ab---", "0123", 53),
        (83, 50, "01234-056789ab---", "0123", 52),
        (83, 54, "01234-056789ab---", "0123", 53),
        (83, 56, "01234506789abcdef", "0123", 53),
        (83, 66, "01234506789abcdef", "01235", 53),
        (91, 0, "01234-05678--b---", "01234", 44),
        (91, 17, "01234-05678--b---", "01234", 46),
        (91, 49, "01234-05678--b---", "01234", 47),
        (91, 50, "01234-05678--b---", "01234", 46),
        (91, 52, "01234-05678--b---", "01234", 43),
        (94, 0, "01234-056789abcde", "012", 35),
        (94, 17, "01234-056789abcde", "012", 37),
        (94, 49, "01234-056789abcde", "012", 38),
        (94, 50, "01234-056789abcde", "012", 37),
        (94, 56, "01234506789abcdef", "012", 37),
        (94, 66, "01234506789abcdef", "0125", 37),
        (95, 0, "01234-05678--b---", "01235", 45),
        (95, 17, "01234-05678--b---", "01235", 47),
        (95, 49, "01234-05678--b---", "01235", 48),
        (95, 50, "01234-05678--b---", "01235", 47),
        (96, 0, "01234-056789ab---", "01234", 58),
        (96, 17, "01234-056789ab---", "01234", 60),
        (96, 49, "01234-056789ab---", "01234", 61),
        (96, 50, "01234-056789ab---", "01234", 60),
        (96, 56, "01234506789ab---f", "01234", 60),
        (96, 59, "01234506789ab---f", "0123478", 62),
        (97, 0, "01234-05678--b---", "01235", 45),
        (97, 17, "01234-05678--b---", "01235", 47),
        (97, 49, "01234-05678--b---", "01235", 48),
        (97, 50, "01234-05678--b---", "01235", 47),
        (98, 0, "01234-056789ab---", "012", 36),
        (98, 17, "01234-056789ab---", "012", 38),
        (98, 49, "01234-056789ab---", "012", 39),
        (98, 50, "01234-056789ab---", "012", 38),
        (98, 56, "01234506789ab---f", "012", 38),
        (98, 66, "01234506789ab---f", "0125", 38),
        (99, 0, "01234-056789ab---", "012", 36),
        (99, 17, "01234-056789ab---", "012", 38),
        (99, 49, "01234-056789ab---", "012", 39),
        (99, 50, "01234-056789ab---", "012", 38),
        (99, 56, "01234506789ab---f", "012", 38),
        (99, 66, "01234506789ab---f", "0125", 38),
        (100, 0, "01234-05678--b---", "01235", 47),
        (100, 17, "01234-05678--b---", "01235", 49),
        (100, 49, "01234-05678--b---", "01235", 50),
        (100, 50, "01234-05678--b---", "01235", 49),
        (101, 0, "01234-05678--b---", "01235", 46),
        (101, 17, "01234-05678--b---", "01235", 48),
        (101, 49, "01234-05678--b---", "01235", 49),
        (101, 50, "01234-05678--b---", "01235", 48),
        (104, 0, "01234-05678--b---", "01235", 47),
        (104, 17, "01234-05678--b---", "01235", 49),
        (104, 49, "01234-05678--b---", "01235", 50),
        (104, 50, "01234-05678--b---", "01235", 49),
        (105, 0, "01234-056789ab---", "01234", 57),
        (105, 17, "01234-056789ab---", "01234", 59),
        (105, 49, "01234-056789ab---", "01234", 60),
        (105, 50, "01234-056789ab---", "01234", 59),
        (105, 56, "01234506789ab---f", "01234", 59),
        (106, 0, "01234-056789ab---", "0123", 40),
        (106, 17, "01234-056789ab---", "0123", 42),
        (106, 49, "01234-056789ab---", "0123", 43),
        (106, 50, "01234-056789ab---", "0123", 42),
        (106, 56, "01234506789ab---f", "0123", 42),
        (107, 0, "01234-056789ab---", "01236", 59),
        (107, 17, "01234-056789ab---", "01236", 61),
        (107, 49, "01234-056789ab---", "01236", 62),
        (107, 50, "01234-056789ab---", "01236", 61),
        (107, 56, "01234506789ab---f", "01236", 61),
        (109, 0, "01234506789ab---f", "01235", 46),
        (109, 17, "01234506789ab---f", "01235", 48),
        (109, 49, "01234506789ab---f", "01235", 49),
        (109, 50, "01234506789ab---f", "01235", 48),
        (114, 0, "01234-05678------", "01235", 46),
        (114, 17, "01234-05678------", "01235", 48),
        (114, 49, "01234-05678------", "01235", 49),
        (114, 50, "01234-05678------", "01235", 48),
        (115, 0, "01234-05678------", "01235", 46),
        (115, 17, "01234-05678------", "01235", 48),
        (115, 49, "01234-05678------", "01235", 49),
        (115, 50, "01234-05678------", "01235", 48),
        (118, 0, "01234506789ab---f", "0123", 38),
        (118, 17, "01234506789ab---f", "0123", 40),
        (118, 49, "01234506789ab---f", "0123", 41),
        (118, 50, "01234506789ab---f", "0123", 40),
        (119, 0, "01234506789ab---f", "01235", 43),
        (119, 17, "01234506789ab---f", "01235", 45),
        (119, 49, "01234506789ab---f", "01235", 46),
        (119, 50, "01234506789ab---f", "01235", 45),
        (120, 0, "01234-05678------", "01234", 46),
        (120, 17, "01234-05678------", "01234", 48),
        (120, 49, "01234-05678------", "01234", 49),
        (120, 50, "01234-05678------", "01234", 48),
        (123, 0, "01234506789ab---f", "01235", 42),
        (123, 17, "01234506789ab---f", "01235", 44),
        (123, 49, "01234506789ab---f", "01235", 45),
        (123, 50, "01234506789ab---f", "01235", 44),
        (129, 0, "01234-05678-a----", "0123578", 47),
        (129, 17, "01234-05678-a----", "0123578", 50),
        (129, 49, "01234-05678-a----", "0123578", 51),
        (129, 50, "01234-05678-a----", "0123578", 50),
        (130, 0, "01234-05678--b---", "012357", 46),
        (130, 17, "01234-05678--b---", "012357", 49),
        (130, 21, "01234-05678------", "012357", 50),
        (130, 49, "01234-05678------", "012357", 51),
        (130, 50, "01234-05678------", "012357", 50),
        (131, 0, "01234-0567-------", "01234", 48),
        (131, 17, "01234-0567-------", "01234", 51),
        (131, 49, "01234-0567-------", "01234", 52),
        (131, 50, "01234-0567-------", "01234", 51),
        (132, 0, "01234506789ab---f", "012357", 54),
        (132, 17, "01234506789ab---f", "012357", 57),
        (132, 21, "01234506789ab---f", "012357", 58),
        (132, 49, "01234506789ab---f", "012357", 59),
        (132, 50, "01234506789ab---f", "012357", 58),
        (134, 0, "01234-05678------", "01235", 57),
        (134, 17, "01234-05678------", "01235", 60),
        (134, 49, "01234-05678------", "01235", 61),
        (134, 50, "01234-05678------", "01235", 60),
        (110, 0, "01234506789ab---f", "01235", 60),
        (110, 17, "01234506789ab---f", "01235", 63),
        (110, 21, "01234506789ab---f", "012357", 66),
        (110, 49, "01234506789ab---f", "012357", 67),
        (110, 50, "01234506789ab---f", "012357", 66),
        (111, 0, "01234506789ab---f", "01235", 60),
        (111, 17, "01234506789ab---f", "01235", 63),
        (111, 21, "01234506789ab---f", "0123578", 65),
        (111, 49, "01234506789ab---f", "0123578", 66),
        (111, 50, "01234506789ab---f", "0123578", 65),
        (117, 0, "01234506789ab---f", "01234", 58),
        (117, 17, "01234506789ab---f", "01234", 60),
        (117, 21, "01234506789ab---f", "0123478", 63),
        (117, 49, "01234506789ab---f", "0123478", 64),
        (117, 50, "01234506789ab---f", "0123478", 63),
        (124, 0, "01234506789ab---f", "0123678", 61),
        (124, 17, "01234506789ab---f", "0123678", 63),
        (124, 49, "01234506789ab---f", "0123678", 64),
        (124, 50, "01234506789ab---f", "0123678", 63),
        (125, 0, "01234506789ab---f", "0123578", 62),
        (125, 17, "01234506789ab---f", "0123578", 64),
        (125, 49, "01234506789ab---f", "0123578", 65),
        (125, 50, "01234506789ab---f", "0123578", 64),
        (126, 0, "01234506789ab---f", "0123578", 60),
        (126, 17, "01234506789ab---f", "0123578", 63),
        (126, 49, "01234506789ab---f", "0123578", 64),
        (126, 50, "01234506789ab---f", "0123578", 63),
        (127, 0, "01234506789ab---f", "012357", 62),
        (127, 17, "01234506789ab---f", "012357", 65),
        (127, 49, "01234506789ab---f", "012357", 66),
        (127, 50, "01234506789ab---f", "012357", 65),
        (128, 0, "01234506789ab---f", "0123578", 62),
        (128, 17, "01234506789ab---f", "0123578", 65),
        (128, 49, "01234506789ab---f", "0123578", 66),
        (128, 50, "01234506789ab---f", "0123578", 65),
    ]
    .chunk_by(|a, b| a.0 == b.0)
    .flat_map(|rows| {
        rows.iter().enumerate().map(|(j, row)| {
            let end = rows.get(j + 1).map_or(100, |r| r.1);
            (row.0, row.1..end, row.2, row.3, row.4)
        })
    }) {
        let model = by_gi_index(index).unwrap().id;
        let ModelId::Short(m) = model else { panic!() };
        for u in first {
            let mut values = format!("5b00150V{u:02}\r").into_bytes();
            assert_eq!(m.reads(Some(u)).len(), count, "{index} V{u}");
            values.resize(11 * (count + 1), 0);
            values[11..22].copy_from_slice(b"5b00120000\r");
            for (j, ch) in replies.chars().enumerate() {
                values[19] = if j < 6 { b'0' } else { b'1' };
                values[20] = b'0' + if j < 6 { j } else { j - 6 } as u8;
                let expected = ch.to_digit(16).map(|n| MODE_KEYS[n as usize]);
                assert_eq!(m.mode(&values), expected, "{index} V{u} pair {j}");
            }
            values[19] = b'9';
            let snap = m.snapshot(&values, &[]).unwrap();
            assert_eq!(snap.mode, "unknown");
            if let Some(size) = snap.settings.iter().find(|s| s.id == "screen_size") {
                let Domain::Enum { options } = size.domain else { panic!() };
                assert_eq!(options.iter().map(|(v, _)| v.to_string()).collect::<String>(), sizes);
            }
        }
    }
}

#[test]
fn new_commands_decode_by_id_and_channel() {
    let cases: &[(u16, &[&str])] = &[
        (2, &["black_equalizer"]),
        (6, &["game_latency_free"]),
        (61, &["aspect_ratio"]),
        (64, &["free_sync_status"]),
        (79, &["p1_source"]),
        (80, &["p2_source"]),
        (81, &["p3_source"]),
        (82, &["p4_source"]),
        (3, &["response_time"]),
        (35, &["pbp_source"]),
        (49, &["audio_select"]),
        (89, &["eco_friendly"]),
        (102, &["auto_brightness_control"]),
        (103, &["ambient_rgb_light"]),
        (104, &["sound_tune"]),
        (107, &["dp_overclocking"]),
        (108, &["auto_brightness_custom"]),
        (114, &["local_dimming"]),
        (153, &["ai_dual_mode"]),
        (155, &["halo_dimming"]),
        (156, &["brightness_uniformity"]),
        (157, &["saturation"]),
        (158, &["saturation_r", "saturation_g", "saturation_b"]),
        (159, &["saturation_c", "saturation_m", "saturation_y"]),
        (160, &["hue"]),
        (161, &["hue_r", "hue_g", "hue_b"]),
        (162, &["hue_c", "hue_m", "hue_y"]),
        (163, &["gamma"]),
        (201, &["local_dimming_custom"]),
    ];
    let mut tested = std::collections::HashSet::new();
    for index in NEW.into_iter().chain(OLDER) {
        let ModelId::Short(m) = by_gi_index(index).unwrap().id else { panic!() };
        for version in [0, 17, 21, 49, 99] {
            let ids = m.reads(Some(version));
            let mut values = format!("5b00150V{version:02}\r").into_bytes();
            values.resize(11 * (1 + ids.len()), 0);
            for &(id, keys) in cases {
                let Some(pos) = ids.iter().position(|n| *n == id) else { continue };
                let start = 11 * (pos + 1);
                values[start..start + 2].copy_from_slice(b"5b");
                values[start + 2..start + 7].copy_from_slice(&short::by_id(id).unwrap().query[2..7]);
                values[start + 7..start + 11].copy_from_slice(b"123\r");
                let snap = m.snapshot(&values, &[]).unwrap();
                let available: Vec<_> = snap.settings.iter().filter(|s| s.available).collect();
                assert_eq!(available.len(), keys.len());
                for (channel, (setting, key)) in available.iter().zip(keys).enumerate() {
                    assert_eq!(setting.id, *key);
                    assert_eq!(setting.value, if keys.len() == 3 { channel as i32 + 1 } else { 123 });
                    assert!(!setting.writable);
                }
                values[start..start + 11].fill(0);
                tested.insert(id);
            }
        }
    }
    assert_eq!(tested.len(), cases.len());
}

#[test]
fn professional_options_follow_the_firmware_mode_list() {
    use moncontrol_protocol::catalog::Domain;
    for (index, version, len) in [(130, 20, 6), (130, 21, 5), (131, 21, 4), (129, 21, 5)] {
        let ModelId::Short(m) = by_gi_index(index).unwrap().id else { panic!() };
        let mut values = format!("5b00150V{version:02}\r").into_bytes();
        values.resize(11 * (1 + m.reads(Some(version)).len()), 0);
        let snap = m.snapshot(&values, &[]).unwrap();
        let domain = snap.settings.iter().find(|s| s.id == "professional_mode").unwrap().domain;
        let Domain::Enum { options } = domain else { panic!() };
        assert_eq!(options.len(), len);
    }
}

// GI 0.1.4.11 GetModeList, explicit ConvertByteToModeValue returns and
// BuildGetCommand + GetCmds. Columns: model, UART start/end (exclusive), modes, replies
// (00..05, 10..1:), ordered reads. H distinguishes literal HDR from sRGB.
#[test]
fn older_firmware_tables_and_converters() {
    let key = |ch: char| if ch == 'H' { Some("hdr_mode") } else { ch.to_digit(16).map(|n| MODE_KEYS[n as usize]) };
    let mut checked = 0;
    for line in include_str!("older_short.txt").lines() {
        let mut fields = line.split_whitespace();
        let index = fields.next().unwrap().parse().unwrap();
        let first: u8 = fields.next().unwrap().parse().unwrap();
        let end: u8 = fields.next().unwrap().parse().unwrap();
        let modes: Vec<_> = fields.next().unwrap().chars().map(|c| key(c).unwrap()).collect();
        let replies = fields.next().unwrap();
        let ids: Vec<u16> = fields.next().unwrap().split(',').map(|n| n.parse().unwrap()).collect();
        let ModelId::Short(m) = by_gi_index(index).unwrap().id else { panic!() };
        for u in first..end {
            assert_eq!(m.reads(Some(u)), ids);
            assert_eq!(m.modes_at(u), modes);
            let mut values = format!("5b00150V{u:02}\r5b00120000\r").into_bytes();
            values.resize(11 * (1 + ids.len()), 0);
            for (j, ch) in replies.chars().enumerate() {
                values[19] = if j < 6 { b'0' } else { b'1' };
                values[20] = b'0' + if j < 6 { j } else { j - 6 } as u8;
                assert_eq!(m.mode(&values), key(ch), "{index} V{u} pair {j}");
            }
            checked += 1;
        }
    }
    assert_eq!(checked, 6100);
}

#[test]
fn older_page_domains_and_pip_digit() {
    // Nuvoton.GetReturnValue 0223 reads only the last digit of command 34, on every model.
    use moncontrol_protocol::catalog::Domain;
    for (m, version, id, expected) in [
        (ShortModel::Mpg27c, 16, "aspect_ratio", &["4:3", "16:9"][..]),
        (ShortModel::Mpg27cq, 21, "screen_size", &["19\"", "24\"", "4:3", "16:9"]),
        (ShortModel::Mpg341cqr, 21, "screen_size", &["Auto", "4:3", "16:9", "21:9", "1:1"]),
        (ShortModel::Mag301cr, 21, "screen_size", &["Auto", "4:3", "16:9", "21:9"]),
        (ShortModel::Mag274qrx, 60, "screen_size", &["Auto", "4:3", "16:9", "1:1"]),
        (ShortModel::Mag274qrx, 61, "screen_size", &["Auto", "4:3", "16:9", "1:1", "16:10"]),
        (ShortModel::Mpg341cqr, 21, "professional_mode", &["User", "Reader", "Cinema", "Designer", "HDR"]),
    ] {
        let mut values = format!("5b00150V{version:02}\r").into_bytes();
        values.resize(11 * (1 + m.reads(Some(version)).len()), 0);
        let snap = m.snapshot(&values, &[]).unwrap();
        let Domain::Enum { options } = snap.settings.iter().find(|s| s.id == id).unwrap().domain else { panic!() };
        assert_eq!(options.iter().map(|p| p.1).collect::<Vec<_>>(), expected);
        if version == 61 {
            assert_eq!(options.last().unwrap().0, 5);
        }
    }
    for (m, expected) in [(ShortModel::Mpg341cqr, 2), (ShortModel::Mpg341qr, 2)] {
        let snap = m.snapshot(&fixture(m, &[(34, b"5b00600112\r")]), &[]).unwrap();
        assert_eq!(snap.settings.iter().find(|s| s.id == "pip_pbp_mode").unwrap().value, expected);
    }
}
