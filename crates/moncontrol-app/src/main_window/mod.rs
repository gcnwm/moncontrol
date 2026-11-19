//! The main window: a fixed sidebar (one sliding selection) and the current page in a scroll.

mod dashboard;
#[cfg(debug_assertions)]
mod gallery;
mod preferences;
mod profiles;
mod settings;

use crate::i18n::{t, Key};
use crate::store::store;
use crate::ui::{self, IconName, IconSize};
use nsh_base::{tab, tabs, theme};
use nsh_core::prelude::*;
use nsh_core::platform::Os;

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Page {
    Dashboard,
    Settings,
    Profiles,
    Preferences,
    #[cfg(debug_assertions)]
    Gallery,
}

impl Page {
    fn all() -> Vec<Page> {
        let mut v = vec![Page::Dashboard, Page::Settings, Page::Profiles, Page::Preferences];
        #[cfg(debug_assertions)]
        v.push(Page::Gallery);
        v
    }
    fn key(self) -> &'static str {
        match self {
            Page::Dashboard => "dashboard",
            Page::Settings => "settings",
            Page::Profiles => "profiles",
            Page::Preferences => "preferences",
            #[cfg(debug_assertions)]
            Page::Gallery => "gallery",
        }
    }
    fn from_key(k: &str) -> Page {
        Page::all().into_iter().find(|p| p.key() == k).unwrap_or(Page::Dashboard)
    }
    fn label(self) -> Key {
        match self {
            Page::Dashboard => Key::Overview,
            Page::Settings => Key::MonitorSettings,
            Page::Profiles => Key::ModesImport,
            Page::Preferences => Key::Preferences,
            #[cfg(debug_assertions)]
            Page::Gallery => Key::Gallery,
        }
    }
    fn icon(self) -> IconName {
        match self {
            Page::Dashboard => IconName::Gauge,
            Page::Settings => IconName::Sliders,
            Page::Profiles => IconName::Layers,
            Page::Preferences => IconName::Settings,
            #[cfg(debug_assertions)]
            Page::Gallery => IconName::Grid,
        }
    }
}

pub fn shell() -> impl IntoElement {
    let s = store();
    let page = signal(Page::from_key(&s.prefs().page));
    let go = move |p: Page| {
        page.set(p);
        s.update_prefs(|prefs| prefs.page = p.key().to_string());
    };
    view()
        .flex_1()
        .flex_row()
        .bg(move || theme().background.opacity(if matches!(os(), Os::MacOs | Os::Windows) { 0.0 } else { 1.0 }))
        .text_color(move || theme().foreground)
        .child(
            ui::material::sidebar()
                .w(px(ui::tokens::SIDEBAR_W))
                .p(px(ui::tokens::S2))
                .pt(move || nsh_core::element::desktop::title_bar().top + px(ui::tokens::S2))
                .gap(px(ui::tokens::S1))
                .border_r(ui::tokens::separator_width())
                .border_color(move || theme().border)
                .child(
                    view()
                        .px(px(ui::tokens::S2))
                        .h(px(ui::tokens::H_MD))
                        .justify_center()
                        .window_drag(true)
                        .child(text(move || SharedString::from(s.info().map_or_else(|| t(Key::NotConnected), |i| i.short_name))).text_size(ui::tokens::body_size()).font_weight(FontWeight::MEDIUM).number_of_lines(1)),
                )
                .child(
                    // Arrow keys move through the pages (roving focus); one selection slides.
                    tabs()
                        .gap(px(2.0))
                        .indicator_style(|s| {
                            s.left(px(0.0))
                                .right(px(0.0))
                                .rounded(move || ui::tokens::radius())
                                .bg(move || theme().sidebar_accent)
                                .transition_transform()
                                .duration(move || ui::motion::ms(ui::motion::BASE))
                                .ease_in_out()
                        })
                        .children(Page::all().into_iter().map(move |p| {
                            let selected = move || page.get() == p;
                            tab()
                                .selected(selected)
                                .on_press(move |_: &()| go(p))
                                .accessibility_label(Prop::bind(move || Some(SharedString::from(t(p.label())))))
                                .flex_row()
                                .items_center()
                                .gap(px(ui::tokens::S2))
                                .h(px(ui::tokens::H_MD))
                                .px(px(ui::tokens::S2))
                                .rounded(move || ui::tokens::radius())
                                .transition_colors()
                                .duration(ui::motion::INSTANT)
                                .hover(|s| s.bg(move || theme().sidebar_accent.opacity(0.5)))
                                .active(|s| s.bg(move || theme().sidebar_accent))
                                .focus_visible(|s| s.outline(px(2.0)).outline_color(move || theme().sidebar_ring))
                                .text_color(move || theme().sidebar_foreground)
                                .child(ui::icon(p.icon(), IconSize::Md).text_color(move || theme().primary))
                                .child(text(move || t(p.label())).text_size(ui::tokens::body_size()).font_weight(FontWeight::MEDIUM))
                        })),
                ),
        )
        .child(
            view().flex_1().min_w(px(0.0))
                .bg(move || theme().background.opacity(if os() == Os::Windows { 0.65 } else { 1.0 }))
                .child(view().h(move || nsh_core::element::desktop::title_bar().top).window_drag(true))
                .child(dynamic(move || {
                let p = page.get();
                untracked(|| {
                    let fade = motion().entering(ui::motion::fade_in(ui::motion::FAST));
                    scroll()
                        .test_id("page-scroll")
                        .flex_1()
                        .child(
                            view()
                                .self_stretch()
                                .max_w(px(760.0))
                                .p(px(ui::tokens::S6))
                                .gap(px(ui::tokens::S4))
                                .bind_motion(&fade)
                                .child(view().self_stretch().child(page_view(p))),
                        )
                        .key(p.key())
                        .into_element()
                })
            })),
        )
        .child(ui::toast_host())
}

fn page_view(p: Page) -> AnyElement {
    match p {
        Page::Dashboard => dashboard::page().into_element(),
        Page::Settings => settings::page().into_element(),
        Page::Profiles => profiles::page().into_element(),
        Page::Preferences => preferences::page().into_element(),
        #[cfg(debug_assertions)]
        Page::Gallery => gallery::page().into_element(),
    }
}

/// A page title line.
pub(crate) fn title(key: Key) -> impl IntoElement {
    text(move || t(key)).text_xl().font_weight(FontWeight::MEDIUM).role(AccessibilityRole::Header)
}

/// A card title line.
pub(crate) fn card_title(key: Key) -> impl IntoElement {
    text(move || t(key)).text_base().font_weight(FontWeight::MEDIUM).role(AccessibilityRole::Header)
}
