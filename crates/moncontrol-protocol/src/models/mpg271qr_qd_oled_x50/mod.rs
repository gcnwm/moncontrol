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

use crate::catalog::{Domain, Evidence, Risk, SettingInfo, SettingView};
use crate::error::CodecError;
use crate::models::mpg322ur_x24::plan::{read_setting, setting_available};
use crate::models::mpg322ur_x24::settings::{self as mpg322ur_settings, Target};
use crate::models::mpg322ur_x24::{Mode, ModeList, Payload, Profile};
use std::sync::LazyLock;

/// MPG 322UR QD-OLED X24 catalog entries whose field this model's `SyncDataToProfile` never reads.
const NOT_ON_THIS_MODEL: &[&str] = &[
    "sdr_brightness_mode",  // 174
    "audio_volume",         // 176
    "audio_mute",           // 177
    "multi_icon_detection", // 178
    "multi_icon_level",     // 179
    "hdr_brightness",       // 180
    "corner_uniformity",    // 193
];

/// GI's `ScreenSizeItemConverter.ScreenSizeItemList` for this model.
const SCREEN_SIZE_DOMAIN: Domain =
    Domain::Enum { options: &[(0, "Auto"), (1, "4:3"), (2, "16:9"), (3, "1:1"), (7, "24.5\"")] };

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
                available: setting_available(s.id, t, &p),
                writable: false,
                risk: s.risk,
                domain: s.domain,
                notes: s.notes,
            }
        })
        .collect())
}
