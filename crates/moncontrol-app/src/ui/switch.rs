//! `Switch`: a drawn track and thumb in the platform's metrics (DESIGN.md, "Platform tokens");
//! the thumb slides and the track recolors in `FAST`.

use super::motion::{self, FAST, INSTANT};
use super::tokens;
use nsh_base::{switch, theme};
use nsh_core::prelude::*;

pub fn toggle_switch(
    checked: impl Into<Prop<bool>>,
    label: impl Fn() -> SharedString + 'static,
    disabled: impl Into<Prop<bool>>,
    on_change: impl Fn(bool) + 'static,
) -> nsh_base::SwitchElement {
    let (width, height, thumb) = tokens::switch_metrics();
    let fluent = tokens::fluent_controls();
    let inset = (height - thumb) / 2.0;
    switch()
        .checked(checked.into())
        .disabled(disabled.into())
        .accessibility_label(Prop::bind(move || Some(label())))
        .on_change(move |v: &bool| on_change(*v))
        .flex_row()
        .items_center()
        .focus_visible(|s| tokens::focus_ring(s).rounded_full())
        .hover(|s| s.opacity(0.9))
        .active(|s| s.opacity(0.8))
        .disabled_style(|s| s.opacity(0.5).scale(1.0))
        .rounded_full()
        .transition_opacity()
        .duration(INSTANT)
        .track_style(move |s| {
            // Fluent's off track is an outline; AppKit's and GTK's are a filled rail.
            let s = if fluent { s.border_1().border_color(move || theme().muted_foreground) } else { s };
            s.w(px(width))
                .h(px(height))
                .rounded_full()
                .justify_center()
                .bg(if fluent { (|| theme().background.opacity(0.0)) as fn() -> AdaptiveColor } else { tokens::switch_off })
                .transition_colors()
                .duration(move || motion::ms(FAST))
                .ease_in_out()
                .checked(|s| s.bg(tokens::accent).border_color(tokens::accent))
        })
        .thumb_style(move |s| {
            let s = if fluent { s } else { s.shadow_sm() };
            s.size(px(thumb))
                .ml(px(inset))
                .rounded_full()
                // Fluent's off thumb takes the secondary text color, on it is the accent's ink.
                .bg(if fluent { (|| theme().muted_foreground) as fn() -> AdaptiveColor } else { tokens::control_thumb })
                .transition_transform()
                .transition_colors()
                .duration(move || motion::ms(FAST))
                .ease_in_out()
                .checked(move |s| {
                    let s = s.translate_x(px(width - thumb - 2.0 * inset));
                    if fluent { s.bg(tokens::accent_foreground) } else { s }
                })
        })
}
