//! Text box: long read-only text in the fixed-width font (a report), to read, select and copy.
//! A read-only multi-line `Input`, so it scrolls, takes the keyboard and is a text area to
//! screen readers.

use super::tokens::{self, S3};
use nsh_base::theme;
use nsh_core::element::input;
use nsh_core::prelude::*;

pub fn text_box(
    value: impl Fn() -> String + 'static,
    label: impl Fn() -> SharedString + 'static,
) -> nsh_core::element::Input {
    tokens::text_field(
        input()
            .flex_1()
            .p(px(S3))
            .rounded(tokens::radius)
            .font_family(|| theme().font_mono.clone().unwrap_or_else(|| "monospace".into()))
            .text_size(tokens::code_size())
            .text_color(move || theme().foreground),
    )
    .value(value)
    .multiline(true)
    .readonly(true)
    .auto_correct(false)
    .role(AccessibilityRole::Textbox)
    .label(label)
}
