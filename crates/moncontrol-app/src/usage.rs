//! Usage time recorded by this app: minutes during which the monitor answered a stable read.
//! The monitor does not report panel hours, so this is only what the app saw.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Usage {
    pub total_seconds: u64,
    pub since_clean_seconds: u64,
    pub last_clean_unix_ms: Option<u64>,
}

/// Count `secs` of use, only when the device was readable during that interval.
pub fn tick(u: &mut Usage, device_ok: bool, secs: u64) {
    if device_ok {
        u.total_seconds += secs;
        u.since_clean_seconds += secs;
    }
}

/// A screen cleaning (Panel Protect) started at `now_ms`.
pub fn mark_cleaned(u: &mut Usage, now_ms: u64) {
    u.since_clean_seconds = 0;
    u.last_clean_unix_ms = Some(now_ms);
}

/// `12h 05min`; above 99 hours `4d 7h`.
pub fn format_duration(seconds: u64) -> String {
    let minutes = seconds / 60;
    let hours = minutes / 60;
    if hours > 99 {
        format!("{}d {}h", hours / 24, hours % 24)
    } else {
        format!("{hours}h {:02}min", minutes % 60)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ticks_only_while_the_device_answers() {
        let mut u = Usage::default();
        tick(&mut u, true, 60);
        tick(&mut u, false, 60);
        tick(&mut u, true, 60);
        assert_eq!((u.total_seconds, u.since_clean_seconds), (120, 120));
        mark_cleaned(&mut u, 42);
        assert_eq!((u.total_seconds, u.since_clean_seconds, u.last_clean_unix_ms), (120, 0, Some(42)));
    }

    #[test]
    fn formats_hours_then_days() {
        assert_eq!(format_duration(12 * 3600 + 5 * 60 + 59), "12h 05min");
        assert_eq!(format_duration(99 * 3600 + 59 * 60), "99h 59min");
        assert_eq!(format_duration(100 * 3600), "4d 4h");
    }
}
