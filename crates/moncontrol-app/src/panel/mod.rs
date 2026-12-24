//! The tray panel: header (device, HDR, actions), mode and usage line, quick controls, and
//! the footer for cleaning or errors.

mod controls;
mod header;

pub use header::mode_select;

use crate::i18n::{self, Key, t, tf};
use crate::store::{error_text, reminder_banner_text, store};
use crate::ui::{self, BannerVariant, IconName, Size, Variant};
use nsh_base::theme;
use nsh_core::prelude::*;

pub fn tray_panel() -> impl IntoElement {
    let s = store();
    let win = nsh_core::element::desktop::current_window();
    on_key("escape", move |_| win.close());
    let state = computed(move || (s.loaded(), s.model().is_some()));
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
                .child(
                    scroll().flex_1().test_id("tray-scroll").child(
                        view()
                            .self_stretch()
                            .gap(px(ui::tokens::S2))
                            .child(dynamic(move || {
                                let (loaded, connected) = state.get();
                                untracked(|| {
                                    if !loaded {
                                        loading().into_element()
                                    } else if !connected {
                                        ui::empty(
                                            IconName::Monitor,
                                            || t(Key::NotFound).into(),
                                            None,
                                            Some(
                                                ui::btn(
                                                    || SharedString::from(t(Key::Retry)),
                                                    Variant::Secondary,
                                                    Size::Sm,
                                                    move || s.refresh(),
                                                )
                                                .into_element(),
                                            ),
                                        )
                                        .into_element()
                                    } else {
                                        controls::quick_controls().into_element()
                                    }
                                })
                            }))
                            .child(footer()),
                    ),
                ),
        )
        .child(ui::toast_host(ui::ToastHost::Panel))
}

fn loading() -> View {
    view().gap(px(ui::tokens::S3)).py(px(ui::tokens::S2)).children((0..3).map(|_| {
        view()
            .flex_row()
            .gap(px(ui::tokens::S3))
            .items_center()
            .child(ui::skeleton(16.0, 16.0))
            .child(ui::skeleton(180.0, 12.0))
    }))
}

fn footer() -> impl IntoElement {
    let s = store();
    view()
        .gap(px(ui::tokens::S2))
        .child(when(
            move || !s.pending_reminders().is_empty(),
            move || {
                ui::motion::glide();
                dynamic(move || {
                    let reminders = s.pending_reminders();
                    untracked(move || {
                        view()
                            .test_id("tray-pending-reminder-banner")
                            .gap(px(ui::tokens::S2))
                            .children(reminders.into_iter().map(move |pending| {
                                let id = pending.id;
                                let p_for_text = pending.clone();
                                ui::banner(
                                    BannerVariant::Warning,
                                    move || reminder_banner_text(&p_for_text, i18n::current()).into(),
                                    Some(
                                        ui::btn_with(
                                            || SharedString::from(t(Key::ReviewReminder)),
                                            Variant::Secondary,
                                            Size::Sm,
                                            None,
                                            false,
                                            move || s.open_reminder_dialog(id),
                                        )
                                        .into_element(),
                                    ),
                                )
                                .test_id(&format!("tray-pending-reminder-banner-{id}"))
                            }))
                            .into_element()
                    })
                })
            },
        ))
        .child(when(
            move || s.cleaning(),
            move || {
                ui::motion::glide();
                ui::banner(
                    BannerVariant::Info,
                    move || tf(Key::Cleaning, &[("n", &s.cleaning_minutes_left().unwrap_or(0).to_string())]).into(),
                    Some(
                        ui::btn(
                            || SharedString::from(t(Key::ScreenBack)),
                            Variant::Ghost,
                            Size::Sm,
                            move || s.end_cleaning(),
                        )
                        .into_element(),
                    ),
                )
            },
        ))
        .child(when(
            move || s.loaded() && s.read().is_some() && s.error().is_some(),
            move || {
                ui::motion::glide();
                ui::banner(
                    BannerVariant::Danger,
                    move || s.error().map(|e| error_text(&e)).unwrap_or_default().into(),
                    None,
                )
            },
        ))
}
