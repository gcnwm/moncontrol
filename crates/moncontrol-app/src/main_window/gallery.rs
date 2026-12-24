//! Debug builds only: every `ui` component in each variant, size and state, plus the tray
//! panel at its real width.

use crate::i18n;
use crate::panel;
use crate::ui::{self, BadgeVariant, BannerVariant, Choice, IconName, SegOption, Size, Variant};
use nsh_base::theme;
use nsh_core::prelude::*;

fn label(s: &'static str) -> impl Fn() -> SharedString + Copy {
    move || s.into()
}

fn group(name: &'static str, body: impl IntoElement) -> impl IntoElement {
    ui::form_group(Some(ui::txt(label(name))), [view().py(px(ui::tokens::S3)).child(body).into_element()], None)
}

fn wrap() -> View {
    view().flex_row().flex_wrap().items_center().gap(px(ui::tokens::S2))
}

/// The gallery's title-bar commands: the trailing slot of the band, as a page uses it.
pub fn title_actions() -> AnyElement {
    view()
        .flex_row()
        .items_center()
        .gap(px(ui::tokens::S2))
        .child(ui::btn(label("Back up profiles…"), Variant::Secondary, Size::Sm, || {
            ui::toast(ui::Tone::Info, "Title-bar action")
        }))
        .child(ui::more_menu(
            label("More profile actions"),
            vec![
                ui::MenuEntry::Action {
                    label: ui::txt(label("Import Gaming Intelligence profiles…")),
                    destructive: false,
                    on_select: Box::new(|| {}),
                },
                ui::MenuEntry::Action {
                    label: ui::txt(label("Restore profiles…")),
                    destructive: false,
                    on_select: Box::new(|| {}),
                },
            ],
        ))
        .into_element()
}

/// The picture modes' keys (the first model's) and their names in the current language.
fn modes() -> &'static [&'static str] {
    moncontrol_protocol::MODELS[0].id.picture_modes()
}

fn mode_name(key: &str) -> SharedString {
    i18n::mode_label(key, i18n::current()).into()
}

/// A slider with its editable value readout on local state.
fn editable_slider(name: &'static str, disabled: bool) -> impl IntoElement {
    let value = signal(40);
    let draft = signal(None::<i32>);
    let committed = computed(move || value.get());
    view()
        .flex_row()
        .items_center()
        .gap(px(ui::tokens::S2))
        .w(px(ui::tokens::SLIDER_W))
        .child(ui::value_slider(
            committed,
            draft,
            0,
            100,
            label(name),
            disabled,
            || {},
            move |v| {
                value.set(v);
                draft.set(None);
            },
        ))
        .child(ui::value_readout(
            move || draft.get().unwrap_or_else(|| value.get()),
            0,
            100,
            label(name),
            move || SharedString::from(format!("{name}, {}, edit", value.get())),
            move || disabled,
            || false,
            label("Communicating"),
            move || move |v| value.set(v),
        ))
}

