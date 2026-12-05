//! The tray icon: a click opens the panel as a popup window under (or above) the icon; the
//! menu opens the main window, checks for updates (macOS and Windows) or quits.

use crate::i18n::{t, Key};
use crate::panel;
use crate::store::store;
use nsh_core::desktop::{Display, WindowKind, WindowPosition};
use nsh_core::element::desktop::{displays, open_window, quit, set_tray, tray, window, MenuItem, TrayClickEvent};
use nsh_core::prelude::*;

/// Panel height for `n` quick controls: header, rows of `ROW` + gap, and room for one banner
/// line (reminder, cleaning, error or HDR). Fixed before the popup opens, because on Windows it
/// opens above the taskbar and must not grow past its anchor afterwards.
pub fn panel_height(n: usize) -> f32 {
    (124.0 + 44.0 * n as f32).clamp(200.0, 560.0)
}

/// Centered on the icon, on the side of its display with more room, kept inside the
/// display's visible area (nsh-desktop "A window at the icon").
pub fn at_icon(icon: Bounds<Points>, size: Size<Points>, displays: &[Display]) -> Point<Points> {
    let inside = |b: &Bounds<Points>, p: Point<Points>| {
        p.x >= b.origin.x && p.x < b.origin.x + b.size.width && p.y >= b.origin.y && p.y < b.origin.y + b.size.height
    };
    let Some(display) = displays.iter().find(|d| inside(&d.bounds, icon.origin)).or(displays.first()) else {
        return point(icon.origin.x, icon.origin.y + icon.size.height);
    };
    let area = display.visible_bounds;
    let below = icon.origin.y < area.origin.y + area.size.height / 2.0;
    let x = icon.origin.x + (icon.size.width - size.width) / 2.0;
    let y = if below { icon.origin.y + icon.size.height + px(4.0) } else { icon.origin.y - size.height - px(4.0) };
    let clamp = |v: Points, min: Points, max: Points| v.max(min).min(max);
    point(
        clamp(x, area.origin.x, area.origin.x + area.size.width - size.width),
        clamp(y, area.origin.y, area.origin.y + area.size.height - size.height),
    )
}

fn open_panel(e: &TrayClickEvent) {
    let n = store().prefs().quick_controls.len();
    let size = size(px(crate::ui::tokens::PANEL_W), px(panel_height(n)));
    let mut w = window()
        .id("tray-panel")
        .kind(WindowKind::Popup)
        .attributes(crate::ui::material::panel_window_attributes())
        .title("MonControl")
        .default_size(size)
        .content(|| {
            store().track_window("tray-panel", nsh_core::element::desktop::current_window());
            panel::tray_panel()
        });
    if let Some(bounds) = e.bounds {
        w = w.default_position(WindowPosition::At(at_icon(bounds, size, &displays())));
    }
    if let Some(win) = open_window(w) {
        win.focus();
    }
    store().refresh();
}

/// Install the tray icon; its menu follows the language.
pub fn install() {
    effect(|| {
        let mut items = vec![MenuItem::new(t(Key::OpenApp)).on_select(crate::show_main_window)];
        if crate::updates::supported() {
            items.push(MenuItem::new(t(Key::CheckForUpdates)).on_select(crate::updates::check_now));
        }
        items.extend([MenuItem::separator(), MenuItem::new(t(Key::Quit)).on_select(quit)]);
        set_tray(tray().icon(asset!("tray.svg")).tooltip("MonControl").on_click(open_panel).menu(items));
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn display(x: f32, y: f32, w: f32, h: f32, top_bar: f32) -> Display {
        let bounds = Bounds { origin: point(px(x), px(y)), size: size(px(w), px(h)) };
        let visible = Bounds { origin: point(px(x), px(y + top_bar)), size: size(px(w), px(h - top_bar)) };
        Display::new(nsh_core::desktop::DisplayId(1), bounds, visible, true)
    }

    #[test]
    fn panel_opens_below_a_menu_bar_icon_and_stays_on_screen() {
        let d = [display(0.0, 0.0, 1440.0, 900.0, 25.0)];
        let icon = Bounds { origin: point(px(1400.0), px(0.0)), size: size(px(24.0), px(24.0)) };
        let p = at_icon(icon, size(px(320.0), px(400.0)), &d);
        assert_eq!((p.x, p.y), (px(1440.0 - 320.0), px(28.0)));
    }

    #[test]
    fn panel_opens_above_a_bottom_taskbar_icon() {
        let d = [display(0.0, 0.0, 1920.0, 1080.0, 0.0)];
        let icon = Bounds { origin: point(px(1700.0), px(1050.0)), size: size(px(24.0), px(24.0)) };
        let p = at_icon(icon, size(px(320.0), px(400.0)), &d);
        assert_eq!(p.y, px(1050.0 - 400.0 - 4.0));
        assert_eq!(p.x, px(1700.0 + 12.0 - 160.0));
    }

    #[test]
    fn height_tracks_controls() {
        assert_eq!(panel_height(0), 200.0);
        assert_eq!(panel_height(5), 344.0);
        assert_eq!(panel_height(20), 560.0);
    }
}
