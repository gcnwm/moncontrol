//! The panel's quick controls, as `quick::tray_layout` draws `prefs.quick_controls`: settings,
//! collapsible groups (named after the OSD menu of their first setting), separators and spaces;
//! ids the connected model lacks are skipped.

use crate::controls::setting_row;
use crate::i18n::{Key, t};
use crate::quick::{self, TrayItem};
use crate::store::store;
use crate::ui::{
    self,
    tokens::{S0, S2, S3, S4},
};
use moncontrol_protocol::model::ModelId;
use nsh_core::prelude::*;

pub fn quick_controls() -> impl IntoElement {
    let s = store();
    // Remade when the chosen entries or the connected model change; nothing else is tracked (a
    // read-back or a group collapsing leaves the controls, and the focus on them, alone).
    let chosen = computed(move || s.prefs().quick_controls);
    let model = computed(move || s.model());
    dynamic(move || {
        let list = chosen.get();
        let Some(model) = model.get() else { return view().into_element() };
        untracked(|| {
            let has = |id: &str| model.catalog().iter().any(|x| x.id == id);
            let items = quick::tray_layout(&list, has, |_| true);
            view().gap(px(S0)).children(items.into_iter().filter_map(|i| entry(model, i))).into_element()
        })
    })
}

fn entry(model: ModelId, item: TrayItem) -> Option<AnyElement> {
    match item {
        TrayItem::Setting(id) => {
            let id: &'static str = model.catalog().iter().find(|x| x.id == id)?.id;
            setting_row(id, 0, Some(quick::icon_for(id)), false).map(IntoElement::into_element)
        }
        TrayItem::Group { token, title, items, .. } => {
            let s = store();
            let open = {
                let token = token.clone();
                computed(move || s.prefs().group_open(&token, true))
            };
            let toggled = token.clone();
            let content = view().gap(px(S0)).px(px(S3)).children(items.into_iter().filter_map(|i| entry(model, i)));
            // The header's title inset (`S3`, a card's row spine) is drawn outside the rows here,
            // so its title starts on the rows' icon spine; the rows return to theirs.
            Some(
                ui::disclosure(
                    move || t(title.map_or(Key::QuickGroup, |c| c.label())).into(),
                    move || open.get(),
                    move |open| s.update_prefs(|p| p.set_group_open(&toggled, open)),
                    content,
                )
                .mx(px(-S3))
                .into_element(),
            )
        }
        TrayItem::Separator(_) => {
            Some(view().py(px(S2)).child(ui::separator()).test_id("tray-separator").into_element())
        }
        TrayItem::Spacer(_) => {
            Some(view().h(px(S4)).accessibility_elements_hidden(true).test_id("tray-spacer").into_element())
        }
    }
}
