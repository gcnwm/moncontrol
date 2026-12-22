//! Command execution, daemon-first IPC auto-routing, and device selection logic.

use crate::args::{has_json_flag, parse_args, Command, ReviewedArg};
use crate::backend::{CliBackend, CliMonitor, CliMonitorTx, HidBackend};
use crate::output::{
    device_json, format_domain, format_plan_human, format_risk, format_setting_value,
    render_error, render_help, render_verification_mismatch, render_verification_read_failed,
    render_verification_read_failed_message, rerun_command, CliError, CommandOutcome,
};
use crate::probe::{run_probe, select_candidate};
use moncontrol_daemon::{
    default_endpoint, DaemonError, DaemonPlanOutcome, IpcClient, IpcClientError, IpcConnectError,
    IpcEndpoint, PlanExecResult, Request, Response, WireReviewed,
};
use moncontrol_hid::{DeviceInfo, HidError};
use moncontrol_protocol::model::ModelId;
use moncontrol_protocol::plan::{Confirmation, Context, Plan, PlanFingerprint, Refusal, Reviewed};
use moncontrol_protocol::profiles::{import_gi_export, ModeProfile};
use serde_json::json;
use std::ffi::OsString;
use std::fmt::Write as _;
use std::path::Path;

/// Device command after all pure offline validation (including `--gi` parsing for `mode`).
enum PreparedCommand<'a> {
    List,
    Show {
        device: Option<&'a str>,
    },
    Get {
        id: &'a str,
        device: Option<&'a str>,
    },
    Dump {
        device: Option<&'a str>,
    },
    Probe {
        device: Option<&'a str>,
        fast: bool,
    },
    Set {
        id: &'a str,
        value: i32,
        device: Option<&'a str>,
        confirm: bool,
        reviewed: Option<ReviewedArg>,
        apply: bool,
    },
    Mode {
        gi_file: &'a Path,
        profile: ModeProfile,
        device: Option<&'a str>,
        confirm: bool,
        reviewed: Option<ReviewedArg>,
        apply: bool,
    },
}

