//! The saved copies and the live SDR read they are compared with.
//! A failed save keeps both the previous copies and any legacy source intact.

use super::{Profiles, Source, Store, StoredProfile};
use crate::device::{DeviceRead, DeviceTarget, backend};
use crate::i18n::{Key, t, tf};
use crate::profile_store::{
    LEGACY_PROFILES_KEY, LoadOutcome, NshStorageProfileStore, ProfileStore, ProfileStoreError, resolve_profile_store,
};
use crate::ui::{self, Tone};
use moncontrol_protocol::model::{ModelId, Snapshot};
use moncontrol_protocol::profiles::{ImportedProfile, ModeProfile};
use nsh_core::prelude::*;
use nsh_core::storage::Storage;
use std::sync::Arc;

const PROFILES_KEY: &str = LEGACY_PROFILES_KEY;

/// How a picture mode's saved copy relates to the monitor ([`Store::mode_sync`]).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum ModeSync {
    /// The saved copy equals the live settings: the current mode, read in this session.
    Synced,
    /// A saved copy exists but does not match a trusted live read: any mode other than the
    /// current one, or the current one when its read can't be trusted as its SDR settings (HDR
    /// on by either check, an unknown mode byte, no monitor or several) or its backup could not
    /// be saved.
    Saved,
    /// No saved copy: the mode can't be switched to, because switching applies that copy.
    NotSaved,
}

impl ModeSync {
    pub fn label(self) -> Key {
        match self {
            ModeSync::Synced => Key::ModeSynced,
            ModeSync::Saved => Key::ModeSaved,
            ModeSync::NotSaved => Key::ModeNotSaved,
        }
    }
}

/// A trusted live read of the current mode: its settings, and the settings the monitor reports
/// unavailable right now (their decoded values may be decoder defaults, not the monitor's).
#[derive(Debug, Clone, PartialEq)]
struct LiveCapture {
    profile: ModeProfile,
    /// JSON pointers to those settings' whole fields in `profile.data` (value and flags,
    /// [`ModelId::profile_field_pointer`]). In the capture they are marked disabled, which a
    /// mode switch reads as "not observed" and never applies.
    unavailable: Vec<String>,
    /// Pointers of the mode-scoped settings ([`ModelId::mode_scoped_settings`]) the monitor
    /// reports available: what `Synced` compares. The other settings are global (a mode switch
    /// never applies them), so a difference there says nothing about the mode's copy.
    compared: Vec<String>,
}

impl LiveCapture {
    /// The live settings as a saved copy: unavailable settings keep `previous`'s fields (value
    /// and flags, when it has them), so a decoder default never replaces a real value; with no
    /// previous copy they stay marked unobserved. Everything else is live.
    fn merged_with(&self, previous: Option<&ModeProfile>) -> ModeProfile {
        let mut out = self.profile.clone();
        let Some(previous) = previous else { return out };
        for ptr in &self.unavailable {
            if let (Some(old), Some(slot)) = (previous.data.pointer(ptr), out.data.pointer_mut(ptr)) {
                *slot = old.clone();
            }
        }
        out
    }

    /// Whether `saved` holds the live values of the mode's own settings that are available.
    fn matches(&self, saved: &ModeProfile) -> bool {
        saved.model == self.profile.model
            && saved.mode == self.profile.mode
            && self
                .compared
                .iter()
                .all(|ptr| saved.data.pointer(ptr).is_some_and(|v| self.profile.data.pointer(ptr) == Some(v)))
    }
}

