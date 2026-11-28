//! Picture modes (`PageFactory.ModeType`) and the MPG322UR X24 byte-71 conversions
//! (`ConvertFactory` with model 135, the X50 shared map, verified by the oracle `modemap`).

use serde::{Deserialize, Serialize};

/// The subset of `PageFactory.ModeType` that the MPG322UR X24 maps. Discriminant = list index,
/// not the app's enum value (see [`Mode::app_value`]).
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
    Hdr,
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
        Mode::Hdr,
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
            Mode::Hdr => 8,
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
            Mode::Hdr => 8,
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
            8 => Mode::Hdr,
            9 => Mode::AdobeRgb,
            10 => Mode::DisplayP3,
            _ => Mode::Eco,
        }
    }

    /// Strict variant for user input: only real indices.
    pub fn from_index(i: i32) -> Option<Mode> {
        Mode::ALL.iter().copied().find(|m| m.index() == i)
    }

    /// `CheckProfileModeInHDRCanChange`: HDR, AdobeRGB, DisplayP3 and BlackWhite are the
    /// modes the app refuses to apply while HDR is active.
    pub fn allowed_while_hdr(self) -> bool {
        !matches!(self, Mode::Hdr | Mode::AdobeRgb | Mode::DisplayP3 | Mode::BlackWhite)
    }

    /// Stable model-independent key (also used in stored profiles), in [`Mode::ALL`] order.
    /// `hdr` keeps Gaming Intelligence's name for mode 8, which the monitor's OSD calls sRGB
    /// (mode 8 read back with the OSD on sRGB and HDR off, operator 2026-11-28).
    pub const KEYS: [&'static str; Mode::COUNT] =
        ["eco", "user", "premium_color", "fps", "racing", "rts", "rpg", "black_white", "hdr", "adobe_rgb", "display_p3"];

    pub fn key(self) -> &'static str {
        Mode::KEYS[self as usize]
    }

    pub fn from_key(key: &str) -> Option<Mode> {
        Mode::KEYS.iter().position(|k| *k == key).map(|i| Mode::ALL[i])
    }

    /// Inverse of [`Mode::app_value`] (the `Type` field of GI profile exports).
    pub fn from_app_value(v: i32) -> Option<Mode> {
        Mode::ALL.iter().copied().find(|m| m.app_value() == v)
    }
}
