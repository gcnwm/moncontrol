//! System materials live here so features only choose the role of a surface.

use super::tokens;
use nsh_core::desktop::{Backdrop, TitleBarOptions, TitleBarStyle, WindowAttributes};
use nsh_core::prelude::*;
use nsh_core::{GlassEffect, MacOsBackdrop, MacOsBackdropBlending, MacOsBackdropMaterial, MacOsBackdropState, platform::Os};

/// Initial look for the main window, also used by the standalone Rust runner.
pub fn main_window_attributes() -> WindowAttributes {
    let mut attrs = WindowAttributes::default();
    attrs.min_size = Some(Some(size(px(760.0), px(520.0))));
    match os() {
        Os::MacOs => {
            attrs.transparent = Some(true);
            attrs.backdrop = Some(Backdrop::Window);
            let mut bar = TitleBarOptions::default();
            bar.style = TitleBarStyle::Hidden;
            bar.height = Some(px(40.0));
            attrs.title_bar = Some(bar);
        }
        Os::Windows => attrs.backdrop = Some(Backdrop::Window),
        _ => {}
    }
    attrs
}

/// Popup windows expose the rounded material of their content on macOS, Acrylic on Windows.
pub fn panel_window_attributes() -> WindowAttributes {
    let mut attrs = WindowAttributes::default();
    match os() {
        Os::MacOs => attrs.transparent = Some(true),
        Os::Windows => attrs.backdrop = Some(Backdrop::Popover),
        _ => {}
    }
    attrs
}

/// macOS sidebar vibrancy follows window activation, blurring behind a transparent window.
pub fn sidebar() -> View {
    let mut backdrop = MacOsBackdrop::default();
    backdrop.material = MacOsBackdropMaterial::Sidebar;
    backdrop.blending = MacOsBackdropBlending::BehindWindow;
    backdrop.state = MacOsBackdropState::FollowsWindowActiveState;
    view()
        .bg(tokens::sidebar_fill)
        .macos_backdrop(if os() == Os::MacOs { Some(backdrop) } else { None })
}

/// Floating controls use Liquid Glass on macOS 26+, with a tinted blur fallback. Linux
/// keeps an opaque surface because its backend does not draw backdrop filters.
pub fn floating() -> View {
    let backdrop = if os() == Os::MacOs && os_version().0 < 26 {
        let mut backdrop = MacOsBackdrop::default();
        backdrop.material = MacOsBackdropMaterial::Popover;
        backdrop.blending = MacOsBackdropBlending::BehindWindow;
        Some(backdrop)
    } else {
        None
    };
    view()
        .rounded(tokens::radius_lg)
        .bg(tokens::material_fill)
        .macos_backdrop(backdrop)
        .when(matches!(os(), Os::MacOs | Os::Windows), |v| v.glass_effect(GlassEffect::Regular).backdrop_blur(px(24.0)))
}
