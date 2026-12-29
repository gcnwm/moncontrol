use moncontrol_cli::CommandOutcome;
use moncontrol_daemon::{Applied, DeviceInfo, HidError, PROBE_BATCH, ProbeBatch, ProbeCandidate, ProbeReply};
use moncontrol_protocol::model::ModelId;
use moncontrol_protocol::plan::ExecutablePlan;
use moncontrol_protocol::short::READS;
use serde_json::Value;
use std::collections::HashMap;
use std::ffi::OsString;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

fn research() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../research")
}

fn load_report(name: &str) -> Vec<u8> {
    let text = std::fs::read_to_string(research().join("snapshots").join(name)).expect("read research report");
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
    fail_hdr: bool,
    bad_hdr: bool,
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
    tx_calls: usize,
}

struct FakeState {
    order: Vec<String>,
    devices: HashMap<String, FakeDevice>,
    calls: FakeCalls,
    open_results: HashMap<String, Option<ModelId>>,
    candidates: Vec<ProbeCandidate>,
    probe_index: Option<u8>,
    probe_uart: Option<u8>,
    probe_replies: HashMap<u16, Vec<u8>>,
    probed: Vec<(String, Vec<u16>, bool)>,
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
                open_results: HashMap::new(),
                candidates: Vec::new(),
                probe_index: Some(112),
                probe_uart: Some(21),
                probe_replies: HashMap::new(),
                probed: Vec::new(),
            })),
        }
    }

    fn short_monitor(m: moncontrol_protocol::short_models::ShortModel) -> Self {
        let backend = FakeCliBackend::single_mpg322ur_qd_oled_x24();
        {
            let mut state = backend.state.lock().unwrap();
            let dev = state.devices.get_mut("/fake/mpg322ur_qd_oled_x24-0").unwrap();
            dev.info.model = ModelId::Short(m);
            dev.values = b"5b00150V21\r".to_vec();
            dev.status.clear();
            for &id in m.reads(Some(21)) {
                dev.values.extend_from_slice(match id {
                    158 => b"5b004;0123\r",
                    40 => b"5b00434123\r",
                    125 => b"5b00;23002\r",
                    16 => b"5b00400070\r",
                    50 if m == moncontrol_protocol::short_models::ShortModel::Mpg341cqr => b"5b00120014\r",
                    50 => b"5b00120013\r",
                    _ => &[0; 11],
                });
            }
        }
        backend
    }

    fn single_mpg322ur_qd_oled_x24() -> Self {
        let backend = Self::empty();
        backend.add_mpg322ur_qd_oled_x24("/fake/mpg322ur_qd_oled_x24-0", Some("SN001"));
        backend
    }

    fn add_mpg322ur_qd_oled_x24(&self, path: &str, serial: Option<&str>) {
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
                fail_hdr: false,
                bad_hdr: false,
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

    fn set_hdr_reports(&self, path: &str) {
        let mut st = self.state.lock().unwrap();
        let dev = st.devices.get_mut(path).unwrap();
        dev.values = load_report("x24-hdr-on-values.txt");
        dev.status = load_report("x24-hdr-on-status.txt");
        dev.hdr = true;
    }

    fn set_fail_hdr(&self, path: &str, fail: bool) {
        let mut st = self.state.lock().unwrap();
        st.devices.get_mut(path).unwrap().fail_hdr = fail;
    }

    fn set_bad_hdr(&self, path: &str, bad: bool) {
        let mut st = self.state.lock().unwrap();
        st.devices.get_mut(path).unwrap().bad_hdr = bad;
    }

    fn tx_calls(&self) -> usize {
        self.state.lock().unwrap().calls.tx_calls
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

impl FakeCliBackend {
    fn list(&self) -> Result<Vec<DeviceInfo>, HidError> {
        let mut st = self.state.lock().unwrap();
        st.calls.list_calls += 1;
        Ok(st.order.iter().map(|p| st.devices[p].info.clone()).collect())
    }

    fn open(&self, path: &str) -> Result<FakeCliMonitor, HidError> {
        let mut st = self.state.lock().unwrap();
        st.calls.open_calls += 1;
        st.calls.opened_paths.push(path.to_owned());
        let dev = st.devices.get(path).ok_or(HidError::NotFound)?;
        Ok(FakeCliMonitor {
            path: path.to_owned(),
            model: st.open_results.get(path).copied().unwrap_or(Some(dev.info.model)).ok_or(HidError::NotFound)?,
            state: Arc::clone(&self.state),
        })
    }

    fn probe_candidates(&self) -> Result<Vec<ProbeCandidate>, HidError> {
        Ok(self.state.lock().unwrap().candidates.clone())
    }

    fn probe(&self, path: &str, ids: &[u16], pause: bool) -> Result<ProbeBatch, HidError> {
        let mut st = self.state.lock().unwrap();
        st.probed.push((path.to_owned(), ids.to_vec(), pause));
        let replies = ids
            .iter()
            .map(|id| ProbeReply { id: *id, raw: st.probe_replies.get(id).cloned().unwrap_or_default() })
            .collect();
        Ok(ProbeBatch {
            model_index: st.probe_index,
            uart_version: st.probe_uart,
            replies,
            elapsed: Duration::from_millis(10),
        })
    }
}

impl FakeCliMonitor {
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
        if dev.fail_hdr {
            return Err(HidError::Timeout { what: "HDR status" });
        }
        if dev.bad_hdr {
            return Err(HidError::BadResponse { what: "HDR", raw: b"5b00190002\r".to_vec() });
        }
        Ok(dev.hdr)
    }

    fn apply(&self, plan: &ExecutablePlan) -> Result<Applied, HidError> {
        let mut st = self.state.lock().unwrap();
        st.calls.apply_calls += 1;
        let dev = st.devices.get_mut(&self.path).ok_or(HidError::NotFound)?;
        if dev.fail_apply_timeout {
            return Err(HidError::Timeout { what: "write acknowledgement" });
        }
        if dev.fail_apply_post_write_read {
            return Err(HidError::PostWriteRead(Box::new(HidError::Timeout { what: "a stable snapshot" })));
        }
        let mut after_values = plan.expected_values().to_vec();
        for &off in &dev.mismatch_offsets {
            if let Some(old) = dev.values.get(off).copied() {
                after_values[off] = old;
            }
        }
        let mismatched = self.model.verify(plan, &after_values);
        if mismatched.is_empty() {
            dev.values = after_values.clone();
        }
        Ok(Applied { values: after_values, status: dev.status.clone(), mismatched })
    }

    fn transaction<R>(&self, f: impl FnOnce(&Self) -> Result<R, HidError>) -> Result<R, HidError> {
        {
            let mut st = self.state.lock().unwrap();
            st.calls.tx_calls += 1;
        }
        f(self)
    }
}

use ipc_routing_tests::execute;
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

fn candidate(path: &str, vendor_id: u16, product_id: u16, msi: bool) -> ProbeCandidate {
    ProbeCandidate {
        path: path.to_owned(),
        product: Some("MSI Monitor".to_owned()),
        vendor_id,
        product_id,
        interface: 0,
        msi,
    }
}

/// A monitor (index 112), which has no `ModelId`. It sends malformed replies unless told otherwise.
fn unsupported_monitor() -> FakeCliBackend {
    let backend = FakeCliBackend::empty();
    let mut st = backend.state.lock().unwrap();
    st.candidates = vec![candidate("/fake/secret-path", 0x1462, 0x3FA4, true)];
    st.probe_replies = READS.iter().map(|r| (r.id, b"malformed".to_vec())).collect();
    st.probe_replies.insert(16, b"5b00400070\r".to_vec());
    st.probe_replies.insert(17, b"garbage".to_vec());
    st.probe_replies.insert(18, Vec::new());
    st.probe_replies.insert(40, b"5b00434\x90\x91\x94\r".to_vec());
    st.probe_replies.insert(50, b"5b00120011\r".to_vec());
    drop(st);
    backend
}

#[test]
fn probe_reports_an_unsupported_monitor_without_identifying_it() {
    let backend = unsupported_monitor();
    let out = run(&backend, &["probe", "--json"]);
    assert_eq!(out.code, 0);
    let v = parse_single_json(&out);
    assert_eq!(v["usb"], serde_json::json!({ "vendor_id": "1462", "product_id": "3FA4", "interface": 0 }));
    assert_eq!((&v["model_index"], &v["model"], &v["uart_version"]), (&112.into(), &Value::Null, &21.into()));
    assert_eq!(v["pause"], true);
    assert_eq!(v["elapsed_ms"], 330, "33 batches of 10 ms");
    assert_eq!(v["replies"].as_array().unwrap().len(), READS.len());
    let reply = |id: u16| v["replies"].as_array().unwrap().iter().find(|r| r["id"] == id).unwrap().clone();
    assert_eq!(
        reply(16),
        serde_json::json!({
            "id": 16, "name": "Brightness", "status": "value", "value": 70, "raw": "5b00400070\\r",
        })
    );
    assert_eq!(reply(40)["value"], serde_json::json!([96, 97, 100]));
    assert_eq!(reply(50)["value"], "11");
    assert_eq!(reply(17)["status"], "malformed");
    assert_eq!(reply(18)["status"], "no_reply");

    let human = run(&backend, &["probe", "--fast"]);
    assert_eq!(human.code, 0);
    for line in [
        "1462:3FA4 interface 0",
        "Model index:  112",
        "Supported:    no",
        "UART version: 21",
        "98 commands in 330 ms (no pause)",
    ] {
        assert!(human.stdout.contains(line), "{line}: {}", human.stdout);
    }
    for text in [&out.stdout, &human.stdout] {
        assert!(!text.contains("secret-path"), "{text}");
    }
    let st = backend.state.lock().unwrap();
    assert!(st.probed.iter().all(|(_, ids, _)| ids.len() <= PROBE_BATCH));
    assert_eq!((st.probed[0].2, st.probed.last().unwrap().2), (true, false), "--fast skips the pause");
    assert_eq!(st.calls.open_calls, 0, "opening refuses this model");
}

#[test]
fn probe_picks_only_an_msi_usb_id_by_itself() {
    let backend = unsupported_monitor();
    let other = candidate("/fake/other", 0x0416, 0x5020, false);
    let set = |c: Vec<ProbeCandidate>| backend.state.lock().unwrap().candidates = c;
    let probed = || std::mem::take(&mut backend.state.lock().unwrap().probed);

    set(vec![other.clone()]);
    let out = run(&backend, &["probe"]);
    assert_eq!(out.code, 1);
    assert!(out.stderr.contains("/fake/other  0416:5020"), "{}", out.stderr);
    assert!(probed().is_empty());

    assert_eq!(run(&backend, &["probe", "--device", "/fake/other"]).code, 0);
    assert!(probed().iter().all(|p| p.0 == "/fake/other"));

    set(vec![other, candidate("/fake/a", 0x1462, 0x3FA4, true)]);
    assert_eq!(run(&backend, &["probe"]).code, 0);
    assert!(probed().iter().all(|p| p.0 == "/fake/a"));

    set(vec![candidate("/fake/a", 0x1462, 0x3FA4, true), candidate("/fake/b", 0x1462, 0x3FA3, true)]);
    let out = run(&backend, &["probe", "--json"]);
    assert_eq!((out.code, &parse_single_json(&out)["error"]["kind"]), (2, &"multiple_devices".into()));
    assert_eq!(run(&backend, &["probe", "--device", "/fake/missing"]).code, 1);
    set(Vec::new());
    assert_eq!(run(&backend, &["probe"]).code, 1);
    assert!(probed().is_empty());
}

#[test]
fn probe_calls_a_model_supported_only_on_its_own_usb_id() {
    let backend = unsupported_monitor();
    backend.state.lock().unwrap().probe_index = Some(142);
    let model = || parse_single_json(&run(&backend, &["probe", "--json"]))["model"].clone();
    assert_eq!(model(), "mpg322ur_qd_oled_x24");
    backend.state.lock().unwrap().candidates[0].product_id = 0x3FA3;
    assert_eq!(model(), Value::Null, "Monitor::open refuses this pair");
}

#[test]
fn probe_reads_on_past_silent_commands() {
    let backend = unsupported_monitor();
    {
        // It answers only the UART version query and the last command.
        let mut st = backend.state.lock().unwrap();
        st.probe_index = None;
        st.probe_replies.retain(|id, _| *id == 201);
    }
    let v = parse_single_json(&run(&backend, &["probe", "--json"]));
    assert_eq!(v["stopped_early"], false);
    let replies = v["replies"].as_array().unwrap();
    assert_eq!(replies.len(), READS.len());
    assert_eq!((&replies[0]["status"], &replies[97]["status"]), (&"no_reply".into(), &"malformed".into()));
}

#[test]
fn probe_gives_up_on_a_silent_monitor_and_rejects_write_flags() {
    let backend = unsupported_monitor();
    {
        let mut st = backend.state.lock().unwrap();
        (st.probe_index, st.probe_uart) = (None, None);
        st.probe_replies.clear();
    }
    let v = parse_single_json(&run(&backend, &["probe", "--json"]));
    assert_eq!(v["stopped_early"], true);
    assert_eq!(v["replies"].as_array().unwrap().len(), PROBE_BATCH);
    assert_eq!(backend.state.lock().unwrap().probed.len(), 1);

    for argv in [&["probe", "--apply"][..], &["probe", "--confirm"], &["probe", "5b00400070"], &["show", "--fast"]] {
        assert_eq!(run(&backend, argv).code, 2, "{argv:?}");
    }
    assert_eq!(backend.state.lock().unwrap().probed.len(), 1);
}

#[test]
fn set_brightness_69_dry_run_and_noop_70() {
    let backend = FakeCliBackend::single_mpg322ur_qd_oled_x24();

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
    let backend = FakeCliBackend::single_mpg322ur_qd_oled_x24();
    let out = run(&backend, &["set", "mprt", "1", "--json"]);
    assert_eq!(out.code, 3);
    let v = parse_single_json(&out);
    assert_eq!(v["error"]["kind"], "refusal");
    assert_eq!(v["error"]["refusal"]["code"], "needs_confirmation");
    let fx = v["error"]["effects"].as_array().unwrap();
    assert!(fx.iter().any(|e| e["id"] == "adaptive_sync" && e["from"] == 1 && e["to"] == 0), "{v}");
    assert_eq!(v["error"]["fingerprint"].as_str().unwrap().len(), 16);
    assert_eq!(v["error"]["from_mode"], "user");
    assert_eq!(v["error"]["change"], serde_json::json!({ "kind": "setting", "id": "mprt", "from": 0, "to": 1 }));
    assert_eq!(backend.calls().5, 0);

    let human = run(&backend, &["set", "mprt", "1"]);
    assert_eq!(human.code, 3);
    let fp = v["error"]["fingerprint"].as_str().unwrap();
    assert!(
        human.stderr.contains(&format!("re-run with --confirm-plan {fp} --from-mode user --apply")),
        "{}",
        human.stderr
    );
    assert!(
        human.stderr.contains("  MPRT: Off (0) -> On (1)\n  Adaptive-Sync: On (1) -> Off (0)\n"),
        "{}",
        human.stderr
    );
}

#[test]
fn adaptive_dim_is_read_only_and_ai_brightness_names_its_effect() {
    let backend = FakeCliBackend::single_mpg322ur_qd_oled_x24();
    {
        let mut state = backend.state.lock().unwrap();
        let dev = state.devices.get_mut("/fake/mpg322ur_qd_oled_x24-0").unwrap();
        dev.values = load_report("x24-presence-adaptive-dim-on-values.txt");
        dev.status = load_report("x24-presence-adaptive-dim-on-status.txt");
    }
    let settings = run(&backend, &["settings", "--json"]);
    assert_eq!(settings.code, 0);
    let catalog = parse_single_json(&settings);
    let dim = catalog["settings"].as_array().unwrap().iter().find(|s| s["id"] == "adaptive_dim").unwrap();
    assert_eq!(dim["risk"], "blocked");
    assert_eq!(dim["domain"]["kind"], "bool");

    let get = run(&backend, &["get", "adaptive_dim", "--json"]);
    assert_eq!(get.code, 0);
    let dim = parse_single_json(&get);
    assert_eq!(dim["setting"]["value"], 1);
    assert_eq!(dim["setting"]["available"], true);
    assert_eq!(dim["setting"]["writable"], false);
    let blocked = run(&backend, &["set", "adaptive_dim", "0", "--json"]);
    assert_eq!(blocked.code, 3);
    assert_eq!(parse_single_json(&blocked)["error"]["refusal"]["code"], "blocked");

    let unconfirmed = run(&backend, &["set", "ai_brightness", "1", "--json"]);
    assert_eq!(unconfirmed.code, 3);
    let json = parse_single_json(&unconfirmed);
    assert_eq!(json["error"]["refusal"]["code"], "needs_confirmation");
    let effects = serde_json::json!([{ "id": "adaptive_dim", "from": 1, "to": 0 }]);
    assert_eq!(json["error"]["effects"], effects);
    let fp = json["error"]["fingerprint"].as_str().unwrap();
    let text = run(&backend, &["set", "ai_brightness", "1"]);
    assert_eq!(text.code, 3);
    assert!(text.stderr.contains("AI Brightness: Off (0) -> Auto (1)"), "{}", text.stderr);
    assert!(text.stderr.contains("Adaptive Dim: On (1) -> Off (0)"), "{}", text.stderr);
    assert!(text.stderr.contains(&format!("--confirm-plan {fp} --from-mode user --apply")), "{}", text.stderr);

    let preview = run(&backend, &["set", "ai_brightness", "1", "--confirm", "--json"]);
    assert_eq!(preview.code, 0);
    let plan = parse_single_json(&preview);
    assert_eq!(plan["result"], "dry_run");
    assert_eq!(plan["plan"]["effects"], effects);
    assert_eq!(plan["fingerprint"], fp);
    let offsets: Vec<_> =
        plan["plan"]["wire_changes"].as_array().unwrap().iter().map(|ch| ch["offset"].as_u64().unwrap()).collect();
    assert_eq!(offsets, vec![28, 29]);
    assert_eq!(backend.calls().5, 0);

    let applied =
        run(&backend, &["set", "ai_brightness", "1", "--confirm-plan", fp, "--from-mode", "user", "--apply", "--json"]);
    assert_eq!(applied.code, 0);
    assert_eq!(parse_single_json(&applied)["result"], "verified");
    assert_eq!(backend.calls().5, 1);
    let after = run(&backend, &["get", "adaptive_dim", "--json"]);
    assert_eq!(after.code, 0);
    assert_eq!(parse_single_json(&after)["setting"]["value"], 0);
}

#[test]
fn confirm_preview_prints_the_exact_rerun_command() {
    let backend = FakeCliBackend::single_mpg322ur_qd_oled_x24();
    let human = run(&backend, &["set", "brightness", "69", "--confirm"]);
    assert_eq!(human.code, 0);
    let fp = human.stdout.lines().find_map(|l| l.strip_prefix("fingerprint: ")).unwrap().to_owned();
    assert!(
        human.stdout.contains(&format!("re-run with --confirm-plan {fp} --from-mode user --apply")),
        "{}",
        human.stdout
    );
    assert!(!human.stdout.contains("add --apply"), "{}", human.stdout);

    let json = parse_single_json(&run(&backend, &["set", "brightness", "69", "--confirm", "--json"]));
    assert_eq!(json["result"], "dry_run");
    assert_eq!(json["fingerprint"], fp.as_str());
    assert_eq!(json["from_mode"], "user");
    assert_eq!(json["change"], serde_json::json!({ "kind": "setting", "id": "brightness", "from": 70, "to": 69 }));

    let plain = run(&backend, &["set", "brightness", "69"]);
    assert!(plain.stdout.contains("dry run; add --apply to send"), "{}", plain.stdout);
    assert_eq!(backend.calls().5, 0);
}

#[test]
fn bare_confirm_with_apply_is_refused_before_the_device_is_opened() {
    let backend = FakeCliBackend::single_mpg322ur_qd_oled_x24();
    for argv in [
        vec!["set", "brightness", "69", "--confirm", "--apply"],
        vec!["mode", "fps", "--gi", &gi_export_path(), "--confirm", "--apply"],
    ] {
        let human = run(&backend, &argv);
        assert_eq!(human.code, 3, "{argv:?}");
        assert!(
            human.stderr.contains("--confirm only previews; to send, confirm the reviewed plan with its fingerprint (--confirm-plan <fp>); nothing was sent"),
            "{}",
            human.stderr
        );
        let mut json_argv = argv.clone();
        json_argv.push("--json");
        let v = parse_single_json(&run(&backend, &json_argv));
        assert_eq!(v["error"]["refusal"]["code"], "unreviewed_confirm");
    }
    assert_eq!(backend.calls().0, 0, "the device must not be listed or opened");
    assert_eq!(backend.calls().5, 0);
}

#[test]
fn a_moved_value_shows_the_new_change_in_the_second_prompt() {
    let backend = FakeCliBackend::single_mpg322ur_qd_oled_x24();
    let preview = parse_single_json(&run(&backend, &["set", "brightness", "69", "--confirm", "--json"]));
    let fp = preview["fingerprint"].as_str().unwrap().to_owned();

    backend.set_value_byte("/fake/mpg322ur_qd_oled_x24-0", 72, 0x30 + 20);
    let json = parse_single_json(&run(
        &backend,
        &["set", "brightness", "69", "--confirm-plan", &fp, "--from-mode", "user", "--apply", "--json"],
    ));
    assert_eq!(json["error"]["refusal"]["code"], "plan_changed");
    assert_eq!(
        json["error"]["change"],
        serde_json::json!({ "kind": "setting", "id": "brightness", "from": 20, "to": 69 })
    );
    assert_eq!(json["error"]["from_mode"], "user");
    let new_fp = json["error"]["fingerprint"].as_str().unwrap().to_owned();
    assert_ne!(new_fp, fp);

    let human = run(&backend, &["set", "brightness", "69", "--confirm-plan", &fp, "--from-mode", "user", "--apply"]);
    assert_eq!(human.code, 3);
    assert!(human.stderr.contains("  Brightness: 20 -> 69\n"), "{}", human.stderr);
    assert!(
        human.stderr.contains(&format!("re-run with --confirm-plan {new_fp} --from-mode user --apply")),
        "{}",
        human.stderr
    );
    assert_eq!(backend.calls().5, 0);
}

#[test]
fn mode_confirm_plan_needs_the_starting_mode() {
    let backend = FakeCliBackend::single_mpg322ur_qd_oled_x24();
    let gi = gi_export_path();
    let fp = "0123456789abcdef";
    for argv in [
        vec!["mode", "fps", "--gi", &gi, "--confirm-plan", fp, "--apply", "--json"],
        vec!["mode", "fps", "--gi", &gi, "--from-mode", "user", "--json"],
        vec!["mode", "fps", "--gi", &gi, "--confirm-plan", fp, "--from-mode", "nope", "--json"],
        vec!["set", "brightness", "69", "--from-mode", "user", "--json"],
        vec!["show", "--from-mode", "user", "--json"],
    ] {
        let out = run(&backend, &argv);
        assert_eq!(out.code, 2, "{argv:?}");
        assert_eq!(parse_single_json(&out)["error"]["kind"], "usage", "{argv:?}");
    }
    assert_eq!(backend.calls().0, 0);
    assert_eq!(backend.calls().5, 0);
}

#[test]
fn a_mismatched_starting_mode_sends_nothing() {
    let backend = FakeCliBackend::single_mpg322ur_qd_oled_x24();
    let gi = gi_export_path();
    let fp = parse_single_json(&run(&backend, &["mode", "fps", "--gi", &gi, "--confirm", "--json"]))["fingerprint"]
        .as_str()
        .unwrap()
        .to_owned();
    let out =
        run(&backend, &["mode", "fps", "--gi", &gi, "--confirm-plan", &fp, "--from-mode", "rts", "--apply", "--json"]);
    assert_eq!(out.code, 3);
    let v = parse_single_json(&out);
    assert_eq!(v["error"]["refusal"]["code"], "mode_changed");
    assert_eq!(v["error"]["refusal"]["expected"], "rts");
    assert_eq!(v["error"]["refusal"]["found"], "user");
    assert_eq!(backend.calls().5, 0);
}

#[test]
fn confirm_plan_applies_only_the_reviewed_plan() {
    let backend = FakeCliBackend::single_mpg322ur_qd_oled_x24();
    let refusal = parse_single_json(&run(&backend, &["set", "mprt", "1", "--json"]));
    let old_fp = refusal["error"]["fingerprint"].as_str().unwrap().to_owned();

    let dry = parse_single_json(&run(&backend, &["set", "mprt", "1", "--confirm", "--json"]));
    assert_eq!(dry["result"], "dry_run");
    assert_eq!(dry["fingerprint"], old_fp.as_str());

    // A bare --confirm never sends.
    let bare = run(&backend, &["set", "mprt", "1", "--confirm", "--apply", "--json"]);
    assert_eq!(bare.code, 3);
    assert_eq!(parse_single_json(&bare)["error"]["refusal"]["code"], "unreviewed_confirm");
    assert_eq!(backend.calls().5, 0);

    // The monitor changes after review: nothing is sent, the new plan is returned.
    backend.set_value_byte("/fake/mpg322ur_qd_oled_x24-0", 40, b'0');
    let changed =
        run(&backend, &["set", "mprt", "1", "--confirm-plan", &old_fp, "--from-mode", "user", "--apply", "--json"]);
    assert_eq!(changed.code, 3);
    let vc = parse_single_json(&changed);
    assert_eq!(vc["error"]["refusal"]["code"], "plan_changed");
    let new_fp = vc["error"]["fingerprint"].as_str().unwrap().to_owned();
    assert_ne!(new_fp, old_fp);
    assert!(vc["error"]["effects"].is_array());
    assert_eq!(vc["error"]["change"], serde_json::json!({ "kind": "setting", "id": "mprt", "from": 0, "to": 1 }));
    assert_eq!(vc["error"]["from_mode"], "user");
    assert_eq!(backend.calls().5, 0);

    let human = run(&backend, &["set", "mprt", "1", "--confirm-plan", &old_fp, "--from-mode", "user", "--apply"]);
    assert_eq!(human.code, 3);
    assert!(
        human.stderr.starts_with(
            "the monitor changed since the plan was reviewed; nothing was sent. New plan:\n  MPRT: Off (0) -> On (1)\n"
        ),
        "{}",
        human.stderr
    );
    assert!(human.stderr.contains(&format!("re-run with --confirm-plan {new_fp} --from-mode user --apply")));

    let applied = run(&backend, &["set", "mprt", "1", "--confirm-plan", &new_fp, "--apply", "--json"]);
    assert_eq!(applied.code, 0);
    assert_eq!(parse_single_json(&applied)["result"], "verified");
    assert_eq!(backend.calls().5, 1);
}

#[test]
fn confirm_plan_flag_is_validated_before_any_device_access() {
    let backend = FakeCliBackend::single_mpg322ur_qd_oled_x24();
    let fp = "0123456789abcdef";
    for argv in [
        vec!["set", "mprt", "1", "--confirm-plan", "nope", "--json"],
        vec!["set", "mprt", "1", "--confirm-plan", "0123456789abcde", "--json"],
        vec!["set", "mprt", "1", "--confirm-plan", fp, "--confirm-plan", fp, "--json"],
        vec!["show", "--confirm-plan", fp, "--json"],
        vec!["set", "mprt", "1", "--confirm-plan", "--json"],
    ] {
        let out = run(&backend, &argv);
        assert_eq!(out.code, 2, "{argv:?}");
        assert_eq!(parse_single_json(&out)["error"]["kind"], "usage", "{argv:?}");
    }
    assert_eq!(backend.calls().0, 0);
}

#[test]
fn set_brightness_69_apply_mismatch_exits_4_and_never_resends() {
    let backend = FakeCliBackend::single_mpg322ur_qd_oled_x24();
    backend.set_mismatch_offsets("/fake/mpg322ur_qd_oled_x24-0", vec![72]);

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
    let backend = FakeCliBackend::single_mpg322ur_qd_oled_x24();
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
fn mode_srgb_canonical_and_legacy_hdr_alias_and_sdr_switches() {
    for (input, key) in [
        ("srgb", "srgb"),
        ("sRGB", "srgb"),
        ("hdr", "srgb"),
        ("adobe_rgb", "adobe_rgb"),
        ("display_p3", "display_p3"),
        ("black_white", "black_white"),
    ] {
        let backend = FakeCliBackend::single_mpg322ur_qd_oled_x24();
        let gi = gi_export_path();
        let preview = parse_single_json(&run(&backend, &["mode", input, "--gi", &gi, "--json"]));
        assert_eq!(preview["error"]["refusal"]["code"], "needs_confirmation", "{input}: {preview}");
        assert_eq!(preview["error"]["change"]["to"], key);
        assert_eq!(backend.calls().5, 0);
        let fp = preview["error"]["fingerprint"].as_str().unwrap();
        let out = run(
            &backend,
            &["mode", input, "--gi", &gi, "--confirm-plan", fp, "--from-mode", "user", "--apply", "--json"],
        );
        assert_eq!(out.code, 0, "{input}: {}", out.stdout);
        assert_eq!(backend.calls().5, 1);
        assert_eq!(parse_single_json(&run(&backend, &["show", "--json"]))["snapshot"]["mode"], key);
        // --from-mode uses the same alias resolver, never the old IPC key.
        if key == "srgb" {
            for from in ["srgb", "sRGB", "hdr"] {
                let preview = parse_single_json(&run(&backend, &["mode", "user", "--gi", &gi, "--json"]));
                let fp = preview["error"]["fingerprint"].as_str().unwrap();
                let out =
                    run(&backend, &["mode", "user", "--gi", &gi, "--confirm-plan", fp, "--from-mode", from, "--json"]);
                assert_eq!(out.code, 0, "{from}: {}", out.stdout);
            }
        }
        let out = parse_single_json(&run(&backend, &["mode", "nope", "--gi", &gi, "--json"]));
        assert!(out["error"]["message"].as_str().unwrap().contains("srgb (alias: hdr)"));
    }
}

#[test]
fn mode_fps_requires_confirm_and_dry_runs_with_confirm() {
    let backend = FakeCliBackend::single_mpg322ur_qd_oled_x24();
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
    let backend = FakeCliBackend::single_mpg322ur_qd_oled_x24();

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
    backend.add_mpg322ur_qd_oled_x24("/fake/mon-a", Some("AAA"));
    backend.add_mpg322ur_qd_oled_x24("/fake/mon-b", Some("BBB"));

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
fn short_color_channels_are_read_only_over_ipc() {
    let backend = FakeCliBackend::short_monitor(moncontrol_protocol::short_models::ShortModel::Mpg242rx60n);
    let result = run(&backend, &["get", "saturation_g", "--json"]);
    assert_eq!(parse_single_json(&result)["setting"]["value"], 2);
    let refusal = run(&backend, &["set", "saturation_g", "20", "--apply", "--json"]);
    assert!(refusal.stdout.contains("read_only_model"), "{}", refusal.stdout);
    assert_eq!(backend.calls().5, 0);
}

#[test]
fn short_get_uses_shared_ids_and_never_issues_a_second_hdr_query() {
    let backend = FakeCliBackend::short_monitor(moncontrol_protocol::short_models::ShortModel::Mpg271qrx);
    for (id, value, ui) in [("color_r", 1, 1), ("color_g", 2, 2), ("color_b", 3, 3), ("static_screen_level", 2, 3)] {
        let result = run(&backend, &["get", id, "--json"]);
        let json = parse_single_json(&result);
        assert_eq!(json["setting"]["value"], value);
        assert_eq!(json["setting"]["ui_value"], ui);
        assert_eq!(json["setting"]["writable"], false);
    }
    assert_eq!(backend.calls().4, 0);
    let refusal = run(&backend, &["set", "color_r", "20", "--apply", "--json"]);
    assert!(refusal.stdout.contains("read_only_model"));
    assert_eq!(backend.calls().5, 0);
}

#[test]
fn show_uses_the_mag401qr20_report_after_open() {
    let backend = FakeCliBackend::empty();
    backend.add_mpg322ur_qd_oled_x24("candidate", None);
    {
        let mut state = backend.state.lock().unwrap();
        state.open_results.insert("candidate".into(), Some(ModelId::Mag401qr20));
        let dev = state.devices.get_mut("candidate").unwrap();
        dev.values[6..].fill(b'0');
        dev.values[71] = b'3';
        dev.values[253] = b'\r';
        dev.status[6..].fill(b'1');
        dev.status[167] = b'\r';
    }
    let show = run(&backend, &["show", "--json"]);
    assert_eq!(show.code, 0, "{}", show.stdout);
    let json = parse_single_json(&show);
    assert_eq!(json["model"], "mag401qr20");
    assert_eq!(json["snapshot"]["mode"], "fps");
    let settings = json["snapshot"]["settings"].as_array().unwrap();
    assert_eq!(settings.len(), 70);
    assert!(settings.iter().all(|s| s["writable"] == false));
    assert_eq!(backend.calls().5, 0);
}

#[test]
fn list_uses_opened_model_and_keeps_unavailable_devices() {
    let backend = FakeCliBackend::empty();
    backend.add_mpg322ur_qd_oled_x24("one", None);
    backend.add_mpg322ur_qd_oled_x24("two", None);
    let learned = ModelId::Mpg271qrQdOledX50;
    backend.state.lock().unwrap().open_results.extend([("one".into(), Some(learned)), ("two".into(), None)]);
    let out = run(&backend, &["list", "--json"]);
    assert_eq!(out.code, 0);
    let json = parse_single_json(&out);
    assert_eq!(json["devices"][0]["model_key"], learned.info().key);
    assert!(json["devices"][1]["model_key"].is_null());
    assert!(json["devices"][1]["model"].is_null());
    assert_eq!(backend.calls().2, ["one", "two"]);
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
        &["mode", "--json"],
        &["mode", "fps", "--gi", "--json"],
        &["list", "--device", "/dev/x", "--json"],
        &["list", "extra", "--json"],
        &["dump", "--apply", "--json"],
        &["get", "--json"],
        &["--json"],
        &["bogus", "--json"],
    ];

    for argv in cases {
        let backend = FakeCliBackend::single_mpg322ur_qd_oled_x24();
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
fn writes_plan_while_hdr_is_on_except_the_hdr_disabled_items() {
    let backend = FakeCliBackend::single_mpg322ur_qd_oled_x24();
    backend.set_hdr_reports("/fake/mpg322ur_qd_oled_x24-0");

    let ok = run(&backend, &["set", "power_led", "0", "--json"]);
    assert_eq!(ok.code, 0, "{ok:?}");
    let v = parse_single_json(&ok);
    assert_eq!(v["result"], "dry_run");
    assert_eq!(v["plan"]["id"], "power_led");

    let refused = run(&backend, &["set", "ai_vision", "1", "--json"]);
    assert_eq!(refused.code, 3);
    assert_eq!(parse_single_json(&refused)["error"]["refusal"]["code"], "not_available_in_hdr");

    backend.set_hdr("/fake/mpg322ur_qd_oled_x24-0", false);
    let disagree = run(&backend, &["set", "power_led", "0", "--json"]);
    assert_eq!(disagree.code, 3);
    assert_eq!(parse_single_json(&disagree)["error"]["refusal"]["code"], "hdr_unknown");
}

#[test]
fn unknown_hdr_reply_refuses_a_write_without_applying() {
    let backend = FakeCliBackend::single_mpg322ur_qd_oled_x24();
    backend.set_hdr_reports("/fake/mpg322ur_qd_oled_x24-0");
    backend.set_bad_hdr("/fake/mpg322ur_qd_oled_x24-0", true);

    let out = run(&backend, &["set", "power_led", "0", "--apply", "--json"]);
    assert_eq!(out.code, 3);
    assert_eq!(parse_single_json(&out)["error"]["refusal"]["code"], "hdr_unknown");
    assert_eq!(backend.calls().5, 0);
}

#[test]
fn negative_values_and_hdr_and_apply_timeout() {
    let backend = FakeCliBackend::single_mpg322ur_qd_oled_x24();
    let neg = run(&backend, &["set", "gamma", "-1", "--json"]);
    assert_eq!(neg.code, 3);
    let vn = parse_single_json(&neg);
    assert_eq!(vn["error"]["kind"], "refusal");
    assert_eq!(vn["error"]["refusal"]["code"], "out_of_domain");

    backend.set_hdr("/fake/mpg322ur_qd_oled_x24-0", true);
    let hdr = run(&backend, &["set", "brightness", "50", "--json"]);
    assert_eq!(hdr.code, 3);
    assert_eq!(parse_single_json(&hdr)["error"]["refusal"]["code"], "hdr_unknown");

    backend.set_hdr("/fake/mpg322ur_qd_oled_x24-0", false);
    backend.set_fail_apply_timeout("/fake/mpg322ur_qd_oled_x24-0", true);
    let timeout = run(&backend, &["set", "brightness", "69", "--apply", "--json"]);
    assert_eq!(timeout.code, 1);
    assert_eq!(parse_single_json(&timeout)["error"]["kind"], "timeout");
    assert_eq!(backend.calls().5, 1, "timeout must not trigger a resend");
}

#[test]
fn mode_errors_and_bom_stripping() {
    let backend = FakeCliBackend::single_mpg322ur_qd_oled_x24();
    let gi = gi_export_path();

    let bad_mode = run(&backend, &["mode", "nope", "--gi", &gi, "--json"]);
    assert_eq!(bad_mode.code, 2);
    assert_eq!(parse_single_json(&bad_mode)["error"]["kind"], "unknown_mode");

    let missing_file = run(&backend, &["mode", "fps", "--gi", "/nonexistent/gi_export.txt", "--json"]);
    assert_eq!(missing_file.code, 1);
    assert_eq!(parse_single_json(&missing_file)["error"]["kind"], "io_error");

    let raw = std::fs::read_to_string(&gi).unwrap();
    let with_bom = format!("\u{feff}{raw}");
    let path = std::env::temp_dir().join(format!("mc-bom-{}.txt", std::process::id()));
    std::fs::write(&path, with_bom).unwrap();
    let out = run(&backend, &["mode", "fps", "--gi", path.to_str().unwrap(), "--confirm", "--json"]);
    std::fs::remove_file(path).unwrap();
    assert_eq!(out.code, 0, "{}", out.stdout);
}

#[test]
fn human_output_and_help_paths() {
    let backend = FakeCliBackend::single_mpg322ur_qd_oled_x24();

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
    assert!(get_corner.stdout.contains("(set: "), "{}", get_corner.stdout);

    let dry_human = run(&backend, &["set", "brightness", "69"]);
    assert_eq!(dry_human.code, 0);
    assert!(dry_human.stdout.contains("dry run; add --apply to send"));
}

#[test]
fn set_brightness_69_apply_post_write_read_exits_4_and_never_resends() {
    let backend = FakeCliBackend::single_mpg322ur_qd_oled_x24();
    backend.set_fail_apply_post_write_read("/fake/mpg322ur_qd_oled_x24-0", true);

    let out = run(&backend, &["set", "brightness", "69", "--apply", "--json"]);
    assert_eq!(out.code, 4);
    let v = parse_single_json(&out);
    assert_eq!(v["model"], "mpg322ur_qd_oled_x24");
    assert_eq!(v["result"], "unverified");
    assert!(v["plan"]["wire_changes"].is_array());
    assert_eq!(v["mismatched"], serde_json::json!([]));
    assert_eq!(v["error"]["kind"], "verification_read_failed");
    assert!(v["error"]["message"].as_str().unwrap().contains("write was sent, but post-write read-back failed"), "{v}");
    assert_eq!(backend.calls().5, 1, "must apply once and never resend");

    let human = run(&backend, &["set", "brightness", "69", "--apply"]);
    assert_eq!(human.code, 4);
    assert!(human.stdout.contains("plan: Brightness: 70 -> 69"), "{}", human.stdout);
    assert!(human.stderr.contains("write was sent, but post-write read-back failed"));
    assert_eq!(backend.calls().5, 2, "must apply once per command and never resend");
}

#[test]
fn get_and_set_unknown_setting_exit_2_identically() {
    let backend = FakeCliBackend::single_mpg322ur_qd_oled_x24();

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

    let backend_mode = FakeCliBackend::single_mpg322ur_qd_oled_x24();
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
        vec![OsString::from("--json"), OsString::from("set"), non_utf8.clone(), OsString::from("1")],
        vec![OsString::from("set"), non_utf8.clone(), OsString::from("1"), OsString::from("--json")],
        vec![OsString::from("--json"), OsString::from("show"), OsString::from("--device"), non_utf8.clone()],
        vec![OsString::from("--json"), OsString::from("settings"), OsString::from("--model"), non_utf8],
    ] {
        let backend = FakeCliBackend::single_mpg322ur_qd_oled_x24();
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
    let backend = FakeCliBackend::single_mpg322ur_qd_oled_x24();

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

    backend.set_value_byte("/fake/mpg322ur_qd_oled_x24-0", 178, 0x30);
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
    let backend = FakeCliBackend::single_mpg322ur_qd_oled_x24();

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
    backend.set_value_byte("/fake/mpg322ur_qd_oled_x24-0", 132, 0x31);
    backend.set_value_byte("/fake/mpg322ur_qd_oled_x24-0", 133, 0x30 + 40);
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

mod ipc_routing_tests {
    use super::*;
    use moncontrol_cli::execute_with_endpoint;
    use moncontrol_daemon::{
        AppliedDeviceRead, DaemonConfig, DaemonEvent, DaemonHost, HardwareTransport, IpcEndpoint, PlanTxError,
        PlanTxOutcome, RawDeviceRead, RawReportsRead, ReminderReplyOutcome,
    };
    #[cfg(unix)]
    use moncontrol_daemon::{PROTOCOL_VERSION, RemoteError, ResponseEnvelope};
    use moncontrol_protocol::plan::Refusal;
    use moncontrol_protocol::reminder::{ReminderEvent, ReminderReply};
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::mpsc;
    use std::time::Instant;

    static NEXT_CLI_SOCK_ID: AtomicU64 = AtomicU64::new(0);

    struct TempCliEndpoint {
        #[cfg(unix)]
        dir: PathBuf,
        endpoint: IpcEndpoint,
    }

    impl TempCliEndpoint {
        fn new(tag: &str) -> Self {
            let id = NEXT_CLI_SOCK_ID.fetch_add(1, Ordering::Relaxed);
            #[cfg(unix)]
            {
                let dir = PathBuf::from(format!("/tmp/mc-cli-{}-{}-{id}", std::process::id(), tag));
                let _ = std::fs::remove_dir_all(&dir);
                let sock = dir.join("d.sock");
                Self { dir, endpoint: IpcEndpoint::unix_socket(sock) }
            }
            #[cfg(windows)]
            {
                let name = format!(r"\\.\pipe\moncontrol-cli-test-{}-{}-{id}", std::process::id(), tag);
                Self { endpoint: IpcEndpoint::named_pipe(name) }
            }
        }
    }

    impl Drop for TempCliEndpoint {
        fn drop(&mut self) {
            #[cfg(unix)]
            {
                let _ = std::fs::remove_dir_all(&self.dir);
            }
        }
    }

    /// Adapter exposing [`FakeCliBackend`] as a [`HardwareTransport`] for real [`DaemonHost`] tests.
    #[derive(Clone)]
    struct CliFakeTransport {
        backend: FakeCliBackend,
    }

    impl HardwareTransport for CliFakeTransport {
        type ReminderHandle = ();

        fn list(&self) -> Result<Vec<DeviceInfo>, HidError> {
            self.backend.list()
        }

        fn identify(&self, device: &DeviceInfo) -> Result<ModelId, HidError> {
            Ok(self.backend.open(&device.path)?.model())
        }

        fn read_device(&self, path: &str) -> Result<RawDeviceRead, HidError> {
            let devices = self.backend.list()?;
            let mut info = devices.into_iter().find(|d| d.path == path).ok_or(HidError::NotFound)?;
            let mon = self.backend.open(path)?;
            info.model = mon.model();
            let (values, status) = mon.read_stable()?;
            let hdr = if let ModelId::Short(m) = mon.model() { m.hdr(&values) } else { Some(mon.read_hdr()?) };
            Ok(RawDeviceRead { info, values, status, hdr })
        }

        fn read_reports(&self, path: &str) -> Result<RawReportsRead, HidError> {
            let devices = self.backend.list()?;
            let mut info = devices.into_iter().find(|d| d.path == path).ok_or(HidError::NotFound)?;
            let mon = self.backend.open(path)?;
            info.model = mon.model();
            let (values, status) = mon.read_stable()?;
            Ok(RawReportsRead { info, values, status })
        }

        fn probe_candidates(&self) -> Result<Vec<ProbeCandidate>, HidError> {
            self.backend.probe_candidates()
        }

        fn probe(&self, path: &str, ids: &[u16], pause: bool) -> Result<ProbeBatch, HidError> {
            self.backend.probe(path, ids, pause)
        }

        fn execute_plan_tx<F>(
            &self,
            path: &str,
            expected_serial: Option<&str>,
            apply: bool,
            deadline: Option<Instant>,
            plan_fn: F,
        ) -> Result<PlanTxOutcome, PlanTxError>
        where
            F: FnOnce(ModelId, &[u8], &[u8], Option<bool>) -> Result<ExecutablePlan, Refusal>,
        {
            if deadline.is_some_and(|d| Instant::now() >= d) {
                return Err(PlanTxError::DeadlineExceeded);
            }
            let devices = self.backend.list().map_err(PlanTxError::Hid)?;
            let info = devices.into_iter().find(|d| d.path == path).ok_or(PlanTxError::Hid(HidError::NotFound))?;
            if let Some(exp) = expected_serial
                && info.serial.as_deref() != Some(exp)
            {
                return Err(PlanTxError::Hid(HidError::NotFound));
            }
            let mon = self.backend.open(path).map_err(PlanTxError::Hid)?;
            mon.transaction(|tx| -> Result<Result<PlanTxOutcome, PlanTxError>, HidError> {
                let (values, status) = tx.read_stable()?;
                let hdr = match tx.read_hdr() {
                    Ok(h) => Some(h),
                    Err(HidError::BadResponse { what: "HDR", .. }) => None,
                    Err(e) => return Err(e),
                };
                let plan = match plan_fn(tx.model(), &values, &status, hdr) {
                    Ok(p) => p,
                    Err(r) => return Ok(Err(PlanTxError::Refused(r))),
                };
                let pre_read = RawDeviceRead { info: info.clone(), values, status, hdr };
                if plan.wire_changes.is_empty() {
                    return Ok(Ok(PlanTxOutcome::NoChange { plan: plan.into_preview(), read: pre_read }));
                }
                if !apply {
                    return Ok(Ok(PlanTxOutcome::DryRun { plan: plan.into_preview(), read: pre_read }));
                }
                if deadline.is_some_and(|d| Instant::now() >= d) {
                    return Ok(Err(PlanTxError::DeadlineExceeded));
                }
                let applied = match tx.apply(&plan) {
                    Ok(a) => a,
                    Err(err @ HidError::PostWriteRead(_)) => {
                        return Ok(Err(PlanTxError::PostWriteRead {
                            model: tx.model(),
                            plan: Box::new(plan.into_preview()),
                            error: err,
                        }));
                    }
                    Err(err) => return Err(err),
                };
                let post_hdr = tx.read_hdr().ok();
                Ok(Ok(PlanTxOutcome::Applied {
                    plan: plan.into_preview(),
                    read: AppliedDeviceRead {
                        info,
                        values: applied.values,
                        status: applied.status,
                        hdr: post_hdr,
                        mismatched: applied.mismatched,
                    },
                }))
            })
            .map_err(PlanTxError::Hid)?
        }

        fn panel_protect_short(
            &self,
            _path: &str,
            _expected_serial: Option<&str>,
        ) -> Result<Option<Vec<u8>>, HidError> {
            Ok(None)
        }

        fn poll_reminder(&self, _path: &str) -> Result<(Vec<u8>, Self::ReminderHandle), HidError> {
            Ok((vec![0u8; 63], ()))
        }

        fn send_reminder_reply_on(
            &self,
            _handle: Self::ReminderHandle,
            _event: ReminderEvent,
            _reply: ReminderReply,
        ) -> Result<ReminderReplyOutcome, HidError> {
            Ok(ReminderReplyOutcome { accepted: true, raw: None })
        }
    }

    pub(super) fn execute(args: &[OsString], backend: &FakeCliBackend) -> CommandOutcome {
        let tmp = TempCliEndpoint::new("cli");
        let host = DaemonHost::start(
            DaemonConfig { endpoint: Some(tmp.endpoint.clone()), ..Default::default() },
            CliFakeTransport { backend: backend.clone() },
            |_| {},
        )
        .unwrap();
        let outcome = execute_with_endpoint(args, &tmp.endpoint);
        host.shutdown();
        outcome
    }

    fn run_ep(endpoint: &IpcEndpoint, argv: &[&str]) -> CommandOutcome {
        execute_with_endpoint(&argv.iter().map(OsString::from).collect::<Vec<_>>(), endpoint)
    }

    #[test]
    fn saved_mode_uses_the_current_copy_and_never_sends_an_unreviewed_change() {
        let tmp = TempCliEndpoint::new("saved");
        let backend = FakeCliBackend::single_mpg322ur_qd_oled_x24();
        let host = DaemonHost::start(
            DaemonConfig { endpoint: Some(tmp.endpoint.clone()), ..Default::default() },
            CliFakeTransport { backend: backend.clone() },
            |_| {},
        )
        .unwrap();
        let run = |args: &[&str]| run_ep(&tmp.endpoint, args);
        let preview = ["mode", "fps", "--confirm", "--json"];
        assert_eq!(parse_single_json(&run(&preview))["error"]["kind"], "busy");
        let gi = gi_export_path();
        let legacy = parse_single_json(&run(&["mode", "fps", "--gi", &gi, "--confirm", "--json"]));
        assert_eq!(legacy["result"], "dry_run");
        let imported = moncontrol_protocol::profiles::import_gi_export(&std::fs::read_to_string(gi).unwrap()).unwrap();
        let mut fps = imported.into_iter().find(|p| p.profile.mode == "fps").unwrap().profile;
        let mut other = fps.clone();
        other.model = ModelId::Mpg271qrQdOledX50;
        let mut user = fps.clone();
        user.mode = "user";
        let handle = host.handle();
        handle.publish_profiles(vec![other, user]);
        let missing = run(&preview);
        assert_eq!(missing.code, 2);
        let err = &parse_single_json(&missing)["error"];
        assert_eq!(err["kind"], "no_saved_profile");
        assert_eq!(err["saved_modes"], serde_json::json!(["user"]));
        assert_eq!(parse_single_json(&run(&["mode", "bogus", "--json"]))["error"]["kind"], "unknown_mode");
        handle.publish_profiles(vec![fps.clone()]);
        let unconfirmed = run(&["mode", "fps", "--json"]);
        assert_eq!(unconfirmed.code, 3);
        assert_eq!(parse_single_json(&unconfirmed)["error"]["refusal"]["code"], "needs_confirmation");
        let first = parse_single_json(&run(&preview));
        assert_eq!(first, legacy);
        let fp = first["fingerprint"].as_str().unwrap();
        let apply = |fp: &str| run(&["mode", "fps", "--confirm-plan", fp, "--from-mode", "user", "--apply", "--json"]);
        handle.publish_profiles(Vec::new());
        let removed = apply(fp);
        assert_eq!(removed.code, 2);
        assert_eq!(parse_single_json(&removed)["error"]["saved_modes"], serde_json::json!([]));
        fps.data["cmds"]["Image.Brightness"] = serde_json::json!([37, true, true]);
        handle.publish_profiles(vec![fps]);
        let changed = parse_single_json(&apply(fp));
        assert_eq!(changed["error"]["refusal"]["code"], "plan_changed", "{changed}");
        assert_eq!(backend.calls().5, 0);
        let next = changed["error"]["fingerprint"].as_str().unwrap();
        assert_ne!(next, fp);
        assert_eq!(parse_single_json(&apply(next))["result"], "verified");
        assert_eq!(backend.calls().5, 1);
        host.shutdown();
    }

    #[test]
    fn short_model_reads_and_refusals_match_over_ipc() {
        use moncontrol_protocol::short_models::ShortModel;
        for m in [ShortModel::Mpg271qrx, ShortModel::Mpg274urfQd, ShortModel::Mpg341cqr] {
            let tmp = TempCliEndpoint::new("short");
            let backend = FakeCliBackend::short_monitor(m);
            let host = DaemonHost::start(
                DaemonConfig { endpoint: Some(tmp.endpoint.clone()), enable_ipc: true, ..Default::default() },
                CliFakeTransport { backend: backend.clone() },
                |_| {},
            )
            .unwrap();
            for args in [
                &["show", "--json"][..],
                &["list", "--json"],
                &["get", "brightness", "--json"],
                &["dump", "--json"],
                &["set", "brightness", "65", "--apply", "--json"],
            ] {
                let ipc = run_ep(&tmp.endpoint, args);
                if args[0] == "set" {
                    assert_ne!(ipc.code, 0);
                    assert!(ipc.stdout.contains("read_only_model"), "{}", ipc.stdout);
                } else {
                    assert_eq!(ipc.code, 0, "{}", ipc.stdout);
                    let json = parse_single_json(&ipc);
                    match args[0] {
                        "show" => {
                            assert_eq!(
                                json["snapshot"]["mode"],
                                if m == ShortModel::Mpg341cqr { "hdr_mode" } else { "srgb" }
                            );
                            assert_eq!(json["uart_version"], 21);
                            assert_eq!(json.get("hdr_active"), Some(&Value::Null));
                        }
                        "get" => assert_eq!(json["setting"]["value"], 70),
                        "list" => assert_eq!(json["devices"][0]["model"], serde_json::to_value(m).unwrap()),
                        _ => assert_eq!(json["status"], ""),
                    }
                }
            }
            assert_eq!(backend.calls().5, 0);
            host.shutdown();
        }
    }

    #[test]
    fn ipc_list_show_get_dump_set_mode_preserve_contracts() {
        let tmp = TempCliEndpoint::new("full");
        let daemon_backend = FakeCliBackend::single_mpg322ur_qd_oled_x24();
        let (ev_tx, ev_rx) = mpsc::channel();

        let host = DaemonHost::start(
            DaemonConfig {
                endpoint: Some(tmp.endpoint.clone()),
                enable_ipc: true,
                poll_interval: Duration::from_secs(60),
                ..DaemonConfig::default()
            },
            CliFakeTransport { backend: daemon_backend.clone() },
            move |ev| {
                let _ = ev_tx.send(ev);
            },
        )
        .expect("start daemon");

        // Keep raw HID captures out of the public v17 output samples.
        let samples: Vec<Value> =
            serde_json::from_str(include_str!("../../moncontrol-cli/tests/ipc-v17.json")).unwrap();
        let gi = gi_export_path();
        let (values, status) = {
            let state = daemon_backend.state.lock().unwrap();
            let device = &state.devices[&state.order[0]];
            use moncontrol_cli::hex_upper as hex;
            (hex(&device.values), hex(&device.status))
        };
        for sample in samples {
            let command = sample["command"].as_str().unwrap();
            let args: Vec<_> =
                command.split_whitespace().map(|arg| if arg == "<gi>" { gi.as_str() } else { arg }).collect();
            let out = run_ep(&tmp.endpoint, &args);
            let stdout = sample["stdout"].as_str().unwrap().replace("<values>", &values).replace("<status>", &status);
            assert_eq!(out.code, sample["code"].as_u64().unwrap() as u8, "{command}");
            assert_eq!(out.stdout, stdout, "{command}");
            assert_eq!(out.stderr, sample["stderr"].as_str().unwrap(), "{command}");
        }
        // list --json
        let list_out = run_ep(&tmp.endpoint, &["list", "--json"]);
        assert_eq!(list_out.code, 0);
        let vl = parse_single_json(&list_out);
        assert_eq!(vl["devices"].as_array().unwrap().len(), 1);
        assert_eq!(vl["devices"][0]["path"], "/fake/mpg322ur_qd_oled_x24-0");
        assert_eq!(vl["devices"][0]["model"], "mpg322ur_qd_oled_x24");

        // show --json
        let show_out = run_ep(&tmp.endpoint, &["show", "--json"]);
        assert_eq!(show_out.code, 0);
        let vs = parse_single_json(&show_out);
        assert_eq!(vs["model"], "mpg322ur_qd_oled_x24");
        assert_eq!(vs["hdr_active"], false);
        assert_eq!(vs["snapshot"]["mode"], "user");

        // get --json (valid + unknown_setting exit 2)
        let get_out = run_ep(&tmp.endpoint, &["get", "brightness", "--json"]);
        assert_eq!(get_out.code, 0);
        let vg = parse_single_json(&get_out);
        assert_eq!(vg["setting"]["value"], 70);

        let get_bad = run_ep(&tmp.endpoint, &["get", "nope", "--json"]);
        assert_eq!(get_bad.code, 2);
        let vgb = parse_single_json(&get_bad);
        assert_eq!(vgb["error"]["kind"], "unknown_setting");

        // probe: the same report as without the app, though no model supports this monitor
        let unsupported = unsupported_monitor();
        {
            let source = unsupported.state.lock().unwrap();
            let mut st = daemon_backend.state.lock().unwrap();
            st.candidates = source.candidates.clone();
            st.probe_replies = source.probe_replies.clone();
        }
        let probe_out = run_ep(&tmp.endpoint, &["probe", "--json"]);
        assert_eq!(probe_out.code, 0);
        assert_eq!(parse_single_json(&probe_out), parse_single_json(&run(&unsupported, &["probe", "--json"])));

        // dump --json
        let dump_out = run_ep(&tmp.endpoint, &["dump", "--json"]);
        assert_eq!(dump_out.code, 0);
        let vd = parse_single_json(&dump_out);
        assert_eq!(vd["values"].as_str().unwrap().len(), 512);
        assert_eq!(vd["status"].as_str().unwrap().len(), 512);

        // set dry-run (0 applies) + unknown_setting (exit 2 matching `get`)
        let set_bad = run_ep(&tmp.endpoint, &["set", "nope", "1", "--json"]);
        assert_eq!(set_bad.code, 2);
        let vsb = parse_single_json(&set_bad);
        assert_eq!(vsb["error"]["kind"], "unknown_setting");
        assert_eq!(vsb["error"]["message"], vgb["error"]["message"]);

        let dry = run_ep(&tmp.endpoint, &["set", "brightness", "69", "--json"]);
        assert_eq!(dry.code, 0);
        assert_eq!(parse_single_json(&dry)["result"], "dry_run");
        assert_eq!(daemon_backend.calls().5, 0);

        // set refusal exit 3
        let ref_out = run_ep(&tmp.endpoint, &["set", "mprt", "1", "--json"]);
        assert_eq!(ref_out.code, 3);
        let vr = parse_single_json(&ref_out);
        assert_eq!(vr["error"]["kind"], "refusal");
        assert_eq!(vr["error"]["refusal"]["code"], "needs_confirmation");
        assert!(!vr["error"]["effects"].as_array().unwrap().is_empty());
        assert_eq!(daemon_backend.calls().5, 0);

        // A bare --confirm on an apply is refused by the daemon: nothing is sent.
        let bare_set = run_ep(&tmp.endpoint, &["set", "brightness", "69", "--confirm", "--apply", "--json"]);
        assert_eq!(bare_set.code, 3);
        let vbare = parse_single_json(&bare_set);
        assert_eq!(vbare["error"]["refusal"]["code"], "unreviewed_confirm");
        assert!(vbare["error"]["message"].as_str().unwrap().contains("--confirm only previews"), "{vbare}");
        assert_eq!(daemon_backend.calls().5, 0);

        // set --apply verified exit 0 + DeviceUpdated emitted
        let applied = run_ep(&tmp.endpoint, &["set", "brightness", "69", "--apply", "--json"]);
        assert_eq!(applied.code, 0);
        assert_eq!(parse_single_json(&applied)["result"], "verified");
        assert_eq!(daemon_backend.calls().5, 1);
        assert!(matches!(ev_rx.recv_timeout(Duration::from_secs(1)).unwrap(), DaemonEvent::DeviceUpdated(_)));

        // set mismatch -> exit 4
        daemon_backend.set_mismatch_offsets("/fake/mpg322ur_qd_oled_x24-0", vec![72]);
        let mm = run_ep(&tmp.endpoint, &["set", "brightness", "68", "--apply", "--json"]);
        assert_eq!(mm.code, 4);
        let vmm = parse_single_json(&mm);
        assert_eq!(vmm["result"], "unverified");
        assert_eq!(vmm["error"]["kind"], "verification_mismatch");
        assert_eq!(vmm["mismatched"], serde_json::json!([72]));
        assert_eq!(daemon_backend.calls().5, 2);
        let _ = ev_rx.recv_timeout(Duration::from_secs(1));

        // set PostWriteRead -> exit 4 verification_read_failed
        daemon_backend.set_mismatch_offsets("/fake/mpg322ur_qd_oled_x24-0", Vec::new());
        daemon_backend.set_fail_apply_post_write_read("/fake/mpg322ur_qd_oled_x24-0", true);
        let pwr = run_ep(&tmp.endpoint, &["set", "brightness", "68", "--apply", "--json"]);
        assert_eq!(pwr.code, 4);
        let vpwr = parse_single_json(&pwr);
        assert_eq!(vpwr["result"], "unverified");
        assert_eq!(vpwr["error"]["kind"], "verification_read_failed");
        assert_eq!(vpwr["mismatched"], serde_json::json!([]));
        assert!(vpwr["plan"]["wire_changes"].is_array());
        assert_eq!(daemon_backend.calls().5, 3);

        // mode dry-run & apply
        daemon_backend.set_fail_apply_post_write_read("/fake/mpg322ur_qd_oled_x24-0", false);
        let gi = gi_export_path();
        let mode_ref = run_ep(&tmp.endpoint, &["mode", "fps", "--gi", &gi, "--json"]);
        assert_eq!(mode_ref.code, 3);
        let vmode_ref = parse_single_json(&mode_ref);
        assert_eq!(vmode_ref["error"]["refusal"]["code"], "needs_confirmation");
        let mode_fp = vmode_ref["error"]["fingerprint"].as_str().unwrap().to_owned();

        let mode_dry = run_ep(&tmp.endpoint, &["mode", "fps", "--gi", &gi, "--confirm", "--json"]);
        assert_eq!(mode_dry.code, 0);
        let vmode_dry = parse_single_json(&mode_dry);
        assert_eq!(vmode_dry["result"], "dry_run");
        assert_eq!(vmode_dry["fingerprint"], mode_fp.as_str());
        assert_eq!(vmode_dry["from_mode"], "user");
        assert_eq!(vmode_dry["change"], serde_json::json!({ "kind": "mode", "from": "user", "to": "fps" }));
        assert_eq!(daemon_backend.calls().5, 3);

        let mode_dry_human = run_ep(&tmp.endpoint, &["mode", "fps", "--gi", &gi, "--confirm"]);
        assert_eq!(mode_dry_human.code, 0);
        assert!(
            mode_dry_human.stdout.contains(&format!("re-run with --confirm-plan {mode_fp} --from-mode user --apply")),
            "{}",
            mode_dry_human.stdout
        );

        // A bare --confirm on an apply is refused: nothing is sent.
        let bare = run_ep(&tmp.endpoint, &["mode", "fps", "--gi", &gi, "--confirm", "--apply", "--json"]);
        assert_eq!(bare.code, 3);
        assert_eq!(parse_single_json(&bare)["error"]["refusal"]["code"], "unreviewed_confirm");
        assert_eq!(daemon_backend.calls().5, 3);

        // A reviewed plan from another starting mode is refused over IPC too.
        let wrong_mode = run_ep(
            &tmp.endpoint,
            &["mode", "fps", "--gi", &gi, "--confirm-plan", &mode_fp, "--from-mode", "rts", "--apply", "--json"],
        );
        assert_eq!(wrong_mode.code, 3);
        assert_eq!(parse_single_json(&wrong_mode)["error"]["refusal"]["code"], "mode_changed");
        assert_eq!(daemon_backend.calls().5, 3);

        let mode_apply = run_ep(
            &tmp.endpoint,
            &["mode", "fps", "--gi", &gi, "--confirm-plan", &mode_fp, "--from-mode", "user", "--apply", "--json"],
        );
        assert_eq!(mode_apply.code, 0);
        assert_eq!(parse_single_json(&mode_apply)["result"], "verified");
        assert_eq!(daemon_backend.calls().5, 4);
        assert!(matches!(ev_rx.recv_timeout(Duration::from_secs(1)).unwrap(), DaemonEvent::DeviceUpdated(_)));

        host.shutdown();
    }

    #[cfg(unix)]
    #[test]
    fn two_step_budget_keeps_cli_waiting_for_final_verification() {
        use std::io::{BufRead, BufReader, Write};
        use std::os::unix::net::UnixListener;
        let tmp = TempCliEndpoint::new("budget");
        std::fs::create_dir_all(&tmp.dir).unwrap();
        let IpcEndpoint::UnixSocket(ref socket) = tmp.endpoint;
        let listener = UnixListener::bind(socket).unwrap();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut line = String::new();
            BufReader::new(&stream).read_line(&mut line).unwrap();
            let req: Value = serde_json::from_str(&line).unwrap();
            assert_eq!(req["request"]["apply"], true);
            let waits = [10500, 10500];
            let budget = moncontrol_ipc::write_budget(waits.into_iter());
            assert_eq!(budget.as_secs(), 53);
            writeln!(stream,"{}",serde_json::json!({"status":"budget","protocol_version":PROTOCOL_VERSION,"timeout_ms":budget.as_millis()})).unwrap();
            let mut steps = vec![];
            for wait in waits {
                steps.push(serde_json::json!({"wait_ms":wait,"verify":true}));
                std::thread::sleep(std::time::Duration::from_millis(wait));
            }
            writeln!(stream,"{}",serde_json::json!({"status":"ok","protocol_version":PROTOCOL_VERSION,"response":{"op":"plan_outcome","outcome":{"model":"future_model","plan":{},"labels":{},"result":"verified","mismatched":[],"steps":steps}}})).unwrap();
        });
        let out = run_ep(&tmp.endpoint, &["set", "brightness", "50", "--apply", "--json"]);
        server.join().unwrap();
        assert_eq!(out.code, 0, "{out:?}");
        assert_eq!(parse_single_json(&out)["result"], "verified");
    }

    #[cfg(unix)]
    #[test]
    fn ipc_version_mismatch_fails_loudly_with_no_hid_fallback() {
        use std::io::{BufRead, BufReader, Write};
        use std::os::unix::net::UnixListener;

        let tmp = TempCliEndpoint::new("ver");
        std::fs::create_dir_all(&tmp.dir).expect("create dir");
        let IpcEndpoint::UnixSocket(ref sock_path) = tmp.endpoint;
        let listener = UnixListener::bind(sock_path).expect("bind mock listener");

        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("accept client");
            let mut line = String::new();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let _ = reader.read_line(&mut line);
            let env =
                ResponseEnvelope::Err { protocol_version: 17, error: RemoteError::mismatch(17, PROTOCOL_VERSION) };
            let mut out = serde_json::to_vec(&env).unwrap();
            out.push(b'\n');
            stream.write_all(&out).unwrap();
            stream.flush().unwrap();
        });

        let res = run_ep(&tmp.endpoint, &["list", "--json"]);
        server.join().unwrap();

        assert_eq!(res.code, 1);
        let v = parse_single_json(&res);
        assert_eq!(v["error"]["kind"], "daemon_version_mismatch");
        assert!(v["error"]["message"].as_str().unwrap().contains("MonControl Preferences"), "{v}");
    }

    #[cfg(unix)]
    #[test]
    fn invalid_endpoint_is_a_connection_error() {
        let tmp = TempCliEndpoint::new("invalid");
        std::fs::create_dir(&tmp.dir).unwrap();
        let IpcEndpoint::UnixSocket(path) = &tmp.endpoint;
        std::fs::write(path, []).unwrap();
        let out = run_ep(&tmp.endpoint, &["list", "--json"]);
        assert_eq!(out.code, 1);
        assert_eq!(parse_single_json(&out)["error"]["kind"], "daemon_error");
    }

    #[test]
    fn missing_app_only_blocks_device_commands() {
        let tmp = TempCliEndpoint::new("absent");
        {
            let argv = &["--help"][..];
            assert_eq!(run_ep(&tmp.endpoint, argv).code, 0);
        }
        let gi = gi_export_path();
        for argv in [
            &["list"][..],
            &["settings"],
            &["show"],
            &["dump"],
            &["probe"],
            &["get", "brightness"],
            &["set", "brightness", "69", "--apply"],
            &["mode", "fps", "--gi", &gi],
        ] {
            let human = run_ep(&tmp.endpoint, argv);
            assert_eq!(human.code, 1);
            assert!(human.stderr.contains("Open MonControl") && human.stderr.contains("restart"));
            let mut args = argv.to_vec();
            args.push("--json");
            let out = run_ep(&tmp.endpoint, &args);
            assert_eq!(out.code, 1);
            assert_eq!(parse_single_json(&out)["error"]["kind"], "app_not_running");
        }
    }

    #[test]
    fn ipc_dump_succeeds_even_when_hdr_fails() {
        let tmp = TempCliEndpoint::new("dumphdr");
        let daemon_backend = FakeCliBackend::single_mpg322ur_qd_oled_x24();
        daemon_backend.set_fail_hdr("/fake/mpg322ur_qd_oled_x24-0", true);

        let host = DaemonHost::start(
            DaemonConfig {
                endpoint: Some(tmp.endpoint.clone()),
                enable_ipc: true,
                poll_interval: Duration::from_secs(60),
                ..DaemonConfig::default()
            },
            CliFakeTransport { backend: daemon_backend.clone() },
            |_| {},
        )
        .expect("start daemon");

        // `show` needs HDR so it fails with timeout.
        let show = run_ep(&tmp.endpoint, &["show", "--json"]);
        assert_eq!(show.code, 1);
        assert_eq!(parse_single_json(&show)["error"]["kind"], "timeout");

        // `dump` uses ReadReports (values+status only) and succeeds even with broken HDR.
        let dump = run_ep(&tmp.endpoint, &["dump", "--json"]);
        assert_eq!(dump.code, 0);
        let vd = parse_single_json(&dump);
        assert_eq!(vd["model"], "mpg322ur_qd_oled_x24");
        assert_eq!(vd["values"].as_str().unwrap().len(), 512);
        assert_eq!(vd["status"].as_str().unwrap().len(), 512);

        host.shutdown();
    }

    #[test]
    fn mode_validates_gi_and_mode_before_touching_ipc_or_device() {
        let gi = gi_export_path();
        let bad_gi_path = std::env::temp_dir().join(format!("moncontrol-cli-bad-gi-{}.txt", std::process::id()));
        std::fs::write(&bad_gi_path, "not valid json").unwrap();
        let bad_gi = bad_gi_path.to_string_lossy().into_owned();

        // 1. Live daemon with ZERO connected monitors: input errors must NOT be masked by `not_found`.
        let tmp = TempCliEndpoint::new("modeval");
        let daemon_backend = FakeCliBackend::empty();
        let host = DaemonHost::start(
            DaemonConfig {
                endpoint: Some(tmp.endpoint.clone()),
                enable_ipc: true,
                poll_interval: Duration::from_secs(60),
                ..DaemonConfig::default()
            },
            CliFakeTransport { backend: daemon_backend.clone() },
            |_| {},
        )
        .expect("start daemon");

        let bad_mode = run_ep(&tmp.endpoint, &["mode", "nope", "--gi", &gi, "--json"]);
        assert_eq!(bad_mode.code, 2);
        assert_eq!(parse_single_json(&bad_mode)["error"]["kind"], "unknown_mode");

        let missing_file = run_ep(&tmp.endpoint, &["mode", "fps", "--gi", "/nonexistent/gi_export.txt", "--json"]);
        assert_eq!(missing_file.code, 1);
        assert_eq!(parse_single_json(&missing_file)["error"]["kind"], "io_error");

        let bad_json = run_ep(&tmp.endpoint, &["mode", "fps", "--gi", &bad_gi, "--json"]);
        assert_eq!(bad_json.code, 1);
        assert_eq!(parse_single_json(&bad_json)["error"]["kind"], "invalid_gi_export");

        // Local errors must precede device access.
        assert_eq!(daemon_backend.calls().0, 0);
        assert_eq!(daemon_backend.calls().1, 0);
        host.shutdown();

        // 2. A service with zero devices also reports local validation errors first.
        let empty = FakeCliBackend::empty();
        let bad_mode_without_device = run(&empty, &["mode", "nope", "--gi", &gi, "--json"]);
        assert_eq!(bad_mode_without_device.code, 2);
        assert_eq!(parse_single_json(&bad_mode_without_device)["error"]["kind"], "unknown_mode");
        assert_eq!(empty.calls().0, 0);

        // 3. Mode apply runs inside Monitor::transaction.
        let single = FakeCliBackend::single_mpg322ur_qd_oled_x24();
        let fp = parse_single_json(&run(&single, &["mode", "fps", "--gi", &gi, "--confirm", "--json"]))["fingerprint"]
            .as_str()
            .unwrap()
            .to_owned();
        let applied = run(
            &single,
            &["mode", "fps", "--gi", &gi, "--confirm-plan", &fp, "--from-mode", "user", "--apply", "--json"],
        );
        assert_eq!(applied.code, 0);
        assert_eq!(single.tx_calls(), 2);
        assert_eq!(single.calls().5, 1);

        let _ = std::fs::remove_file(&bad_gi_path);
    }

    #[cfg(unix)]
    #[test]
    fn ipc_version_mismatch_is_authoritative_even_with_other_error_body() {
        use std::io::{BufRead, BufReader, Write};
        use std::os::unix::net::UnixListener;

        let tmp = TempCliEndpoint::new("authver");
        std::fs::create_dir_all(&tmp.dir).expect("create dir");
        let IpcEndpoint::UnixSocket(ref sock_path) = tmp.endpoint;
        let listener = UnixListener::bind(sock_path).expect("bind mock listener");

        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("accept client");
            let mut line = String::new();
            let _ = BufReader::new(stream.try_clone().unwrap()).read_line(&mut line);
            let env = ResponseEnvelope::Err {
                protocol_version: 17,
                error: RemoteError::runtime("busy", "different error from incompatible daemon"),
            };
            let mut out = serde_json::to_vec(&env).unwrap();
            out.push(b'\n');
            stream.write_all(&out).unwrap();
            stream.flush().unwrap();
        });

        let res = run_ep(&tmp.endpoint, &["list", "--json"]);
        server.join().unwrap();

        assert_eq!(res.code, 1);
        assert_eq!(parse_single_json(&res)["error"]["kind"], "daemon_version_mismatch");
    }
}

