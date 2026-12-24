//! `Switch`: a drawn track and thumb in the platform's metrics (DESIGN.md, "Switch metrics");
//! the thumb slides and the track recolors in the platform's duration (`FAST`; Windows recolors
//! in `CONTROL_FASTER`), or in `BASE` while `slow` (a value returning after a failed write).

use super::motion::{self, BASE, CONTROL_FASTER, FAST, INSTANT};
use super::tokens;
use nsh_base::switch;
use nsh_core::BoxShadow;
use nsh_core::platform::Os;
use nsh_core::prelude::*;

/// The group `nsh_base::Switch` names itself, for its parts' hover and press styles.
const GROUP: &str = "nsh-switch";

pub fn toggle_switch(
    checked: impl Into<Prop<bool>>,
    label: impl Fn() -> SharedString + 'static,
    disabled: impl Into<Prop<bool>>,
    on_change: impl Fn(bool) + 'static,
) -> nsh_base::SwitchElement {
    toggle_switch_with(checked, label, disabled, on_change, || false)
}

/// [`toggle_switch`] that moves in `BASE` while `slow` holds.
pub fn toggle_switch_with(
    checked: impl Into<Prop<bool>>,
    label: impl Fn() -> SharedString + 'static,
    disabled: impl Into<Prop<bool>>,
    on_change: impl Fn(bool) + 'static,
    slow: impl Fn() -> bool + Copy + 'static,
) -> nsh_base::SwitchElement {
    let m = tokens::switch_metrics();
    let fluent = tokens::fluent_controls();
    let travel = m.travel();
    let slide = move || motion::ms(if slow() { BASE } else { FAST });
    let recolor = move || {
        motion::ms(if slow() {
            BASE
        } else if fluent {
            CONTROL_FASTER
        } else {
            FAST
        })
    };
    let shadow = nsh_core::Color::from(tokens::switch_thumb_shadow().light);
    let base = switch()
        .checked(checked.into())
        .disabled(disabled.into())
        .accessibility_label(Prop::bind(move || Some(label())))
        .on_change(move |v: &bool| on_change(*v))
        .flex_row()
        .items_center()
        .focus_visible(|s| tokens::focus_ring(s).rounded_full())
        .disabled_style(|s| s.opacity(0.5).scale(1.0))
        .rounded_full()
        .transition_opacity()
        .duration(INSTANT);
    // Fluent's states show on the knob; AppKit's and GTK's dim the whole switch.
    let base = if fluent { base } else { base.hover(|s| s.opacity(0.9)).active(|s| s.opacity(0.8)) };
    base.track_style(move |s| {
        // Fluent's off track is an outline; AppKit's and GTK's are a filled rail.
        let s = if fluent { s.border_1().border_color(tokens::switch_stroke) } else { s };
        let s = s
            .w(px(m.track_w))
            .h(px(m.track_h))
            .rounded_full()
            .justify_center()
            .bg(tokens::switch_off_track)
            .transition_colors()
            .duration(recolor);
        let s = if fluent { s.ease_bezier(0.0, 0.0, 0.0, 1.0) } else { s.ease_in_out() };
        s.checked(|s| s.bg(tokens::accent).border_color(tokens::accent))
    })
    .thumb_style(move |s| {
        let s = match os() {
            Os::MacOs => s.shadow([
                BoxShadow { offset_y: px(3.0), blur: px(12.0), color: shadow, ..Default::default() },
                BoxShadow { offset_y: px(1.0), blur: px(2.0), color: shadow, ..Default::default() },
            ]),
            _ if fluent => s,
            _ => s.shadow_sm(),
        };
        let inset = if fluent { m.inset - 1.0 } else { m.inset };
        let s = s
            .w(px(m.thumb_w))
            .h(px(m.thumb_h))
            .ml(px(inset))
            .rounded_full()
            .bg(if fluent { tokens::switch_thumb_off } else { tokens::control_thumb })
            .transition_transform()
            .transition_colors()
            .duration(slide)
            .ease_in_out();
        // Fluent's knob grows under the pointer (14) and while held (17 × 14), from its resting edge.
        let s = if fluent {
            s.group_hover_named(GROUP, |s| s.w(px(14.0)).h(px(14.0)))
                .group_active_named(GROUP, |s| s.w(px(17.0)).h(px(14.0)))
        } else {
            s
        };
        s.checked(move |s| {
            let s = s.translate_x(px(travel));
            if fluent {
                s.bg(tokens::accent_foreground)
                    .group_hover_named(GROUP, |s| s.translate_x(px(travel - 2.0)))
                    .group_active_named(GROUP, |s| s.translate_x(px(travel - 5.0)))
            } else {
                s
            }
        })
    })
}
