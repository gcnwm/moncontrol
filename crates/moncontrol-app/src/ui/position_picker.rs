//! A screen-space position draft. Dragging never commits until release; the caller supplies
//! an opening-time commit so an edit can stay pinned to its original subject.

use super::button::Variant;
use super::form::TextFn;
use super::icon::{IconName, dynamic_icon};
use super::motion::{self, FAST, PRESS};
use super::tokens::{self, COORD_W, H_SM, PREVIEW_W, S0, S2};
use super::value_entry::value_readout_with;
use nsh_base::theme;
use nsh_core::element::{ClaimRequest, ResponderEvent, TouchClaim};
use nsh_core::keymap::When;
use nsh_core::platform::Os;
use nsh_core::prelude::*;
use nsh_core::{AccessibilityActionDef, AccessibilityValue, Color};
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PositionBounds {
    pub min_x: i32,
    pub max_x: i32,
    pub min_y: i32,
    pub max_y: i32,
}

impl PositionBounds {
    pub fn aspect_ratio(self) -> f32 {
        (self.max_x - self.min_x).max(1) as f32 / (self.max_y - self.min_y).max(1) as f32
    }

    pub fn clamp(self, [x, y]: [i32; 2]) -> [i32; 2] {
        [x.clamp(self.min_x, self.max_x), y.clamp(self.min_y, self.max_y)]
    }

    pub fn normalize(self, point: [i32; 2]) -> [f32; 2] {
        let [x, y] = self.clamp(point);
        [
            (x - self.min_x) as f32 / (self.max_x - self.min_x).max(1) as f32,
            (y - self.min_y) as f32 / (self.max_y - self.min_y).max(1) as f32,
        ]
    }

    /// Local preview coordinates, clamped at the screen edges. Y increases downwards.
    pub fn from_point(self, [x, y]: [f32; 2], [width, height]: [f32; 2]) -> [i32; 2] {
        let axis = |p: f32, length: f32, min: i32, max: i32| {
            let fraction = if length > 0.0 && p.is_finite() { (p / length).clamp(0.0, 1.0) } else { 0.0 };
            (min as f32 + fraction * (max - min) as f32).round() as i32
        };
        self.clamp([axis(x, width, self.min_x, self.max_x), axis(y, height, self.min_y, self.max_y)])
    }

    pub fn nudge(self, [x, y]: [i32; 2], [dx, dy]: [i32; 2]) -> [i32; 2] {
        self.clamp([x.saturating_add(dx), y.saturating_add(dy)])
    }
}

fn accessibility_value_for(bounds: PositionBounds, pos: [i32; 2], text: SharedString) -> AccessibilityValue {
    AccessibilityValue {
        min: Some(bounds.min_x as f32),
        max: Some(bounds.max_x as f32),
        now: Some(pos[0] as f32),
        text: Some(Arc::from(text.as_ref())),
        ..Default::default()
    }
}

fn preview_description(os: Os, value_text: &str, hint: &str) -> Option<SharedString> {
    // Windows omits value text from range controls' help; other platforms already read it.
    (os == Os::Windows).then(|| format!("{value_text}. {hint}").into())
}

pub struct ReticleAppearance {
    pub icon: Box<dyn Fn() -> IconName>,
    /// The monitor's size tier (0, 1 or 2), not a screen-space coordinate.
    pub size: Box<dyn Fn() -> i32>,
    /// None is adaptive color: the preview uses its contrast-safe semantic white.
    pub rgb: Box<dyn Fn() -> Option<[i32; 3]>>,
}

impl ReticleAppearance {
    fn side(&self) -> f32 {
        match (self.size)() {
            0 => tokens::RETICLE_SM,
            1 => tokens::RETICLE_MD,
            _ => tokens::RETICLE_LG,
        }
    }

    fn color(&self) -> AdaptiveColor {
        match (self.rgb)() {
            Some(rgb) => {
                Color::rgba(rgb[0].clamp(0, 255) as u8, rgb[1].clamp(0, 255) as u8, rgb[2].clamp(0, 255) as u8, 255)
                    .into()
            }
            None => tokens::preview_reticle(),
        }
    }

    fn dark(&self) -> bool {
        (self.rgb)().is_some_and(|[r, g, b]| 0.2126 * r as f32 + 0.7152 * g as f32 + 0.0722 * (b as f32) < 40.0)
    }
}

pub struct PositionLabels {
    pub preview: TextFn,
    pub value_text: Box<dyn Fn([i32; 2]) -> SharedString>,
    pub hint: TextFn,
    pub x_name: TextFn,
    pub y_name: TextFn,
    pub x_edit: Box<dyn Fn(i32) -> SharedString>,
    pub y_edit: Box<dyn Fn(i32) -> SharedString>,
}

