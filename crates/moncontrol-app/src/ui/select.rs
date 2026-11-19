//! `Select`: one choice from a list, on the same popup surface as `Menu` and `Popover`.

use super::button::{pressable, Variant};
use super::icon::{icon, IconName, IconSize};
use super::motion::PRESS;
use super::tokens::{self, H_MD, H_SM, S2};
use nsh_base::{select, theme, SelectEntry, SelectItem};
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
    let s = if matches!(os(), Os::MacOs | Os::Windows) { s.glass_effect(GlassEffect::Regular).backdrop_blur(px(24.0)) } else { s };
    s.p(px(4.0))
        .min_w(px(160.0))
        .rounded(tokens::radius_lg())
        .border(tokens::separator_width())
        .border_color(move || theme().border)
        .bg(tokens::material_fill)
        .shadow_lg()
}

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
            .h(px(h))
            .px(px(S2))
            .flex_row()
            .items_center()
            .gap(px(4.0))
            .rounded(move || tokens::radius())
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
        .offset(px(4.0))
        .popup_style(popup_surface)
        .item_class("rounded-md focus:bg-primary focus:text-primary-foreground selected:font-medium disabled:opacity-50")
        .render_item(|item: &SelectEntry| {
            view()
                .h(px(28.0))
                .px(px(S2))
                .justify_center()
                .child(text(item.title.clone()).text_size(tokens::body_size()).number_of_lines(1))
        })
        .trigger(trigger)
}
