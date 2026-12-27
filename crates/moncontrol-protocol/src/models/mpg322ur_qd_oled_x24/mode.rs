//! Picture modes (`PageFactory.ModeType`) and the MPG 322UR QD-OLED X24 byte-71 conversions
//! (`ConvertFactory` with model 135, the MPG 271QR QD-OLED X50's shared map, verified by the oracle `modemap`).

use serde::{Deserialize, Serialize};

/// The subset of `PageFactory.ModeType` that the MPG 322UR QD-OLED X24 maps. Discriminant = list index,
/// not the app's enum value (see [`Mode::app_value`]).
/// GI's C# `ModeType` called index 8 `HDR`; the monitor's OSD calls it sRGB.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Mode {
    Eco,
    User,
    PremiumColor,
    Fps,
    Racing,
    Rts,
    Rpg,
    BlackWhite,
    Srgb,
    AdobeRgb,
    DisplayP3,
}

impl Mode {
    pub const COUNT: usize = 11;
    pub const ALL: [Mode; Mode::COUNT] = [
        Mode::Eco,
        Mode::User,
        Mode::PremiumColor,
        Mode::Fps,
        Mode::Racing,
        Mode::Rts,
        Mode::Rpg,
        Mode::BlackWhite,
        Mode::Srgb,
        Mode::AdobeRgb,
        Mode::DisplayP3,
    ];

    /// `ModeType` enum value inside the app.
    pub fn app_value(self) -> i32 {
        match self {
            Mode::User => 0,
            Mode::Fps => 1,
            Mode::Racing => 2,
            Mode::Rts => 3,
            Mode::Rpg => 4,
            Mode::Srgb => 8,
            Mode::AdobeRgb => 9,
            Mode::DisplayP3 => 10,
            Mode::Eco => 11,
            Mode::PremiumColor => 15,
            Mode::BlackWhite => 16,
        }
    }

    /// `ConvertModeTypeToIndex(135, mode)`: the protocol index written to byte 71.
    pub fn index(self) -> i32 {
        match self {
            Mode::Eco => 0,
            Mode::User => 1,
            Mode::PremiumColor => 2,
            Mode::Fps => 3,
            Mode::Racing => 4,
            Mode::Rts => 5,
            Mode::Rpg => 6,
            Mode::BlackWhite => 7,
            Mode::Srgb => 8,
            Mode::AdobeRgb => 9,
            Mode::DisplayP3 => 10,
        }
    }

    /// `ConvertUARTToMode(135, byte)`: unknown bytes fall back to ECO, like the app.
    pub fn from_uart(b: u8) -> Mode {
        match b.wrapping_sub(0x30) {
            1 => Mode::User,
            2 => Mode::PremiumColor,
            3 => Mode::Fps,
            4 => Mode::Racing,
            5 => Mode::Rts,
            6 => Mode::Rpg,
            7 => Mode::BlackWhite,
            8 => Mode::Srgb,
            9 => Mode::AdobeRgb,
            10 => Mode::DisplayP3,
            _ => Mode::Eco,
        }
    }

    /// Strict variant for user input: only real indices.
    pub fn from_index(i: i32) -> Option<Mode> {
        Mode::ALL.iter().copied().find(|m| m.index() == i)
    }

    /// `CheckProfileModeInHDRCanChange`: sRGB, AdobeRGB, DisplayP3 and BlackWhite are the
    /// modes the app refuses to apply while HDR is active.
    pub fn allowed_while_hdr(self) -> bool {
        !matches!(self, Mode::Srgb | Mode::AdobeRgb | Mode::DisplayP3 | Mode::BlackWhite)
    }

    /// Stable model-independent key (also used in stored profiles), in [`Mode::ALL`] order.
    pub const KEYS: [&'static str; Mode::COUNT] = [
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
    ];

    /// Legacy input/load keys, never emitted by snapshots or stored profiles.
    pub const KEY_ALIASES: &[(&'static str, &'static str)] = &[("hdr", "srgb")];

    pub fn key(self) -> &'static str {
        Mode::KEYS[self as usize]
    }

    pub fn from_key(key: &str) -> Option<Mode> {
        Mode::KEYS.iter().position(|k| *k == key).map(|i| Mode::ALL[i])
    }

    /// Case-insensitive CLI input, including backwards-compatible aliases.
    pub fn resolve_key(input: &str) -> Option<Mode> {
        Mode::KEYS
            .iter()
            .copied()
            .find(|k| k.eq_ignore_ascii_case(input))
            .or_else(|| {
                Mode::KEY_ALIASES.iter().find(|(alias, _)| alias.eq_ignore_ascii_case(input)).map(|(_, key)| *key)
            })
            .and_then(Mode::from_key)
    }

    /// Inverse of [`Mode::app_value`] (the `Type` field of GI profile exports).
    pub fn from_app_value(v: i32) -> Option<Mode> {
        Mode::ALL.iter().copied().find(|m| m.app_value() == v)
    }
}
