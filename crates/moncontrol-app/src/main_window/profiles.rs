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

fn next_epoch(request_id: Stored<u64>) -> u64 {
    request_id.with(|id| {
        *id += 1;
        *id
    })
}

fn is_stale(
    epoch: u64,
    request_id: Stored<u64>,
    pending: Signal<Option<(u64, Pending)>>,
) -> bool {
    request_id.with(|id| *id) != epoch || pending.with_untracked(|p| p.is_some())
}

/// Parse a GI export; on success open the preview (or report).
fn import_gi_text(text: &str, epoch: u64, pending: Signal<Option<(u64, Pending)>>) {
    match import_gi_export(text) {
        Ok(items) => {
            let s = store();
            if let (Some(first), Some(model)) = (items.first(), s.model()) {
                if first.profile.model != model {
                    ui::toast(ui::Tone::Danger, tf(Key::ImportOtherModel, &[("name", first.profile.model.info().name)]));
                }
            }
            pending.set(Some((epoch, Pending::ImportGi(items))));
        }
        Err(e) => ui::toast(ui::Tone::Danger, import_error_text(&e)),
    }
}

/// Parse a MonControl backup; on error show a toast without touching storage or device.
fn restore_backup_text(text: &str, epoch: u64, pending: Signal<Option<(u64, Pending)>>) {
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
            pending.set(Some((epoch, Pending::Restore(profiles))));
        }
        Err(e) => ui::toast(ui::Tone::Danger, backup_error_text(&e, text)),
    }
}

fn pick_and_read(
    dialog: OpenDialog,
    pending: Signal<Option<(u64, Pending)>>,
    request_id: Stored<u64>,
    read_error_toast: impl Fn(&str) -> String + 'static,
    on_text: impl FnOnce(&str, u64, Signal<Option<(u64, Pending)>>) + 'static,
) {
    let epoch = next_epoch(request_id);
    spawn(async move {
        let answer = pick_paths(dialog).await;
        if is_stale(epoch, request_id, pending) {
            return;
        }
        let path = match answer {
            Ok(Some(paths)) => match paths.into_iter().next() {
                Some(path) => path,
                None => return,
            },
            Ok(None) => return,
            Err(e) => {
                ui::toast(ui::Tone::Danger, tf(Key::RestoreReadFailed, &[("error", &e)]));
                return;
            }
        };
        let read = blocking(move || std::fs::read_to_string(path)).await;
        if is_stale(epoch, request_id, pending) {
            return;
        }
        match read {
            Ok(Ok(text)) => on_text(&text, epoch, pending),
            Ok(Err(e)) => ui::toast(ui::Tone::Danger, read_error_toast(&e.to_string())),
            Err(e) => ui::toast(ui::Tone::Danger, read_error_toast(&e.to_string())),
        }
    });
}

fn pick_gi_file(pending: Signal<Option<(u64, Pending)>>, request_id: Stored<u64>) {
    pick_and_read(
        OpenDialog::files().filter(FileFilter::new("Gaming Intelligence", ["txt", "json"])),
        pending,
        request_id,
        |e| e.to_string(),
        import_gi_text,
    );
}

fn open_backup(pending: Signal<Option<(u64, Pending)>>, request_id: Stored<u64>) {
    let epoch = next_epoch(request_id);
    if pending.with_untracked(|p| p.is_some()) {
        return;
    }
    let s = store();
    let Some(model) = s.model() else { return };
    let stored = s.stored_profiles_for_model(model);
    if !stored.is_empty() {
        pending.set(Some((epoch, Pending::Backup(stored))));
    }
}

fn pick_backup_file(pending: Signal<Option<(u64, Pending)>>, request_id: Stored<u64>) {
    pick_and_read(
        OpenDialog::files().filter(FileFilter::new("MonControl backup", ["json"])),
        pending,
        request_id,
        |e| tf(Key::RestoreReadFailed, &[("error", e)]),
        restore_backup_text,
    );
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

fn preview(pending: Signal<Option<(u64, Pending)>>, page_owner: Owner) -> impl IntoElement {
    dynamic(move || {
        let Some((epoch, state)) = pending.get() else {
            return None;
        };
        Some(untracked(|| {
            let chosen = signal(vec![true; state.len()]);
            let confirmed = stored(false);
            let title_key = state.title_key();
            let confirm_key = state.confirm_key();
            let rows = build_rows(&state, store(), chosen);
            let close = move || pending.set(None);
            let confirm_state = state.clone();
            dialog()
                .key(format!("preview-{epoch}"))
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
                                    move || {
                                        if confirmed.replace(true) {
                                            return;
                                        }
                                        confirm(pending, confirm_state.clone(), chosen, page_owner);
                                    },
                                )),
                        ),
                )
        }))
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

