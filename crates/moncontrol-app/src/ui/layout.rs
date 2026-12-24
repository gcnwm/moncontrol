//! Layout and display parts: `Row`, `Section`, `Surface`, `Badge`, `Separator`, `Empty`,
//! `Skeleton`, `Spinner`, `Banner`.

use super::icon::{IconName, IconSize, icon};
use super::motion::{self, D1, FAST, SLOW};
use super::tokens::{self, CONTROL_LANE_W, H_XS, ICON_SM, INDENT, LABEL_MIN_W, ROW, S0, S1, S2, S3, S4, S6};
use nsh_base::theme;
use nsh_core::prelude::*;

/// A theme color, chosen per variant.
type ColorFn = fn() -> AdaptiveColor;

/// A setting row: icon slot, label, optional description, trailing slot. `level` indents.
pub fn row(
    level: u8,
    leading: Option<IconName>,
    label: impl Fn() -> SharedString + 'static,
    description: Option<Box<dyn Fn() -> SharedString>>,
    trailing: impl IntoElement,
) -> View {
    row_with_error(level, leading, label, description, None, trailing)
}

/// [`row`] with an optional error line: while it returns `Some`, the row's description line
/// shows it in the danger color (role Alert) instead of the description; it expands the row
/// (`BASE`) and fades in (`FAST`).
pub fn row_with_error(
    level: u8,
    leading: Option<IconName>,
    label: impl Fn() -> SharedString + 'static,
    description: Option<Box<dyn Fn() -> SharedString>>,
    error: Option<Box<dyn Fn() -> Option<SharedString>>>,
    trailing: impl IntoElement,
) -> View {
    let error: Option<std::rc::Rc<dyn Fn() -> Option<SharedString>>> = error.map(Into::into);
    let has_error = {
        let error = error.clone();
        move || error.as_ref().is_some_and(|e| e().is_some())
    };
    view()
        .flex_row()
        // With enlarged text a control that no longer fits beside its label takes the next line.
        .flex_wrap()
        .content_center()
        .items_center()
        .justify_end()
        .gap(px(S3))
        .min_h(px(ROW))
        .py(px(S1))
        .pl(px(f32::from(level) * INDENT))
        .child(leading.map(|i| icon(i, IconSize::Md).text_color(move || theme().muted_foreground)))
        .child(
            view()
                .flex_1()
                .min_w(tokens::label_min_w(LABEL_MIN_W))
                .gap(px(S0))
                .child(text(label).text_size(tokens::body_size()).number_of_lines(2))
                .child(description.map(|d| {
                    // An empty description takes no line.
                    let d = std::rc::Rc::new(d);
                    let shown = d.clone();
                    when(
                        move || !has_error() && !shown().is_empty(),
                        move || {
                            let d = d.clone();
                            text(move || d())
                                .text_size(tokens::caption_size())
                                .text_color(move || theme().muted_foreground)
                        },
                    )
                }))
                .child(error.map(|e| {
                    let shown = e.clone();
                    when(
                        move || shown().is_some(),
                        move || {
                            motion::glide();
                            let enter = motion().entering(motion::fade_in(FAST));
                            let e = e.clone();
                            view().role(AccessibilityRole::Alert).bind_motion(&enter).child(
                                text(move || e().unwrap_or_default())
                                    .text_size(tokens::caption_size())
                                    .text_color(tokens::danger),
                            )
                        },
                    )
                })),
        )
        .child(view().flex_shrink_0().max_w(tokens::with_text(CONTROL_LANE_W)).items_end().child(trailing))
}