fn prepare_device_command(cmd: Command<'_>) -> Result<PreparedCommand<'_>, CliError> {
    match cmd {
        Command::Help | Command::Settings { .. } => {
            unreachable!("offline commands are handled before prepare_device_command")
        }
        Command::List => Ok(PreparedCommand::List),
        Command::Show { device } => Ok(PreparedCommand::Show { device }),
        Command::Get { id, device } => Ok(PreparedCommand::Get { id, device }),
        Command::Dump { device } => Ok(PreparedCommand::Dump { device }),
        Command::Probe { device, fast } => Ok(PreparedCommand::Probe { device, fast }),
        Command::Set {
            id,
            value,
            device,
            confirm,
            reviewed,
            apply,
        } => Ok(PreparedCommand::Set {
            id,
            value,
            device,
            confirm,
            reviewed,
            apply,
        }),
        Command::Mode {
            mode,
            gi_file,
            device,
            confirm,
            reviewed,
            apply,
        } => {
            let profile = prepare_mode_profile(mode, gi_file)?;
            Ok(PreparedCommand::Mode {
                gi_file,
                profile,
                device,
                confirm,
                reviewed,
                apply,
            })
        }
    }
}

/// Execute CLI arguments directly against the provided [`CliBackend`].
#[cfg(test)]
pub fn execute<B: CliBackend>(args: &[OsString], backend: &B) -> CommandOutcome {
    let json_hint = has_json_flag(args);
    let parsed = match parse_args(args) {
        Ok(p) => p,
        Err(e) => return render_error(CliError::from_parse(e), json_hint),
    };
    let json = parsed.json;
    match parsed.command {
        Command::Help => render_help(json),
        Command::Settings { model } => match cmd_settings(model, json) {
            Ok(outcome) => outcome,
            Err(err) => render_error(err, json),
        },
        other => match prepare_device_command(other) {
            Ok(prepared) => execute_direct(prepared, backend, json),
            Err(err) => render_error(err, json),
        },
    }
}

/// Production CLI entrypoint: route through a running MonControl daemon over local IPC,
/// falling back transparently to direct [`HidBackend`] only when no daemon is running.
pub fn execute_auto(args: &[OsString]) -> CommandOutcome {
    let endpoint = default_endpoint();
    execute_with_endpoint(args, &endpoint, &HidBackend)
}

/// Route device commands through the daemon at `endpoint` when running, falling back to
/// `fallback_backend` only on [`IpcConnectError::NotRunning`].
pub fn execute_with_endpoint<B: CliBackend>(
    args: &[OsString],
    endpoint: &IpcEndpoint,
    fallback_backend: &B,
) -> CommandOutcome {
    let json_hint = has_json_flag(args);
    let parsed = match parse_args(args) {
        Ok(p) => p,
        Err(e) => return render_error(CliError::from_parse(e), json_hint),
    };
    let json = parsed.json;
    match parsed.command {
        Command::Help => return render_help(json),
        Command::Settings { model } => {
            return match cmd_settings(model, json) {
                Ok(outcome) => outcome,
                Err(err) => render_error(err, json),
            };
        }
        _ => {}
    }

    // Validate local inputs (including `--gi` file and mode key for `mode`) BEFORE connecting
    // to IPC or enumerating HID devices, so an absent monitor never masks local input errors.
    let prepared = match prepare_device_command(parsed.command) {
        Ok(p) => p,
        Err(err) => return render_error(err, json),
    };

    match IpcClient::connect(endpoint) {
        Ok(mut client) => match execute_via_daemon(&mut client, prepared, json) {
            Ok(outcome) => outcome,
            Err(err) => render_error(err, json),
        },
        Err(IpcConnectError::NotRunning) => execute_direct(prepared, fallback_backend, json),
        Err(IpcConnectError::Io(err)) => render_error(CliError::from_ipc_connect(err), json),
    }
}

fn execute_direct<B: CliBackend>(
    prepared: PreparedCommand<'_>,
    backend: &B,
    json: bool,
) -> CommandOutcome {
    let res = match prepared {
        PreparedCommand::List => cmd_list(backend, json),
        PreparedCommand::Show { device } => cmd_show(backend, device, json),
        PreparedCommand::Get { id, device } => cmd_get(backend, id, device, json),
        PreparedCommand::Dump { device } => cmd_dump(backend, device, json),
        PreparedCommand::Probe { device, fast } => cmd_probe(backend, device, !fast, json),
        PreparedCommand::Set {
            id,
            value,
            device,
            confirm,
            reviewed,
            apply,
        } => confirmation(confirm, reviewed, apply)
            .and_then(|request| cmd_set(backend, id, value, device, request, json)),
        PreparedCommand::Mode {
            gi_file,
            profile,
            device,
            confirm,
            reviewed,
            apply,
        } => confirmation(confirm, reviewed, apply)
            .and_then(|request| cmd_mode(backend, gi_file, profile, device, request, json)),
    };
    match res {
        Ok(outcome) => outcome,
        Err(err) => render_error(err, json),
    }
}

fn select_device_info(
    devices: Vec<DeviceInfo>,
    requested_path: Option<&str>,
) -> Result<DeviceInfo, CliError> {
    match requested_path {
        Some(path) => devices
            .into_iter()
            .find(|d| d.path == path)
            .ok_or_else(|| {
                CliError::not_found(format!(
                    "no supported MSI monitor found at device path {path:?}"
                ))
            }),
        None => match devices.len() {
            0 => Err(CliError::not_found("no supported MSI monitor found")),
            1 => Ok(devices.into_iter().next().expect("single device")),
            _ => Err(CliError::MultipleDevices { devices }),
        },
    }
}

fn open_selected<B: CliBackend>(
    backend: &B,
    requested_path: Option<&str>,
) -> Result<B::Monitor, CliError> {
    let devices = backend.list().map_err(CliError::from_hid)?;
    let chosen = select_device_info(devices, requested_path)?;
    backend.open(&chosen.path).map_err(CliError::from_hid)
}

fn render_list(devices: &[DeviceInfo], json_mode: bool) -> Result<CommandOutcome, CliError> {
    if json_mode {
        let items: Vec<_> = devices.iter().map(device_json).collect();
        return Ok(CommandOutcome::json_ok(&json!({ "devices": items })));
    }
    if devices.is_empty() {
        return Ok(CommandOutcome::ok("No supported MSI monitors found.\n".to_owned()));
    }
    let mut out = String::new();
    for d in devices {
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

fn cmd_list<B: CliBackend>(backend: &B, json_mode: bool) -> Result<CommandOutcome, CliError> {
    let mut devices = backend.list().map_err(CliError::from_hid)?;
    for device in &mut devices {
        if let Ok(monitor) = backend.open(&device.path) {
            device.model = monitor.model();
        }
    }
    render_list(&devices, json_mode)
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
        let risk = format_risk(s.risk);
        let domain = format_domain(s.domain, s.ui_offset);
        if s.notes.is_empty() {
            let _ = writeln!(out, "{:<26} {:<12} {}", s.id, risk, domain);
        } else {
            let _ = writeln!(out, "{:<26} {:<12} {}  {}", s.id, risk, domain, s.notes);
        }
    }
    Ok(CommandOutcome::ok(out))
}

fn read_hdr_for_display(m: &impl CliMonitor, values: &[u8]) -> Result<Option<bool>, CliError> {
    match m.model() {
        ModelId::Short(short) => Ok(short.hdr(values)),
        _ => m.read_hdr().map(Some).map_err(CliError::from_hid),
    }
}

fn display_status(model: ModelId, hdr: Option<bool>, values: &[u8]) -> String {
    let mut hdr = hdr.map_or("unknown".to_owned(), |h| h.to_string());
    if matches!(model, ModelId::Short(_)) {
        let uart = moncontrol_protocol::short_models::uart(values);
        let _ = write!(hdr, "\nUART version: {}", uart.map_or("unknown".to_owned(), |u| u.to_string()));
    }
    hdr
}

fn render_show(
    model: ModelId,
    hdr: Option<bool>,
    values: &[u8],
    status: &[u8],
    json_mode: bool,
) -> Result<CommandOutcome, CliError> {
    let snap = model.snapshot(values, status).map_err(CliError::from_codec)?;
    if json_mode {
        let mut json = json!({
            "model": model,
            "hdr_active": hdr,
            "snapshot": snap,
        });
        if matches!(model, ModelId::Short(_)) {
            json["uart_version"] = json!(moncontrol_protocol::short_models::uart(values));
        }
        return Ok(CommandOutcome::json_ok(&json));
    }
    let hdr = display_status(model, hdr, values);
    let mut out = format!(
        "model: {}\nHDR active: {hdr}\npicture mode: {}\n",
        model.info().name,
        snap.mode
    );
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
        let formatted = if !x.available && matches!(model, ModelId::Short(_)) {
            "unknown".to_owned()
        } else {
            format_setting_value(x.domain, x.value, x.ui_value)
        };
        let _ = writeln!(out, "  {:<26} {}{}", x.id, formatted, state);
    }
    Ok(CommandOutcome::ok(out))
}

fn cmd_show<B: CliBackend>(
    backend: &B,
    device: Option<&str>,
    json_mode: bool,
) -> Result<CommandOutcome, CliError> {
    let m = open_selected(backend, device)?;
    let (v, s) = m.read_stable().map_err(CliError::from_hid)?;
    let hdr = read_hdr_for_display(&m, &v)?;
    render_show(m.model(), hdr, &v, &s, json_mode)
}

fn unknown_setting_error(id: &str, model: ModelId) -> CliError {
    CliError::usage_kind(
        "unknown_setting",
        format!("unknown setting {id:?} for model {}", model.info().key),
    )
}

fn render_get(
    model: ModelId,
    hdr: Option<bool>,
    values: &[u8],
    status: &[u8],
    id: &str,
    json_mode: bool,
) -> Result<CommandOutcome, CliError> {
    let snap = model.snapshot(values, status).map_err(CliError::from_codec)?;
    let mode = snap.mode;
    let Some(view) = snap.settings.into_iter().find(|x| x.id == id) else {
        return Err(unknown_setting_error(id, model));
    };
    if json_mode {
        let mut json = json!({
            "model": model,
            "hdr_active": hdr,
            "mode": mode,
            "setting": view,
        });
        if matches!(model, ModelId::Short(_)) {
            json["uart_version"] = json!(moncontrol_protocol::short_models::uart(values));
        }
        return Ok(CommandOutcome::json_ok(&json));
    }
    let state = if !view.available {
        "  (unavailable)"
    } else if !view.writable {
        "  (read-only)"
    } else {
        ""
    };
    let formatted = if !view.available && matches!(model, ModelId::Short(_)) {
        "unknown".to_owned()
    } else {
        format_setting_value(view.domain, view.value, view.ui_value)
    };
    let hdr = display_status(model, hdr, values);
    let out = format!(
        "model: {}\nHDR active: {hdr}\npicture mode: {mode}\n  {:<26} {}{}\n",
        model.info().name,
        view.id,
        formatted,
        state,
    );
    Ok(CommandOutcome::ok(out))
}

fn cmd_get<B: CliBackend>(
    backend: &B,
    id: &str,
    device: Option<&str>,
    json_mode: bool,
) -> Result<CommandOutcome, CliError> {
    let m = open_selected(backend, device)?;
    let (v, s) = m.read_stable().map_err(CliError::from_hid)?;
    let hdr = read_hdr_for_display(&m, &v)?;
    render_get(m.model(), hdr, &v, &s, id, json_mode)
}

fn hex_upper(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        let _ = write!(s, "{b:02X}");
    }
    s
}

