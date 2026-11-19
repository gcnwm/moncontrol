//! `Checkbox`: a drawn box with a check glyph, label to its right; the whole row toggles.

use super::icon::{icon, IconName, IconSize};
use super::motion::{self, FAST, INSTANT};
use super::tokens::{self, S2};
use nsh_base::{checkbox, theme};
use nsh_core::prelude::*;
use nsh_core::platform::Os;

pub fn check(
    checked: impl Into<Prop<bool>>,
    label: impl Fn() -> SharedString + Copy + 'static,
    on_change: impl Fn(bool) + 'static,
) -> nsh_base::CheckboxElement {
    checkbox()
        .checked(checked.into())
        .accessibility_label(Prop::bind(move || Some(label())))
        .on_change(move |v: &bool| on_change(*v))
        .flex_row()
        .items_center()
        .gap(px(S2))
        .rounded(move || tokens::radius())
        .focus_visible(|s| s.outline(px(2.0)).outline_offset(px(2.0)).outline_color(move || theme().ring))
        .hover(|s| s.opacity(0.9))
        .active(|s| s.opacity(0.75))
        .transition_opacity()
        .duration(INSTANT)
        .indicator_style(|s| {
            s.size(px(16.0))
                .rounded(px(if os() == Os::Windows { 3.0 } else { 4.0 }))
                .border_1()
                .border_color(tokens::control_border)
                .bg(move || theme().secondary)
                .items_center()
                .justify_center()
                .text_color(move || theme().background.opacity(0.0))
                .transition_colors()
                .duration(move || motion::ms(FAST))
                .checked(|s| s.bg(move || theme().primary).border_color(move || theme().primary).text_color(move || theme().primary_foreground))
        })
        .indicator(icon(IconName::Check, IconSize::Sm))
        .child(text(label).text_size(tokens::body_size()))
}
