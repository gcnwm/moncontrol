//! Modes (the OSD's "Modes" menu): the picture modes as tabs (switching to one applies its saved
//! copy through the confirmed switch), the current mode's picture settings as that mode shows
//! them, and in the title bar the profiles' commands: back up, import a Gaming Intelligence
//! export, restore a MonControl backup (preview, choose, save; never written to the monitor
//! without asking).

use super::category::{card_ids, group_view, status_banners, Hide};
use crate::i18n::{self, mode_label, t, tf, Key};
use crate::osd::{self, Category};
use crate::store::{store, ApplyOffer, ModeSync, SavedCopies, Source, Store, StoredProfile};
use crate::ui::{self, BadgeVariant, IconName, Size, Variant};
use moncontrol_protocol::profiles::{
    export_profile_backup, import_gi_export, import_profile_backup, BackupError, ImportError,
    ImportedProfile, ModeProfile,
};
use moncontrol_protocol::model::ModelId;
use nsh_base::theme;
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
            if let (Some(first), Some(model)) = (items.first(), s.model())
                && first.profile.model != model
            {
                ui::toast(ui::Tone::Danger, tf(Key::ImportOtherModel, &[("name", first.profile.model.info().name)]));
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
            .child(text(summary_text).text_size(ui::tokens::caption_size()).text_color(move || theme().muted_foreground)),
        RowStatus::Source(key) => preview_row_with_status(
            check,
            summary_text,
            text(move || t(key)).text_size(ui::tokens::caption_size()).text_color(move || theme().muted_foreground).into_element(),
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
        .gap(px(ui::tokens::S0))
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
                .pl(px(ui::tokens::S6))
                .text_size(ui::tokens::caption_size())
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

fn preview(pending: Signal<Option<(u64, Pending)>>, page_owner: Owner, opener: Stored<Option<ElementRef>>) -> impl IntoElement {
    dynamic(move || {
        let (epoch, state) = pending.get()?;
        Some(untracked(|| {
            let chosen = signal(vec![true; state.len()]);
            let confirmed = stored(false);
            let title_key = state.title_key();
            let confirm_key = state.confirm_key();
            let rows = build_rows(&state, store(), chosen);
            let close = move || {
                pending.set(None);
                opener.with(|o| if let Some(r) = o { r.focus() });
            };
            let confirm_state = state.clone();
            ui::dialog::form_dialog(
                format!("preview-{epoch}"),
                move || t(title_key).into(),
                ui::tokens::DIALOG_W,
                scroll().max_h(px(ui::tokens::DIALOG_LIST_MAX_H)).flex_shrink(1.0).child(view().gap(px(ui::tokens::S1)).children(rows)),
                view()
                    .flex_row()
                    .gap(px(ui::tokens::S2))
                    .child(ui::btn(|| SharedString::from(t(Key::Cancel)), Variant::Secondary, Size::Md, close))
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
                close,
            )
        }))
    })
}

/// What an import or restore did: the count it saved, the mode on screen it skipped (MonControl
/// can't switch to it), and the offer for the mode on screen ("Apply now?").
fn report_saved(s: Store, out: SavedCopies, done: Key, page_owner: Owner) {
    if out.saved > 0 {
        ui::toast(ui::Tone::Success, tf(done, &[("n", &out.saved.to_string())]));
    }
    if let Some(mode) = out.skipped {
        ui::toast(ui::Tone::Info, tf(Key::CopySkippedInHdr, &[("mode", &mode_label(mode, i18n::current()))]));
    }
    if let Some(offer) = out.current {
        ask_apply_now(s, offer, page_owner);
    }
}

/// Offer the imported / restored copy of the mode on screen, which the store did not save
/// (`SavedCopies::current`): applied, it reaches the monitor through the confirmed switch;
/// declined, it is dropped.
fn ask_apply_now(s: Store, offer: ApplyOffer, page_owner: Owner) {
    page_owner.run(|| {
        spawn(async move {
            let answer = ui::ask(ui::Confirm {
                title: tf(Key::ApplyNowTitle, &[("mode", &mode_label(offer.mode(), i18n::current()))]),
                body: t(Key::ApplyNowBody).into(),
                confirm: ("apply", t(Key::Apply).into()),
                destructive: false,
                cancel: ("cancel", t(Key::Cancel).into()),
            })
            .await;
            if answer.as_deref() == Some("apply") {
                s.apply_offer(offer);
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

pub(super) fn write_atomic(path: &std::path::Path, contents: &[u8]) -> std::io::Result<()> {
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
    pending.set(None);

    match state {
        Pending::ImportGi(items) => {
            let picked: Vec<ImportedProfile> = items.into_iter().zip(flags).filter(|(_, on)| *on).map(|(i, _)| i).collect();
            if let Ok(out) = s.save_imported(picked) {
                report_saved(s, out, Key::ImportDone, page_owner);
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
            if let Ok(out) = s.restore_profiles(picked) {
                report_saved(s, out, Key::RestoreDone, page_owner);
            }
        }
    }
}

/// A profile command chosen in the application menu, for the Modes page to start.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum ProfileCommand {
    ImportGi,
    BackUp,
    Restore,
}

#[derive(Copy, Clone, Default, PartialEq)]
struct Requested(Option<ProfileCommand>);

/// Leaves `command` for the page's title bar, which takes it once it is mounted.
pub fn request(command: ProfileCommand) {
    global::<Requested>().set(Requested(Some(command)));
}

/// The title-bar commands of the Modes page: Back up profiles… and a "⋯" menu with Import Gaming
/// Intelligence profiles… and Restore profiles…, and the previews they open (in-window dialogs,
/// over the page). The Backup button gets the focus back when its preview closes; the menu gives
/// it back to its own trigger as it closes.
pub fn title_actions() -> AnyElement {
    let s = store();
    let page_owner = Owner::current();
    let pending = signal(None::<(u64, Pending)>);
    let request_id = stored(0_u64);
    let backup_ref = element_ref();
    let opener = stored(None::<ElementRef>);
    let requested = global::<Requested>();
    effect(move || {
        let Some(command) = requested.get().0 else { return };
        requested.set(Requested(None));
        // A preview already open keeps its place.
        if pending.with_untracked(Option::is_some) {
            return;
        }
        opener.replace(None);
        // The page's, not the effect's: the effect runs again as the request is taken.
        page_owner.run(|| {
            untracked(|| match command {
                ProfileCommand::ImportGi => pick_gi_file(pending, request_id),
                ProfileCommand::BackUp => open_backup(pending, request_id),
                ProfileCommand::Restore => pick_backup_file(pending, request_id),
            })
        });
    });
    view()
        .flex_row()
        .items_center()
        .gap(px(ui::tokens::S2))
        .child(
            ui::btn_with(
                || SharedString::from(t(Key::BackupProfiles)),
                Variant::Secondary,
                Size::Sm,
                None,
                Prop::bind(move || !s.has_stored_profiles()),
                move || {
                    opener.replace(Some(backup_ref));
                    open_backup(pending, request_id)
                },
            )
            .element_ref(&backup_ref),
        )
        .child(ui::more_menu(
            || t(Key::MoreProfileActions).into(),
            vec![
                ui::MenuEntry::Action {
                    label: ui::txt(|| t(Key::ImportGi).into()),
                    destructive: false,
                    on_select: Box::new(move || {
                        opener.replace(None);
                        pick_gi_file(pending, request_id)
                    }),
                },
                ui::MenuEntry::Action {
                    label: ui::txt(|| t(Key::RestoreProfiles).into()),
                    destructive: false,
                    on_select: Box::new(move || {
                        opener.replace(None);
                        pick_backup_file(pending, request_id)
                    }),
                },
            ],
        ))
        .child(preview(pending, page_owner, opener))
        .into_element()
}

/// The page: the picture modes as tabs (the selection is the monitor's mode; pressing another
/// switches to it through the confirmed switch), then the current mode's settings, leaving out
/// what that mode (or AI Light Sensor) leaves out of the OSD's menu, with six-axis color in a
/// disclosure that starts collapsed.
pub fn page() -> impl IntoElement {
    let s = store();
    let model = computed(move || s.model());
    view()
        .gap(px(ui::tokens::S6))
        .child(status_banners(Category::Modes))
        .child(dynamic(move || {
            let model = model.get();
            untracked(|| {
                let Some(model) = model else {
                    return ui::empty(IconName::Monitor, || t(Key::NotFound).into(), None, None).key("none").into_element();
                };
                // What the current mode leaves out (hidden, not greyed: this page only).
                let hide: Hide = std::rc::Rc::new(move |id: &str| {
                    if !osd::menus_known(model) {
                        return false;
                    }
                    let sensor = s.value("ai_light_sensor") == Some(1);
                    s.mode().is_some_and(|m| osd::hidden_in_mode(m, sensor)(id))
                });
                ui::form_page(
                    std::iter::once(mode_strip(model)).chain(osd::groups(Category::Modes).filter_map(move |g| {
                        if g.title == Some(Key::SixAxis) { six_axis(model, g, hide.clone()) } else { group_view(model, g, Some(hide.clone())) }
                    })),
                )
                .key("modes")
                .into_element()
            })
        }))
}

/// The 11 picture modes. A mode MonControl can't switch to now is disabled with the reason as
/// its hint; a mode with no saved copy carries a dot; the others' hint is their sync state.
fn mode_strip(model: ModelId) -> AnyElement {
    let s = store();
    let items = model
        .picture_modes()
        .iter()
        .map(|&m| {
            let current = move || s.mode() == Some(m);
            let block = move || if current() { None } else { s.mode_block(m).or_else(|| s.write_block()) };
            ui::TabItem::new(m, m, move || mode_label(m, i18n::current()).into())
                .disabled(move || block().is_some())
                .dot(move || s.mode_sync(m) == ModeSync::NotSaved)
                .hint(move || Some(block().unwrap_or_else(|| t(s.mode_sync(m).label()).to_string()).into()))
        })
        .collect();
    view()
        .gap(px(ui::tokens::S1))
        .child(
            view()
                .flex_row()
                .items_center()
                .gap(px(ui::tokens::S2))
                .child(
                    view().flex_1().min_w(px(0.0)).child(ui::tab_strip(
                        items,
                        move || s.mode(),
                        || t(Key::GroupModeList).into(),
                        move |m| {
                            if s.mode() != Some(m) {
                                s.switch_mode(m)
                            }
                        },
                    )),
                )
                .child(ui::spinner_slot(move || s.writing() == Some("mode") || s.reconnecting_mode(), crate::controls::communicating)),
        )
        .child(ui::group_footer(|| t(Key::FooterProfiles).into()))
        .test_id("mode-strip")
        .into_element()
}

/// Six-axis color in a disclosure the user opens (collapsed at first), absent while the mode
/// leaves all of it out.
fn six_axis(model: ModelId, g: &'static osd::Group, hide: Hide) -> Option<AnyElement> {
    let ids = card_ids(model, g);
    if ids.is_empty() {
        return None;
    }
    let shown = {
        let ids = ids.clone();
        let hide = hide.clone();
        move || !ids.iter().all(|id| hide(id))
    };
    Some(
        when(shown, move || {
            let ids = ids.clone();
            view().test_id("six-axis").child(crate::controls::disclosure(
                "six_axis",
                || t(Key::SixAxis).into(),
                false,
                ui::form_card(ids.into_iter().filter_map(crate::controls::page_row)),
            ))
        })
        .into_element(),
    )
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
