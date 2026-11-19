//! The panel's quick controls, in the order of `prefs.quick_controls`; ids the connected
//! model lacks are skipped.

use crate::controls::setting_row;
use crate::store::store;
use crate::ui::IconName;
use nsh_core::prelude::*;

fn icon_for(id: &str) -> IconName {
    if id == "brightness" {
        return IconName::Sun;
    }
    let group = store().model().and_then(|m| m.catalog().iter().find(|s| s.id == id).map(|s| s.group)).unwrap_or("");
    IconName::for_group(group)
}

pub fn quick_controls() -> impl IntoElement {
    let s = store();
    // Remade when the chosen ids or the connected model change; nothing else is tracked.
    dynamic(move || {
        let ids = s.prefs().quick_controls;
        let Some(model) = s.model() else { return view().into_element() };
        untracked(|| {
            view()
                .gap(px(2.0))
                .children(ids.into_iter().filter_map(|id| {
                    let id: &'static str = model.catalog().iter().find(|x| x.id == id)?.id;
                    setting_row(id, 0, Some(icon_for(id)), false)
                }))
                .into_element()
        })
    })
}
