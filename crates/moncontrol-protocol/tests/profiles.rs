//! Import of a real Gaming Intelligence export (`research/backup/current_config.txt`).

use moncontrol_protocol::fixtures::mpg322ur_qd_oled_x24::{Mode, Profile, fields::cmd, profiles};
use moncontrol_protocol::model::ModelId;
use moncontrol_protocol::profiles::{
    BackupError, ImportError, ModeProfile, PROFILE_BACKUP_VERSION, export_profile_backup, import_gi_export,
    import_profile_backup,
};
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::path::PathBuf;

fn export() -> String {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../research/backup/current_config.txt");
    std::fs::read_to_string(path).unwrap()
}

fn cmd_value(p: &ModeProfile, path: &str) -> i64 {
    p.data["cmds"][path][0].as_i64().unwrap()
}

#[test]
fn imports_every_mode_of_the_export() {
    let imported = import_gi_export(&export()).unwrap();
    assert_eq!(imported.len(), 11);
    let modes: BTreeSet<&str> = imported.iter().map(|i| i.profile.mode).collect();
    let expected: BTreeSet<&str> = ModelId::Mpg322urQdOledX24.picture_modes().iter().copied().collect();
    assert_eq!(modes, expected);

    let by_mode = |m: &str| &imported.iter().find(|i| i.profile.mode == m).unwrap().profile;
    let user = by_mode("user");
    assert_eq!(cmd_value(user, "Image.Brightness"), 70);
    assert_eq!(cmd_value(user, "Image.Contrast"), 70);
    assert_eq!(cmd_value(user, "Image.Gamma"), 3);
    assert_eq!(cmd_value(by_mode("fps"), "CurMode"), 3);
    assert_eq!(cmd_value(by_mode("srgb"), "CurMode"), 8, "GI Type=8 is sRGB");

    for i in &imported {
        assert!(i.missing_paths.is_empty(), "{}: missing {:?}", i.profile.mode, i.missing_paths);
        assert_eq!(i.profile.model, ModelId::Mpg322urQdOledX24);
        assert_eq!(ModeProfile::from_json(&i.profile.to_json()).unwrap(), i.profile);
        let mode = Mode::from_key(i.profile.mode).unwrap();
        let prof = profiles::from_data(mode, &i.profile.data).unwrap();
        assert_eq!(profiles::from_data(mode, &profiles::to_data(&prof)).unwrap(), prof);
        assert_eq!(profiles::to_data(&prof), i.profile.data);
    }
}

#[test]
fn legacy_hdr_mode_key_migrates_to_srgb_and_rejects_hdr_plus_srgb_duplicate() {
    let p = import_gi_export(&export()).unwrap().into_iter().find(|p| p.profile.mode == "srgb").unwrap().profile;
    let mut legacy = p.to_json();
    legacy["mode"] = json!("hdr");
    assert_eq!(ModeProfile::from_json(&legacy).unwrap(), p);
    assert_eq!(ModeProfile::from_json(&legacy).unwrap().to_json()["mode"], "srgb");
    let backup = json!({ "version": PROFILE_BACKUP_VERSION, "profiles": [legacy.clone()] });
    assert_eq!(import_profile_backup(&backup.to_string(), None).unwrap(), vec![p.clone()]);
    let duplicate = json!({ "version": PROFILE_BACKUP_VERSION, "profiles": [legacy.clone(), p.to_json()] });
    assert_eq!(
        import_profile_backup(&duplicate.to_string(), None).unwrap_err(),
        BackupError::DuplicateProfile { model: p.model, mode: "srgb" }
    );
    for key in ["HDR", "sRGB", "SRGB", "unknown"] {
        legacy["mode"] = json!(key);
        assert_eq!(ModeProfile::from_json(&legacy), Err(ImportError::BadField("mode".into())), "{key}");
    }
}

