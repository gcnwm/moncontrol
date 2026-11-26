use crate::commands::{execute, load_mode_profile};
use crate::backend::{CliBackend, CliMonitor};
use crate::output::{render_error, CliError, CommandOutcome};
use moncontrol_hid::{Applied, DeviceInfo, HidError};
use moncontrol_protocol::model::ModelId;
use moncontrol_protocol::plan::Plan;
use serde_json::Value;
use std::collections::HashMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

fn research() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../research")
}

fn load_report(name: &str) -> Vec<u8> {
    let text = std::fs::read_to_string(research().join(name)).expect("read research report");
    let rx = text.lines().rfind(|l| l.starts_with("RX=")).expect("RX line");
    let bytes: Vec<u8> = rx[3..].split('-').map(|h| u8::from_str_radix(h, 16).unwrap()).collect();
    assert_eq!(bytes.len(), 257);
    bytes[1..].to_vec()
}

fn gi_export_path() -> String {
    research().join("backup/current_config.txt").to_string_lossy().into_owned()
}

#[derive(Clone)]
struct FakeDevice {
    info: DeviceInfo,
    values: Vec<u8>,
    status: Vec<u8>,
    hdr: bool,
    mismatch_offsets: Vec<usize>,
    fail_apply_timeout: bool,
    fail_apply_post_write_read: bool,
}

#[derive(Default)]
struct FakeCalls {
    list_calls: usize,
    open_calls: usize,
    opened_paths: Vec<String>,
    read_stable_calls: usize,
    read_hdr_calls: usize,
    apply_calls: usize,
}

struct FakeState {
    order: Vec<String>,
    devices: HashMap<String, FakeDevice>,
    calls: FakeCalls,
}

#[derive(Clone)]
struct FakeCliBackend {
    state: Arc<Mutex<FakeState>>,
}

struct FakeCliMonitor {
    path: String,
    model: ModelId,
    state: Arc<Mutex<FakeState>>,
}

impl FakeCliBackend {
    fn empty() -> Self {
        Self {
            state: Arc::new(Mutex::new(FakeState {
                order: Vec::new(),
                devices: HashMap::new(),
                calls: FakeCalls::default(),
            })),
        }
    }

    fn single_x24() -> Self {
        let backend = Self::empty();
        backend.add_x24("/fake/x24-0", Some("SN001"));
        backend
    }

    fn add_x24(&self, path: &str, serial: Option<&str>) {
        let values = load_report("x24-presence-all-restored-values.txt");
        let status = load_report("x24-presence-all-restored-status.txt");
        let info = DeviceInfo {
            path: path.to_owned(),
            serial: serial.map(str::to_owned),
            product: Some("MPG 322UR X24".to_owned()),
            model: ModelId::Mpg322urQdOledX24,
        };
        let mut st = self.state.lock().unwrap();
        st.order.push(path.to_owned());
        st.devices.insert(
            path.to_owned(),
            FakeDevice {
                info,
                values,
                status,
                hdr: false,
                mismatch_offsets: Vec::new(),
                fail_apply_timeout: false,
                fail_apply_post_write_read: false,
            },
        );
    }

    fn set_hdr(&self, path: &str, hdr: bool) {
        let mut st = self.state.lock().unwrap();
        st.devices.get_mut(path).unwrap().hdr = hdr;
    }

    fn set_value_byte(&self, path: &str, offset: usize, byte: u8) {
        let mut st = self.state.lock().unwrap();
        st.devices.get_mut(path).unwrap().values[offset] = byte;
    }

    fn set_mismatch_offsets(&self, path: &str, offsets: Vec<usize>) {
        let mut st = self.state.lock().unwrap();
        st.devices.get_mut(path).unwrap().mismatch_offsets = offsets;
    }

    fn set_fail_apply_timeout(&self, path: &str, fail: bool) {
        let mut st = self.state.lock().unwrap();
        st.devices.get_mut(path).unwrap().fail_apply_timeout = fail;
    }

