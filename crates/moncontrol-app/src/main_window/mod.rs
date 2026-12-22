//! The main window: a sidebar that mirrors the monitor's OSD menus (one sliding selection) with
//! Preferences in its bottom bar, the app's own title bar band with the page title and the page's
//! commands at its end, and the current page in a scroll.

mod category;
mod diagnostics;
#[cfg(debug_assertions)]
mod gallery;
mod modes;
mod overview;
mod preferences;

pub use modes::ProfileCommand;

use crate::i18n::{t, Key};
use crate::osd::Category;
use crate::store::store;
use crate::ui::{self, IconName, NavEntry};
use nsh_base::theme;
use nsh_core::prelude::*;

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Page {
    Overview,
    Monitor(Category),
    Preferences,
    #[cfg(debug_assertions)]
    Gallery,
}

impl Page {
    /// The OSD menus with a page of their own: all but OLED Care, which Overview holds (D1).
    fn menus() -> impl Iterator<Item = Category> {
        Category::ALL.into_iter().filter(|&c| c != Category::OledCare)
    }

    /// Sidebar order (also the order of the `mod+1`… shortcuts).
    pub fn all() -> Vec<Page> {
        let mut v = vec![Page::Overview];
        v.extend(Page::menus().map(Page::Monitor));
        v.push(Page::Preferences);
        #[cfg(debug_assertions)]
        v.push(Page::Gallery);
        v
    }

    pub fn key(self) -> &'static str {
        match self {
            Page::Overview => "dashboard",
            Page::Monitor(Category::AiNavigator) => "ai",
            Page::Monitor(Category::Gaming) => "gaming",
            Page::Monitor(Category::Modes) => "modes",
            Page::Monitor(Category::Input) => "input",
            Page::Monitor(Category::Pip) => "pip",
            Page::Monitor(Category::OledCare) => "oled_care",
            Page::Monitor(Category::General) => "general",
            Page::Preferences => "preferences",
            #[cfg(debug_assertions)]
            Page::Gallery => "gallery",
        }
    }

    /// The stored page key → its page; keys of the earlier layout map to their successor (OLED
    /// Care's settings now live on Overview).
    pub fn from_key(k: &str) -> Page {
        let k = match k {
            "settings" => "gaming",
            "profiles" => "modes",
            "oled_care" => "dashboard",
            k => k,
        };
        Page::all().into_iter().find(|p| p.key() == k).unwrap_or(Page::Overview)
    }

    /// Its name in the sidebar, the title bar and the application menu.
    pub fn label(self) -> Key {
        match self {
            Page::Overview => Key::Overview,
            Page::Monitor(c) => c.label(),
            Page::Preferences => Key::Preferences,
            #[cfg(debug_assertions)]
            Page::Gallery => Key::Gallery,
        }
    }

    fn icon(self) -> IconName {
        match self {
            Page::Overview => IconName::Gauge,
            Page::Monitor(Category::AiNavigator) => IconName::Sparkle,
            Page::Monitor(Category::Gaming) => IconName::Gamepad,
            Page::Monitor(Category::Modes) => IconName::Image,
            Page::Monitor(Category::Input) => IconName::Input,
            Page::Monitor(Category::Pip) => IconName::Pip,
            Page::Monitor(Category::OledCare) => IconName::Shield,
            Page::Monitor(Category::General) => IconName::Sliders,
            Page::Preferences => IconName::Gear,
            #[cfg(debug_assertions)]
            Page::Gallery => IconName::Grid,
        }
    }
}

/// The page shown, from the preferences (so the app menu and other windows can change it).
pub fn current_page() -> Page {
    Page::from_key(&store().prefs().page)
}

/// Show `page` in the main window.
pub fn go(page: Page) {
    store().update_prefs(|p| p.page = page.key().to_string());
}

/// The first nine pages with the shortcut that opens each (`mod+1` … `mod+9`, sidebar order).
pub fn page_shortcuts() -> impl Iterator<Item = (String, Page)> {
    Page::all().into_iter().take(9).enumerate().map(|(i, p)| (format!("mod+{}", i + 1), p))
}

/// Opens the Modes page and starts `command` there (the application menu's File items).
pub fn request_profile_command(command: ProfileCommand) {
    modes::request(command);
    go(Page::Monitor(Category::Modes));
}

fn sidebar_entries() -> Vec<NavEntry<Page>> {
    let item = |p: Page| NavEntry::Item { page: p, id: p.key(), icon: p.icon(), label: ui::txt(move || t(p.label()).into()) };
    let mut v = vec![item(Page::Overview), NavEntry::Section(ui::txt(|| t(Key::NavMonitor).into()))];
    v.extend(Page::menus().map(|c| item(Page::Monitor(c))));
    v
}

/// The sidebar's bottom bar: Preferences' gear (and, in debug builds, the component gallery's
/// grid), pinned under the list and selected while their page is shown.
fn sidebar_bar(page: Memo<Page>) -> View {
    let button = move |p: Page| ui::nav_button(p.key(), p.icon(), move || t(p.label()).into(), move || page.get() == p, move || go(p));
    let bar = view().flex_row().items_center().gap(px(ui::tokens::S1)).pt(px(ui::tokens::S2)).child(button(Page::Preferences));
    #[cfg(debug_assertions)]
    let bar = bar.child(button(Page::Gallery));
    bar
}

