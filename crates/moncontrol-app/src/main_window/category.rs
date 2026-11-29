//! A monitor page: one OSD menu as grouped forms (DESIGN.md, "Layout"), in `osd::GROUPS` order.
//! A few rows are drawn here rather than by their domain: the input list, the KVM mask, the
//! Panel Protect actions and the timer's durations.

use crate::controls::{page_row, Availability};
use crate::i18n::{self, setting_label, t, tf, Key, Lang};
use crate::osd::{self, Category, Group};
use crate::store::{reminder_banner_text, store};
use crate::ui::{self, BannerVariant, IconName, Size, Variant};
use crate::usage::format_duration;
use moncontrol_protocol::model::ModelId;
use nsh_base::theme;
use nsh_core::prelude::*;

pub fn page(c: Category) -> impl IntoElement {
    let s = store();
    let model = computed(move || s.model());
    view()
        .gap(px(ui::tokens::S6))
        .child((c == Category::OledCare).then(reminder_banner))
        .child(status_banners(c))
        .child(dynamic(move || {
        let model = model.get();
        untracked(|| match model {
            Some(model) => groups_view(model, c).key("groups").into_element(),
            None => ui::empty(IconName::Monitor, || t(Key::NotFound).into(), None, Some(retry())).key("none").into_element(),
        })
    }))
}

fn retry() -> AnyElement {
    let s = store();
    ui::btn(|| SharedString::from(t(Key::Retry)), Variant::Secondary, Size::Sm, move || s.refresh()).into_element()
}

