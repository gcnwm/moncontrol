//! `Tooltip`: one surface for every hint; fades in rising 4pt, leaves faster.

use super::motion::{self, D1, FAST};
use super::tokens::{self, S1, S2};
use nsh_base::tooltip;
use nsh_core::prelude::*;
use nsh_core::{GlassEffect, platform::Os};

/// A hint for `.tooltip(..)` on any interactive element.
pub fn hint(label: impl Fn() -> SharedString + 'static) -> AnyElement {
    hint_if(label, || true)
}

/// A hint shown only while `shown` holds (a tab's reason, present only for some states).
pub fn hint_if(label: impl Fn() -> SharedString + 'static, shown: impl Fn() -> bool + 'static) -> AnyElement {
    tooltip()
        .disabled(Prop::bind(move || !shown()))
        .starting_style(|s| s.opacity(0.0).translate_y(px(D1)))
        .ending_style(|s| s.opacity(0.0))
        .px(px(S2))
        .py(px(S1))
        .rounded(tokens::radius)
        .bg(tokens::material_fill)
        .when(matches!(os(), Os::MacOs | Os::Windows), |t| {
            t.glass_effect(GlassEffect::Regular).backdrop_blur(px(tokens::BLUR))
        })
        .shadow_sm()
        .transition_opacity()
        .transition_transform()
        .duration(move || motion::ms(FAST))
        .ease_out()
        .child(text(label).text_size(tokens::caption_size()).text_color(move || nsh_base::theme().popover_foreground))
        .into_element()
}
