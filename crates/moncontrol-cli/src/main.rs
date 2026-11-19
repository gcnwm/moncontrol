//! `moncontrol` — safe command-line control for supported MSI monitors.
//!
//!   moncontrol list                          list connected supported monitors
//!   moncontrol show [--json]                 read every catalogued setting (read-only)
//!   moncontrol settings [--model <key>]      print a model's setting catalog
//!   moncontrol set <id> <value> [--confirm] [--apply]
//!                                            plan a change; only sends with --apply
//!   moncontrol mode <mode> --gi <file> [--confirm] [--apply]
//!                                            switch picture mode using a GI profile export
//!   moncontrol dump                          print raw values/status reports as hex (read-only)

use moncontrol_hid::Monitor;
use moncontrol_protocol::model::{by_key, MODELS};
use moncontrol_protocol::plan::{Context, Plan, Refusal};
use moncontrol_protocol::profiles::import_gi_export;
use std::process::ExitCode;

fn usage() -> ExitCode {
    eprintln!(
        "usage: moncontrol <list | show [--json] | settings [--model <key>] | set <id> <value> [--confirm] [--apply]\n\
         \x20                 | mode <mode> --gi <file> [--confirm] [--apply] | dump>"
    );
    ExitCode::from(2)
}

/// Value following `--name`, if given.
fn option<'a>(args: &'a [String], name: &str) -> Option<&'a str> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).map(String::as_str)
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let flag = |f: &str| args.iter().any(|a| a == f);
    let valued = ["--model", "--gi"];
    let mut pos: Vec<&str> = Vec::new();
    let mut skip = false;
    for a in &args {
        if std::mem::take(&mut skip) {
            continue;
        }
        if valued.contains(&a.as_str()) {
            skip = true;
        } else if !a.starts_with("--") {
            pos.push(a);
        }
    }
    let r = match pos.first().copied() {
        Some("list") => cmd_list(),
        Some("show") => cmd_show(flag("--json")),
        Some("settings") => cmd_settings(option(&args, "--model")),
        Some("dump") => cmd_dump(),
        Some("set") if pos.len() == 3 => match pos[2].parse::<i32>() {
            Ok(v) => cmd_set(pos[1], v, flag("--confirm"), flag("--apply")),
            Err(_) => return usage(),
        },
        Some("mode") if pos.len() == 2 => match option(&args, "--gi") {
            Some(file) => cmd_mode(pos[1], file, flag("--confirm"), flag("--apply")),
            None => return usage(),
        },
        _ => return usage(),
    };
    match r {
        Ok(code) => code,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

type R = Result<ExitCode, Box<dyn std::error::Error>>;

fn cmd_list() -> R {
    for d in moncontrol_hid::list()? {
        println!(
            "{}  {}  {}  serial={}",
            d.path,
            d.model.info().name,
            d.product.as_deref().unwrap_or("?"),
            d.serial.as_deref().unwrap_or("?")
        );
    }
    Ok(ExitCode::SUCCESS)
}

fn cmd_settings(model: Option<&str>) -> R {
    let info = match model {
        None => &MODELS[0],
        Some(key) => match by_key(key) {
            Some(info) => info,
            None => {
                eprintln!("unknown model {key:?}; known: {}", MODELS.iter().map(|m| m.key).collect::<Vec<_>>().join(", "));
                return Ok(ExitCode::from(2));
            }
        },
    };
    println!("model: {}", info.name);
    for s in info.id.catalog() {
        println!("{:<26} {:<11} {:?}  {}", s.id, format!("{:?}", s.risk), s.domain, s.notes);
    }
    Ok(ExitCode::SUCCESS)
}

fn cmd_show(json: bool) -> R {
    let m = Monitor::open(None)?;
    let (v, s) = m.read_stable()?;
    let hdr = m.read_hdr()?;
    let snap = m.model.snapshot(&v, &s)?;
    if json {
        println!("{}", serde_json::json!({ "model": m.model, "hdr_active": hdr, "snapshot": snap }));
    } else {
        println!("model: {}", m.model.info().name);
        println!("HDR active: {hdr}");
        println!("picture mode: {}", snap.mode);
        let mut group = "";
        for x in &snap.settings {
            if x.group != group {
                group = x.group;
                println!("\n[{group}]");
            }
            let state = if !x.available { "  (unavailable)" } else if !x.writable { "  (read-only)" } else { "" };
            println!("  {:<26} {:>5}{}", x.id, x.ui_value, state);
        }
    }
    Ok(ExitCode::SUCCESS)
}

fn cmd_dump() -> R {
    let m = Monitor::open(None)?;
    let (v, s) = m.read_stable()?;
    let hex = |p: &[u8]| p.iter().map(|b| format!("{b:02X}")).collect::<String>();
    println!("values={}\nstatus={}", hex(&v), hex(&s));
    Ok(ExitCode::SUCCESS)
}

fn cmd_set(id: &str, value: i32, confirm: bool, apply: bool) -> R {
    let m = Monitor::open(None)?;
    let (v, s) = m.read_stable()?;
    let ctx = Context { hdr_active: Some(m.read_hdr()?) };
    let planned = m.model.plan_set(&v, &s, ctx, id, value, confirm);
    run_plan(&m, planned, apply)
}

fn cmd_mode(mode: &str, file: &str, confirm: bool, apply: bool) -> R {
    let m = Monitor::open(None)?;
    let key = mode.to_ascii_lowercase();
    let Some(&mode_key) = m.model.picture_modes().iter().find(|k| **k == key) else {
        eprintln!("unknown picture mode {mode:?}; known: {}", m.model.picture_modes().join(", "));
        return Ok(ExitCode::from(2));
    };
    let imported = import_gi_export(&std::fs::read_to_string(file)?)?;
    if imported.first().is_some_and(|i| i.profile.model != m.model) {
        eprintln!("profile file is for another model");
        return Ok(ExitCode::from(2));
    }
    let Some(target) = imported.iter().find(|i| i.profile.mode == mode_key) else {
        eprintln!("{file} has no profile for mode {mode_key}");
        return Ok(ExitCode::from(2));
    };
    let (v, s) = m.read_stable()?;
    let ctx = Context { hdr_active: Some(m.read_hdr()?) };
    let planned = m.model.plan_switch_mode(&v, &s, ctx, &target.profile, confirm);
    run_plan(&m, planned, apply)
}

/// Shared output/exit codes: 0 ok, 3 refused or needs confirmation, 4 did not verify.
fn run_plan(m: &Monitor, planned: Result<Plan, Refusal>, apply: bool) -> R {
    let p = match planned {
        Ok(p) => p,
        Err(Refusal::NeedsConfirmation { id, effects }) => {
            eprintln!("{id} changes other settings; re-run with --confirm:");
            for e in effects {
                eprintln!("  {}: {} -> {}", e.id, e.from, e.to);
            }
            return Ok(ExitCode::from(3));
        }
        Err(e) => {
            eprintln!("refused: {e}");
            return Ok(ExitCode::from(3));
        }
    };
    println!("plan: {} = {}", p.id, p.value);
    for e in &p.effects {
        println!("  side effect: {} {} -> {}", e.id, e.from, e.to);
    }
    for c in &p.wire_changes {
        println!("  byte {:>3}: {:02X} -> {:02X}", c.offset, c.from, c.to);
    }
    if p.wire_changes.is_empty() {
        println!("nothing to change");
        return Ok(ExitCode::SUCCESS);
    }
    if !apply {
        println!("dry run; add --apply to send");
        return Ok(ExitCode::SUCCESS);
    }
    let applied = m.apply(&p)?;
    if applied.mismatched.is_empty() {
        println!("applied and verified");
        Ok(ExitCode::SUCCESS)
    } else {
        eprintln!("device state differs from plan at payload offsets {:?}", applied.mismatched);
        Ok(ExitCode::from(4))
    }
}
