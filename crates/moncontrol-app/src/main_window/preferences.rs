//! Preferences: language, which settings the tray panel shows (and their order), whether the app
//! keeps running after its window closes, whether it opens at login, and the optional
//! command-line tool.

use crate::cli_install::{self, CliInstallStatus};
use crate::i18n::{self, setting_label, t, tf, Key};
use crate::osd::{self, Category};
use crate::store::store;
use crate::ui::{self, BannerVariant, IconName, SegOption, Size, Tone, Variant};
use moncontrol_protocol::catalog::Risk;
use nsh_base::theme;
use nsh_core::desktop::LaunchAtLoginError;
use nsh_core::element::desktop::{launch_at_login, set_launch_at_login};
use nsh_core::prelude::*;

fn set_quick(id: &'static str, on: bool) {
    store().update_prefs(|p| {
        let has = p.quick_controls.iter().position(|x| x == id);
        match (on, has) {
            (true, None) => p.quick_controls.push(id.to_string()),
            (false, Some(i)) => {
                p.quick_controls.remove(i);
            }
            _ => {}
        }
    });
}

fn move_quick(id: &str, delta: isize) {
    store().update_prefs(|p| {
        if let Some(i) = p.quick_controls.iter().position(|x| x == id) {
            let j = i as isize + delta;
            if j >= 0 && (j as usize) < p.quick_controls.len() {
                p.quick_controls.swap(i, j as usize);
            }
        }
    });
}

fn chosen_list() -> impl IntoElement {
    let s = store();
    let chosen = computed(move || s.prefs().quick_controls);
    let current = computed(move || s.model());
    dynamic(move || {
        let ids = chosen.get();
        let model = current.get();
        untracked(|| {
            let n = ids.len();
            view()
                .children(ids.into_iter().enumerate().filter_map(|(i, id)| {
                    let id: &'static str = model?.catalog().iter().find(|x| x.id == id)?.id;
                    Some(
                        view()
                            .flex_row()
                            .items_center()
                            .gap(px(ui::tokens::S2))
                            .min_h(px(ui::tokens::ROW))
                            .child(text(move || setting_label(id, i18n::current())).flex_1().text_size(ui::tokens::body_size()))
                            .child(ui::icon_btn(IconName::ArrowUp, || t(Key::MoveUp).into(), Variant::Ghost, Size::Sm, i == 0, move || move_quick(id, -1)))
                            .child(ui::icon_btn(IconName::ArrowDown, || t(Key::MoveDown).into(), Variant::Ghost, Size::Sm, i + 1 == n, move || move_quick(id, 1)))
                            .child(ui::toggle_switch(true, move || setting_label(id, i18n::current()).into(), false, move |on| set_quick(id, on))),
                    )
                }))
                .into_element()
        })
    })
}

/// Settings available to add, grouped by OSD page. Chosen controls already have a row above.
fn available_settings() -> impl IntoElement {
    let s = store();
    let current = computed(move || s.model());
    let chosen = computed(move || s.prefs().quick_controls);
    dynamic(move || {
        let model = current.get();
        let chosen = chosen.get();
        untracked(|| {
            let Some(model) = model else { return view().into_element() };
            view()
                .gap(px(ui::tokens::S2))
                .children(Category::ALL.into_iter().filter_map(move |c| {
                    let ids: Vec<&'static str> = osd::groups(c)
                        .flat_map(|g| g.ids.iter().copied())
                        .filter(|id| !osd::drawn_elsewhere(id) && !chosen.iter().any(|v| v == id))
                        .filter(|id| model.catalog().iter().any(|x| x.id == *id && x.risk != Risk::Blocked))
                        .collect();
                    if ids.is_empty() {
                        return None;
                    }
                    Some(view()
                        .child(
                            text(move || t(c.label()))
                                .text_size(ui::tokens::caption_size())
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(move || theme().muted_foreground)
                                .py(px(ui::tokens::S1))
                                .role(AccessibilityRole::Header),
                        )
                        .children(ids.into_iter().map(move |id| {
                            ui::row(
                                0,
                                None,
                                move || setting_label(id, i18n::current()).into(),
                                None,
                                ui::toggle_switch(false, move || setting_label(id, i18n::current()).into(), false, move |v| set_quick(id, v)),
                            )
                        })))
                }))
                .into_element()
        })
    })
}

