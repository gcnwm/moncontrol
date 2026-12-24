//! MSI MPGOLED322URDY24 (GI model 149, `Temp149` in GI 0.1.4.9 and `MPG_OLED_322URDY24`
//! in 0.1.4.11). Only the device-reported index identifies this model.
//! Extra fields without evidenced domains are parsed into the profile only.
pub mod codec;

use crate::catalog::{Domain, Evidence, Risk, SettingInfo, SettingView};
use crate::error::CodecError;
use crate::models::mpg322ur_x24::fields::cmd::IMAGE_HDRBRIGHTNESS;
use crate::models::mpg322ur_x24::plan::{read_setting, setting_available};
use crate::models::mpg322ur_x24::settings::{self as mpg322ur_settings, Target};
use crate::models::mpg322ur_x24::{Mode, ModeList, Payload, Profile};
use std::sync::LazyLock;

/// MPG 322UR QD-OLED X24 catalog entries whose field this model's `SyncDataToProfile` never reads.
const NOT_ON_THIS_MODEL: &[&str] = &[
    "static_screen_start",
    "static_screen_required",
    "static_screen_level",
    "multi_logo_level",
    "taskbar_level",
    "boundary_level",
    "v_split_detection",
    "v_split_level",
    "auto_dim_start",
    "auto_dim_reduce",
    "auto_dim_level",
    "multi_icon_detection",
    "multi_icon_level",
    "corner_uniformity",
];

/// GI's `ScreenSizeItemConverter.ScreenSizeItemList` for this model.
const SCREEN_SIZE_DOMAIN: Domain = Domain::Enum {
    options: &[(0, "Auto"), (1, "4:3"), (2, "16:9"), (3, "1:1"), (5, "16:10 (forced)"), (7, "24.5\""), (8, "27\"")],
};

/// The MPG 322UR QD-OLED X24 catalog restricted to fields this model reads, every entry `Blocked`:
/// values are shown, never written. Domains and labels are the MPG 322UR QD-OLED X24's (same GI
/// profile fields); they only shape how a value is displayed here, and widening any of them for
/// writes needs evidence from this model.
static CATALOG: LazyLock<(Vec<SettingInfo>, Vec<Target>)> = LazyLock::new(|| {
    mpg322ur_settings::SETTINGS
        .iter()
        .zip(mpg322ur_settings::TARGETS)
        .filter(|(s, _)| !NOT_ON_THIS_MODEL.contains(&s.id))
        .map(|(s, &t)| {
            let info = SettingInfo {
                domain: if s.id == "screen_size" { SCREEN_SIZE_DOMAIN } else { s.domain },
                risk: Risk::Blocked,
                evidence: Evidence::UiDomain,
                notes: "",
                ..s.clone()
            };
            (info, t)
        })
        .unzip()
});

pub fn settings() -> &'static [SettingInfo] {
    &CATALOG.0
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

/// One view per catalogued setting. `available` follows the status report and the parent
/// gates; nothing is `writable`.
pub fn snapshot(values: &Payload, status: &Payload) -> Result<Vec<SettingView>, CodecError> {
    let (p, _) = load_state(values, status)?;
    let (infos, targets) = &*CATALOG;
    Ok(infos
        .iter()
        .zip(targets)
        .map(|(s, &t)| {
            let v = read_setting(t, &p);
            // The shared rule makes HDR Brightness available under EOTF Boost whatever its
            // status says, on OSD evidence from the MPG 322UR QD-OLED X24 only, and only that
            // model reads byte 180 there. Here a disabled field was never read.
            let available =
                setting_available(s.id, t, &p) && (s.id != "hdr_brightness" || p.enabled(IMAGE_HDRBRIGHTNESS));
            SettingView {
                id: s.id,
                label: s.label,
                group: s.group,
                value: v,
                ui_value: v + s.ui_offset,
                available,
                writable: false,
                risk: s.risk,
                domain: s.domain,
                notes: s.notes,
            }
        })
        .collect())
}