mod human_formatting_tests {
    use super::*;

    fn synthetic_mpg322ur_qd_oled_x24_backend() -> FakeCliBackend {
        let mut values = vec![b'0'; 256];
        values[..6].copy_from_slice(b"5b001q");
        values[197] = b'\r';
        values[34] = b'0'; // mprt = 0 (Off)
        values[40] = b'1'; // adaptive_sync = 1 (On)
        values[71] = b'0' + 1; // mode = User
        values[72] = b'0' + 70; // brightness = 70
        values[76] = b'0' + 1; // color_temperature = 1 (6500K)
        values[80] = b'0'; // low_blue_light = 0 (Off)
        values[115] = b'1'; // static_screen_detection = On
        values[118] = b'0' + 6; // static_screen_level = 6 (UI 7)
        values[119] = b'1'; // multi_logo_detection = On
        values[120] = b'0' + 2; // multi_logo_level = 2 (Level 3)
        values[121] = b'1'; // taskbar_detection = On
        values[122] = b'0' + 1; // taskbar_level = 1 (Level 2)
        values[123] = b'1'; // boundary_detection = On
        values[124] = b'0' + 3; // boundary_level = 3 (Level 4)
        values[125] = b'1'; // v_split_detection = On
        values[126] = b'0'; // v_split_level = 0 (Level 1)
        values[127] = b'1'; // auto_dim = On
        values[130] = b'0' + 5; // auto_dim_level = 5 (UI 6)
        values[178] = b'1'; // multi_icon_detection = On
        values[179] = b'0' + 2; // multi_icon_level = 2 (Level 3)
        values[193] = b'0'; // corner_uniformity = 0 (Level 1)

        let mut status = vec![b'1'; 256];
        status[..6].copy_from_slice(b"5b00<1");
        status[138] = b'\r';
        status[26] = b'0'; // HDR off in status
        status[115] = b'0'; // HDR off in status

        let backend = FakeCliBackend::empty();
        let path = "/fake/synth-mpg322ur_qd_oled_x24";
        let info = DeviceInfo {
            path: path.to_owned(),
            serial: Some("SYNTH01".to_owned()),
            product: Some("MPG 322UR X24".to_owned()),
            model: ModelId::Mpg322urQdOledX24,
        };
        let mut st = backend.state.lock().unwrap();
        st.order.push(path.to_owned());
        st.devices.insert(
            path.to_owned(),
            FakeDevice {
                info,
                values,
                status,
                hdr: false,
                fail_hdr: false,
                bad_hdr: false,
                mismatch_offsets: Vec::new(),
                fail_apply_timeout: false,
                fail_apply_post_write_read: false,
            },
        );
        drop(st);
        backend
    }

