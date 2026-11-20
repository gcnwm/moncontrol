//! Command execution and device selection logic.

use crate::args::{has_json_flag, parse_args, Command};
use crate::backend::{CliBackend, CliMonitor};
use crate::output::{
    device_json, format_plan_human, render_error, render_help, render_verification_mismatch,
    render_verification_read_failed, CliError, CommandOutcome,
};
use moncontrol_hid::HidError;
use moncontrol_protocol::model::ModelId;
use moncontrol_protocol::plan::{Context, Plan, Refusal};
use moncontrol_protocol::profiles::{import_gi_export, ModeProfile};
use serde_json::json;
use std::ffi::OsString;
use std::fmt::Write as _;
use std::path::Path;

pub fn execute<B: CliBackend>(args: &[OsString], backend: &B) -> CommandOutcome {
    let json_hint = has_json_flag(args);
    let parsed = match parse_args(args) {
        Ok(p) => p,
        Err(e) => return render_error(CliError::from_parse(e), json_hint),
    };
    let json = parsed.json;
    let res = match parsed.command {
        Command::Help => return render_help(json),
        Command::List => cmd_list(backend, json),
        Command::Settings { model } => cmd_settings(model, json),
        Command::Show { device } => cmd_show(backend, device, json),
        Command::Get { id, device } => cmd_get(backend, id, device, json),
        Command::Dump { device } => cmd_dump(backend, device, json),
        Command::Set { id, value, device, confirm, apply } => {
            cmd_set(backend, id, value, device, confirm, apply, json)
        }
        Command::Mode { mode, gi_file, device, confirm, apply } => {
            cmd_mode(backend, mode, gi_file, device, confirm, apply, json)
        }
    };
    match res {
        Ok(outcome) => outcome,
        Err(err) => render_error(err, json),
    }
}

fn open_selected<B: CliBackend>(backend: &B, requested_path: Option<&str>) -> Result<B::Monitor, CliError> {
    let devices = backend.list().map_err(CliError::from_hid)?;
    match requested_path {
        Some(path) => {
            let Some(dev) = devices.into_iter().find(|d| d.path == path) else {
                return Err(CliError::not_found(format!(
                    "no supported MSI monitor found at device path {path:?}"
                )));
            };
            backend.open(&dev.path).map_err(CliError::from_hid)
        }
        None => match devices.len() {
            0 => Err(CliError::not_found("no supported MSI monitor found")),
            1 => backend.open(&devices[0].path).map_err(CliError::from_hid),
            _ => Err(CliError::MultipleDevices { devices }),
        },
    }
}

fn cmd_list<B: CliBackend>(backend: &B, json_mode: bool) -> Result<CommandOutcome, CliError> {
    let devices = backend.list().map_err(CliError::from_hid)?;
    if json_mode {
        let items: Vec<_> = devices.iter().map(device_json).collect();
        return Ok(CommandOutcome::json_ok(&json!({ "devices": items })));
    }
    let mut out = String::new();
    for d in &devices {
        let _ = writeln!(
            out,
            "{}  {}  {}  serial={}",
            d.path,
            d.model.info().name,
            d.product.as_deref().unwrap_or("?"),
            d.serial.as_deref().unwrap_or("?"),
        );
    }
    Ok(CommandOutcome::ok(out))
}

fn cmd_settings(model: ModelId, json_mode: bool) -> Result<CommandOutcome, CliError> {
    let info = model.info();
    if json_mode {
        return Ok(CommandOutcome::json_ok(&json!({
            "model": info.id,
            "model_key": info.key,
            "model_name": info.name,
            "settings": info.id.catalog(),
        })));
    }
    let mut out = format!("model: {}\n", info.name);
    for s in info.id.catalog() {
        let _ = writeln!(out, "{:<26} {:<11} {:?}  {}", s.id, format!("{:?}", s.risk), s.domain, s.notes);
    }
    Ok(CommandOutcome::ok(out))
}

