//! `Button`: the app's one text button. Variants by meaning, two sizes, layered feedback (hover
//! wash `INSTANT`, press scale 0.97 on the soft settle, focus ring), no hover or press when
//! disabled.

use super::icon::{IconName, IconSize, icon};
use super::motion::{self, FAST, INSTANT, PRESS};
use super::tokens::{self, H_MD, H_SM, S1, S2, S3};
use nsh_base::{button, theme};
use nsh_core::prelude::*;

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum Variant {
    Primary,
    #[default]
    Secondary,
    Ghost,
    Outline,
    Danger,
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum Size {
    Sm,
    #[default]
    Md,
}

pub(crate) fn fill(variant: Variant) -> AdaptiveColor {
    let t = theme();
    match variant {
        Variant::Primary => tokens::accent(),
        Variant::Secondary => t.secondary,
        Variant::Ghost => t.background.opacity(0.0),
        Variant::Outline => t.secondary,
        Variant::Danger => tokens::danger(),
    }
}

pub(crate) fn ink(variant: Variant) -> AdaptiveColor {
    let t = theme();
    match variant {
        Variant::Primary => tokens::accent_foreground(),
        Variant::Danger => t.primary_foreground,
        Variant::Secondary => t.secondary_foreground,
        Variant::Ghost | Variant::Outline => t.foreground,
    }
}

/// The hover / pressed wash on top of the fill.
pub(crate) fn wash(variant: Variant, pressed: bool) -> AdaptiveColor {
    let t = theme();
    match variant {
        Variant::Primary => tokens::accent().opacity(if pressed { 0.8 } else { 0.9 }),
        Variant::Danger => tokens::danger().opacity(if pressed { 0.8 } else { 0.9 }),
        Variant::Secondary | Variant::Ghost | Variant::Outline => {
            if pressed {
                t.foreground.opacity(0.12)
            } else {
                t.accent
            }
        }
    }
}

/// Shared pressable look of a component root: wash, press scale, focus ring, disabled.
pub(crate) fn pressable<E: ComponentBuilder>(el: E, variant: Variant, scale: f32) -> E {
    el.bg(move || fill(variant))
        .transition_colors()
        .duration(INSTANT)
        .ease_out()
        .hover(move |s| s.bg(move || wash(variant, false)))
        .active(move |s| {
            let s = s.bg(move || wash(variant, true));
            if motion::reduced() {
                s
            } else {
                s.scale(scale).transition_transform().duration(FAST).ease_bezier(0.22, 1.0, 0.36, 1.0)
            }
        })
        .focus_visible(tokens::focus_ring)
        .disabled_style(move |s| s.opacity(0.5).bg(move || fill(variant)).scale(1.0))
}

/// A text button. `label` may be a closure (follows the language).
pub fn btn(
    label: impl IntoReactive<SharedString>,
    variant: Variant,
    size: Size,
    on_press: impl Fn() + 'static,
) -> nsh_base::ButtonElement {
    btn_with(label, variant, size, None, false, on_press)
}

pub fn btn_with(
    label: impl IntoReactive<SharedString>,
    variant: Variant,
    size: Size,
    leading: Option<IconName>,
    disabled: impl Into<Prop<bool>>,
    on_press: impl Fn() + 'static,
) -> nsh_base::ButtonElement {
    // One size sets height, padding, icon and the icon/label gap together.
    let (h, px_, text_size, gap) = match size {
        Size::Sm => (H_SM, S2, IconSize::Sm, S1),
        Size::Md => (H_MD, S3, IconSize::Md, S2),
    };
    let el = button()
        .disabled(disabled.into())
        .on_press(move |_: &()| on_press())
        .min_h(px(h))
        .px(px(px_))
        .flex_row()
        .items_center()
        .justify_center()
        .gap(px(gap))
        .rounded(tokens::radius)
        .text_color(move || ink(variant))
        .when(matches!(variant, Variant::Secondary | Variant::Outline), |b| {
            b.border(tokens::separator_width()).border_color(tokens::control_border).shadow_2xs()
        })
        .child(leading.map(|i| icon(i, text_size)))
        .child(text(label).text_size(tokens::body_size()).font_weight(FontWeight::MEDIUM).number_of_lines(1));
    pressable(el, variant, PRESS)
}
