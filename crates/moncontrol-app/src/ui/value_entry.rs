//! A slider's value readout, editable: the number is a button; a click, Return or Space turns it
//! into a text field of the same box. Enter or leaving the field commits, Escape cancels, and a
//! typed number is held to the range. The field takes its place at once (DESIGN.md, "Value
//! entry").

use super::busy::fade;
use super::button::{Variant, pressable};
use super::layout::spinner_when;
use super::motion::PRESS;
use super::tokens::{self, H_XS, S1, VALUE_W};
use nsh_base::{button, theme};
use nsh_core::element::input;
use nsh_core::keymap::When;
use nsh_core::prelude::*;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

/// The most characters the field takes: only a stop to absurd input, never the range's width,
/// so a longer number reaches [`entry_value`] whole and is clamped there.
const MAX_CHARS: u32 = 6;

/// Whether a slider of `min..=max` gets a typed value entry: only a continuous one, of more than
/// 10 steps. A level-style slider (Sharpness 0–5, a 1–7 level) keeps [`static_readout`].
pub fn editable(min: i32, max: i32) -> bool {
    max - min > 10
}

/// What a typed entry commits (shown units): `None` writes nothing (empty, not an integer, or the
/// value the field opened with).
pub fn entry_value(text: &str, min: i32, max: i32, initial: i32) -> Option<i32> {
    let v: i32 = text.trim().parse().ok()?;
    // Compared before clamping: 101 typed over an opening 100 is an edit (written as 100).
    (v != initial).then_some(v.clamp(min, max))
}

/// `text` as far as a number goes: digits, and a leading minus where the range has negatives.
fn filtered(text: &str, signed: bool) -> String {
    text.chars()
        .enumerate()
        .filter(|&(i, c)| c.is_ascii_digit() || (signed && i == 0 && c == '-'))
        .map(|(_, c)| c)
        .collect()
}

/// A plain value readout of fixed width, for a slider that is not [`editable`]: the number, and
/// while `busy` (after the delay) a spinner, end-aligned in the same box, fading in as the number
/// fades out. Not a button and not focusable.
pub fn static_readout(
    value: impl Fn() -> i32 + 'static,
    busy: impl Fn() -> bool + Copy + 'static,
    busy_label: impl Fn() -> SharedString + Copy + 'static,
) -> View {
    let spin = fade(busy, 1.0, 0.0);
    let number = fade(busy, 0.0, 1.0);
    // The same inset as the editable readout's button, so plain and editable numbers align.
    view()
        .w(tokens::with_text(VALUE_W))
        .px(px(S1))
        .child(
            text(move || value().to_string())
                .w_full()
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
        )
}

/// A value readout of fixed width and line height: the number, and while `busy` (after the delay)
/// a spinner, end-aligned in the same box, fading in as the number fades out. The number is a
/// button that opens a field in the same box. `value`, `min` and `max` are in shown units.
/// Opening the field calls `on_open`, which captures what the edit is aimed at and returns its
/// commit: that hears a typed value, held to the range, only when it differs from the value the
/// field opened with (a value read meanwhile does not count as the user's).
#[allow(clippy::too_many_arguments)]
pub fn value_readout<C: FnOnce(i32) + 'static>(
    value: impl Fn() -> i32 + Copy + 'static,
    min: i32,
    max: i32,
    name: impl Fn() -> SharedString + Copy + 'static,
    edit_label: impl Fn() -> SharedString + Copy + 'static,
    disabled: impl Fn() -> bool + Copy + 'static,
    busy: impl Fn() -> bool + Copy + 'static,
    busy_label: impl Fn() -> SharedString + Copy + 'static,
    on_open: impl Fn() -> C + 'static,
) -> View {
    value_readout_with(
        value,
        min,
        max,
        name,
        edit_label,
        disabled,
        busy,
        busy_label,
        on_open,
        VALUE_W,
        H_XS,
        Variant::Ghost,
    )
}