/// Open at login. The system owns this setting (the user may change it in the system's settings),
/// so it is read each time the page is built and never stored or set on the app's own: only the
/// user's flip of this switch changes it.
fn open_at_login_row() -> impl IntoElement {
    // `None` until the first read lands.
    let on = signal(None::<bool>);
    let busy = signal(false);
    let awaiting_approval = signal(false);
    let returned = signal(false);
    let read = launch_at_login();
    spawn(async move { on.set(Some(read.await)) });

    let change = move |want: bool| {
        if busy.get_untracked() {
            return;
        }
        busy.set(true);
        returned.set(false);
        on.set(Some(want));
        let result = set_launch_at_login(want);
        let read = launch_at_login();
        spawn(async move {
            let result = result.await;
            let now = read.await;
            busy.set(false);
            returned.set(now != want);
            on.set(Some(now));
            // macOS (and Windows, where the user turned the app off in Startup apps) can hold an
            // enabled item for the user's approval: it then reads off.
            awaiting_approval.set(want && result.is_ok() && !now);
            match result {
                Ok(()) => {}
                Err(LaunchAtLoginError::Unavailable) => ui::toast(Tone::Info, t(Key::OpenAtLoginUnavailable)),
                Err(e) => ui::toast(Tone::Danger, e.to_string()),
            }
        });
    };

    view()
        .child(ui::row(
            0,
            None,
            || t(Key::OpenAtLogin).into(),
            Some(Box::new(|| t(Key::OpenAtLoginHint).into())),
            ui::toggle_switch_with(
                Prop::bind(move || on.get().unwrap_or(false)),
                || t(Key::OpenAtLogin).into(),
                Prop::bind(move || busy.get() || on.get().is_none()),
                change,
                move || returned.get(),
            ),
        ))
        .child(when(
            move || awaiting_approval.get(),
            || ui::banner(BannerVariant::Info, || t(Key::OpenAtLoginApproval).into(), None),
        ))
        .test_id("open-at-login")
}

fn cli_tool_card() -> impl IntoElement {
    let status = signal(cli_install::status());
    let busy = signal(false);

    let do_install = move || {
        if busy.get_untracked() {
            return;
        }
        busy.set(true);
        let was_update = matches!(status.get_untracked(), CliInstallStatus::UpdateAvailable { .. });
        spawn(async move {
            let res = blocking(cli_install::install).await;
            busy.set(false);
            match res {
                Ok(Ok(next)) => {
                    if let CliInstallStatus::Installed { ref target, .. } = next {
                        let target_str = target.display().to_string();
                        let key = if was_update { Key::CliUpdatedToast } else { Key::CliInstalledToast };
                        ui::toast(Tone::Success, tf(key, &[("target", &target_str)]));
                    }
                    status.set(next);
                }
                Ok(Err(e)) => {
                    status.set(cli_install::status());
                    ui::toast(Tone::Danger, e.to_string());
                }
                Err(e) => ui::toast(Tone::Danger, e.to_string()),
            }
        });
    };

    let do_uninstall = move || {
        if busy.get_untracked() {
            return;
        }
        busy.set(true);
        spawn(async move {
            let res = blocking(cli_install::uninstall).await;
            busy.set(false);
            match res {
                Ok(Ok(())) => {
                    status.set(cli_install::status());
                    ui::toast(Tone::Info, t(Key::CliUninstalledToast));
                }
                Ok(Err(e)) => {
                    status.set(cli_install::status());
                    ui::toast(Tone::Danger, e.to_string());
                }
                Err(e) => ui::toast(Tone::Danger, e.to_string()),
            }
        });
    };

    let body = dynamic(move || {
            let st = status.get();
            untracked(move || match st {
                CliInstallStatus::Installed { target, on_path, .. } => {
                    let target_str = target.display().to_string();
                    let hint_dir = cli_install::path_hint_dir(&target);
                    view()
                        .gap(px(ui::tokens::S2))
                        .child(ui::row(
                            0,
                            None,
                            move || tf(Key::CliStatusInstalled, &[("target", &target_str)]).into(),
                            None,
                            ui::btn_with(
                                || SharedString::from(t(Key::CliUninstall)),
                                Variant::Secondary,
                                Size::Sm,
                                None,
                                Prop::bind(move || busy.get()),
                                do_uninstall,
                            )
                            .test_id("cli-uninstall"),
                        ))
                        .child(when(
                            move || !on_path,
                            move || {
                                let dir = hint_dir.clone();
                                ui::banner(
                                    BannerVariant::Info,
                                    move || tf(Key::CliPathHint, &[("dir", &dir)]).into(),
                                    None,
                                )
                            },
                        ))
                        .into_element()
                }
                CliInstallStatus::NotInstalled { source, target } => {
                    let target_str = target.display().to_string();
                    let has_source = source.is_some();
                    ui::row(
                        0,
                        None,
                        move || {
                            if has_source {
                                tf(Key::CliStatusNotInstalled, &[("target", &target_str)]).into()
                            } else {
                                t(Key::CliStatusSourceMissing).into()
                            }
                        },
                        None,
                        ui::btn_with(
                            || SharedString::from(t(Key::CliInstall)),
                            Variant::Secondary,
                            Size::Sm,
                            None,
                            Prop::bind(move || busy.get() || !has_source),
                            do_install,
                        )
                        .test_id("cli-install"),
                    )
                    .into_element()
                }
                CliInstallStatus::UpdateAvailable { target, on_path, .. } => {
                    let target_str = target.display().to_string();
                    let hint_dir = cli_install::path_hint_dir(&target);
                    view()
                        .gap(px(ui::tokens::S2))
                        .child(ui::row(
                            0,
                            None,
                            move || tf(Key::CliStatusUpdateAvailable, &[("target", &target_str)]).into(),
                            None,
                            view()
                                .flex_row()
                                .items_center()
                                .gap(px(ui::tokens::S2))
                                .child(
                                    ui::btn_with(
                                        || SharedString::from(t(Key::CliUpdate)),
                                        Variant::Secondary,
                                        Size::Sm,
                                        None,
                                        Prop::bind(move || busy.get()),
                                        do_install,
                                    )
                                    .test_id("cli-update"),
                                )
                                .child(
                                    ui::btn_with(
                                        || SharedString::from(t(Key::CliUninstall)),
                                        Variant::Secondary,
                                        Size::Sm,
                                        None,
                                        Prop::bind(move || busy.get()),
                                        do_uninstall,
                                    )
                                    .test_id("cli-uninstall"),
                                ),
                        ))
                        .child(when(
                            move || !on_path,
                            move || {
                                let dir = hint_dir.clone();
                                ui::banner(
                                    BannerVariant::Info,
                                    move || tf(Key::CliPathHint, &[("dir", &dir)]).into(),
                                    None,
                                )
                            },
                        ))
                        .into_element()
                }
                CliInstallStatus::Conflict { target } => {
                    let target_str = target.display().to_string();
                    ui::banner(
                        BannerVariant::Warning,
                        move || tf(Key::CliStatusConflict, &[("target", &target_str)]).into(),
                        None,
                    )
                    .into_element()
                }
            })
        });
    ui::form_group(
        Some(ui::txt(|| t(Key::CliTool).into())),
        [view().py(px(ui::tokens::S2)).child(body).into_element()],
        Some(ui::txt(|| t(Key::CliToolHint).into())),
    )
    .test_id("cli-tool-card")
}