    fn set_fail_apply_post_write_read(&self, path: &str, fail: bool) {
        let mut st = self.state.lock().unwrap();
        st.devices.get_mut(path).unwrap().fail_apply_post_write_read = fail;
    }

    fn calls(&self) -> (usize, usize, Vec<String>, usize, usize, usize) {
        let c = &self.state.lock().unwrap().calls;
        (c.list_calls, c.open_calls, c.opened_paths.clone(), c.read_stable_calls, c.read_hdr_calls, c.apply_calls)
    }
}

impl CliBackend for FakeCliBackend {
    type Monitor = FakeCliMonitor;

    fn list(&self) -> Result<Vec<DeviceInfo>, HidError> {
        let mut st = self.state.lock().unwrap();
        st.calls.list_calls += 1;
        Ok(st.order.iter().map(|p| st.devices[p].info.clone()).collect())
    }

    fn open(&self, path: &str) -> Result<Self::Monitor, HidError> {
        let mut st = self.state.lock().unwrap();
        st.calls.open_calls += 1;
        st.calls.opened_paths.push(path.to_owned());
        let dev = st.devices.get(path).ok_or(HidError::NotFound)?;
        Ok(FakeCliMonitor {
            path: path.to_owned(),
            model: dev.info.model,
            state: Arc::clone(&self.state),
        })
    }
}

impl CliMonitor for FakeCliMonitor {
    fn model(&self) -> ModelId {
        self.model
    }

    fn read_stable(&self) -> Result<(Vec<u8>, Vec<u8>), HidError> {
        let mut st = self.state.lock().unwrap();
        st.calls.read_stable_calls += 1;
        let dev = st.devices.get(&self.path).ok_or(HidError::NotFound)?;
        Ok((dev.values.clone(), dev.status.clone()))
    }

    fn read_hdr(&self) -> Result<bool, HidError> {
        let mut st = self.state.lock().unwrap();
        st.calls.read_hdr_calls += 1;
        let dev = st.devices.get(&self.path).ok_or(HidError::NotFound)?;
        Ok(dev.hdr)
    }

    fn apply(&self, plan: &Plan) -> Result<Applied, HidError> {
        let mut st = self.state.lock().unwrap();
        st.calls.apply_calls += 1;
        let dev = st.devices.get_mut(&self.path).ok_or(HidError::NotFound)?;
        if dev.fail_apply_timeout {
            return Err(HidError::Timeout { what: "write acknowledgement" });
        }
        if dev.fail_apply_post_write_read {
            return Err(HidError::PostWriteRead(Box::new(HidError::Timeout {
                what: "a stable snapshot",
            })));
        }
        let mut after_values = plan.expected_values.clone();
        for &off in &dev.mismatch_offsets {
            if let Some(old) = dev.values.get(off).copied() {
                after_values[off] = old;
            }
        }
        let mismatched = self.model.verify(plan, &after_values);
        if mismatched.is_empty() {
            dev.values = after_values.clone();
        }
        Ok(Applied {
            values: after_values,
            status: dev.status.clone(),
            mismatched,
        })
    }
}

fn run(backend: &FakeCliBackend, argv: &[&str]) -> CommandOutcome {
    let args: Vec<OsString> = argv.iter().map(OsString::from).collect();
    execute(&args, backend)
}

fn parse_single_json(outcome: &CommandOutcome) -> Value {
    assert_eq!(outcome.stderr, "", "expected empty stderr in --json mode, got: {:?}", outcome.stderr);
    let trimmed = outcome.stdout.trim_end_matches('\n');
    assert_eq!(trimmed.lines().count(), 1, "expected strictly one JSON line on stdout, got: {:?}", outcome.stdout);
    serde_json::from_str(trimmed).expect("stdout must be valid JSON")
}