/// Disclosures, the color field and the tab strip, on local state (nothing here writes the monitor).
fn disclosures_colors_tabs() -> impl IntoElement {
    let detect = signal(true);
    let level = signal(1);
    let six_axis = signal(false);
    let rgb = signal([255, 64, 0]);
    // The current mode (the device's, here local) and how many presses the strip reported.
    let mode = signal(3usize);
    let presses = signal(0u32);
    let switch_row = ui::row(
        0,
        None,
        label("Static Screen Detection"),
        Some(Box::new(label("Its settings show only while it is on."))),
        ui::toggle_switch(Prop::bind(move || detect.get()), label("Static Screen Detection"), false, move |v| {
            detect.set(v)
        }),
    );
    let child = |name: &'static str| {
        ui::row(
            0,
            None,
            label(name),
            None,
            ui::segmented(
                vec![
                    SegOption { value: 0, label: Box::new(label("Low")) },
                    SegOption { value: 1, label: Box::new(label("Middle")) },
                    SegOption { value: 2, label: Box::new(label("High")) },
                ],
                move || level.get(),
                || false,
                move |v| level.set(v),
            ),
        )
        .into_element()
    };
    let tabs = modes()
        .iter()
        .enumerate()
        .map(|(i, &key)| {
            let tab = ui::TabItem::new(i, key, move || mode_name(key));
            // Modes 8… stand for "Not saved": disabled, a dot, and the reason as their hint.
            if i >= 8 {
                tab.disabled(|| true)
                    .dot(|| true)
                    .hint(|| Some("Not saved yet. Select this mode once on the monitor.".into()))
            } else {
                tab
            }
        })
        .collect();
    view()
        .gap(px(ui::tokens::S4))
        .child(group(
            "PositionPicker",
            view()
                .gap(px(ui::tokens::S3))
                .test_id("gallery-position-picker")
                .child(position_example(false))
                .child(position_example(true)),
        ))
        .child(ui::form_group(
            Some(ui::txt(label("SwitchDisclosure"))),
            [ui::switch_disclosure(
                switch_row,
                move || detect.get(),
                [child("Static Screen: Level"), child("Static Screen: Area")],
            )
            .test_id("gallery-switch-disclosure")
            .into_element()],
            Some(ui::txt(label("Turn the switch off: its two rows leave with a clipped height."))),
        ))
        .child(ui::disclosure(
            label("Disclosure (starts collapsed)"),
            move || six_axis.get(),
            move |v| six_axis.set(v),
            ui::form_card([
                ui::row(0, None, label("Red hue"), None, ui::badge(label("0"), BadgeVariant::Neutral))
                    .test_id("gallery-disclosed-row")
                    .into_element(),
                ui::row(0, None, label("Red saturation"), None, ui::badge(label("0"), BadgeVariant::Neutral))
                    .into_element(),
            ]),
        ))
        .child(group(
            "ColorField",
            wrap()
                .child(ui::color_field(
                    move || Some(rgb.get()),
                    ui::ColorLabels {
                        swatch: ui::txt(label("Crosshair color")),
                        area: ui::txt(label("Saturation and brightness")),
                        hue: ui::txt(label("Hue")),
                        channels: [ui::txt(label("Red")), ui::txt(label("Green")), ui::txt(label("Blue"))],
                        done: ui::txt(label("Done")),
                    },
                    || false,
                    move |_, c| rgb.set(c),
                ))
                .child(ui::color_field(
                    || Some([0, 160, 255]),
                    ui::ColorLabels {
                        swatch: ui::txt(label("Disabled color")),
                        area: ui::txt(label("Saturation and brightness")),
                        hue: ui::txt(label("Hue")),
                        channels: [ui::txt(label("Red")), ui::txt(label("Green")), ui::txt(label("Blue"))],
                        done: ui::txt(label("Done")),
                    },
                    || true,
                    |_, _| {},
                )),
        ))
        .child(group(
            "TextBox",
            view().h(px(ui::tokens::H_MD * 2.0)).child(ui::text_box(
                || "USB:          1462:3FA4 interface 0\nModel index:  142\n".repeat(4),
                || "Sample report".into(),
            )),
        ))
        .child(group(
            "TabStrip",
            view()
                .gap(px(ui::tokens::S2))
                // A press "switches" at once here (the Modes page asks the monitor, which asks to
                // confirm the write); the block follows the value.
                .child(ui::tab_strip(
                    tabs,
                    move || Some(mode.get()),
                    label("Picture modes"),
                    move |i| {
                        presses.update(|n| *n += 1);
                        mode.set(i);
                    },
                ))
                .child(
                    text(move || format!("Selected: {} · presses: {}", mode_name(modes()[mode.get()]), presses.get()))
                        .text_size(ui::tokens::caption_size())
                        .text_color(move || theme().muted_foreground),
                ),
        ))
}

/// Independent local drafts: gallery gestures never reach the store or a device.
fn position_example(disabled: bool) -> View {
    use ui::position_picker::{PositionBounds, PositionLabels, ReticleAppearance, position_picker};
    let position = signal([1944, 1080]);
    let picker = position_picker(
        PositionBounds { min_x: 0, max_x: 3840, min_y: 0, max_y: 2160 },
        move || position.get(),
        ReticleAppearance {
            icon: Box::new(|| IconName::Crosshair(1)),
            size: Box::new(|| 1),
            rgb: Box::new(move || disabled.then_some([0, 0, 0])),
        },
        PositionLabels {
            preview: ui::txt(label(if disabled { "Disabled position preview" } else { "Position preview" })),
            value_text: Box::new(|[x, y]| format!("X {x}, Y {y}").into()),
            hint: ui::txt(label(
                "Drag to position; release to apply. Arrows: 1 px; Shift+Arrow / PageUp / PageDown: 100 px. Escape cancels.",
            )),
            x_name: ui::txt(label("Position X")),
            y_name: ui::txt(label("Position Y")),
            x_edit: Box::new(|v| format!("Position X, {v}, edit").into()),
            y_edit: Box::new(|v| format!("Position Y, {v}, edit").into()),
        },
        move || disabled,
        |_| false,
        label("Communicating"),
        move || move |_, to| position.set(to),
    );
    view()
        .test_id(if disabled { "gallery-position-disabled" } else { "gallery-position-enabled" })
        .flex_row()
        .items_center()
        .gap(px(ui::tokens::S3))
        .child(
            view()
                .flex_1()
                .min_w(px(0.0))
                .gap(px(ui::tokens::S2))
                .child(text(if disabled { "Disabled" } else { "Position" }).text_size(ui::tokens::body_size()))
                .child(picker.coordinates),
        )
        .child(picker.preview)
}

