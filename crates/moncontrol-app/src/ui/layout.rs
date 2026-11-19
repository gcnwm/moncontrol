//! Layout and display parts: `Row`, `Section`, `Surface`, `Badge`, `Separator`, `Empty`,
//! `Skeleton`, `Spinner`, `Banner`.

use super::icon::{icon, IconName, IconSize};
use super::motion::{self, BASE, D1, FAST, SLOW};
use super::tokens::{self, INDENT, ROW, S1, S2, S3, S4, S6};
use nsh_base::{collapsible, theme};
use nsh_core::prelude::*;

/// A setting row: icon slot, label, optional description, trailing slot. `level` indents.
pub fn row(
    level: u8,
    leading: Option<IconName>,
    label: impl Fn() -> SharedString + 'static,
    description: Option<Box<dyn Fn() -> SharedString>>,
    trailing: impl IntoElement,
) -> View {
    view()
        .flex_row()
        .items_center()
        .gap(px(S3))
        .min_h(px(ROW))
        .py(px(S1))
        .pl(px(f32::from(level) * INDENT))
        .child(leading.map(|i| icon(i, IconSize::Md).text_color(move || theme().muted_foreground)))
        .child(
            view()
                .flex_1()
                .min_w(px(0.0))
                .gap(px(2.0))
                .child(text(label).text_size(tokens::body_size()).number_of_lines(2))
                .child(description.map(|d| text(d).text_xs().text_color(move || theme().muted_foreground))),
        )
        .child(view().flex_shrink_0().max_w(px(280.0)).items_end().child(trailing))
}

/// A collapsible section: header with a rotating chevron, content revealed with a height
/// spring. Enter / Space on the header toggle it.
pub fn section(
    title: impl Fn() -> SharedString + Copy + 'static,
    open: impl Fn() -> bool + Copy + 'static,
    on_toggle: impl Fn() + 'static,
    content: impl IntoElement,
) -> impl IntoElement {
    collapsible()
        .open(Prop::bind(open))
        .reveal(Prop::bind(|| !motion::reduced()))
        .content(view().pb(px(S2)).child(content))
        .child(
            nsh_base::button()
                .on_press(move |_: &()| on_toggle())
                .accessibility_label(Prop::bind(move || Some(title())))
                .flex_row()
                .items_center()
                .gap(px(S2))
                .h(px(ROW))
                .px(px(S2))
                .mx(px(-S2))
                .rounded(move || tokens::radius())
                .transition_colors()
                .duration(motion::INSTANT)
                .hover(|s| s.bg(move || theme().accent))
                .active(|s| s.bg(move || theme().foreground.opacity(0.1)))
                .focus_visible(|s| s.outline(px(2.0)).outline_color(move || theme().ring))
                .child(
                    icon(IconName::ChevronRight, IconSize::Sm)
                        .text_color(move || theme().muted_foreground)
                        .rotate(move || deg(if open() { 90.0 } else { 0.0 }))
                        .transition_transform()
                        .duration(move || motion::ms(BASE))
                        .ease_in_out(),
                )
                .child(text(title).text_size(tokens::body_size()).font_weight(FontWeight::MEDIUM)),
        )
}

/// A card surface (`radius-lg`, card background, hairline border).
pub fn surface() -> View {
    view()
        .p(px(S4))
        .gap(px(S3))
        .rounded(move || tokens::radius_lg())
        .border(tokens::separator_width())
        .border_color(move || theme().border)
        .bg(move || theme().card)
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum BadgeVariant {
    Neutral,
    Inverse,
    Success,
}

pub fn badge(label: impl Fn() -> SharedString + 'static, variant: BadgeVariant) -> View {
    let (bg, fg): (fn() -> AdaptiveColor, fn() -> AdaptiveColor) = match variant {
        BadgeVariant::Neutral => (|| theme().muted, || theme().muted_foreground),
        BadgeVariant::Inverse => (tokens::inverse, tokens::inverse_foreground),
        BadgeVariant::Success => (|| tokens::success().opacity(0.15), tokens::success),
    };
    view()
        .h(px(18.0))
        .px(px(6.0))
        .justify_center()
        .rounded(px(4.0))
        .bg(move || bg())
        .child(text(label).text_xs().font_weight(FontWeight::MEDIUM).text_color(move || fg()))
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
        .child(text(title).text_sm().font_weight(FontWeight::MEDIUM).text_center())
        .child(detail.map(|d| text(d).text_xs().text_center().text_color(move || theme().muted_foreground)))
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
        .rounded(px(4.0))
        .bg(move || tokens::skeleton())
        .bind_opacity(&pulse)
        .accessibility_elements_hidden(true)
}

/// A small spinner: a ring with one bright arc, rotating; static under reduced motion.
pub fn spinner() -> View {
    let turn = animated_value(0.0);
    if !motion::reduced() {
        turn.keyframes([Keyframe::new(0.0), Keyframe::new(360.0)], KeyframeTiming::new(800.0).easing(Easing::Linear).infinite());
    }
    view()
        .size(px(14.0))
        .rounded_full()
        .border_2()
        .border_color(move || theme().muted)
        .border_t_color(move || theme().muted_foreground)
        .bind_rotate(&turn)
        .role(AccessibilityRole::Progressbar)
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum BannerVariant {
    Warning,
    Danger,
    Info,
}

/// A full-width notice line; appears by expanding its row (`animate_layout`, `BASE`) and fading in.
pub fn banner(variant: BannerVariant, message: impl Fn() -> SharedString + 'static, action: Option<AnyElement>) -> View {
    let (ic, fg, bg): (IconName, fn() -> AdaptiveColor, fn() -> AdaptiveColor) = match variant {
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
        .rounded(move || tokens::radius())
        .bg(move || bg())
        .bind_motion(&enter)
        .role(AccessibilityRole::Alert)
        .child(icon(ic, IconSize::Sm).text_color(move || fg()))
        .child(text(message).flex_1().text_xs().text_color(move || theme().foreground))
        .child(action)
}
