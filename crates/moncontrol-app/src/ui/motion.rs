//! Motion tokens (DESIGN.md, "Motion"). Components read these; nothing else writes numbers.

use nsh_core::prelude::*;

pub const INSTANT: f32 = 120.0;
pub const FAST: f32 = 180.0;
pub const BASE: f32 = 240.0;
pub const SLOW: f32 = 360.0;
pub const SLOWER: f32 = 500.0;
/// Fluent's ControlFasterAnimationDuration, used only by the Windows switch.
pub const CONTROL_FASTER: f32 = 83.0;
/// A write shorter than this shows no spinner.
pub const SPINNER_DELAY: f32 = 150.0;

/// Distances, points.
pub const D1: f32 = 4.0;
pub const D2: f32 = 8.0;
pub const D3: f32 = 16.0;

pub const PRESS: f32 = 0.97;
pub const PRESS_ICON: f32 = 0.95;

/// Soft settle for presses.
pub const SETTLE: Easing = Easing::Bezier(0.22, 1.0, 0.36, 1.0);

/// Animate the layout change of the next commit (a row appearing, a banner expanding) over
/// `BASE`, ease-in-out; jumps under reduced motion.
pub fn glide() {
    if !reduced() {
        animate_layout(nsh_core::LayoutAnimation::all(nsh_core::LayoutTransition::new(nsh_core::LayoutCurve::EaseInEaseOut, BASE)));
    }
}

/// The user asked for less motion (reactive).
pub fn reduced() -> bool {
    reduce_motion()
}

/// A duration that collapses to 0 under reduced motion.
pub fn ms(duration: f32) -> f32 {
    if reduced() { 0.0 } else { duration }
}

/// Fade in rising `distance` points over `duration` (ease-out); lands at once when reduced.
pub fn rise_in(distance: f32, duration: f32) -> MotionSpec {
    MotionSpec::new(KeyframeTiming::new(duration).easing(Easing::EaseOut))
        .values(MotionChannel::Opacity, [0.0, 1.0])
        .values(MotionChannel::TranslateY, [distance, 0.0])
}

/// Fade in over `duration` (ease-out).
pub fn fade_in(duration: f32) -> MotionSpec {
    MotionSpec::new(KeyframeTiming::new(duration).easing(Easing::EaseOut)).values(MotionChannel::Opacity, [0.0, 1.0])
}

/// Fade in growing from `from` scale.
pub fn grow_in(from: f32, duration: f32) -> MotionSpec {
    MotionSpec::new(KeyframeTiming::new(duration).easing(Easing::EaseOut))
        .values(MotionChannel::Opacity, [0.0, 1.0])
        .values(MotionChannel::Scale, [from, 1.0])
}

/// Rows of a list entering as a wave: `index` delays by `step` ms, capped at 12 rows.
pub fn wave(index: usize, step: f32) -> MotionSpec {
    rise_in(D2, SLOWER).timing(|t| t.delay(index.min(12) as f32 * step))
}
