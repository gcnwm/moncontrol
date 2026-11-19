//! `Switch`: a drawn track and thumb; the thumb slides and the track recolors in `FAST`.

use super::motion::{self, FAST, INSTANT};
use super::tokens;
use nsh_base::{switch, theme};
use nsh_core::prelude::*;
use nsh_core::platform::Os;

// AppKit's compact proportions, Fluent's outlined rail, and a roomier GTK fallback.
fn dimensions() -> (f32, f32, f32) {
    match os() {
        Os::MacOs => (36.0, 20.0, 16.0),
        Os::Windows => (40.0, 20.0, 12.0),
        _ => (42.0, 24.0, 20.0),
    }
}

pub fn toggle_switch(
    checked: impl Into<Prop<bool>>,
    label: impl Fn() -> SharedString + 'static,
    disabled: impl Into<Prop<bool>>,
    on_change: impl Fn(bool) + 'static,
) -> nsh_base::SwitchElement {
    let (width, height, thumb) = dimensions();
    let inset = (height - thumb) / 2.0;
    switch()
        .checked(checked.into())
        .disabled(disabled.into())
        .accessibility_label(Prop::bind(move || Some(label())))
        .on_change(move |v: &bool| on_change(*v))
        .flex_row()
        .items_center()
        .focus_visible(|s| s.outline(px(2.0)).outline_offset(px(2.0)).outline_color(move || theme().ring).rounded_full())
        .hover(|s| s.opacity(0.9))
        .active(|s| s.opacity(0.8))
        .disabled_style(|s| s.opacity(0.5).scale(1.0))
        .rounded_full()
        .transition_opacity()
        .duration(INSTANT)
        .track_style(move |s| {
            let s = if os() == Os::Windows { s.border_1().border_color(move || theme().muted_foreground) } else { s };
            s.w(px(width))
                .h(px(height))
                .rounded_full()
                .justify_center()
                .bg(tokens::switch_off)
                .transition_colors()
                .duration(move || motion::ms(FAST))
                .ease_in_out()
                .checked(|s| s.bg(move || theme().primary).border_color(move || theme().primary))
        })
        .thumb_style(move |s| {
            s.size(px(thumb))
                .ml(px(inset))
                .rounded_full()
                .bg(tokens::control_thumb)
                .shadow_sm()
                .transition_transform()
                .duration(move || motion::ms(FAST))
                .ease_in_out()
                .checked(move |s| s.translate_x(px(width - thumb - 2.0 * inset)))
        })
}
