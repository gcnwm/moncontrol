//! Modes & import: every picture mode with its stored profile, switching, importing a
//! Gaming Intelligence export, and backing up / restoring MonControl profiles (preview, choose,
//! save; never written to the monitor without asking).

use super::title;
use crate::i18n::{self, mode_label, t, tf, Key};
use crate::store::{store, Source, Store, StoredProfile};
use crate::ui::{self, BadgeVariant, IconName, Size, Variant};
use moncontrol_protocol::profiles::{
    export_profile_backup, import_gi_export, import_profile_backup, BackupError, ImportError,
    ImportedProfile, ModeProfile,
};
use nsh_base::{dialog, theme};
use nsh_core::file_dialog::{FileFilter, OpenDialog, SaveDialog};
use nsh_core::prelude::*;

fn import_error_text(e: &ImportError) -> String {
    match e {
        ImportError::Json(_) => t(Key::ImportJson).into(),
        ImportError::NotAnArray => t(Key::ImportNotGi).into(),
        ImportError::Empty => t(Key::ImportEmpty).into(),
        ImportError::UnknownModel(_) => t(Key::ImportUnknownModel).into(),
        ImportError::MixedModels => t(Key::ImportMixed).into(),
        ImportError::DuplicateMode(mode) => {
            tf(Key::ImportDuplicateMode, &[("mode", &mode_label(mode, i18n::current()))])
        }
        ImportError::UnknownType(_) | ImportError::ModeMismatch { .. } | ImportError::BadField(_) => {
            t(Key::ImportBadProfile).into()
        }
    }
}

fn looks_like_gi_export(raw_text: &str) -> bool {
    let trimmed = raw_text.trim_start_matches('\u{feff}');
    if import_gi_export(trimmed).is_ok() {
        return true;
    }
    serde_json::from_str::<serde_json::Value>(trimmed)
        .ok()
        .is_some_and(|v| v.is_array() || v.get("ModelIndex").is_some())
}

fn backup_error_text(e: &BackupError, raw_text: &str) -> String {
    let lang = i18n::current();
    match e {
        BackupError::Json(_) => t(Key::ImportJson).into(),
        BackupError::NotABackup => {
            if looks_like_gi_export(raw_text) {
                t(Key::BackupLooksLikeGi).into()
            } else {
                t(Key::BackupNotABackup).into()
            }
        }
        BackupError::UnsupportedVersion(v) => tf(Key::BackupUnsupportedVersion, &[("v", &v.to_string())]),
        BackupError::Empty => t(Key::BackupEmpty).into(),
        BackupError::DuplicateProfile { mode, .. } => {
            tf(Key::BackupDuplicateMode, &[("mode", &mode_label(mode, lang))])
        }
        BackupError::MixedModels => t(Key::BackupMixed).into(),
        BackupError::WrongModel { got, .. } => tf(Key::BackupWrongModel, &[("name", got.info().name)]),
        BackupError::InvalidProfile { index, .. } => {
            tf(Key::BackupBadProfile, &[("n", &(index + 1).to_string())])
        }
    }
}

/// Preview state waiting for the user to choose modes for GI import, backup, or restore.
#[derive(Clone)]
enum Pending {
    ImportGi(Vec<ImportedProfile>),
    Backup(Vec<StoredProfile>),
    Restore(Vec<ModeProfile>),
}

impl PartialEq for Pending {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Pending::ImportGi(a), Pending::ImportGi(b)) => {
                a.len() == b.len() && a.iter().zip(b).all(|(x, y)| x.profile == y.profile)
            }
            (Pending::Backup(a), Pending::Backup(b)) => a == b,
            (Pending::Restore(a), Pending::Restore(b)) => a == b,
            _ => false,
        }
    }
}

impl Pending {
    fn title_key(&self) -> Key {
        match self {
            Pending::ImportGi(_) => Key::ImportPreviewTitle,
            Pending::Backup(_) => Key::BackupPreviewTitle,
            Pending::Restore(_) => Key::RestorePreviewTitle,
        }
    }

    fn confirm_key(&self) -> Key {
        match self {
            Pending::ImportGi(_) => Key::Apply,
            Pending::Backup(_) => Key::BackupConfirm,
            Pending::Restore(_) => Key::RestoreConfirm,
        }
    }

    fn len(&self) -> usize {
        match self {
            Pending::ImportGi(items) => items.len(),
            Pending::Backup(items) => items.len(),
            Pending::Restore(items) => items.len(),
        }
    }
}

#[derive(Copy, Clone)]
enum RowStatus {
    None,
    Source(Key),
    Badge(Key, BadgeVariant),
}