fn render_dump(
    model: ModelId,
    values: &[u8],
    status: &[u8],
    json_mode: bool,
) -> Result<CommandOutcome, CliError> {
    let values_hex = hex_upper(values);
    let status_hex = hex_upper(status);
    if json_mode {
        return Ok(CommandOutcome::json_ok(&json!({
            "model": model,
            "values": values_hex,
            "status": status_hex,
        })));
    }
    Ok(CommandOutcome::ok(format!(
        "values={values_hex}\nstatus={status_hex}\n"
    )))
}

fn cmd_dump<B: CliBackend>(
    backend: &B,
    device: Option<&str>,
    json_mode: bool,
) -> Result<CommandOutcome, CliError> {
    let m = open_selected(backend, device)?;
    let (v, s) = m.read_stable().map_err(CliError::from_hid)?;
    render_dump(m.model(), &v, &s, json_mode)
}

fn cmd_probe<B: CliBackend>(
    backend: &B,
    device: Option<&str>,
    pause: bool,
    json_mode: bool,
) -> Result<CommandOutcome, CliError> {
    let chosen = select_candidate(backend.probe_candidates().map_err(CliError::from_hid)?, device)?;
    run_probe(&chosen, pause, json_mode, |ids| {
        backend.probe(&chosen.path, ids, pause).map_err(CliError::from_hid)
    })
}