/// The same edit lifecycle in a caller-sized box (outlined for precision coordinates).
#[allow(clippy::too_many_arguments)]
pub fn value_readout_with<C: FnOnce(i32) + 'static>(
    value: impl Fn() -> i32 + Copy + 'static,
    min: i32,
    max: i32,
    name: impl Fn() -> SharedString + 'static,
    edit_label: impl Fn() -> SharedString + 'static,
    disabled: impl Fn() -> bool + Copy + 'static,
    busy: impl Fn() -> bool + Copy + 'static,
    busy_label: impl Fn() -> SharedString + Copy + 'static,
    on_open: impl Fn() -> C + 'static,
    width: f32,
    height: f32,
    variant: Variant,
) -> View {
    let spin = fade(busy, 1.0, 0.0);
    let number = fade(busy, 0.0, 1.0);
    let readout = element_ref();
    let editing = signal(false);
    let entry = signal(String::new());
    let correction = stored(None::<Spawned<()>>);
    let signed = min < 0;
    // The open edit's starting value and commit, both taken when the field opened.
    let initial = Rc::new(Cell::new(0));
    let commit_to = Rc::new(RefCell::new(None::<C>));

    let open = {
        let (initial, commit_to) = (initial.clone(), commit_to.clone());
        move || {
            if disabled() || editing.get_untracked() {
                return;
            }
            let start = untracked(value);
            initial.set(start);
            commit_to.replace(Some(on_open()));
            entry.set(start.to_string());
            editing.set(true);
        }
    };
    let end = Rc::new(move |commit: bool, refocus: bool| {
        if !editing.get_untracked() {
            return;
        }
        editing.set(false);
        if refocus {
            readout.focus();
        }
        let on_commit = commit_to.take();
        if commit
            && let Some(on_commit) = on_commit
            && let Some(v) = entry_value(&entry.get_untracked(), min, max, initial.get())
        {
            on_commit(v);
        }
    });

    let end_on_escape = end.clone();
    effect(move || {
        if !editing.get() {
            return;
        }
        let end = end_on_escape.clone();
        on_key_with("escape", KeyOptions { when: When::Always, for_focus: true, ..Default::default() }, move |_| {
            end(false, true)
        });
    });

    let readout_button = button()
        .element_ref(&readout)
        .disabled(Prop::bind(disabled))
        .on_press(move |_: &()| open())
        .accessibility_label(Prop::bind(move || Some(edit_label())))
        .w_full()
        .flex_1()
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
        );
    let readout_button = if variant == Variant::Outline {
        readout_button.border(tokens::separator_width()).border_color(tokens::control_border).shadow_2xs()
    } else {
        readout_button
    };
    let readout_button = pressable(readout_button, variant, PRESS);

    let shown_readout = view()
        .w_full()
        .flex_1()
        .opacity(move || if editing.get() { 0.0_f32 } else { 1.0 })
        .accessibility_elements_hidden(move || editing.get())
        .child(readout_button);

    let name = Rc::new(name);
    view().w(tokens::with_text(width)).min_h(px(height)).child(shown_readout).child(when(
        move || editing.get(),
        move || {
            let name = name.clone();
            let typed = move |typed: &str| {
                if filtered(typed, signed) == typed {
                    entry.set(typed.to_owned());
                    return;
                }
                // Anything but a plain integer (a pasted "65.0", a letter) is refused whole: its digits
                // are never joined into another number. The field goes back to what it held.
                let before = entry.get_untracked();
                entry.set(typed.to_owned());
                let field = entry;
                correction.replace(Some(spawn(async move { field.set(before) })));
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
            .max_length(MAX_CHARS)
            .role(AccessibilityRole::Textbox)
            .label(move || name())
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
        },
    ))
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
        assert_eq!(entry_value("150", 0, 100, 100), Some(100), "an edit, though it clamps to the opening value");
        assert_eq!(entry_value("100", 0, 100, 100), None);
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
    }

    #[test]
    fn only_sliders_of_more_than_ten_steps_are_editable() {
        assert!(editable(0, 100));
        assert!(editable(0, 255));
        assert!(editable(-5, 6));
        assert!(!editable(0, 10));
        assert!(!editable(0, 5));
        assert!(!editable(1, 7));
    }

    #[test]
    fn a_longer_entry_than_the_range_is_clamped_whole() {
        assert_eq!(entry_value("15", 0, 5, 2), Some(5));
        assert_eq!(entry_value("999999", 0, 100, 70), Some(100));
        assert_eq!(entry_value("999999", 0, 5, 5), Some(5), "an edit: typed differs from the opening value");
    }

    #[test]
    fn four_digit_coordinates_are_clamped_whole() {
        assert_eq!(entry_value("3840", 0, 3840, 1944), Some(3840));
        assert_eq!(entry_value("4000", 0, 3840, 1944), Some(3840));
        assert_eq!(entry_value("0", 0, 3840, 1944), Some(0));
        assert_eq!(entry_value("-5", 0, 3840, 1944), Some(0));
        assert_eq!(entry_value("1944", 0, 3840, 1944), None);
    }
}
