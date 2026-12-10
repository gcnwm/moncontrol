//! Output rendering (JSON contract and human-readable text) and error taxonomy.

use crate::args::{ParseError, HELP_TEXT, USAGE_LINE};
use moncontrol_daemon::{DaemonError, IpcClientError};
use moncontrol_hid::{DeviceInfo, HidError};
use moncontrol_protocol::error::CodecError;
use moncontrol_protocol::model::ModelId;
use moncontrol_protocol::plan::{Change, Effect, Plan, PlanFingerprint, Refusal};
use moncontrol_protocol::profiles::ImportError;
use serde_json::{json, Value};
use std::fmt::Write as _;
use std::path::Path;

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
        Self {
            code: 0,
            stdout: format!("{value}\n"),
            stderr: String::new(),
        }
    }
}

#[derive(Debug)]
pub enum CliError {
    Simple {
        code: u8,
        kind: &'static str,
        message: String,
        show_usage: bool,
    },
    MultipleDevices {
        devices: Vec<DeviceInfo>,
    },
    Refusal(Refusal),
}

impl CliError {
    pub fn from_parse(err: ParseError) -> Self {
        Self::Simple {
            code: 2,
            kind: err.kind,
            message: err.message,
            show_usage: err.kind == "usage",
        }
    }

    pub fn from_hid(err: HidError) -> Self {
        let (code, kind) = match err {
            HidError::NotFound => (1, "not_found"),
            HidError::Busy => (1, "busy"),
            HidError::Timeout { .. } => (1, "timeout"),
            HidError::BadResponse { .. } => (1, "bad_response"),
            HidError::ModelMismatch => (1, "model_mismatch"),
            HidError::Unsupported => (1, "unsupported"),
            HidError::UnknownModel { .. } => (1, "unknown_model"),
            HidError::Hid(_) => (1, "hid_error"),
            HidError::PostWriteRead(_) => (4, "verification_read_failed"),
            HidError::InvalidReminderReply(_) => (1, "invalid_reminder_reply"),
        };
        Self::Simple {
            code,
            kind,
            message: err.to_string(),
            show_usage: false,
        }
    }

    pub fn from_daemon(err: DaemonError) -> Self {
        match err {
            DaemonError::MultipleDevices { devices } => Self::MultipleDevices {
                devices: devices.into_iter().map(DeviceInfo::from).collect(),
            },
            DaemonError::Refused(refusal) => Self::Refusal(refusal),
            DaemonError::VersionMismatch { .. } => Self::Simple {
                code: 1,
                kind: "daemon_version_mismatch",
                message: err.to_string(),
                show_usage: false,
            },
            DaemonError::NotFound { message } => Self::Simple {
                code: 1,
                kind: "not_found",
                message,
                show_usage: false,
            },
            DaemonError::Busy { message } => Self::Simple {
                code: 1,
                kind: "busy",
                message,
                show_usage: false,
            },
            DaemonError::Timeout { message } => Self::Simple {
                code: 1,
                kind: "timeout",
                message,
                show_usage: false,
            },
            DaemonError::BadResponse { message } => Self::Simple {
                code: 1,
                kind: "bad_response",
                message,
                show_usage: false,
            },
            DaemonError::Unsupported { message } => Self::Simple {
                code: 1,
                kind: "unsupported",
                message,
                show_usage: false,
            },
            DaemonError::ModelMismatch { message } => Self::Simple {
                code: 1,
                kind: "model_mismatch",
                message,
                show_usage: false,
            },
            DaemonError::Hid { message } => Self::Simple {
                code: 1,
                kind: "hid_error",
                message,
                show_usage: false,
            },
            DaemonError::Codec { message } => Self::Simple {
                code: 1,
                kind: "codec_error",
                message,
                show_usage: false,
            },
            DaemonError::PostWriteRead { message, .. } => Self::Simple {
                code: 4,
                kind: "verification_read_failed",
                message,
                show_usage: false,
            },
            DaemonError::StaleReminder { message } => Self::Simple {
                code: 1,
                kind: "stale_reminder",
                message,
                show_usage: false,
            },
            DaemonError::InvalidReply { message } => Self::Simple {
                code: 1,
                kind: "invalid_reminder_reply",
                message,
                show_usage: false,
            },
            DaemonError::InvalidRequest { message } => Self::Simple {
                code: 1,
                kind: "daemon_error",
                message,
                show_usage: false,
            },
        }
    }

