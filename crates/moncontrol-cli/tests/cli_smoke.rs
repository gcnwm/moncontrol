//! Smoke tests running the compiled `moncontrol` binary as a child process
//! (offline paths only; no hardware required).

use serde_json::Value;
use std::process::Command;

fn bin() -> &'static str {
    env!("CARGO_BIN_EXE_moncontrol")
}

#[test]
fn device_command_requires_a_listening_app() {
    #[cfg(unix)]
    let endpoint = format!("/tmp/mc-absent-{}.sock", std::process::id());
    #[cfg(windows)]
    let endpoint = format!(r"\\.\pipe\mc-absent-{}", std::process::id());
    let out =
        Command::new(bin()).env(moncontrol_ipc::ENV_IPC_ENDPOINT, endpoint).args(["list", "--json"]).output().unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert!(out.stderr.is_empty());
    let json: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(json["error"]["kind"], "app_not_running");
}

#[test]
fn typo_flag_exits_2_with_single_json_object() {
    let out =
        Command::new(bin()).args(["set", "brightness", "69", "--aply", "--json"]).output().expect("spawn moncontrol");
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

#[cfg(unix)]
#[test]
fn non_utf8_gi_path_emits_single_json_and_does_not_panic() {
    use std::ffi::OsString;
    use std::os::unix::ffi::OsStringExt;

    let non_utf8 = OsString::from_vec(vec![0xff]);
    let out = Command::new(bin())
        .args([
            OsString::from("--json"),
            OsString::from("mode"),
            OsString::from("fps"),
            OsString::from("--gi"),
            non_utf8,
        ])
        .output()
        .expect("spawn moncontrol");
    assert_ne!(out.status.code(), Some(101));
    assert!(matches!(out.status.code(), Some(1 | 2)), "unexpected status: {:?}", out.status);
    assert!(out.stderr.is_empty(), "expected empty stderr, got: {:?}", String::from_utf8_lossy(&out.stderr));
    let stdout = String::from_utf8(out.stdout).expect("stdout must be UTF-8 JSON");
    assert_eq!(stdout.trim_end_matches('\n').lines().count(), 1);
    let v: Value = serde_json::from_str(stdout.trim()).expect("valid json");
    assert!(v["error"]["kind"].is_string(), "{v}");
    assert!(v["error"]["message"].is_string(), "{v}");
}

#[cfg(unix)]
#[test]
fn non_utf8_setting_operand_exits_2_with_usage_json() {
    use std::ffi::OsString;
    use std::os::unix::ffi::OsStringExt;

    let non_utf8 = OsString::from_vec(vec![0xff]);
    let out = Command::new(bin())
        .args([OsString::from("--json"), OsString::from("set"), non_utf8, OsString::from("1")])
        .output()
        .expect("spawn moncontrol");
    assert_eq!(out.status.code(), Some(2));
    assert!(out.stderr.is_empty(), "expected empty stderr, got: {:?}", String::from_utf8_lossy(&out.stderr));
    let stdout = String::from_utf8(out.stdout).expect("stdout must be UTF-8 JSON");
    assert_eq!(stdout.trim_end_matches('\n').lines().count(), 1);
    let v: Value = serde_json::from_str(stdout.trim()).expect("valid json");
    assert_eq!(v["error"]["kind"], "usage");
}