/// The current mode's settings in `r`, if this read can be trusted as that mode's live SDR
/// state: HDR off by both the transport's check and the status report (they are read apart and
/// can disagree), and a mode byte the model recognizes (an unknown byte decodes as Eco).
fn live_capture(r: &DeviceRead, snap: &Snapshot) -> Option<LiveCapture> {
    if r.hdr != Some(false) || !matches!(r.model.hdr_from_status(&r.status), Ok(Some(false))) {
        return None;
    }
    let mode = r.model.recognized_mode(&r.values)?;
    let profile = r.model.capture_profile(&r.values, &r.status).ok()?;
    if profile.mode != mode {
        return None;
    }
    let unavailable =
        snap.settings.iter().filter(|v| !v.available).filter_map(|v| r.model.profile_field_pointer(v.id)).collect();
    let scoped = r.model.mode_scoped_settings();
    let compared = snap
        .settings
        .iter()
        .filter(|v| v.available && scoped.contains(&v.id))
        .filter_map(|v| r.model.profile_value_pointer(v.id))
        .collect();
    Some(LiveCapture { profile, unavailable, compared })
}

/// Restored profiles could not be saved (storage refused them); nothing changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PersistFailed;

/// An imported or restored copy of the mode on screen, which the store did not save, offered to
/// apply ("Apply now?", [`Store::apply_offer`]). It is bound to the monitor and mode it was made
/// for: applied later to another monitor or after the mode changed, it is refused.
#[derive(Debug, Clone, PartialEq)]
pub struct ApplyOffer {
    pub(super) profile: ModeProfile,
    pub(super) target: DeviceTarget,
    pub(super) mode: &'static str,
}

impl ApplyOffer {
    /// The picture mode it applies.
    pub fn mode(&self) -> &'static str {
        self.mode
    }
}

/// What an import or restore did. Copies of modes not on screen are saved (`saved` of them).
/// The copy of the mode on screen is not: that mode's saved copy follows the device, so the new
/// copy only counts once applied. It is offered as `current`; declined, it is dropped and the
/// monitor's settings stay that mode's saved copy. `skipped` names the mode on screen when
/// MonControl can't switch to it at all (so nothing could apply its copy): it is neither saved
/// nor offered.
#[derive(Debug, Clone, PartialEq)]
pub struct SavedCopies {
    pub saved: usize,
    pub current: Option<ApplyOffer>,
    pub skipped: Option<&'static str>,
}

fn profile_save_error_text(error: &ProfileStoreError) -> String {
    match error {
        ProfileStoreError::QuotaExceeded => t(Key::SaveFailed).to_string(),
        ProfileStoreError::Io(error) => tf(Key::ProfileSaveFailed, &[("error", error.as_str())]),
    }
}

#[derive(Clone, Copy)]
pub(super) struct ProfileState {
    profiles: Signal<Profiles>,
    profile_store: Stored<Arc<dyn ProfileStore>>,
    /// Legacy copies are retained in NSH until the file writer acknowledges their migration.
    migration_pending: Signal<bool>,
    /// The current mode's settings as of the latest trusted live read in this session (never
    /// persisted): what [`Store::mode_sync`] compares a saved copy with.
    live: Signal<Option<LiveCapture>>,
    /// The last auto-backup could not be saved; its error was shown once. Every later read
    /// retries; the toast shows again only after a save has succeeded in between.
    backup_save_failed: Signal<bool>,
}

impl ProfileState {
    pub(super) fn load() -> Self {
        let profile_store = resolve_profile_store();
        let legacy = profile_store.is_legacy_nsh_storage();
        let mut migration_pending = false;
        let mut readable = true;
        let profiles = match profile_store.load() {
            Ok(LoadOutcome::Loaded(profiles)) => {
                if !legacy {
                    Storage::remove_item(PROFILES_KEY);
                }
                profiles
            }
            outcome => {
                match outcome {
                    Ok(LoadOutcome::CorruptSetAside { aside, reason }) => {
                        log::warn!("set corrupt profiles aside at {}: {reason}", aside.display());
                    }
                    Err(error) => {
                        readable = false;
                        log::warn!("could not load profiles: {error}");
                    }
                    _ => {}
                }
                if !legacy && Storage::get_item(PROFILES_KEY).is_some() {
                    match NshStorageProfileStore.load() {
                        Ok(LoadOutcome::Loaded(profiles)) => {
                            readable = true;
                            match profile_store.save(&profiles) {
                                Ok(()) => Storage::remove_item(PROFILES_KEY),
                                Err(error) => {
                                    log::warn!("could not migrate profiles: {error}");
                                    migration_pending = true;
                                }
                            }
                            profiles
                        }
                        Err(error) => {
                            readable = false;
                            log::warn!("could not read legacy profiles: {error}");
                            Profiles::new()
                        }
                        _ => Profiles::new(),
                    }
                } else {
                    Profiles::new()
                }
            }
        };
        // An unreadable file does not prove that the model has no saved copies.
        if readable {
            backend().publish_profiles(&profiles);
        }
        Self {
            profiles: signal(profiles),
            profile_store: stored(profile_store),
            migration_pending: signal(migration_pending),
            live: signal(None),
            backup_save_failed: signal(false),
        }
    }

