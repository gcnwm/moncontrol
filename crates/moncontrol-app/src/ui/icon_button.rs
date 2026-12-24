//! `IconButton`: square, icon-only, its `label` both the accessibility name and the tooltip.

use super::button::{Size, Variant, ink, pressable};
use super::icon::{IconName, IconSize, icon};
use super::motion::PRESS_ICON;
use super::tokens::{self, H_MD, H_SM};
use super::tooltip::hint;
use nsh_base::button;
use nsh_core::prelude::*;

/// An icon-only button in a wrapper that carries its tooltip (the hint is the wrapper's, as
/// `tooltip` belongs to plain views).
pub fn icon_btn(
    name: IconName,
    label: impl Fn() -> SharedString + Clone + 'static,
    variant: Variant,
    size: Size,
    disabled: impl Into<Prop<bool>>,
    on_press: impl Fn() + 'static,
) -> View {
    icon_btn_ref(name, label, variant, size, disabled, None, on_press)
}

/// [`icon_btn`] with `handle` on the button, for a caller that moves the focus to it.
pub fn icon_btn_ref(
    name: IconName,
    label: impl Fn() -> SharedString + Clone + 'static,
    variant: Variant,
    size: Size,
    disabled: impl Into<Prop<bool>>,
    handle: Option<&ElementRef>,
    on_press: impl Fn() + 'static,
) -> View {
    let (side, isize) = match size {
        Size::Sm => (H_SM, IconSize::Sm),
        Size::Md => (H_MD, IconSize::Md),
    };
    let el = button()
        .disabled(disabled.into())
        .accessibility_label(Prop::bind({
            let label = label.clone();
            move || Some(label())
        }))
        .on_press(move |_: &()| on_press())
        .size(px(side))
        .items_center()
        .justify_center()
        .rounded(tokens::radius)
        .text_color(move || ink(variant))
        .child(icon(name, isize));
    let el = match handle {
        Some(handle) => el.element_ref(handle),
        None => el,
    };
    view().tooltip(hint(label)).child(pressable(el, variant, PRESS_ICON))
}