    pub fn from_ipc_client(err: IpcClientError) -> Self {
        match err {
            IpcClientError::Daemon(d) => Self::from_daemon(d),
            IpcClientError::Io(e) => Self::Simple {
                code: 1,
                kind: "daemon_error",
                message: format!("IPC error communicating with MonControl daemon: {e}"),
                show_usage: false,
            },
            IpcClientError::Protocol(msg) => Self::Simple {
                code: 1,
                kind: "daemon_error",
                message: format!("IPC protocol error from MonControl daemon: {msg}"),
                show_usage: false,
            },
        }
    }

    pub fn from_ipc_connect(err: std::io::Error) -> Self {
        Self::Simple {
            code: 1,
            kind: "daemon_error",
            message: format!("failed to connect to MonControl daemon: {err}"),
            show_usage: false,
        }
    }

    pub fn from_codec(err: CodecError) -> Self {
        Self::Simple {
            code: 1,
            kind: "codec_error",
            message: err.to_string(),
            show_usage: false,
        }
    }

    pub fn not_found(message: impl Into<String>) -> Self {
        Self::Simple {
            code: 1,
            kind: "not_found",
            message: message.into(),
            show_usage: false,
        }
    }

    pub fn io(path: &Path, err: std::io::Error) -> Self {
        Self::Simple {
            code: 1,
            kind: "io_error",
            message: format!("failed to read \"{}\": {err}", path.display()),
            show_usage: false,
        }
    }

    pub fn invalid_gi_export(err: ImportError) -> Self {
        Self::Simple {
            code: 1,
            kind: "invalid_gi_export",
            message: err.to_string(),
            show_usage: false,
        }
    }

    pub fn usage_kind(kind: &'static str, message: impl Into<String>) -> Self {
        Self::Simple {
            code: 2,
            kind,
            message: message.into(),
            show_usage: false,
        }
    }
}

pub fn device_json(d: &DeviceInfo) -> Value {
    let info = d.model.info();
    json!({
        "path": d.path,
        "model": d.model,
        "model_key": info.key,
        "model_name": info.name,
        "product": d.product,
        "serial": d.serial,
    })
}

pub fn format_plan_human(p: &Plan) -> String {
    let mut out = format!("plan: {} = {}\n", p.id, p.value);
    for e in &p.effects {
        let _ = writeln!(out, "  side effect: {} {} -> {}", e.id, e.from, e.to);
    }
    for c in &p.wire_changes {
        let _ = writeln!(out, "  byte {:>3}: {:02X} -> {:02X}", c.offset, c.from, c.to);
    }
    out
}

fn write_effects(out: &mut String, effects: &[Effect]) {
    for e in effects {
        let _ = writeln!(out, "  {}: {} -> {}", e.id, e.from, e.to);
    }
}

fn write_change(out: &mut String, change: &Change) {
    match change {
        Change::Setting { id, from, to } => {
            let _ = writeln!(out, "  {id}: {from} -> {to}");
        }
        Change::Mode { from, to } => {
            let _ = writeln!(out, "  mode: {from} -> {to}");
        }
    }
}

/// The command that sends exactly the plan a user reviewed.
pub fn rerun_command(fingerprint: PlanFingerprint, from_mode: &str) -> String {
    format!("re-run with --confirm-plan {fingerprint} --from-mode {from_mode} --apply")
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
                "set <id> <value> [--device <path>] [--confirm | --confirm-plan <fingerprint> [--from-mode <mode>]] [--apply] [--json]",
                "mode <mode> --gi <file> [--device <path>] [--confirm | --confirm-plan <fingerprint> --from-mode <mode>] [--apply] [--json]",
            ],
        }))
    } else {
        CommandOutcome::ok(format!("{HELP_TEXT}\n"))
    }
}

