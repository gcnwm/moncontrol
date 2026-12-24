//! `Menu`: commands behind a visible trigger (`nsh_base::menu`), on the popup surface shared with
//! `Select`; it grows from the trigger sliding 8pt (`SLOW`) and leaves in `BASE`. Nested items
//! belong in a `Submenu`, never inline.

use super::form::TextFn;
use super::icon::{IconName, IconSize, icon};
use super::motion::{self as m, BASE, D2, INSTANT};
use super::select::popup_surface;
use super::tokens::{self, H_SM, OPTION_H, S1, S2};
use nsh_base::{menu, menu_item, menu_separator, theme};
use nsh_core::prelude::*;

pub enum MenuEntry {
    Action { label: TextFn, destructive: bool, on_select: Box<dyn Fn()> },
    Separator,
}

/// An icon-only "more" trigger (`label` is its name and tooltip) opening `entries`.
pub fn more_menu(label: impl Fn() -> SharedString + Clone + 'static, entries: Vec<MenuEntry>) -> View {
    // The menu's trigger owns the press; its look is a ghost icon button's.
    let trigger = view()
        .label({
            let label = label.clone();
            move || label()
        })
        .size(px(H_SM))
        .items_center()
        .justify_center()
        .rounded(tokens::radius)
        .text_color(move || theme().foreground)
        .transition_colors()
        .duration(INSTANT)
        .hover(|s| s.bg(move || theme().accent))
        .active(|s| s.bg(move || theme().foreground.opacity(0.12)))
        .child(icon(IconName::More, IconSize::Sm));
    view().tooltip(super::tooltip::hint(label)).child(
        menu()
            .offset(px(S1))
            .popup_style(popup_surface)
            .popup_starting_style(|s| s.opacity(0.0).translate_y(px(-D2)).scale(0.97))
            .popup_ending_style(|s| s.opacity(0.0).scale(0.97).duration(m::ms(BASE)).ease_in())
            .trigger(trigger)
            .children(entries.into_iter().map(|e| {
                match e {
                    MenuEntry::Separator => menu_separator()
                        .h(tokens::separator_width())
                        .my(px(S1))
                        .bg(move || theme().border)
                        .into_element(),
                    MenuEntry::Action { label, destructive, on_select } => menu_item()
                        .on_select(move |_: &()| on_select())
                        .min_h(px(OPTION_H))
                        .px(px(S2))
                        .justify_center()
                        .rounded(tokens::radius)
                        .text_color(move || if destructive { tokens::danger() } else { theme().popover_foreground })
                        // The pointer moves the focus as the arrow keys do, so one style shows both.
                        .focus(|s| s.bg(tokens::menu_highlight).text_color(tokens::menu_highlight_foreground))
                        .active(|s| s.opacity(0.8))
                        .child(text(label).text_size(tokens::body_size()))
                        .into_element(),
                }
            })),
    )
}