/// How the direct path plans a write: only a reviewed fingerprint confirms a send.
struct PlanRequest {
    confirmation: Confirmation,
    apply: bool,
}

fn confirmation(confirm: bool, reviewed: Option<ReviewedArg>, apply: bool) -> Result<PlanRequest, CliError> {
    let reviewed = reviewed.map(|r| Reviewed { fingerprint: r.fingerprint, from_mode: r.from_mode });
    let confirmation = Confirmation::for_request(confirm, reviewed, apply).map_err(CliError::refusal)?;
    Ok(PlanRequest { confirmation, apply })
}

fn cmd_set<B: CliBackend>(
    backend: &B,
    id: &str,
    value: i32,
    device: Option<&str>,
    request: PlanRequest,
    json_mode: bool,
) -> Result<CommandOutcome, CliError> {
    let m = open_selected(backend, device)?;
    let preview = request.confirmation == Confirmation::Preview;
    run_plan_tx(&m, request.apply, preview, json_mode, |model, v, s, ctx| {
        model.plan_set_with(v, s, ctx, id, value, request.confirmation)
    })
}

fn wrong_model_error(file_label: &Path, got: ModelId, expected: ModelId) -> CliError {
    CliError::usage_kind(
        "wrong_model",
        format!(
            "profile file \"{}\" is for {}, expected {}",
            file_label.display(),
            got.info().key,
            expected.info().key
        ),
    )
}