fn cmd_show<B: CliBackend>(backend: &B, device: Option<&str>, json_mode: bool) -> Result<CommandOutcome, CliError> {
    let m = open_selected(backend, device)?;
    let (v, s) = m.read_stable().map_err(CliError::from_hid)?;
    let hdr = m.read_hdr().map_err(CliError::from_hid)?;
    let model = m.model();
    let snap = model.snapshot(&v, &s).map_err(CliError::from_codec)?;
    if json_mode {
        return Ok(CommandOutcome::json_ok(&json!({
            "model": model,
            "hdr_active": hdr,
            "snapshot": snap,
        })));
    }
    let mut out = format!("model: {}\nHDR active: {hdr}\npicture mode: {}\n", model.info().name, snap.mode);
    let mut group = "";
    for x in &snap.settings {
        if x.group != group {
            group = x.group;
            let _ = writeln!(out, "\n[{group}]");
        }
        let state = if !x.available {
            "  (unavailable)"
        } else if !x.writable {
            "  (read-only)"
        } else {
            ""
        };
        let _ = writeln!(out, "  {:<26} {:>5}{}", x.id, x.ui_value, state);
    }
    Ok(CommandOutcome::ok(out))
}

fn unknown_setting_error(id: &str, model: ModelId) -> CliError {
    CliError::usage_kind(
        "unknown_setting",
        format!("unknown setting {id:?} for model {}", model.info().key),
    )
}

fn cmd_get<B: CliBackend>(
    backend: &B,
    id: &str,
    device: Option<&str>,
    json_mode: bool,
) -> Result<CommandOutcome, CliError> {
    let m = open_selected(backend, device)?;
    let (v, s) = m.read_stable().map_err(CliError::from_hid)?;
    let hdr = m.read_hdr().map_err(CliError::from_hid)?;
    let model = m.model();
    let snap = model.snapshot(&v, &s).map_err(CliError::from_codec)?;
    let mode = snap.mode;
    let Some(view) = snap.settings.into_iter().find(|x| x.id == id) else {
        return Err(unknown_setting_error(id, model));
    };
    if json_mode {
        return Ok(CommandOutcome::json_ok(&json!({
            "model": model,
            "hdr_active": hdr,
            "mode": mode,
            "setting": view,
        })));
    }
    let state = if !view.available {
        "  (unavailable)"
    } else if !view.writable {
        "  (read-only)"
    } else {
        ""
    };
    let proto_note = if view.value != view.ui_value {
        format!("  (protocol={})", view.value)
    } else {
        String::new()
    };
    let out = format!(
        "model: {}\nHDR active: {hdr}\npicture mode: {mode}\n  {:<26} {:>5}{}{}\n",
        model.info().name,
        view.id,
        view.ui_value,
        proto_note,
        state,
    );
    Ok(CommandOutcome::ok(out))
}

fn hex_upper(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        let _ = write!(s, "{b:02X}");
    }
    s
}

fn cmd_dump<B: CliBackend>(backend: &B, device: Option<&str>, json_mode: bool) -> Result<CommandOutcome, CliError> {
    let m = open_selected(backend, device)?;
    let (v, s) = m.read_stable().map_err(CliError::from_hid)?;
    let values_hex = hex_upper(&v);
    let status_hex = hex_upper(&s);
    if json_mode {
        return Ok(CommandOutcome::json_ok(&json!({
            "model": m.model(),
            "values": values_hex,
            "status": status_hex,
        })));
    }
    Ok(CommandOutcome::ok(format!("values={values_hex}\nstatus={status_hex}\n")))
}

fn cmd_set<B: CliBackend>(
    backend: &B,
    id: &str,
    value: i32,
    device: Option<&str>,
    confirm: bool,
    apply: bool,
    json_mode: bool,
) -> Result<CommandOutcome, CliError> {
    let m = open_selected(backend, device)?;
    let (v, s) = m.read_stable().map_err(CliError::from_hid)?;
    let ctx = Context { hdr_active: Some(m.read_hdr().map_err(CliError::from_hid)?) };
    let planned = m.model().plan_set(&v, &s, ctx, id, value, confirm);
    run_plan(&m, planned, apply, json_mode)
}

