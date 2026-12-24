//! `Segmented`: a few exclusive options with one selection block sliding between them
//! (`tabs` indicator, `BASE` ease-in-out). Arrow keys move within the group. Callers name the
//! group (`accessibility_label`) with the setting it changes.

use super::motion::{self, BASE, INSTANT};
use super::tokens::{self, H_XS, S0, S2};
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
) -> nsh_base::TabsElement {
    tabs()
        .flex_row()
        .self_start()
        .p(px(S0))
        .gap(px(S0))
        .rounded(tokens::radius)
        .bg(move || theme().muted)
        .border(tokens::separator_width())
        .border_color(tokens::control_border)
        .indicator_style(|s| {
            s.top(px(S0))
                .bottom(px(S0))
                .rounded(tokens::radius_inset)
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
                .min_h(px(H_XS))
                .px(px(S2))
                .justify_center()
                .rounded(tokens::radius_inset)
                .transition_colors()
                .duration(INSTANT)
                .hover(|s| s.bg(move || theme().foreground.opacity(0.05)))
                .active(|s| s.bg(move || theme().foreground.opacity(0.1)))
                .focus_visible(tokens::focus_ring)
                .disabled_style(|s| s.opacity(0.5))
                .child(
                    text(label)
                        .text_size(tokens::caption_size())
                        .text_color(move || if is() { theme().foreground } else { theme().muted_foreground }),
                )
        }))
}

/// Whether `labels` fit a segmented control in a row's control lane; longer sets use a select.
pub fn fits(labels: &[String]) -> bool {
    labels.len() <= 3 && labels.iter().map(|l| l.chars().count() + 2).sum::<usize>() <= 30
}
