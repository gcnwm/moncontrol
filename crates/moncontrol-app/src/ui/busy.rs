//! Write feedback: a spinner that takes no layout space, so a write never moves a control or its
//! label (DESIGN.md, "States", Writing). It appears after `SPINNER_DELAY`, so a quick write shows
//! none, fades in and out in `FAST` (no fades under reduced motion), and turns only while shown.

use super::layout::spinner_when;
use super::motion::{self, FAST, SPINNER_DELAY};
use super::tokens::{ICON_SM, S2};
use nsh_core::prelude::*;

/// An opacity that goes to `busy_value` once `busy` holds (after the delay) and back to
/// `idle_value` when it ends.
pub(super) fn fade(busy: impl Fn() -> bool + 'static, busy_value: f32, idle_value: f32) -> AnimatedValue {
    let shown = animated_value(idle_value);
    effect(move || {
        let on = busy();
        let delay = if on { SPINNER_DELAY } else { 0.0 };
        let timing = Timing {
            delay_ms: delay,
            ..Timing::new(motion::ms(FAST), if on { Easing::EaseOut } else { Easing::EaseIn })
        };
        shown.timing_with(if on { busy_value } else { idle_value }, timing);
    });
    shown
}

/// `control` with a spinner just before it (an `S2` gap, vertically centered) while `busy`: an
/// overlay, so neither the control nor the label beside it moves.
pub fn busy_overlay(
    busy: impl Fn() -> bool + Copy + 'static,
    label: impl Fn() -> SharedString + Copy + 'static,
    control: impl IntoElement,
) -> View {
    let shown = fade(busy, 1.0, 0.0);
    view().flex_row().items_center().child(control).child(
        view()
            .absolute()
            .top(px(0.0))
            .bottom(px(0.0))
            .right(relative(1.0))
            .flex_row()
            .items_center()
            .pr(px(S2))
            .pointer_events(PointerEvents::None)
            .bind_opacity(&shown)
            .child(spinner_when(busy, label)),
    )
}

/// A permanent slot of the spinner's size for a spinner that takes its place at the end of a row
/// (the mode strip's), so the neighbours' widths never change.
pub fn spinner_slot(
    busy: impl Fn() -> bool + Copy + 'static,
    label: impl Fn() -> SharedString + Copy + 'static,
) -> View {
    let shown = fade(busy, 1.0, 0.0);
    view().flex_shrink_0().w(px(ICON_SM)).bind_opacity(&shown).child(spinner_when(busy, label))
}