pub(crate) fn load_mode_profile(
    raw: &str,
    file_label: &Path,
    model: ModelId,
    mode_key: &str,
) -> Result<ModeProfile, CliError> {
    let text = raw.strip_prefix('\u{feff}').unwrap_or(raw);
    let imported = import_gi_export(text).map_err(CliError::invalid_gi_export)?;
    let label = file_label.display();
    if let Some(first) = imported.first()
        && first.profile.model != model
    {
        return Err(CliError::usage_kind(
            "wrong_model",
            format!(
                "profile file \"{label}\" is for {}, expected {}",
                first.profile.model.info().key,
                model.info().key
            ),
        ));
    }
    let Some(target) = imported.into_iter().find(|i| i.profile.mode == mode_key) else {
        return Err(CliError::usage_kind(
            "missing_mode",
            format!("{label} has no profile for mode {mode_key}"),
        ));
    };
    Ok(target.profile)
}

fn cmd_mode<B: CliBackend>(
    backend: &B,
    mode: &str,
    gi_file: &Path,
    device: Option<&str>,
    confirm: bool,
    apply: bool,
    json_mode: bool,
) -> Result<CommandOutcome, CliError> {
    let m = open_selected(backend, device)?;
    let model = m.model();
    let key = mode.to_ascii_lowercase();
    let Some(&mode_key) = model.picture_modes().iter().find(|k| **k == key) else {
        return Err(CliError::usage_kind(
            "unknown_mode",
            format!("unknown picture mode {mode:?}; known: {}", model.picture_modes().join(", ")),
        ));
    };
    let raw = std::fs::read_to_string(gi_file).map_err(|e| CliError::io(gi_file, e))?;
    let profile = load_mode_profile(&raw, gi_file, model, mode_key)?;
    let (v, s) = m.read_stable().map_err(CliError::from_hid)?;
    let ctx = Context { hdr_active: Some(m.read_hdr().map_err(CliError::from_hid)?) };
    let planned = model.plan_switch_mode(&v, &s, ctx, &profile, confirm);
    run_plan(&m, planned, apply, json_mode)
}

fn run_plan<M: CliMonitor>(
    m: &M,
    planned: Result<Plan, Refusal>,
    apply: bool,
    json_mode: bool,
) -> Result<CommandOutcome, CliError> {
    let model = m.model();
    let p = match planned {
        Ok(p) => p,
        Err(Refusal::UnknownSetting { id }) => return Err(unknown_setting_error(&id, model)),
        Err(r) => return Err(CliError::Refusal(r)),
    };
    let mut human_out = format_plan_human(&p);

    if p.wire_changes.is_empty() {
        if json_mode {
            return Ok(CommandOutcome::json_ok(&json!({
                "model": model,
                "result": "no_change",
                "plan": p,
            })));
        }
        human_out.push_str("nothing to change\n");
        return Ok(CommandOutcome::ok(human_out));
    }

    if !apply {
        if json_mode {
            return Ok(CommandOutcome::json_ok(&json!({
                "model": model,
                "result": "dry_run",
                "plan": p,
            })));
        }
        human_out.push_str("dry run; add --apply to send\n");
        return Ok(CommandOutcome::ok(human_out));
    }

    let applied = match m.apply(&p) {
        Ok(a) => a,
        Err(err @ HidError::PostWriteRead(_)) => {
            return Ok(render_verification_read_failed(model, p, &err, human_out, json_mode));
        }
        Err(err) => return Err(CliError::from_hid(err)),
    };
    if applied.mismatched.is_empty() {
        if json_mode {
            return Ok(CommandOutcome::json_ok(&json!({
                "model": model,
                "result": "verified",
                "plan": p,
            })));
        }
        human_out.push_str("applied and verified\n");
        Ok(CommandOutcome::ok(human_out))
    } else {
        Ok(render_verification_mismatch(
            model,
            p,
            applied.mismatched,
            human_out,
            json_mode,
        ))
    }
}
