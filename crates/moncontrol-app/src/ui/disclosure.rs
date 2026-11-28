//! Disclosures on `nsh_base::Collapsible`: content that shows only while it is open, revealed by
//! a clipped height that springs open and shut (response `BASE`, critically damped; at once under
//! reduced motion, which `Collapsible` reads itself). While closed the region is hidden from
//! assistive technologies and takes no presses.
//!
//! - [`switch_disclosure`]: a switch row whose child rows exist only while its setting is on
//!   (the OSD hides them while the parent is off). The switch's checked state is what screen
//!   readers hear; it is the open state.
//! - [`disclosure`]: a header the user opens and closes (a chevron that turns), its expanded
//!   state exposed on the header button; the caller owns the open state (and may persist it).

use super::form::{divided, FormItem};
use super::icon::{icon, IconName, IconSize};
use super::motion::{self, BASE, INSTANT};
use super::tokens::{self, H_SM, S1, S2, S3};
use nsh_base::{collapsible, theme, CollapsibleElement};
use nsh_core::element::Spring;
use nsh_core::prelude::*;
use nsh_core::AccessibilityState;

/// The reveal's spring: a `BASE` response, critically damped (a height must not overshoot).
fn reveal() -> Spring {
    Spring::new(BASE)
}

/// A switch row (`row`, whose switch writes the setting) with `content` rows below it that are in
/// the tree only while `open` (the setting is on). Each child row draws the card's inset divider
/// above it, so the disclosure is one item of a `form_card`.
pub fn switch_disclosure<T: Into<FormItem>>(
    row: impl IntoElement,
    open: impl Fn() -> bool + 'static,
    content: impl IntoIterator<Item = T>,
) -> CollapsibleElement {
    // Rows get the card's divider; revealed content (a Custom-only field) draws its own.
    let rows: Vec<AnyElement> = content
        .into_iter()
        .map(|r| match r.into() {
            FormItem::Row(r) => divided(r).into_element(),
            FormItem::Revealed(r) => r,
        })
        .collect();
    collapsible()
        .open(Prop::bind(open))
        .reveal(true)
        .reveal_spring(Some(reveal()))
        // Content mounted after the first render does not pick up the page's inherited text
        // color, so the region states it.
        .content(view().text_color(move || theme().foreground).children(rows))
        .child(row)
}

/// A group the user expands and collapses, headed like a group title (`form::group_title`'s type
/// and inset, no fill at rest) with a small chevron at the end of the title row that points right
/// while closed and down while open, turning in `BASE`, as macOS's disclosure groups do. Hover
/// brings a faint wash; the keyboard focus shows the ring. `content` (usually a `form_card`)
/// follows it. `open` is the caller's; `on_toggle` gets the state asked for.
/// Space / Return on the focused header toggle it; screen readers hear its expanded state.
pub fn disclosure(
    title: impl Fn() -> SharedString + 'static,
    open: impl Fn() -> bool + Copy + 'static,
    on_toggle: impl Fn(bool) + 'static,
    content: impl IntoElement,
) -> CollapsibleElement {
    // A pressable view in the button role (not `nsh_base::button`, whose root owns its
    // accessibility state): it says its expanded state, as `Collapsible` asks of its trigger.
    let title = std::rc::Rc::new(title);
    let name = title.clone();
    let header = view()
        .role(AccessibilityRole::Button)
        .label(move || name())
        .accessibility_state(move || AccessibilityState { expanded: Some(open()), ..AccessibilityState::default() })
        .on_press(move || on_toggle(!open()))
        .flex_row()
        .items_center()
        .gap(px(S2))
        .min_h(px(H_SM))
        .px(px(S3))
        .rounded(tokens::radius)
        .transition_colors()
        .duration(INSTANT)
        .ease_out()
        .hover(|s| s.bg(move || theme().foreground.opacity(0.04)))
        .active(|s| s.bg(move || theme().foreground.opacity(0.08)))
        .focus_visible(tokens::focus_ring)
        .child(
            text(move || title())
                .flex_1()
                .min_w(px(0.0))
                .text_size(tokens::body_size())
                .font_weight(FontWeight::MEDIUM)
                .number_of_lines(2),
        )
        .child(
            icon(IconName::ChevronRight, IconSize::Sm)
                .text_color(move || theme().muted_foreground)
                .rotate(move || deg(if open() { 90.0 } else { 0.0 }))
                .transition_transform()
                .duration(move || motion::ms(BASE))
                .ease_in_out(),
        );
    collapsible()
        .open(Prop::bind(open))
        .reveal(true)
        .reveal_spring(Some(reveal()))
        .content(view().pt(px(S1)).text_color(move || theme().foreground).child(content))
        .child(header)
}
