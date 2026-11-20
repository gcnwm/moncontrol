//! Output rendering (JSON contract and human-readable text) and error taxonomy.

use crate::args::{ParseError, HELP_TEXT, USAGE_LINE};
use moncontrol_hid::{DeviceInfo, HidError};
use moncontrol_protocol::error::CodecError;
use moncontrol_protocol::model::ModelId;
use moncontrol_protocol::plan::{Plan, Refusal};
use moncontrol_protocol::profiles::ImportError;
use serde_json::{json, Value};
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
        let kind = match err {
            HidError::NotFound => "not_found",
            HidError::Busy => "busy",
            HidError::Timeout { .. } => "timeout",
            HidError::BadResponse { .. } => "bad_response",
            HidError::ModelMismatch => "model_mismatch",
            HidError::Unsupported => "unsupported",
            HidError::Hid(_) => "hid_error",
        };
        Self::Simple {
            code: 1,
            kind,
            message: err.to_string(),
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

    pub fn io(path: &str, err: std::io::Error) -> Self {
        Self::Simple {
            code: 1,
            kind: "io_error",
            message: format!("failed to read {path:?}: {err}"),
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
                "set <id> <value> [--device <path>] [--confirm] [--apply] [--json]",
                "mode <mode> --gi <file> [--device <path>] [--confirm] [--apply] [--json]",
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
                    Refusal::NeedsConfirmation { effects, .. } => json!({
                        "kind": "refusal",
                        "message": refusal.to_string(),
                        "refusal": refusal,
                        "effects": effects,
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
                    Refusal::NeedsConfirmation { id, effects } => {
                        let mut s = format!("{id} changes other settings; re-run with --confirm:\n");
                        for e in effects {
                            let _ = writeln!(s, "  {}: {} -> {}", e.id, e.from, e.to);
                        }
                        s
                    }
                    other => format!("refused: {other}\n"),
                };
                CommandOutcome { code: 3, stdout: String::new(), stderr }
            }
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
                    "error": { "kind": "verification_mismatch", "message": msg },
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