#[test]
fn set_brightness_69_dry_run_and_noop_70() {
    let backend = FakeCliBackend::single_x24();

    let out = run(&backend, &["set", "brightness", "69", "--json"]);
    assert_eq!(out.code, 0);
    let v = parse_single_json(&out);
    assert_eq!(v["model"], "mpg322ur_qd_oled_x24");
    assert_eq!(v["result"], "dry_run");
    assert_eq!(v["plan"]["id"], "brightness");
    assert_eq!(v["plan"]["value"], 69);
    let changes = v["plan"]["wire_changes"].as_array().unwrap();
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0]["offset"], 72);
    assert_eq!(changes[0]["from"], 0x30 + 70);
    assert_eq!(changes[0]["to"], 0x30 + 69);
    assert_eq!(backend.calls().5, 0);

    let noop = run(&backend, &["set", "brightness", "70", "--json"]);
    assert_eq!(noop.code, 0);
    let v_noop = parse_single_json(&noop);
    assert_eq!(v_noop["result"], "no_change");
    assert_eq!(v_noop["plan"]["wire_changes"].as_array().unwrap().len(), 0);
    assert_eq!(backend.calls().5, 0);
}

#[test]
fn set_mprt_requires_confirmation_with_effects() {
    let backend = FakeCliBackend::single_x24();
    let out = run(&backend, &["set", "mprt", "1", "--json"]);
    assert_eq!(out.code, 3);
    let v = parse_single_json(&out);
    assert_eq!(v["error"]["kind"], "refusal");
    assert_eq!(v["error"]["refusal"]["code"], "needs_confirmation");
    let fx = v["error"]["effects"].as_array().unwrap();
    assert!(fx.iter().any(|e| e["id"] == "adaptive_sync" && e["from"] == 1 && e["to"] == 0), "{v}");
    assert_eq!(backend.calls().5, 0);
}

#[test]
fn set_brightness_69_apply_mismatch_exits_4_and_never_resends() {
    let backend = FakeCliBackend::single_x24();
    backend.set_mismatch_offsets("/fake/x24-0", vec![72]);

    let out = run(&backend, &["set", "brightness", "69", "--apply", "--json"]);
    assert_eq!(out.code, 4);
    let v = parse_single_json(&out);
    assert_eq!(v["model"], "mpg322ur_qd_oled_x24");
    assert_eq!(v["result"], "unverified");
    assert_eq!(v["mismatched"], serde_json::json!([72]));
    assert_eq!(v["error"]["kind"], "verification_mismatch");
    assert!(v["plan"]["wire_changes"].is_array());
    assert_eq!(backend.calls().5, 1, "must apply once and never resend");
}

#[test]
fn set_brightness_69_apply_verified_exits_0() {
    let backend = FakeCliBackend::single_x24();
    let out = run(&backend, &["set", "brightness", "69", "--apply", "--json"]);
    assert_eq!(out.code, 0);
    let v = parse_single_json(&out);
    assert_eq!(v["model"], "mpg322ur_qd_oled_x24");
    assert_eq!(v["result"], "verified");
    assert_eq!(backend.calls().5, 1);

    let after = run(&backend, &["get", "brightness", "--json"]);
    assert_eq!(after.code, 0);
    let va = parse_single_json(&after);
    assert_eq!(va["setting"]["value"], 69);
    assert_eq!(va["setting"]["ui_value"], 69);
}

#[test]
fn mode_fps_requires_confirm_and_dry_runs_with_confirm() {
    let backend = FakeCliBackend::single_x24();
    let gi = gi_export_path();

    let unconfirmed = run(&backend, &["mode", "fps", "--gi", &gi, "--json"]);
    assert_eq!(unconfirmed.code, 3);
    let v1 = parse_single_json(&unconfirmed);
    assert_eq!(v1["error"]["kind"], "refusal");
    assert_eq!(v1["error"]["refusal"]["code"], "needs_confirmation");
    assert!(!v1["error"]["effects"].as_array().unwrap().is_empty());
    assert_eq!(backend.calls().5, 0);

    let confirmed = run(&backend, &["mode", "fps", "--gi", &gi, "--confirm", "--json"]);
    assert_eq!(confirmed.code, 0);
    let v2 = parse_single_json(&confirmed);
    assert_eq!(v2["model"], "mpg322ur_qd_oled_x24");
    assert_eq!(v2["result"], "dry_run");
    assert_eq!(v2["plan"]["id"], "mode");
    assert_eq!(backend.calls().5, 0);
}

