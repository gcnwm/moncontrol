//! Preferences: language, whether the app keeps running after its window closes and opens at
//! login, updates (macOS and Windows), confirmations, what the tray panel shows (and how it is
//! laid out), the optional command-line tool, and the diagnostic report.

use crate::cli_install::{self, CliInstallStatus};
use crate::i18n::{self, setting_label, t, tf, Key};
use crate::osd::{self, Category};
use crate::prefs::{UpdateChannel, UpdateFrequency};
use crate::quick::{self, QuickItem, Structure};
use crate::store::store;
use crate::updates;
use crate::ui::{self, ArrangeActions, ArrangeItem, ArrangeKind, ArrangeLabels, ArrangeSection, ArrangeSource, BannerVariant, SegOption, Size, Tone, Variant};
use moncontrol_protocol::catalog::Risk;
use moncontrol_protocol::model::ModelId;
use nsh_core::desktop::LaunchAtLoginError;
use nsh_core::element::desktop::{launch_at_login, set_launch_at_login};
use nsh_core::prelude::*;
use std::rc::Rc;

/// Whether the connected model has setting `id` (no model: nothing is shown).
fn has_in(model: Option<ModelId>) -> impl Fn(&str) -> bool + Copy {
    move |id| model.is_some_and(|m| m.catalog().iter().any(|x| x.id == id))
}

/// The tray's entries as the arranger's left pane shows them (`quick` decides which are shown).
fn chosen_items() -> Vec<ArrangeItem> {
    let s = store();
    let list = s.prefs().quick_controls;
    let Some(model) = s.model() else { return Vec::new() };
    let fixed = |key: &str, kind, text: Key| ArrangeItem { key: key.to_string(), kind, label: Rc::new(move || t(text).into()) };
    list.iter()
        .filter_map(|token| match quick::parse(token) {
            QuickItem::Setting(id) => {
                let id: &'static str = model.catalog().iter().find(|x| x.id == id)?.id;
                Some(ArrangeItem { key: id.to_string(), kind: ArrangeKind::Row(Some(quick::icon_for(id))), label: Rc::new(move || setting_label(id, i18n::current()).into()) })
            }
            QuickItem::Group(token) => {
                let key = token.to_string();
                let label = {
                    let key = key.clone();
                    Rc::new(move || {
                        let list = s.prefs().quick_controls;
                        let title = list.iter().position(|t| *t == key).and_then(|at| quick::group_title(&list, at, has_in(s.model())));
                        t(title.map_or(Key::QuickGroup, |c| c.label())).into()
                    })
                };
                Some(ArrangeItem { key, kind: ArrangeKind::Header, label })
            }
            QuickItem::Separator(token) => Some(fixed(token, ArrangeKind::Separator, Key::QuickSeparator)),
            QuickItem::Spacer(token) => Some(fixed(token, ArrangeKind::Spacer, Key::QuickSpacer)),
            QuickItem::Unknown => None,
        })
        .collect()
}

/// Sources of the structural entries (each can be added again and again), by the key `insert`
/// turns into a new token.
const LAYOUT: [(&str, Structure, ArrangeKind, Key); 3] = [
    ("@group", Structure::Group, ArrangeKind::Header, Key::QuickGroup),
    ("@separator", Structure::Separator, ArrangeKind::Separator, Key::QuickSeparator),
    ("@spacer", Structure::Spacer, ArrangeKind::Spacer, Key::QuickSpacer),
];

