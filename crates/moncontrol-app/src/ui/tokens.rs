//! Size, spacing and radius tokens, and accessors for the app's custom theme colors. Every
//! raw color is in `theme.json`; a missing token falls back to `foreground` so it looks wrong
//! in review instead of panicking.

use nsh_base::theme;
use nsh_core::prelude::*;
use nsh_core::platform::Os;

/// Control heights.
pub const H_XS: f32 = 20.0;
pub const H_SM: f32 = 24.0;
pub const H_MD: f32 = 32.0;
/// List row height.
pub const ROW: f32 = 36.0;
/// Icon sizes.
pub const ICON_SM: f32 = 14.0;
pub const ICON: f32 = 16.0;
/// Spacing scale.
pub const S1: f32 = 4.0;
pub const S2: f32 = 8.0;
pub const S3: f32 = 12.0;
pub const S4: f32 = 16.0;
pub const S6: f32 = 24.0;
/// Indent per hierarchy level.
pub const INDENT: f32 = 16.0;

/// Tray panel width.
pub const PANEL_W: f32 = 320.0;
/// Main window sidebar width.
pub const SIDEBAR_W: f32 = 200.0;

/// Control / row radius (Fluent uses the tighter tier).
pub fn radius() -> Points {
    if os() == Os::Windows { px(4.0) } else { theme().radius }
}

/// Card and panel-container radius.
pub fn radius_lg() -> Points {
    if os() == Os::Windows { px(8.0) } else { px(theme().number("radius-lg").unwrap_or(10.0)) }
}

/// Platform UI font; the backend supplies SF, Segoe UI or the desktop's font.
pub fn body_size() -> Points {
    px(if os() == Os::MacOs { 13.0 } else { 14.0 })
}

/// Material wash: an opaque fallback on Linux, a tint over system materials elsewhere.
pub fn material_fill() -> AdaptiveColor {
    let t = theme();
    match os() {
        Os::MacOs => t.popover.opacity(if os_version().0 >= 26 { 0.0 } else { 0.75 }),
        Os::Windows => t.popover.opacity(0.85),
        _ => t.popover,
    }
}

pub fn control_thumb() -> AdaptiveColor {
    named("control-thumb")
}

pub fn control_border() -> AdaptiveColor {
    named("control-border")
}

pub fn selected_control() -> AdaptiveColor {
    named("selected-control")
}

pub fn switch_off() -> AdaptiveColor {
    named("switch-off")
}

pub fn separator_width() -> Points {
    px(if os() == Os::MacOs { 0.5 } else { 1.0 })
}

/// A sidebar leaves its system backdrop visible; Linux keeps an opaque theme surface.
pub fn sidebar_fill() -> AdaptiveColor {
    theme().sidebar.opacity(if matches!(os(), Os::MacOs | Os::Windows) { 0.0 } else { 1.0 })
}

fn named(name: &str) -> AdaptiveColor {
    let t = theme();
    t.color(name).unwrap_or(t.foreground)
}

pub fn success() -> AdaptiveColor {
    named("success")
}
pub fn warning() -> AdaptiveColor {
    named("warning")
}
pub fn warning_surface() -> AdaptiveColor {
    named("warning-surface")
}
pub fn danger() -> AdaptiveColor {
    named("danger")
}
pub fn inverse() -> AdaptiveColor {
    named("inverse")
}
pub fn inverse_foreground() -> AdaptiveColor {
    named("inverse-foreground")
}
pub fn skeleton() -> AdaptiveColor {
    named("skeleton")
}
/// Heatmap anchors 0..=3 and the empty-cell color.
pub fn heatmap(i: usize) -> AdaptiveColor {
    named(["heatmap-0", "heatmap-1", "heatmap-2", "heatmap-3"][i.min(3)])
}
pub fn heatmap_empty() -> AdaptiveColor {
    named("heatmap-empty")
}