pub fn render_error(err: CliError, json_mode: bool) -> CommandOutcome {
    match err {
        CliError::Simple { code, kind, message, show_usage } => {
            if json_mode {
                CommandOutcome {
                    code,
                    stdout: format!("{}\n", json!({ "error": { "kind": kind, "message": message } })),
                    stderr: String::new(),
                }
            } else {
                let mut stderr = format!("error: {message}\n");
                if show_usage {
                    let _ = writeln!(stderr, "{USAGE_LINE}");
                }
                CommandOutcome { code, stdout: String::new(), stderr }
            }
        }
        CliError::MultipleDevices { devices } => {
            let msg = format!(
                "multiple supported MSI monitors connected ({}); pass --device <path> to select one",
                devices.len()
            );
            if json_mode {
                let list: Vec<Value> = devices.iter().map(device_json).collect();
                CommandOutcome {
                    code: 2,
                    stdout: format!("{}\n", json!({ "error": { "kind": "multiple_devices", "message": msg, "devices": list } })),
                    stderr: String::new(),
                }
            } else {
                let mut stderr = format!("error: {msg}:\n");
                for d in &devices {
                    let _ = writeln!(
                        stderr,
                        "  {}  {}  {}  serial={}",
                        d.path,
                        d.model.info().name,
                        d.product.as_deref().unwrap_or("?"),
                        d.serial.as_deref().unwrap_or("?"),
                    );
                }
                CommandOutcome { code: 2, stdout: String::new(), stderr }
            }
        }
        CliError::Refusal(refusal) => {
            if json_mode {
                let error_obj = match &refusal {
                    Refusal::NeedsConfirmation { effects, change, from_mode, fingerprint, .. } => json!({
                        "kind": "refusal",
                        "message": refusal.to_string(),
                        "refusal": refusal,
                        "effects": effects,
                        "change": change,
                        "from_mode": from_mode,
                        "fingerprint": fingerprint,
                    }),
                    Refusal::PlanChanged { effects, change, from_mode, fingerprint, .. } => json!({
                        "kind": "refusal",
                        "message": refusal.to_string(),
                        "refusal": refusal,
                        "effects": effects,
                        "change": change,
                        "from_mode": from_mode,
                        "fingerprint": fingerprint,
                    }),
                    _ => json!({
                        "kind": "refusal",
                        "message": refusal.to_string(),
                        "refusal": refusal,
                    }),
                };
                CommandOutcome {
                    code: 3,
                    stdout: format!("{}\n", json!({ "error": error_obj })),
                    stderr: String::new(),
                }
            } else {
                let stderr = match refusal {
                    Refusal::NeedsConfirmation {
                        id,
                        effects,
                        change,
                        from_mode: Some(mode),
                        fingerprint: Some(fp),
                    } => {
                        let mut s = format!("{id} needs confirmation:\n");
                        if let Some(change) = &change {
                            write_change(&mut s, change);
                        }
                        write_effects(&mut s, &effects);
                        let _ = writeln!(s, "{}", rerun_command(fp, mode));
                        s
                    }
                    Refusal::PlanChanged { effects, change, from_mode, fingerprint, .. } => {
                        let mut s = String::from(
                            "the monitor changed since the plan was reviewed; nothing was sent. New plan:\n",
                        );
                        write_change(&mut s, &change);
                        write_effects(&mut s, &effects);
                        let _ = writeln!(s, "{}", rerun_command(fingerprint, from_mode));
                        s
                    }
                    other => format!("refused: {other}\n"),
                };
                CommandOutcome { code: 3, stdout: String::new(), stderr }
            }
        }
    }
}

fn render_unverified(
    model: ModelId,
    plan: Plan,
    mismatched: Vec<usize>,
    kind: &'static str,
    msg: String,
    human_plan: String,
    json_mode: bool,
) -> CommandOutcome {
    if json_mode {
        CommandOutcome {
            code: 4,
            stdout: format!(
                "{}\n",
                json!({
                    "model": model,
                    "result": "unverified",
                    "plan": plan,
                    "mismatched": mismatched,
                    "error": { "kind": kind, "message": msg },
                })
            ),
            stderr: String::new(),
        }
    } else {
        CommandOutcome {
            code: 4,
            stdout: human_plan,
            stderr: format!("{msg}\n"),
        }
    }
}

pub fn render_verification_mismatch(
    model: ModelId,
    plan: Plan,
    mismatched: Vec<usize>,
    human_plan: String,
    json_mode: bool,
) -> CommandOutcome {
    let msg = format!("device state differs from plan at payload offsets {mismatched:?}");
    render_unverified(model, plan, mismatched, "verification_mismatch", msg, human_plan, json_mode)
}

pub fn render_verification_read_failed(
    model: ModelId,
    plan: Plan,
    err: &HidError,
    human_plan: String,
    json_mode: bool,
) -> CommandOutcome {
    render_verification_read_failed_message(model, plan, err.to_string(), human_plan, json_mode)
}

pub fn render_verification_read_failed_message(
    model: ModelId,
    plan: Plan,
    msg: String,
    human_plan: String,
    json_mode: bool,
) -> CommandOutcome {
    render_unverified(
        model,
        plan,
        Vec::new(),
        "verification_read_failed",
        msg,
        human_plan,
        json_mode,
    )
}