fn summary(p: &ModeProfile) -> String {
    let cmd = |path: &str| p.data["cmds"][path][0].as_i64();
    let lang = i18n::current();
    let brightness = cmd("Image.Brightness").map_or("—".into(), |v| v.to_string());
    let gamma = cmd("Image.Gamma").map_or("—".into(), |v| i18n::option_label("gamma", v as i32, lang));
    let shift = cmd("MSIOLEDCare.PixelShift").map_or("—".into(), |v| i18n::option_label("pixel_shift", v as i32, lang));
    format!(
        "{} {brightness} · {} {gamma} · {} {shift}",
        i18n::setting_label("brightness", lang),
        i18n::setting_label("gamma", lang),
        i18n::setting_label("pixel_shift", lang)
    )
}

/// Parse a GI export; on success open the preview (or report).
fn import_gi_text(text: &str, pending: Signal<Option<Pending>>) {
    match import_gi_export(text) {
        Ok(items) => {
            let s = store();
            if let (Some(first), Some(model)) = (items.first(), s.model()) {
                if first.profile.model != model {
                    ui::toast(ui::Tone::Danger, tf(Key::ImportOtherModel, &[("name", first.profile.model.info().name)]));
                }
            }
            pending.set(Some(Pending::ImportGi(items)));
        }
        Err(e) => ui::toast(ui::Tone::Danger, import_error_text(&e)),
    }
}

/// Parse a MonControl backup; on error show a toast without touching storage or device.
fn restore_backup_text(text: &str, pending: Signal<Option<Pending>>) {
    let s = store();
    match import_profile_backup(text, s.model()) {
        Ok(mut profiles) => {
            profiles.sort_by_key(|p| {
                p.model
                    .picture_modes()
                    .iter()
                    .position(|&m| m == p.mode)
                    .unwrap_or(usize::MAX)
            });
            pending.set(Some(Pending::Restore(profiles)));
        }
        Err(e) => ui::toast(ui::Tone::Danger, backup_error_text(&e, text)),
    }
}

fn pick_gi_file(pending: Signal<Option<Pending>>) {
    spawn(async move {
        let answer = pick_paths(OpenDialog::files().filter(FileFilter::new("Gaming Intelligence", ["txt", "json"]))).await;
        let Ok(Some(paths)) = answer else { return };
        let Some(path) = paths.into_iter().next() else { return };
        match blocking(move || std::fs::read_to_string(path)).await {
            Ok(Ok(text)) => import_gi_text(&text, pending),
            Ok(Err(e)) => ui::toast(ui::Tone::Danger, e.to_string()),
            Err(e) => ui::toast(ui::Tone::Danger, e.to_string()),
        }
    });
}

fn open_backup(pending: Signal<Option<Pending>>) {
    let s = store();
    let Some(model) = s.model() else { return };
    let stored = s.stored_profiles_for_model(model);
    if !stored.is_empty() {
        pending.set(Some(Pending::Backup(stored)));
    }
}

fn pick_backup_file(pending: Signal<Option<Pending>>) {
    spawn(async move {
        let answer = pick_paths(OpenDialog::files().filter(FileFilter::new("MonControl backup", ["json"]))).await;
        let Ok(Some(paths)) = answer else { return };
        let Some(path) = paths.into_iter().next() else { return };
        match blocking(move || std::fs::read_to_string(path)).await {
            Ok(Ok(text)) => restore_backup_text(&text, pending),
            Ok(Err(e)) => ui::toast(ui::Tone::Danger, tf(Key::RestoreReadFailed, &[("error", &e.to_string())])),
            Err(e) => ui::toast(ui::Tone::Danger, tf(Key::RestoreReadFailed, &[("error", &e.to_string())])),
        }
    });
}

fn preview_row(
    index: usize,
    mode: &'static str,
    summary_text: String,
    status: RowStatus,
    chosen: Signal<Vec<bool>>,
) -> AnyElement {
    let wave = motion().entering(ui::motion::wave(index, 30.0));
    let check = ui::checkbox::check(
        Prop::bind(move || chosen.with(|c| c.get(index).copied().unwrap_or(false))),
        move || mode_label(mode, i18n::current()).into(),
        move |on| chosen.update(|c| c[index] = on),
    );
    let row = match status {
        RowStatus::None => view()
            .flex_row()
            .items_center()
            .gap(px(ui::tokens::S3))
            .min_h(px(ui::tokens::ROW))
            .child(check)
            .child(view().flex_1())
            .child(text(summary_text).text_xs().text_color(move || theme().muted_foreground)),
        RowStatus::Source(key) => preview_row_with_status(
            check,
            summary_text,
            text(move || t(key)).text_xs().text_color(move || theme().muted_foreground).into_element(),
        ),
        RowStatus::Badge(key, variant) => preview_row_with_status(
            check,
            summary_text,
            ui::badge(move || t(key).into(), variant).into_element(),
        ),
    };
    row.bind_motion(&wave).into_element()
}

