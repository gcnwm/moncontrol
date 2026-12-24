//! Overview: the panel's care first (time since cleaning, protections), then the monitor's state,
//! then the few controls the user picked. The facts open the page they come from; only the quick
//! controls and Clean screen do something.

use super::category::{has_settings, not_connected, reminder_banner, status_banners};
use super::shortlist::{self, Shortlist};
use super::{Page, go};
use crate::controls::{read_only_reading, setting_row, value_label};
use crate::i18n::{self, Key, Lang, setting_label, t};
use crate::osd::{self, Category};
use crate::panel::mode_select;
use crate::prefs::DEFAULT_OVERVIEW_CONTROLS;
use crate::store::store;
use crate::ui::{self, FormItem, IconName, Size, Variant};
use crate::usage::format_duration;
use moncontrol_protocol::catalog::Domain;
use moncontrol_protocol::model::ModelId;
use nsh_base::theme;
use nsh_core::prelude::*;

pub fn page() -> impl IntoElement {
    let s = store();
    let model = computed(move || s.model());
    let editing = signal(false);
    view().gap(px(ui::tokens::S6)).child(reminder_banner()).child(status_banners(Category::OledCare)).child(dynamic(
        move || {
            let model = model.get();
            untracked(move || match model {
                Some(model) => {
                    let quick = model.info().writable;
                    view()
                        .gap(px(ui::tokens::S6))
                        .child(when(
                            move || s.read_only_model() && !s.experimental_on(),
                            || ui::group_footer(|| t(Key::ReadOnlyModel).into()),
                        ))
                        .child(care_group(model))
                        .child(state_group(model, quick))
                        .child(quick.then(|| quick_group(model, editing)))
                        .child(when(move || quick && editing.get(), move || edit_dialog(editing)))
                        .key("overview")
                        .into_element()
                }
                None => not_connected().key("none").into_element(),
            })
        },
    ))
}

fn has(model: ModelId, id: &str) -> bool {
    model.catalog().iter().any(|x| x.id == id)
}

/// A fact named `overview-{id}`; with `to` it opens that page.
fn fact(
    id: &str,
    label: impl Fn() -> SharedString + 'static,
    value: impl Fn() -> String + 'static,
    to: Option<Category>,
) -> AnyElement {
    let open = to.map(|c| Box::new(move || go(Page::Monitor(c))) as Box<dyn Fn()>);
    view().test_id(&format!("overview-{id}")).child(ui::fact(label, move || value().into(), open)).into_element()
}

/// The fact of setting `id` as the monitor reports it, where `model` has it.
fn reading(model: ModelId, id: &'static str, to: Category) -> Option<AnyElement> {
    has(model, id).then(|| {
        fact(
            id,
            move || setting_label(id, i18n::current()).into(),
            move || read_only_reading(id).map_or_else(unknown, |v| value_label(id, v)),
            Some(to),
        )
    })
}

/// The panel: the time since its last cleaning as the page's one large figure, then what
/// protects it. Without Panel Protect or OLED Care settings only the use recorded is left.
fn care_group(model: ModelId) -> View {
    let cared = has_settings(model, Category::OledCare);
    let mut facts = Vec::new();
    if cared {
        if !protections(model).is_empty() {
            facts.push(fact("oled_care", || t(Key::Protections).into(), move || care(model), Some(Category::OledCare)));
        }
        facts.extend(reading(model, "pixel_shift", Category::OledCare));
        facts.extend(reading(model, "protect_notice", Category::OledCare));
    }
    facts.push(fact(
        "total_use",
        || t(Key::TotalUse).into(),
        || store().usage().map_or_else(unknown, |u| format_duration(u.total_seconds)),
        None,
    ));
    let mut rows = Vec::new();
    if model.info().panel_protect {
        rows.push(since_clean_hero());
    }
    rows.push(ui::facts(facts).into_element());
    let title = if cared || model.info().panel_protect { Category::OledCare.label() } else { Key::GroupPanel };
    ui::form_group(Some(ui::txt(move || t(title).into())), rows, None)
}

fn since_clean_hero() -> AnyElement {
    let caption = |s: Box<dyn Fn() -> String>| {
        text(s).text_size(ui::tokens::caption_size()).text_color(move || theme().muted_foreground)
    };
    let last = || last_clean().map_or_else(|| t(Key::NoRecord).to_string(), |d| format!("{} {d}", t(Key::LastClean)));
    view()
        .test_id("overview-since_clean")
        .flex_row()
        .flex_wrap()
        .items_center()
        .justify_end()
        .gap(px(ui::tokens::S3))
        .py(px(ui::tokens::S4))
        .child(
            view()
                .flex_1()
                .min_w(ui::tokens::label_min_w(ui::tokens::POPUP_MIN_W))
                .gap(px(ui::tokens::S0))
                .child(caption(Box::new(|| t(Key::SinceClean).into())))
                .child(
                    text(since_clean)
                        .text_size(ui::tokens::display_size())
                        .font_weight(FontWeight::MEDIUM)
                        .tabular_nums(),
                )
                .child(caption(Box::new(last))),
        )
        .child(clean_button())
        .into_element()
}

