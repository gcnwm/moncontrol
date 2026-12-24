//! `ColorField`: a swatch button showing an RGB color (with its hex value) that opens a popover
//! holding `nsh_base`'s color picker: a saturation / brightness area, a hue slider and the red,
//! green and blue channels typed as numbers, and a Done button. The popover is a draft: Done, a
//! press outside or the swatch again commit the color chosen once, and the caller writes only the
//! channels that changed since it opened ([`changed_channels`]); Escape closes it and drops the draft. The keyboard
//! focus goes back to the swatch as it closes.
//!
//! The popover grows from the swatch sliding 8pt (`SLOW`, ease-out) and leaves in `BASE`, as
//! menus and selects do; under reduced motion it appears at once.

use super::button::{Size, Variant, btn, pressable};
use super::form::TextFn;
use super::motion::{self as m, BASE, D2, PRESS};
use super::select::popup_surface;
use super::tokens::{
    self, CHANNEL_W, COLOR_AREA_H, COLOR_POPOVER_W, COLOR_THUMB, COLOR_TRACK_H, H_SM, ICON, S0, S1, S2, S3,
};
use nsh_base::{ColorChannel, ColorFormat, ColorPickerEvent, ColorSpace, OpenChangeReason, PopoverEvent};
use nsh_base::{color_area, color_field as channel_field, color_picker, color_slider, color_swatch, popover, theme};
use nsh_core::Color;
use nsh_core::element::StyleRefinement;
use nsh_core::prelude::*;

/// The channels of `to` that differ from `from`, in R, G, B order: `(index, value)`.
pub fn changed_channels(from: [i32; 3], to: [i32; 3]) -> Vec<(usize, i32)> {
    (0..3).filter(|&i| from[i] != to[i]).map(|i| (i, to[i])).collect()
}

fn hsla_of(rgb: [i32; 3]) -> Hsla {
    let c = |v: i32| v.clamp(0, 255) as u8;
    Hsla::from(Color::rgba(c(rgb[0]), c(rgb[1]), c(rgb[2]), 255))
}

/// `#rrggbb` (the picker's hex) → its channels.
fn parse_hex(hex: &str) -> Option<[i32; 3]> {
    let h = hex.strip_prefix('#')?;
    if h.len() < 6 {
        return None;
    }
    let ch = |i: usize| i32::from_str_radix(h.get(i..i + 2)?, 16).ok();
    Some([ch(0)?, ch(2)?, ch(4)?])
}

fn hex_of(rgb: [i32; 3]) -> SharedString {
    format!("#{:02X}{:02X}{:02X}", rgb[0].clamp(0, 255), rgb[1].clamp(0, 255), rgb[2].clamp(0, 255)).into()
}

/// A thumb on the area and the slider: the control thumb's ring around the color.
fn thumb(s: StyleRefinement) -> StyleRefinement {
    s.size(px(COLOR_THUMB)).rounded_full().border_2().border_color(tokens::control_thumb).shadow_sm()
}

/// One typed channel: its letter over a number field.
fn channel(letter: &'static str, ch: ColorChannel, name: TextFn, disabled: impl Fn() -> bool + 'static) -> View {
    view()
        .gap(px(S0))
        .child(
            text(letter)
                .text_size(tokens::caption_size())
                .text_color(move || theme().muted_foreground)
                .accessibility_elements_hidden(true),
        )
        .child(
            channel_field()
                .channel(Some(ch))
                .color_space(ColorSpace::Rgb)
                .disabled(Prop::bind(disabled))
                .accessibility_label(Prop::bind(move || Some(name())))
                .w(tokens::with_text(CHANNEL_W))
                .min_h(px(H_SM))
                .px(px(S2))
                .rounded(tokens::radius)
                .border(tokens::separator_width())
                .border_color(tokens::control_border)
                .bg(move || theme().background)
                .text_size(tokens::body_size())
                .tabular_nums()
                .focus_visible(tokens::focus_ring),
        )
}

/// What screen readers call the field's parts (the caller's words, in the current language).
pub struct ColorLabels {
    /// The swatch button (its hex value is added).
    pub swatch: TextFn,
    /// The saturation and brightness area.
    pub area: TextFn,
    /// The hue slider.
    pub hue: TextFn,
    /// The red, green and blue fields.
    pub channels: [TextFn; 3],
    /// The popover's commit button ("Done").
    pub done: TextFn,
}