fn preview_row_with_status(
    check: nsh_base::CheckboxElement,
    summary_text: String,
    status_el: AnyElement,
) -> View {
    view()
        .gap(px(2.0))
        .py(px(ui::tokens::S1))
        .min_h(px(ui::tokens::ROW))
        .child(
            view()
                .flex_row()
                .items_center()
                .gap(px(ui::tokens::S3))
                .child(check)
                .child(view().flex_1())
                .child(status_el),
        )
        .child(
            text(summary_text)
                .pl(px(24.0))
                .text_xs()
                .text_color(move || theme().muted_foreground),
        )
}

fn build_rows(state: &Pending, s: Store, chosen: Signal<Vec<bool>>) -> Vec<AnyElement> {
    match state {
        Pending::ImportGi(items) => items
            .iter()
            .enumerate()
            .map(|(i, item)| preview_row(i, item.profile.mode, summary(&item.profile), RowStatus::None, chosen))
            .collect(),
        Pending::Backup(items) => items
            .iter()
            .enumerate()
            .map(|(i, item)| {
                let status = match item.source {
                    Source::Imported => RowStatus::Source(Key::Imported),
                    Source::FromMonitor => RowStatus::Source(Key::FromMonitor),
                };
                preview_row(i, item.profile.mode, summary(&item.profile), status, chosen)
            })
            .collect(),
        Pending::Restore(items) => items
            .iter()
            .enumerate()
            .map(|(i, item)| {
                let status = if s.profile(item.model, item.mode).is_some() {
                    RowStatus::Badge(Key::RestoreReplace, BadgeVariant::Neutral)
                } else {
                    RowStatus::Badge(Key::RestoreAdd, BadgeVariant::Success)
                };
                preview_row(i, item.mode, summary(item), status, chosen)
            })
            .collect(),
    }
}

fn preview(pending: Signal<Option<Pending>>, page_owner: Owner) -> impl IntoElement {
    when(move || pending.with(|p| p.is_some()), move || {
        let state = pending.get_untracked().expect("pending preview");
        let chosen = signal(vec![true; state.len()]);
        let title_key = state.title_key();
        let confirm_key = state.confirm_key();
        let rows = build_rows(&state, store(), chosen);
        let close = move || pending.set(None);
        dialog()
            .on_cancel(close)
            .label(Prop::bind(move || SharedString::from(t(title_key))))
            .child(
                view()
                    .w(px(520.0))
                    .p(px(ui::tokens::S6))
                    .gap(px(ui::tokens::S4))
                    .rounded(move || ui::tokens::radius_lg())
                    .bg(move || theme().popover)
                    .child(text(move || t(title_key)).text_base().font_weight(FontWeight::MEDIUM))
                    .child(scroll().max_h(px(360.0)).child(view().gap(px(ui::tokens::S1)).children(rows)))
                    .child(
                        view()
                            .flex_row()
                            .justify_end()
                            .gap(px(ui::tokens::S2))
                            .child(ui::btn(|| SharedString::from(t(Key::Cancel)), Variant::Ghost, Size::Md, close))
                            .child(ui::btn_with(
                                move || SharedString::from(t(confirm_key)),
                                Variant::Primary,
                                Size::Md,
                                None,
                                Prop::bind(move || chosen.with(|c| !c.iter().any(|&on| on))),
                                move || confirm(pending, chosen, page_owner),
                            )),
                    ),
            )
    })
}

fn ask_apply_now(s: Store, mode: &'static str, page_owner: Owner) {
    page_owner.run(|| {
        spawn(async move {
            let answer = ui::ask(ui::Confirm {
                title: tf(Key::ApplyNowTitle, &[("mode", &mode_label(mode, i18n::current()))]),
                body: String::new(),
                confirm: ("apply", t(Key::Apply).into()),
                destructive: false,
                cancel: ("cancel", t(Key::Cancel).into()),
            })
            .await;
            if answer.as_deref() == Some("apply") {
                s.switch_mode(mode);
            }
        });
    });
}

