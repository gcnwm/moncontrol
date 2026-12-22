//! MSI MEG X (GI ModelType 145): read-only. The reported index distinguishes it from
//! other models on the same USB IDs. MEG X-specific fields are decoded but not catalogued.

pub mod codec;

use crate::catalog::{Domain, Evidence, Risk, SettingInfo, SettingView};
use crate::error::CodecError;
use crate::models::mpg322ur_x24::fields::cmd::IMAGE_HDRBRIGHTNESS;
use crate::models::mpg322ur_x24::plan::{read_setting, setting_available};
use crate::models::mpg322ur_x24::settings::{self, Target};
use crate::models::mpg322ur_x24::{Mode, Payload, Profile};
use std::sync::LazyLock;

/// GI's `PageFactory.GetModeList(145)`, in protocol index order.
pub const MODE_KEYS: [&str; 14] = [
    "eco",
    "user",
    "premium_color",
    "fps",
    "racing",
    "rts",
    "rpg",
    "black_white",
    "srgb",
    "adobe_rgb",
    "display_p3",
    "moba",
    "arpg",
    "brg",
];

const MODE_DOMAIN: Domain = Domain::Enum {
    options: &[
        (0, "ECO"),
        (1, "User"),
        (2, "Premium Color"),
        (3, "FPS"),
        (4, "Racing"),
        (5, "RTS"),
        (6, "RPG"),
        (7, "Black White"),
        (8, "sRGB"),
        (9, "AdobeRGB"),
        (10, "DisplayP3"),
        (15, "MOBA"),
        (16, "ARPG"),
        (17, "BRG"),
    ],
};

/// GI's `ScreenSizeItemConverter.ScreenSizeItemList` for this model.
const SCREEN_SIZE_DOMAIN: Domain = Domain::Enum {
    options: &[(0, "Auto"), (1, "4:3"), (2, "16:9"), (3, "1:1"), (4, "21:9")],
};

static CATALOG: LazyLock<(Vec<SettingInfo>, Vec<Target>)> = LazyLock::new(|| {
    settings::SETTINGS
        .iter()
        .zip(settings::TARGETS)
        .map(|(s, &t)| {
            let info = SettingInfo {
                domain: match s.id {
                    "mode" => MODE_DOMAIN,
                    "screen_size" => SCREEN_SIZE_DOMAIN,
                    _ => s.domain,
                },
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

pub fn recognized_mode(values: &Payload) -> Option<&'static str> {
    match values[71].checked_sub(b'0')? {
        i @ 0..=10 => Some(MODE_KEYS[i as usize]),
        15 => Some("moba"),
        16 => Some("arpg"),
        17 => Some("brg"),
        _ => None,
    }
}

/// GI's `ConvertUARTToMode` falls back to ECO for unrecognized indices, including 11–14.
pub fn mode_key(values: &Payload) -> &'static str {
    recognized_mode(values).unwrap_or("eco")
}

pub fn resolve_mode_key(input: &str) -> Option<&'static str> {
    MODE_KEYS
        .into_iter()
        .find(|key| key.eq_ignore_ascii_case(input))
        .or_else(|| {
            Mode::KEY_ALIASES
                .iter()
                .find(|(alias, _)| alias.eq_ignore_ascii_case(input))
                .map(|(_, key)| *key)
        })
}

/// GI: status, values, `UpdateAllBehavior` (not ported), status, values.
/// The second status pass gives the PIP action buttons the device's values.
pub fn load_state(values: &Payload, status: &Payload) -> Result<Profile, CodecError> {
    codec::check_values_report(values)?;
    codec::check_status_report(status)?;
    // ProfileInfo.Type is unused here and can't name MOBA, ARPG or BRG. See `mode_key`.
    let mut p = Profile::new(Mode::Eco);
    for _ in 0..2 {
        codec::parse_status(&mut p, status)?;
        codec::parse_values(&mut p, values)?;
    }
    Ok(p)
}

pub fn snapshot(values: &Payload, status: &Payload) -> Result<Vec<SettingView>, CodecError> {
    let p = load_state(values, status)?;
    let (infos, targets) = &*CATALOG;
    Ok(infos
        .iter()
        .zip(targets)
        .map(|(s, &t)| {
            let v = read_setting(t, &p);
            // The shared rule makes HDR Brightness available under EOTF Boost whatever its
            // status says, on OSD evidence from the MPG 322UR QD-OLED X24 only, and only that
            // model reads byte 180 there. Here a disabled field was never read, so it stays
            // unavailable. GI reads crosshair selector 0 as icon -1: no icon, not a reading.
            let available = setting_available(s.id, t, &p)
                && (s.id != "hdr_brightness" || p.enabled(IMAGE_HDRBRIGHTNESS))
                && (s.id != "crosshair_icon" || s.domain.contains(v));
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
