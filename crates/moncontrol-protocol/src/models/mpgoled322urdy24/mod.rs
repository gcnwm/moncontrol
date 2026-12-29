//! MSI MPGOLED322URDY24 (GI model 149, `Temp149` in GI 0.1.4.9 and `MPG_OLED_322URDY24`
//! in 0.1.4.11). Only the device-reported index identifies this model.
//! Extra fields without evidenced domains are parsed into the profile only.
pub mod codec;

use super::combined::{self, AUDIO, COMMON, Catalog, OLED_CARE, PIP_COORDINATES, RGB, Reader, SCOPE, SENSORS};
use crate::catalog::{Domain, SettingInfo, SettingView};
use crate::error::CodecError;
use crate::model::Snapshot;
use crate::models::mpg322ur_qd_oled_x24::fields::cmd::IMAGE_HDRBRIGHTNESS;
use crate::models::mpg322ur_qd_oled_x24::{self, Mode, ModeList, Payload, Profile};
use std::sync::LazyLock;

/// GI's `ScreenSizeItemConverter.ScreenSizeItemList` for this model.
const SCREEN_SIZE_DOMAIN: Domain = Domain::Enum {
    options: &[(0, "Auto"), (1, "4:3"), (2, "16:9"), (3, "1:1"), (5, "16:10 (forced)"), (7, "24.5\""), (8, "27\"")],
};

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
            &["mprt", "display_hdr", "hdr_brightness", "sdr_brightness_mode"],
        ],
        SCREEN_SIZE_DOMAIN,
        None,
    )
    .with_options("display_hdr", &[(0, "True Black 500"), (1, "Peak 1500 nits"), (2, "EOTF Boost"), (3, "Uniform HDR")])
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

/// Repeat status and values so PIP action buttons see the device switches.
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
        // Only the MPG 322UR QD-OLED X24 reports HDR Brightness under EOTF Boost with the field disabled.
        view.available && (view.id != "hdr_brightness" || p.enabled(IMAGE_HDRBRIGHTNESS))
    });
    Ok(combined::snapshot(&p, &modes, settings))
}

pub fn snapshot(values: &Payload, status: &Payload) -> Result<Vec<SettingView>, CodecError> {
    Ok(read_snapshot(values, status)?.settings)
}
