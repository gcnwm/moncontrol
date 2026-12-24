//! The tray icon: a click opens the panel as a popup window under (or above) the icon; the
//! menu opens the main window, checks for updates (macOS and Windows) or quits.

use crate::i18n::{Key, t};
use crate::panel;
use crate::store::store;
use nsh_core::desktop::{Display, WindowKind, WindowPosition};
use nsh_core::element::desktop::{MenuItem, TrayClickEvent, displays, open_window, quit, set_tray, tray, window};
use nsh_core::prelude::*;

/// The panel's height for the chosen entries as the tray draws them now (`quick::panel_height`).
/// Before the first read every setting id counts.
pub fn panel_height() -> f32 {
    let s = store();
    let prefs = s.prefs();
    let model = s.model();
    let has = |id: &str| model.is_none_or(|m| m.catalog().iter().any(|x| x.id == id));
    crate::quick::panel_height(&crate::quick::tray_layout(&prefs.quick_controls, has, |token| {
        prefs.group_open(token, true)
    }))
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
    let size = size(px(crate::ui::tokens::PANEL_W), px(panel_height()));
    let mut w = window()
        .id("tray-panel")
        .kind(WindowKind::Popup)
        .attributes(crate::ui::material::panel_window_attributes())
        .title("MonControl")
        .default_size(size)
        .content(|| {
            store().track_window("tray-panel", nsh_core::element::desktop::current_window());
            // NSH 0.11.0 builds content before creating the HWND (element/desktop.rs:866).
            // Queue the first attempt now so it runs on the UI thread after mount,
            // while the popup is hidden pending its first frame (app_window.rs `first_show`).
            #[cfg(windows)]
            {
                let first = nsh_core::element::run_on_main_thread(round_panel);
                // NSH cancels the fallback with the panel content.
                spawn(async move {
                    use std::time::{Duration, Instant};

                    if matches!(first.await, Ok(true)) {
                        return;
                    }
                    let deadline = Instant::now() + Duration::from_secs(1);
                    loop {
                        timer(Duration::from_millis(32)).await;
                        if Instant::now() >= deadline || round_panel() {
                            break;
                        }
                    }
                });
            }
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

// NSH 0.11.0 shell.rs:258-284 gives Popup the tool style and Normal (the
// identically titled main window) none. Match the exact title even before show.
#[cfg(any(windows, test))]
fn is_panel(tool: bool, title: &[u16]) -> bool {
    tool && title.iter().copied().eq("MonControl".encode_utf16())
}

#[test]
fn only_tool_with_exact_panel_title_matches() {
    let title = "MonControl".encode_utf16().collect::<Vec<_>>();
    assert!(is_panel(true, &title));
    assert!(!is_panel(false, &title));
    assert!(!is_panel(true, &"MonControl settings".encode_utf16().collect::<Vec<_>>()));
    assert!(!is_panel(true, &[]));
}

#[cfg(windows)]
// NSH runs the engine and native windows on different threads. Search
// top-level windows across threads, filtering by process before reading titles.
fn round_panel() -> bool {
    use nsh_platform_windows::windows::{
        Win32::{
            Foundation::{HWND, LPARAM},
            Graphics::Dwm::{DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND, DwmSetWindowAttribute},
            System::Threading::GetCurrentProcessId,
            UI::WindowsAndMessaging::{
                EnumWindows, GWL_EXSTYLE, GetWindowLongW, GetWindowTextW, GetWindowThreadProcessId, WS_EX_TOOLWINDOW,
            },
        },
        core::BOOL,
    };

    unsafe extern "system" fn visit(hwnd: HWND, found: LPARAM) -> BOOL {
        // SAFETY: enumeration supplies a top-level HWND. The
        // title buffer has room for an extra character to reject longer names.
        unsafe {
            let mut pid = 0;
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
            if pid != GetCurrentProcessId() {
                return true.into();
            }
            let mut title = [0; 12];
            let len = GetWindowTextW(hwnd, &mut title) as usize;
            let tool = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW.0 != 0;
            if !is_panel(tool, &title[..len]) {
                return true.into();
            }
            // NSH 0.11.0 shell.rs:955-1024 sets DEFAULT at open and resets it only on
            // backdrop, shadow, frame or zoom changes. This popup stays fixed. Ignore unsupported DWM.
            let preference = DWMWCP_ROUND;
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_WINDOW_CORNER_PREFERENCE,
                (&raw const preference).cast(),
                std::mem::size_of_val(&preference) as u32,
            );
            // Stop even if this Windows version ignores the preference.
            *(found.0 as *mut bool) = true;
        }
        false.into()
    }

    let mut found = false;
    // SAFETY: EnumWindows calls visit synchronously, so found stays live
    // and exclusively available to the callback until enumeration returns.
    unsafe {
        let _ = EnumWindows(Some(visit), LPARAM((&raw mut found) as isize));
    }
    found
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
}
