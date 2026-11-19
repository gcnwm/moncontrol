//! The tray panel: header (device, HDR, actions), mode and usage line, quick controls, and
//! the footer for cleaning or errors.

mod controls;
mod header;

use crate::i18n::{t, tf, Key};
use crate::store::{error_text, store};
use crate::ui::{self, BannerVariant, IconName, Size, Variant};
use nsh_base::theme;
use nsh_core::prelude::*;

pub fn tray_panel() -> impl IntoElement {
    let s = store();
    let win = current_window_handle();
    on_key("escape", move |_| {
        if let Some(w) = &win {
            w.close();
        }
    });
    let enter = motion().entering(ui::motion::rise_in(ui::motion::D1, ui::motion::SLOW));
    ui::material::floating()
        .flex_1()
        .text_color(move || theme().popover_foreground)
        .child(
            view()
                .flex_1()
                .p(px(ui::tokens::S3))
                .gap(px(ui::tokens::S2))
                .bind_motion(&enter)
                .child(header::header())
                .child(ui::separator())
                .child(dynamic(move || {
                    let loaded = s.loaded();
                    let connected = s.read().is_some();
                    untracked(|| {
                        if !loaded {
                            loading().into_element()
                        } else if !connected {
                            ui::empty(
                                IconName::Monitor,
                                || t(Key::NotFound).into(),
                                None,
                                Some(ui::btn(|| SharedString::from(t(Key::Retry)), Variant::Secondary, Size::Sm, move || s.refresh()).into_element()),
                            )
                            .into_element()
                        } else {
                            controls::quick_controls().into_element()
                        }
                    })
                }))
                .child(footer()),
        )
        .child(ui::toast_host())
}

fn current_window_handle() -> Option<nsh_core::element::desktop::WindowRef> {
    Some(nsh_core::element::desktop::current_window())
}

fn loading() -> View {
    view()
        .gap(px(ui::tokens::S3))
        .py(px(ui::tokens::S2))
        .children((0..3).map(|_| view().flex_row().gap(px(ui::tokens::S3)).items_center().child(ui::skeleton(16.0, 16.0)).child(ui::skeleton(180.0, 12.0))))
}

fn footer() -> impl IntoElement {
    let s = store();
    view()
        .gap(px(ui::tokens::S2))
        .child(when(move || s.cleaning(), move || {
            ui::motion::glide();
            ui::banner(
                BannerVariant::Info,
                move || tf(Key::Cleaning, &[("n", &s.cleaning_minutes_left().unwrap_or(0).to_string())]).into(),
                Some(ui::btn(|| SharedString::from(t(Key::ScreenBack)), Variant::Ghost, Size::Sm, move || s.end_cleaning()).into_element()),
            )
        }))
        .child(when(move || s.loaded() && s.read().is_some() && s.error().is_some(), move || {
            ui::motion::glide();
            ui::banner(BannerVariant::Danger, move || s.error().map(|e| error_text(&e)).unwrap_or_default().into(), None)
        }))
        .child(when(move || s.hdr(), move || ui::banner(BannerVariant::Warning, || t(Key::HdrBanner).into(), None)))
}