/// Separate slots let the caller place precision entries beside the title, not below the pad.
pub struct PositionPicker {
    pub preview: View,
    pub coordinates: View,
}

#[allow(clippy::too_many_arguments)]
pub fn position_picker<C: FnOnce([i32; 2], [i32; 2]) + 'static>(
    bounds: PositionBounds,
    value: impl Fn() -> [i32; 2] + Copy + 'static,
    appearance: ReticleAppearance,
    labels: PositionLabels,
    disabled: impl Fn() -> bool + Copy + 'static,
    busy: impl Fn(usize) -> bool + Copy + 'static,
    busy_label: impl Fn() -> SharedString + Copy + 'static,
    on_open: impl Fn() -> C + 'static,
) -> PositionPicker {
    let draft = signal(None::<[i32; 2]>);
    let opened_with = signal(None::<[i32; 2]>);
    let commit_to = Rc::new(RefCell::new(None::<C>));
    let on_open = Rc::new(on_open);
    let size = signal([PREVIEW_W, PREVIEW_W / bounds.aspect_ratio()]);
    let focused = signal(false);
    let pad_ref = element_ref();
    let shown = move || draft.get().unwrap_or_else(|| bounds.clamp(value()));
    let dragging = move || opened_with.get().is_some();
    let cancel = {
        let commit_to = commit_to.clone();
        Rc::new(move || {
            commit_to.take();
            opened_with.set(None);
            draft.set(None);
        })
    };
    let nudge = {
        let on_open = on_open.clone();
        Rc::new(move |delta| {
            if disabled() || dragging() {
                return;
            }
            let from = bounds.clamp(value());
            let to = bounds.nudge(from, delta);
            if from != to {
                on_open()(from, to);
            }
        })
    };
    effect({
        let nudge = nudge.clone();
        let cancel = cancel.clone();
        move || {
            if !focused.get() || disabled() {
                return;
            }
            for (key, delta) in [
                ("left", [-1, 0]),
                ("right", [1, 0]),
                ("up", [0, -1]),
                ("down", [0, 1]),
                ("shift+left", [-100, 0]),
                ("shift+right", [100, 0]),
                ("shift+up", [0, -100]),
                ("shift+down", [0, 100]),
                ("pageup", [0, -100]),
                ("pagedown", [0, 100]),
            ] {
                let nudge = nudge.clone();
                on_key_with(
                    key,
                    KeyOptions { when: When::NotEditing, repeat: true, for_focus: true, ..Default::default() },
                    move |_| nudge(delta),
                );
            }
            let cancel = cancel.clone();
            on_key_with(
                "escape",
                KeyOptions { when: When::Always, for_focus: true, ..Default::default() },
                move |_| cancel(),
            );
        }
    });
    effect({
        let cancel = cancel.clone();
        move || {
            if disabled() {
                untracked(|| cancel());
            }
        }
    });

    let appearance = Rc::new(appearance);
    let halo_appearance = appearance.clone();
    let glyph_appearance = appearance.clone();
    let color_appearance = appearance.clone();
    let asset_appearance = appearance.clone();
    let size_appearance = appearance.clone();
    let side = {
        let appearance = appearance.clone();
        move || appearance.side()
    };
    let reticle = view()
        .absolute()
        .left(move || relative(bounds.normalize(shown())[0]))
        .top(move || relative(bounds.normalize(shown())[1]))
        .size(move || px(size_appearance.side() + S2))
        .translate_x(move || px(-(glyph_appearance.side() + S2) / 2.0))
        .translate_y(move || px(-(halo_appearance.side() + S2) / 2.0))
        .items_center()
        .justify_center()
        .child(
            view()
                .absolute()
                .inset_0()
                .rounded_full()
                .bg(tokens::preview_reticle_halo)
                .opacity(move || if dragging() || color_appearance.dark() { 1.0_f32 } else { 0.0 })
                .transition_opacity()
                .duration(|| motion::ms(FAST)),
        )
        .child(
            dynamic_icon(move || (asset_appearance.icon)(), side)
                .text_color(move || appearance.color())
                .scale(move || if dragging() && !motion::reduced() { 1.0 / PRESS } else { 1.0 })
                .transition_transform()
                .duration(|| motion::ms(FAST)),
        );
    let PositionLabels { preview, value_text, hint, x_name, y_name, x_edit, y_edit } = labels;
    let value_text = Rc::new(value_text);
    let description_value_text = value_text.clone();
    let description = Rc::new(hint);
    let hint = description.clone();
    let preview = view()
        .test_id("crosshair-preview")
        .w(px(PREVIEW_W))
        .aspect_ratio(bounds.aspect_ratio())
        .flex_shrink_0()
        .rounded(tokens::radius)
        .disabled(disabled)
        .focusable(move || !disabled())
        .on_press(|| {})
        .element_ref(&pad_ref)
        .on_focus(move || focused.set(true))
        .on_blur(move || focused.set(false))
        .focus_visible(tokens::focus_ring)
        .accessible(true)
        .role(AccessibilityRole::Adjustable)
        .label(preview)
        .hint(move || hint())
        .when(os() == Os::Windows, |v| {
            v.accessibility_description(move || {
                preview_description(os(), description_value_text(shown()).as_ref(), description().as_ref())
                    .unwrap_or_default()
            })
        })
        .accessibility_value(move || {
            let pos = shown();
            accessibility_value_for(bounds, pos, value_text(pos))
        })
        .accessibility_actions(vec![
            AccessibilityActionDef { name: "increment".into(), label: None },
            AccessibilityActionDef { name: "decrement".into(), label: None },
        ])
        .on_accessibility_action({
            let nudge = nudge.clone();
            move |action: &str| match action {
                "increment" => nudge([1, 0]),
                "decrement" => nudge([-1, 0]),
                _ => {}
            }
        })
        .on_layout(move |event: &nsh_core::Bounds<Points>| size.set([event.size.width.0, event.size.height.0]))
        .claim_touches(TouchClaim::on_start().ask(move |request: &ClaimRequest| {
            if !disabled() {
                request.claim();
            }
        }))
        .keep_touches(true)
        .on_responder_grant({
            let on_open = on_open.clone();
            let commit_to = commit_to.clone();
            move |event: &ResponderEvent| {
                if disabled() {
                    return;
                }
                pad_ref.focus();
                opened_with.set(Some(bounds.clamp(untracked(value))));
                commit_to.replace(Some(on_open()));
                draft.set(Some(bounds.from_point([event.location.x.0, event.location.y.0], size.get_untracked())));
            }
        })
        .on_responder_move(move |event: &ResponderEvent| {
            if dragging() && !disabled() {
                draft.set(Some(bounds.from_point([event.location.x.0, event.location.y.0], size.get_untracked())));
            }
        })
        .on_responder_release({
            let commit_to = commit_to.clone();
            move |_: &ResponderEvent| {
                let from = opened_with.get_untracked();
                let to = draft.get_untracked();
                let commit = commit_to.take();
                opened_with.set(None);
                draft.set(None);
                if !disabled()
                    && let (Some(from), Some(to), Some(commit)) = (from, to, commit)
                    && from != to
                {
                    commit(from, to);
                }
            }
        })
        .on_responder_terminate(move |_: &ResponderEvent| cancel())
        .opacity(move || if disabled() { 0.5_f32 } else { 1.0 })
        .transition_opacity()
        .duration(|| motion::ms(FAST))
        .child(
            view()
                .absolute()
                .inset_0()
                .rounded(tokens::radius)
                .overflow_hidden()
                .pointer_events(PointerEvents::None)
                .accessibility_elements_hidden(true)
                .bg(tokens::preview_surface)
                .border(tokens::separator_width())
                .border_color(tokens::preview_border)
                .child(
                    view()
                        .absolute()
                        .left(relative(0.5))
                        .top_0()
                        .bottom_0()
                        .w(tokens::separator_width())
                        .bg(tokens::preview_guide),
                )
                .child(
                    view()
                        .absolute()
                        .top(relative(0.5))
                        .left_0()
                        .right_0()
                        .h(tokens::separator_width())
                        .bg(tokens::preview_guide),
                )
                .child(
                    view()
                        .absolute()
                        .left(move || relative(bounds.normalize(shown())[0]))
                        .top_0()
                        .bottom_0()
                        .w(tokens::separator_width())
                        .bg(tokens::preview_guide_active)
                        .opacity(move || if dragging() { 1.0_f32 } else { 0.0 }),
                )
                .child(
                    view()
                        .absolute()
                        .top(move || relative(bounds.normalize(shown())[1]))
                        .left_0()
                        .right_0()
                        .h(tokens::separator_width())
                        .bg(tokens::preview_guide_active)
                        .opacity(move || if dragging() { 1.0_f32 } else { 0.0 }),
                )
                .child(reticle),
        );
    let coordinate = |axis: usize, name: TextFn, edit: Box<dyn Fn(i32) -> SharedString>| {
        let on_open = on_open.clone();
        let (min, max) = if axis == 0 { (bounds.min_x, bounds.max_x) } else { (bounds.min_y, bounds.max_y) };
        view()
            .flex_row()
            .items_center()
            .gap(px(S0))
            .child(
                text(if axis == 0 { "X" } else { "Y" })
                    .text_size(tokens::caption_size())
                    .text_color(move || theme().muted_foreground)
                    .accessibility_elements_hidden(true),
            )
            .child(
                value_readout_with(
                    move || shown()[axis],
                    min,
                    max,
                    name,
                    move || edit(shown()[axis]),
                    disabled,
                    move || busy(axis),
                    busy_label,
                    move || {
                        let from = bounds.clamp(untracked(value));
                        let commit = on_open();
                        move |v| {
                            let mut to = from;
                            to[axis] = v;
                            if !disabled() && from != to {
                                commit(from, to);
                            }
                        }
                    },
                    COORD_W,
                    H_SM,
                    Variant::Outline,
                )
                .test_id(if axis == 0 { "crosshair-coord-x" } else { "crosshair-coord-y" }),
            )
    };
    let coordinates = view()
        .flex_row()
        .items_center()
        .gap(px(S2))
        .child(coordinate(0, x_name, x_edit))
        .child(coordinate(1, y_name, y_edit));
    PositionPicker { preview, coordinates }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCREEN: PositionBounds = PositionBounds { min_x: 0, max_x: 3840, min_y: 0, max_y: 2160 };

    #[test]
    fn accessibility_value_tracks_x_and_preserves_both_coordinates() {
        let bounds = PositionBounds { min_x: -100, max_x: 3840, min_y: 10, max_y: 2160 };
        let value = accessibility_value_for(bounds, [1920, 1080], "X 1920, Y 1080".into());
        assert_eq!(value.min, Some(-100.0));
        assert_eq!(value.max, Some(3840.0));
        assert_eq!(value.now, Some(1920.0));
        assert_eq!(value.text.as_deref(), Some("X 1920, Y 1080"));
    }

    #[test]
    fn windows_preview_description_includes_both_coordinates_and_hint() {
        let description = preview_description(Os::Windows, "X 1920, Y 1080", "Use arrow keys to move.");
        assert_eq!(description.as_ref().map(|text| text.as_ref()), Some("X 1920, Y 1080. Use arrow keys to move."));
    }

    #[test]
    fn other_platforms_do_not_duplicate_the_preview_hint() {
        for os in [Os::MacOs, Os::Linux] {
            assert!(preview_description(os, "X 1920, Y 1080", "Use arrow keys to move.").is_none());
        }
    }

    #[test]
    fn screen_geometry_is_top_left_and_clamped() {
        assert_eq!(SCREEN.aspect_ratio(), 16.0 / 9.0);
        assert_eq!(SCREEN.clamp([-5, 3000]), [0, 2160]);
        assert_eq!(SCREEN.normalize([1920, 1080]), [0.5, 0.5]);
        assert_eq!(SCREEN.normalize([4000, -1]), [1.0, 0.0]);
        assert_eq!(SCREEN.from_point([140.0, 78.75], [280.0, 157.5]), [1920, 1080]);
        assert_eq!(SCREEN.from_point([-10.0, 200.0], [280.0, 157.5]), [0, 2160]);
        assert_eq!(SCREEN.from_point([0.0, 0.0], [0.0, 0.0]), [0, 0]);
    }

    #[test]
    fn nudges_clamp_and_saturate() {
        assert_eq!(SCREEN.nudge([1920, 1080], [1, -100]), [1921, 980]);
        assert_eq!(SCREEN.nudge([3840, 0], [100, -1]), [3840, 0]);
        assert_eq!(SCREEN.nudge([3840, 2160], [i32::MAX, i32::MAX]), [3840, 2160]);
    }

    #[test]
    fn offset_and_degenerate_bounds() {
        let offset = PositionBounds { min_x: -100, max_x: 100, min_y: 10, max_y: 110 };
        assert_eq!(offset.aspect_ratio(), 2.0);
        assert_eq!(offset.normalize([0, 60]), [0.5, 0.5]);
        assert_eq!(offset.from_point([50.0, 25.0], [100.0, 50.0]), [0, 60]);
        let point = PositionBounds { min_x: 5, max_x: 5, min_y: 7, max_y: 7 };
        assert_eq!(point.aspect_ratio(), 1.0);
        assert_eq!(point.normalize([5, 7]), [0.0, 0.0]);
        assert_eq!(point.from_point([10.0, 10.0], [20.0, 20.0]), [5, 7]);
    }

    #[test]
    fn appearance_tiers_and_dark_color_halo() {
        let appearance = |tier, rgb| ReticleAppearance {
            icon: Box::new(|| IconName::Crosshair(0)),
            size: Box::new(move || tier),
            rgb: Box::new(move || rgb),
        };
        assert_eq!(appearance(0, None).side(), tokens::RETICLE_SM);
        assert_eq!(appearance(1, None).side(), tokens::RETICLE_MD);
        assert_eq!(appearance(2, None).side(), tokens::RETICLE_LG);
        assert!(!appearance(1, None).dark());
        assert!(appearance(1, Some([0, 0, 0])).dark());
        assert!(appearance(1, Some([39, 39, 39])).dark());
        assert!(!appearance(1, Some([255, 255, 255])).dark());
    }
}
