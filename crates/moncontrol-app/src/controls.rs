//! One setting as a control row, chosen by its domain: Range / Position / Color → slider,
//! Bool → switch, a short Enum → segmented, other Enum → select; the crosshair icon is an icon
//! choice and the timer's duration a choice of its four slots. Shared by the tray panel and the
//! main window's pages; every write goes through `Store::set_setting`.
//!
//! Availability follows DESIGN.md, "States": a protocol parent gate keeps the row visible and
//! disabled with the reason; a setting the planners refuse while HDR is on says so (the rest
//! stay writable in HDR); a catalog-blocked setting is a read-only value, or "—" while the monitor
//! has it unavailable.

use crate::device::DeviceTarget;
use crate::i18n::{self, Key, Lang, option_label, setting_label, t, tf};
use crate::osd;
use crate::store::store;
use crate::ui::{self, Choice, IconName, IconOption, SegOption, Variant};
use moncontrol_protocol::catalog::{Domain, Risk};
use nsh_base::theme;
use nsh_core::prelude::*;

/// What a row can do now.
#[derive(Clone, Debug, PartialEq)]
pub enum Availability {
    Writable,
    /// Disabled; `Some` reason when it belongs on the row (a gate, HDR on the monitor, the mode).
    /// App-wide reasons (not connected, cleaning) are told once, by a banner.
    Disabled(Option<String>),
    /// Never written by MonControl (catalog `Blocked`).
    ReadOnly,
    /// `ReadOnly`, and the monitor has it unavailable for this reason: the snapshot's value may be
    /// a default it never reported, so no value is shown.
    ReadOnlyUnavailable(String),
}

impl Availability {
    fn is_read_only(&self) -> bool {
        matches!(self, Availability::ReadOnly | Availability::ReadOnlyUnavailable(_))
    }
}

/// The spinner's accessible name.
pub fn communicating() -> SharedString {
    t(Key::Communicating).into()
}

fn label(id: &str) -> String {
    setting_label(id, i18n::current())
}

/// Why `id`'s protocol parent gate is closed, if it is.
fn gate_reason(id: &str) -> Option<String> {
    let s = store();
    let model = s.model()?;
    let lang = i18n::current();
    model.parent_gates(id).iter().find(|(parent, want)| s.value(parent) != Some(*want)).map(|(parent, want)| {
        let is_bool = model.catalog().iter().any(|x| x.id == *parent && x.domain == Domain::Bool);
        if is_bool && *want == 1 {
            tf(Key::ReasonTurnOn, &[("parent", &label(parent))])
        } else {
            tf(Key::ReasonSetTo, &[("parent", &label(parent)), ("value", &option_label(parent, *want, lang))])
        }
    })
}

pub fn availability(id: &str) -> Availability {
    let s = store();
    let Some(v) = s.setting(id) else { return Availability::Disabled(None) };
    if v.available && s.experimental(id) {
        return match (s.setting_block(id), s.experimental_block()) {
            (Some(_), _) => Availability::Disabled(None),
            (None, Some(reason)) => Availability::Disabled(Some(reason)),
            (None, None) => Availability::Writable,
        };
    }
    if v.risk == Risk::Blocked {
        if v.available {
            return Availability::ReadOnly;
        }
        // Not the gate's "Turn on … to change this.": it can't be changed here either way.
        let known = s.model().is_some_and(osd::menus_known);
        let reason = i18n::unavailable_reason(id, i18n::current())
            .filter(|_| known)
            .unwrap_or_else(|| t(Key::ReasonUnavailable));
        return Availability::ReadOnlyUnavailable(reason.to_string());
    }
    if s.hdr() && s.model().is_some_and(|m| m.refused_in_hdr(id)) {
        return Availability::Disabled(Some(t(Key::ReasonHdrMonitor).to_string()));
    }
    if s.hdr() && matches!(id, "color_r" | "color_g" | "color_b") && !v.available {
        return Availability::Disabled(Some(t(Key::ReasonHdrMonitor).to_string()));
    }
    if s.write_block().is_some() {
        return Availability::Disabled(None);
    }
    if !v.available || !v.writable {
        let reason = gate_reason(id)
            .or_else(|| i18n::unavailable_reason(id, i18n::current()).map(str::to_string))
            .unwrap_or_else(|| t(Key::NotAvailable).to_string());
        return Availability::Disabled(Some(reason));
    }
    Availability::Writable
}

