//! `IconChoice`: one of a few pictured options (the crosshair's eight icons), as a `RadioGroup`:
//! one keyboard stop whose arrow keys move and choose; each option is a square of the control
//! height, its icon one step smaller; the chosen square takes the selected fill, `BASE`.

use super::icon::{icon, IconName, IconSize};
use super::motion::{self, BASE, INSTANT};
use super::tokens::{self, H_SM, S1};
use nsh_base::{radio, radio_group, theme};
use nsh_core::prelude::*;

pub struct IconOption {
    pub value: i32,
    pub icon: IconName,
    /// What screen readers say, and the tooltip.
    pub label: Box<dyn Fn() -> SharedString>,
}

pub fn icon_choice(
    options: Vec<IconOption>,
    selected: impl Fn() -> i32 + Copy + 'static,
    disabled: impl Fn() -> bool + Copy + 'static,
    on_select: impl Fn(i32) + Copy + 'static,
) -> nsh_base::RadioGroupElement {
    radio_group()
        .flex_row()
        .flex_wrap()
        .gap(px(S1))
        .children(options.into_iter().map(move |o| {
            let value = o.value;
            let label = std::rc::Rc::new(o.label);
            let a11y = label.clone();
            let is = move || selected() == value;
            view().tooltip(super::tooltip::hint(move || label())).child(
                radio()
                    .checked(Prop::bind(is))
                    .disabled(Prop::bind(disabled))
                    .accessibility_label(Prop::bind(move || Some(a11y())))
                    .on_change(move |_: &bool| on_select(value))
                    .size(px(H_SM))
                    .items_center()
                    .justify_center()
                    .rounded(tokens::radius)
                    .border(tokens::separator_width())
                    .border_color(move || theme().background.opacity(0.0))
                    .text_color(move || theme().muted_foreground)
                    .transition_colors()
                    .duration(move || motion::ms(BASE))
                    .ease_in_out()
                    .hover(|s| s.bg(move || theme().accent).duration(INSTANT))
                    .active(|s| s.bg(move || theme().foreground.opacity(0.12)))
                    .focus_visible(tokens::focus_ring)
                    .checked_style(|s| {
                        s.bg(tokens::selected_control).border_color(tokens::control_border).text_color(move || theme().foreground).shadow_sm()
                    })
                    .disabled_style(|s| s.opacity(0.5))
                    .child(icon(o.icon, IconSize::Sm)),
            )
        }))
}