/// Pending Panel Protect reminders (Overview and OLED Care), each with its "Review reminder".
pub fn reminder_banner() -> impl IntoElement {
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

/// The page-wide states: HDR on the PIP/PBP page (the whole menu is off) and cleaning. Takes no
/// room while neither applies.
pub fn status_banners(c: Category) -> impl IntoElement {
    let s = store();
    when(move || (s.hdr() && c == Category::Pip) || s.cleaning(), move || {
        ui::motion::glide();
        view()
            .gap(px(ui::tokens::S2))
            .child(when(move || s.hdr() && c == Category::Pip, move || {
                ui::banner(BannerVariant::Warning, move || t(Key::PipHdr).into(), None)
            }))
            .child(when(move || s.cleaning(), move || {
                ui::banner(
                    BannerVariant::Info,
                    move || tf(Key::Cleaning, &[("n", &s.cleaning_minutes_left().unwrap_or(0).to_string())]).into(),
                    Some(ui::btn(|| SharedString::from(t(Key::ScreenBack)), Variant::Ghost, Size::Sm, move || s.end_cleaning()).into_element()),
                )
            }))
    })
}

/// Settings a page leaves out while a condition holds (the Modes page's per-mode exclusions):
/// read in a binding, so rows leave and come back as it changes.
pub type Hide = std::rc::Rc<dyn Fn(&str) -> bool>;

/// Every group of page `c` that has rows for `model`.
pub fn groups_view(model: ModelId, c: Category) -> View {
    groups_view_where(model, c, |_| true, None)
}

/// The groups of page `c` that `keep` keeps, their rows hidden while `hide` says so.
pub fn groups_view_where(model: ModelId, c: Category, keep: impl Fn(&Group) -> bool, hide: Option<Hide>) -> View {
    ui::form_page(osd::groups(c).filter(|g| keep(g)).filter_map(move |g| group_view(model, g, hide.clone())))
}

pub fn group_view(model: ModelId, g: &'static Group, hide: Option<Hide>) -> Option<AnyElement> {
    build_group(model, g, hide).map(IntoElement::into_element)
}

/// The ids of `g` that are rows of its card: catalogued, not drawn elsewhere, and not a child of
/// a switch disclosure in the same card (the disclosure holds those).
pub fn card_ids(model: ModelId, g: &'static Group) -> Vec<&'static str> {
    let has = |id: &str| model.catalog().iter().any(|x| x.id == id);
    g.ids
        .iter()
        .copied()
        .filter(|id| {
            let held = |p: &&str| g.ids.contains(p);
            has(id)
                && !osd::drawn_elsewhere(id)
                && osd::disclosure_parent(id).filter(held).is_none()
                && osd::hdr_disclosure_parent(id).filter(held).is_none()
        })
        .collect()
}

/// The items of one card row: a switch or HDR disclosure with its children, or the setting's own rows.
fn items_for(model: ModelId, id: &'static str) -> Vec<ui::FormItem> {
    let has = |id: &str| model.catalog().iter().any(|x| x.id == id);
    let inner = |children: &'static [&'static str]| -> Vec<ui::FormItem> {
        children.iter().copied().filter(|c| has(c)).flat_map(|c| rows_for(model, c, Some(1))).collect()
    };
    if let Some(children) = osd::disclosure_children(id) {
        return crate::controls::switch_disclosure(id, inner(children)).map(ui::FormItem::Row).into_iter().collect();
    }
    if let Some(children) = osd::hdr_disclosure_children(id) {
        return crate::controls::hdr_disclosure(id, inner(children)).map(ui::FormItem::Row).into_iter().collect();
    }
    rows_for(model, id, None)
}

fn build_group(model: ModelId, g: &'static Group, hide: Option<Hide>) -> Option<View> {
    let ids = card_ids(model, g);
    if ids.is_empty() {
        return None;
    }
    let rows: Vec<ui::FormItem> = match hide {
        None => ids.iter().flat_map(|&id| items_for(model, id)).collect(),
        // Rows that may be hidden come and go whole, each drawing its own divider (but the first).
        Some(hide) => ids
            .iter()
            .enumerate()
            .map(|(i, &id)| {
                let hide = hide.clone();
                ui::FormItem::Revealed(
                    when(move || !hide(id), move || {
                        view().children(items_for(model, id).into_iter().enumerate().map(|(j, item)| match item {
                            ui::FormItem::Row(r) if i > 0 || j > 0 => ui::divided(r).into_element(),
                            ui::FormItem::Row(r) | ui::FormItem::Revealed(r) => r,
                        }))
                    })
                    .into_element(),
                )
            })
            .collect(),
    };
    // A title that only repeats its first row's name (the switch that heads the card: "AI
    // Crosshair" over AI Crosshair) is left out; the row names the group.
    let repeats = |k: Key| [Lang::En, Lang::Zh].iter().any(|&l| ids.first().is_some_and(|first| i18n::text(k, l) == setting_label(first, l)));
    let title = g.title.filter(|&k| !repeats(k)).map(|k| ui::txt(move || t(k).into()));
    Some(ui::form_group(title, rows, g.footer.map(|k| ui::txt(move || t(k).into()))))
}

/// The rows of setting `id`; `level` overrides its indentation (a disclosure's children).
fn rows_for(model: ModelId, id: &'static str, level: Option<u8>) -> Vec<ui::FormItem> {
    let row = ui::FormItem::Row;
    let page_row = |id: &'static str| match level {
        Some(l) => crate::controls::page_row_at(id, l),
        None => page_row(id),
    };
    match id {
        "crosshair_x" => crate::controls::crosshair_position_row(["crosshair_x", "crosshair_y"], level.unwrap_or(0)).into_iter().collect(),
        "crosshair_y" => Vec::new(),
        // The crosshair's custom color: one color field for the three channels.
        "crosshair_r" => crate::controls::custom_color_row(["crosshair_r", "crosshair_g", "crosshair_b"], "crosshair_color_mode", 1, level.unwrap_or(0))
            .into_iter()
            .collect(),
        "crosshair_g" | "crosshair_b" => Vec::new(),
        "input_source" => input_rows().into_iter().map(row).collect(),
        "kvm_upstream" => vec![row(kvm_row())],
        "protect_notice" => {
            let mut v = Vec::new();
            if model.info().panel_protect {
                v.push(row(clean_row()));
            }
            v.extend(page_row(id));
            if model.info().panel_protect {
                v.push(row(reminders_row()));
            }
            v
        }
        "alarm_clock_preset" => vec![row(duration_row())],
        _ => page_row(id).into_iter().collect(),
    }
}