/// The arranger's right pane: the layout entries, then the settings not in the tray by OSD page,
/// in OSD order (read-only and elsewhere-edited settings are left out).
fn available_sections() -> Vec<ArrangeSection> {
    let s = store();
    let Some(model) = s.model() else { return Vec::new() };
    let chosen = s.prefs().quick_controls;
    let layout = ArrangeSection {
        key: "layout".into(),
        title: Rc::new(|| t(Key::QuickLayout).into()),
        items: LAYOUT.iter().map(|&(key, _, kind, text)| ArrangeSource { key: key.into(), kind, label: Rc::new(move || t(text).into()) }).collect(),
    };
    let pages = Category::ALL.into_iter().map(move |c| ArrangeSection {
        key: format!("{c:?}"),
        title: Rc::new(move || t(c.label()).into()),
        items: osd::groups(c)
            .flat_map(|g| g.ids.iter().copied())
            .filter(|id| !osd::drawn_elsewhere(id) && !chosen.iter().any(|v| v == id))
            .filter(|id| model.catalog().iter().any(|x| x.id == *id && x.risk != Risk::Blocked))
            .map(|id| ArrangeSource { key: id.to_string(), kind: ArrangeKind::Row(Some(quick::icon_for(id))), label: Rc::new(move || setting_label(id, i18n::current()).into()) })
            .collect(),
    });
    std::iter::once(layout).chain(pages).collect()
}