/// Commands a page puts at the trailing end of the title bar band.
fn page_actions(p: Page) -> Option<AnyElement> {
    match p {
        Page::Monitor(Category::Modes) => Some(modes::title_actions()),
        #[cfg(debug_assertions)]
        Page::Gallery => Some(gallery::title_actions()),
        _ => None,
    }
}

pub fn shell() -> impl IntoElement {
    let s = store();
    let page = computed(current_page);
    // Also in the application menu's Go, which Linux doesn't show.
    for (keys, p) in page_shortcuts() {
        on_key(&keys, move |_| go(p));
    }
    view()
        .flex_1()
        .flex_row()
        .bg(ui::tokens::window_fill)
        .text_color(move || theme().foreground)
        .child(
            ui::material::sidebar()
                .w(px(ui::tokens::SIDEBAR_W))
                .px(px(ui::tokens::S2))
                .pb(px(ui::tokens::S2))
                .border_r(ui::tokens::separator_width())
                .border_color(move || theme().border)
                .child(ui::material::title_band(view()))
                .child(
                    view()
                        .px(px(ui::tokens::S2))
                        .min_h(px(ui::tokens::H_MD))
                        .justify_center()
                        .window_drag(true)
                        .child(
                            text(move || SharedString::from(s.info().map_or_else(|| t(Key::NotConnected), |i| i.short_name)))
                                .text_size(ui::tokens::body_size())
                                .font_weight(FontWeight::MEDIUM)
                                .number_of_lines(1),
                        ),
                )
                // The list fits the window's minimum height at the default text size and scrolls
                // only when larger text makes it taller; the bar stays at the bottom. The scroll
                // reaches the sidebar's edges, so it does not clip the items' focus rings.
                .child(
                    scroll()
                        .flex_1()
                        .mx(px(-ui::tokens::S2))
                        .my(px(-ui::tokens::S1))
                        .child(view().px(px(ui::tokens::S2)).py(px(ui::tokens::S1)).child(ui::nav(sidebar_entries(), move || page.get(), go))),
                )
                .child(sidebar_bar(page)),
        )
        .child(
            ui::material::content_pane()
                .flex_1()
                .min_w(px(0.0))
                .child(ui::material::title_band(dynamic(move || {
                    let p = page.get();
                    untracked(|| {
                        let fade = motion().entering(ui::motion::fade_in(ui::motion::FAST));
                        view()
                            .flex_1()
                            .flex_row()
                            .items_center()
                            .bind_motion(&fade)
                            .child(
                                text(move || t(p.label()))
                                    .flex_1()
                                    .min_w(px(0.0))
                                    .px(px(ui::tokens::S6))
                                    .text_size(ui::tokens::subtitle_size())
                                    .font_weight(FontWeight::MEDIUM)
                                    .role(AccessibilityRole::Header)
                                    .number_of_lines(1),
                            )
                            .child(page_actions(p).map(ui::material::title_actions))
                            .into_element()
                    })
                })))
                .child(dynamic(move || {
                    let p = page.get();
                    untracked(|| {
                        let fade = motion().entering(ui::motion::fade_in(ui::motion::FAST));
                        scroll()
                            .test_id("page-scroll")
                            .flex_1()
                            .child(
                                view()
                                    // Centered in the pane, at most CONTENT_MAX_W wide: a wide window adds
                                    // even margins instead of stranding the page at the left edge.
                                    .self_center()
                                    .w_full()
                                    .max_w(px(ui::tokens::CONTENT_MAX_W))
                                    .px(px(ui::tokens::S6))
                                    .pt(px(ui::tokens::S2))
                                    .pb(px(ui::tokens::S6))
                                    .bind_motion(&fade)
                                    .child(page_view(p)),
                            )
                            .key(p.key())
                            .into_element()
                    })
                }))
                // Toasts float over the page, centered in the content pane (never over the
                // sidebar).
                .child(ui::toast_host(ui::ToastHost::Main).test_id("main-toasts")),
        )
}

fn page_view(p: Page) -> AnyElement {
    match p {
        Page::Overview => overview::page().into_element(),
        Page::Monitor(Category::Modes) => modes::page().into_element(),
        Page::Monitor(c) => category::page(c).into_element(),
        Page::Preferences => preferences::page().into_element(),
        #[cfg(debug_assertions)]
        Page::Gallery => gallery::page().into_element(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_keys_round_trip_and_old_keys_migrate() {
        for p in Page::all() {
            assert_eq!(Page::from_key(p.key()), p);
        }
        assert_eq!(Page::from_key("settings"), Page::Monitor(Category::Gaming));
        assert_eq!(Page::from_key("profiles"), Page::Monitor(Category::Modes));
        assert_eq!(Page::from_key("oled_care"), Page::Overview, "OLED Care moved into Overview");
        assert!(!Page::all().contains(&Page::Monitor(Category::OledCare)));
        assert_eq!(Page::from_key("nonsense"), Page::Overview);
        assert_eq!(Page::all()[1], Page::Monitor(Category::AiNavigator), "the OSD's order follows Overview");
    }
}
