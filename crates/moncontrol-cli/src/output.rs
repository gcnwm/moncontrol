//! Rendering uses only the names and domains returned by the running app.
use crate::args::{HELP_TEXT, USAGE_LINE};
use moncontrol_ipc::*;
use serde_json::{Value, json};
use std::fmt::Write as _;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandOutcome {
    pub code: u8,
    pub stdout: String,
    pub stderr: String,
}

impl CommandOutcome {
    pub fn ok(stdout: String) -> Self {
        Self { code: 0, stdout, stderr: String::new() }
    }

    pub fn json_ok(value: &Value) -> Self {
        Self { code: 0, stdout: format!("{value}\n"), stderr: String::new() }
    }
}

pub fn render_help(json_mode: bool) -> CommandOutcome {
    if json_mode {
        CommandOutcome::json_ok(&json!({
            "usage": USAGE_LINE,
            "commands": [
                "list [--json]",
                "settings [--model <key>] [--json]",
                "show [--device <path>] [--json]",
                "get <id> [--device <path>] [--json]",
                "dump [--device <path>] [--json]",
        "probe [--device <path>] [--fast] [--json]",
                "set <id> <value> [--device <path>] [--confirm | --confirm-plan <fingerprint> [--from-mode <mode>]] [--apply] [--json]",
                "mode <mode> [--gi <file>] [--device <path>] [--confirm | --confirm-plan <fingerprint> --from-mode <mode>] [--apply] [--json]",
            ],
        }))
    } else {
        CommandOutcome::ok(format!("{HELP_TEXT}\n"))
    }
}

fn text(v: &Value) -> &str {
    v.as_str().unwrap_or("?")
}
fn number(v: &Value) -> i64 {
    v.as_i64().unwrap_or_default()
}
fn domain(d: &Value, offset: i64) -> String {
    let min = number(&d["min"]);
    let max = number(&d["max"]);
    let note =
        if offset > 0 { format!("set = UI - {offset}") } else { format!("set = UI + {}", offset.unsigned_abs()) };
    match text(&d["kind"]) {
        "numeric" => "number".into(),
        "bool" => "on/off (0=Off, 1=On)".into(),
        "range" if offset != 0 => {
            format!("{min}..{max} (UI {}..{}, {note})", min.saturating_add(offset), max.saturating_add(offset))
        }
        "range" => format!("{min}..{max}"),
        "position" => format!("0..{max} (position)"),
        "color" => "0..255 (color)".into(),
        "enum" => {
            let opts = d["options"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|o| format!("{}={}", o[0], text(&o[1])))
                .collect::<Vec<_>>()
                .join(", ");
            if offset == 0 { opts } else { format!("{opts} ({note})") }
        }
        kind => kind.into(),
    }
}
fn value(d: &Value, v: i64, ui: i64) -> String {
    let label = match text(&d["kind"]) {
        "bool" => match v {
            0 => Some("Off"),
            1 => Some("On"),
            _ => None,
        },
        "enum" => d["options"].as_array().into_iter().flatten().find(|o| o[0] == v).and_then(|o| o[1].as_str()),
        _ => None,
    };
    match (label, ui == v) {
        (Some(label), true) => format!("{label} ({v})"),
        (Some(label), false) => format!("{label} (set: {v})"),
        (None, false) => format!("{ui} (set: {v})"),
        _ => v.to_string(),
    }
}
fn device_json(d: &Device) -> Value {
    let key = d.model.as_ref().map(|m| &m.key);
    json!({"path":d.path,"model":key,"model_key":key,"model_name":d.model.as_ref().map(|m|&m.name),"product":d.product,"serial":d.serial})
}
fn device_line(d: &Device) -> String {
    format!(
        "{}  {}  {}  serial={}\n",
        d.path,
        d.model.as_ref().map_or("?", |m| &m.name),
        d.product.as_deref().unwrap_or("?"),
        d.serial.as_deref().unwrap_or("?")
    )
}