    pub(super) fn observe(&self, r: &DeviceRead, snap: &Snapshot) {
        // Auto-backup: the current mode's saved copy follows the device.
        let live = live_capture(r, snap);
        if let Some(l) = &live
            && backend().backs_up_profiles()
        {
            self.back_up_live(l);
        }
        self.live.set(live);
    }

    pub(super) fn forget_live(&self) {
        self.live.set(None);
    }

    pub(super) fn matches_live(&self, profile: &ModeProfile) -> bool {
        self.live.with_untracked(|live| live.as_ref().is_some_and(|l| l.matches(profile)))
    }

    /// Publish exactly what storage acknowledged, for both imports and automatic backups.
    fn persist_profiles(&self, profiles: Profiles) -> Result<(), ProfileStoreError> {
        self.profile_store.with(|store| store.save(&profiles))?;
        if self.migration_pending.get_untracked() {
            self.migration_pending.set(false);
            Storage::remove_item(PROFILES_KEY);
        }
        backend().publish_profiles(&profiles);
        self.profiles.set(profiles);
        Ok(())
    }

    /// Auto-backup of a live read: `p` (the device's current mode, as just read) replaces that
    /// mode's saved copy whatever its source, imported or restored ones included, because the
    /// device is the truth for the mode on screen. Copies of other modes are untouched. Only
    /// memory and profile storage change here: nothing is sent to the monitor.
    ///
    /// The new map is published only once storage acknowledged it, so a copy that failed to save never
    /// shows as `Synced`; the published map stays what storage holds, and the next read retries.
    ///
    /// The copy is the whole capture (an export carries a full snapshot), though a mode switch
    /// applies only its mode-scoped settings and `Synced` compares only those.
    fn back_up_live(&self, live: &LiveCapture) {
        let key = (live.profile.model, live.profile.mode);
        let (p, unchanged) = self.profiles.with_untracked(|m| {
            let previous = m.get(&key);
            let p = live.merged_with(previous.map(|s| &s.profile));
            let unchanged = previous.is_some_and(|s| s.profile == p && s.source == Source::FromMonitor);
            (p, unchanged)
        });
        if unchanged && !self.migration_pending.get_untracked() && !self.backup_save_failed.get_untracked() {
            return;
        }
        let mut candidate = self.profiles.with_untracked(Clone::clone);
        candidate.insert(key, StoredProfile { profile: p, source: Source::FromMonitor });
        match self.persist_profiles(candidate) {
            Ok(()) => self.backup_save_failed.set(false),
            Err(error) => {
                let already_failed = self.backup_save_failed.get_untracked();
                self.backup_save_failed.set(true);
                if !already_failed {
                    ui::toast(Tone::Danger, profile_save_error_text(&error));
                }
            }
        }
    }

