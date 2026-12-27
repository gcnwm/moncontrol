//! MSI MAG401QR20 (GI ModelType 153): read-only. No owner has reported its USB ID, so only
//! `MSI_GI_USB_IDS` are candidates and the device must report index 153.
//!
//! HDMI Console Mode, Response Time and HDCR are read into the profile but
//! not catalogued: their domains and OSD placement are not evidenced.

pub mod codec;

use super::combined::{self, AUDIO, COMMON, Catalog, RGB, Reader};
use crate::catalog::{Domain, SettingInfo, SettingView};
use crate::error::CodecError;
use crate::model::Snapshot;
use crate::models::mpg322ur_qd_oled_x24::{self, Mode, ModeList, Payload, Profile};
use std::sync::LazyLock;

pub const MODE_KEYS: [&str; 9] = combined::MAG_MODES;

/// GI's `ScreenSizeItemConverter.ScreenSizeItemList(153)`: the same five the status report flags.
const SCREEN_SIZE_DOMAIN: Domain =
    Domain::Enum { options: &[(0, "Auto"), (1, "4:3"), (2, "16:9"), (3, "1:1"), (4, "21:9")] };

static CATALOG: LazyLock<Catalog> = LazyLock::new(|| {
    Catalog::new(&[COMMON, AUDIO, RGB, &["mprt"]], SCREEN_SIZE_DOMAIN, Some(combined::MAG_MODE_DOMAIN))
});

pub(crate) static READER: Reader = Reader {
    catalog: settings,
    modes: &MODE_KEYS,
    recognized_mode: |v| recognized_mode(v).map(Mode::key),
    check_values: codec::check_values_report,
    check_status: codec::check_status_report,
    snapshot: read_snapshot,
};

pub fn settings() -> &'static [SettingInfo] {
    &CATALOG.settings
}

pub fn recognized_mode(values: &Payload) -> Option<Mode> {
    mpg322ur_qd_oled_x24::recognized_mode(values).filter(|m| MODE_KEYS.contains(&m.key()))
}

/// Apply status before values so disabled commands retain their defaults. Repeat both so the PIP
/// action buttons see the device switches.
pub fn load_state(values: &Payload, status: &Payload) -> Result<(Profile, ModeList), CodecError> {
    codec::check_values_report(values)?;
    codec::check_status_report(status)?;
    let mut p = Profile::new(Mode::from_uart(values[71]));
    let mut modes = ModeList::default();
    for _ in 0..2 {
        codec::parse_status(&mut p, &mut modes, status)?;
        codec::parse_values(&mut p, values)?;
    }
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
