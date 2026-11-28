//! Overview: usage and panel-care quick settings.

use super::{card_title, title};
use crate::controls::setting_row;
use crate::i18n::{self, t, Key};
use crate::store::{reminder_banner_text, store};
use crate::ui::{self, BannerVariant, IconName, Size, Variant};
use crate::usage::format_duration;
use nsh_base::theme;
use nsh_core::prelude::*;

const CARE_IDS: &[&str] = &[
    "pixel_shift",
    "static_screen_detection",
    "multi_logo_detection",
    "taskbar_detection",
    "boundary_detection",
    "v_split_detection",
    "multi_icon_detection",
    "auto_dim",
];

pub fn page() -> impl IntoElement {
    view()
        .gap(px(ui::tokens::S4))
        .child(title(Key::Overview))
        .child(reminder_banner())
        .child(usage_card())
        .child(reminders_card())
        .child(care_card())
}

fn reminder_banner() -> impl IntoElement {
    let s = store();
    when(
        move || !s.pending_reminders().is_empty(),
        move || {
            ui::motion::glide();
            dynamic(move || {
                let reminders = s.pending_reminders();
                untracked(move || {
                    view()
                        .test_id("pending-reminder-banner")
                        .gap(px(ui::tokens::S2))
                        .children(reminders.into_iter().map(move |pending| {
                            let id = pending.id;
                            let p_for_text = pending.clone();
                            ui::banner(
                                BannerVariant::Warning,
                                move || reminder_banner_text(&p_for_text, i18n::current()).into(),
                                Some(
                                    ui::btn_with(
                                        || SharedString::from(t(Key::ReviewReminder)),
                                        Variant::Secondary,
                                        Size::Sm,
                                        None,
                                        false,
                                        move || s.open_reminder_dialog(id),
                                    )
                                    .into_element(),
                                ),
                            )
                            .test_id(&format!("pending-reminder-banner-{id}"))
                        }))
                        .into_element()
                })
            })
        },
    )
}

fn reminders_card() -> impl IntoElement {
    let s = store();
    when(
        move || s.info().is_none_or(|i| i.panel_protect),
        move || {
            ui::surface().child(
                ui::row(
                    0,
                    Some(IconName::Shield),
                    || t(Key::PanelProtectReminders).into(),
                    Some(Box::new(move || {
                        let key = if s.panel_reminders_enabled() {
                            Key::PanelProtectRemindersOnHint
                        } else {
                            Key::PanelProtectRemindersOffHint
                        };
                        t(key).into()
                    })),
                    ui::toggle_switch(
                        Prop::bind(move || s.panel_reminders_enabled()),
                        || t(Key::PanelProtectReminders).into(),
                        false,
                        move |on| s.set_panel_reminders(on),
                    ),
                )
                .test_id("panel-protect-reminders"),
            )
        },
    )
}

fn usage_card() -> impl IntoElement {
    let s = store();
    let fmt_date = |ms: u64| {
        let days = ms / 86_400_000;
        // Civil date from days since 1970-01-01 (Howard Hinnant's algorithm).
        let z = days as i64 + 719_468;
        let era = z.div_euclid(146_097);
        let doe = z - era * 146_097;
        let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let d = doy - (153 * mp + 2) / 5 + 1;
        let m = if mp < 10 { mp + 3 } else { mp - 9 };
        let y = yoe + era * 400 + i64::from(m <= 2);
        format!("{y}-{m:02}-{d:02}")
    };
    ui::surface()
        .child(view().flex_row().items_center().child(card_title(Key::TotalUse)).child(view().flex_1()).child(when(
            move || s.info().is_some_and(|i| i.panel_protect),
            move || {
                ui::btn_with(
                    || SharedString::from(t(Key::CleanScreen)),
                    Variant::Secondary,
                    Size::Sm,
                    Some(IconName::MonitorClean),
                    Prop::bind(move || s.write_block().is_some()),
                    move || s.start_cleaning(),
                )
            },
        )))
        .child(
            view()
                .flex_row()
                .items_end()
                .gap(px(ui::tokens::S2))
                .child(text(move || s.usage().map(|u| format_duration(u.total_seconds)).unwrap_or_else(|| "—".into())).text_2xl().font_weight(FontWeight::MEDIUM).tabular_nums())
                .child(text(move || t(Key::RecordedByApp)).text_xs().pb(px(4.0)).text_color(move || theme().muted_foreground)),
        )
        .child(
            view()
                .flex_row()
                .gap(px(ui::tokens::S6))
                .child(stat(Key::SinceClean, move || s.usage().map(|u| format_duration(u.since_clean_seconds)).unwrap_or_else(|| "—".into())))
                .child(stat(Key::LastClean, move || {
                    s.usage().and_then(|u| u.last_clean_unix_ms).map_or_else(|| t(Key::NoRecord).to_string(), fmt_date)
                })),
        )
}

fn stat(key: Key, value: impl Fn() -> String + 'static) -> impl IntoElement {
    view()
        .gap(px(2.0))
        .child(text(move || t(key)).text_xs().text_color(move || theme().muted_foreground))
        .child(text(value).text_sm().tabular_nums())
}

fn care_card() -> impl IntoElement {
    let s = store();
    ui::surface().child(card_title(Key::PanelCare)).child(dynamic(move || {
        let model = s.model();
        untracked(|| {
            view()
                .children(model.into_iter().flat_map(|m| {
                    CARE_IDS
                        .iter()
                        .filter_map(move |id| m.catalog().iter().find(|x| x.id == *id && x.group == "oled_care"))
                        .filter_map(|x| setting_row(x.id, 0, None, true))
                }))
                .into_element()
        })
    }))
}