    fn find<'a>(profiles: &'a Profiles, model: ModelId, mode: &str) -> Option<&'a StoredProfile> {
        profiles.iter().find(|((m, k), _)| *m == model && *k == mode).map(|(_, saved)| saved)
    }

    fn mode_sync(&self, model: ModelId, mode: &str) -> ModeSync {
        // Only compare available settings of the current mode. A matching copy must
        // also have an acknowledged backup, including any pending legacy migration.
        self.profiles.with(|profiles| {
            let Some(saved) = Self::find(profiles, model, mode) else { return ModeSync::NotSaved };
            let synced = self.live.with(|live| live.as_ref().is_some_and(|l| l.matches(&saved.profile)));
            if synced && !self.backup_save_failed.get() && !self.migration_pending.get() {
                ModeSync::Synced
            } else {
                ModeSync::Saved
            }
        })
    }
}

impl Store {
    pub fn profiles(&self) -> Profiles {
        self.copies.profiles.get()
    }
    pub fn stored_profiles_for_model(&self, model: ModelId) -> Vec<StoredProfile> {
        self.copies
            .profiles
            .with(|m| model.picture_modes().iter().filter_map(|&mode| m.get(&(model, mode)).cloned()).collect())
    }
    /// Whether the connected model has saved copies to back up (reactive).
    pub fn has_stored_profiles(&self) -> bool {
        self.model().is_some_and(|model| {
            self.copies
                .profiles
                .with(|profiles| model.picture_modes().iter().any(|&mode| profiles.contains_key(&(model, mode))))
        })
    }
    pub fn profile(&self, model: ModelId, mode: &str) -> Option<StoredProfile> {
        self.copies.profiles.with(|p| ProfileState::find(p, model, mode).cloned())
    }
    /// Sync status of picture mode `mode`'s saved copy on the connected model (reactive).
    /// Without a monitor there is no model to look the copy up for, so this is `NotSaved`.
    pub fn mode_sync(&self, mode: &str) -> ModeSync {
        let Some(model) = self.model() else { return ModeSync::NotSaved };
        self.copies.mode_sync(model, mode)
    }

    /// Save `copies` as imported in one write (nothing is published unless storage took it),
    /// except the copy of the mode on screen, which becomes an offer or is skipped
    /// ([`SavedCopies`]). With no established monitor, every copy is just saved.
    fn save_copies(&self, copies: Vec<ModeProfile>) -> Result<SavedCopies, PersistFailed> {
        let on_screen = self.current_key().zip(self.current_target());
        let mut out = SavedCopies { saved: 0, current: None, skipped: None };
        let mut candidate = self.copies.profiles.with_untracked(Clone::clone);
        for p in copies {
            if let Some(((model, mode), target)) = &on_screen
                && (p.model, p.mode) == (*model, *mode)
            {
                if self.hdr() && model.mode_blocked_while_hdr(mode) {
                    out.skipped = Some(mode);
                } else {
                    out.current = Some(ApplyOffer { profile: p, target: target.clone(), mode });
                }
                continue;
            }
            candidate.insert((p.model, p.mode), StoredProfile { profile: p, source: Source::Imported });
            out.saved += 1;
        }
        if out.saved > 0
            && let Err(error) = self.copies.persist_profiles(candidate)
        {
            ui::toast(Tone::Danger, profile_save_error_text(&error));
            return Err(PersistFailed);
        }
        Ok(out)
    }

    /// Save chosen imported profiles in one write (none if storage refuses them). The copy of
    /// the mode on screen is not saved but returned as an offer, or skipped ([`SavedCopies`]).
    pub fn save_imported(&self, chosen: Vec<ImportedProfile>) -> Result<SavedCopies, PersistFailed> {
        self.save_copies(chosen.into_iter().map(|i| i.profile).collect())
    }

    /// Insert restored profiles as [`Source::Imported`] after persisting once; leaves the store
    /// unchanged if persistence fails. Like [`Store::save_imported`], the copy of the mode on
    /// screen is offered or skipped instead of saved.
    pub fn restore_profiles(&self, profiles: Vec<ModeProfile>) -> Result<SavedCopies, PersistFailed> {
        self.save_copies(profiles)
    }
}
