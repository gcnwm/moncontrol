//! Preferences: which settings the tray panel shows (and their order), language, heatmap.

use super::{card_title, title};
use crate::i18n::{self, group_label, group_order, setting_label, t, Key};
use crate::store::store;
use crate::ui::{self, IconName, SegOption, Size, Variant};
use moncontrol_protocol::catalog::Risk;
use nsh_base::theme;
use nsh_core::prelude::*;

fn set_quick(id: &'static str, on: bool) {
    store().update_prefs(|p| {
        let has = p.quick_controls.iter().position(|x| x == id);
        match (on, has) {
            (true, None) => p.quick_controls.push(id.to_string()),
            (false, Some(i)) => {
                p.quick_controls.remove(i);
            }
            _ => {}
        }
    });
}

fn move_quick(id: &str, delta: isize) {
    store().update_prefs(|p| {
        if let Some(i) = p.quick_controls.iter().position(|x| x == id) {
            let j = i as isize + delta;
            if j >= 0 && (j as usize) < p.quick_controls.len() {
                p.quick_controls.swap(i, j as usize);
            }
        }
    });
}

fn chosen_list() -> impl IntoElement {
    let s = store();
    dynamic(move || {
        let ids = s.prefs().quick_controls;
        let model = s.model();
        untracked(|| {
            let n = ids.len();
            view()
                .children(ids.into_iter().enumerate().filter_map(|(i, id)| {
                    let id: &'static str = model?.catalog().iter().find(|x| x.id == id)?.id;
                    Some(
                        view()
                            .flex_row()
                            .items_center()
                            .gap(px(ui::tokens::S2))
                            .min_h(px(ui::tokens::ROW))
                            .child(text(move || setting_label(id, i18n::current())).flex_1().text_sm())
                            .child(ui::icon_btn(IconName::ArrowUp, || t(Key::MoveUp).into(), Variant::Ghost, Size::Sm, i == 0, move || move_quick(id, -1)))
                            .child(ui::icon_btn(IconName::ArrowDown, || t(Key::MoveDown).into(), Variant::Ghost, Size::Sm, i + 1 == n, move || move_quick(id, 1)))
                            .child(ui::toggle_switch(true, move || setting_label(id, i18n::current()).into(), false, move |on| set_quick(id, on))),
                    )
                }))
                .into_element()
        })
    })
}

fn all_settings() -> impl IntoElement {
    let s = store();
    dynamic(move || {
        let model = s.model();
        untracked(|| {
            let Some(model) = model else { return view().into_element() };
            view()
                .gap(px(ui::tokens::S2))
                .children(group_order().filter(|g| *g != "blocked").map(move |g| {
                    let ids: Vec<&'static str> =
                        model.catalog().iter().filter(|x| x.group == g && x.risk != Risk::Blocked).map(|x| x.id).collect();
                    view()
                        .child(text(move || group_label(g, i18n::current())).text_xs().font_weight(FontWeight::MEDIUM).text_color(move || theme().muted_foreground).py(px(ui::tokens::S1)))
                        .children(ids.into_iter().map(move |id| {
                            let on = move || s.prefs().quick_controls.iter().any(|x| x == id);
                            ui::row(
                                0,
                                None,
                                move || setting_label(id, i18n::current()).into(),
                                None,
                                ui::toggle_switch(Prop::bind(on), move || setting_label(id, i18n::current()).into(), false, move |v| set_quick(id, v)),
                            )
                        }))
                }))
                .into_element()
        })
    })
}

pub fn page() -> impl IntoElement {
    let s = store();
    let lang_value = move || match s.prefs().language.as_str() {
        "zh" => 1,
        "en" => 2,
        _ => 0,
    };
    view()
        .gap(px(ui::tokens::S4))
        .child(title(Key::Preferences))
        .child(
            ui::surface()
                .child(card_title(Key::Language))
                .child(ui::segmented(
                    vec![
                        SegOption { value: 0, label: Box::new(|| t(Key::FollowSystem).into()) },
                        SegOption { value: 1, label: Box::new(|| "中文".into()) },
                        SegOption { value: 2, label: Box::new(|| "English".into()) },
                    ],
                    lang_value,
                    || false,
                    move |v| {
                        s.update_prefs(|p| {
                            p.language = match v {
                                1 => "zh",
                                2 => "en",
                                _ => "system",
                            }
                            .to_string()
                        })
                    },
                ))
                .child(ui::row(
                    0,
                    None,
                    || t(Key::HeatmapRecording).into(),
                    Some(Box::new(|| t(Key::HeatmapIntro).into())),
                    ui::toggle_switch(Prop::bind(move || s.prefs().exposure_enabled), || t(Key::HeatmapRecording).into(), false, move |on| {
                        s.update_prefs(|p| p.exposure_enabled = on)
                    }),
                )),
        )
        .child(
            ui::surface()
                .child(card_title(Key::QuickControls))
                .child(text(move || t(Key::QuickControlsHint)).text_xs().text_color(move || theme().muted_foreground))
                .child(chosen_list())
                .child(ui::separator())
                .child(all_settings()),
        )
}
