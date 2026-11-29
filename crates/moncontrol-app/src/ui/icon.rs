//! One icon family: 16 px line icons in `assets/`, stroked in `currentColor`, so they take the
//! text color of where they are placed.

use super::tokens::{ICON, ICON_SM};
use nsh_core::prelude::*;
use nsh_core::element::ImageSrc;

/// A decorative glyph whose asset and dimensions follow the control's live appearance.
pub fn dynamic_icon(name: impl Fn() -> IconName + 'static, side: impl Fn() -> f32 + 'static) -> Svg {
    svg(move || ImageSrc::from(name().asset())).size(move || px(side())).flex_shrink_0().accessibility_elements_hidden(true)
}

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
    Gear,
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
    More,
    Input,
    Crosshair(u8),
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
            IconName::Gear => asset!("gear.svg"),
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
            IconName::More => asset!("more.svg"),
            IconName::Input => asset!("input.svg"),
            IconName::Crosshair(0) => asset!("crosshair-1.svg"),
            IconName::Crosshair(1) => asset!("crosshair-2.svg"),
            IconName::Crosshair(2) => asset!("crosshair-3.svg"),
            IconName::Crosshair(3) => asset!("crosshair-4.svg"),
            IconName::Crosshair(4) => asset!("crosshair-5.svg"),
            IconName::Crosshair(5) => asset!("crosshair-6.svg"),
            IconName::Crosshair(6) => asset!("crosshair-7.svg"),
            IconName::Crosshair(_) => asset!("crosshair-8.svg"),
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