fn disabled(id: &'static str) -> impl Fn() -> bool + Copy {
    move || availability(id) != Availability::Writable
}

fn domain_of(id: &str) -> Option<Domain> {
    store().model().and_then(|m| m.catalog().iter().find(|s| s.id == id).map(|s| s.domain))
}

fn ui_offset(id: &str) -> i32 {
    store().model().and_then(|m| m.catalog().iter().find(|s| s.id == id).map(|s| s.ui_offset)).unwrap_or(0)
}

/// Whether an enum's options fit a segmented control (in either language).
fn segmented_fits(id: &str, options: &[(i32, &str)]) -> bool {
    [Lang::En, Lang::Zh].iter().all(|&lang| {
        let labels: Vec<String> = options.iter().map(|&(v, _)| option_label(id, v, lang)).collect();
        ui::segmented::fits(&labels)
    })
}

/// Whether `id`'s control is a slider with a value readout.
fn is_slider(id: &str, domain: Domain) -> bool {
    id != "crosshair_icon"
        && matches!(domain, Domain::Range { .. } | Domain::Position { .. } | Domain::Color)
        && id != "alarm_clock_preset"
}

/// The control of setting `id` (domain fixed at build: rows are made per model).
pub fn control(id: &'static str, domain: Domain) -> AnyElement {
    let s = store();
    let a11y = move || SharedString::from(label(id));
    let off = disabled(id);
    let value = move || s.shown_value(id);
    match (id, domain) {
        ("crosshair_icon", Domain::Range { min, max }) => crosshair_icons(id, min, max),
        ("alarm_clock_preset", _) => timer_duration(),
        (_, Domain::Bool) => ui::toggle_switch_with(
            Prop::bind(move || value() == Some(1)),
            a11y,
            Prop::bind(off),
            move |on| s.set_setting(id, on as i32),
            move || s.row_error(id).is_some(),
        )
        .into_element(),
        (_, Domain::Enum { options }) if segmented_fits(id, options) => ui::segmented(
            options
                .iter()
                .map(|&(v, _)| SegOption {
                    value: v,
                    label: Box::new(move || option_label(id, v, i18n::current()).into()),
                })
                .collect(),
            move || value().unwrap_or(i32::MIN),
            off,
            move |v| s.set_setting(id, v),
        )
        .accessibility_label(Prop::bind(move || Some(a11y())))
        .into_element(),
        (_, Domain::Enum { options }) => ui::choice_select(
            move || {
                options
                    .iter()
                    .map(|&(v, _)| Choice {
                        value: v.to_string().into(),
                        title: option_label(id, v, i18n::current()).into(),
                        disabled: false,
                    })
                    .collect()
            },
            move || value().map(|v| v.to_string().into()),
            move || value().map(|v| option_label(id, v, i18n::current())).unwrap_or_default().into(),
            a11y,
            Variant::Outline,
            true,
            Prop::bind(off),
            move |v| {
                if let Ok(v) = v.parse() {
                    s.set_setting(id, v)
                }
            },
        )
        .into_element(),
        (_, Domain::Range { min, max }) => slider_control(id, min, max),
        (_, Domain::Position { max }) => slider_control(id, 0, max),
        (_, Domain::Numeric) => read_only_value(id, |v| v.to_string()).into_element(),
        (_, Domain::Color) => slider_control(id, 0, 255),
    }
}

