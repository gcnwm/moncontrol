//! `x24` — safe command-line control for the MSI MPG 322UR QD-OLED X24.
//!
//!   x24 list                         list connected monitors
//!   x24 show [--json]                read every catalogued setting (read-only)
//!   x24 settings                     print the setting catalog with domains and risk
//!   x24 set <id> <value> [--confirm] [--apply]
//!                                    plan a change; only sends with --apply
//!   x24 dump                         print raw values/status reports as hex (read-only)

use std::process::ExitCode;
use x24_hid::Monitor;
use x24_protocol::plan::{self, Context};
use x24_protocol::settings::SETTINGS;

fn usage() -> ExitCode {
    eprintln!("usage: x24 <list|show [--json]|settings|set <id> <value> [--confirm] [--apply]|dump>");
    ExitCode::from(2)
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let flag = |f: &str| args.iter().any(|a| a == f);
    let pos: Vec<&str> = args.iter().filter(|a| !a.starts_with("--")).map(String::as_str).collect();
    let r = match pos.first().copied() {
        Some("list") => cmd_list(),
        Some("show") => cmd_show(flag("--json")),
        Some("settings") => cmd_settings(),
        Some("dump") => cmd_dump(),
        Some("set") if pos.len() == 3 => match pos[2].parse::<i32>() {
            Ok(v) => cmd_set(pos[1], v, flag("--confirm"), flag("--apply")),
            Err(_) => return usage(),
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
    for d in x24_hid::list()? {
        println!("{}  {}  serial={}", d.path, d.product.as_deref().unwrap_or("?"), d.serial.as_deref().unwrap_or("?"));
    }
    Ok(ExitCode::SUCCESS)
}

fn cmd_settings() -> R {
    for s in SETTINGS {
        println!("{:<26} {:<11} {:?}  {}", s.id, format!("{:?}", s.risk), s.domain, s.notes);
    }
    Ok(ExitCode::SUCCESS)
}

fn cmd_show(json: bool) -> R {
    let m = Monitor::open(None)?;
    let (v, s) = m.read_stable()?;
    let hdr = m.read_hdr()?;
    let snap = plan::snapshot(&v, &s)?;
    if json {
        println!("{}", serde_json::json!({ "hdr_active": hdr, "settings": snap }));
    } else {
        println!("HDR active: {hdr}");
        let mut group = "";
        for x in &snap {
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
    let p = match plan::plan_set(&v, &s, ctx, id, value, confirm) {
        Ok(p) => p,
        Err(plan::Refusal::NeedsConfirmation { id, effects }) => {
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
    m.write_values(&p.payload)?;
    // Give the scaler time to apply, then verify against a fresh stable read.
    std::thread::sleep(std::time::Duration::from_millis(500));
    let (after, _) = m.read_stable()?;
    let bad = plan::verify(&p, &after);
    if bad.is_empty() {
        println!("applied and verified");
        Ok(ExitCode::SUCCESS)
    } else {
        eprintln!("device state differs from plan at payload offsets {bad:?}");
        Ok(ExitCode::from(4))
    }
}
