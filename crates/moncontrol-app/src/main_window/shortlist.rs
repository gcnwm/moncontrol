//! The settings the user picks for quick reach, each list with its own saved order: the tray
//! panel's (`prefs.quick_controls`) and Overview's (`prefs.overview_controls`). Both are edited with
//! the same two-pane arranger; `quick` decides which entries are shown.

use crate::i18n::{self, Key, setting_label, t, tf};
use crate::osd::{self, Category};
use crate::prefs::Prefs;
use crate::quick::{self, QuickItem, Structure};
use crate::store::store;
use crate::ui::{
    self, ArrangeActions, ArrangeItem, ArrangeKind, ArrangeLabels, ArrangeSection, ArrangeSource, IconName,
};
use moncontrol_protocol::catalog::Risk;
use moncontrol_protocol::model::ModelId;
use nsh_core::prelude::*;
use std::rc::Rc;

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Shortlist {
    /// Settings, groups, separators and spaces.
    Tray,
    /// Settings and the picture mode, as one plain card.
    Overview,
}

impl Shortlist {
    pub fn get(self, p: &Prefs) -> &Vec<String> {
        match self {
            Shortlist::Tray => &p.quick_controls,
            Shortlist::Overview => &p.overview_controls,
        }
    }

    fn edit(self, p: &mut Prefs) -> &mut Vec<String> {
        match self {
            Shortlist::Tray => &mut p.quick_controls,
            Shortlist::Overview => &mut p.overview_controls,
        }
    }

    /// Whether `model` has entry `id`. The picture mode has a select of its own on Overview; the
    /// tray's is in its header.
    pub fn has(self, model: ModelId, id: &str) -> bool {
        match id {
            "mode" => self == Shortlist::Overview,
            _ => model.catalog().iter().any(|x| x.id == id),
        }
    }

    /// [`Shortlist::has`] for the connected model (no model: nothing is shown).
    fn shown(self) -> impl Fn(&str) -> bool + Copy {
        let model = store().model();
        move |id| model.is_some_and(|m| self.has(m, id))
    }
}

/// The name of entry `id`.
pub fn entry_label(id: &str) -> SharedString {
    if id == "mode" { t(Key::PictureMode).into() } else { setting_label(id, i18n::current()).into() }
}

fn entry_icon(id: &str) -> IconName {
    if id == "mode" { IconName::Image } else { quick::icon_for(id) }
}

/// The entries as the arranger's left pane shows them.
fn chosen_items(of: Shortlist) -> Vec<ArrangeItem> {
    let s = store();
    let prefs = s.prefs();
    let has = of.shown();
    let fixed =
        |key: &str, kind, text: Key| ArrangeItem { key: key.to_string(), kind, label: Rc::new(move || t(text).into()) };
    of.get(&prefs)
        .iter()
        .filter_map(|token| match quick::parse(token) {
            QuickItem::Setting(id) if has(id) => {
                let id = id.to_string();
                Some(ArrangeItem {
                    key: id.clone(),
                    kind: ArrangeKind::Row(Some(entry_icon(&id))),
                    label: Rc::new(move || entry_label(&id)),
                })
            }
            QuickItem::Group(token) => {
                let key = token.to_string();
                let label = {
                    let key = key.clone();
                    Rc::new(move || {
                        let prefs = s.prefs();
                        let list = of.get(&prefs);
                        let title =
                            list.iter().position(|t| *t == key).and_then(|at| quick::group_title(list, at, of.shown()));
                        t(title.map_or(Key::QuickGroup, |c| c.label())).into()
                    })
                };
                Some(ArrangeItem { key, kind: ArrangeKind::Header, label })
            }
            QuickItem::Separator(token) => Some(fixed(token, ArrangeKind::Separator, Key::QuickSeparator)),
            QuickItem::Spacer(token) => Some(fixed(token, ArrangeKind::Spacer, Key::QuickSpacer)),
            QuickItem::Setting(_) | QuickItem::Unknown => None,
        })
        .collect()
}