#[test]
fn malformed_exports_are_rejected() {
    assert_eq!(import_gi_export("{}").unwrap_err(), ImportError::NotAnArray);
    assert_eq!(import_gi_export("[]").unwrap_err(), ImportError::Empty);
    assert!(matches!(import_gi_export("[").unwrap_err(), ImportError::Json(_)));
    assert_eq!(import_gi_export(r#"[{"ModelIndex": 999}]"#).unwrap_err(), ImportError::UnknownModel(999));
    assert_eq!(
        import_gi_export(r#"[{"ModelIndex": 142}, {"ModelIndex": 126}]"#).unwrap_err(),
        ImportError::MixedModels
    );
    let wrong_mode = r#"[{"ModelIndex": 142, "Type": 1, "CurMode": {"CmdValue": 1}}]"#;
    assert_eq!(import_gi_export(wrong_mode).unwrap_err(), ImportError::ModeMismatch { app_type: 1, cur_mode: 1 });
}

#[test]
fn backup_round_trip_two_modes() {
    let imported = import_gi_export(&export()).unwrap();
    let find = |m: &str| imported.iter().find(|i| i.profile.mode == m).unwrap().profile.clone();
    let user = find("user");
    let rts = find("rts");

    // Supply out of order; export sorts deterministically in picture-mode order (`user` before `rts`).
    let backup = export_profile_backup(&[rts.clone(), user.clone()]).unwrap();
    let root: Value = serde_json::from_str(&backup).unwrap();
    assert_eq!(root["version"], PROFILE_BACKUP_VERSION);
    assert_eq!(root["profiles"].as_array().unwrap().len(), 2);
    assert_eq!(root["profiles"][0]["mode"], "user");
    assert_eq!(root["profiles"][1]["mode"], "rts");

    let restored_any = import_profile_backup(&backup, None).unwrap();
    assert_eq!(restored_any, vec![user.clone(), rts.clone()]);
    let restored_model = import_profile_backup(&backup, Some(ModelId::Mpg322urQdOledX24)).unwrap();
    assert_eq!(restored_model, vec![user.clone(), rts.clone()]);

    let with_bom = format!("\u{feff}{backup}");
    assert_eq!(import_profile_backup(&with_bom, Some(ModelId::Mpg322urQdOledX24)).unwrap(), vec![user, rts]);
}

#[test]
fn backup_supports_varying_schemas_across_modes() {
    let p_user = ModeProfile {
        model: ModelId::Mpg322urQdOledX24,
        mode: "user",
        data: json!({
            "cmds": {
                "Image.Brightness": [42, true, true],
                "FutureGroup.UnknownSetting": {"unexpected": "shape"}
            }
        }),
    };
    let p_rts = ModeProfile {
        model: ModelId::Mpg322urQdOledX24,
        mode: "rts",
        data: json!({
            "cmds": {},
            "nums": {
                "Image.GammaNative": 0,
                "FutureGroup.UnknownNum": "ignored"
            }
        }),
    };

    let backup = export_profile_backup(&[p_user.clone(), p_rts.clone()]).unwrap();
    let restored = import_profile_backup(&backup, Some(ModelId::Mpg322urQdOledX24)).unwrap();
    assert_eq!(restored, vec![p_user, p_rts]);

    let decoded_user = profiles::from_data(Mode::User, &restored[0].data).unwrap();
    assert_eq!(decoded_user.value(cmd::IMAGE_BRIGHTNESS), 42);
    assert_eq!(decoded_user.value(cmd::IMAGE_CONTRAST), Profile::new(Mode::User).value(cmd::IMAGE_CONTRAST));
}

#[test]
fn backup_rejects_malformed_and_foreign_inputs() {
    let gi_text = export();
    let gi_items: Vec<Value> = serde_json::from_str(&gi_text).unwrap();
    let user_gi = gi_items.iter().find(|v| v["Type"] == 0).unwrap().clone();
    let ai_menu_single = serde_json::to_string(&user_gi).unwrap();

    assert_eq!(import_profile_backup(&gi_text, None).unwrap_err(), BackupError::NotABackup);
    assert_eq!(import_profile_backup(&ai_menu_single, None).unwrap_err(), BackupError::NotABackup);
    assert_eq!(import_profile_backup(r#"{"version":"1","profiles":[]}"#, None).unwrap_err(), BackupError::NotABackup);
    assert_eq!(import_profile_backup(r#"{"version":1,"profiles":{}}"#, None).unwrap_err(), BackupError::NotABackup);
    assert!(matches!(import_profile_backup("{bad", None).unwrap_err(), BackupError::Json(_)));
    assert_eq!(
        import_profile_backup(r#"{"version":2,"profiles":[]}"#, None).unwrap_err(),
        BackupError::UnsupportedVersion(2)
    );
    assert_eq!(import_profile_backup(r#"{"version":1,"profiles":[]}"#, None).unwrap_err(), BackupError::Empty);

    let imported = import_gi_export(&gi_text).unwrap();
    let user = imported.iter().find(|i| i.profile.mode == "user").unwrap().profile.clone();
    let rts = imported.iter().find(|i| i.profile.mode == "rts").unwrap().profile.clone();

    let dup_json = serde_json::to_string(&json!({
        "version": 1,
        "profiles": [user.to_json(), user.to_json()]
    }))
    .unwrap();
    assert_eq!(
        import_profile_backup(&dup_json, Some(ModelId::Mpg322urQdOledX24)).unwrap_err(),
        BackupError::DuplicateProfile { model: ModelId::Mpg322urQdOledX24, mode: "user" }
    );

    for bad_data in [
        json!({}),
        json!({"cmds": [], "nums": {}}),
        json!({"cmds": {}, "nums": "bad"}),
        json!({"cmds": {"Image.Brightness": [50, true]}}),
        json!({"cmds": {"Image.Brightness": ["bad", true, true]}}),
        json!({"nums": {"Image.GammaNative": "bad"}}),
    ] {
        let mut bad_rts = rts.to_json();
        bad_rts["data"] = bad_data;
        let payload = serde_json::to_string(&json!({
            "version": 1,
            "profiles": [user.to_json(), bad_rts]
        }))
        .unwrap();
        assert!(
            matches!(
                import_profile_backup(&payload, None),
                Err(BackupError::InvalidProfile { index: 1, error: ImportError::BadField(_) })
            ),
            "expected InvalidProfile at index 1"
        );
    }

    let unknown_model = serde_json::to_string(&json!({
        "version": 1,
        "profiles": [{"model": "other_model", "mode": "user", "data": {"cmds": {}, "nums": {}}}]
    }))
    .unwrap();
    assert_eq!(
        import_profile_backup(&unknown_model, Some(ModelId::Mpg322urQdOledX24)).unwrap_err(),
        BackupError::InvalidProfile { index: 0, error: ImportError::BadField("model".into()) }
    );

    assert_eq!(export_profile_backup(&[]).unwrap_err(), BackupError::Empty);
    assert_eq!(
        export_profile_backup(&[user.clone(), user]).unwrap_err(),
        BackupError::DuplicateProfile { model: ModelId::Mpg322urQdOledX24, mode: "user" }
    );
    let invalid_prof = ModeProfile { model: ModelId::Mpg322urQdOledX24, mode: "user", data: json!({}) };
    assert_eq!(
        export_profile_backup(&[invalid_prof]).unwrap_err(),
        BackupError::InvalidProfile { index: 0, error: ImportError::BadField("data".into()) }
    );
}

#[test]
fn gi_export_subset_bom_varying_schemas_and_duplicate_mode() {
    let items: Vec<Value> = serde_json::from_str(&export()).unwrap();
    let mut user = items.iter().find(|v| v["Type"] == 0).unwrap().clone();
    let mut rts = items.iter().find(|v| v["Type"] == 3).unwrap().clone();

    let subset_json = serde_json::to_string(&[&user, &rts]).unwrap();
    let subset = import_gi_export(&subset_json).unwrap();
    assert_eq!(subset.len(), 2);
    assert_eq!(subset[0].profile.mode, "user");
    assert_eq!(subset[1].profile.mode, "rts");

    let bom_subset = import_gi_export(&format!("\u{feff}{subset_json}")).unwrap();
    assert_eq!(bom_subset.len(), 2);
    assert_eq!(bom_subset[0].profile, subset[0].profile);

    // Varying schemas across the two entries: remove different fields and add unknown fields.
    user["Image"].as_object_mut().unwrap().remove("Sharpness");
    user["Image"]
        .as_object_mut()
        .unwrap()
        .insert("UnknownNewCmd".into(), json!({"CmdValue": 1, "Enabled": true, "Visible": true}));
    user.as_object_mut().unwrap().insert("FutureGroup".into(), json!({"X": 42}));

    rts["Gaming"].as_object_mut().unwrap().remove("AdaptiveSync");
    rts["Image"].as_object_mut().unwrap().remove("GammaNative");
    rts.as_object_mut().unwrap().insert("UnknownRootNum".into(), json!(99));

    let varied_json = serde_json::to_string(&[&user, &rts]).unwrap();
    let varied = import_gi_export(&varied_json).unwrap();
    assert_eq!(varied[0].missing_paths, vec!["Image.Sharpness"]);
    assert_eq!(varied[1].missing_paths, vec!["Gaming.AdaptiveSync", "Image.GammaNative"]);
    assert_eq!(
        profiles::from_data(Mode::User, &varied[0].profile.data).unwrap().value(cmd::IMAGE_SHARPNESS),
        Profile::new(Mode::User).value(cmd::IMAGE_SHARPNESS)
    );

    // Duplicate Type in one export is rejected.
    let dup_json = serde_json::to_string(&[&user, &user]).unwrap();
    assert_eq!(import_gi_export(&dup_json).unwrap_err(), ImportError::DuplicateMode("user"));
}
