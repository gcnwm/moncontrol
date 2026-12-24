//! `Slider`: dragging and key repeats update the local display (`on_change`, each preview also
//! calls `on_preview`); releasing commits once (`on_change_end`). Arrows step by 1, PageUp / PageDown by 10. A failed write moves
//! the thumb back to the device value, `BASE` ease-in-out.

use super::motion::{self, BASE};
use super::tokens;
use nsh_base::{SliderValue, slider};
use nsh_core::prelude::*;

const THUMB: f32 = 16.0;
/// Fluent's thumb: a 20pt ring around a 12pt accent dot (a 4pt border of the control fill).
const THUMB_FLUENT: f32 = 20.0;
const THUMB_FLUENT_RING: f32 = 4.0;
const TRACK: f32 = 4.0;

fn single(v: &SliderValue) -> f64 {
    match *v {
        SliderValue::Single(x) => x,
        SliderValue::Range(_, b) => b,
    }
}

/// `value` is the committed (device) value; `draft` follows the drag and is what the row shows.
#[allow(clippy::too_many_arguments)]
pub fn value_slider(
    value: Memo<i32>,
    draft: Signal<Option<i32>>,
    min: i32,
    max: i32,
    label: impl Fn() -> SharedString + 'static,
    disabled: impl Into<Prop<bool>>,
    on_preview: impl Fn() + 'static,
    on_commit: impl Fn(i32) + 'static,
) -> nsh_base::SliderElement {
    slider()
        .min(f64::from(min))
        .max(f64::from(max))
        .step(1.0)
        .value(move || Some(SliderValue::Single(f64::from(draft.get().unwrap_or_else(|| value.get())))))
        .disabled(disabled.into())
        .accessibility_label(Prop::bind(move || Some(label())))
        .on_change(move |v: &SliderValue| {
            on_preview();
            draft.set(Some(single(v).round() as i32));
        })
        .on_change_end(move |v: &SliderValue| {
            let v = single(v).round() as i32;
            draft.set(Some(v));
            on_commit(v);
        })
        .flex_1()
        .h(px(20.0))
        .justify_center()
        .disabled_style(|s| s.opacity(0.5))
        .track_style(|s| s.h(px(20.0)).w_full().justify_center())
        .indicator_style(|s| s.h(px(TRACK)).rounded_full().bg(tokens::switch_off))
        .range_style(|s| s.rounded_full().bg(tokens::accent))
        // Part states are reachable only by class.
        .thumb_class("hover:scale-110 active:scale-95 disabled:scale-100 motion-reduce:hover:scale-100 motion-reduce:active:scale-100 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-ring")
        .thumb_style(|s| {
            let s = if tokens::fluent_controls() {
                s.size(px(THUMB_FLUENT)).bg(tokens::accent).border(px(THUMB_FLUENT_RING)).border_color(tokens::selected_control)
            } else {
                s.size(px(THUMB)).bg(tokens::control_thumb).border(tokens::separator_width()).border_color(tokens::control_border)
            };
            s.rounded_full().shadow_sm().transition_transform().duration(move || motion::ms(BASE)).ease_in_out()
        })
}
