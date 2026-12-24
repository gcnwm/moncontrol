//! `FormGroup`: the grouped form of the settings pages, as macOS System Settings and Windows
//! Settings draw it: an optional group title, one card whose rows are divided by an inset
//! hairline (drawn once, by each row after the first), and an optional footer note under it.
//! Title and footer sit on the rows' content spine (`S3` inside the card).

use super::motion::INSTANT;
use super::tokens::{self, FACT_MIN_W, S0, S1, S2, S3};
use nsh_base::{button, theme};
use nsh_core::prelude::*;

/// Reactive interface text.
pub type TextFn = Box<dyn Fn() -> SharedString>;

/// Wrap a text closure.
pub fn txt(f: impl Fn() -> SharedString + 'static) -> TextFn {
    Box::new(f)
}

/// A group title line (a screen-reader header).
pub fn group_title(title: impl Fn() -> SharedString + 'static) -> Text {
    text(title)
        .px(px(S3))
        .text_size(tokens::body_size())
        .font_weight(FontWeight::MEDIUM)
        .role(AccessibilityRole::Header)
}

/// A footer note under a card: a short explanation for the whole group.
pub fn group_footer(note: impl Fn() -> SharedString + 'static) -> Text {
    text(note).px(px(S3)).text_size(tokens::caption_size()).text_color(move || theme().muted_foreground)
}

/// One item of a card: a row the card divides from the one before, or content that comes and
/// goes (a field shown only for "Custom") and so draws its own divider with [`divided`].
pub enum FormItem {
    Row(AnyElement),
    Revealed(AnyElement),
}

impl From<AnyElement> for FormItem {
    fn from(e: AnyElement) -> Self {
        FormItem::Row(e)
    }
}

/// A row with the card's divider above it (for content a card shows only at times).
pub fn divided(row: impl IntoElement) -> View {
    view().border_t(tokens::separator_width()).border_color(move || theme().border).child(row)
}

/// The card holding a group's rows.
pub fn form_card<T: Into<FormItem>>(rows: impl IntoIterator<Item = T>) -> View {
    view()
        .px(px(S3))
        .rounded(tokens::radius_lg)
        .border(tokens::separator_width())
        .border_color(tokens::card_stroke)
        .bg(tokens::card_fill)
        .children(rows.into_iter().enumerate().map(|(i, row)| match row.into() {
            FormItem::Row(row) if i > 0 => divided(row).into_element(),
            FormItem::Row(row) | FormItem::Revealed(row) => row,
        }))
}

/// A whole group: title (optional), card, footer (optional).
pub fn form_group<T: Into<FormItem>>(title: Option<TextFn>, rows: impl IntoIterator<Item = T>, footer: Option<TextFn>) -> View {
    view()
        .gap(px(S2))
        .child(title.map(group_title))
        .child(
            view()
                .gap(px(S1))
                .child(form_card(rows))
                .child(footer.map(group_footer)),
        )
}

/// A page of groups, spaced as separate sections.
pub fn form_page(groups: impl IntoIterator<Item = AnyElement>) -> View {
    view().gap(px(tokens::S6)).children(groups)
}

/// A row of short facts, evenly spaced on the card's content spine; those that don't fit (larger
/// text) take the next line.
pub fn facts(items: impl IntoIterator<Item = AnyElement>) -> View {
    view()
        .flex_row()
        .flex_wrap()
        .gap(px(S3))
        .py(px(S2))
        .children(items.into_iter().map(|item| view().flex_1().min_w(tokens::with_text(FACT_MIN_W)).child(item).into_element()))
}

/// One fact: its name in a caption over its value. With `on_press` it is a button named
/// `label, value` that opens where the value comes from.
pub fn fact(label: impl Fn() -> SharedString + 'static, value: impl Fn() -> SharedString + 'static, on_press: Option<Box<dyn Fn()>>) -> AnyElement {
    let (label, value) = (std::rc::Rc::new(label), std::rc::Rc::new(value));
    let name = {
        let (label, value) = (label.clone(), value.clone());
        move || SharedString::from(format!("{}, {}", label(), value()))
    };
    let lines = view()
        .gap(px(S0))
        .child(text(move || label()).text_size(tokens::caption_size()).text_color(move || theme().muted_foreground).number_of_lines(2))
        .child(text(move || value()).text_size(tokens::body_size()).tabular_nums().number_of_lines(2));
    let Some(on_press) = on_press else {
        return lines.py(px(S1)).into_element();
    };
    button()
        .accessibility_label(Prop::bind(move || Some(name())))
        .on_press(move |_: &()| on_press())
        .py(px(S1))
        // The wash reaches past the text, which stays on the card's content spine.
        .mx(px(-S2))
        .px(px(S2))
        .rounded(tokens::radius)
        .transition_colors()
        .duration(INSTANT)
        .ease_out()
        .hover(|s| s.bg(move || theme().foreground.opacity(0.04)))
        .active(|s| s.bg(move || theme().foreground.opacity(0.08)))
        .focus_visible(tokens::focus_ring)
        .child(lines)
        .into_element()
}