fn confirm(pending: Signal<Option<Pending>>, chosen: Signal<Vec<bool>>, page_owner: Owner) {
    let s = store();
    let Some(state) = pending.get_untracked() else { return };
    let flags = chosen.get_untracked();
    let current = s.mode();
    let model = s.model();
    pending.set(None);

    match state {
        Pending::ImportGi(items) => {
            let picked: Vec<ImportedProfile> = items.into_iter().zip(flags).filter(|(_, on)| *on).map(|(i, _)| i).collect();
            let includes_current = picked.iter().any(|i| Some(i.profile.model) == model && Some(i.profile.mode) == current);
            let n = s.save_imported(picked);
            ui::toast(ui::Tone::Success, tf(Key::ImportDone, &[("n", &n.to_string())]));
            if let (true, Some(mode)) = (includes_current, current) {
                ask_apply_now(s, mode, page_owner);
            }
        }
        Pending::Backup(items) => {
            let picked: Vec<ModeProfile> = items.into_iter().zip(flags).filter(|(_, on)| *on).map(|(sp, _)| sp.profile).collect();
            page_owner.run(|| {
                spawn(async move {
                    let answer = pick_save_path(
                        SaveDialog::new()
                            .file_name("moncontrol-profiles.json")
                            .filter(FileFilter::new("MonControl backup", ["json"])),
                    )
                    .await;
                    let Ok(Some(path)) = answer else { return };
                    let count = picked.len();
                    match export_profile_backup(&picked) {
                        Ok(json) => match blocking(move || std::fs::write(path, json)).await {
                            Ok(Ok(())) => ui::toast(ui::Tone::Success, tf(Key::BackupDone, &[("n", &count.to_string())])),
                            Ok(Err(e)) => ui::toast(ui::Tone::Danger, tf(Key::BackupWriteFailed, &[("error", &e.to_string())])),
                            Err(e) => ui::toast(ui::Tone::Danger, tf(Key::BackupWriteFailed, &[("error", &e.to_string())])),
                        },
                        Err(e) => ui::toast(ui::Tone::Danger, backup_error_text(&e, "")),
                    }
                });
            });
        }
        Pending::Restore(items) => {
            let picked: Vec<ModeProfile> = items.into_iter().zip(flags).filter(|(_, on)| *on).map(|(p, _)| p).collect();
            let includes_current = picked.iter().any(|p| Some(p.model) == model && Some(p.mode) == current);
            let n = s.restore_profiles(picked);
            ui::toast(ui::Tone::Success, tf(Key::RestoreDone, &[("n", &n.to_string())]));
            if let (true, Some(mode)) = (includes_current, current) {
                ask_apply_now(s, mode, page_owner);
            }
        }
    }
}

pub fn page() -> impl IntoElement {
    let s = store();
    let page_owner = Owner::current();
    let pending = signal(None::<Pending>);
    view()
        .gap(px(ui::tokens::S4))
        .child(
            view()
                .flex_row()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(px(ui::tokens::S2))
                .child(title(Key::ModesImport))
                .child(
                    view()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap(px(ui::tokens::S2))
                        .child(ui::btn_with(
                            || SharedString::from(t(Key::ImportGi)),
                            Variant::Secondary,
                            Size::Sm,
                            Some(IconName::Import),
                            false,
                            move || pick_gi_file(pending),
                        ))
                        .child(ui::btn_with(
                            || SharedString::from(t(Key::BackupProfiles)),
                            Variant::Secondary,
                            Size::Sm,
                            None,
                            Prop::bind(move || s.model().is_none_or(|m| s.stored_profiles_for_model(m).is_empty())),
                            move || open_backup(pending),
                        ))
                        .child(ui::btn(
                            || SharedString::from(t(Key::RestoreProfiles)),
                            Variant::Secondary,
                            Size::Sm,
                            move || pick_backup_file(pending),
                        )),
                ),
        )
        .child(ui::surface().p(px(ui::tokens::S2)).child(dynamic(move || {
            let model = s.model();
            untracked(|| {
                let Some(model) = model else {
                    return ui::empty(IconName::Monitor, || t(Key::NotFound).into(), None, None).into_element();
                };
                view()
                    .children(model.picture_modes().iter().map(move |&m| {
                        let source = move || s.profile(model, m).map(|p| p.source);
                        view()
                            .flex_row()
                            .items_center()
                            .gap(px(ui::tokens::S3))
                            .min_h(px(ui::tokens::ROW + 4.0))
                            .px(px(ui::tokens::S2))
                            .test_id(m)
                            .child(text(move || mode_label(m, i18n::current())).text_sm().w(px(140.0)))
                            .child(when(move || s.mode() == Some(m), || ui::badge(|| t(Key::CurrentMode).into(), BadgeVariant::Success)))
                            .child(view().flex_1())
                            .child(
                                text(move || match source() {
                                    Some(Source::Imported) => t(Key::Imported),
                                    Some(Source::FromMonitor) => t(Key::FromMonitor),
                                    None => t(Key::NoProfile),
                                })
                                .text_xs()
                                .text_color(move || theme().muted_foreground),
                            )
                            .child(ui::btn(
                                || SharedString::from(t(Key::Switch)),
                                Variant::Outline,
                                Size::Sm,
                                move || s.switch_mode(m),
                            ).disabled(Prop::bind(move || s.mode() == Some(m) || s.mode_block(m).is_some() || s.write_block().is_some())))
                    }))
                    .into_element()
            })
        })))
        .child(preview(pending, page_owner))
}
