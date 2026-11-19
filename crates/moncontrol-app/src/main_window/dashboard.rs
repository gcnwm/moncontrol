//! Overview: usage, the burn-in heatmap and panel-care quick settings.

use super::{card_title, title};
use crate::controls::setting_row;
use crate::exposure::{self, capture::CaptureError, MIN_SAMPLES};
use crate::i18n::{t, tf, Key};
use crate::store::store;
use crate::ui::{self, IconName, SegOption, Size, Variant};
use crate::usage::format_duration;
use nsh_base::theme;
use nsh_core::prelude::*;

const CARE_IDS: &[&str] =
    &["pixel_shift", "static_screen_detection", "multi_logo_detection", "taskbar_detection", "boundary_detection", "v_split_detection", "auto_dim"];

pub fn page() -> impl IntoElement {
    view().gap(px(ui::tokens::S4)).child(title(Key::Overview)).child(usage_card()).child(heatmap_card()).child(care_card())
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

fn heatmap_card() -> impl IntoElement {
    let s = store();
    let cumulative = signal(true);
    ui::surface().child(card_title(Key::Heatmap)).child(dynamic(move || {
        let enabled = s.prefs().exposure_enabled;
        let samples = s.exposure().map_or(0, |m| m.sample_count);
        let ready = samples >= MIN_SAMPLES;
        let error = s.capture_error();
        untracked(|| {
            if !enabled {
                return ui::empty(
                    IconName::Grid,
                    || t(Key::HeatmapIntro).into(),
                    None,
                    Some(ui::btn(|| SharedString::from(t(Key::StartRecording)), Variant::Primary, Size::Sm, move || {
                        s.update_prefs(|p| p.exposure_enabled = true);
                        s.sample_exposure();
                    }).into_element()),
                )
                .into_element();
            }
            match error {
                Some(CaptureError::Permission) => {
                    return ui::empty(
                        IconName::Alert,
                        || t(Key::NoPermission).into(),
                        None,
                        Some(ui::btn(|| SharedString::from(t(Key::Retry)), Variant::Secondary, Size::Sm, move || s.sample_exposure()).into_element()),
                    )
                    .into_element();
                }
                Some(CaptureError::NoDisplay) => {
                    return ui::empty(
                        IconName::Monitor,
                        move || tf(Key::NoDisplay, &[("name", s.info().map_or("", |i| i.short_name))]).into(),
                        None,
                        Some(ui::btn(|| SharedString::from(t(Key::Retry)), Variant::Secondary, Size::Sm, move || s.sample_exposure()).into_element()),
                    )
                    .into_element();
                }
                _ => {}
            }
            if !ready {
                return ui::empty(IconName::Grid, move || tf(Key::Collecting, &[("n", &samples.to_string())]).into(), None, None).into_element();
            }
            let cells = move || {
                if cumulative.get() {
                    s.exposure().map(|m| m.normalized())
                } else {
                    s.latest_grid().map(|g| exposure::normalized(&g))
                }
            };
            view()
                .gap(px(ui::tokens::S3))
                .child(ui::segmented(
                    vec![
                        SegOption { value: 1, label: Box::new(|| t(Key::Cumulative).into()) },
                        SegOption { value: 0, label: Box::new(|| t(Key::Latest).into()) },
                    ],
                    move || cumulative.get() as i32,
                    || false,
                    move |v| cumulative.set(v == 1),
                ))
                .child(ui::heatmap(cells, || t(Key::Heatmap).into()))
                .child(
                    text(move || {
                        let ratio = s.exposure().map_or(1.0, |m| m.hottest_ratio());
                        tf(Key::HottestRatio, &[("x", &format!("{ratio:.1}"))])
                    })
                    .text_xs()
                    .text_color(move || theme().muted_foreground),
                )
                .into_element()
        })
    }))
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
                        .filter_map(|x| setting_row(x.id, 0, None, false))
                }))
                .into_element()
        })
    }))
}