/// Which settings the tray panel shows, and how: the two-pane arranger over `prefs.quick_controls`.
fn quick_controls_section() -> impl IntoElement {
    let s = store();
    let insert = move |source: &str, index: usize| {
        let has = has_in(s.model());
        s.update_prefs(|p| {
            let token = match LAYOUT.iter().find(|(key, ..)| *key == source) {
                Some(&(_, kind, ..)) => quick::new_token(kind, &p.quick_controls),
                None if p.quick_controls.iter().any(|t| t == source) => return,
                None => source.to_string(),
            };
            quick::insert(&mut p.quick_controls, token, index, has);
        })
    };
    let move_to = move |from: usize, to: usize| {
        let has = has_in(s.model());
        s.update_prefs(|p| quick::move_to(&mut p.quick_controls, from, to, has));
    };
    let remove = move |index: usize| {
        let has = has_in(s.model());
        s.update_prefs(|p| {
            if let Some(group) = quick::remove(&mut p.quick_controls, index, has) {
                p.collapsed_groups.retain(|g| *g != group);
                p.expanded_groups.retain(|g| *g != group);
            }
        });
    };
    let named = |key: Key| -> Box<dyn Fn(&str) -> SharedString> { Box::new(move |name| tf(key, &[("name", name)]).into()) };
    view()
        .gap(px(ui::tokens::S2))
        .child(ui::group_title(|| t(Key::QuickControls).into()))
        .child(
            view()
                .gap(px(ui::tokens::S1))
                .child(ui::arranger(
                    "quick",
                    chosen_items,
                    available_sections,
                    ArrangeLabels {
                        chosen_title: ui::txt(|| t(Key::QuickChosen).into()),
                        available_title: ui::txt(|| t(Key::QuickAvailable).into()),
                        empty: ui::txt(|| t(Key::QuickEmpty).into()),
                        add: named(Key::AddItem),
                        remove: named(Key::RemoveItem),
                        move_handle: named(Key::MoveItem),
                        move_hint: ui::txt(|| t(Key::MoveHint).into()),
                        moved_to: Box::new(|n, total| tf(Key::MovedTo, &[("n", &n.to_string()), ("total", &total.to_string())]).into()),
                    },
                    ArrangeActions { insert: Box::new(insert), move_to: Box::new(move_to), remove: Box::new(remove) },
                ))
                .child(ui::group_footer(|| t(Key::QuickControlsHint).into())),
        )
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

/// Updates (macOS and Windows): the running version and the last check, Check Now, how often the
/// app checks on its own, and the channel it follows. Neither choice starts a check.
fn updates_section() -> impl IntoElement {
    let s = store();
    let version = nsh_core::element::app_info().and_then(|info| info.version).unwrap_or_else(|| env!("CARGO_PKG_VERSION").to_string());
    let frequency = ui::segmented(
        vec![
            SegOption { value: 0, label: Box::new(|| t(Key::FreqOff).into()) },
            SegOption { value: 1, label: Box::new(|| t(Key::FreqDaily).into()) },
            SegOption { value: 2, label: Box::new(|| t(Key::FreqWeekly).into()) },
        ],
        move || match s.prefs().update_frequency {
            UpdateFrequency::Off => 0,
            UpdateFrequency::Daily => 1,
            UpdateFrequency::Weekly => 2,
        },
        || false,
        move |v| {
            s.update_prefs(|p| {
                p.update_frequency = match v {
                    0 => UpdateFrequency::Off,
                    2 => UpdateFrequency::Weekly,
                    _ => UpdateFrequency::Daily,
                }
            })
        },
    )
    .accessibility_label(Prop::bind(|| Some(SharedString::from(t(Key::AutoCheck)))))
    .test_id("update-frequency");
    let channel = ui::segmented(
        vec![
            SegOption { value: 0, label: Box::new(|| t(Key::ChannelStable).into()) },
            SegOption { value: 1, label: Box::new(|| t(Key::ChannelDev).into()) },
        ],
        move || i32::from(updates::effective_channel(s.prefs().update_channel, updates::CHANNEL).is_some()),
        || false,
        move |v| s.update_prefs(|p| p.update_channel = Some(if v == 1 { UpdateChannel::Dev } else { UpdateChannel::Stable })),
    )
    .accessibility_label(Prop::bind(|| Some(SharedString::from(t(Key::UpdateChannel)))))
    .test_id("update-channel");
    ui::form_group(
        Some(ui::txt(|| t(Key::GroupUpdates).into())),
        [
            ui::row(
                0,
                None,
                move || tf(Key::CurrentVersion, &[("v", &version)]).into(),
                Some(Box::new(move || updates::last_checked_text(s.prefs().update_last_checked_ms, s.now_ms(), i18n::current()).into())),
                ui::btn_with(|| SharedString::from(t(Key::CheckNow)), Variant::Secondary, Size::Sm, None, false, updates::check_now).test_id("update-check-now"),
            )
            .test_id("update-version")
            .into_element(),
            ui::row(0, None, || t(Key::AutoCheck).into(), None, frequency).into_element(),
            ui::row(0, None, || t(Key::UpdateChannel).into(), Some(Box::new(|| t(Key::ChannelHint).into())), channel).into_element(),
        ],
        None,
    )
    .test_id("updates")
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

/// Development builds, with a read-only short-command model connected: the switch that lets its
/// owner try the first writes. Turning it on is confirmed; it stays off until then.
fn experimental_section() -> impl IntoElement {
    let s = store();
    let model = move || s.info().map_or("", |i| i.name);
    let change = move |on: bool| {
        if !on {
            s.set_experimental(false);
            return;
        }
        let Some(asked) = untracked(|| s.model()) else { return };
        let body = tf(Key::ExperimentalConfirmBody, &[("model", untracked(model))]);
        spawn(async move {
            let answer = ui::ask(ui::Confirm {
                title: t(Key::ExperimentalConfirmTitle).into(),
                body,
                confirm: ("on", t(Key::ExperimentalConfirm).into()),
                destructive: false,
                cancel: ("cancel", t(Key::Cancel).into()),
            })
            .await;
            // The warning was about the model it named.
            if answer.as_deref() == Some("on") && untracked(|| s.model()) == Some(asked) {
                s.set_experimental(true);
            }
        });
    };
    ui::form_group(
        Some(ui::txt(|| t(Key::Experimental).into())),
        [ui::row(
            0,
            None,
            || t(Key::ExperimentalWrites).into(),
            Some(Box::new(move || tf(Key::ExperimentalWritesHint, &[("model", model())]).into())),
            ui::toggle_switch(Prop::bind(move || s.experimental_on()), || t(Key::ExperimentalWrites).into(), false, change),
        )
        .test_id("experimental-writes")
        .into_element()],
        None,
    )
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
            Some(ui::txt(|| t(Key::GroupStartup).into())),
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
        when(updates::supported, updates_section).into_element(),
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
        quick_controls_section().into_element(),
        cli_tool_card().into_element(),
        when(move || s.experimental_offered(), experimental_section).into_element(),
        super::diagnostics::section().into_element(),
    ])
}
