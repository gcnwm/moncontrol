//! Pure pre-I/O command-line argument parser.
//!
//! No HID, filesystem, or environment I/O happens here. Any usage, flag, or
//! model-selection error is detected before touching a device.

use moncontrol_protocol::model::{MODELS, ModelId, by_key};
use moncontrol_protocol::plan::PlanFingerprint;
use std::ffi::{OsStr, OsString};
use std::path::Path;

pub const HELP_TEXT: &str = "\
moncontrol — safe command-line control for supported MSI monitors

USAGE:
  moncontrol list [--json]
  moncontrol settings [--model <key>] [--json]
  moncontrol show [--device <path>] [--json]
  moncontrol get <id> [--device <path>] [--json]
  moncontrol dump [--device <path>] [--json]
  moncontrol probe [--device <path>] [--fast] [--json]
  moncontrol set <id> <value> [--device <path>] [--confirm | --confirm-plan <fingerprint> [--from-mode <mode>]] [--apply] [--json]
  moncontrol mode <mode> --gi <file> [--device <path>] [--confirm | --confirm-plan <fingerprint> --from-mode <mode>] [--apply] [--json]

OPTIONS:
  --device <path>   Select a specific monitor by HID path
  --model <key>     Model key for offline `settings` catalog
  --gi <file>       Gaming Intelligence profile export file for `mode`
  --confirm         Preview the confirmed plan (side effects or mode switch) in a dry run
  --confirm-plan <fingerprint>
                    Confirm exactly the reviewed plan; required to --apply a change with
                    side effects or a mode switch (the fingerprint is printed by the
                    refusal or dry run)
  --from-mode <mode>
                    Picture mode the reviewed plan started from (printed with the
                    fingerprint); required with --confirm-plan for `mode`
  --apply           Send the planned write over HID and verify read-back
  --fast            Skip the 100 ms pause before each read in `probe`
  --json            Emit strictly one JSON object on stdout (success or error)
  -h, --help        Show this help message

NOTES:
  Open MonControl before running device commands. Help and settings work offline.
  `probe` reads any MSI monitor, supported or not, and prints a report to paste into a
  GitHub issue. It changes nothing and leaves out serial numbers.
  Writes default to dry-run; --apply is required to send changes to the monitor.";

pub const USAGE_LINE: &str =
    "usage: moncontrol <list | settings | show | get | dump | probe | set | mode> [options] (try --help)";

