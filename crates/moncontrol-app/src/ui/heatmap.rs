//! `Heatmap`: a 24 × 10 grid drawn on a canvas, each cell's color interpolated between the
//! `heatmap-0..3` theme tokens. A new grid cross-fades in (`SLOW`).

use super::motion::{self, SLOW};
use super::tokens;
use crate::exposure::{COLS, ROWS};
use nsh_core::prelude::*;

fn ramp_color(t: f64) -> Hsla {
    let t = t.clamp(0.0, 1.0) as f32 * 3.0;
    let i = (t.floor() as usize).min(2);
    let a = color(tokens::heatmap(i));
    let b = color(tokens::heatmap(i + 1));
    a.mix(b, t - i as f32)
}

/// `cells` are normalized 0..=1 values, row-major; `None` draws the empty grid.
pub fn heatmap(cells: impl Fn() -> Option<Vec<f64>> + Copy + 'static, label: impl Fn() -> SharedString + 'static) -> View {
    let size = signal(Size::new(px(0.0), px(0.0)));
    let fade = animated_value(1.0);
    effect(move || {
        let _ = cells();
        untracked(|| {
            if !motion::reduced() {
                fade.set(0.4);
                let _ = fade.timing(1.0, SLOW, Easing::EaseOut);
            }
        });
    });
    view()
        .w_full()
        .aspect_ratio(COLS as f32 / ROWS as f32 * 0.75)
        .role(AccessibilityRole::Image)
        .label(Prop::bind(label))
        .on_layout(move |b: &Bounds<Points>| size.set(b.size))
        .child(
            canvas(move || {
                let Size { width, height } = size.get();
                let gap = 2.0;
                let cw = (width.0 - gap * (COLS as f32 - 1.0)) / COLS as f32;
                let ch = (height.0 - gap * (ROWS as f32 - 1.0)) / ROWS as f32;
                let values = cells();
                let empty = color(tokens::heatmap_empty());
                let mut p = Painter::new();
                if cw <= 0.0 || ch <= 0.0 {
                    return p;
                }
                for r in 0..ROWS {
                    for c in 0..COLS {
                        let fill = values.as_ref().map_or(empty, |v| ramp_color(v[r * COLS + c]));
                        let bounds = Bounds { origin: point(px(c as f32 * (cw + gap)), px(r as f32 * (ch + gap))), size: Size::new(px(cw), px(ch)) };
                        p = p.fill_color(fill).round_rect(bounds, px(2.0)).fill();
                    }
                }
                p
            })
            .absolute()
            .inset_0()
            .bind_opacity(&fade),
        )
}
