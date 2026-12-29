//! MSI MPG 341CQR QD-OLED X36 (GI ModelType 137): read-only.
//!
//! No owner has reported its USB ID, so the registry uses only `MSI_GI_USB_IDS`:
//! `1462:3FA3` and `1462:3FA4`, interface 0.
//! Only the device-reported model index identifies it. HDMI 2.1 (39) is read into the GI
//! profile but not catalogued: there is no evidenced domain or OSD placement.

pub mod codec;

use super::combined::{
    self, AUDIO, COMMON, Catalog, MULTI_ICON, OLED_CARE, OLED_LEVELS, PIP_COORDINATES, RGB, Reader, SCOPE, SENSORS,
};
use crate::catalog::{Domain, SettingInfo, SettingView};
use crate::error::CodecError;
use crate::model::Snapshot;
use crate::models::mpg322ur_qd_oled_x24::fields::cmd::IMAGE_HDRBRIGHTNESS;
use crate::models::mpg322ur_qd_oled_x24::{self, Mode, ModeList, Payload, Profile};
use std::sync::LazyLock;

/// GI's `ScreenSizeItemConverter.ScreenSizeItemList` for this model.
const SCREEN_SIZE_DOMAIN: Domain =
    Domain::Enum { options: &[(0, "Auto"), (1, "4:3"), (2, "16:9"), (3, "1:1"), (4, "21:9")] };

static CATALOG: LazyLock<Catalog> = LazyLock::new(|| {
    Catalog::new(
        &[
            COMMON,
            SCOPE,
            PIP_COORDINATES,
            AUDIO,
            RGB,
            SENSORS,
            OLED_CARE,
            OLED_LEVELS,
            MULTI_ICON,
            &["mprt", "display_hdr", "hdr_brightness"],
        ],
        SCREEN_SIZE_DOMAIN,
        None,
    )
    .with_options("display_hdr", &super::combined::HDR_1300[..5])
});

pub(crate) static READER: Reader = Reader {
    catalog: settings,
    modes: &Mode::KEYS,
    recognized_mode: |v| mpg322ur_qd_oled_x24::recognized_mode(v).map(Mode::key),
    check_values: codec::check_values_report,
    check_status: codec::check_status_report,
    snapshot: read_snapshot,
};

pub fn settings() -> &'static [SettingInfo] {
    &CATALOG.settings
}

/// GI loads status, values, `UpdateAllBehavior` (not ported), status, values. On the second
/// pass `DisplayHDR_Behavior` sees the device's DisplayHDR value and gates HDR Brightness (180).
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
    let settings = CATALOG.views_with(&p, |view| {
        // GI gates HDR Brightness on the second status pass on this model.
        if view.id == "hdr_brightness" { p.enabled(IMAGE_HDRBRIGHTNESS) } else { view.available }
    });
    Ok(combined::snapshot(&p, &modes, settings))
}

pub fn snapshot(values: &Payload, status: &Payload) -> Result<Vec<SettingView>, CodecError> {
    Ok(read_snapshot(values, status)?.settings)
}
