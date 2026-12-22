//! MSI MAG401QR20 (GI ModelType 153): read-only. No owner has reported its USB ID, so only
//! `MSI_GI_USB_IDS` are candidates and the device must report index 153.
//!
//! HDMI Console Mode, Response Time and HDCR are read into the profile but
//! not catalogued: their domains and OSD placement are not evidenced.

pub mod codec;

use crate::catalog::{Domain, Evidence, Risk, SettingInfo, SettingView};
use crate::error::CodecError;
use crate::models::mpg322ur_x24::plan::{read_setting, setting_available};
use crate::models::mpg322ur_x24::settings::{self, Target};
use crate::models::mpg322ur_x24::{self, Mode, ModeList, Payload, Profile};
use std::sync::LazyLock;

/// GI's `PageFactory.GetModeList(153)`, in protocol index order.
pub const MODE_KEYS: [&str; 9] = [
    "eco",
    "user",
    "fps",
    "racing",
    "rts",
    "rpg",
    "black_white",
    "srgb",
    "display_p3",
];

const MODE_DOMAIN: Domain = Domain::Enum {
    options: &[
        (0, "ECO"),
        (1, "User"),
        (3, "FPS"),
        (4, "Racing"),
        (5, "RTS"),
        (6, "RPG"),
        (7, "Black White"),
        (8, "sRGB"),
        (10, "DisplayP3"),
    ],
};

/// GI's `ScreenSizeItemConverter.ScreenSizeItemList(153)`: the same five the status report flags.
const SCREEN_SIZE_DOMAIN: Domain = Domain::Enum {
    options: &[
        (0, "Auto"),
        (1, "4:3"),
        (2, "16:9"),
        (3, "1:1"),
        (4, "21:9"),
    ],
};

/// MPG 322UR QD-OLED X24 catalog entries whose fields the MAG401QR20 never reads.
const NOT_ON_THIS_MODEL: &[&str] = &[
    "presence_sensing",
    "adaptive_dim",
    "ai_brightness",
    "ai_brightness_custom",
    "ai_light_sensor",
    "optix_scope",
    "optix_scope_ratio",
    "pip_x",
    "pip_y",
    "display_hdr",
    "pixel_shift",
    "protect_notice",
    "static_screen_detection",
    "static_screen_start",
    "static_screen_required",
    "static_screen_level",
    "multi_logo_detection",
    "multi_logo_level",
    "taskbar_detection",
    "taskbar_level",
    "boundary_detection",
    "boundary_level",
    "v_split_detection",
    "v_split_level",
    "auto_dim",
    "auto_dim_start",
    "auto_dim_reduce",
    "auto_dim_level",
    "sdr_brightness_mode",
    "multi_icon_detection",
    "multi_icon_level",
    "hdr_brightness",
    "corner_uniformity",
];

static CATALOG: LazyLock<(Vec<SettingInfo>, Vec<Target>)> = LazyLock::new(|| {
    settings::SETTINGS
        .iter()
        .zip(settings::TARGETS)
        .filter(|(s, _)| !NOT_ON_THIS_MODEL.contains(&s.id))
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

pub fn recognized_mode(values: &Payload) -> Option<Mode> {
    mpg322ur_x24::recognized_mode(values).filter(|m| MODE_KEYS.contains(&m.key()))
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
