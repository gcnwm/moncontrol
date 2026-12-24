//! MSI MPG 322UR QD-OLED X24 (GI ModelType 142, USB 1462:3FA4 MI_00).
//!
//! Gaming Intelligence 0.1.4.9 controls this model almost entirely through one 256-byte
//! "combined" Feature report (report ID 0x11). This module reproduces, byte for byte, the
//! application's read parsers, write builder and interlock rules, and is tested against
//! vectors produced by running the application's own code (`tests/golden.rs`).

pub mod behavior;
pub mod codec;
#[rustfmt::skip] // generated
pub mod fields;
pub mod mode;
pub mod plan;
pub mod profile;
pub mod profiles;
pub mod reminder;
pub mod settings;

pub use codec::{Payload, PAYLOAD_LEN};
pub use mode::Mode;
pub use profile::{CmdState, ModeList, Profile};

use crate::error::CodecError;

/// The picture mode byte 71 of a values report names, or `None` for a byte outside the known
/// indices. [`load_state`] (and so snapshots and captured profiles) maps such a byte to Eco, as
/// the application does; callers that must not mistake it for Eco check this first.
pub fn recognized_mode(values: &Payload) -> Option<Mode> {
    values[plan::MODE_OFFSET].checked_sub(0x30).and_then(|i| Mode::from_index(i32::from(i)))
}

/// Reconstruct the application's in-memory state from a device snapshot, in the exact order
/// the application uses (`LoadMonitorStatus`, then the post-write refresh
/// `ViewModel_OnSetLongCMD`: UpdateAllBehavior + status + values).
pub fn load_state(values: &Payload, status: &Payload) -> Result<(Profile, ModeList), CodecError> {
    codec::check_values_report(values)?;
    codec::check_status_report(status)?;
    let mut p = Profile::new(Mode::from_uart(values[71]));
    let mut modes = ModeList::default();
    codec::parse_status(&mut p, &mut modes, status)?;
    codec::parse_values(&mut p, values)?;
    behavior::update_all_behavior(&mut p, &mut modes);
    codec::parse_status(&mut p, &mut modes, status)?;
    codec::parse_values(&mut p, values)?;
    Ok((p, modes))
}