/// Sources of the structural entries (each can be added again and again), by the key `insert`
/// turns into a new token.
const LAYOUT: [(&str, Structure, ArrangeKind, Key); 3] = [
    ("@group", Structure::Group, ArrangeKind::Header, Key::QuickGroup),
    ("@separator", Structure::Separator, ArrangeKind::Separator, Key::QuickSeparator),
    ("@spacer", Structure::Spacer, ArrangeKind::Spacer, Key::QuickSpacer),
];

/// The arranger's right pane: the layout entries (the tray only), then the settings not in the
/// list by OSD page, in OSD order (read-only and elsewhere-edited settings are left out).
fn available_sections(of: Shortlist) -> Vec<ArrangeSection> {
    let s = store();
    let Some(model) = s.model() else { return Vec::new() };
    let prefs = s.prefs();
    let chosen = of.get(&prefs).clone();
    let layout = (of == Shortlist::Tray).then(|| ArrangeSection {
        key: "layout".into(),
        title: Rc::new(|| t(Key::QuickLayout).into()),
        items: LAYOUT
            .iter()
            .map(|&(key, _, kind, text)| ArrangeSource {
                key: key.into(),
                kind,
                label: Rc::new(move || t(text).into()),
            })
            .collect(),
    });
    let pages = Category::ALL.into_iter().map(move |c| ArrangeSection {
        key: format!("{c:?}"),
        title: Rc::new(move || t(c.label()).into()),
        items: osd::groups(c)
            .flat_map(|g| g.ids.iter().copied())
            .filter(|id| {
                let offered =
                    !osd::drawn_elsewhere(id) && model.catalog().iter().any(|x| x.id == *id && x.risk != Risk::Blocked);
                offered || (*id == "mode" && of.has(model, id))
            })
            .filter(|id| !chosen.iter().any(|v| v == id))
            .map(|id| ArrangeSource {
                key: id.to_string(),
                kind: ArrangeKind::Row(Some(entry_icon(id))),
                label: Rc::new(move || entry_label(id)),
            })
            .collect(),
    });
    layout.into_iter().chain(pages).collect()
}

/// The two-pane arranger over `of`'s saved list.
pub fn arranger(of: Shortlist) -> View {
    let s = store();
    let insert = move |source: &str, index: usize| {
        let has = of.shown();
        s.update_prefs(|p| {
            let list = of.edit(p);
            let token = match LAYOUT.iter().find(|(key, ..)| *key == source) {
                Some(&(_, kind, ..)) => quick::new_token(kind, list),
                None if list.iter().any(|t| t == source) => return,
                None => source.to_string(),
            };
            quick::insert(list, token, index, has);
        })
    };
    let move_to = move |from: usize, to: usize| {
        let has = of.shown();
        s.update_prefs(|p| quick::move_to(of.edit(p), from, to, has));
    };
    let remove = move |index: usize| {
        let has = of.shown();
        s.update_prefs(|p| {
            if let Some(group) = quick::remove(of.edit(p), index, has) {
                p.collapsed_groups.retain(|g| *g != group);
                p.expanded_groups.retain(|g| *g != group);
            }
        });
    };
    let named =
        |key: Key| -> Box<dyn Fn(&str) -> SharedString> { Box::new(move |name| tf(key, &[("name", name)]).into()) };
    let (id, chosen_title) = match of {
        Shortlist::Tray => ("quick", Key::QuickChosen),
        Shortlist::Overview => ("overview", Key::OverviewChosen),
    };
    ui::arranger(
        id,
        move || chosen_items(of),
        move || available_sections(of),
        ArrangeLabels {
            chosen_title: ui::txt(move || t(chosen_title).into()),
            available_title: ui::txt(|| t(Key::QuickAvailable).into()),
            empty: ui::txt(|| t(Key::QuickEmpty).into()),
            add: named(Key::AddItem),
            remove: named(Key::RemoveItem),
            move_handle: named(Key::MoveItem),
            move_hint: ui::txt(|| t(Key::MoveHint).into()),
            moved_to: Box::new(|n, total| {
                tf(Key::MovedTo, &[("n", &n.to_string()), ("total", &total.to_string())]).into()
            }),
        },
        ArrangeActions { insert: Box::new(insert), move_to: Box::new(move_to), remove: Box::new(remove) },
    )
}
