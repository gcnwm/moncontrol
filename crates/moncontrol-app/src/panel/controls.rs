//! The panel's quick controls, in the order of `prefs.quick_controls`; ids the connected
//! model lacks are skipped.

use crate::controls::setting_row;
use crate::store::store;
use crate::ui::IconName;
use nsh_core::prelude::*;

/// Brightness gets its sun; every other control the icon of its OSD page.
fn icon_for(id: &str) -> IconName {
    use crate::osd::Category::*;
    if id == "brightness" {
        return IconName::Sun;
    }
    match crate::osd::category_of(id) {
        Some(AiNavigator) => IconName::Sparkle,
        Some(Gaming) => IconName::Gamepad,
        Some(Modes) => IconName::Image,
        Some(Input) => IconName::Input,
        Some(Pip) => IconName::Pip,
        Some(OledCare) => IconName::Shield,
        _ => IconName::Sliders,
    }
}

pub fn quick_controls() -> impl IntoElement {
    let s = store();
    // Remade when the chosen ids or the connected model change; nothing else is tracked (a read-back
    // leaves the controls, and the focus on them, alone).
    let chosen = computed(move || s.prefs().quick_controls);
    let model = computed(move || s.model());
    dynamic(move || {
        let ids = chosen.get();
        let Some(model) = model.get() else { return view().into_element() };
        untracked(|| {
            view()
                .gap(px(crate::ui::tokens::S0))
                .children(ids.into_iter().filter_map(|id| {
                    let id: &'static str = model.catalog().iter().find(|x| x.id == id)?.id;
                    setting_row(id, 0, Some(icon_for(id)), false)
                }))
                .into_element()
        })
    })
}
