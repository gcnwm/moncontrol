//! `Select`: one choice from a list, on the same popup surface as `Menu` and `Popover`.

use super::button::{Variant, pressable};
use super::icon::{IconName, IconSize, icon};
use super::motion::PRESS;
use super::motion::{self as m, BASE, D2, SLOW};
use super::tokens::{self, H_MD, H_SM, OPTION_H, POPUP_MIN_W, S1, S2};
use nsh_base::{SelectEntry, SelectItem, select, theme};
use nsh_core::element::StyleRefinement;
use nsh_core::prelude::*;
use nsh_core::{GlassEffect, platform::Os};

#[derive(Clone, PartialEq)]
pub struct Choice {
    pub value: SharedString,
    pub title: SharedString,
    pub disabled: bool,
}

/// The popup surface shared by select, menu and popover.
pub fn popup_surface(s: StyleRefinement) -> StyleRefinement {
    let s = if matches!(os(), Os::MacOs | Os::Windows) {
        s.glass_effect(GlassEffect::Regular).backdrop_blur(px(tokens::BLUR))
    } else {
        s
    };
    s.p(px(S1))
        .min_w(px(POPUP_MIN_W))
        .rounded(tokens::radius_lg())
        .border(tokens::separator_width())
        .border_color(move || theme().border)
        .bg(tokens::material_fill)
        .shadow_lg()
        .transition_opacity()
        .transition_transform()
        .duration(m::ms(SLOW))
        .ease_out()
}

// Every argument varies by meaning (items, value, display, name, variant, size, state,
// event); a builder would only rename them.
#[allow(clippy::too_many_arguments)]
pub fn choice_select(
    items: impl Fn() -> Vec<Choice> + 'static,
    value: impl Fn() -> Option<SharedString> + 'static,
    display: impl Fn() -> SharedString + 'static,
    label: impl Fn() -> SharedString + 'static,
    variant: Variant,
    small: bool,
    disabled: impl Into<Prop<bool>>,
    on_change: impl Fn(SharedString) + 'static,
) -> nsh_base::SelectElement {
    let h = if small { H_SM } else { H_MD };
    let trigger = pressable(
        nsh_base::button()
            .min_h(px(h))
            .px(px(S2))
            .flex_row()
            .items_center()
            .gap(px(S1))
            .rounded(tokens::radius)
            .when(variant == Variant::Outline, |b| b.border_1().border_color(move || theme().input))
            .child(text(display).text_size(tokens::body_size()).number_of_lines(1))
            .child(icon(IconName::ChevronDown, IconSize::Sm).text_color(move || theme().muted_foreground)),
        variant,
        PRESS,
    );
    select()
        .self_start()
        .items(Prop::bind(move || {
            items().into_iter().map(|c| SelectItem::new(c.value, c.title).disabled(c.disabled)).collect()
        }))
        .value(Prop::bind(move || value().into()))
        .disabled(disabled.into())
        .accessibility_label(Prop::bind(move || Some(label())))
        .on_change(move |v: &Option<SharedString>| {
            if let Some(v) = v {
                on_change(v.clone())
            }
        })
        .offset(px(S1))
        .popup_style(popup_surface)
        // Grows out of the trigger sliding 8pt, `SLOW`; leaves faster, `BASE`.
        .popup_starting_style(|s| s.opacity(0.0).translate_y(px(-D2)).scale(0.97))
        .popup_ending_style(|s| s.opacity(0.0).scale(0.97).duration(m::ms(BASE)).ease_in())
        .item_class(item_class())
        .render_item(|item: &SelectEntry| {
            view()
                .min_h(px(OPTION_H))
                .px(px(S2))
                .justify_center()
                .child(text(item.title.clone()).text_size(tokens::body_size()).number_of_lines(1))
        })
        .trigger(trigger)
}

/// The highlighted option takes the platform accent (classes reach the theme's named tokens).
fn item_class() -> &'static str {
    match os() {
        Os::MacOs => {
            "rounded-md focus:bg-accent-mac focus:text-accent-mac-foreground selected:font-medium disabled:opacity-50"
        }
        Os::Windows => "rounded-sm focus:bg-accent selected:font-medium disabled:opacity-50",
        _ => "rounded-md focus:bg-primary focus:text-primary-foreground selected:font-medium disabled:opacity-50",
    }
}
