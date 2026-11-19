//! MonControl: tray panel and main window for supported MSI monitors.

pub mod controls;
pub mod device;
pub mod exposure;
pub mod i18n;
pub mod main_window;
pub mod panel;
pub mod prefs;
pub mod store;
pub mod tray;
pub mod ui;
pub mod usage;

use nsh_base::theme;
use nsh_core::element::desktop::current_window;
use nsh_core::prelude::*;

#[native_module("moncontrol/native")]
fn native(registry: &mut Registry) {
    registry.assets(assets!());
    registry.register::<App>();
    registry.register::<TrayPanelPreview>();
    registry.register::<MainPreview>();
}

/// The main window. Hidden at launch (the tray shows it), except on the first launch, when no
/// preferences are stored yet: then it opens once so the user sees the app exists. Closing it
/// only hides it.
#[component]
pub fn App() -> impl IntoElement {
    let first_launch = nsh_core::storage::Storage::get_item(store::PREFS_KEY).is_none();
    let win = current_window();
    win.set(ui::material::main_window_attributes());
    let w = win.clone();
    win.on_close_press(move |_| w.hide());
    win.on_focus_change(|focused| {
        if focused {
            store::store().refresh();
        }
    });
    store::start();
    tray::install();
    if first_launch {
        store::store().update_prefs(|_| {});
        win.focus();
    }
    main_window::shell()
}

/// The tray panel alone at its size (tests and the component gallery).
#[component]
pub fn TrayPanelPreview() -> impl IntoElement {
    store::start();
    view()
        .flex_1()
        .bg(move || theme().background)
        .items_center()
        .child(view().w(px(ui::tokens::PANEL_W)).h(px(tray::panel_height(5))).child(panel::tray_panel()))
}

/// The main window without tray or window wiring (tests).
#[component]
pub fn MainPreview() -> impl IntoElement {
    store::start();
    main_window::shell()
}
