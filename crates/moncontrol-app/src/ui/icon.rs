//! One icon family: 16 px line icons in `assets/`, stroked in `currentColor`, so they take the
//! text color of where they are placed.

use super::tokens::{ICON, ICON_SM};
use nsh_core::prelude::*;

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum IconName {
    Sun,
    MonitorClean,
    External,
    Logout,
    ChevronDown,
    ChevronRight,
    Shield,
    Grid,
    Gauge,
    Sliders,
    Layers,
    Settings,
    Image,
    Gamepad,
    Pip,
    Sparkle,
    Import,
    Check,
    ArrowUp,
    ArrowDown,
    Alert,
    Info,
    X,
    Monitor,
}

impl IconName {
    fn asset(self) -> ImageAsset {
        match self {
            IconName::Sun => asset!("sun.svg"),
            IconName::MonitorClean => asset!("monitor-clean.svg"),
            IconName::External => asset!("external.svg"),
            IconName::Logout => asset!("logout.svg"),
            IconName::ChevronDown => asset!("chevron-down.svg"),
            IconName::ChevronRight => asset!("chevron-right.svg"),
            IconName::Shield => asset!("shield.svg"),
            IconName::Grid => asset!("grid.svg"),
            IconName::Gauge => asset!("gauge.svg"),
            IconName::Sliders => asset!("sliders.svg"),
            IconName::Layers => asset!("layers.svg"),
            IconName::Settings => asset!("settings.svg"),
            IconName::Image => asset!("image.svg"),
            IconName::Gamepad => asset!("gamepad.svg"),
            IconName::Pip => asset!("pip.svg"),
            IconName::Sparkle => asset!("sparkle.svg"),
            IconName::Import => asset!("import.svg"),
            IconName::Check => asset!("check.svg"),
            IconName::ArrowUp => asset!("arrow-up.svg"),
            IconName::ArrowDown => asset!("arrow-down.svg"),
            IconName::Alert => asset!("alert.svg"),
            IconName::Info => asset!("info.svg"),
            IconName::X => asset!("x.svg"),
            IconName::Monitor => asset!("monitor.svg"),
        }
    }

    /// The icon of a setting group.
    pub fn for_group(group: &str) -> IconName {
        match group {
            "image" => IconName::Image,
            "gaming" => IconName::Gamepad,
            "pip" => IconName::Pip,
            "oled_care" => IconName::Shield,
            "ai" => IconName::Sparkle,
            "system" => IconName::Settings,
            _ => IconName::Sliders,
        }
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum IconSize {
    Sm,
    #[default]
    Md,
}

/// An icon, decorative to assistive technologies (its control carries the name).
pub fn icon(name: IconName, size: IconSize) -> Svg {
    let side = match size {
        IconSize::Sm => ICON_SM,
        IconSize::Md => ICON,
    };
    svg(name.asset()).size(px(side)).flex_shrink_0().accessibility_elements_hidden(true)
}