fn prepare_mode_profile(mode: &str, gi_file: &Path) -> Result<ModeProfile, CliError> {
    let raw = std::fs::read_to_string(gi_file).map_err(|e| CliError::io(gi_file, e))?;
    let text = raw.strip_prefix('\u{feff}').unwrap_or(&raw);
    let imported = import_gi_export(text).map_err(CliError::invalid_gi_export)?;
    let export_model = imported[0].profile.model;
    let mode_key = resolve_mode_key(export_model, mode)?;
    let label = gi_file.display();
    let Some(target) = imported.into_iter().find(|i| i.profile.mode == mode_key) else {
        return Err(CliError::usage_kind(
            "missing_mode",
            format!("{label} has no profile for mode {mode_key}"),
        ));
    };
    Ok(target.profile)
}

#[cfg(test)]
pub(crate) fn load_mode_profile(
    raw: &str,
    file_label: &Path,
    model: ModelId,
    mode_key: &str,
) -> Result<ModeProfile, CliError> {
    let text = raw.strip_prefix('\u{feff}').unwrap_or(raw);
    let imported = import_gi_export(text).map_err(CliError::invalid_gi_export)?;
    if let Some(first) = imported.first()
        && first.profile.model != model
    {
        return Err(wrong_model_error(file_label, first.profile.model, model));
    }
    let label = file_label.display();
    let Some(target) = imported.into_iter().find(|i| i.profile.mode == mode_key) else {
        return Err(CliError::usage_kind(
            "missing_mode",
            format!("{label} has no profile for mode {mode_key}"),
        ));
    };
    Ok(target.profile)
}

fn resolve_mode_key(model: ModelId, mode: &str) -> Result<&'static str, CliError> {
    model
        .resolve_mode_key(mode)
        .ok_or_else(|| {
            CliError::usage_kind(
                "unknown_mode",
                format!(
                    "unknown picture mode {mode:?}; known: {}",
                    model.picture_modes().iter().map(|key| {
                        let aliases: Vec<_> = model.mode_aliases().iter()
                            .filter(|(_, canonical)| canonical == key).map(|(alias, _)| *alias).collect();
                        if aliases.is_empty() { (*key).to_string() } else { format!("{key} (alias: {})", aliases.join(", ")) }
                    }).collect::<Vec<_>>().join(", ")
                ),
            )
        })
}

fn cmd_mode<B: CliBackend>(
    backend: &B,
    gi_file: &Path,
    profile: ModeProfile,
    device: Option<&str>,
    request: PlanRequest,
    json_mode: bool,
) -> Result<CommandOutcome, CliError> {
    let m = open_selected(backend, device)?;
    let model = m.model();
    if profile.model != model {
        return Err(wrong_model_error(gi_file, profile.model, model));
    }
    let preview = request.confirmation == Confirmation::Preview;
    run_plan_tx(&m, request.apply, preview, json_mode, |model, v, s, ctx| {
        model.plan_switch_mode_with(v, s, ctx, &profile, request.confirmation)
    })
}

