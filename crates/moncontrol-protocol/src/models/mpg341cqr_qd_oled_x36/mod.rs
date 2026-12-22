//! MSI MPG 341CQR QD-OLED X36 (GI ModelType 137): read-only.
//!
//! No owner has reported its USB ID, so the registry uses only `MSI_GI_USB_IDS`:
//! `1462:3FA3` and `1462:3FA4`, interface 0.
//! Only the device-reported model index identifies it. HDMI 2.1 (39) is read into the GI
//! profile but not catalogued: there is no evidenced domain or OSD placement.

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
    "sdr_brightness_mode", // 174
    "corner_uniformity",   // 193
];

/// GI's `ScreenSizeItemConverter.ScreenSizeItemList` for this model.
const SCREEN_SIZE_DOMAIN: Domain = Domain::Enum {
    options: &[(0, "Auto"), (1, "4:3"), (2, "16:9"), (3, "1:1"), (4, "21:9")],
};

/// Shared domains and labels are for display only. No writes are evidenced for this model.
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
            SettingView {
                id: s.id,
                label: s.label,
                group: s.group,
                value: v,
                ui_value: v + s.ui_offset,
                available: if s.id == "hdr_brightness" {
                    p.enabled(IMAGE_HDRBRIGHTNESS)
                } else {
                    setting_available(s.id, t, &p)
                },
                writable: false,
                risk: s.risk,
                domain: s.domain,
                notes: s.notes,
            }
        })
        .collect())
}
