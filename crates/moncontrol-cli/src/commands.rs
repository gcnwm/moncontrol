//! Convert user intent into exactly one local request. Never retry a failed write.
use crate::args::{Command, has_json_flag, parse_args};
use crate::output::*;
use moncontrol_ipc::*;
use std::ffi::OsString;
use std::fmt::Write as _;
use std::io::Read;
use std::time::Duration;

pub fn hex_upper(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        let _ = write!(s, "{b:02X}");
    }
    s
}

fn request(cmd: Command<'_>) -> Result<Request, RemoteError> {
    Ok(match cmd {
        Command::Help => unreachable!(),
        Command::List => Request::ListDevices {},
        Command::Settings { model } => Request::Settings { model: model.map(str::to_owned) },
        Command::Show { device } | Command::Get { device, .. } => {
            Request::ReadDevice { path: device.map(str::to_owned) }
        }
        Command::Dump { device } => Request::ReadReports { path: device.map(str::to_owned) },
        Command::Probe { device, fast } => Request::ProbeReport { path: device.map(str::to_owned), pause: !fast },
        Command::Set { id, value, device, confirm, reviewed, apply } => Request::PlanSet {
            path: device.map(str::to_owned),
            expected_serial: None,
            id: id.into(),
            value,
            confirm,
            reviewed,
            apply,
        },
        Command::Mode { mode, gi_file: None, device, confirm, reviewed, apply } => Request::PlanSavedMode {
            path: device.map(str::to_owned),
            expected_serial: None,
            mode: mode.into(),
            confirm,
            reviewed,
            apply,
        },
        Command::Mode { mode, gi_file: Some(gi_file), device, confirm, reviewed, apply } => {
            let mut gi = String::new();
            std::fs::File::open(gi_file)
                .and_then(|f| f.take(MAX_REQUEST_BYTES as u64 + 1).read_to_string(&mut gi))
                .map_err(|e| {
                    RemoteError::runtime("io_error", format!("failed to read \"{}\": {e}", gi_file.display()))
                })?;
            Request::PlanSwitchMode {
                path: device.map(str::to_owned),
                expected_serial: None,
                mode: mode.into(),
                gi,
                confirm,
                reviewed,
                apply,
            }
        }
    })
}
pub fn execute_auto(args: &[OsString]) -> CommandOutcome {
    execute_with_endpoint(args, &default_endpoint())
}

pub fn execute_with_endpoint(args: &[OsString], endpoint: &IpcEndpoint) -> CommandOutcome {
    let parsed = match parse_args(args) {
        Ok(p) => p,
        Err(e) => return error(RemoteError::usage(e.kind, e.message), has_json_flag(args)),
    };
    let json = parsed.json;
    if matches!(parsed.command, Command::Help) {
        return render_help(json);
    }
    let get = if let Command::Get { id, .. } = parsed.command { Some(id) } else { None };
    let req = match request(parsed.command) {
        Ok(r) => r,
        Err(e) => return error(e, json),
    };
    let apply = matches!(
        req,
        Request::PlanSet { apply: true, .. }
            | Request::PlanSwitchMode { apply: true, .. }
            | Request::PlanSavedMode { apply: true, .. }
    );
    let preview = matches!(
        req,
        Request::PlanSet { confirm: true, reviewed: None, .. }
            | Request::PlanSwitchMode { confirm: true, reviewed: None, .. }
            | Request::PlanSavedMode { confirm: true, reviewed: None, .. }
    );
    let conn = if matches!(req, Request::ProbeReport { .. }) {
        IpcClient::connect_with_timeout(endpoint, Duration::from_secs(180))
    } else {
        IpcClient::connect(endpoint)
    };
    let mut client = match conn {
        Ok(c) => c,
        Err(IpcConnectError::NotRunning) => {
            return error(
                RemoteError::runtime(
                    "app_not_running",
                    "Open MonControl and try again. If it is already running, restart it.",
                ),
                json,
            );
        }
        Err(e) => return error(RemoteError::runtime("daemon_error", e.to_string()), json),
    };
    use std::io::IsTerminal;
    let progress = matches!(req, Request::ProbeReport { .. }) && std::io::stderr().is_terminal();
    if progress {
        eprint!("Reading monitor settings…");
    }
    let result = client.request(req);
    if progress {
        eprint!("\r\x1b[2K");
    }
    match result {
        Ok(response) => render(response, get, preview, json),
        Err(IpcClientError::Daemon(e)) => error(e, json),
        Err(IpcClientError::Io(e)) if apply => error(
            RemoteError::runtime(
                "daemon_error",
                format!(
                    "IPC connection lost while applying write (monitor state is uncertain; run `moncontrol show` to check): {e}"
                ),
            ),
            json,
        ),
        Err(e) => error(RemoteError::runtime("daemon_error", e.to_string()), json),
    }
}