    #[test]
    fn empty_list_prints_friendly_message_and_preserves_json_parity() {
        let backend = FakeCliBackend::empty();

        let human = run(&backend, &["list"]);
        assert_eq!(human.code, 0);
        assert_eq!(human.stderr, "");
        assert_eq!(human.stdout, "No supported MSI monitors found.\n");

        let json_out = run(&backend, &["list", "--json"]);
        assert_eq!(json_out.code, 0);
        assert_eq!(parse_single_json(&json_out), serde_json::json!({ "devices": [] }));
    }

    #[test]
    fn settings_human_output_has_no_debug_tokens_and_includes_offset_notes() {
        let backend = FakeCliBackend::empty();
        for (model_key, oled_care_levels) in [
            ("mpg322ur_qd_oled_x24", true),
            ("mpg271qr_qd_oled_x50", true),
            ("mpg341cqr_qd_oled_x36", true),
            ("mag271kpd7", false),
            ("mag322urd16", false),
            ("meg_x", true),
            ("mpgoled322urdy24", false),
            ("mag401qr20", false),
            ("mpg321urxw_qd_oled", false),
            ("mpg272urx_qd_oled", false),
            ("mpg322urx_qd_oled", false),
            ("mpg321curx_qd_oled", false),
            ("mpg491cqpx_qd_oled", false),
            ("mpg341cqpx_qd_oled", false),
            ("mpg321urx_qd_oled", false),
            ("mpg271qrx_qd_oled", false),
        ] {
            let human = run(&backend, &["settings", "--model", model_key]);
            assert_eq!(human.code, 0);
            assert_eq!(human.stderr, "");
            for forbidden in ["Enum {", "Range {", "Position {", "SideEffects", "Domain::", "Risk::"] {
                assert!(
                    !human.stdout.contains(forbidden),
                    "settings for {model_key} leaked Debug token {forbidden:?}:\n{}",
                    human.stdout
                );
            }
            if model_key.ends_with("_qd_oled") {
                assert!(human.stdout.contains("brightness"));
                assert!(!human.stdout.contains("6500K"));
                continue;
            }
            assert!(human.stdout.contains("on/off (0=Off, 1=On)"), "{}", human.stdout);
            assert!(human.stdout.contains("0..100"), "{}", human.stdout);
            assert!(human.stdout.contains("0=5000K, 1=6500K"), "{}", human.stdout);
            if oled_care_levels {
                assert!(human.stdout.contains("0..6 (UI 1..7, set = UI - 1)"), "{}", human.stdout);
                assert!(human.stdout.contains("0..5 (UI 1..6, set = UI - 1)"), "{}", human.stdout);
            }

            let json_out = run(&backend, &["settings", "--model", model_key, "--json"]);
            assert_eq!(json_out.code, 0);
            let v = parse_single_json(&json_out);
            assert_eq!(v["model_key"], model_key);
            assert!(v["settings"].is_array());
        }

        let writable = run(&backend, &["settings", "--model", "mpg322ur_qd_oled_x24"]);
        assert!(writable.stdout.contains("safe"), "{}", writable.stdout);
        assert!(writable.stdout.contains("side effects"), "{}", writable.stdout);
        assert!(writable.stdout.contains("blocked"), "{}", writable.stdout);
    }