fn slider_control(id: &'static str, min: i32, max: i32) -> AnyElement {
    let s = store();
    let draft = signal(None::<i32>);
    // The aim of the drag or held key under way, from its first preview to its commit.
    let started = stored(None::<Option<(DeviceTarget, Option<&'static str>)>>);
    let committed = computed(move || s.shown_value(id).unwrap_or(min));
    // A device value arriving (after a write or a refresh) ends the draft: on a failed write
    // the thumb moves back to the device value.
    effect(move || {
        let _ = committed.get();
        untracked(|| draft.set(None));
    });
    let offset = ui_offset(id);
    let shown = move || draft.get().unwrap_or_else(|| committed.get()) + offset;
    let readout = if ui::value_entry::editable(min, max) {
        ui::value_readout(
            shown,
            min + offset,
            max + offset,
            move || SharedString::from(label(id)),
            move || SharedString::from(tf(Key::EditValue, &[("name", &label(id)), ("value", &shown().to_string())])),
            disabled(id),
            move || s.row_writing(id),
            communicating,
            move || {
                let opened = edit_aim(id);
                move |shown: i32| {
                    if edit_aim(id) != opened {
                        ui::toast(ui::Tone::Info, t(Key::WriteTargetChanged));
                        return;
                    }
                    s.set_setting(id, shown - offset);
                    draft.set(None);
                }
            },
        )
    } else {
        ui::value_entry::static_readout(shown, move || s.row_writing(id), communicating)
    };
    view()
        .flex_row()
        .items_center()
        .gap(px(ui::tokens::S2))
        .w(px(ui::tokens::SLIDER_W))
        .child(ui::value_slider(
            committed,
            draft,
            min,
            max,
            move || SharedString::from(label(id)),
            Prop::bind(disabled(id)),
            // A drag or a held key previews before it commits: pin its aim at the first preview,
            // as a typed value does, so a mode change meanwhile never retargets the commit.
            move || {
                if started.with(|a| a.is_none()) {
                    started.replace(Some(edit_aim(id)));
                }
            },
            move |v| {
                let opened = started.replace(None).unwrap_or_else(|| edit_aim(id));
                if edit_aim(id) != opened {
                    ui::toast(ui::Tone::Info, t(Key::WriteTargetChanged));
                } else {
                    s.set_setting(id, v);
                }
                // An accepted request shows through `shown_value`; a dropped one leaves no draft.
                draft.set(None);
            },
        ))
        .child(readout)
        .into_element()
}

/// What a typed value of `id` is aimed at: the displayed monitor and, for a mode-scoped setting,
/// the picture mode on screen. A field opened on one aim never writes to another.
fn edit_aim(id: &str) -> Option<(DeviceTarget, Option<&'static str>)> {
    let r = untracked(|| store().read())?;
    let mode = if r.model.mode_scoped_settings().contains(&id) { r.model.recognized_mode(&r.values) } else { None };
    Some((r.target(), mode))
}

/// The crosshair's two catalogued coordinates as one screen-space draft and precision bar.
pub fn crosshair_position_row(ids: [&'static str; 2], level: u8) -> Option<ui::FormItem> {
    use ui::position_picker::{PositionBounds, PositionLabels, ReticleAppearance, position_picker};
    let Domain::Position { max: max_x } = domain_of(ids[0])? else { return None };
    let Domain::Position { max: max_y } = domain_of(ids[1])? else { return None };
    let s = store();
    let off = move || ids.iter().any(|id| availability(id) != Availability::Writable);
    let value = move || [s.shown_value(ids[0]).unwrap_or(0), s.shown_value(ids[1]).unwrap_or(0)];
    let picker = position_picker(
        PositionBounds { min_x: 0, max_x, min_y: 0, max_y },
        value,
        ReticleAppearance {
            icon: Box::new(move || IconName::Crosshair(s.shown_value("crosshair_icon").unwrap_or(0).clamp(0, 7) as u8)),
            size: Box::new(move || s.shown_value("crosshair_size").unwrap_or(1)),
            rgb: Box::new(move || {
                (s.shown_value("crosshair_color_mode") == Some(1)).then(|| {
                    [
                        s.shown_value("crosshair_r").unwrap_or(255),
                        s.shown_value("crosshair_g").unwrap_or(255),
                        s.shown_value("crosshair_b").unwrap_or(255),
                    ]
                })
            }),
        },
        PositionLabels {
            preview: ui::txt(|| t(Key::CrosshairPositionLabel).into()),
            value_text: Box::new(|[x, y]| {
                tf(Key::CrosshairPositionValue, &[("x", &x.to_string()), ("y", &y.to_string())]).into()
            }),
            hint: ui::txt(|| t(Key::CrosshairPositionHint).into()),
            x_name: ui::txt(move || label(ids[0]).into()),
            y_name: ui::txt(move || label(ids[1]).into()),
            x_edit: Box::new(move |v| {
                tf(Key::EditValue, &[("name", &label(ids[0])), ("value", &v.to_string())]).into()
            }),
            y_edit: Box::new(move |v| {
                tf(Key::EditValue, &[("name", &label(ids[1])), ("value", &v.to_string())]).into()
            }),
        },
        off,
        move |axis| s.row_writing(ids[axis]),
        communicating,
        move || {
            let opened = ids.map(edit_aim);
            move |from, to| {
                if ids.map(edit_aim) != opened {
                    ui::toast(ui::Tone::Info, t(Key::WriteTargetChanged));
                    return;
                }
                s.set_position(ids, from, to);
            }
        },
    );
    let error = move || ids.iter().find_map(|id| s.row_error(id));
    let reason = description(ids[0], false);
    let row = view()
        .test_id("crosshair-position")
        // With enlarged text the preview takes the next line: a press on it moves the crosshair,
        // so it never lies over the coordinate fields.
        .flex_row()
        .flex_wrap()
        .content_center()
        .items_center()
        .justify_end()
        .gap(px(ui::tokens::S3))
        .py(px(ui::tokens::S2))
        .pl(px(f32::from(level) * ui::tokens::INDENT))
        .child(
            view()
                .flex_1()
                .min_w(ui::tokens::label_min_w(ui::tokens::COORDINATES_W))
                .gap(px(ui::tokens::S2))
                .child(text(move || t(Key::CrosshairPosition)).text_size(ui::tokens::body_size()))
                .child(when(
                    move || error().is_none() && !reason().is_empty(),
                    move || {
                        text(description(ids[0], false))
                            .text_size(ui::tokens::caption_size())
                            .text_color(move || theme().muted_foreground)
                    },
                ))
                .child(when(
                    move || error().is_some(),
                    move || {
                        ui::motion::glide();
                        let enter = motion().entering(ui::motion::fade_in(ui::motion::FAST));
                        view().role(AccessibilityRole::Alert).bind_motion(&enter).child(
                            text(move || error().unwrap_or_default())
                                .text_size(ui::tokens::caption_size())
                                .text_color(ui::tokens::danger),
                        )
                    },
                ))
                .child(picker.coordinates),
        )
        .child(picker.preview);
    Some(ui::FormItem::Row(row.into_element()))
}

/// The names of the crosshair's eight icons (`crosshair_icon` 0…7), after the OSD's pictures.
fn crosshair_name(i: i32, lang: Lang) -> String {
    let (zh, en) = match i {
        0 => ("角框", "corner brackets"),
        1 => ("十字缺口", "open cross"),
        2 => ("测距", "rangefinder"),
        3 => ("斜十字", "diagonal ticks"),
        4 => ("圆括号", "circle brackets"),
        5 => ("三角", "triangle"),
        6 => ("加号", "plus"),
        _ => ("圆点", "dot"),
    };
    let n = i + 1;
    if lang == Lang::Zh { format!("准星 {n}：{zh}") } else { format!("Crosshair {n}: {en}") }
}

fn crosshair_icons(id: &'static str, min: i32, max: i32) -> AnyElement {
    let s = store();
    ui::icon_choice(
        (min..=max)
            .map(|i| IconOption {
                value: i,
                icon: IconName::Crosshair(i as u8),
                label: Box::new(move || crosshair_name(i, i18n::current()).into()),
            })
            .collect(),
        move || s.shown_value(id).unwrap_or(i32::MIN),
        disabled(id),
        move |v| s.set_setting(id, v),
    )
    .accessibility_label(Prop::bind(move || Some(SharedString::from(label(id)))))
    .into_element()
}

/// "mm:ss" of timer slot `n` (1…4), from its minute and second settings.
pub fn slot_label(n: i32) -> String {
    let s = store();
    let min = s.value(&format!("alarm_clock_min_{n}")).unwrap_or(0);
    let sec = s.value(&format!("alarm_clock_sec_{n}")).unwrap_or(0);
    format!("{min}:{sec:02}")
}

/// The timer's duration: one of its four slots, each labelled with its time.
fn timer_duration() -> AnyElement {
    let s = store();
    let id = "alarm_clock_preset";
    ui::segmented(
        (1..=4).map(|n| SegOption { value: n, label: Box::new(move || slot_label(n).into()) }).collect(),
        move || s.shown_value(id).unwrap_or(i32::MIN),
        disabled(id),
        move |v| s.set_setting(id, v),
    )
    .accessibility_label(Prop::bind(move || Some(SharedString::from(label(id)))))
    .into_element()
}

/// The value of read-only setting `id` as the monitor reports it; `None` while unavailable.
pub fn read_only_reading(id: &str) -> Option<i32> {
    store().setting(id).filter(|v| v.available).map(|v| v.value)
}

/// The name of value `v` of setting `id` on the connected model.
pub fn value_label(id: &str, v: i32) -> String {
    let s = store();
    // A model with its own option list never borrows a name from another's.
    match s.setting(id) {
        Some(own) if !s.model().is_some_and(osd::menus_known) => {
            i18n::reported_label(own.domain, own.ui_value, v, i18n::current())
        }
        _ => option_label(id, v, i18n::current()),
    }
}

/// The muted value of a read-only setting: `shown` of the reading, "—" while there is none.
pub fn read_only_value(id: &'static str, shown: impl Fn(i32) -> String + 'static) -> impl IntoElement {
    text(move || read_only_reading(id).map_or_else(|| "—".to_string(), &shown))
        .text_size(ui::tokens::body_size())
        .tabular_nums()
        .text_color(move || theme().muted_foreground)
}

/// The row's description: the reason while disabled for its own sake, the read-only note, or
/// its note for people.
pub fn description(id: &'static str, show_notes: bool) -> impl Fn() -> SharedString {
    move || {
        let known = store().model().is_some_and(osd::menus_known);
        let note = if show_notes && known { i18n::setting_note(id, i18n::current()) } else { None };
        match availability(id) {
            Availability::Disabled(Some(reason)) | Availability::ReadOnlyUnavailable(reason) => reason.into(),
            Availability::ReadOnly if osd::READINGS.contains(&id) => note.unwrap_or_default().into(),
            Availability::ReadOnly => match note {
                Some(n) => i18n::sentences(t(Key::ChangeOnMonitor), n).into(),
                None => t(Key::ChangeOnMonitor).into(),
            },
            _ => note.unwrap_or_default().into(),
        }
    }
}

/// A full row for setting `id`: icon, label, description, the control (or its read-only value),
/// and a spinner while its write is in flight. `None` when the connected model has no such
/// setting.
pub fn setting_row(id: &'static str, level: u8, icon: Option<IconName>, show_notes: bool) -> Option<View> {
    let domain = domain_of(id)?;
    let s = store();
    let read_only = move || availability(id).is_read_only();
    let control_or_value = when(move || !read_only(), move || control(id, domain))
        .otherwise(move || read_only_value(id, move |v| value_label(id, v)));
    // A slider's spinner is in its value readout; every other control has an overlay before it.
    let trailing = if is_slider(id, domain) {
        view().flex_row().items_center().child(control_or_value)
    } else {
        ui::busy_overlay(move || s.row_writing(id), communicating, control_or_value)
    };
    let describe = description(id, show_notes);
    // One level in, the parent names the subject: the short in-context label ("Reducing Level");
    // the control keeps the full one as its accessible name.
    let shown = move || if level > 0 { i18n::context_label(id, i18n::current()) } else { label(id) };
    let error: Box<dyn Fn() -> Option<SharedString>> = Box::new(move || s.row_error(id).map(Into::into));
    Some(
        ui::row_with_error(level, icon, move || shown().into(), Some(Box::new(describe)), Some(error), trailing)
            .test_id(id),
    )
}

/// A row of a page: `setting_row` placed by the OSD rules (indent, Custom-only reveal with its
/// own divider).
pub fn page_row(id: &'static str) -> Option<ui::FormItem> {
    page_row_at(id, u8::from(osd::indented(id)))
}

/// [`page_row`] at hierarchy `level` (a switch disclosure's children are one level in).
pub fn page_row_at(id: &'static str, level: u8) -> Option<ui::FormItem> {
    match osd::custom_only(id).filter(|_| store().model().is_some_and(osd::menus_known)) {
        None => setting_row(id, level, None, true).map(|r| ui::FormItem::Row(r.into_element())),
        Some((selector, want)) => {
            domain_of(id)?;
            let s = store();
            Some(ui::FormItem::Revealed(
                when(
                    move || s.value(selector) == Some(want),
                    move || {
                        ui::motion::glide();
                        let enter = motion().entering(ui::motion::fade_in(ui::motion::FAST));
                        setting_row(id, level, None, true).map(|r| ui::divided(r).bind_motion(&enter))
                    },
                )
                .into_element(),
            ))
        }
    }
}

/// A Bool setting's row whose `children` exist only while the setting is on (the OSD hides them
/// while their parent is off). `None` when the model has no such setting.
pub fn switch_disclosure(id: &'static str, children: Vec<ui::FormItem>) -> Option<AnyElement> {
    let row = setting_row(id, 0, None, true)?;
    let s = store();
    Some(ui::switch_disclosure(row, move || s.value(id) == Some(1), children).into_element())
}

/// A setting's row whose `children` exist only while HDR is on (as on the OSD); the row itself
/// is always there (greyed in SDR). `None` when the model has no such setting.
pub fn hdr_disclosure(id: &'static str, children: Vec<ui::FormItem>) -> Option<AnyElement> {
    let row = setting_row(id, 0, None, true)?;
    let s = store();
    Some(ui::switch_disclosure(row, move || s.hdr(), children).into_element())
}

/// A group the user expands and collapses, its state kept in the preferences under `id`
/// (`default_open` until the user chooses).
pub fn disclosure(
    id: &'static str,
    title: impl Fn() -> SharedString + 'static,
    default_open: bool,
    content: impl IntoElement,
) -> AnyElement {
    let s = store();
    ui::disclosure(
        title,
        move || s.prefs().group_open(id, default_open),
        move |open| s.update_prefs(|p| p.set_group_open(id, open)),
        content,
    )
    .into_element()
}

/// An RGB color of three `Color` settings (`ids`: red, green, blue) as a color field: when the
/// user commits it (Done, a press outside; Escape drops it), only the channels that changed are
/// written, in R, G, B order, each planned,
/// confirmed if needed and verified on its own (`Store::set_settings`). A color chosen while
/// another write is in flight is written once it ends. `None` when the model lacks one of them.
pub fn color_setting(ids: [&'static str; 3], name: impl Fn() -> SharedString + 'static) -> Option<AnyElement> {
    for id in ids {
        domain_of(id)?;
    }
    let s = store();
    let rgb = move || Some([s.value(ids[0])?, s.value(ids[1])?, s.value(ids[2])?]);
    let channel = move |i: usize| -> ui::TextFn { Box::new(move || label(ids[i]).into()) };
    Some(
        ui::color_field(
            rgb,
            ui::ColorLabels {
                swatch: Box::new(name),
                area: Box::new(|| t(Key::ColorArea).into()),
                hue: Box::new(|| t(Key::ColorHue).into()),
                channels: [channel(0), channel(1), channel(2)],
                done: Box::new(|| t(Key::Done).into()),
            },
            move || ids.iter().any(|id| availability(id) != Availability::Writable),
            // `set_color` writes only the channels edited since the popover opened, waits for the
            // monitor itself, and drops an older commit's unsent channels.
            move |from, want| s.set_color(ids, from, want),
        )
        .into_element(),
    )
}

/// An RGB triple (`ids`) as one "Custom color" row with a color field, shown while `selector`
/// is `want` (Custom), as Custom-only fields are; one level in at `level`.
pub fn custom_color_row(ids: [&'static str; 3], selector: &'static str, want: i32, level: u8) -> Option<ui::FormItem> {
    for id in ids {
        domain_of(id)?;
    }
    let s = store();
    Some(ui::FormItem::Revealed(
        when(
            move || s.value(selector) == Some(want),
            move || {
                ui::motion::glide();
                let enter = motion().entering(ui::motion::fade_in(ui::motion::FAST));
                let trailing = ui::busy_overlay(
                    move || ids.iter().any(|id| s.row_writing(id)),
                    communicating,
                    color_setting(ids, || t(Key::CustomColor).into()).unwrap_or_else(|| view().into_element()),
                );
                ui::divided(ui::row(level, None, || t(Key::CustomColor).into(), None, trailing).test_id("custom-color"))
                    .bind_motion(&enter)
            },
        )
        .into_element(),
    ))
}