/// What the monitor runs with now. Brightness is a fact only where it isn't offered as a control.
fn state_group(model: ModelId, quick: bool) -> View {
    let mut facts = Vec::new();
    // A short-command model that never answers the HDR query has no HDR state to show.
    if osd::menus_known(model) || has(model, "hdr") {
        facts.push(fact("hdr", || t(Key::HdrState).into(), hdr, Some(Category::Gaming)));
    }
    if has(model, "input_source") {
        facts.push(fact(
            "input_source",
            || setting_label("input_source", i18n::current()).into(),
            input,
            Some(Category::Input),
        ));
    }
    if quick {
        facts.extend(reading(model, "adaptive_sync", Category::Gaming));
    } else {
        facts.extend(reading(model, "brightness", Category::Modes));
    }
    facts.push(fact("mode", || t(Key::PictureMode).into(), mode, Some(Category::Modes)));
    ui::form_group(Some(ui::txt(|| t(Key::GroupStatus).into())), [ui::facts(facts).into_element()], None)
}

/// The controls the user picked, on one card, with the command that edits the list.
fn quick_group(model: ModelId, editing: Signal<bool>) -> View {
    let s = store();
    let chosen = computed(move || s.prefs().overview_controls);
    view()
        .test_id("overview-quick")
        .gap(px(ui::tokens::S2))
        .child(
            view().flex_row().items_center().child(ui::group_title(|| t(Key::OverviewQuick).into()).flex_1()).child(
                ui::btn(|| SharedString::from(t(Key::EditQuick)), Variant::Ghost, Size::Sm, move || editing.set(true))
                    .mr(px(ui::tokens::S1)),
            ),
        )
        // Remade only when the list changes, so a read-back leaves a control and its focus alone.
        .child(dynamic(move || {
            let list = chosen.get();
            untracked(|| {
                let mut rows: Vec<FormItem> =
                    list.iter().filter_map(|id| quick_row(model, id, &list)).map(FormItem::Row).collect();
                if rows.is_empty() {
                    let empty = text(|| t(Key::OverviewQuickEmpty))
                        .text_size(ui::tokens::body_size())
                        .text_color(move || theme().muted_foreground);
                    rows.push(FormItem::Row(
                        view()
                            .min_h(px(ui::tokens::ROW))
                            .py(px(ui::tokens::S1))
                            .justify_center()
                            .child(empty)
                            .into_element(),
                    ));
                }
                ui::form_card(rows).into_element()
            })
        }))
}

fn quick_row(model: ModelId, id: &str, list: &[String]) -> Option<AnyElement> {
    if id == "mode" {
        let s = store();
        let select = ui::busy_overlay(
            move || s.writing() == Some("mode") || s.reconnecting_mode(),
            crate::controls::communicating,
            mode_select(Variant::Outline),
        );
        return Some(
            ui::row(0, None, || t(Key::PictureMode).into(), None, select).test_id("quick-mode").into_element(),
        );
    }
    let id: &'static str = model.catalog().iter().find(|x| x.id == id)?.id;
    // While HDR is on the monitor takes HDR Brightness in place of Brightness.
    if id == "brightness" && has(model, "hdr_brightness") && !list.iter().any(|x| x == "hdr_brightness") {
        let s = store();
        return Some(
            when(move || s.hdr(), || setting_row("hdr_brightness", 0, None, false))
                .otherwise(|| setting_row("brightness", 0, None, false))
                .into_element(),
        );
    }
    setting_row(id, 0, None, false).map(IntoElement::into_element)
}

fn edit_dialog(editing: Signal<bool>) -> impl IntoElement {
    let s = store();
    let close = move || editing.set(false);
    let restore = move || {
        s.update_prefs(|p| p.overview_controls = DEFAULT_OVERVIEW_CONTROLS.iter().map(|x| x.to_string()).collect())
    };
    ui::dialog::form_dialog(
        "overview-quick".into(),
        || t(Key::EditOverviewQuick).into(),
        ui::tokens::DIALOG_WIDE_W,
        shortlist::arranger(Shortlist::Overview).flex_shrink(1.0).min_h(px(0.0)),
        view()
            .flex_row()
            .gap(px(ui::tokens::S2))
            .child(ui::btn(|| SharedString::from(t(Key::RestoreDefault)), Variant::Secondary, Size::Md, restore))
            .child(ui::btn(|| SharedString::from(t(Key::Done)), Variant::Primary, Size::Md, close)),
        close,
    )
}