/// The OSD's input list, read-only: the current input is checked.
fn input_rows() -> Vec<AnyElement> {
    let s = store();
    let current = move || s.value("input_source");
    osd::INPUTS
        .iter()
        .map(|&(v, name)| {
            ui::row(
                0,
                None,
                move || name.into(),
                None,
                when(move || current() == Some(v), || {
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(ui::tokens::S1))
                        .text_color(move || theme().muted_foreground)
                        .child(ui::icon(IconName::Check, ui::IconSize::Sm).text_color(ui::tokens::accent))
                        .child(text(|| t(Key::CurrentMode)).text_size(ui::tokens::caption_size()))
                }),
            )
            .test_id(&format!("input-{v}"))
            .into_element()
        })
        .collect()
}

/// Which inputs share the USB Type-B upstream (`osd::KVM_BITS`), read-only.
fn kvm_row() -> AnyElement {
    let s = store();
    let id = "kvm_upstream";
    let names = move || {
        let Some(mask) = s.value(id) else { return String::new() };
        let on: Vec<&str> = osd::KVM_BITS.iter().filter(|(bit, _)| mask & bit != 0).map(|(_, n)| *n).collect();
        if on.is_empty() { t(Key::NoInputs).to_string() } else { on.join(", ") }
    };
    ui::row(
        0,
        None,
        || t(Key::UsbUpstream).into(),
        Some(Box::new(move || i18n::sentences(t(Key::ChangeOnMonitor), i18n::setting_note(id, i18n::current()).unwrap_or_default()).into())),
        text(names).text_size(ui::tokens::body_size()).text_color(move || theme().muted_foreground),
    )
    .test_id(id)
    .into_element()
}

/// Panel Protect: the time since the last cleaning and the command that starts one.
pub fn clean_row() -> AnyElement {
    let s = store();
    ui::row(
        0,
        None,
        || t(Key::SinceClean).into(),
        Some(Box::new(move || s.usage().map(|u| format_duration(u.since_clean_seconds)).unwrap_or_default().into())),
        ui::btn_with(
            || SharedString::from(t(Key::CleanScreen)),
            Variant::Secondary,
            Size::Sm,
            Some(IconName::MonitorClean),
            Prop::bind(move || s.write_block().is_some()),
            move || s.start_cleaning(),
        ),
    )
    .test_id("clean-screen")
    .into_element()
}

/// The opt-in MonControl reminders (the monitor's own OSD reminds otherwise).
pub fn reminders_row() -> AnyElement {
    let s = store();
    ui::row(
        0,
        None,
        || t(Key::PanelProtectReminders).into(),
        Some(Box::new(move || {
            t(if s.panel_reminders_enabled() { Key::PanelProtectRemindersOnHint } else { Key::PanelProtectRemindersOffHint }).into()
        })),
        ui::toggle_switch(
            Prop::bind(move || s.panel_reminders_enabled()),
            || t(Key::PanelProtectReminders).into(),
            false,
            move |on| s.set_panel_reminders(on),
        ),
    )
    .test_id("panel-protect-reminders")
    .into_element()
}

const SLOTS: [i32; 4] = [1, 2, 3, 4];

fn slot_ids(n: i32) -> (&'static str, &'static str) {
    match n {
        1 => ("alarm_clock_min_1", "alarm_clock_sec_1"),
        2 => ("alarm_clock_min_2", "alarm_clock_sec_2"),
        3 => ("alarm_clock_min_3", "alarm_clock_sec_3"),
        _ => ("alarm_clock_min_4", "alarm_clock_sec_4"),
    }
}

/// The settings the timer row's spinner follows: the duration and the four slots' times.
const TIMER_IDS: [&str; 9] = [
    "alarm_clock_preset",
    "alarm_clock_min_1",
    "alarm_clock_sec_1",
    "alarm_clock_min_2",
    "alarm_clock_sec_2",
    "alarm_clock_min_3",
    "alarm_clock_sec_3",
    "alarm_clock_min_4",
    "alarm_clock_sec_4",
];

