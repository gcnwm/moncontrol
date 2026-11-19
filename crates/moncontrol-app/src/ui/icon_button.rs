//! `IconButton`: square, icon-only, its `label` both the accessibility name and the tooltip.

use super::button::{ink, pressable, Size, Variant};
use super::icon::{icon, IconName, IconSize};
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
        .rounded(move || tokens::radius())
        .text_color(move || ink(variant))
        .child(icon(name, isize));
    view().tooltip(hint(label)).child(pressable(el, variant, PRESS_ICON))
}
