//! System materials live here so features only choose the role of a surface.

use super::tokens;
use nsh_core::desktop::{Backdrop, TitleBarOptions, TitleBarStyle, WindowAttributes};
use nsh_core::prelude::*;
use nsh_core::{GlassEffect, MacOsBackdrop, MacOsBackdropBlending, MacOsBackdropMaterial, MacOsBackdropState, platform::Os};

/// Initial look for the main window, also used by the standalone Rust runner.
pub fn main_window_attributes() -> WindowAttributes {
    let mut attrs = WindowAttributes::default();
    attrs.min_size = Some(Some(size(px(760.0), px(520.0))));
    // macOS and Windows: the app draws its own 40pt title bar (traffic lights / caption buttons
    // stay, in the area `title_bar()` reports) over a system window material (vibrancy / Mica).
    // Linux keeps GTK's title bar and an opaque window.
    let own_bar = || {
        let mut bar = TitleBarOptions::default();
        bar.style = TitleBarStyle::Hidden;
        bar.height = Some(px(tokens::TITLE_BAR_H));
        bar
    };
    match os() {
        Os::MacOs => {
            attrs.transparent = Some(true);
            attrs.backdrop = Some(Backdrop::Window);
            attrs.title_bar = Some(own_bar());
        }
        Os::Windows => {
            attrs.backdrop = Some(Backdrop::Window);
            attrs.title_bar = Some(own_bar());
        }
        _ => {}
    }
    attrs
}

/// Popup windows expose the rounded material of their content on macOS, Acrylic on Windows.
/// On macOS the popup is a non-activating panel: it takes the keyboard (Escape, close on blur)
/// without activating the app, so an open main window stays behind the app the user is in.
/// Windows and Linux keep activating it, as their popups need that for the keyboard and blur.
pub fn panel_window_attributes() -> WindowAttributes {
    panel_window_attributes_on(os())
}

fn panel_window_attributes_on(os: Os) -> WindowAttributes {
    let mut attrs = WindowAttributes::default();
    match os {
        Os::MacOs => {
            attrs.transparent = Some(true);
            attrs.activate = Some(false);
        }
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

/// The main window's content pane: the window surface on macOS, Fluent's layer over Mica on
/// Windows (rounded where it meets the navigation pane, with its hairline), opaque on Linux.
pub fn content_pane() -> View {
    view()
        .bg(tokens::content_fill)
        .when(os() == Os::Windows, |v| {
            v.rounded_tl(tokens::radius_lg())
                .border_t(tokens::separator_width())
                .border_l(tokens::separator_width())
                .border_color(tokens::card_stroke)
        })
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
        .when(matches!(os(), Os::MacOs | Os::Windows), |v| v.glass_effect(GlassEffect::Regular).backdrop_blur(px(tokens::BLUR)))
}

/// The app's own title bar band (macOS, Windows): as tall as the window's title bar area, it
/// moves the window, double-clicks as the system's bar does, and keeps its content clear of the
/// traffic lights or caption buttons where it meets them. Linux keeps GTK's title bar, so the
/// band there is only the page's header row.
pub fn title_band(content: impl IntoElement) -> AnyElement {
    if matches!(os(), Os::MacOs | Os::Windows) {
        nsh_base::title_bar().min_h(px(tokens::TITLE_BAR_H)).child(content).into_element()
    } else {
        view().flex_row().items_center().min_h(px(tokens::TITLE_BAR_H)).child(content).into_element()
    }
}

/// A page's commands at the trailing end of the title bar band. They take their own presses (the
/// band around them moves the window); on Windows the band already keeps clear of the caption
/// buttons (`title_bar()` insets).
pub fn title_actions(content: impl IntoElement) -> View {
    view()
        .flex_row()
        .items_center()
        .flex_shrink_0()
        .gap(px(tokens::S2))
        .pr(px(tokens::S3))
        .window_drag(false)
        .child(content)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_macos_tray_popup_opens_without_activating_the_app() {
        assert_eq!(panel_window_attributes_on(Os::MacOs).activate, Some(false));
        for os in [Os::Windows, Os::Linux] {
            assert_eq!(panel_window_attributes_on(os).activate, None);
        }
    }
}