/// The timer's duration: one of its four slots (each labelled with its time), and under it the
/// command that edits the four together.
fn duration_row() -> AnyElement {
    let s = store();
    let id = "alarm_clock_preset";
    let open = signal(false);
    // Focus goes back to the command when the dialog closes.
    let trigger = element_ref();
    let editable = move || crate::controls::availability("alarm_clock_min_1") == Availability::Writable;
    let control = crate::controls::control(id, moncontrol_protocol::catalog::Domain::Range { min: 1, max: 4 });
    view()
        .child(ui::row(
            0,
            None,
            move || setting_label(id, i18n::current()).into(),
            None,
            view()
                .items_end()
                .gap(px(ui::tokens::S1))
                .child(ui::busy_overlay(
                    move || TIMER_IDS.iter().any(|id| s.row_writing(id)),
                    crate::controls::communicating,
                    control,
                ))
                .child(ui::btn_with(
                    || SharedString::from(t(Key::EditDurations)),
                    Variant::Ghost,
                    Size::Sm,
                    None,
                    Prop::bind(move || !editable()),
                    move || open.set(true),
                )
                .element_ref(&trigger)),
        ))
        .child(when(move || open.get(), move || durations_dialog(open, trigger)))
        .test_id(id)
        .into_element()
}

/// Edit the four durations together; Save writes the changed slots one by one, Cancel and
/// Escape write nothing.
fn durations_dialog(open: Signal<bool>, trigger: ElementRef) -> impl IntoElement {
    let s = store();
    let start: Vec<(i32, i32)> = SLOTS
        .iter()
        .map(|&n| {
            let (m, sec) = slot_ids(n);
            (s.value(m).unwrap_or(0), s.value(sec).unwrap_or(0))
        })
        .collect();
    let draft = signal(start.clone());
    let close = move || {
        open.set(false);
        trigger.focus();
    };
    let save = move || {
        let now = draft.get_untracked();
        let mut writes = Vec::new();
        for (i, &n) in SLOTS.iter().enumerate() {
            let (m, sec) = slot_ids(n);
            if now[i].0 != start[i].0 {
                writes.push((m, now[i].0));
            }
            if now[i].1 != start[i].1 {
                writes.push((sec, now[i].1));
            }
        }
        open.set(false);
        trigger.focus();
        if !writes.is_empty() {
            s.set_settings(writes);
        }
    };
    let rows = SLOTS.iter().enumerate().map(move |(i, &n)| {
        let (m_id, s_id) = slot_ids(n);
        ui::row(
            0,
            None,
            move || tf(Key::DurationSlot, &[("n", &n.to_string())]).into(),
            None,
            view()
                .flex_row()
                .items_center()
                .gap(px(ui::tokens::S1))
                .child(ui::number_field(
                    move || draft.with(|d| d[i].0),
                    0,
                    99,
                    move || setting_label(m_id, i18n::current()).into(),
                    false,
                    move |v| draft.update(|d| d[i].0 = v),
                ))
                .child(text(":").text_size(ui::tokens::body_size()).text_color(move || theme().muted_foreground))
                .child(ui::number_field(
                    move || draft.with(|d| d[i].1),
                    0,
                    59,
                    move || setting_label(s_id, i18n::current()).into(),
                    false,
                    move |v| draft.update(|d| d[i].1 = v),
                )),
        )
        .into_element()
    });
    ui::dialog::form_dialog(
        "timer-durations".into(),
        || t(Key::DurationsTitle).into(),
        ui::tokens::DIALOG_SM_W,
        ui::form_card(rows),
        view()
            .flex_row()
            .gap(px(ui::tokens::S2))
            .child(ui::btn(|| SharedString::from(t(Key::Cancel)), Variant::Secondary, Size::Md, close))
            .child(ui::btn(|| SharedString::from(t(Key::Save)), Variant::Primary, Size::Md, save)),
        close,
    )
}
