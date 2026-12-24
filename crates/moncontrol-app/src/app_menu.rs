//! The application menu: macOS's menu bar, and elsewhere its shortcuts. Every page shortcut and
//! profile command has its item here, so people can find it (NSH design guide, "Give desktop
//! apps a complete application menu").
//!
//! Every item is labelled by `i18n`, also the standard ones: MonControl picks its own language,
//! while NSH labels a role by the system's.

use crate::i18n::{Key, t};
use crate::main_window::{self, Page, ProfileCommand};
use crate::store::store;
use crate::{show_main_window, updates};
use nsh_core::desktop::MenuRole;
use nsh_core::element::desktop::{MenuItem, set_application_menu};
use nsh_core::platform::Os;
use nsh_core::prelude::*;

const WEBSITE: &str = "https://github.com/gcnwm/moncontrol";
pub const NEW_ISSUE: &str = "https://github.com/gcnwm/moncontrol/issues/new/choose";

/// Shows the menu and keeps it current: its language, the page shown (checked in Go) and whether
/// there are profiles to back up.
pub fn install() {
    let s = store();
    let page = computed(main_window::current_page);
    let can_back_up = computed(move || s.has_stored_profiles());
    effect(move || {
        set_application_menu(vec![
            MenuItem::submenu("MonControl", app_items()),
            MenuItem::submenu(t(Key::MenuFile), file_items(can_back_up.get())),
            MenuItem::submenu(t(Key::MenuEdit), edit_items()),
            MenuItem::submenu(t(Key::MenuView), [role(MenuRole::ToggleFullScreen, Key::MenuFullScreen)]),
            MenuItem::submenu(t(Key::MenuGo), go_items(page.get())),
            MenuItem::submenu(
                t(Key::MenuWindow),
                [
                    role(MenuRole::Minimize, Key::MenuMinimize),
                    role(MenuRole::Zoom, Key::MenuZoom),
                    role(MenuRole::Close, Key::MenuClose),
                ],
            ),
            MenuItem::submenu(
                t(Key::MenuHelp),
                [link(Key::MenuWebsite, WEBSITE), link(Key::MenuReportIssue, NEW_ISSUE)],
            ),
        ]);
    });
}

fn role(role: MenuRole, label: Key) -> MenuItem {
    MenuItem::role(role).label(t(label))
}

fn link(label: Key, url: &'static str) -> MenuItem {
    MenuItem::new(t(label)).on_select(move || drop(open_url(url)))
}

fn show_page(page: Page) {
    main_window::go(page);
    show_main_window();
}

fn app_items() -> Vec<MenuItem> {
    let mut items = vec![role(MenuRole::About, Key::AboutApp)];
    if updates::supported() {
        items.push(MenuItem::new(t(Key::CheckForUpdates)).on_select(updates::check_now));
    }
    items.extend([
        MenuItem::separator(),
        MenuItem::new(t(Key::PreferencesMenu)).shortcut("mod+,").on_select(|| show_page(Page::Preferences)),
        MenuItem::separator(),
        role(MenuRole::Hide, Key::MenuHide),
    ]);
    if os() == Os::MacOs {
        items.extend([role(MenuRole::HideOthers, Key::MenuHideOthers), role(MenuRole::ShowAll, Key::MenuShowAll)]);
    }
    items.extend([MenuItem::separator(), role(MenuRole::Quit, Key::MenuQuit)]);
    items
}

/// The Modes page's profile commands: each opens that page and starts there.
fn file_items(can_back_up: bool) -> Vec<MenuItem> {
    let command = |label: Key, command: ProfileCommand| {
        MenuItem::new(t(label)).on_select(move || {
            main_window::request_profile_command(command);
            show_main_window();
        })
    };
    vec![
        command(Key::ImportGi, ProfileCommand::ImportGi),
        MenuItem::separator(),
        command(Key::BackupProfiles, ProfileCommand::BackUp).disabled(!can_back_up),
        command(Key::RestoreProfiles, ProfileCommand::Restore),
    ]
}

fn edit_items() -> Vec<MenuItem> {
    vec![
        role(MenuRole::Undo, Key::MenuUndo),
        role(MenuRole::Redo, Key::MenuRedo),
        MenuItem::separator(),
        role(MenuRole::Cut, Key::MenuCut),
        role(MenuRole::Copy, Key::MenuCopy),
        role(MenuRole::Paste, Key::MenuPaste),
        role(MenuRole::SelectAll, Key::MenuSelectAll),
    ]
}

/// The sidebar's pages with their shortcuts, the one shown checked.
fn go_items(current: Page) -> Vec<MenuItem> {
    main_window::page_shortcuts()
        .map(|(keys, page)| {
            MenuItem::new(t(page.label())).shortcut(&keys).checked(page == current).on_select(move || show_page(page))
        })
        .collect()
}