    #[test]
    fn show_and_get_format_booleans_enums_and_all_offset_settings() {
        let backend = synthetic_mpg322ur_qd_oled_x24_backend();

        let show_human = run(&backend, &["show"]);
        assert_eq!(show_human.code, 0);
        assert_eq!(show_human.stderr, "");
        assert!(show_human.stdout.contains("low_blue_light             Off (0)"), "{}", show_human.stdout);
        assert!(show_human.stdout.contains("adaptive_sync              On (1)"), "{}", show_human.stdout);
        assert!(show_human.stdout.contains("color_temperature          6500K (1)"), "{}", show_human.stdout);
        assert!(show_human.stdout.contains("brightness                 70"), "{}", show_human.stdout);

        let offset_expectations = [
            ("corner_uniformity", "Level 1 (set: 0)", 0, 1),
            ("static_screen_level", "7 (set: 6)", 6, 7),
            ("multi_logo_level", "Level 3 (set: 2)", 2, 3),
            ("taskbar_level", "Level 2 (set: 1)", 1, 2),
            ("boundary_level", "Level 4 (set: 3)", 3, 4),
            ("v_split_level", "Level 1 (set: 0)", 0, 1),
            ("multi_icon_level", "Level 3 (set: 2)", 2, 3),
            ("auto_dim_level", "6 (set: 5)", 5, 6),
        ];

        for (id, expected_value, proto_val, ui_val) in offset_expectations {
            assert!(
                show_human.stdout.contains(&format!("  {id:<26} {expected_value}")),
                "show missing formatted offset setting {id}: expected {expected_value:?}\n{}",
                show_human.stdout
            );

            let get_human = run(&backend, &["get", id]);
            assert_eq!(get_human.code, 0);
            assert!(
                get_human.stdout.contains(&format!("  {id:<26} {expected_value}")),
                "get {id} expected {expected_value:?}, got:\n{}",
                get_human.stdout
            );
            assert!(!get_human.stdout.contains("protocol="), "{}", get_human.stdout);

            let get_json = run(&backend, &["get", id, "--json"]);
            assert_eq!(get_json.code, 0);
            let v = parse_single_json(&get_json);
            assert_eq!(v["setting"]["id"], id);
            assert_eq!(v["setting"]["value"], proto_val);
            assert_eq!(v["setting"]["ui_value"], ui_val);
        }

        let show_json = run(&backend, &["show", "--json"]);
        assert_eq!(show_json.code, 0);
        let vs = parse_single_json(&show_json);
        assert_eq!(vs["model"], "mpg322ur_qd_oled_x24");
        assert_eq!(vs["snapshot"]["mode"], "user");
    }