#[test]
fn get_and_show_and_dump_json_contracts() {
    let backend = FakeCliBackend::single_x24();

    let bright = run(&backend, &["get", "brightness", "--json"]);
    assert_eq!(bright.code, 0);
    let vb = parse_single_json(&bright);
    assert_eq!(vb["model"], "mpg322ur_qd_oled_x24");
    assert_eq!(vb["hdr_active"], false);
    assert_eq!(vb["mode"], "user");
    assert_eq!(vb["setting"]["id"], "brightness");
    assert_eq!(vb["setting"]["value"], 70);
    assert_eq!(vb["setting"]["ui_value"], 70);

    let corner = run(&backend, &["get", "corner_uniformity", "--json"]);
    assert_eq!(corner.code, 0);
    let vc = parse_single_json(&corner);
    let proto_val = vc["setting"]["value"].as_i64().unwrap();
    let ui_val = vc["setting"]["ui_value"].as_i64().unwrap();
    assert_eq!(ui_val, proto_val + 1);

    let missing = run(&backend, &["get", "nope", "--json"]);
    assert_eq!(missing.code, 2);
    let vm = parse_single_json(&missing);
    assert_eq!(vm["error"]["kind"], "unknown_setting");

    let show = run(&backend, &["show", "--json"]);
    assert_eq!(show.code, 0);
    let vs = parse_single_json(&show);
    assert_eq!(vs["model"], "mpg322ur_qd_oled_x24");
    assert_eq!(vs["hdr_active"], false);
    assert_eq!(vs["snapshot"]["mode"], "user");

    let dump = run(&backend, &["dump", "--json"]);
    assert_eq!(dump.code, 0);
    let vd = parse_single_json(&dump);
    assert_eq!(vd["model"], "mpg322ur_qd_oled_x24");
    let vhex = vd["values"].as_str().unwrap();
    let shex = vd["status"].as_str().unwrap();
    assert_eq!(vhex.len(), 512);
    assert_eq!(shex.len(), 512);
    assert!(vhex.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_lowercase()));
    assert!(shex.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_lowercase()));
}

#[test]
fn device_selection_multiple_single_and_missing() {
    let backend = FakeCliBackend::empty();
    backend.add_x24("/fake/mon-a", Some("AAA"));
    backend.add_x24("/fake/mon-b", Some("BBB"));

    let ambig = run(&backend, &["show", "--json"]);
    assert_eq!(ambig.code, 2);
    let va = parse_single_json(&ambig);
    assert_eq!(va["error"]["kind"], "multiple_devices");
    let devs = va["error"]["devices"].as_array().unwrap();
    assert_eq!(devs.len(), 2);
    assert_eq!(devs[0]["path"], "/fake/mon-a");
    assert_eq!(devs[1]["path"], "/fake/mon-b");
    assert_eq!(backend.calls().1, 0, "must not open any device when ambiguous");
    assert_eq!(backend.calls().5, 0);

    let ambig_human = run(&backend, &["show"]);
    assert_eq!(ambig_human.code, 2);
    assert!(ambig_human.stderr.contains("/fake/mon-a"));
    assert!(ambig_human.stderr.contains("/fake/mon-b"));
    assert_eq!(backend.calls().1, 0);

    let missing_path = run(&backend, &["show", "--device", "/fake/nope", "--json"]);
    assert_eq!(missing_path.code, 1);
    let vm = parse_single_json(&missing_path);
    assert_eq!(vm["error"]["kind"], "not_found");
    assert_eq!(backend.calls().1, 0);

    let chosen = run(&backend, &["show", "--device", "/fake/mon-b", "--json"]);
    assert_eq!(chosen.code, 0);
    let vc = parse_single_json(&chosen);
    assert_eq!(vc["snapshot"]["mode"], "user");
    assert_eq!(backend.calls().1, 1);
    assert_eq!(backend.calls().2, vec!["/fake/mon-b"]);
}

