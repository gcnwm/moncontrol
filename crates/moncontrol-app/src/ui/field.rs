//! `Field`: a visible label, its control, and the description or error beside it (dialog forms).

use super::tokens::{self, S1};
use nsh_base::theme;
use nsh_core::prelude::*;

pub fn field(
    label: impl Fn() -> SharedString + 'static,
    control: impl IntoElement,
    description: Option<Box<dyn Fn() -> SharedString>>,
    error: impl Fn() -> Option<SharedString> + Copy + 'static,
) -> View {
    view()
        .gap(px(S1))
        .child(text(label).text_size(tokens::body_size()).font_weight(FontWeight::MEDIUM))
        .child(control)
        .child(
            description.map(|d| text(d).text_size(tokens::caption_size()).text_color(move || theme().muted_foreground)),
        )
        .child(when(
            move || error().is_some(),
            move || {
                text(move || error().unwrap_or_default())
                    .text_size(tokens::caption_size())
                    .text_color(tokens::danger)
                    .role(AccessibilityRole::Alert)
            },
        ))
}