/// The field. `rgb` is the current color (`None` while unknown). `on_commit(from, to)` gets the
/// color shown when the popover opened and the color chosen, when the user commits it (Done, a
/// press outside the popover, the swatch again) and only when they differ, so the caller writes
/// just the channels the user edited; Escape closes the popover and drops the draft.
pub fn color_field(
    rgb: impl Fn() -> Option<[i32; 3]> + Copy + 'static,
    labels: ColorLabels,
    disabled: impl Fn() -> bool + Copy + 'static,
    on_commit: impl Fn([i32; 3], [i32; 3]) + 'static,
) -> View {
    let draft = signal(None::<[i32; 3]>);
    // The color the popover opened on: the baseline the user edits from.
    let opened_with = signal(None::<[i32; 3]>);
    let open = signal(false);
    let ColorLabels { swatch: label, area, hue, channels: [r_name, g_name, b_name], done } = labels;
    // The draft, if it changes the color; it ends either way.
    let commit = std::rc::Rc::new(move || {
        let (want, from) = (draft.get_untracked(), opened_with.get_untracked().or_else(|| untracked(rgb)));
        draft.set(None);
        if let (Some(want), Some(from)) = (want, from)
            && want != from
        {
            on_commit(from, want);
        }
    });
    let on_done = commit.clone();
    let shown = move || rgb().unwrap_or([0, 0, 0]);
    let trigger = pressable(
        nsh_base::button()
            .disabled(Prop::bind(disabled))
            .accessibility_label(Prop::bind(move || {
                Some(SharedString::from(format!("{}, {}", label(), hex_of(shown()))))
            }))
            .min_h(px(H_SM))
            .px(px(S1))
            .pr(px(S2))
            .flex_row()
            .items_center()
            .gap(px(S2))
            .rounded(tokens::radius)
            .border(tokens::separator_width())
            .border_color(tokens::control_border)
            .shadow_2xs()
            .child(
                // The color is the user's data, not a theme color.
                view()
                    .size(px(ICON))
                    .rounded(tokens::radius_sm())
                    .border(tokens::separator_width())
                    .border_color(tokens::control_border)
                    .bg(move || AdaptiveColor::from(hsla_of(shown())))
                    .accessibility_elements_hidden(true),
            )
            .child(
                text(move || hex_of(shown()))
                    .text_size(tokens::caption_size())
                    .tabular_nums()
                    .text_color(move || theme().muted_foreground),
            ),
        Variant::Outline,
        PRESS,
    );
    let picker = move || {
        // Controlled: each opening shows the monitor's color, then the user's draft.
        color_picker()
            .value(Prop::bind(move || Some(hsla_of(draft.get().unwrap_or_else(shown)))))
            .format(ColorFormat::Hex)
            .disabled(Prop::bind(disabled))
            .on_change(move |e: &ColorPickerEvent| {
                let (ColorPickerEvent::Change(_, hex) | ColorPickerEvent::ChangeEnd(_, hex)) = e;
                if let Some(c) = parse_hex(hex) {
                    draft.set(Some(c));
                }
            })
            .w(tokens::with_text(COLOR_POPOVER_W))
            .gap(px(S3))
            .child(
                color_area()
                    .accessibility_label(Prop::bind(move || Some(area())))
                    .h(px(COLOR_AREA_H))
                    .panel_style(|s| s.rounded(tokens::radius))
                    .thumb_style(thumb)
                    .thumb_class(tokens::focus_ring_class())
                    .fill_thumb(true),
            )
            .child(
                color_slider()
                    .color_space(ColorSpace::Hsb)
                    .channel(ColorChannel::Hue)
                    .accessibility_label(Prop::bind(move || Some(hue())))
                    .h(px(COLOR_THUMB))
                    .justify_center()
                    .track_style(|s| s.h(px(COLOR_TRACK_H)).rounded_full())
                    .thumb_style(thumb)
                    .thumb_class(tokens::focus_ring_class())
                    .fill_thumb(true),
            )
            .child(
                view()
                    .flex_row()
                    .items_end()
                    .gap(px(S2))
                    .child(
                        color_swatch()
                            .size(px(H_SM))
                            .rounded(tokens::radius)
                            .border(tokens::separator_width())
                            .border_color(tokens::control_border),
                    )
                    .child(channel("R", ColorChannel::Red, r_name, disabled))
                    .child(channel("G", ColorChannel::Green, g_name, disabled))
                    .child(channel("B", ColorChannel::Blue, b_name, disabled)),
            )
            .child(view().flex_row().justify_end().child(btn(done, Variant::Primary, Size::Sm, move || {
                // The app closes it: the focus goes back to the swatch as it goes.
                on_done();
                open.set(false);
            })))
    };
    view().child(
        popover()
            .placement(Placement::Bottom)
            .align(Align::Start)
            .offset(px(S1))
            .margin(px(S2))
            .popup_style(|s| popup_surface(s).p(px(S3)))
            .popup_starting_style(|s| s.opacity(0.0).translate_y(px(-D2)).scale(0.97))
            .popup_ending_style(|s| s.opacity(0.0).scale(0.97).duration(m::ms(BASE)).ease_in())
            .open(Prop::bind(move || Some(open.get())))
            .on_open_change(move |e: &PopoverEvent| match e {
                PopoverEvent::OpenChange(true, _) => {
                    draft.set(None);
                    opened_with.set(untracked(rgb));
                    open.set(true);
                }
                // Escape (or back) drops the draft; a press outside or on the swatch commits it.
                PopoverEvent::OpenChange(false, reason) => {
                    if *reason == OpenChangeReason::Cancel {
                        draft.set(None);
                    } else {
                        commit();
                    }
                    open.set(false);
                }
                _ => {}
            })
            .trigger(trigger)
            .child(picker()),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_changed_channels_in_order() {
        assert_eq!(changed_channels([10, 20, 30], [10, 20, 30]), vec![]);
        assert_eq!(changed_channels([10, 20, 30], [10, 99, 30]), vec![(1, 99)]);
        assert_eq!(changed_channels([10, 20, 30], [0, 20, 255]), vec![(0, 0), (2, 255)]);
    }

    #[test]
    fn hex_round_trips() {
        assert_eq!(parse_hex("#c80a00"), Some([200, 10, 0]));
        assert_eq!(parse_hex("#C80A00ff"), Some([200, 10, 0]));
        assert_eq!(parse_hex("c80a00"), None);
        assert_eq!(hex_of([200, 10, 0]).as_ref(), "#C80A00");
    }
}