#[test]
fn list_and_settings_with_zero_devices() {
    let backend = FakeCliBackend::empty();

    let list_out = run(&backend, &["list", "--json"]);
    assert_eq!(list_out.code, 0);
    let vl = parse_single_json(&list_out);
    assert_eq!(vl, serde_json::json!({ "devices": [] }));

    let no_dev_show = run(&backend, &["show", "--json"]);
    assert_eq!(no_dev_show.code, 1);
    assert_eq!(parse_single_json(&no_dev_show)["error"]["kind"], "not_found");

    let settings_out = run(&backend, &["settings", "--model", "mpg322ur_qd_oled_x24", "--json"]);
    assert_eq!(settings_out.code, 0);
    let vs = parse_single_json(&settings_out);
    assert_eq!(vs["model"], "mpg322ur_qd_oled_x24");
    assert_eq!(vs["model_key"], "mpg322ur_qd_oled_x24");
    assert!(vs["settings"].as_array().unwrap().iter().any(|s| s["id"] == "brightness"));

    let settings_default = run(&backend, &["--json", "settings"]);
    assert_eq!(settings_default.code, 0);
    assert_eq!(parse_single_json(&settings_default)["model_key"], "mpg322ur_qd_oled_x24");

    // Only `list` and `show` touched `list()`; `settings` did zero HID calls.
    assert_eq!(backend.calls().0, 2);
    assert_eq!(backend.calls().1, 0);
    assert_eq!(backend.calls().5, 0);
}

#[test]
fn argument_errors_exit_2_with_zero_backend_calls() {
    let cases: &[&[&str]] = &[
        &["set", "brightness", "69", "--aply", "--json"],
        &["get", "brightness", "--apply", "--json"],
        &["show", "--confirm", "--json"],
        &["show", "--device", "--json"],
        &["set", "brightness", "abc", "--json"],
        &["--json", "set", "brightness", "69", "--aply"],
        &["show", "--device", "a", "--device", "b", "--json"],
        &["settings", "--model", "unknown_model", "--json"],
        &["settings", "--model", "--json"],
        &["mode", "fps", "--json"],
        &["mode", "fps", "--gi", "--json"],
        &["list", "--device", "/dev/x", "--json"],
        &["list", "extra", "--json"],
        &["dump", "--apply", "--json"],
        &["get", "--json"],
        &["--json"],
        &["bogus", "--json"],
    ];

    for argv in cases {
        let backend = FakeCliBackend::single_x24();
        let out = run(&backend, argv);
        assert_eq!(out.code, 2, "expected exit 2 for {argv:?}, got {out:?}");
        let v = parse_single_json(&out);
        assert!(v["error"]["kind"].is_string(), "missing error.kind for {argv:?}: {v}");
        assert!(v["error"]["message"].is_string(), "missing error.message for {argv:?}: {v}");
        let (lists, opens, _, reads, hdrs, applies) = backend.calls();
        assert_eq!((lists, opens, reads, hdrs, applies), (0, 0, 0, 0, 0), "expected 0 backend calls for {argv:?}");
    }
}

