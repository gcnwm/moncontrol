//! Sidebar navigation: destinations as `Tabs` (arrow keys move through them, one selection fill
//! slides to the chosen one, `BASE` ease-in-out), with non-interactive section titles between
//! them. Selection is the item's own fill, never a leading-edge bar (DESIGN.md, "Platform tokens").
//! Destinations outside the list (the bottom bar's Preferences gear) are [`nav_button`]s.

use super::form::TextFn;
use super::icon::{IconName, IconSize, icon};
use super::motion::{self, BASE, FAST, INSTANT, PRESS_ICON};
use super::tokens::{self, H_MD, S0, S1, S2};
use super::tooltip::hint;
use nsh_base::{button, tab, tabs, theme};
use nsh_core::prelude::*;

pub enum NavEntry<P> {
    /// A section title ("Monitor").
    Section(TextFn),
    /// Room between sections that have no title.
    Spacer,
    /// A destination.
    Item { page: P, id: &'static str, icon: IconName, label: TextFn },
}

pub fn nav<P: Copy + PartialEq + 'static>(
    entries: Vec<NavEntry<P>>,
    selected: impl Fn() -> P + Copy + 'static,
    on_select: impl Fn(P) + Copy + 'static,
) -> impl IntoElement {
    tabs()
        .gap(px(S0))
        .indicator_style(|s| {
            s.left(px(0.0))
                .right(px(0.0))
                .rounded(tokens::radius)
                .bg(move || theme().sidebar_accent)
                .transition_transform()
                .duration(move || motion::ms(BASE))
                .ease_in_out()
        })
        .children(entries.into_iter().map(move |e| {
            match e {
                NavEntry::Spacer => view().h(px(S2)).accessibility_elements_hidden(true).into_element(),
                NavEntry::Section(title) => text(title)
                    .pt(px(S2))
                    .pb(px(S1))
                    .px(px(S2))
                    .text_size(tokens::caption_size())
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(move || theme().muted_foreground)
                    .role(AccessibilityRole::Header)
                    .into_element(),
                NavEntry::Item { page, id, icon: ic, label } => {
                    let label = std::rc::Rc::new(label);
                    let a11y = label.clone();
                    let is = move || selected() == page;
                    tab()
                        .test_id(&format!("nav-{id}"))
                        .selected(is)
                        .on_press(move |_: &()| on_select(page))
                        .accessibility_label(Prop::bind(move || Some(a11y())))
                        .flex_row()
                        .items_center()
                        .gap(px(S2))
                        .min_h(px(H_MD))
                        .py(px(S1))
                        .px(px(S2))
                        .rounded(tokens::radius)
                        .transition_colors()
                        .duration(INSTANT)
                        .hover(|s| s.bg(move || theme().sidebar_accent.opacity(0.5)))
                        .active(|s| s.bg(move || theme().sidebar_accent))
                        .focus_visible(tokens::focus_ring)
                        .text_color(move || theme().sidebar_foreground)
                        .child(icon(ic, IconSize::Md).text_color(tokens::accent))
                        .child(
                            text(move || label())
                                .flex_1()
                                .min_w(px(0.0))
                                .number_of_lines(2)
                                .text_size(tokens::body_size())
                                .font_weight(FontWeight::MEDIUM),
                        )
                        .into_element()
                }
            }
        }))
}

/// A destination as an icon-only button in the sidebar's bottom bar (Preferences' gear, the
/// gallery's grid): square at the control height, its `label` the accessibility name and the
/// tooltip, selected (the sidebar's selection fill, announced as selected) while its page is
/// shown. Test id `nav-{id}`.
pub fn nav_button(
    id: &'static str,
    name: IconName,
    label: impl Fn() -> SharedString + Clone + 'static,
    selected: impl Fn() -> bool + Copy + 'static,
    on_press: impl Fn() + 'static,
) -> View {
    let el = button()
        .test_id(&format!("nav-{id}"))
        .selected(selected)
        .accessibility_label(Prop::bind({
            let label = label.clone();
            move || Some(label())
        }))
        .on_press(move |_: &()| on_press())
        .size(px(H_MD))
        .items_center()
        .justify_center()
        .rounded(tokens::radius)
        .text_color(move || theme().sidebar_foreground)
        .transition_colors()
        .duration(INSTANT)
        .hover(|s| s.bg(move || theme().sidebar_accent.opacity(0.5)))
        .active(|s| {
            let s = s.bg(move || theme().sidebar_accent);
            if motion::reduced() {
                s
            } else {
                s.scale(PRESS_ICON).transition_transform().duration(FAST).ease_bezier(0.22, 1.0, 0.36, 1.0)
            }
        })
        .selected_style(|s| s.bg(move || theme().sidebar_accent))
        .focus_visible(tokens::focus_ring)
        .child(
            icon(name, IconSize::Md)
                .text_color(move || if selected() { tokens::accent() } else { theme().muted_foreground }),
        );
    view().tooltip(hint(label)).child(el)
}