fn write_to_temp(
    mut file: std::fs::File,
    tmp: &std::path::Path,
    path: &std::path::Path,
    contents: &[u8],
) -> std::io::Result<()> {
    use std::io::Write;
    file.write_all(contents)?;
    file.sync_all()?;
    drop(file);
    std::fs::rename(tmp, path)
}

fn write_atomic(path: &std::path::Path, contents: &[u8]) -> std::io::Result<()> {
    use std::sync::atomic::{AtomicU64, Ordering};

    static SEQ: AtomicU64 = AtomicU64::new(0);
    let dir = match path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent,
        _ => std::path::Path::new("."),
    };
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("moncontrol-backup");
    let pid = std::process::id();

    let mut created = None;
    for _ in 0..16 {
        let seq = SEQ.fetch_add(1, Ordering::Relaxed);
        let tmp = dir.join(format!(".{name}.{pid}.{seq}.tmp"));
        match std::fs::OpenOptions::new().write(true).create_new(true).open(&tmp) {
            Ok(file) => {
                created = Some((file, tmp));
                break;
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    let (file, tmp) = created.ok_or_else(|| {
        std::io::Error::new(std::io::ErrorKind::AlreadyExists, "could not allocate temporary file")
    })?;

    let result = write_to_temp(file, &tmp, path, contents);
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

fn confirm(
    pending: Signal<Option<(u64, Pending)>>,
    state: Pending,
    chosen: Signal<Vec<bool>>,
    page_owner: Owner,
) {
    let s = store();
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
                    let path = match answer {
                        Ok(Some(path)) => path,
                        Ok(None) => return,
                        Err(e) => {
                            ui::toast(ui::Tone::Danger, tf(Key::BackupWriteFailed, &[("error", &e)]));
                            return;
                        }
                    };
                    let count = picked.len();
                    match export_profile_backup(&picked) {
                        Ok(json) => match blocking(move || write_atomic(&path, json.as_bytes())).await {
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
            if let Ok(n) = s.restore_profiles(picked) {
                ui::toast(ui::Tone::Success, tf(Key::RestoreDone, &[("n", &n.to_string())]));
                if let (true, Some(mode)) = (includes_current, current) {
                    ask_apply_now(s, mode, page_owner);
                }
            }
        }
    }
}

pub fn page() -> impl IntoElement {
    let s = store();
    let page_owner = Owner::current();
    let pending = signal(None::<(u64, Pending)>);
    let request_id = stored(0_u64);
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
                            move || pick_gi_file(pending, request_id),
                        ))
                        .child(ui::btn_with(
                            || SharedString::from(t(Key::BackupProfiles)),
                            Variant::Secondary,
                            Size::Sm,
                            None,
                            Prop::bind(move || s.model().is_none_or(|m| s.stored_profiles_for_model(m).is_empty())),
                            move || open_backup(pending, request_id),
                        ))
                        .child(ui::btn(
                            || SharedString::from(t(Key::RestoreProfiles)),
                            Variant::Secondary,
                            Size::Sm,
                            move || pick_backup_file(pending, request_id),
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(tag: &str) -> Self {
            static SEQ: AtomicU64 = AtomicU64::new(0);
            let id = SEQ.fetch_add(1, Ordering::Relaxed);
            let dir = std::env::temp_dir().join(format!("moncontrol-{tag}-{}-{id}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn write_atomic_overwrites_cleanly_without_leaving_temp_files() {
        let dir = TempDir::new("atomic-write");
        let target = dir.0.join("backup.json");
        std::fs::write(&target, b"original-backup").unwrap();

        write_atomic(&target, b"updated-backup").unwrap();
        assert_eq!(std::fs::read(&target).unwrap(), b"updated-backup");

        let entries: Vec<_> = std::fs::read_dir(&dir.0)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        assert_eq!(entries, vec!["backup.json"]);

        // Failing rename (target is a directory) cleans up its temp file too.
        let subdir = dir.0.join("existing-dir");
        std::fs::create_dir(&subdir).unwrap();
        assert!(write_atomic(&subdir, b"wont-replace-dir").is_err());

        let mut remaining: Vec<_> = std::fs::read_dir(&dir.0)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        remaining.sort();
        assert_eq!(remaining, vec!["backup.json", "existing-dir"]);
    }
}
