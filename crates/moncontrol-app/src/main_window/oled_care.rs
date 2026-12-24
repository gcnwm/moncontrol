//! OLED Care, the OSD's MSI OLED Care menu: the panel (cleaning, the monitor's notice and
//! MonControl's reminders) where the model has Panel Protect, then Pixel Shift, Static Screen
//! Detection, the element detections and Auto DIM.

use super::category::{groups_view, groups_view_where, not_connected, reminder_banner, reminders_row, status_banners};
use super::overview::{clean_button, last_clean, since_clean};
use crate::controls::page_row;
use crate::i18n::{Key, t};
use crate::osd::Category;
use crate::store::store;
use crate::ui;
use nsh_base::theme;
use nsh_core::prelude::*;

pub fn page() -> impl IntoElement {
    let s = store();
    let model = computed(move || s.model());
    view().gap(px(ui::tokens::S6)).child(reminder_banner()).child(status_banners(Category::OledCare)).child(dynamic(
        move || {
            let model = model.get();
            untracked(move || match model {
                Some(model) if model.info().panel_protect => view()
                    .gap(px(ui::tokens::S6))
                    .child(panel_group())
                    // Protect Notice is in the panel group above.
                    .child(groups_view_where(
                        model,
                        Category::OledCare,
                        |g| g.title != Some(Key::GroupPanelProtect),
                        None,
                    ))
                    .key("care")
                    .into_element(),
                Some(model) => groups_view(model, Category::OledCare).key("groups").into_element(),
                None => not_connected().key("none").into_element(),
            })
        },
    ))
}

/// The time since the last cleaning in large figures, with the command that starts one.
fn since_clean_hero() -> AnyElement {
    let caption =
        |k: Key| text(move || t(k)).text_size(ui::tokens::caption_size()).text_color(move || theme().muted_foreground);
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
                    text(since_clean)
                        .text_size(ui::tokens::display_size())
                        .font_weight(FontWeight::MEDIUM)
                        .tabular_nums(),
                )
                .child(caption(Key::RecordedByApp)),
        )
        .child(clean_button())
        .test_id("clean-screen")
        .into_element()
}

fn panel_group() -> View {
    let last = ui::row(
        0,
        None,
        || t(Key::LastClean).into(),
        None,
        text(|| last_clean().unwrap_or_else(|| t(Key::NoRecord).into()))
            .text_size(ui::tokens::body_size())
            .tabular_nums()
            .text_color(move || theme().muted_foreground),
    );
    let mut rows = vec![ui::FormItem::Row(since_clean_hero()), ui::FormItem::Row(last.into_element())];
    rows.extend(page_row("protect_notice"));
    rows.push(ui::FormItem::Row(reminders_row()));
    ui::form_group(Some(ui::txt(|| t(Key::GroupPanel).into())), rows, None)
}
