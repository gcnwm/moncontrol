//! Overview: what the monitor needs now (reminders, HDR, cleaning), its use and cleaning with
//! Panel Protect, and the OSD's MSI OLED Care menu (D1: OLED Care has no page of its own): Pixel
//! Shift, Static Screen Detection, the element detections and Auto DIM, each switch showing its
//! settings only while it is on.

use super::category::{groups_view_where, reminder_banner, reminders_row, status_banners};
use crate::controls::page_row;
use crate::i18n::{t, Key};
use crate::osd::Category;
use crate::store::store;
use moncontrol_protocol::model::ModelId;
use crate::ui::{self, IconName, Size, Variant};
use crate::usage::format_duration;
use nsh_base::theme;
use nsh_core::prelude::*;

pub fn page() -> impl IntoElement {
    let s = store();
    let model = computed(move || s.model());
    view()
        .gap(px(ui::tokens::S6))
        .child(reminder_banner())
        .child(status_banners(Category::OledCare))
        .child(dynamic(move || {
            let model = model.get();
            // Distinct keys: the care groups must not reuse the empty state's views (and its
            // entrance).
            untracked(move || match model {
                Some(model) => view()
                    .gap(px(ui::tokens::S6))
                    .child(panel_group(model))
                    // The OSD's MSI OLED Care menu, minus its Panel Protect card (in the panel
                    // group above).
                    .child(groups_view_where(model, Category::OledCare, |g| g.title != Some(Key::GroupPanelProtect), None))
                    .key("care")
                    .into_element(),
                None => view().gap(px(ui::tokens::S6)).child(usage_only()).child(not_connected()).key("none").into_element(),
            })
        }))
}

fn not_connected() -> View {
    let s = store();
    ui::empty(
        IconName::Monitor,
        || t(Key::NotFound).into(),
        None,
        Some(ui::btn(|| SharedString::from(t(Key::Retry)), Variant::Secondary, Size::Sm, move || s.refresh()).into_element()),
    )
}

fn civil_date(ms: u64) -> String {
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
}

/// The time since the last cleaning in large figures: the page's first question. With Panel
/// Protect, the command that starts a cleaning sits beside it.
fn since_clean_hero(protect: bool) -> AnyElement {
    let s = store();
    let caption = |k: Key| text(move || t(k)).text_size(ui::tokens::caption_size()).text_color(move || theme().muted_foreground);
    view()
        .flex_row()
        .items_center()
        .gap(px(ui::tokens::S3))
        .py(px(ui::tokens::S3))
        .child(
            view()
                .flex_1()
                .gap(px(ui::tokens::S0))
                .child(caption(Key::SinceClean))
                .child(
                    text(move || s.usage().map(|u| format_duration(u.since_clean_seconds)).unwrap_or_else(|| "—".into()))
                        .text_size(ui::tokens::display_size())
                        .font_weight(FontWeight::MEDIUM)
                        .tabular_nums(),
                )
                .child(caption(Key::RecordedByApp)),
        )
        .child(protect.then(|| {
            ui::btn_with(
                || SharedString::from(t(Key::CleanScreen)),
                Variant::Secondary,
                Size::Sm,
                Some(IconName::MonitorClean),
                Prop::bind(move || s.write_block().is_some()),
                move || s.start_cleaning(),
            )
        }))
        .test_id("clean-screen")
        .into_element()
}

fn total_row() -> AnyElement {
    let s = store();
    ui::row(
        0,
        None,
        || t(Key::TotalUse).into(),
        None,
        value_text(move || s.usage().map(|u| format_duration(u.total_seconds)).unwrap_or_else(|| "—".into())),
    )
    .into_element()
}

fn last_clean_row() -> AnyElement {
    let s = store();
    ui::row(
        0,
        None,
        || t(Key::LastClean).into(),
        None,
        value_text(move || s.usage().and_then(|u| u.last_clean_unix_ms).map_or_else(|| t(Key::NoRecord).to_string(), civil_date)),
    )
    .into_element()
}

/// The panel: cleaning (time since, the command, the last date), use and Panel Protect's
/// notice and reminders, where the model has Panel Protect.
fn panel_group(model: ModelId) -> View {
    let protect = model.info().panel_protect;
    let mut rows = vec![ui::FormItem::Row(since_clean_hero(protect)), ui::FormItem::Row(last_clean_row()), ui::FormItem::Row(total_row())];
    rows.extend(page_row("protect_notice"));
    if protect {
        rows.push(ui::FormItem::Row(reminders_row()));
    }
    ui::form_group(Some(ui::txt(|| t(Key::GroupPanel).into())), rows, None)
}

/// Use alone, while no monitor is connected (the app's own record).
fn usage_only() -> View {
    ui::form_group(Some(ui::txt(|| t(Key::GroupPanel).into())), [since_clean_hero(false), last_clean_row(), total_row()], None)
}

fn value_text(f: impl Fn() -> String + 'static) -> Text {
    text(f).text_size(ui::tokens::body_size()).tabular_nums().text_color(move || theme().muted_foreground)
}