    #[test]
    fn set_dry_run_and_confirmation_refusal_show_labels_and_hide_raw_wire_bytes() {
        let backend = synthetic_mpg322ur_qd_oled_x24_backend();

        // Confirmation refusal for side-effect setting
        let ref_json = parse_single_json(&run(&backend, &["set", "mprt", "1", "--json"]));
        assert_eq!(ref_json["error"]["refusal"]["code"], "needs_confirmation");
        let fp = ref_json["error"]["fingerprint"].as_str().unwrap().to_owned();

        let ref_human = run(&backend, &["set", "mprt", "1"]);
        assert_eq!(ref_human.code, 3);
        assert!(ref_human.stderr.contains("MPRT needs confirmation:\n"), "{}", ref_human.stderr);
        assert!(ref_human.stderr.contains("  MPRT: Off (0) -> On (1)\n"), "{}", ref_human.stderr);
        assert!(ref_human.stderr.contains("  Adaptive-Sync: On (1) -> Off (0)\n"), "{}", ref_human.stderr);
        assert!(
            ref_human.stderr.contains(&format!("re-run with --confirm-plan {fp} --from-mode user --apply")),
            "{}",
            ref_human.stderr
        );

        // Confirmed dry-run preview
        let dry_human = run(&backend, &["set", "mprt", "1", "--confirm"]);
        assert_eq!(dry_human.code, 0);
        assert!(dry_human.stdout.contains("plan: MPRT: Off (0) -> On (1)\n"), "{}", dry_human.stdout);
        assert!(dry_human.stdout.contains("  side effect: Adaptive-Sync: On (1) -> Off (0)\n"), "{}", dry_human.stdout);
        assert!(dry_human.stdout.contains("  changes: "), "{}", dry_human.stdout);
        assert!(!dry_human.stdout.contains("  byte "), "raw wire byte lines should be hidden:\n{}", dry_human.stdout);
        assert!(
            dry_human.stdout.contains(&format!("re-run with --confirm-plan {fp} --from-mode user --apply")),
            "{}",
            dry_human.stdout
        );

        // JSON dry-run still carries full wire_changes
        let dry_json = parse_single_json(&run(&backend, &["set", "mprt", "1", "--confirm", "--json"]));
        assert_eq!(dry_json["result"], "dry_run");
        assert!(!dry_json["plan"]["wire_changes"].as_array().unwrap().is_empty());

        // PlanChanged refusal also uses labels
        backend.set_value_byte("/fake/synth-mpg322ur_qd_oled_x24", 40, b'0');
        let changed_human =
            run(&backend, &["set", "mprt", "1", "--confirm-plan", &fp, "--from-mode", "user", "--apply"]);
        assert_eq!(changed_human.code, 3);
        assert!(changed_human.stderr.contains("  MPRT: Off (0) -> On (1)\n"), "{}", changed_human.stderr);
        assert!(!changed_human.stderr.contains("  byte "), "{}", changed_human.stderr);
    }
}
#[test]
fn ipc_settings_json() {
    let out = run(&FakeCliBackend::empty(), &["settings", "--model", "mpg322ur_qd_oled_x24", "--json"]);
    assert_eq!(out.code, 0);
    assert!(out.stderr.is_empty());
    let v: Value = serde_json::from_str(&out.stdout).expect("valid json");
    assert_eq!(v["model"], "mpg322ur_qd_oled_x24");
    assert!(v["settings"].as_array().unwrap().iter().any(|s| s["id"] == "brightness"));
    let mode = v["settings"].as_array().unwrap().iter().find(|s| s["id"] == "mode").unwrap();
    assert!(mode["domain"]["options"].as_array().unwrap().contains(&serde_json::json!([8, "sRGB"])), "{mode}");
}

#[test]
fn ipc_settings_human_is_plain_language_without_debug_tokens() {
    let out = run(&FakeCliBackend::empty(), &["settings", "--model", "mpg322ur_qd_oled_x24"]);
    assert_eq!(out.code, 0);
    assert!(out.stderr.is_empty());
    let stdout = out.stdout;
    for forbidden in ["Enum {", "Range {", "Position {", "SideEffects"] {
        assert!(!stdout.contains(forbidden), "leaked Debug token {forbidden:?}:\n{stdout}");
    }
    assert!(stdout.contains("safe"), "{stdout}");
    assert!(stdout.contains("side effects"), "{stdout}");
    assert!(stdout.contains("blocked"), "{stdout}");
    assert!(stdout.contains("on/off (0=Off, 1=On)"), "{stdout}");
    assert!(stdout.contains("0=5000K, 1=6500K"), "{stdout}");
    assert!(stdout.contains("0..6 (UI 1..7, set = UI - 1)"), "{stdout}");
}
