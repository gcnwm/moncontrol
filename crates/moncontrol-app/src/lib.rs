//! MonControl: tray panel and main window for supported MSI monitors.

pub mod cli_install;
pub mod controls;
pub mod device;
pub mod i18n;
pub mod main_window;
pub mod notifications;
pub mod panel;
pub mod prefs;
pub mod store;
pub mod tray;
pub mod ui;
pub mod usage;

use nsh_base::theme;
use nsh_core::desktop::QuitMode;
use nsh_core::element::desktop::{current_window, on_reopen, open_window, set_quit_mode, window};
use nsh_core::prelude::*;

#[native_module("moncontrol/native")]
fn native(registry: &mut Registry) {
    registry.assets(assets!());
    registry.register::<App>();
    registry.register::<TrayPanelPreview>();
    registry.register::<MainPreview>();
}

/// Open the main window, or focus and restore it if it is already open.
pub fn show_main_window() {
    let w = window()
        .id("main")
        .title("MonControl")
        .default_size(size(px(960.0), px(680.0)))
        .attributes(ui::material::main_window_attributes())
        .content(|| {
            let win = current_window();
            win.on_focus_change(|focused| {
                if focused {
                    store::store().refresh();
                }
            });
            main_window::shell()
        });
    if let Some(win) = open_window(w) {
        win.focus();
    }
}

/// The app root. Starts tray-only, except on the first launch (when no preferences are stored
/// yet): then it opens the main window once so the user sees the app exists. Closing the main
/// window keeps the app running in the tray (`QuitMode::Explicit`).
#[component]
pub fn App() -> impl IntoElement {
    let first_launch = nsh_core::storage::Storage::get_item(store::PREFS_KEY).is_none();
    set_quit_mode(QuitMode::Explicit);
    store::start();
    tray::install();
    on_reopen(show_main_window);
    if first_launch {
        store::store().update_prefs(|_| {});
        show_main_window();
    }
    view()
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
