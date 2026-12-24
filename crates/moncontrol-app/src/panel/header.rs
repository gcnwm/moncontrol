//! Panel header: device title with the HDR badge, Clean / Open / Quit, then the picture-mode
//! select and the time since the last cleaning.

use crate::device::DeviceTarget;
use crate::i18n::{self, Key, mode_label, t};
use crate::store::store;
use crate::ui::{self, BadgeVariant, Choice, IconName, Size, Variant};
use crate::usage::format_duration;
use nsh_base::theme;
use nsh_core::element::desktop::quit;
use nsh_core::prelude::*;

pub fn header() -> impl IntoElement {
    let s = store();
    view()
        .gap(px(ui::tokens::S1))
        .child(
            view()
                .flex_row()
                .items_center()
                .gap(px(ui::tokens::S2))
                .child(
                    text(move || SharedString::from(s.info().map_or_else(|| t(Key::NotConnected), |i| i.short_name)))
                        .text_size(ui::tokens::subtitle_size())
                        .font_weight(FontWeight::MEDIUM)
                        .number_of_lines(1)
                        .role(AccessibilityRole::Header),
                )
                .child(when(
                    move || s.hdr(),
                    || {
                        let pop = motion().entering(ui::motion::grow_in(0.9, ui::motion::BASE));
                        ui::badge(|| "HDR".into(), BadgeVariant::Inverse).bind_motion(&pop)
                    },
                ))
                .child(view().flex_1())
                .child(when(move || s.info().is_some_and(|i| i.panel_protect), clean_button))
                .child(ui::icon_btn(
                    IconName::External,
                    || t(Key::OpenApp).into(),
                    Variant::Ghost,
                    Size::Sm,
                    false,
                    crate::show_main_window,
                ))
                .child(ui::icon_btn(IconName::Logout, || t(Key::Quit).into(), Variant::Ghost, Size::Sm, false, quit)),
        )
        .child(
            view()
                .flex_row()
                .items_center()
                .gap(px(ui::tokens::S2))
                .child(mode_select(Variant::Ghost))
                .child(view().flex_1())
                .child(since_clean()),
        )
}

/// Clean screen, confirmed in place: the first press turns the icon into "Confirm",
/// the second starts it, and it folds back after a few seconds. A native dialog would be a sheet
/// of this popup, which closes as soon as it loses focus.
fn clean_button() -> AnyElement {
    let s = store();
    // The arm's token and the monitor it was armed for.
    let armed = signal(None::<(u32, DeviceTarget)>);
    let next = stored(0_u32);
    // The fold-back timer lives with this control, not with the icon it replaces.
    let owner = Owner::current();
    let blocked = move || s.write_block().is_some();
    // Disarm when writes are blocked or another monitor is shown.
    effect(move || {
        let shown = s.displayed_target();
        if blocked() || armed.with_untracked(|a| a.as_ref().is_some_and(|(_, t)| Some(t) != shown.as_ref())) {
            armed.set(None);
        }
    });
    dynamic(move || {
        let is_armed = armed.with(Option::is_some);
        untracked(move || {
            if is_armed {
                view()
                    .test_id("tray-clean-confirm")
                    .child(ui::btn_with(
                        || SharedString::from(t(Key::ConfirmClean)),
                        Variant::Primary,
                        Size::Sm,
                        None,
                        Prop::bind(blocked),
                        move || {
                            if let Some((_, target)) = armed.get_untracked() {
                                armed.set(None);
                                s.start_cleaning_confirmed(target);
                            }
                        },
                    ))
                    .into_element()
            } else {
                ui::icon_btn(
                    IconName::MonitorClean,
                    || t(Key::CleanScreen).into(),
                    Variant::Ghost,
                    Size::Sm,
                    Prop::bind(blocked),
                    move || {
                        let token = next.with(|n| {
                            *n += 1;
                            *n
                        });
                        let Some(target) = s.current_target() else { return };
                        armed.set(Some((token, target)));
                        owner.run(|| {
                            set_timeout(std::time::Duration::from_secs(4), move || {
                                if armed.with_untracked(|a| a.as_ref().is_some_and(|(t, _)| *t == token)) {
                                    armed.set(None);
                                }
                            });
                        });
                    },
                )
                .into_element()
            }
        })
    })
    .into_element()
}

/// Disabled options say why.
pub fn mode_choices() -> Vec<Choice> {
    let s = store();
    let lang = i18n::current();
    let Some(model) = s.model() else { return Vec::new() };
    model
        .picture_modes()
        .iter()
        .map(|&m| {
            let current = s.mode() == Some(m);
            let reason = if current { None } else { s.mode_block(m) };
            let title = match &reason {
                Some(r) => format!("{} — {r}", mode_label(m, lang)),
                None => mode_label(m, lang),
            };
            Choice { value: m.into(), title: title.into(), disabled: reason.is_some() }
        })
        .collect()
}

/// The picture-mode select, shared with Overview.
pub fn mode_select(variant: Variant) -> impl IntoElement {
    let s = store();
    ui::choice_select(
        mode_choices,
        move || s.mode().map(SharedString::from),
        move || s.mode().map(|m| mode_label(m, i18n::current())).unwrap_or_else(|| "—".into()).into(),
        || SharedString::from(i18n::setting_label("mode", i18n::current())),
        variant,
        true,
        Prop::bind(move || s.write_block().is_some()),
        move |v| {
            let Some(model) = s.model() else { return };
            if let Some(&m) = model.picture_modes().iter().find(|m| **m == v.as_str())
                && Some(m) != s.mode()
            {
                s.switch_mode(m);
            }
        },
    )
}

fn since_clean() -> impl IntoElement {
    let s = store();
    let label =
        move || SharedString::from(s.usage().map(|u| format_duration(u.since_clean_seconds)).unwrap_or_default());
    // The figure rises in each minute it changes.
    view().tooltip(ui::tooltip::hint(|| t(Key::SinceCleanTip).into())).child(dynamic(move || {
        let l = label();
        untracked(|| {
            let enter = motion().entering(ui::motion::rise_in(ui::motion::D1, ui::motion::BASE));
            text(l)
                .text_size(ui::tokens::caption_size())
                .tabular_nums()
                .text_color(move || theme().muted_foreground)
                .bind_motion(&enter)
                .into_element()
        })
    }))
}