/// A card surface (`radius-lg`, card background, hairline border).
pub fn surface() -> View {
    view()
        .p(px(S4))
        .gap(px(S3))
        .rounded(tokens::radius_lg)
        .border(tokens::separator_width())
        .border_color(tokens::card_stroke)
        .bg(tokens::card_fill)
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum BadgeVariant {
    Neutral,
    Inverse,
    Success,
}

pub fn badge(label: impl Fn() -> SharedString + 'static, variant: BadgeVariant) -> View {
    let (bg, fg): (ColorFn, ColorFn) = match variant {
        BadgeVariant::Neutral => (|| theme().muted, || theme().muted_foreground),
        BadgeVariant::Inverse => (tokens::inverse, tokens::inverse_foreground),
        BadgeVariant::Success => (|| tokens::success().opacity(0.15), tokens::success),
    };
    view()
        .min_h(px(H_XS))
        .px(px(S2))
        .justify_center()
        .rounded(tokens::radius_sm())
        .bg(bg)
        .child(text(label).text_size(tokens::caption_size()).font_weight(FontWeight::MEDIUM).text_color(fg))
}

pub fn separator() -> View {
    view().h(tokens::separator_width()).bg(move || theme().border).accessibility_elements_hidden(true)
}

/// Empty state: a title line, optional detail and an action.
pub fn empty(
    icon_name: IconName,
    title: impl Fn() -> SharedString + 'static,
    detail: Option<Box<dyn Fn() -> SharedString>>,
    action: Option<AnyElement>,
) -> View {
    let enter = motion().entering(motion::rise_in(D1, SLOW));
    view()
        .items_center()
        .justify_center()
        .gap(px(S2))
        .py(px(S6))
        .px(px(S4))
        .bind_motion(&enter)
        .child(icon(icon_name, IconSize::Md).text_color(move || theme().muted_foreground))
        .child(text(title).text_size(tokens::body_size()).font_weight(FontWeight::MEDIUM).text_center())
        .child(detail.map(|d| {
            text(d).text_size(tokens::caption_size()).text_center().text_color(move || theme().muted_foreground)
        }))
        .child(action)
}

/// A placeholder bar that breathes slowly while loading (static under reduced motion).
pub fn skeleton(width: f32, height: f32) -> View {
    let pulse = animated_value(1.0);
    if !motion::reduced() {
        pulse.keyframes(
            [Keyframe::new(1.0), Keyframe::new(0.5), Keyframe::new(1.0)],
            KeyframeTiming::new(1600.0).easing(Easing::EaseInOut).infinite(),
        );
    }
    view()
        .w(px(width))
        .h(px(height))
        .rounded(tokens::radius_sm())
        .bg(tokens::skeleton)
        .bind_opacity(&pulse)
        .accessibility_elements_hidden(true)
}

fn spin(turn: &AnimatedValue) {
    turn.keyframes(
        [Keyframe::new(0.0), Keyframe::new(360.0)],
        KeyframeTiming::new(800.0).easing(Easing::Linear).infinite(),
    );
}

/// A small spinner: a ring with one bright arc, rotating; static under reduced motion.
pub fn spinner() -> View {
    let turn = animated_value(0.0);
    if !motion::reduced() {
        spin(&turn);
    }
    ring(&turn).role(AccessibilityRole::Progressbar)
}

/// A spinner slot that turns only while `active` (a hidden spinner costs no frames) and is named
/// `label` for screen readers while it does. The ring stops turning where it is when `active`
/// ends, so it can fade out.
pub fn spinner_when(
    active: impl Fn() -> bool + Copy + 'static,
    label: impl Fn() -> SharedString + Copy + 'static,
) -> View {
    let turn = animated_value(0.0);
    effect(move || {
        if active() && !motion::reduced() {
            spin(&turn);
        } else {
            turn.stop();
        }
    });
    view()
        .size(px(ICON_SM))
        .child(ring(&turn).accessibility_elements_hidden(true))
        .child(when(active, move || view().absolute().inset_0().role(AccessibilityRole::Progressbar).label(label)))
}

fn ring(turn: &AnimatedValue) -> View {
    view()
        .size(px(ICON_SM))
        .rounded_full()
        .border_2()
        .border_color(move || theme().muted)
        .border_t_color(move || theme().muted_foreground)
        .bind_rotate(turn)
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum BannerVariant {
    Warning,
    Danger,
    Info,
}

/// A full-width notice line; appears by expanding its row (`animate_layout`, `BASE`) and fading in.
pub fn banner(
    variant: BannerVariant,
    message: impl Fn() -> SharedString + 'static,
    action: Option<AnyElement>,
) -> View {
    let (ic, fg, bg): (IconName, ColorFn, ColorFn) = match variant {
        BannerVariant::Warning => (IconName::Alert, tokens::warning, tokens::warning_surface),
        BannerVariant::Danger => (IconName::Alert, tokens::danger, || tokens::danger().opacity(0.1)),
        BannerVariant::Info => (IconName::Info, || theme().muted_foreground, || theme().muted),
    };
    let enter = motion().entering(motion::fade_in(FAST));
    view()
        .flex_row()
        .items_center()
        .gap(px(S2))
        .px(px(S3))
        .py(px(S2))
        .rounded(tokens::radius)
        .bg(bg)
        .bind_motion(&enter)
        .role(AccessibilityRole::Alert)
        .child(icon(ic, IconSize::Sm).text_color(fg))
        .child(text(message).flex_1().text_size(tokens::caption_size()).text_color(move || theme().foreground))
        .child(action)
}