/// A reviewed plan named on the command line: its fingerprint and the picture mode it started from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReviewedArg {
    pub fingerprint: PlanFingerprint,
    pub from_mode: Option<&'static str>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedCli<'a> {
    pub json: bool,
    pub command: Command<'a>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command<'a> {
    Help,
    List,
    Settings {
        model: ModelId,
    },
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
        mode: &'a str,
        gi_file: &'a Path,
        device: Option<&'a str>,
        confirm: bool,
        reviewed: Option<ReviewedArg>,
        apply: bool,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseError {
    pub kind: &'static str,
    pub message: String,
}

impl ParseError {
    fn usage(message: impl Into<String>) -> Self {
        Self { kind: "usage", message: message.into() }
    }
}

struct RawFlags<'a> {
    device: Option<&'a str>,
    model: Option<&'a str>,
    gi: Option<&'a Path>,
    confirm: bool,
    confirm_plan: Option<PlanFingerprint>,
    from_mode: Option<&'static str>,
    apply: bool,
    fast: bool,
}

/// True if `--json` appears anywhere in `args`, so even parse errors emit JSON.
pub fn has_json_flag(args: &[OsString]) -> bool {
    args.iter().any(|a| a.as_os_str() == OsStr::new("--json"))
}

fn reject_disallowed(
    cmd: &str,
    f: &RawFlags<'_>,
    allow_device: bool,
    allow_model: bool,
    allow_gi: bool,
    allow_write: bool,
) -> Result<(), ParseError> {
    if f.fast && cmd != "probe" {
        return Err(ParseError::usage(format!("--fast is not valid for {cmd}")));
    }
    if !allow_device && f.device.is_some() {
        return Err(ParseError::usage(format!("--device is not valid for {cmd}")));
    }
    if !allow_model && f.model.is_some() {
        return Err(ParseError::usage(format!("--model is not valid for {cmd}")));
    }
    if !allow_gi && f.gi.is_some() {
        return Err(ParseError::usage(format!("--gi is not valid for {cmd}")));
    }
    if !allow_write && f.confirm {
        return Err(ParseError::usage(format!("--confirm is not valid for {cmd}")));
    }
    if !allow_write && f.confirm_plan.is_some() {
        return Err(ParseError::usage(format!("--confirm-plan is not valid for {cmd}")));
    }
    if !allow_write && f.from_mode.is_some() {
        return Err(ParseError::usage(format!("--from-mode is not valid for {cmd}")));
    }
    if !allow_write && f.apply {
        return Err(ParseError::usage(format!("--apply is not valid for {cmd}")));
    }
    Ok(())
}

fn reviewed_arg(f: &RawFlags<'_>, need_mode: bool) -> Result<Option<ReviewedArg>, ParseError> {
    match f.confirm_plan {
        Some(fingerprint) => {
            if need_mode && f.from_mode.is_none() {
                return Err(ParseError::usage(
                    "--confirm-plan needs --from-mode <mode> (the picture mode the reviewed plan started from)",
                ));
            }
            Ok(Some(ReviewedArg { fingerprint, from_mode: f.from_mode }))
        }
        None if f.from_mode.is_some() => {
            Err(ParseError::usage("--from-mode is only valid together with --confirm-plan"))
        }
        None => Ok(None),
    }
}

fn expect_arity(cmd: &str, pos: &[&str], expected: usize, usage_hint: &str) -> Result<(), ParseError> {
    if pos.len() < expected {
        return Err(ParseError::usage(format!("{cmd}: missing required arguments (expected: {usage_hint})")));
    }
    if pos.len() > expected {
        return Err(ParseError::usage(format!("{cmd}: unexpected argument {:?}", pos[expected])));
    }
    Ok(())
}

/// Parse and strictly validate CLI arguments before any I/O.
pub fn parse_args(args: &[OsString]) -> Result<ParsedCli<'_>, ParseError> {
    let mut pos: Vec<&str> = Vec::new();
    let mut json = false;
    let mut help = false;
    let mut flags = RawFlags {
        device: None,
        model: None,
        gi: None,
        confirm: false,
        confirm_plan: None,
        from_mode: None,
        apply: false,
        fast: false,
    };

    let mut i = 0;
    while i < args.len() {
        let Some(a) = args[i].to_str() else {
            return Err(ParseError::usage("argument is not valid UTF-8"));
        };
        match a {
            "--json" => json = true,
            "--help" | "-h" => help = true,
            "--confirm" => flags.confirm = true,
            "--apply" => flags.apply = true,
            "--fast" => flags.fast = true,
            "--device" | "--model" | "--gi" | "--confirm-plan" | "--from-mode" => {
                let Some(raw) = args.get(i + 1).map(OsString::as_os_str) else {
                    return Err(ParseError::usage(format!("missing value for {a}")));
                };
                if raw.to_str().is_some_and(|s| s.starts_with("--")) {
                    return Err(ParseError::usage(format!("missing value for {a}")));
                }
                match a {
                    "--gi" => {
                        if flags.gi.is_some() {
                            return Err(ParseError::usage(format!("duplicate flag {a}")));
                        }
                        flags.gi = Some(Path::new(raw));
                    }
                    "--confirm-plan" => {
                        if flags.confirm_plan.is_some() {
                            return Err(ParseError::usage(format!("duplicate flag {a}")));
                        }
                        let fingerprint =
                            raw.to_str().and_then(|s| s.parse::<PlanFingerprint>().ok()).ok_or_else(|| {
                                ParseError::usage("--confirm-plan expects a 16 hex digit plan fingerprint")
                            })?;
                        flags.confirm_plan = Some(fingerprint);
                    }
                    "--from-mode" => {
                        if flags.from_mode.is_some() {
                            return Err(ParseError::usage(format!("duplicate flag {a}")));
                        }
                        let key = raw
                            .to_str()
                            .and_then(|k| MODELS.iter().find_map(|m| m.id.resolve_mode_key(k)))
                            .ok_or_else(|| ParseError::usage("--from-mode expects a known picture mode key"))?;
                        flags.from_mode = Some(key);
                    }
                    "--device" | "--model" => {
                        let Some(val) = raw.to_str() else {
                            return Err(ParseError::usage("argument is not valid UTF-8"));
                        };
                        let slot = if a == "--device" { &mut flags.device } else { &mut flags.model };
                        if slot.is_some() {
                            return Err(ParseError::usage(format!("duplicate flag {a}")));
                        }
                        *slot = Some(val);
                    }
                    _ => unreachable!(),
                }
                i += 1;
            }
            _ if a.starts_with("--") => {
                return Err(ParseError::usage(format!("unknown flag {a}")));
            }
            _ if a.starts_with('-') && a.parse::<i32>().is_err() => {
                return Err(ParseError::usage(format!("unknown flag {a}")));
            }
            _ => pos.push(a),
        }
        i += 1;
    }

    let known_cmd = pos
        .first()
        .is_some_and(|c| matches!(*c, "list" | "settings" | "show" | "get" | "dump" | "probe" | "set" | "mode"));
    if help && (pos.is_empty() || known_cmd) {
        return Ok(ParsedCli { json, command: Command::Help });
    }

    let Some(&cmd) = pos.first() else {
        return Err(ParseError::usage("missing command"));
    };

    let command = match cmd {
        "list" => {
            reject_disallowed("list", &flags, false, false, false, false)?;
            expect_arity("list", &pos, 1, "list [--json]")?;
            Command::List
        }
        "settings" => {
            reject_disallowed("settings", &flags, false, true, false, false)?;
            expect_arity("settings", &pos, 1, "settings [--model <key>] [--json]")?;
            let model = match flags.model {
                None => MODELS[0].id,
                Some(key) => {
                    by_key(key)
                        .ok_or_else(|| ParseError {
                            kind: "unknown_model",
                            message: format!(
                                "unknown model {key:?}; known: {}",
                                MODELS.iter().map(|m| m.key).collect::<Vec<_>>().join(", ")
                            ),
                        })?
                        .id
                }
            };
            Command::Settings { model }
        }
        "show" => {
            reject_disallowed("show", &flags, true, false, false, false)?;
            expect_arity("show", &pos, 1, "show [--device <path>] [--json]")?;
            Command::Show { device: flags.device }
        }
        "get" => {
            reject_disallowed("get", &flags, true, false, false, false)?;
            expect_arity("get", &pos, 2, "get <id> [--device <path>] [--json]")?;
            Command::Get { id: pos[1], device: flags.device }
        }
        "dump" => {
            reject_disallowed("dump", &flags, true, false, false, false)?;
            expect_arity("dump", &pos, 1, "dump [--device <path>] [--json]")?;
            Command::Dump { device: flags.device }
        }
        "probe" => {
            reject_disallowed("probe", &flags, true, false, false, false)?;
            expect_arity("probe", &pos, 1, "probe [--device <path>] [--fast] [--json]")?;
            Command::Probe { device: flags.device, fast: flags.fast }
        }
        "set" => {
            reject_disallowed("set", &flags, true, false, false, true)?;
            expect_arity(
                "set",
                &pos,
                3,
                "set <id> <value> [--device <path>] [--confirm | --confirm-plan <fingerprint> [--from-mode <mode>]] [--apply] [--json]",
            )?;
            let value = pos[2]
                .parse::<i32>()
                .map_err(|_| ParseError::usage(format!("invalid integer value {:?} for set", pos[2])))?;
            let reviewed = reviewed_arg(&flags, false)?;
            Command::Set {
                id: pos[1],
                value,
                device: flags.device,
                confirm: flags.confirm,
                reviewed,
                apply: flags.apply,
            }
        }
        "mode" => {
            reject_disallowed("mode", &flags, true, false, true, true)?;
            expect_arity(
                "mode",
                &pos,
                2,
                "mode <mode> --gi <file> [--device <path>] [--confirm | --confirm-plan <fingerprint> --from-mode <mode>] [--apply] [--json]",
            )?;
            let gi_file = flags.gi.ok_or_else(|| ParseError::usage("mode: missing required flag --gi <file>"))?;
            let reviewed = reviewed_arg(&flags, true)?;
            Command::Mode {
                mode: pos[1],
                gi_file,
                device: flags.device,
                confirm: flags.confirm,
                reviewed,
                apply: flags.apply,
            }
        }
        other => {
            return Err(ParseError::usage(format!("unknown command {other:?}")));
        }
    };

    Ok(ParsedCli { json, command })
}
