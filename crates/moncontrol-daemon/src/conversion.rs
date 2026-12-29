//! Translate HID transport data at the local message boundary.
use crate::local::{DaemonDeviceInfo, DaemonError, DaemonProbeBatch, DaemonProbeCandidate};
use moncontrol_hid::{DeviceInfo, HidError, ProbeBatch, ProbeCandidate, ProbeReply};

pub(crate) fn device_info(d: DeviceInfo) -> DaemonDeviceInfo {
    DaemonDeviceInfo { identified: false, path: d.path, serial: d.serial, product: d.product, model: d.model }
}

pub(crate) fn encode_candidate(c: ProbeCandidate) -> DaemonProbeCandidate {
    let ProbeCandidate { path, product, vendor_id, product_id, interface, msi } = c;
    DaemonProbeCandidate { path, product, vendor_id, product_id, interface, msi }
}

pub fn decode_candidate(c: DaemonProbeCandidate) -> ProbeCandidate {
    let DaemonProbeCandidate { path, product, vendor_id, product_id, interface, msi } = c;
    ProbeCandidate { path, product, vendor_id, product_id, interface, msi }
}

pub(crate) fn encode_batch(b: ProbeBatch) -> DaemonProbeBatch {
    DaemonProbeBatch {
        model_index: b.model_index,
        uart_version: b.uart_version,
        replies: b.replies.into_iter().map(|r| (r.id, r.raw)).collect(),
        elapsed_ms: b.elapsed.as_millis() as u64,
    }
}

pub fn decode_batch(b: DaemonProbeBatch) -> ProbeBatch {
    ProbeBatch {
        model_index: b.model_index,
        uart_version: b.uart_version,
        replies: b.replies.into_iter().map(|(id, raw)| ProbeReply { id, raw }).collect(),
        elapsed: std::time::Duration::from_millis(b.elapsed_ms),
    }
}

pub(crate) fn from_hid(err: HidError) -> DaemonError {
    let message = err.to_string();
    match err {
        HidError::NotFound => DaemonError::NotFound { message },
        HidError::Busy => DaemonError::Busy { message },
        HidError::Timeout { .. } => DaemonError::Timeout { message },
        HidError::BadResponse { .. } => DaemonError::BadResponse { message },
        HidError::Unsupported => DaemonError::Unsupported { message },
        HidError::ModelMismatch | HidError::UnknownModel { .. } => DaemonError::ModelMismatch { message },
        HidError::InvalidReminderReply(_) => DaemonError::InvalidReply { message },
        HidError::Hid(_) | HidError::PostWriteRead(_) => DaemonError::Hid { message },
    }
}
