//! Debug builds only: every `ui` component in each variant, size and state, plus the tray
//! panel at its real width.

use super::title;
use crate::i18n::Key;
use crate::panel;
use crate::ui::{self, BadgeVariant, BannerVariant, Choice, IconName, SegOption, Size, Variant};
use nsh_base::theme;
use nsh_core::prelude::*;

fn label(s: &'static str) -> impl Fn() -> SharedString + Copy {
    move || s.into()
}

fn group(name: &'static str, body: impl IntoElement) -> impl IntoElement {
    ui::surface()
        .child(text(name).text_sm().font_weight(FontWeight::MEDIUM).text_color(move || theme().muted_foreground))
        .child(body)
}

fn wrap() -> View {
    view().flex_row().flex_wrap().items_center().gap(px(ui::tokens::S2))
}

pub fn page() -> impl IntoElement {
    let on = signal(true);
    let seg = signal(1);
    let pick = signal(SharedString::from("b"));
    let draft = signal(None::<i32>);
    let level = computed(|| 40);
    let variants = [
        ("primary", Variant::Primary),
        ("secondary", Variant::Secondary),
        ("ghost", Variant::Ghost),
        ("outline", Variant::Outline),
        ("danger", Variant::Danger),
    ];
    view()
        .gap(px(ui::tokens::S4))
        .child(title(Key::Gallery))
        .child(group(
            "Button",
            view()
                .gap(px(ui::tokens::S2))
                .child(wrap().children(variants.iter().map(|&(n, v)| ui::btn(label(n), v, Size::Md, || {}))))
                .child(wrap().children(variants.iter().map(|&(n, v)| ui::btn(label(n), v, Size::Sm, || {}))))
                .child(wrap().children(variants.iter().map(|&(n, v)| ui::btn_with(label(n), v, Size::Md, Some(IconName::Check), true, || {})))),
        ))
        .child(group(
            "IconButton",
            wrap()
                .child(ui::icon_btn(IconName::MonitorClean, label("Clean"), Variant::Ghost, Size::Sm, false, || {}))
                .child(ui::icon_btn(IconName::External, label("Open"), Variant::Ghost, Size::Md, false, || {}))
                .child(ui::icon_btn(IconName::Logout, label("Quit"), Variant::Secondary, Size::Md, false, || {}))
                .child(ui::icon_btn(IconName::X, label("Disabled"), Variant::Outline, Size::Md, true, || {})),
        ))
        .child(group(
            "Switch · Segmented · Select · Slider",
            view()
                .gap(px(ui::tokens::S3))
                .child(wrap()
                    .child(ui::toggle_switch(Prop::bind(move || on.get()), label("Switch"), false, move |v| on.set(v)))
                    .child(ui::toggle_switch(false, label("Off"), false, |_| {}))
                    .child(ui::toggle_switch(true, label("Disabled"), true, |_| {}))
                    .child(ui::checkbox::check(false, label("Checkbox"), |_| {})))
                .child(ui::segmented(
                    vec![
                        SegOption { value: 0, label: Box::new(label("Slow")) },
                        SegOption { value: 1, label: Box::new(label("Normal")) },
                        SegOption { value: 2, label: Box::new(label("Fast")) },
                    ],
                    move || seg.get(),
                    || false,
                    move |v| seg.set(v),
                ))
                .child(ui::choice_select(
                    || vec![
                        Choice { value: "a".into(), title: "Native".into(), disabled: false },
                        Choice { value: "b".into(), title: "2.2".into(), disabled: false },
                        Choice { value: "c".into(), title: "2.6 (disabled)".into(), disabled: true },
                    ],
                    move || Some(pick.get()),
                    move || pick.get(),
                    label("Gamma"),
                    Variant::Outline,
                    false,
                    false,
                    move |v| pick.set(v),
                ))
                .child(view().w(px(240.0)).child(ui::value_slider(level, draft, 0, 100, label("Brightness"), false, |_| {}))),
        ))
        .child(group(
            "Badge · Banner · Spinner · Skeleton",
            view()
                .gap(px(ui::tokens::S3))
                .child(wrap().child(ui::badge(label("HDR"), BadgeVariant::Inverse)).child(ui::badge(label("Neutral"), BadgeVariant::Neutral)).child(ui::badge(label("Current"), BadgeVariant::Success)).child(ui::spinner()))
                .child(ui::banner(BannerVariant::Warning, label("HDR is on: settings are read-only"), None))
                .child(ui::banner(BannerVariant::Danger, label("The monitor did not respond"), None))
                .child(ui::banner(BannerVariant::Info, label("Cleaning — controls return in about 9 min"), None))
                .child(wrap().child(ui::skeleton(16.0, 16.0)).child(ui::skeleton(180.0, 12.0))),
        ))
        .child(group(
            "Row · Section · Empty",
            view()
                .child(ui::row(0, Some(IconName::Sun), label("Brightness"), Some(Box::new(label("A description line"))), ui::badge(label("70"), BadgeVariant::Neutral)))
                .child(ui::row(1, None, label("Indented child"), None, view()))
                .child(ui::section(label("Section"), move || on.get(), move || on.update(|v| *v = !*v), text("Revealed content").text_sm()))
                .child(ui::empty(IconName::Monitor, label("No supported monitor found"), None, Some(ui::btn(label("Retry"), Variant::Secondary, Size::Sm, || {}).into_element()))),
        ))
        .child(group(
            "Heatmap",
            ui::heatmap(|| Some((0..crate::exposure::CELLS).map(|i| ((i % 24) as f64 / 23.0 * 0.7 + (i / 24) as f64 / 9.0 * 0.3).min(1.0)).collect()), label("Heatmap")),
        ))
        .child(group("Toast", wrap().child(ui::btn(label("Info"), Variant::Secondary, Size::Sm, || ui::toast(ui::Tone::Info, "Info toast"))).child(ui::btn(label("Success"), Variant::Secondary, Size::Sm, || ui::toast(ui::Tone::Success, "Saved"))).child(ui::btn(label("Danger"), Variant::Secondary, Size::Sm, || ui::toast(ui::Tone::Danger, "Sent, but 1 value read back differently")))))
        .child(group("Tray panel", view().w(px(ui::tokens::PANEL_W)).h(px(crate::tray::panel_height(5))).border_1().border_color(move || theme().border).rounded(move || ui::tokens::radius_lg()).child(panel::tray_panel())))
}