fn reading(mut r: DeviceRead, get: Option<&str>, json: bool) -> CommandOutcome {
    let Some(m) = r.device.model else {
        return error(RemoteError::runtime("model_mismatch", "unidentified monitor"), json);
    };
    if let Some(id) = get {
        r.settings.retain(|s| s["id"] == id);
        if r.settings.is_empty() {
            return error(
                RemoteError::usage("unknown_setting", format!("unknown setting {id:?} for model {}", m.key)),
                json,
            );
        }
    }
    if json {
        for s in &mut r.settings {
            if let Some(obj) = s.as_object_mut() {
                obj.remove("ui_offset");
            }
        }
        let mut data = json!({"model":m.key,"hdr_active":r.hdr});
        if r.short {
            data["uart_version"] = json!(r.uart_version);
        }
        if get.is_some() {
            data["mode"] = json!(r.mode.key);
            data["setting"] = r.settings.remove(0);
        } else {
            data["snapshot"] = json!({"mode":r.mode.key,"available_modes":r.available_modes,"settings":r.settings});
        }
        return CommandOutcome::json_ok(&data);
    }
    let hdr = r.hdr.map_or("unknown".into(), |h| h.to_string());
    let mut out = format!("model: {}\nHDR active: {hdr}\n", m.name);
    if r.short {
        let _ = writeln!(out, "UART version: {}", r.uart_version.map_or("unknown".into(), |u| u.to_string()));
    }
    let _ = writeln!(out, "picture mode: {}", r.mode.key);
    let mut group = "";
    for s in &r.settings {
        if get.is_none() && group != text(&s["group"]) {
            group = text(&s["group"]);
            let _ = writeln!(out, "\n[{group}]");
        }
        let state = if s["available"] == false {
            "  (unavailable)"
        } else if s["writable"] == false {
            "  (read-only)"
        } else {
            ""
        };
        let formatted = if r.short && s["available"] == false {
            "unknown".into()
        } else {
            value(&s["domain"], number(&s["value"]), number(&s["ui_value"]))
        };
        let _ = writeln!(out, "  {:<26} {}{}", text(&s["id"]), formatted, state);
    }
    CommandOutcome::ok(out)
}
pub fn render(response: Response, get: Option<&str>, preview: bool, json: bool) -> CommandOutcome {
    match response {
        Response::DeviceRead { read } => reading(*read, get, json),
        Response::Devices { devices } => {
            if json {
                return CommandOutcome::json_ok(
                    &json!({"devices":devices.iter().map(device_json).collect::<Vec<_>>()}),
                );
            }
            if devices.is_empty() {
                return CommandOutcome::ok("No supported MSI monitors found.\n".into());
            }
            CommandOutcome::ok(devices.iter().map(device_line).collect())
        }
        Response::Settings { model, settings } => {
            if json {
                return CommandOutcome::json_ok(
                    &json!({"model":model.key,"model_key":model.key,"model_name":model.name,"settings":settings}),
                );
            }
            let mut out = format!("model: {}\n", model.name);
            for s in settings {
                let risk = text(&s["risk"]).replace('_', " ");
                let notes = s["notes"].as_str().unwrap_or_default();
                let _ = write!(
                    out,
                    "{:<26} {:<12} {}",
                    text(&s["id"]),
                    risk,
                    domain(&s["domain"], number(&s["ui_offset"]))
                );
                if !notes.is_empty() {
                    let _ = write!(out, "  {notes}");
                }
                out.push('\n');
            }
            CommandOutcome::ok(out)
        }
        Response::Reports { model, values, status } => {
            let values = crate::hex_upper(&values);
            let status = crate::hex_upper(&status);
            if json {
                CommandOutcome::json_ok(&json!({"model":model,"values":values,"status":status}))
            } else {
                CommandOutcome::ok(format!("values={values}\nstatus={status}\n"))
            }
        }
        Response::ProbeReport { report, text } => {
            if json {
                CommandOutcome::json_ok(&report)
            } else {
                CommandOutcome::ok(text)
            }
        }
        Response::PlanOutcome { outcome } => plan(*outcome, preview, json, None),
        _ => error(RemoteError::runtime("daemon_error", "unexpected daemon response"), json),
    }
}
fn change(c: &Value, labels: &Value, plan: bool) -> String {
    if c["kind"] == "mode" {
        return format!("{}: {} -> {}", if plan { "Picture Mode" } else { "mode" }, text(&c["from"]), text(&c["to"]));
    }
    let id = text(&c["id"]);
    let info = &labels[id];
    let show = |v: &Value| {
        let n = number(v);
        value(&info["domain"], n, n.saturating_add(number(&info["ui_offset"])))
    };
    format!("{}: {} -> {}", info["label"].as_str().unwrap_or(id), show(&c["from"]), show(&c["to"]))
}
fn changes(out: &mut String, data: &Value, labels: &Value, plan: bool) {
    if !data["change"].is_null() {
        let _ = writeln!(out, "{}{}", if plan { "plan: " } else { "  " }, change(&data["change"], labels, plan));
    }
    for e in data["effects"].as_array().into_iter().flatten() {
        let _ = writeln!(out, "  {}{}", if plan { "side effect: " } else { "" }, change(e, labels, plan));
    }
}
fn rerun(fp: &str, mode: &str) -> String {
    format!("re-run with --confirm-plan {fp} --from-mode {mode} --apply")
}
fn plan(o: Outcome, preview: bool, json: bool, failure: Option<(&str, &str)>) -> CommandOutcome {
    let mut out = String::new();
    changes(&mut out, &o.plan, &o.labels, true);
    let n = o.plan["wire_changes"].as_array().map_or(0, Vec::len);
    if n > 0 {
        let _ = writeln!(out, "  changes: {n} wire byte{}", if n == 1 { "" } else { "s" });
    }
    let mut data = json!({"model":o.model,"result":o.result,"plan":o.plan});
    match o.result {
        PlanExecResult::DryRun | PlanExecResult::NoChange => {
            data["change"] = o.plan["change"].clone();
            data["fingerprint"] = json!(o.fingerprint);
            data["from_mode"] = json!(o.from_mode);
            if let Some(fp) = &o.fingerprint {
                let _ = writeln!(out, "fingerprint: {fp}");
            }
            if o.result == PlanExecResult::NoChange {
                out.push_str("nothing to change\n");
            } else if let (true, Some(fp), Some(mode)) = (preview, o.fingerprint, o.from_mode) {
                let _ = writeln!(out, "dry run\n{}", rerun(&fp, &mode));
            } else {
                out.push_str("dry run; add --apply to send\n");
            }
        }
        PlanExecResult::Verified => out.push_str("applied and verified\n"),
        _ => {
            let msg = format!("device state differs from plan at payload offsets {:?}", o.mismatched);
            let (kind, message) = failure.unwrap_or(match o.result {
                PlanExecResult::Mismatch => ("verification_mismatch", &msg),
                PlanExecResult::Unverifiable => ("unverifiable", "sent, cannot be verified"),
                _ => ("unknown", "write result unknown"),
            });
            data["result"] = json!("unverified");
            data["mismatched"] = json!(o.mismatched);
            data["error"] = json!({"kind":kind,"message":message});
            return CommandOutcome {
                code: 4,
                stdout: if json { format!("{data}\n") } else { out },
                stderr: if json { String::new() } else { format!("{message}\n") },
            };
        }
    }
    if json { CommandOutcome::json_ok(&data) } else { CommandOutcome::ok(out) }
}
pub fn error(e: RemoteError, json: bool) -> CommandOutcome {
    let code = e.class.exit_code();
    let mut data = json!({"kind":e.kind,"message":e.message});
    let mut stderr = format!("error: {}\n", e.message);
    match e.kind.as_str() {
        "verification_read_failed" => {
            if let Ok(o) = serde_json::from_value(e.data) {
                return plan(o, false, json, Some((&e.kind, &e.message)));
            }
        }
        "no_saved_profile" => data["saved_modes"] = e.data["saved_modes"].clone(),
        "unknown_setting" => {}
        "usage" => {
            let _ = writeln!(stderr, "{USAGE_LINE}");
        }
        "multiple_devices" => {
            if let Ok(devices) = serde_json::from_value::<Vec<Device>>(e.data) {
                data["devices"] = json!(devices.iter().map(device_json).collect::<Vec<_>>());
                stderr = format!("error: {}:\n", e.message);
                for d in devices {
                    let _ = write!(stderr, "  {}", device_line(&d));
                }
            }
        }
        "refusal" => {
            let mut r = e.data;
            let labels = r.as_object_mut().and_then(|m| m.remove("labels")).unwrap_or_default();
            stderr = format!("refused: {}\n", e.message);
            if matches!(r["code"].as_str(), Some("needs_confirmation" | "plan_changed")) {
                for key in ["effects", "change", "from_mode", "fingerprint"] {
                    data[key] = r[key].clone();
                }
                if let (Some(fp), Some(mode)) = (r["fingerprint"].as_str(), r["from_mode"].as_str()) {
                    let id = text(&r["id"]);
                    stderr = if r["code"] == "plan_changed" {
                        "the monitor changed since the plan was reviewed; nothing was sent. New plan:\n".into()
                    } else {
                        format!("{} needs confirmation:\n", labels[id]["label"].as_str().unwrap_or(id))
                    };
                    changes(&mut stderr, &r, &labels, false);
                    let _ = writeln!(stderr, "{}", rerun(fp, mode));
                }
            }
            data["refusal"] = r;
        }
        _ => {
            stderr = format!("error ({}): {}\n", e.kind, e.message);
            if !e.data.is_null() {
                data["data"] = e.data;
            }
        }
    }
    CommandOutcome {
        code,
        stdout: if json { format!("{}\n", json!({"error":data})) } else { String::new() },
        stderr: if json { String::new() } else { stderr },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn future_identifiers_and_error_classes_survive() {
        for json in [false, true] {
            let response=serde_json::from_value(json!({"op":"device_read","future":true,
                "device":{"path":"demo","model":{"key":"future_model","name":"future_model","writable":false}},
                "mode":{"key":"future_mode","label":"Future mode"},
                "settings":[{"id":"future_setting","group":"test","value":7,"ui_value":7,"domain":{"kind":"numeric"}}]})).unwrap();
            let out = render(response, None, false, json);
            for key in ["future_setting", "future_model", "future_mode"] {
                assert!(out.stdout.contains(key));
            }
            for (class, code) in [
                (ErrorClass::Runtime, 1),
                (ErrorClass::Usage, 2),
                (ErrorClass::Refused, 3),
                (ErrorClass::Unverified, 4),
            ] {
                let out = error(RemoteError { class, ..RemoteError::runtime("future_error", "new failure") }, json);
                assert_eq!(out.code, code);
                assert!(format!("{}{}", out.stdout, out.stderr).contains("future_error"));
            }
        }
    }
}