pub fn page() -> impl IntoElement {
    let on = signal(true);
    let seg = signal(1);
    let pick = signal(SharedString::from("b"));
    let draft = signal(None::<i32>);
    let level = computed(|| 40);
    let num = signal(15);
    let variants = [
        ("primary", Variant::Primary),
        ("secondary", Variant::Secondary),
        ("ghost", Variant::Ghost),
        ("outline", Variant::Outline),
        ("danger", Variant::Danger),
    ];
    view()
        .gap(px(ui::tokens::S4))
        .child(crate::device::demo_write_feedback().map(|note| {
            text(note).test_id("demo-write-feedback").text_size(ui::tokens::caption_size()).text_color(move || theme().muted_foreground)
        }))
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
                .child(view().w(px(240.0)).child(ui::value_slider(level, draft, 0, 100, label("Brightness"), false, || {}, |_| {})))
                .child(editable_slider("Brightness", false))
                .child(editable_slider("Brightness (disabled)", true)),
        ))
        .child(group(
            "Badge · Banner · Spinner · Skeleton",
            view()
                .gap(px(ui::tokens::S3))
                .child(wrap().child(ui::badge(label("HDR"), BadgeVariant::Inverse)).child(ui::badge(label("Neutral"), BadgeVariant::Neutral)).child(ui::badge(label("Current"), BadgeVariant::Success)).child(ui::spinner()))
                .child(ui::banner(BannerVariant::Warning, label("PIP/PBP isn't available while HDR is on"), None))
                .child(ui::banner(BannerVariant::Danger, label("The monitor did not respond"), None))
                .child(ui::banner(BannerVariant::Info, label("Cleaning — controls return in about 9 min"), None))
                .child(wrap().child(ui::skeleton(16.0, 16.0)).child(ui::skeleton(180.0, 12.0))),
        ))
        .child(group(
            "Row · Empty",
            view()
                .child(ui::row(0, Some(IconName::Sun), label("Brightness"), Some(Box::new(label("A description line"))), ui::badge(label("70"), BadgeVariant::Neutral)))
                .child(ui::row(1, None, label("Indented child"), None, view()))
                .child(ui::empty(IconName::Monitor, label("No supported monitor found"), None, Some(ui::btn(label("Retry"), Variant::Secondary, Size::Sm, || {}).into_element()))),
        ))
        .child(group(
            "IconChoice · NumberField · Menu · Field",
            view()
                .gap(px(ui::tokens::S3))
                .child(ui::icon_choice(
                    (0..8)
                        .map(|i| ui::IconOption { value: i, icon: IconName::Crosshair(i as u8), label: Box::new(move || format!("Crosshair {}", i + 1).into()) })
                        .collect(),
                    move || seg.get(),
                    || false,
                    move |v| seg.set(v),
                ))
                .child(wrap()
                    .child(ui::number_field(move || num.get(), 0, 99, label("Minutes"), false, move |v| num.set(v)))
                    .child(ui::number_field(|| 30, 0, 59, label("Disabled"), true, |_| {}))
                    .child(ui::more_menu(label("More actions"), vec![
                        ui::MenuEntry::Action { label: ui::txt(label("Back up profiles…")), destructive: false, on_select: Box::new(|| {}) },
                        ui::MenuEntry::Separator,
                        ui::MenuEntry::Action { label: ui::txt(label("Forget profiles")), destructive: true, on_select: Box::new(|| {}) },
                    ])))
                .child(ui::field(label("Duration 1"), ui::number_field(move || num.get(), 0, 99, label("Duration 1"), false, move |v| num.set(v)), Some(Box::new(label("Minutes of the first timer slot."))), move || (num.get() > 90).then(|| "Longer than the OSD offers.".into()))),
        ))
        .child(ui::form_group(
            Some(ui::txt(label("FormGroup"))),
            [
                ui::row(0, None, label("A row"), None, ui::toggle_switch(true, label("A row"), false, |_| {})).into_element(),
                ui::row(0, None, label("Another row"), Some(Box::new(label("With its description"))), view()).into_element(),
                ui::row(1, None, label("An indented child"), Some(Box::new(label("Turn on A row to change this."))), ui::toggle_switch(false, label("An indented child"), true, |_| {})).into_element(),
            ],
            Some(ui::txt(label("A footer note for the whole group."))),
        ))
        .child(disclosures_colors_tabs())
        .child(group("Toast", wrap().child(ui::btn(label("Info"), Variant::Secondary, Size::Sm, || ui::toast(ui::Tone::Info, "Info toast"))).child(ui::btn(label("Success"), Variant::Secondary, Size::Sm, || ui::toast(ui::Tone::Success, "Saved"))).child(ui::btn(label("Danger"), Variant::Secondary, Size::Sm, || ui::toast(ui::Tone::Danger, "Sent, but 1 value read back differently"))).child(ui::btn(label("Long"), Variant::Secondary, Size::Sm, || ui::toast(ui::Tone::Info, "A long message wraps inside the toast, which never grows wider than its maximum width, and stays centered at the bottom of the window.")))))
        .child(group("Tray panel", view().test_id("gallery-tray-panel").w(px(ui::tokens::PANEL_W)).h(move || px(crate::tray::panel_height())).border_1().border_color(move || theme().border).rounded(ui::tokens::radius_lg).child(panel::tray_panel())))
}
