//! `NumberField`: a small numeric field with step buttons (`NumberInput`): Up / Down step by
//! one, Page Up / Page Down by ten; values are held to `min` / `max` when the field is left.

use super::icon::{IconName, IconSize, icon};
use super::tokens::{self, H_SM, H_XS, S1, S2};
use nsh_base::{number_input, theme};
use nsh_core::prelude::*;

/// Width of a two-digit field with its buttons.
pub const NUMBER_W: f32 = 72.0;

pub fn number_field(
    value: impl Fn() -> i32 + 'static,
    min: i32,
    max: i32,
    label: impl Fn() -> SharedString + 'static,
    disabled: impl Into<Prop<bool>>,
    on_change: impl Fn(i32) + 'static,
) -> nsh_base::NumberInputElement {
    let step_btn =
        |name: IconName| view().size(px(H_XS)).items_center().justify_center().child(icon(name, IconSize::Sm));
    number_input()
        .value(Prop::bind(move || Some(f64::from(value()))))
        .min(Some(f64::from(min)))
        .max(Some(f64::from(max)))
        .step(1.0)
        .disabled(disabled.into())
        .accessibility_label(Prop::bind(move || Some(label())))
        .controls_right(true)
        .on_change(move |v: &Option<f64>| {
            if let Some(v) = v {
                on_change((v.round() as i32).clamp(min, max));
            }
        })
        .flex_row()
        .items_center()
        .gap(px(S1))
        .w(tokens::with_text(NUMBER_W))
        .min_h(px(H_SM))
        .pl(px(S2))
        .rounded(tokens::radius)
        .border(tokens::separator_width())
        .border_color(move || theme().input)
        .bg(move || theme().secondary)
        .focus_visible(tokens::focus_ring)
        .disabled_style(|s| s.opacity(0.5))
        .input_style(|s| {
            s.flex_1()
                .min_w(px(0.0))
                .text_size(tokens::body_size())
                .tabular_nums()
                .text_color(move || theme().foreground)
        })
        .controls_style(|s| s.flex_row().items_center())
        // The step buttons' hover / press wash, by class (their parts take no refinements).
        .increment_button_class("rounded-sm hover:bg-accent active:bg-accent disabled:opacity-50")
        .decrement_button_class("rounded-sm hover:bg-accent active:bg-accent disabled:opacity-50")
        .increment_button(step_btn(IconName::ArrowUp))
        .decrement_button(step_btn(IconName::ArrowDown))
}
