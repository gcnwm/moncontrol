//! Conformance against vectors produced by running Gaming Intelligence 0.1.4.9's own MPG 322UR QD-OLED X24 code
//! (research/tools/oracle/Oracle.cs `golden`) on 223 real device snapshots.
//!
//! Set MPG322UR_QD_OLED_X24_GOLDEN to override the default path.

use moncontrol_protocol::fixtures::mpg322ur_qd_oled_x24::{
    Mode, ModeList, Payload, Profile, behavior, codec, load_state,
};
use serde_json::Value;
use std::path::PathBuf;
use std::sync::LazyLock;

static GOLDEN: LazyLock<Value> = LazyLock::new(|| {
    let path = std::env::var_os("MPG322UR_QD_OLED_X24_GOLDEN")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../research/golden/x24-golden.json"));
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()));
    serde_json::from_str(&text).expect("golden json")
});

fn hex(s: &str) -> Vec<u8> {
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect()
}
fn payload(s: &str) -> Payload {
    hex(s).try_into().expect("256 bytes")
}

const APP_MODE_NAMES: [(&str, Mode); Mode::COUNT] = [
    ("ECO", Mode::Eco),
    ("User", Mode::User),
    ("PremiumColor", Mode::PremiumColor),
    ("FPS", Mode::Fps),
    ("Racing", Mode::Racing),
    ("RTS", Mode::Rts),
    ("RPG", Mode::Rpg),
    ("BlackWhite", Mode::BlackWhite),
    ("HDR", Mode::Srgb),
    ("AdobeRGB", Mode::AdobeRgb),
    ("DisplayP3", Mode::DisplayP3),
];

/// Compare our profile with the app's JSON dump; returns a list of mismatches.
fn diff_profile(ctx: &str, p: &Profile, modes: &ModeList, want: &Value) -> Vec<String> {
    let mut out = Vec::new();
    let fields = want["fields"].as_object().expect("fields");
    for (path, st) in p.cmd_fields() {
        let w = &fields[path];
        let (v, e, vis) = (w["v"].as_i64().unwrap() as i32, w["e"].as_bool().unwrap(), w["vis"].as_bool().unwrap());
        if (st.value, st.enabled, st.visible) != (v, e, vis) {
            out.push(format!("{ctx}: {path} ours=({},{},{}) app=({v},{e},{vis})", st.value, st.enabled, st.visible));
        }
    }
    for (path, is_bool, val) in p.num_fields() {
        let w = &fields[path];
        let app = if is_bool { w.as_bool().unwrap() as i32 } else { w.as_i64().unwrap() as i32 };
        if app != val {
            out.push(format!("{ctx}: {path} ours={val} app={app}"));
        }
    }
    let wm = want["modes"].as_object().expect("modes");
    for (name, m) in APP_MODE_NAMES {
        if wm[name].as_bool().unwrap() != modes.get(m) {
            out.push(format!("{ctx}: mode {name} ours={} app={}", modes.get(m), wm[name]));
        }
    }
    out
}

fn diff_bytes(ctx: &str, ours: &Payload, app: &Payload) -> Vec<String> {
    ours.iter()
        .zip(app)
        .enumerate()
        .filter(|(_, (a, b))| a != b)
        .map(|(i, (a, b))| format!("{ctx}: byte {i} ours={a:02X} app={b:02X}"))
        .collect()
}

fn report(failures: Vec<String>, total: usize, what: &str) {
    if !failures.is_empty() {
        let shown: Vec<_> = failures.iter().take(40).cloned().collect();
        panic!("{} {what} mismatches (of {total} cases):\n{}", failures.len(), shown.join("\n"));
    }
}

#[test]
fn read_state_and_noop_write_match_app() {
    let g = &*GOLDEN;
    let states = g["states"].as_array().unwrap();
    assert!(states.len() > 200);
    let mut fails = Vec::new();
    for s in states {
        let name = s["name"].as_str().unwrap();
        let values = payload(s["values"].as_str().unwrap());
        let status = payload(s["status"].as_str().unwrap());
        let (p, modes) = load_state(&values, &status).expect("load");
        fails.extend(diff_profile(name, &p, &modes, &s["parsed"]));
        let built = codec::build_values(&p).expect("build");
        fails.extend(diff_bytes(&format!("{name} noop"), &built, &payload(s["noop"].as_str().unwrap())));
        for (key, hdr) in [("presync_hdr0", 0), ("presync_hdr1", 1)] {
            let (mut q, _) = load_state(&values, &status).unwrap();
            let pre = codec::pre_send_sync(&mut q, &values, &status, hdr).unwrap().preliminary;
            match (pre, s[key].as_str()) {
                (None, None) => {}
                (Some(a), Some(b)) => fails.extend(diff_bytes(&format!("{name} {key}"), &a, &payload(b))),
                (a, b) => fails.push(format!("{name} {key}: ours={} app={}", a.is_some(), b.is_some())),
            }
        }
    }
    report(fails, states.len(), "state");
}

#[test]
fn single_changes_match_app() {
    let g = &*GOLDEN;
    let states: std::collections::HashMap<&str, &Value> =
        g["states"].as_array().unwrap().iter().map(|s| (s["name"].as_str().unwrap(), s)).collect();
    let changes = g["changes"].as_array().unwrap();
    let mut fails = Vec::new();
    let mut checked = 0;
    for c in changes {
        if c.get("error").is_some() {
            continue;
        }
        let base = states[c["base"].as_str().unwrap()];
        let values = payload(base["values"].as_str().unwrap());
        let status = payload(base["status"].as_str().unwrap());
        let change = c["change"].as_str().unwrap();
        let (path, val) = change.split_once('=').unwrap();
        let val: i32 = val.parse().unwrap();
        let field = Profile::find_cmd(path).unwrap_or_else(|| panic!("unknown field {path}"));

        let (mut p, mut modes) = load_state(&values, &status).unwrap();
        p.set_value(field, val);
        behavior::update_behavior(&mut p, &mut modes, Profile::command_type(field), val);
        match codec::build_values(&p) {
            Ok(w) => fails.extend(diff_bytes(change, &w, &payload(c["wire"].as_str().unwrap()))),
            Err(e) => fails.push(format!("{change}: build error {e}")),
        }
        fails.extend(diff_profile(change, &p, &modes, &c["after"]));
        let pre = codec::pre_send_sync(&mut p, &values, &status, 0).unwrap().preliminary;
        match (pre, c["pre_hdr0"].as_str()) {
            (None, None) => {}
            (Some(a), Some(b)) => fails.extend(diff_bytes(&format!("{change} pre"), &a, &payload(b))),
            (a, b) => fails.push(format!("{change} pre: ours={} app={}", a.is_some(), b.is_some())),
        }
        checked += 1;
    }
    assert!(checked > 1000, "only {checked} change vectors were compared");
    report(fails, checked, "change");
}
