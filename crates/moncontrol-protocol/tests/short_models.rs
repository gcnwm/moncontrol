use moncontrol_protocol::{
    model::{ModelId, by_gi_index}, plan::{Context, Refusal}, profiles::ModeProfile,
    short, short_models::{ShortModel, uart},
};

const INDICES: [i64; 8] = [110, 111, 117, 124, 125, 126, 127, 128];

#[test]
fn every_uart_range_matches_the_gi_extraction() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../research/short-command-0.1.4.11/models_full.json");
    if !path.exists() { return; }
    let data: serde_json::Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    for index in INDICES {
        let info = by_gi_index(index).unwrap();
        let ModelId::Short(m) = info.id else { panic!() };
        let row = &data[index.to_string()];
        assert_eq!(row["name"].as_str().unwrap().to_lowercase(), info.key);
        assert_eq!(row["modes"], serde_json::json!([[0, [
            [15,"#171"],[0,"#105"],[1,"#106"],[2,"#107"],[3,"#108"],[4,"#109"],
            [5,"#99"],[6,"#100"],[7,"#101"],[8,"sRGB"],[9,"#118"],[10,"#119"],[11,"#123"]
        ]]]));
        for u in 0..=99 {
            let r = row["versions"].as_array().unwrap().iter().rev()
                .find(|r| r["from_uart"].as_u64().unwrap() <= u).unwrap();
            assert_eq!(serde_json::json!(m.reads(Some(u as u8))), r["ids"], "{index} V{u}");
        }
    }
}

#[test]
fn fixed_reads_and_refusals() {
    for index in INDICES {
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
            assert_eq!(model.plan_set(&[], &[], ctx, "brightness", 1, confirm).err(), err);
            assert_eq!(model.plan_switch_mode(&[], &[], ctx, &profile, confirm).err(), err);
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
        assert_eq!(model.picture_modes(), &["premium_color", "user", "fps", "racing", "rts", "rpg",
            "reader", "cinema", "designer", "srgb", "adobe_rgb", "display_p3", "eco"]);
    }
}

fn fixture(m: ShortModel, replies: &[(u16, &[u8; 11])]) -> Vec<u8> {
    let mut v = b"5b00150V21\r".to_vec();
    for id in m.reads(uart(&v)) {
        v.extend_from_slice(replies.iter().find(|(n, _)| n == id).map_or(&[0;11], |r| r.1));
    }
    v
}

#[test]
fn base_type_v2_modes_exclude_calibration_and_unrecognized_pairs() {
    for index in INDICES {
        let model = by_gi_index(index).unwrap().id;
        let ModelId::Short(m) = model else { panic!() };
        for (pair, key) in [
            ("00","user"), ("01","fps"), ("02","racing"), ("03","rts"), ("04","rpg"),
            ("05","reader"), ("10","user"), ("11","cinema"), ("12","designer"), ("13","srgb"),
            ("14","adobe_rgb"), ("15","display_p3"), ("16","eco"), ("1:","premium_color"),
            ("17","unknown"), ("06","unknown"), ("99","unknown"),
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
    let v = fixture(m, &[(16,b"5b00400000\r"), (17,b"5b00400099\r"), (18,b"5b00402008!"),
        (9,b"5b00270123\r"), (40,b"5b00434123\r"), (83,b"5b00190001\r")]);
    assert_eq!(m.hdr(&v), Some(true));
    assert_eq!(m.hdr(&fixture(m, &[])), None);
    assert_eq!(m.hdr(&fixture(m, &[(83,b"5b00190002\r")])), None);
    let s = m.snapshot(&v, &[]).unwrap();
    let get = |id: &str| s.settings.iter().find(|x| x.id == id).unwrap();
    assert!(get("brightness").available);
    assert_eq!(get("brightness").value, 0);
    assert_eq!(get("crosshair_icon").value, 3);
    assert_eq!(["color_r", "color_g", "color_b"].map(|id| get(id).value), [1,2,3]);
    let absent = m.snapshot(&fixture(m, &[]), &[]).unwrap();
    for key in ["color_r","color_g","color_b"] {
        assert!(!absent.settings.iter().find(|s| s.id == key).unwrap().available);
    }
    for id in ["contrast","sharpness","color_temperature"] {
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
        let mut values = fixture(m, &[(125,b"5b00;23002\r")]);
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
    use moncontrol_protocol::models::mpg322ur_x24::{fields::CMD_FIELDS, settings::{self, Target}};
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
            if !s.available { continue; }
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
