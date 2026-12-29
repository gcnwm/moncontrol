//! Command execution, local IPC routing, and device selection logic.

use crate::args::{Command, ReviewedArg, has_json_flag, parse_args};
use crate::output::{
    CliError, CommandOutcome, device_json, format_domain, format_plan_human, format_risk, format_setting_value,
    render_error, render_help, render_verification_mismatch, render_verification_read_failed_message, rerun_command,
};
use crate::probe::{run_probe, select_candidate};
use moncontrol_ipc::DaemonDeviceInfo as DeviceInfo;
use moncontrol_ipc::{
    DaemonError, DaemonPlanOutcome, IpcClient, IpcClientError, IpcConnectError, IpcEndpoint, PlanExecResult, Request,
    Response, WireReviewed, default_endpoint,
};
use moncontrol_protocol::model::ModelId;
use moncontrol_protocol::plan::{PlanFingerprint, Refusal};
use moncontrol_protocol::profiles::{ModeProfile, import_gi_export};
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
        Command::Set { id, value, device, confirm, reviewed, apply } => {
            Ok(PreparedCommand::Set { id, value, device, confirm, reviewed, apply })
        }
        Command::Mode { mode, gi_file, device, confirm, reviewed, apply } => {
            let profile = prepare_mode_profile(mode, gi_file)?;
            Ok(PreparedCommand::Mode { gi_file, profile, device, confirm, reviewed, apply })
        }
    }
}

pub fn execute_auto(args: &[OsString]) -> CommandOutcome {
    let endpoint = default_endpoint();
    execute_with_endpoint(args, &endpoint)
}

pub fn execute_with_endpoint(args: &[OsString], endpoint: &IpcEndpoint) -> CommandOutcome {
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
        Err(IpcConnectError::NotRunning) => render_error(
            CliError::Simple {
                code: 1,
                kind: "app_not_running",
                message: "Open MonControl and try again. If it is already running, restart it.".into(),
                show_usage: false,
            },
            json,
        ),
        Err(IpcConnectError::Io(err)) => render_error(CliError::from_ipc_connect(err), json),
    }
}

fn select_device_info(devices: Vec<DeviceInfo>, requested_path: Option<&str>) -> Result<DeviceInfo, CliError> {
    match requested_path {
        Some(path) => devices
            .into_iter()
            .find(|d| d.path == path)
            .ok_or_else(|| CliError::not_found(format!("no supported MSI monitor found at device path {path:?}"))),
        None => match devices.len() {
            0 => Err(CliError::not_found("no supported MSI monitor found")),
            1 => Ok(devices.into_iter().next().expect("single device")),
            _ => Err(CliError::MultipleDevices { devices }),
        },
    }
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
        let formatted = if !x.available && matches!(model, ModelId::Short(_)) {
            "unknown".to_owned()
        } else {
            format_setting_value(x.domain, x.value, x.ui_value)
        };
        let _ = writeln!(out, "  {:<26} {}{}", x.id, formatted, state);
    }
    Ok(CommandOutcome::ok(out))
}

fn unknown_setting_error(id: &str, model: ModelId) -> CliError {
    CliError::usage_kind("unknown_setting", format!("unknown setting {id:?} for model {}", model.info().key))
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

pub(crate) fn hex_upper(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        let _ = write!(s, "{b:02X}");
    }
    s
}

fn render_dump(model: ModelId, values: &[u8], status: &[u8], json_mode: bool) -> Result<CommandOutcome, CliError> {
    let values_hex = hex_upper(values);
    let status_hex = hex_upper(status);
    if json_mode {
        return Ok(CommandOutcome::json_ok(&json!({
            "model": model,
            "values": values_hex,
            "status": status_hex,
        })));
    }
    Ok(CommandOutcome::ok(format!("values={values_hex}\nstatus={status_hex}\n")))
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
        return Err(CliError::usage_kind("missing_mode", format!("{label} has no profile for mode {mode_key}")));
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
        return Err(CliError::usage_kind("missing_mode", format!("{label} has no profile for mode {mode_key}")));
    };
    Ok(target.profile)
}

fn resolve_mode_key(model: ModelId, mode: &str) -> Result<&'static str, CliError> {
    model.resolve_mode_key(mode).ok_or_else(|| {
        CliError::usage_kind(
            "unknown_mode",
            format!(
                "unknown picture mode {mode:?}; known: {}",
                model
                    .picture_modes()
                    .iter()
                    .map(|key| {
                        let aliases: Vec<_> = model
                            .mode_aliases()
                            .iter()
                            .filter(|(_, canonical)| canonical == key)
                            .map(|(alias, _)| *alias)
                            .collect();
                        if aliases.is_empty() {
                            (*key).to_string()
                        } else {
                            format!("{key} (alias: {})", aliases.join(", "))
                        }
                    })
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        )
    })
}

