//! `Segmented`: a few exclusive options with one selection block sliding between them
//! (`tabs` indicator, `BASE` ease-in-out). Arrow keys move within the group.

use super::motion::{self, BASE, INSTANT};
use super::tokens::{self, H_SM};
use nsh_base::{tab, tabs, theme};
use nsh_core::prelude::*;

pub struct SegOption {
    pub value: i32,
    pub label: Box<dyn Fn() -> SharedString>,
}

pub fn segmented(
    options: Vec<SegOption>,
    selected: impl Fn() -> i32 + Copy + 'static,
    disabled: impl Fn() -> bool + Copy + 'static,
    on_select: impl Fn(i32) + Copy + 'static,
) -> impl IntoElement {
    tabs()
        .flex_row()
        .self_start()
        .p(px(2.0))
        .gap(px(2.0))
        .rounded(move || tokens::radius())
        .bg(move || theme().muted)
        .border(tokens::separator_width())
        .border_color(tokens::control_border)
        .indicator_style(|s| {
            s.top(px(2.0))
                .bottom(px(2.0))
                .rounded(move || px((tokens::radius().0 - 2.0).max(0.0)))
                .bg(tokens::selected_control)
                .shadow_sm()
                .transition_transform()
                .duration(move || motion::ms(BASE))
                .ease_in_out()
        })
        .children(options.into_iter().map(move |o| {
            let value = o.value;
            let label = o.label;
            let is = move || selected() == value;
            tab()
                .selected(is)
                .disabled(Prop::bind(disabled))
                .on_press(move |_: &()| on_select(value))
                .h(px(H_SM - 4.0))
                .px(px(10.0))
                .justify_center()
                .rounded(move || px((tokens::radius().0 - 2.0).max(0.0)))
                .transition_colors()
                .duration(INSTANT)
                .hover(|s| s.bg(move || theme().foreground.opacity(0.05)))
                .active(|s| s.bg(move || theme().foreground.opacity(0.1)))
                .focus_visible(|s| s.outline(px(2.0)).outline_color(move || theme().ring))
                .disabled_style(|s| s.opacity(0.5))
                .child(text(move || label()).text_xs().text_color(move || {
                    if is() { theme().foreground } else { theme().muted_foreground }
                }))
        }))
}
