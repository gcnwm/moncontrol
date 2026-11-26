//! One setting as a control row, chosen by its domain: Range / Position / Color → slider,
//! Bool → switch, Enum of ≤ 3 → segmented, other Enum → select. Shared by the tray panel,
//! the dashboard and the settings page; every write goes through `Store::set_setting`.

use crate::i18n::{self, option_label, setting_label, t, Key};
use crate::store::store;
use crate::ui::{self, Choice, IconName, SegOption, Variant};
use moncontrol_protocol::catalog::Domain;
use nsh_base::theme;
use nsh_core::prelude::*;

/// Why this setting cannot be written now, if it cannot.
fn blocked_reason(id: &'static str) -> Option<String> {
    let s = store();
    if let Some(reason) = s.write_block() {
        return Some(reason);
    }
    match s.setting(id) {
        Some(v) if !v.available => Some(t(Key::NotAvailable).into()),
        Some(v) if !v.writable => Some(t(Key::ReadOnly).into()),
        Some(_) => None,
        None => Some(t(Key::NotConnected).into()),
    }
}

fn domain_of(id: &str) -> Option<Domain> {
    store().model().and_then(|m| m.catalog().iter().find(|s| s.id == id).map(|s| s.domain))
}

fn ui_offset(id: &str) -> i32 {
    store().model().and_then(|m| m.catalog().iter().find(|s| s.id == id).map(|s| s.ui_offset)).unwrap_or(0)
}

/// The control of setting `id` (domain fixed at build: rows are made per model).
pub fn control(id: &'static str, domain: Domain) -> AnyElement {
    let s = store();
    let label = move || SharedString::from(setting_label(id, i18n::current()));
    let disabled = move || blocked_reason(id).is_some();
    let value = move || s.value(id);
    match domain {
        Domain::Bool => ui::toggle_switch(Prop::bind(move || value() == Some(1)), label, Prop::bind(disabled), move |on| {
            s.set_setting(id, on as i32)
        })
        .into_element(),
        Domain::Enum { options } if options.len() <= 3 => ui::segmented(
            options
                .iter()
                .map(|&(v, _)| SegOption { value: v, label: Box::new(move || option_label(id, v, i18n::current()).into()) })
                .collect(),
            move || value().unwrap_or(i32::MIN),
            disabled,
            move |v| s.set_setting(id, v),
        )
        .into_element(),
        Domain::Enum { options } => ui::choice_select(
            move || {
                options
                    .iter()
                    .map(|&(v, _)| Choice { value: v.to_string().into(), title: option_label(id, v, i18n::current()).into(), disabled: false })
                    .collect()
            },
            move || value().map(|v| v.to_string().into()),
            move || value().map(|v| option_label(id, v, i18n::current())).unwrap_or_default().into(),
            label,
            Variant::Outline,
            true,
            Prop::bind(disabled),
            move |v| {
                if let Ok(v) = v.parse() {
                    s.set_setting(id, v)
                }
            },
        )
        .into_element(),
        Domain::Range { min, max } => slider_control(id, min, max),
        Domain::Position { max } => slider_control(id, 0, max),
        Domain::Color => slider_control(id, 0, 255),
    }
}

fn slider_control(id: &'static str, min: i32, max: i32) -> AnyElement {
    let s = store();
    let draft = signal(None::<i32>);
    let committed = computed(move || s.value(id).unwrap_or(min));
    // A device value arriving (after a write or a refresh) ends the draft: on a failed write
    // the thumb moves back to the device value.
    effect(move || {
        let _ = committed.get();
        untracked(|| draft.set(None));
    });
    let offset = ui_offset(id);
    view()
        .flex_row()
        .items_center()
        .gap(px(ui::tokens::S2))
        .w(px(168.0))
        .child(ui::value_slider(
            committed,
            draft,
            min,
            max,
            move || SharedString::from(setting_label(id, i18n::current())),
            Prop::bind(move || blocked_reason(id).is_some()),
            move |v| s.set_setting(id, v),
        ))
        .child(
            text(move || (draft.get().unwrap_or_else(|| committed.get()) + offset).to_string())
                .w(px(32.0))
                .text_sm()
                .tabular_nums()
                .text_right()
                .text_color(move || theme().muted_foreground),
        )
        .into_element()
}

/// A full row for setting `id`: icon, label, notes (optional), the control, and a spinner
/// while its write is in flight. `None` when the connected model has no such setting.
pub fn setting_row(id: &'static str, level: u8, icon: Option<IconName>, show_notes: bool) -> Option<View> {
    let domain = domain_of(id)?;
    let s = store();
    let has_notes = show_notes && i18n::setting_note(id, i18n::Lang::En).is_some();
    let writable = move || s.setting(id).is_some_and(|v| v.writable);
    let trailing = view()
        .flex_row()
        .items_center()
        .gap(px(ui::tokens::S2))
        .child(when(move || s.writing() == Some(id), || {
            let delay = motion().entering(ui::motion::fade_in(ui::motion::FAST).timing(|t| t.delay(150.0)));
            ui::spinner().bind_motion(&delay)
        }))
        .child(
            when(writable, move || control(id, domain)).otherwise(move || {
                text(move || s.setting(id).map(|v| option_label(id, v.value, i18n::current())).unwrap_or_default())
                    .text_sm()
                    .tabular_nums()
                    .text_color(move || theme().muted_foreground)
            }),
        );
    let description: Option<Box<dyn Fn() -> SharedString>> = has_notes.then(|| {
        Box::new(move || i18n::setting_note(id, i18n::current()).unwrap_or_default().into())
            as Box<dyn Fn() -> SharedString>
    });
    Some(ui::row(level, icon, move || setting_label(id, i18n::current()).into(), description, trailing).test_id(id))
}
