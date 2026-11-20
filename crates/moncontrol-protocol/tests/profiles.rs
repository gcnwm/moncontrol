//! Import of a real Gaming Intelligence export (`research/backup/current_config.txt`).

use moncontrol_protocol::model::ModelId;
use moncontrol_protocol::models::mpg322ur_x24::{profiles, Mode};
use moncontrol_protocol::profiles::{import_gi_export, ImportError, ModeProfile};
use std::collections::BTreeSet;
use std::path::PathBuf;

fn export() -> String {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../research/backup/current_config.txt");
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
fn malformed_exports_are_rejected() {
    assert_eq!(import_gi_export("{}").unwrap_err(), ImportError::NotAnArray);
    assert_eq!(import_gi_export("[]").unwrap_err(), ImportError::Empty);
    assert!(matches!(import_gi_export("[").unwrap_err(), ImportError::Json(_)));
    assert_eq!(import_gi_export(r#"[{"ModelIndex": 999}]"#).unwrap_err(), ImportError::UnknownModel(999));
    assert_eq!(import_gi_export(r#"[{"ModelIndex": 142}, {"ModelIndex": 126}]"#).unwrap_err(), ImportError::MixedModels);
    let wrong_mode = r#"[{"ModelIndex": 142, "Type": 1, "CurMode": {"CmdValue": 1}}]"#;
    assert_eq!(import_gi_export(wrong_mode).unwrap_err(), ImportError::ModeMismatch { app_type: 1, cur_mode: 1 });
}
