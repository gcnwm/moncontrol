//! `moncontrol probe`: a read-only report of an MSI monitor, supported or not.
//!
//! The report is meant for a public issue, so it has no HID path, serial number or EDID.

use moncontrol_hid::{ProbeAnswer, ProbeCandidate, ProbeReport};
use moncontrol_ipc::{ErrorClass, RemoteError as CliError, Response};

use moncontrol_protocol::short::ShortValue;
use serde_json::{Value, json};
use std::fmt::Write as _;

/// The monitor to probe: the one named, or the only one with an MSI USB ID.
pub fn select_candidate(
    candidates: Vec<ProbeCandidate>,
    requested_path: Option<&str>,
) -> Result<ProbeCandidate, CliError> {
    if let Some(path) = requested_path {
        return candidates.into_iter().find(|c| c.path == path).ok_or_else(|| {
            CliError::runtime(
                "not_found",
                format!("no device that may be an MSI monitor found at device path {path:?}"),
            )
        });
    }
    let (mut msi, others): (Vec<_>, Vec<_>) = candidates.into_iter().partition(|c| c.msi);
    match msi.len() {
        1 => Ok(msi.remove(0)),
        0 if others.is_empty() => Err(CliError::runtime("not_found", "no MSI monitor found")),
        0 => {
            let mut message = String::from(
                "no MSI monitor found, but older ones may use these USB IDs; name one with --device if it is your monitor:",
            );
            for c in others {
                let _ = write!(
                    message,
                    "\n  {}  {:04X}:{:04X}  {}",
                    c.path,
                    c.vendor_id,
                    c.product_id,
                    c.product.as_deref().unwrap_or("?")
                );
            }
            Err(CliError::runtime("not_found", message))
        }
        _ => Err(CliError {
            kind: "multiple_devices".into(),
            class: ErrorClass::Usage,
            message: format!(
                "multiple supported MSI monitors connected ({}); pass --device <path> to select one",
                msi.len()
            ),
            data: json!(
                msi.into_iter()
                    .map(|c| moncontrol_ipc::Device { path: c.path, product: c.product, serial: None, model: None })
                    .collect::<Vec<_>>()
            ),
        }),
    }
}

pub fn response(report: &ProbeReport) -> Response {
    let text = format!("MonControl {} probe\n{}", env!("CARGO_PKG_VERSION"), report.to_text());
    let replies: Vec<_> = report
        .rows()
        .map(|row| {
            let (status, value) = match row.answer {
                ProbeAnswer::NoReply => ("no_reply", Value::Null),
                ProbeAnswer::Malformed => ("malformed", Value::Null),
                ProbeAnswer::Value(ShortValue::Number(n)) => ("value", json!(n)),
                ProbeAnswer::Value(ShortValue::Bytes(b)) => ("value", json!(b)),
                ProbeAnswer::Value(ShortValue::Mode(m)) => ("value", json!(m.escape_ascii().to_string())),
            };
            json!({
                "id": row.read.id,
                "name": row.read.name,
                "status": status,
                "value": value,
                "raw": row.raw.escape_ascii().to_string(),
            })
        })
        .collect();
    Response::ProbeReport {
        text,
        report: json!({
            "moncontrol_version": env!("CARGO_PKG_VERSION"),
            "usb": {
                "vendor_id": format!("{:04X}", report.vendor_id),
                "product_id": format!("{:04X}", report.product_id),
                "interface": report.interface,
            },
            "product": report.product,
            "model_index": report.all.model_index,
            "model": report.model().map(|m| m.key),
            "uart_version": report.all.uart_version,
            "pause": report.pause,
            "elapsed_ms": report.all.elapsed.as_millis() as u64,
            "stopped_early": report.stopped,
            "replies": replies,
        }),
    }
}