#[test]
fn negative_values_and_hdr_and_apply_timeout() {
    let backend = FakeCliBackend::single_x24();
    let neg = run(&backend, &["set", "gamma", "-1", "--json"]);
    assert_eq!(neg.code, 3);
    let vn = parse_single_json(&neg);
    assert_eq!(vn["error"]["kind"], "refusal");
    assert_eq!(vn["error"]["refusal"]["code"], "out_of_domain");

    backend.set_hdr("/fake/x24-0", true);
    let hdr = run(&backend, &["set", "brightness", "50", "--json"]);
    assert_eq!(hdr.code, 3);
    assert_eq!(parse_single_json(&hdr)["error"]["refusal"]["code"], "hdr_active");

    backend.set_hdr("/fake/x24-0", false);
    backend.set_fail_apply_timeout("/fake/x24-0", true);
    let timeout = run(&backend, &["set", "brightness", "69", "--apply", "--json"]);
    assert_eq!(timeout.code, 1);
    assert_eq!(parse_single_json(&timeout)["error"]["kind"], "timeout");
    assert_eq!(backend.calls().5, 1, "timeout must not trigger a resend");
}

#[test]
fn mode_errors_and_bom_stripping() {
    let backend = FakeCliBackend::single_x24();
    let gi = gi_export_path();

    let bad_mode = run(&backend, &["mode", "nope", "--gi", &gi, "--json"]);
    assert_eq!(bad_mode.code, 2);
    assert_eq!(parse_single_json(&bad_mode)["error"]["kind"], "unknown_mode");

    let missing_file = run(&backend, &["mode", "fps", "--gi", "/nonexistent/gi_export.txt", "--json"]);
    assert_eq!(missing_file.code, 1);
    assert_eq!(parse_single_json(&missing_file)["error"]["kind"], "io_error");

    let raw = std::fs::read_to_string(&gi).unwrap();
    let with_bom = format!("\u{feff}{raw}");
    let loaded = load_mode_profile(&with_bom, Path::new("bom.txt"), ModelId::Mpg322urQdOledX24, "fps");
    assert!(loaded.is_ok(), "BOM-prefixed GI export should load cleanly");
}

#[test]
fn human_output_and_help_paths() {
    let backend = FakeCliBackend::single_x24();

    let help = run(&backend, &["--help"]);
    assert_eq!(help.code, 0);
    assert!(help.stdout.contains("USAGE:"));
    assert_eq!(help.stderr, "");
    assert_eq!(backend.calls().0, 0);

    let help_json = run(&backend, &["--help", "--json"]);
    assert_eq!(help_json.code, 0);
    assert!(parse_single_json(&help_json)["commands"].is_array());

    let get_corner = run(&backend, &["get", "corner_uniformity"]);
    assert_eq!(get_corner.code, 0);
    assert!(get_corner.stdout.contains("corner_uniformity"));
    assert!(get_corner.stdout.contains("protocol="));

    let dry_human = run(&backend, &["set", "brightness", "69"]);
    assert_eq!(dry_human.code, 0);
    assert!(dry_human.stdout.contains("dry run; add --apply to send"));
}

#[test]
fn set_brightness_69_apply_post_write_read_exits_4_and_never_resends() {
    let backend = FakeCliBackend::single_x24();
    backend.set_fail_apply_post_write_read("/fake/x24-0", true);

    let out = run(&backend, &["set", "brightness", "69", "--apply", "--json"]);
    assert_eq!(out.code, 4);
    let v = parse_single_json(&out);
    assert_eq!(v["model"], "mpg322ur_qd_oled_x24");
    assert_eq!(v["result"], "unverified");
    assert!(v["plan"]["wire_changes"].is_array());
    assert_eq!(v["mismatched"], serde_json::json!([]));
    assert_eq!(v["error"]["kind"], "verification_read_failed");
    assert!(
        v["error"]["message"]
            .as_str()
            .unwrap()
            .contains("write was sent, but post-write read-back failed"),
        "{v}"
    );
    assert_eq!(backend.calls().5, 1, "must apply once and never resend");

    let human = run(&backend, &["set", "brightness", "69", "--apply"]);
    assert_eq!(human.code, 4);
    assert!(human.stdout.contains("plan: brightness = 69"));
    assert!(human.stderr.contains("write was sent, but post-write read-back failed"));
    assert_eq!(backend.calls().5, 2, "must apply once per command and never resend");

    // Also verify CliError::from_hid maps PostWriteRead cleanly outside run_plan.
    let err = CliError::from_hid(HidError::PostWriteRead(Box::new(HidError::Timeout {
        what: "a stable snapshot",
    })));
    let rendered = render_error(err, true);
    assert_eq!(rendered.code, 4);
    let vr = parse_single_json(&rendered);
    assert_eq!(vr["error"]["kind"], "verification_read_failed");
}

