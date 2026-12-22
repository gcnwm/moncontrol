//! Output rendering (JSON contract and human-readable text) and error taxonomy.

use crate::args::{ParseError, HELP_TEXT, USAGE_LINE};
use moncontrol_daemon::{DaemonError, IpcClientError};
use moncontrol_hid::{DeviceInfo, HidError};
use moncontrol_protocol::catalog::{Domain, Risk, SettingInfo};
use moncontrol_protocol::error::CodecError;
use moncontrol_protocol::model::{ModelId, MODELS};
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
    Refusal {
        refusal: Refusal,
        model: Option<ModelId>,
    },
}

impl CliError {
    pub fn refusal(refusal: Refusal) -> Self {
        Self::Refusal { refusal, model: None }
    }

    pub fn refusal_for(model: ModelId, refusal: Refusal) -> Self {
        Self::Refusal {
            refusal,
            model: Some(model),
        }
    }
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
            DaemonError::Refused(refusal) => Self::refusal(refusal),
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

pub fn format_risk(risk: Risk) -> &'static str {
    match risk {
        Risk::Safe => "safe",
        Risk::SideEffects => "side effects",
        Risk::Blocked => "blocked",
    }
}

pub fn format_domain(domain: Domain, ui_offset: i32) -> String {
    let offset_note = || match ui_offset.cmp(&0) {
        std::cmp::Ordering::Greater => Some(format!("set = UI - {ui_offset}")),
        std::cmp::Ordering::Less => Some(format!("set = UI + {}", -ui_offset)),
        std::cmp::Ordering::Equal => None,
    };
    match domain {
        Domain::Numeric => "number".to_owned(),
        Domain::Bool => "on/off (0=Off, 1=On)".to_owned(),
        Domain::Range { min, max } => {
            if let Some(note) = offset_note() {
                format!("{min}..{max} (UI {}..{}, {note})", min + ui_offset, max + ui_offset)
            } else {
                format!("{min}..{max}")
            }
        }
        Domain::Enum { options } => {
            let opts = options
                .iter()
                .map(|(v, label)| format!("{v}={label}"))
                .collect::<Vec<_>>()
                .join(", ");
            if let Some(note) = offset_note() {
                format!("{opts} ({note})")
            } else {
                opts
            }
        }
        Domain::Position { max } => format!("0..{max} (position)"),
        Domain::Color => "0..255 (color)".to_owned(),
    }
}

pub fn format_setting_value(domain: Domain, value: i32, ui_value: i32) -> String {
    let has_offset = ui_value != value;
    match domain {
        Domain::Bool => match value {
            0 => "Off (0)".to_owned(),
            1 => "On (1)".to_owned(),
            _ if has_offset => format!("{ui_value} (set: {value})"),
            _ => value.to_string(),
        },
        Domain::Enum { options } => {
            if let Some((_, label)) = options.iter().find(|(v, _)| *v == value) {
                if has_offset {
                    format!("{label} (set: {value})")
                } else {
                    format!("{label} ({value})")
                }
            } else if has_offset {
                format!("{ui_value} (set: {value})")
            } else {
                value.to_string()
            }
        }
        Domain::Numeric | Domain::Range { .. } | Domain::Position { .. } | Domain::Color => {
            if has_offset {
                format!("{ui_value} (set: {value})")
            } else {
                value.to_string()
            }
        }
    }
}

fn find_setting_info(model: Option<ModelId>, id: &str) -> Option<&'static SettingInfo> {
    if let Some(m) = model {
        m.catalog().iter().find(|s| s.id == id)
    } else {
        MODELS.iter().find_map(|m| m.id.catalog().iter().find(|s| s.id == id))
    }
}

fn setting_display_name(model: Option<ModelId>, id: &str) -> &str {
    find_setting_info(model, id).map_or(id, |info| info.label)
}

fn format_catalog_value(model: Option<ModelId>, id: &str, value: i32) -> String {
    match find_setting_info(model, id) {
        Some(info) => format_setting_value(info.domain, value, value + info.ui_offset),
        None => value.to_string(),
    }
}

pub fn format_plan_human(p: &Plan) -> String {
    let model = Some(p.model);
    let mut out = match &p.change {
        Change::Setting { id, from, to } => format!(
            "plan: {}: {} -> {}\n",
            setting_display_name(model, id),
            format_catalog_value(model, id, *from),
            format_catalog_value(model, id, *to),
        ),
        Change::Mode { from, to } => format!("plan: Picture Mode: {from} -> {to}\n"),
    };
    for e in &p.effects {
        let _ = writeln!(
            out,
            "  side effect: {}: {} -> {}",
            setting_display_name(model, e.id),
            format_catalog_value(model, e.id, e.from),
            format_catalog_value(model, e.id, e.to),
        );
    }
    if !p.wire_changes.is_empty() {
        let n = p.wire_changes.len();
        let noun = if n == 1 { "byte" } else { "bytes" };
        let _ = writeln!(out, "  changes: {n} wire {noun}");
    }
    out
}

fn write_effects(out: &mut String, model: Option<ModelId>, effects: &[Effect]) {
    for e in effects {
        let _ = writeln!(
            out,
            "  {}: {} -> {}",
            setting_display_name(model, e.id),
            format_catalog_value(model, e.id, e.from),
            format_catalog_value(model, e.id, e.to),
        );
    }
}

fn write_change(out: &mut String, model: Option<ModelId>, change: &Change) {
    match change {
        Change::Setting { id, from, to } => {
            let _ = writeln!(
                out,
                "  {}: {} -> {}",
                setting_display_name(model, id),
                format_catalog_value(model, id, *from),
                format_catalog_value(model, id, *to),
            );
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
        CliError::Refusal { refusal, model } => {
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
                        let mut s = format!("{} needs confirmation:\n", setting_display_name(model, id));
                        if let Some(change) = &change {
                            write_change(&mut s, model, change);
                        }
                        write_effects(&mut s, model, &effects);
                        let _ = writeln!(s, "{}", rerun_command(fp, mode));
                        s
                    }
                    Refusal::PlanChanged { effects, change, from_mode, fingerprint, .. } => {
                        let mut s = String::from(
                            "the monitor changed since the plan was reviewed; nothing was sent. New plan:\n",
                        );
                        write_change(&mut s, model, &change);
                        write_effects(&mut s, model, &effects);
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
