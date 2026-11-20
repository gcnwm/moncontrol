//! Smoke tests running the compiled `moncontrol` binary as a child process
//! (offline paths only; no hardware required).

use serde_json::Value;
use std::process::Command;

fn bin() -> &'static str {
    env!("CARGO_BIN_EXE_moncontrol")
}

#[test]
fn offline_settings_json() {
    let out = Command::new(bin())
        .args(["settings", "--model", "mpg322ur_qd_oled_x24", "--json"])
        .output()
        .expect("spawn moncontrol");
    assert_eq!(out.status.code(), Some(0));
    assert!(out.stderr.is_empty());
    let v: Value = serde_json::from_slice(&out.stdout).expect("valid json");
    assert_eq!(v["model"], "mpg322ur_qd_oled_x24");
    assert!(v["settings"].as_array().unwrap().iter().any(|s| s["id"] == "brightness"));
}

#[test]
fn typo_flag_exits_2_with_single_json_object() {
    let out = Command::new(bin())
        .args(["set", "brightness", "69", "--aply", "--json"])
        .output()
        .expect("spawn moncontrol");
    assert_eq!(out.status.code(), Some(2));
    assert!(out.stderr.is_empty());
    let stdout = String::from_utf8(out.stdout).unwrap();
    assert_eq!(stdout.trim_end_matches('\n').lines().count(), 1);
    let v: Value = serde_json::from_str(stdout.trim()).expect("valid json");
    assert_eq!(v["error"]["kind"], "usage");
}

#[test]
fn help_exits_0() {
    let out = Command::new(bin()).arg("--help").output().expect("spawn moncontrol");
    assert_eq!(out.status.code(), Some(0));
    let stdout = String::from_utf8(out.stdout).unwrap();
    assert!(stdout.contains("moncontrol"));
    assert!(stdout.contains("get <id>"));
}