/// Execute `read_stable -> read_hdr -> plan -> (optional apply + verify)` atomically inside
/// a single [`CliMonitor::transaction`] lock guard so concurrent direct CLI processes cannot
/// plan from the same stale snapshot.
fn run_plan_tx<M: CliMonitor>(
    m: &M,
    apply: bool,
    preview: bool,
    json_mode: bool,
    plan_fn: impl FnOnce(ModelId, &[u8], &[u8], Context) -> Result<Plan, Refusal>,
) -> Result<CommandOutcome, CliError> {
    m.transaction(|tx| {
        let model = tx.model();
        if matches!(model, ModelId::Short(_)) {
            return Ok(Err(CliError::refusal_for(model, Refusal::ReadOnlyModel { model })));
        }
        let (v, s) = tx.read_stable()?;
        let hdr_active = match tx.read_hdr() {
            Ok(h) => Some(h),
            Err(HidError::BadResponse { what: "HDR", .. }) => None,
            Err(e) => return Err(e),
        };
        let ctx = Context { hdr_active };
        let planned = plan_fn(model, &v, &s, ctx);
        Ok(finish_plan_on_tx(tx, planned, &v, apply, preview, json_mode))
    })
    .map_err(CliError::from_hid)?
}

fn finish_plan_on_tx(
    tx: &dyn CliMonitorTx,
    planned: Result<Plan, Refusal>,
    pre_values: &[u8],
    apply: bool,
    preview: bool,
    json_mode: bool,
) -> Result<CommandOutcome, CliError> {
    let model = tx.model();
    let p = match planned {
        Ok(p) => p,
        Err(Refusal::UnknownSetting { id }) => return Err(unknown_setting_error(&id, model)),
        Err(r) => return Err(CliError::refusal_for(model, r)),
    };
    let mut human_out = format_plan_human(&p);
    let fingerprint = model.plan_fingerprint(pre_values, &p);
    let from_mode = model.recognized_mode(pre_values);

    if p.wire_changes.is_empty() {
        if json_mode {
            return Ok(CommandOutcome::json_ok(&json!({
                "model": model,
                "result": "no_change",
                "plan": p,
                "change": p.change,
                "fingerprint": fingerprint,
                "from_mode": from_mode,
            })));
        }
        let _ = writeln!(human_out, "fingerprint: {fingerprint}");
        human_out.push_str("nothing to change\n");
        return Ok(CommandOutcome::ok(human_out));
    }

    if !apply {
        if json_mode {
            return Ok(CommandOutcome::json_ok(&json!({
                "model": model,
                "result": "dry_run",
                "plan": p,
                "change": p.change,
                "fingerprint": fingerprint,
                "from_mode": from_mode,
            })));
        }
        let _ = writeln!(human_out, "fingerprint: {fingerprint}");
        write_dry_run_next_step(&mut human_out, preview, fingerprint, from_mode);
        return Ok(CommandOutcome::ok(human_out));
    }

    let applied = match tx.apply(&p) {
        Ok(a) => a,
        Err(err @ HidError::PostWriteRead(_)) => {
            return Ok(render_verification_read_failed(
                model, p, &err, human_out, json_mode,
            ));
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

fn write_dry_run_next_step(
    out: &mut String,
    preview: bool,
    fingerprint: PlanFingerprint,
    from_mode: Option<&str>,
) {
    match (preview, from_mode) {
        (true, Some(mode)) => {
            let _ = writeln!(out, "dry run\n{}", rerun_command(fingerprint, mode));
        }
        _ => out.push_str("dry run; add --apply to send\n"),
    }
}

fn daemon_list(client: &mut IpcClient) -> Result<Vec<DeviceInfo>, CliError> {
    match client
        .request(Request::ListDevices)
        .map_err(CliError::from_ipc_client)?
    {
        Response::Devices { devices } => Ok(devices.into_iter().map(DeviceInfo::from).collect()),
        other => Err(CliError::from_daemon(DaemonError::BadResponse {
            message: format!("unexpected daemon response to list: {other:?}"),
        })),
    }
}

fn daemon_read(
    client: &mut IpcClient,
    device: Option<&str>,
) -> Result<moncontrol_daemon::DaemonDeviceRead, CliError> {
    match client
        .request(Request::ReadDevice {
            path: device.map(str::to_owned),
        })
        .map_err(CliError::from_ipc_client)?
    {
        Response::DeviceRead { read } => Ok(read),
        other => Err(CliError::from_daemon(DaemonError::BadResponse {
            message: format!("unexpected daemon response to read: {other:?}"),
        })),
    }
}

fn daemon_read_reports(
    client: &mut IpcClient,
    device: Option<&str>,
) -> Result<(ModelId, Vec<u8>, Vec<u8>), CliError> {
    match client
        .request(Request::ReadReports {
            path: device.map(str::to_owned),
        })
        .map_err(CliError::from_ipc_client)?
    {
        Response::Reports {
            model,
            values,
            status,
        } => Ok((model, values, status)),
        other => Err(CliError::from_daemon(DaemonError::BadResponse {
            message: format!("unexpected daemon response to dump: {other:?}"),
        })),
    }
}

fn daemon_probe(
    client: &mut IpcClient,
    device: Option<&str>,
    pause: bool,
    json_mode: bool,
) -> Result<CommandOutcome, CliError> {
    let unexpected = |other: Response| {
        CliError::from_daemon(DaemonError::BadResponse {
            message: format!("unexpected daemon response to probe: {other:?}"),
        })
    };
    let candidates = match client.request(Request::ProbeCandidates).map_err(CliError::from_ipc_client)? {
        Response::ProbeCandidates { candidates } => candidates.into_iter().map(Into::into).collect(),
        other => return Err(unexpected(other)),
    };
    let chosen = select_candidate(candidates, device)?;
    run_probe(&chosen, pause, json_mode, |ids| {
        let request = Request::Probe { path: chosen.path.clone(), ids: ids.to_vec(), pause };
        match client.request(request).map_err(CliError::from_ipc_client)? {
            Response::Probed { batch } => Ok(batch.into()),
            other => Err(unexpected(other)),
        }
    })
}

fn render_daemon_plan_outcome(outcome: DaemonPlanOutcome, preview: bool, json_mode: bool) -> CommandOutcome {
    let mut human_out = format_plan_human(&outcome.plan);
    let fingerprint = outcome
        .read
        .as_ref()
        .map(|read| outcome.model.plan_fingerprint(&read.values, &outcome.plan));
    let from_mode = outcome.read.as_ref().and_then(|read| outcome.model.recognized_mode(&read.values));
    let change = &outcome.plan.change;
    match outcome.result {
        PlanExecResult::NoChange => {
            if json_mode {
                CommandOutcome::json_ok(&json!({
                    "model": outcome.model,
                    "result": "no_change",
                    "plan": outcome.plan,
                    "change": change,
                    "fingerprint": fingerprint,
                    "from_mode": from_mode,
                }))
            } else {
                if let Some(fp) = fingerprint {
                    let _ = writeln!(human_out, "fingerprint: {fp}");
                }
                human_out.push_str("nothing to change\n");
                CommandOutcome::ok(human_out)
            }
        }
        PlanExecResult::DryRun => {
            if json_mode {
                CommandOutcome::json_ok(&json!({
                    "model": outcome.model,
                    "result": "dry_run",
                    "plan": outcome.plan,
                    "change": change,
                    "fingerprint": fingerprint,
                    "from_mode": from_mode,
                }))
            } else {
                if let Some(fp) = fingerprint {
                    let _ = writeln!(human_out, "fingerprint: {fp}");
                }
                match fingerprint {
                    Some(fp) => write_dry_run_next_step(&mut human_out, preview, fp, from_mode),
                    None => human_out.push_str("dry run; add --apply to send\n"),
                }
                CommandOutcome::ok(human_out)
            }
        }
        PlanExecResult::Verified => {
            if json_mode {
                CommandOutcome::json_ok(&json!({
                    "model": outcome.model,
                    "result": "verified",
                    "plan": outcome.plan,
                }))
            } else {
                human_out.push_str("applied and verified\n");
                CommandOutcome::ok(human_out)
            }
        }
        PlanExecResult::Mismatch => render_verification_mismatch(
            outcome.model,
            outcome.plan,
            outcome.mismatched,
            human_out,
            json_mode,
        ),
    }
}

fn handle_daemon_plan_response(
    client: &mut IpcClient,
    device: Option<&str>,
    gi_file: Option<&Path>,
    apply: bool,
    preview: bool,
    res: Result<Response, IpcClientError>,
    json_mode: bool,
) -> Result<CommandOutcome, CliError> {
    match res {
        Ok(Response::PlanOutcome { outcome }) => {
            Ok(render_daemon_plan_outcome(*outcome, preview, json_mode))
        }
        Ok(other) => Err(CliError::from_daemon(DaemonError::BadResponse {
            message: format!("unexpected daemon response to plan request: {other:?}"),
        })),
        Err(IpcClientError::Daemon(DaemonError::PostWriteRead {
            model,
            plan,
            message,
        })) => {
            let human_out = format_plan_human(&plan);
            Ok(render_verification_read_failed_message(
                model, *plan, message, human_out, json_mode,
            ))
        }
        Err(IpcClientError::Daemon(DaemonError::Refused(Refusal::UnknownSetting { id }))) => {
            if let Ok(devices) = daemon_list(client)
                && let Ok(dev) = select_device_info(devices, device)
            {
                return Err(unknown_setting_error(&id, dev.model));
            }
            Err(CliError::usage_kind(
                "unknown_setting",
                format!("unknown setting {id:?}"),
            ))
        }
        Err(IpcClientError::Daemon(DaemonError::Refused(Refusal::WrongModel {
            expected,
            got,
        }))) if gi_file.is_some() => {
            Err(wrong_model_error(gi_file.expect("checked"), got, expected))
        }
        Err(IpcClientError::Io(err)) if apply => Err(CliError::Simple {
            code: 1,
            kind: "daemon_error",
            message: format!(
                "IPC connection lost while applying write (monitor state is uncertain; run `moncontrol show` to check): {err}"
            ),
            show_usage: false,
        }),
        Err(err) => Err(CliError::from_ipc_client(err)),
    }
}

fn wire_reviewed(reviewed: Option<ReviewedArg>) -> Option<WireReviewed> {
    reviewed.map(|r| WireReviewed {
        fingerprint: r.fingerprint.to_string(),
        from_mode: r.from_mode.map(str::to_owned),
    })
}

fn execute_via_daemon(
    client: &mut IpcClient,
    prepared: PreparedCommand<'_>,
    json_mode: bool,
) -> Result<CommandOutcome, CliError> {
    match prepared {
        PreparedCommand::List => {
            let devices = daemon_list(client)?;
            render_list(&devices, json_mode)
        }
        PreparedCommand::Show { device } => {
            let read = daemon_read(client, device)?;
            render_show(read.model, read.hdr, &read.values, &read.status, json_mode)
        }
        PreparedCommand::Get { id, device } => {
            let read = daemon_read(client, device)?;
            render_get(
                read.model,
                read.hdr,
                &read.values,
                &read.status,
                id,
                json_mode,
            )
        }
        PreparedCommand::Dump { device } => {
            let (model, values, status) = daemon_read_reports(client, device)?;
            render_dump(model, &values, &status, json_mode)
        }
        PreparedCommand::Probe { device, fast } => daemon_probe(client, device, !fast, json_mode),
        PreparedCommand::Set {
            id,
            value,
            device,
            confirm,
            reviewed,
            apply,
        } => {
            let res = client.request(Request::PlanSet {
                path: device.map(str::to_owned),
                expected_serial: None,
                id: id.to_owned(),
                value,
                confirm,
                reviewed: wire_reviewed(reviewed),
                apply,
            });
            handle_daemon_plan_response(client, device, None, apply, confirm && reviewed.is_none(), res, json_mode)
        }
        PreparedCommand::Mode {
            gi_file,
            profile,
            device,
            confirm,
            reviewed,
            apply,
        } => {
            let res = client.request(Request::PlanSwitchMode {
                path: device.map(str::to_owned),
                expected_serial: None,
                profile,
                confirm,
                reviewed: wire_reviewed(reviewed),
                apply,
            });
            handle_daemon_plan_response(client, device, Some(gi_file), apply, confirm && reviewed.is_none(), res, json_mode)
        }
    }
}