fn unknown() -> String {
    "—".into()
}

/// The picture mode, only when the model recognizes the mode the monitor reported (the snapshot
/// decodes an unknown one as Eco).
fn mode() -> String {
    store()
        .read()
        .and_then(|r| r.model.recognized_mode(&r.values))
        .map_or_else(unknown, |m| i18n::mode_label(m, i18n::current()))
}

/// HDR as the writes require it: where the status report carries it too, both must agree.
fn hdr_state() -> Option<bool> {
    let r = store().read()?;
    match r.model.hdr_from_status(&r.status).ok()? {
        Some(status) => r.hdr.filter(|&hdr| hdr == status),
        None if r.model.info().writable => None,
        None => r.hdr,
    }
}

fn hdr() -> String {
    hdr_state().map_or_else(unknown, |on| i18n::option_label("hdr", i32::from(on), i18n::current()))
}

fn input() -> String {
    let known = store().model().is_some_and(osd::menus_known);
    read_only_reading("input_source").map_or_else(unknown, |v| {
        match osd::INPUTS.iter().find(|(n, _)| known && *n == v) {
            Some((_, name)) => (*name).into(),
            None => value_label("input_source", v),
        }
    })
}

/// The OLED Care switches `model` has.
fn protections(model: ModelId) -> Vec<&'static str> {
    let switch = |id: &str| model.catalog().iter().any(|x| x.id == id && x.domain == Domain::Bool);
    osd::PANEL_INFO.iter().copied().filter(|id| switch(id)).collect()
}

/// OLED Care's switches in a few words: what is off comes first, and one the monitor didn't
/// report is never counted as on or off.
fn care(model: ModelId) -> String {
    care_summary(
        &protections(model).into_iter().map(|id| (id, read_only_reading(id))).collect::<Vec<_>>(),
        i18n::current(),
    )
}

fn care_summary(switches: &[(&str, Option<i32>)], lang: Lang) -> String {
    let off: Vec<&str> = switches.iter().filter(|(_, v)| *v == Some(0)).map(|(id, _)| *id).collect();
    let silent = switches.iter().filter(|(_, v)| v.is_none()).count();
    match off.as_slice() {
        [] if silent == switches.len() => unknown(),
        [] if silent > 0 => i18n::fmt(Key::ProtectionsUnreported, lang, &[("n", &silent.to_string())]),
        [] => i18n::text(Key::ProtectionsOn, lang).into(),
        [id] => i18n::fmt(Key::ProtectionOff, lang, &[("name", &setting_label(id, lang))]),
        _ => i18n::fmt(Key::ProtectionsOff, lang, &[("n", &off.len().to_string())]),
    }
}

/// The time since the last cleaning, as recorded by the app.
pub fn since_clean() -> String {
    store().usage().map_or_else(unknown, |u| format_duration(u.since_clean_seconds))
}

/// The date of the last cleaning, if the app recorded one.
pub fn last_clean() -> Option<String> {
    store().usage().and_then(|u| u.last_clean_unix_ms).map(civil_date)
}

/// Starts a screen cleaning, after its confirmation.
pub fn clean_button() -> AnyElement {
    let s = store();
    ui::btn_with(
        || SharedString::from(t(Key::CleanScreen)),
        Variant::Secondary,
        Size::Sm,
        Some(IconName::MonitorClean),
        Prop::bind(move || s.write_block().is_some()),
        move || s.start_cleaning(),
    )
    .into_element()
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn care_names_what_is_off_and_never_counts_silence() {
        let care_summary = |s: &[(&str, Option<i32>)]| care_summary(s, Lang::En);
        assert_eq!(care_summary(&[("auto_dim", Some(1)), ("taskbar_detection", Some(1))]), "All on");
        assert_eq!(care_summary(&[("auto_dim", Some(1)), ("taskbar_detection", Some(0))]), "Off: Taskbar Detection");
        assert_eq!(care_summary(&[("auto_dim", Some(0)), ("taskbar_detection", Some(0))]), "2 off");
        assert_eq!(care_summary(&[("auto_dim", Some(1)), ("taskbar_detection", None)]), "1 not reported");
        assert_eq!(care_summary(&[("auto_dim", None), ("taskbar_detection", Some(0))]), "Off: Taskbar Detection");
        assert_eq!(care_summary(&[("auto_dim", None)]), "—");
    }
}
