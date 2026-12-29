//! MSI MEG X (GI ModelType 145): read-only. The reported index distinguishes it from
//! other models on the same USB IDs. MEG X-specific fields are decoded but not catalogued.

pub mod codec;

use super::combined::{
    AUDIO, COMMON, Catalog, MULTI_ICON, OLED_CARE, OLED_LEVELS, PIP_COORDINATES, RGB, Reader, SCOPE, SENSORS,
};
use crate::catalog::{Domain, SettingInfo, SettingView};
use crate::error::CodecError;
use crate::model::Snapshot;
use crate::models::mpg322ur_qd_oled_x24::fields::cmd::IMAGE_HDRBRIGHTNESS;
use crate::models::mpg322ur_qd_oled_x24::{Mode, Payload, Profile};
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
            &["mprt", "display_hdr", "hdr_brightness", "sdr_brightness_mode", "corner_uniformity"],
        ],
        SCREEN_SIZE_DOMAIN,
        Some(MODE_DOMAIN),
    )
    .with_options("display_hdr", super::combined::HDR_1300)
    // GI 0.1.4.11 UpdateUI_MysticLightName
    .with_options("rgb_led", &[(0, "Off"), (1, "Glow Sync +"), (2, "Echo Vision"), (3, "Mystic Light")])
});

pub(crate) static READER: Reader = Reader {
    catalog: settings,
    modes: &MODE_KEYS,
    recognized_mode,
    check_values: codec::check_values_report,
    check_status: codec::check_status_report,
    snapshot: read_snapshot,
};

pub fn settings() -> &'static [SettingInfo] {
    &CATALOG.settings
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
        .or_else(|| Mode::KEY_ALIASES.iter().find(|(alias, _)| alias.eq_ignore_ascii_case(input)).map(|(_, key)| *key))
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

fn read_snapshot(values: &Payload, status: &Payload) -> Result<Snapshot, CodecError> {
    let p = load_state(values, status)?;
    let settings = CATALOG.views_with(&p, |view| {
        // Only the MPG 322UR QD-OLED X24 reports HDR Brightness under EOTF Boost with the field disabled.
        view.available && (view.id != "hdr_brightness" || p.enabled(IMAGE_HDRBRIGHTNESS))
        // Selector zero decodes to -1, meaning no icon.
        && (view.id != "crosshair_icon" || view.domain.contains(view.value))
    });
    Ok(Snapshot { mode: mode_key(values), available_modes: codec::available_modes(status), settings })
}

pub fn snapshot(values: &Payload, status: &Payload) -> Result<Vec<SettingView>, CodecError> {
    Ok(read_snapshot(values, status)?.settings)
}
