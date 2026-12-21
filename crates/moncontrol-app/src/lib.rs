//! MonControl: tray panel and main window for supported MSI monitors.

pub mod cli_install;
pub mod controls;
pub mod device;
#[cfg(any(target_os = "macos", test))]
mod dock;
pub mod i18n;
pub mod main_window;
pub mod notifications;
pub mod osd;
pub mod panel;
pub mod prefs;
pub mod profile_store;
pub mod quick;
pub mod store;
pub mod tray;
pub mod ui;
pub mod updates;
pub mod usage;

use nsh_base::theme;
use nsh_core::desktop::{MenuRole, QuitMode};
use nsh_core::element::desktop::{current_window, on_reopen, open_window, set_application_menu, set_quit_mode, window, MenuItem};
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
            #[cfg(target_os = "macos")]
            dock::mounted();
            let win = current_window();
            store::store().track_window("main", win.clone());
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

/// The app root. Starts tray-only after the first launch (when preferences are stored), unless
/// the window is the app: when the user turned "Keep running after the window closes" off, or on
/// a Linux desktop by default, where there may be no tray (`prefs::launch_policy`). Then the main
/// window opens at launch and closing it quits.
#[component]
pub fn App() -> impl IntoElement {
    if matches!(device::backend().claim_instance(), device::InstanceClaim::Secondary { .. }) {
        nsh_core::element::desktop::quit();
        return view();
    }
    let first_launch = nsh_core::storage::Storage::get_item(store::PREFS_KEY).is_none();
    store::start();
    let s = store::store();
    let policy = prefs::launch_policy(first_launch, s.keep_running());
    effect(move || {
        let quit_on_close = !s.keep_running();
        set_quit_mode(if quit_on_close { QuitMode::LastWindowClosed } else { QuitMode::Explicit });
    });
    #[cfg(target_os = "macos")]
    dock::install(s.main_open);
    tray::install();
    app_menu();
    on_reopen(show_main_window);
    if first_launch {
        s.save_prefs();
    }
    if policy.show_window {
        show_main_window();
    }
    updates::start();
    view()
}

/// The application menu (macOS's menu bar; elsewhere only its shortcuts): About, Check for
/// Updates… (macOS and Windows), Preferences… (mod+,), Hide, Quit, and the Window menu. It follows
/// the language.
fn app_menu() {
    effect(|| {
        let prefs_label = i18n::t(i18n::Key::PreferencesMenu).to_string();
        let mut items = vec![MenuItem::role(MenuRole::About).label(i18n::t(i18n::Key::AboutApp))];
        if updates::supported() {
            items.push(MenuItem::new(i18n::t(i18n::Key::CheckForUpdates)).on_select(updates::check_now));
        }
        items.extend([
            MenuItem::separator(),
            MenuItem::new(prefs_label).shortcut("mod+,").on_select(|| {
                main_window::go(main_window::Page::Preferences);
                show_main_window();
            }),
            MenuItem::separator(),
            MenuItem::role(MenuRole::Hide),
            MenuItem::role(MenuRole::HideOthers),
            MenuItem::role(MenuRole::ShowAll),
            MenuItem::separator(),
            MenuItem::role(MenuRole::Quit),
        ]);
        set_application_menu(vec![
            MenuItem::submenu("MonControl", items),
            MenuItem::submenu("Window", [MenuItem::role(MenuRole::Minimize), MenuItem::role(MenuRole::Zoom), MenuItem::role(MenuRole::Close)]),
        ]);
    });
}

/// The tray panel alone at its size (tests and the component gallery).
#[component]
pub fn TrayPanelPreview() -> impl IntoElement {
    store::start_preview();
    view()
        .flex_1()
        .bg(move || theme().background)
        .items_center()
        .child(view().w(px(ui::tokens::PANEL_W)).h(move || px(tray::panel_height())).child(panel::tray_panel()))
}

/// The main window without tray or window wiring (tests).
#[component]
pub fn MainPreview() -> impl IntoElement {
    store::start_preview();
    main_window::shell()
}
