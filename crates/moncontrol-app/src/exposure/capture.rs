//! One screen capture of the connected monitor, reduced to an exposure grid. Blocking: call it
//! inside `blocking(..)`.

use super::{grid_from_rgba, Grid};
use moncontrol_protocol::ModelInfo;

#[derive(Debug, Clone, PartialEq)]
pub enum CaptureError {
    /// No display of this model is attached.
    NoDisplay,
    /// The OS refused screen recording (macOS returns an all-black image instead of an error).
    Permission,
    Other(String),
}

fn classify(message: String) -> CaptureError {
    let lower = message.to_ascii_lowercase();
    if lower.contains("permission") || lower.contains("denied") {
        CaptureError::Permission
    } else {
        CaptureError::Other(message)
    }
}

/// The model's display: its OS name contains `display_name_hint` (case-insensitive); else the
/// only display at `native_resolution`.
fn find(info: &ModelInfo) -> Result<xcap::Monitor, CaptureError> {
    let all = xcap::Monitor::all().map_err(|e| classify(e.to_string()))?;
    let hint = info.display_name_hint.to_lowercase();
    let named = |m: &xcap::Monitor| {
        [m.friendly_name(), m.name()].into_iter().flatten().any(|n| n.to_lowercase().contains(&hint))
    };
    if let Some(i) = all.iter().position(named) {
        return Ok(all.into_iter().nth(i).expect("index from position"));
    }
    let (w, h) = info.native_resolution;
    let native = |m: &xcap::Monitor| {
        let scale = m.scale_factor().unwrap_or(1.0);
        let px = |v: Result<u32, _>| v.map(|v| (v as f32 * scale).round() as u32).unwrap_or(0);
        px(m.width()) == w && px(m.height()) == h
    };
    let mut at_native = all.into_iter().filter(native);
    match (at_native.next(), at_native.next()) {
        (Some(m), None) => Ok(m),
        _ => Err(CaptureError::NoDisplay),
    }
}

pub fn capture(info: &ModelInfo) -> Result<Grid, CaptureError> {
    let monitor = find(info)?;
    let img = monitor.capture_image().map_err(|e| classify(e.to_string()))?;
    let (w, h) = img.dimensions();
    let raw = img.into_raw();
    if cfg!(target_os = "macos") && raw.chunks_exact(4).all(|p| p[0] == 0 && p[1] == 0 && p[2] == 0) {
        return Err(CaptureError::Permission);
    }
    grid_from_rgba(w, h, &raw).ok_or_else(|| CaptureError::Other(format!("unexpected image {w}×{h}")))
}