#[test]
fn get_and_set_unknown_setting_exit_2_identically() {
    let backend = FakeCliBackend::single_x24();

    let get_out = run(&backend, &["get", "nope", "--json"]);
    assert_eq!(get_out.code, 2);
    let vg = parse_single_json(&get_out);
    assert_eq!(vg["error"]["kind"], "unknown_setting");

    let set_out = run(&backend, &["set", "nope", "1", "--json"]);
    assert_eq!(set_out.code, 2);
    let vs = parse_single_json(&set_out);
    assert_eq!(vs["error"]["kind"], "unknown_setting");
    assert_eq!(vs["error"]["message"], vg["error"]["message"]);
    assert_eq!(backend.calls().5, 0);
}

#[cfg(unix)]
#[test]
fn non_utf8_os_args_do_not_panic() {
    use std::os::unix::ffi::OsStringExt;

    let non_utf8 = OsString::from_vec(vec![0xff]);

    let backend_mode = FakeCliBackend::single_x24();
    let mode_args = vec![
        OsString::from("--json"),
        OsString::from("mode"),
        OsString::from("fps"),
        OsString::from("--gi"),
        non_utf8.clone(),
    ];
    let mode_out = execute(&mode_args, &backend_mode);
    assert_eq!(mode_out.code, 1);
    let vm = parse_single_json(&mode_out);
    assert_eq!(vm["error"]["kind"], "io_error");
    assert_eq!(backend_mode.calls().5, 0);

    for bad_args in [
        vec![
            OsString::from("--json"),
            OsString::from("set"),
            non_utf8.clone(),
            OsString::from("1"),
        ],
        vec![
            OsString::from("set"),
            non_utf8.clone(),
            OsString::from("1"),
            OsString::from("--json"),
        ],
        vec![
            OsString::from("--json"),
            OsString::from("show"),
            OsString::from("--device"),
            non_utf8.clone(),
        ],
        vec![
            OsString::from("--json"),
            OsString::from("settings"),
            OsString::from("--model"),
            non_utf8,
        ],
    ] {
        let backend = FakeCliBackend::single_x24();
        let out = execute(&bad_args, &backend);
        assert_eq!(out.code, 2, "expected exit 2 for {bad_args:?}: {out:?}");
        let v = parse_single_json(&out);
        assert_eq!(v["error"]["kind"], "usage");
        let (lists, opens, _, reads, hdrs, applies) = backend.calls();
        assert_eq!((lists, opens, reads, hdrs, applies), (0, 0, 0, 0, 0));
    }
}