pub fn page() -> impl IntoElement {
    let s = store();
    let lang_value = move || match s.prefs().language.as_str() {
        "zh" => 1,
        "en" => 2,
        _ => 0,
    };
    let language = ui::segmented(
        vec![
            SegOption { value: 0, label: Box::new(|| t(Key::FollowSystem).into()) },
            SegOption { value: 1, label: Box::new(|| "中文".into()) },
            SegOption { value: 2, label: Box::new(|| "English".into()) },
        ],
        lang_value,
        || false,
        move |v| {
            s.update_prefs(|p| {
                p.language = match v {
                    1 => "zh",
                    2 => "en",
                    _ => "system",
                }
                .to_string()
            })
        },
    )
    .accessibility_label(Prop::bind(|| Some(SharedString::from(t(Key::Language)))));
    ui::form_page([
        ui::form_group(None, [ui::row(0, None, || t(Key::Language).into(), None, language).into_element()], None).into_element(),
        ui::form_group(
            Some(ui::txt(|| t(Key::GroupConfirmations).into())),
            [ui::row(
                0,
                None,
                || t(Key::ConfirmModeSwitch).into(),
                Some(Box::new(|| t(Key::ConfirmModeSwitchHint).into())),
                ui::toggle_switch(
                    Prop::bind(move || s.prefs().confirm_mode_switch),
                    || t(Key::ConfirmModeSwitch).into(),
                    false,
                    move |on| s.update_prefs(|p| p.confirm_mode_switch = on),
                ),
            ).test_id("confirm-mode-switch").into_element()],
            None,
        ).into_element(),
        ui::form_group(
            Some(ui::txt(|| t(Key::GroupBackground).into())),
            [ui::row(
                0,
                None,
                || t(Key::KeepRunning).into(),
                Some(Box::new(|| t(Key::KeepRunningHint).into())),
                ui::toggle_switch(Prop::bind(move || s.keep_running()), || t(Key::KeepRunning).into(), false, move |on| {
                    s.update_prefs(|p| p.keep_running = Some(on))
                }),
            )
            .test_id("keep-running")
            .into_element(),
            open_at_login_row().into_element()],
            None,
        )
        .into_element(),
        cli_tool_card().into_element(),
        ui::form_group(
            Some(ui::txt(|| t(Key::QuickControls).into())),
            [view().py(px(ui::tokens::S2)).gap(px(ui::tokens::S2)).child(chosen_list()).child(ui::separator()).child(available_settings()).into_element()],
            Some(ui::txt(|| t(Key::QuickControlsHint).into())),
        )
        .into_element(),
    ])
}