fn write_dry_run_next_step(out: &mut String, preview: bool, fingerprint: PlanFingerprint, from_mode: Option<&str>) {
    match (preview, from_mode) {
        (true, Some(mode)) => {
            let _ = writeln!(out, "dry run\n{}", rerun_command(fingerprint, mode));
        }
        _ => out.push_str("dry run; add --apply to send\n"),
    }
}

fn daemon_list(client: &mut IpcClient) -> Result<Vec<DeviceInfo>, CliError> {
    match client.request(Request::ListDevices).map_err(CliError::from_ipc_client)? {
        Response::Devices { devices } => Ok(devices),
        other => Err(CliError::from_daemon(DaemonError::BadResponse {
            message: format!("unexpected daemon response to list: {other:?}"),
        })),
    }
}

fn daemon_read(client: &mut IpcClient, device: Option<&str>) -> Result<moncontrol_ipc::DaemonDeviceRead, CliError> {
    match client.request(Request::ReadDevice { path: device.map(str::to_owned) }).map_err(CliError::from_ipc_client)? {
        Response::DeviceRead { read } => Ok(read),
        other => Err(CliError::from_daemon(DaemonError::BadResponse {
            message: format!("unexpected daemon response to read: {other:?}"),
        })),
    }
}

fn daemon_read_reports(client: &mut IpcClient, device: Option<&str>) -> Result<(ModelId, Vec<u8>, Vec<u8>), CliError> {
    match client.request(Request::ReadReports { path: device.map(str::to_owned) }).map_err(CliError::from_ipc_client)? {
        Response::Reports { model, values, status } => Ok((model, values, status)),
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
        Response::ProbeCandidates { candidates } => {
            candidates.into_iter().map(moncontrol_daemon::decode_candidate).collect()
        }
        other => return Err(unexpected(other)),
    };
    let chosen = select_candidate(candidates, device)?;
    run_probe(&chosen, pause, json_mode, |ids| {
        let request = Request::Probe { path: chosen.path.clone(), ids: ids.to_vec(), pause };
        match client.request(request).map_err(CliError::from_ipc_client)? {
            Response::Probed { batch } => Ok(moncontrol_daemon::decode_batch(batch)),
            other => Err(unexpected(other)),
        }
    })
}

fn render_daemon_plan_outcome(outcome: DaemonPlanOutcome, preview: bool, json_mode: bool) -> CommandOutcome {
    let mut human_out = format_plan_human(&outcome.plan);
    let fingerprint = outcome.read.as_ref().map(|read| outcome.model.plan_fingerprint(&read.values, &outcome.plan));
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
        PlanExecResult::Mismatch => {
            render_verification_mismatch(outcome.model, outcome.plan, outcome.mismatched, human_out, json_mode)
        }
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
        Ok(Response::PlanOutcome { outcome }) => Ok(render_daemon_plan_outcome(*outcome, preview, json_mode)),
        Ok(other) => Err(CliError::from_daemon(DaemonError::BadResponse {
            message: format!("unexpected daemon response to plan request: {other:?}"),
        })),
        Err(IpcClientError::Daemon(DaemonError::PostWriteRead { model, plan, message })) => {
            let human_out = format_plan_human(&plan);
            Ok(render_verification_read_failed_message(model, *plan, message, human_out, json_mode))
        }
        Err(IpcClientError::Daemon(DaemonError::Refused(Refusal::UnknownSetting { id }))) => {
            if let Ok(devices) = daemon_list(client)
                && let Ok(dev) = select_device_info(devices, device)
            {
                return Err(unknown_setting_error(&id, dev.model));
            }
            Err(CliError::usage_kind("unknown_setting", format!("unknown setting {id:?}")))
        }
        Err(IpcClientError::Daemon(DaemonError::Refused(Refusal::WrongModel { expected, got })))
            if gi_file.is_some() =>
        {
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
    reviewed.map(|r| WireReviewed { fingerprint: r.fingerprint.to_string(), from_mode: r.from_mode.map(str::to_owned) })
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
            render_get(read.model, read.hdr, &read.values, &read.status, id, json_mode)
        }
        PreparedCommand::Dump { device } => {
            let (model, values, status) = daemon_read_reports(client, device)?;
            render_dump(model, &values, &status, json_mode)
        }
        PreparedCommand::Probe { device, fast } => daemon_probe(client, device, !fast, json_mode),
        PreparedCommand::Set { id, value, device, confirm, reviewed, apply } => {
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
        PreparedCommand::Mode { gi_file, profile, device, confirm, reviewed, apply } => {
            let res = client.request(Request::PlanSwitchMode {
                path: device.map(str::to_owned),
                expected_serial: None,
                profile,
                confirm,
                reviewed: wire_reviewed(reviewed),
                apply,
            });
            handle_daemon_plan_response(
                client,
                device,
                Some(gi_file),
                apply,
                confirm && reviewed.is_none(),
                res,
                json_mode,
            )
        }
    }
}