#[test]
fn multi_icon_detection_and_parent_gated_level() {
    let backend = FakeCliBackend::single_x24();

    let settings_out = run(&backend, &["settings", "--model", "mpg322ur_qd_oled_x24", "--json"]);
    assert_eq!(settings_out.code, 0);
    let vs = parse_single_json(&settings_out);
    let det = vs["settings"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["id"] == "multi_icon_detection")
        .expect("multi_icon_detection must be in catalog");
    assert_eq!(det["group"], "oled_care");
    assert_eq!(det["domain"]["kind"], "bool");

    let dry = run(&backend, &["set", "multi_icon_detection", "0", "--json"]);
    assert_eq!(dry.code, 0);
    let vd = parse_single_json(&dry);
    assert_eq!(vd["result"], "dry_run");
    assert_eq!(vd["plan"]["id"], "multi_icon_detection");
    assert_eq!(vd["plan"]["value"], 0);
    let changes = vd["plan"]["wire_changes"].as_array().unwrap();
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0]["offset"], 178);
    assert_eq!(changes[0]["from"], 0x31);
    assert_eq!(changes[0]["to"], 0x30);
    assert_eq!(backend.calls().5, 0);

    backend.set_value_byte("/fake/x24-0", 178, 0x30);
    let gated = run(&backend, &["set", "multi_icon_level", "1", "--json"]);
    assert_eq!(gated.code, 3);
    let vg = parse_single_json(&gated);
    assert_eq!(vg["error"]["kind"], "refusal");
    assert_eq!(vg["error"]["refusal"]["code"], "not_available");
    assert_eq!(vg["error"]["refusal"]["id"], "multi_icon_level");
    assert_eq!(backend.calls().5, 0);
}

#[test]
fn phase_6_2_settings_catalog_gating_and_rgb() {
    let backend = FakeCliBackend::single_x24();

    let settings_out = run(&backend, &["settings", "--model", "mpg322ur_qd_oled_x24", "--json"]);
    assert_eq!(settings_out.code, 0);
    let vs = parse_single_json(&settings_out);
    let list = vs["settings"].as_array().unwrap();
    for id in [
        "alarm_clock_min_1",
        "alarm_clock_sec_1",
        "alarm_clock_min_2",
        "alarm_clock_sec_2",
        "alarm_clock_min_3",
        "alarm_clock_sec_3",
        "alarm_clock_min_4",
        "alarm_clock_sec_4",
        "alarm_clock_x",
        "alarm_clock_y",
        "refresh_rate_x",
        "refresh_rate_y",
        "pip_x",
        "pip_y",
        "ai_brightness_custom",
        "rgb_led",
        "rgb_brightness",
    ] {
        assert!(list.iter().any(|s| s["id"] == id), "missing {id} in settings catalog");
    }

    // ai_brightness == 0 in fixture -> ai_brightness_custom exits 3 (not_available).
    let gated = run(&backend, &["set", "ai_brightness_custom", "69", "--json"]);
    assert_eq!(gated.code, 3);
    let vg = parse_single_json(&gated);
    assert_eq!(vg["error"]["kind"], "refusal");
    assert_eq!(vg["error"]["refusal"]["code"], "not_available");
    assert_eq!(vg["error"]["refusal"]["id"], "ai_brightness_custom");

    // rgb_led == 1 -> rgb_brightness 60 dry-runs touching only offset 133.
    backend.set_value_byte("/fake/x24-0", 132, 0x31);
    backend.set_value_byte("/fake/x24-0", 133, 0x30 + 40);
    let rgb_bri = run(&backend, &["set", "rgb_brightness", "60", "--json"]);
    assert_eq!(rgb_bri.code, 0);
    let vr = parse_single_json(&rgb_bri);
    assert_eq!(vr["result"], "dry_run");
    assert_eq!(vr["plan"]["id"], "rgb_brightness");
    assert_eq!(vr["plan"]["value"], 60);
    let changes = vr["plan"]["wire_changes"].as_array().unwrap();
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0]["offset"], 133);
    assert_eq!(changes[0]["from"], 0x30 + 40);
    assert_eq!(changes[0]["to"], 0x30 + 60);

    // Glow Sync (rgb_led = 2) is excluded -> exits 3 (out_of_domain).
    let glow = run(&backend, &["set", "rgb_led", "2", "--json"]);
    assert_eq!(glow.code, 3);
    let vglow = parse_single_json(&glow);
    assert_eq!(vglow["error"]["kind"], "refusal");
    assert_eq!(vglow["error"]["refusal"]["code"], "out_of_domain");
    assert_eq!(vglow["error"]["refusal"]["id"], "rgb_led");
    assert_eq!(backend.calls().5, 0);
}
