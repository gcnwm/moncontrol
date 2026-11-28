//! A slider's value readout, editable: the number is a button; a click, Return or Space turns it
//! into a text field of the same box. Enter or leaving the field commits, Escape cancels, and a
//! typed number is held to the range. The field takes its place at once (DESIGN.md, "Value
//! entry").

use super::busy::fade;
use super::button::{pressable, Variant};
use super::layout::spinner_when;
use super::motion::PRESS;
use super::tokens::{self, H_XS, S1, VALUE_W};
use nsh_base::{button, theme};
use nsh_core::element::input;
use nsh_core::keymap::When;
use nsh_core::prelude::*;
use std::rc::Rc;

/// What a typed entry commits (shown units): `None` writes nothing (empty, not an integer, or the
/// current value).
pub fn entry_value(text: &str, min: i32, max: i32, current: i32) -> Option<i32> {
    let v: i32 = text.trim().parse().ok()?;
    let v = v.clamp(min, max);
    (v != current).then_some(v)
}

/// `text` as far as a number goes: digits, and a leading minus where the range has negatives.
fn filtered(text: &str, signed: bool) -> String {
    text.chars().enumerate().filter(|&(i, c)| c.is_ascii_digit() || (signed && i == 0 && c == '-')).map(|(_, c)| c).collect()
}

/// The most characters a number of `min..=max` takes.
fn widest(min: i32, max: i32) -> u32 {
    min.to_string().chars().count().max(max.to_string().chars().count()) as u32
}

/// A value readout of fixed width and line height: the number, and while `busy` (after the delay)
/// a spinner, end-aligned in the same box, fading in as the number fades out. The number is a
/// button that opens a field in the same box. `value`, `min` and `max` are in shown units;
/// `on_commit` hears a typed value that differs from `value`, held to the range.
#[allow(clippy::too_many_arguments)]
pub fn value_readout(
    value: impl Fn() -> i32 + Copy + 'static,
    min: i32,
    max: i32,
    name: impl Fn() -> SharedString + Copy + 'static,
    edit_label: impl Fn() -> SharedString + Copy + 'static,
    disabled: impl Fn() -> bool + Copy + 'static,
    busy: impl Fn() -> bool + Copy + 'static,
    busy_label: impl Fn() -> SharedString + Copy + 'static,
    on_commit: impl Fn(i32) + 'static,
) -> View {
    let spin = fade(busy, 1.0, 0.0);
    let number = fade(busy, 0.0, 1.0);
    let readout = element_ref();
    let editing = signal(false);
    let entry = signal(String::new());
    let correction = stored(None::<Spawned<()>>);
    let signed = min < 0;

    let open = move || {
        if disabled() || editing.get_untracked() {
            return;
        }
        entry.set(value().to_string());
        editing.set(true);
    };
    let end = Rc::new(move |commit: bool, refocus: bool| {
        if !editing.get_untracked() {
            return;
        }
        editing.set(false);
        if refocus {
            readout.focus();
        }
        if commit && let Some(v) = entry_value(&entry.get_untracked(), min, max, untracked(value)) {
            on_commit(v);
        }
    });

    let end_on_escape = end.clone();
    effect(move || {
        if !editing.get() {
            return;
        }
        let end = end_on_escape.clone();
        on_key_with("escape", KeyOptions { when: When::Always, for_focus: true, ..Default::default() }, move |_| end(false, true));
    });

    let readout_button = pressable(
        button()
            .element_ref(&readout)
            .disabled(Prop::bind(disabled))
            .on_press(move |_: &()| open())
            .accessibility_label(Prop::bind(move || Some(edit_label())))
            .w_full()
            .h_full()
            .px(px(S1))
            .flex_row()
            .items_center()
            .justify_end()
            .rounded(tokens::radius)
            .child(
                text(move || value().to_string())
                    .text_size(tokens::caption_size())
                    .tabular_nums()
                    .text_right()
                    .text_color(move || theme().muted_foreground)
                    .bind_opacity(&number),
            )
            .child(
                view()
                    .absolute()
                    .inset_0()
                    .flex_row()
                    .items_center()
                    .justify_end()
                    .pr(px(S1))
                    .pointer_events(PointerEvents::None)
                    .bind_opacity(&spin)
                    .child(spinner_when(busy, busy_label)),
            ),
        Variant::Ghost,
        PRESS,
    );

    let shown_readout = view()
        .w_full()
        .h_full()
        .opacity(move || if editing.get() { 0.0_f32 } else { 1.0 })
        .accessibility_elements_hidden(move || editing.get())
        .child(readout_button);

    view().w(px(VALUE_W)).h(px(H_XS)).child(shown_readout).child(when(move || editing.get(), move || {
        let typed = move |typed: &str| {
            let kept = filtered(typed, signed);
            if kept == typed || kept != entry.get_untracked() {
                entry.set(kept);
                return;
            }
            entry.set(typed.to_owned());
            let field = entry;
            correction.replace(Some(spawn(async move { field.set(kept) })));
        };
        tokens::text_field(
            input()
                .absolute()
                .inset_0()
                .px(px(S1))
                .rounded(tokens::radius)
                .text_size(tokens::caption_size())
                .tabular_nums()
                .text_right()
                .text_color(move || theme().foreground),
        )
        .value(move || entry.get())
        .auto_focus(true)
        .select_text_on_focus(true)
        .keyboard_type(KeyboardType::Number)
        .auto_correct(false)
        .max_length(widest(min, max))
        .role(AccessibilityRole::Textbox)
        .label(name)
        .submit_behavior(SubmitBehavior::Submit)
        .on_change(move |t: &str| typed(t))
        .on_submit({
            let end = end.clone();
            move |_: &str| end(true, true)
        })
        .on_blur({
            let end = end.clone();
            move || end(true, false)
        })
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entry_is_clamped_trimmed_and_skipped_when_unchanged() {
        assert_eq!(entry_value("60", 0, 100, 70), Some(60));
        assert_eq!(entry_value(" 60 ", 0, 100, 70), Some(60));
        assert_eq!(entry_value("150", 0, 100, 70), Some(100));
        assert_eq!(entry_value("-5", 0, 100, 70), Some(0));
        assert_eq!(entry_value("70", 0, 100, 70), None);
        assert_eq!(entry_value("150", 0, 100, 100), None);
        assert_eq!(entry_value("", 0, 100, 70), None);
        assert_eq!(entry_value("6x", 0, 100, 70), None);
        assert_eq!(entry_value("99999999999", 0, 100, 70), None);
        assert_eq!(entry_value("-3", -10, 10, 0), Some(-3));
    }

    #[test]
    fn typed_text_keeps_digits_and_a_leading_minus_where_allowed() {
        assert_eq!(filtered("6a0", false), "60");
        assert_eq!(filtered("-6", false), "6");
        assert_eq!(filtered("-6", true), "-6");
        assert_eq!(filtered("6-", true), "6");
        assert_eq!(widest(0, 255), 3);
        assert_eq!(widest(-10, 5), 3);
    }
}
