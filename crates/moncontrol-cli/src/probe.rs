//! `moncontrol probe`: a read-only report of an MSI monitor, supported or not.
//!
//! The report is meant for a public issue, so it has no HID path, serial number or EDID.

use crate::output::{CliError, CommandOutcome};
use moncontrol_hid::{DeviceInfo, ProbeBatch, ProbeCandidate, PROBE_BATCH};
use moncontrol_protocol::model::{by_gi_index, by_usb};
use moncontrol_protocol::short::{by_id, ShortValue, READS};
use serde_json::{json, Value};
use std::fmt::Write as _;
use std::io::IsTerminal as _;
use std::time::Duration;

/// The monitor to probe: the one named, or the only one with an MSI USB ID.
pub fn select_candidate(
    candidates: Vec<ProbeCandidate>,
    requested_path: Option<&str>,
) -> Result<ProbeCandidate, CliError> {
    if let Some(path) = requested_path {
        return candidates.into_iter().find(|c| c.path == path).ok_or_else(|| {
            CliError::not_found(format!("no device that may be an MSI monitor found at device path {path:?}"))
        });
    }
    let (mut msi, others): (Vec<_>, Vec<_>) = candidates.into_iter().partition(|c| c.msi);
    match msi.len() {
        1 => Ok(msi.remove(0)),
        0 if others.is_empty() => Err(CliError::not_found("no MSI monitor found")),
        0 => {
            let mut message = String::from(
                "no MSI monitor found, but older ones may use these USB IDs; name one with --device if it is your monitor:",
            );
            for c in others {
                let _ = write!(
                    message,
                    "\n  {}  {:04X}:{:04X}  {}",
                    c.path, c.vendor_id, c.product_id, c.product.as_deref().unwrap_or("?")
                );
            }
            Err(CliError::not_found(message))
        }
        _ => Err(CliError::MultipleDevices {
            devices: msi
                .into_iter()
                .filter_map(|c| {
                    let model = by_usb(c.vendor_id, c.product_id, c.interface)?.id;
                    Some(DeviceInfo { path: c.path, serial: None, product: c.product, model })
                })
                .collect(),
        }),
    }
}

/// Read every command in batches and render the report. A monitor may stay silent about commands
/// it doesn't know, so only one that no longer answers even the model and UART version queries is given up on.
pub fn run_probe(
    chosen: &ProbeCandidate,
    pause: bool,
    json_mode: bool,
    mut read: impl FnMut(&[u16]) -> Result<ProbeBatch, CliError>,
) -> Result<CommandOutcome, CliError> {
    let mut all = ProbeBatch { model_index: None, uart_version: None, replies: Vec::new(), elapsed: Duration::ZERO };
    let mut stopped = false;
    let progress = Progress::start();
    for reads in READS.chunks(PROBE_BATCH) {
        let ids: Vec<u16> = reads.iter().map(|r| r.id).collect();
        progress.show(all.replies.len());
        let batch = read(&ids)?;
        stopped = batch.model_index.is_none()
            && batch.uart_version.is_none()
            && batch.replies.iter().all(|r| r.raw.is_empty());
        all.model_index = all.model_index.or(batch.model_index);
        all.uart_version = all.uart_version.or(batch.uart_version);
        all.elapsed += batch.elapsed;
        all.replies.extend(batch.replies);
        if stopped {
            break;
        }
    }
    drop(progress);
    Ok(render(chosen, &all, pause, stopped, json_mode))
}

/// A line on an interactive stderr, since a probe takes long enough to look stuck. It is erased
/// when dropped, so neither a report nor an error is printed after it.
struct Progress(bool);

impl Progress {
    fn start() -> Self {
        Self(std::io::stderr().is_terminal())
    }

    fn show(&self, done: usize) {
        if self.0 {
            eprint!("\rReading {done}/{} settings...", READS.len());
        }
    }
}

impl Drop for Progress {
    fn drop(&mut self) {
        if self.0 {
            eprint!("\r\x1b[K");
        }
    }
}

fn render(c: &ProbeCandidate, all: &ProbeBatch, pause: bool, stopped: bool, json_mode: bool) -> CommandOutcome {
    // As `Monitor::open` decides it: a known model on another USB ID isn't supported yet.
    let model = all
        .model_index
        .and_then(|i| by_gi_index(i64::from(i)))
        .filter(|m| m.matches_usb(c.vendor_id, c.product_id, c.interface));
    let rows: Vec<_> = all
        .replies
        .iter()
        .filter_map(|reply| {
            let read = by_id(reply.id)?;
            let (status, value) = match read.decode(&reply.raw) {
                _ if reply.raw.is_empty() => ("no_reply", Value::Null),
                None => ("malformed", Value::Null),
                Some(ShortValue::Number(n)) => ("value", json!(n)),
                Some(ShortValue::Bytes(b)) => ("value", json!(b)),
                Some(ShortValue::Mode(m)) => ("value", json!(m.escape_ascii().to_string())),
            };
            Some((read, status, value, reply.raw.escape_ascii().to_string()))
        })
        .collect();
    let elapsed_ms = all.elapsed.as_millis() as u64;
    if json_mode {
        let replies: Vec<_> = rows
            .iter()
            .map(|(read, status, value, raw)| {
                json!({ "id": read.id, "name": read.name, "status": status, "value": value, "raw": raw })
            })
            .collect();
        return CommandOutcome::json_ok(&json!({
            "moncontrol_version": env!("CARGO_PKG_VERSION"),
            "usb": {
                "vendor_id": format!("{:04X}", c.vendor_id),
                "product_id": format!("{:04X}", c.product_id),
                "interface": c.interface,
            },
            "product": c.product,
            "model_index": all.model_index,
            "model": model.map(|m| m.key),
            "uart_version": all.uart_version,
            "pause": pause,
            "elapsed_ms": elapsed_ms,
            "stopped_early": stopped,
            "replies": replies,
        }));
    }
    let shown = |v: Option<u8>| v.map_or("unknown".to_owned(), |v| v.to_string());
    let mut out = format!("MonControl {} probe\n", env!("CARGO_PKG_VERSION"));
    let _ = writeln!(out, "USB:          {:04X}:{:04X} interface {}", c.vendor_id, c.product_id, c.interface);
    let _ = writeln!(out, "Product:      {}", c.product.as_deref().unwrap_or("unknown"));
    let _ = writeln!(out, "Model index:  {}", shown(all.model_index));
    let _ = writeln!(out, "Supported:    {}", model.map_or("no", |m| m.name));
    let _ = writeln!(out, "UART version: {}", shown(all.uart_version));
    let _ = writeln!(
        out,
        "Read:         {} commands in {elapsed_ms} ms ({} pause)",
        rows.len(),
        if pause { "100 ms" } else { "no" }
    );
    out.push('\n');
    for (read, status, value, raw) in &rows {
        let value = if *status == "value" { value.to_string() } else { (*status).to_owned() };
        let _ = writeln!(out, "{:>3} {:<34} {value:<14} {raw}", read.id, read.name);
    }
    if stopped {
        out.push_str("\nStopped early: the monitor stopped answering.\n");
    }
    CommandOutcome::ok(out)
}
