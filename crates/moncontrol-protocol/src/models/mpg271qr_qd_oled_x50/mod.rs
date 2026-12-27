//! MSI MPG 271QR QD-OLED X50 (GI ModelType 135, USB 1462:3FA4 MI_00): read-only.
//!
//! Gaming Intelligence 0.1.4.9 drives this model through the same 256-byte combined report as the
//! MPG 322UR QD-OLED X24, with every shared field at the MPG 322UR QD-OLED X24's offset. This
//! module ports only the read side ([`codec`]); every write is refused at [`crate::model::ModelId`]
//! until an owner of this monitor provides an OSD read-back and a verified write (AGENTS.md
//! conventions).
//!
//! The USB identity is the MPG 322UR QD-OLED X24's, so only the device-reported model index
//! (`5800140\r`) tells the two apart (owner report: storkme/msi-mpg-271qr-control, FW 020).

pub mod codec;

use super::combined::{self, COMMON, Catalog, OLED_CARE, OLED_LEVELS, PIP_COORDINATES, RGB, Reader, SCOPE, SENSORS};
use crate::catalog::{Domain, SettingInfo, SettingView};
use crate::error::CodecError;
use crate::model::Snapshot;
use crate::models::mpg322ur_qd_oled_x24::{Mode, ModeList, Payload, Profile};
use std::sync::LazyLock;

/// GI's `ScreenSizeItemConverter.ScreenSizeItemList` for this model.
const SCREEN_SIZE_DOMAIN: Domain =
    Domain::Enum { options: &[(0, "Auto"), (1, "4:3"), (2, "16:9"), (3, "1:1"), (7, "24.5\"")] };

static CATALOG: LazyLock<Catalog> = LazyLock::new(|| {
    Catalog::new(
        &[COMMON, SCOPE, PIP_COORDINATES, RGB, SENSORS, OLED_CARE, OLED_LEVELS, &["mprt", "display_hdr"]],
        SCREEN_SIZE_DOMAIN,
        None,
    )
});

pub(crate) static READER: Reader = Reader {
    catalog: settings,
    modes: &Mode::KEYS,
    recognized_mode: |v| recognized_mode(v).map(Mode::key),
    check_values: codec::check_values_report,
    check_status: codec::check_status_report,
    snapshot: read_snapshot,
};

pub fn settings() -> &'static [SettingInfo] {
    &CATALOG.settings
}

/// The picture mode byte 71 names, or `None` for a byte outside the known indices (the
/// MPG 322UR QD-OLED X24's mapping: GI's `ConvertUARTToMode` treats 135 and 142 alike).
pub fn recognized_mode(values: &Payload) -> Option<Mode> {
    values[71].checked_sub(0x30).and_then(|i| Mode::from_index(i32::from(i)))
}

/// The application's state after loading a device snapshot: status, then values. The MPG 271QR
/// QD-OLED X50's values do not depend on the status flags, and its interlock rules are not ported
/// (nothing is planned), so this is the whole read.
pub fn load_state(values: &Payload, status: &Payload) -> Result<(Profile, ModeList), CodecError> {
    codec::check_values_report(values)?;
    codec::check_status_report(status)?;
    let mut p = Profile::new(Mode::from_uart(values[71]));
    let mut modes = ModeList::default();
    codec::parse_status(&mut p, &mut modes, status)?;
    codec::parse_values(&mut p, values)?;
    Ok((p, modes))
}

fn read_snapshot(values: &Payload, status: &Payload) -> Result<Snapshot, CodecError> {
    let (p, modes) = load_state(values, status)?;
    let settings = CATALOG.views(&p);
    Ok(combined::snapshot(&p, &modes, settings))
}

pub fn snapshot(values: &Payload, status: &Payload) -> Result<Vec<SettingView>, CodecError> {
    Ok(read_snapshot(values, status)?.settings)
}
