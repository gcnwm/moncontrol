//! The app's one store (`global::<Store>()`): the latest device read, preferences, usage,
//! stored mode profiles, and opt-in Panel Protect reminder state. Signals are private; screens
//! call the methods.
//!
//! Device calls run in `blocking(..)` and write back on the engine thread. While one is in
//! flight a refresh is only remembered (`pending_refresh`) and a write is refused with a toast;
//! a mode switch (one at a time) waits for it instead and then goes first (`end_busy`).

use crate::device::{DeviceError, DeviceRead, DeviceTarget, WriteOutcome, backend};
use crate::diagnostics::{noted, noted_command, noted_experimental};
use crate::i18n::{self, Key, Lang, setting_label, t, tf};
use crate::notifications::{self, Notification, NotificationPermission};
use crate::prefs::Prefs;
use crate::profile_store::{
    LEGACY_PROFILES_KEY, LoadOutcome, NshStorageProfileStore, ProfileStore, ProfileStoreError, resolve_profile_store,
};
pub use crate::profile_store::{Profiles, Source, StoredProfile};
use crate::ui::{self, ChoiceDialog, Tone};
use crate::usage::{self, Usage};
use moncontrol_daemon::{DaemonEvent, PendingReminder, ReminderClearReason, WatchMode};
use moncontrol_protocol::catalog::Risk;
use moncontrol_protocol::model::{ModelId, Snapshot};
use moncontrol_protocol::plan::{Change, Effect, PlanFingerprint, Refusal, Reviewed};
use moncontrol_protocol::profiles::{ImportedProfile, ModeProfile};
use moncontrol_protocol::reminder::{ReminderEvent, ReminderReply};
use moncontrol_protocol::short_models::write as short_write;
use moncontrol_protocol::{ModelInfo, SettingView};
use nsh_core::desktop::Display;
use nsh_core::element::DialogCloser;
use nsh_core::element::desktop::{WindowRef, displays};
use nsh_core::platform::{Lifecycle, Os};
use nsh_core::prelude::*;
use nsh_core::storage::Storage;
use nsh_core::time::unix_ms;
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet, HashSet, VecDeque};
use std::future::Future;
use std::pin::Pin;
use std::rc::Rc;
use std::sync::{Arc, OnceLock};
use std::task::{Context as TaskContext, Poll, Waker};

pub const PREFS_KEY: &str = "prefs_v1";
const USAGE_KEY: &str = "usage_v1";
const PROFILES_KEY: &str = LEGACY_PROFILES_KEY;
const REMINDER_NOTIF_PREFIX: &str = "panel-reminder:";
/// Delays between the reads of a recovery (reads at about 1, 3, 7 and 15 s after its trigger).
const RECOVERY_BACKOFF: [std::time::Duration; 4] = [
    std::time::Duration::from_secs(1),
    std::time::Duration::from_secs(2),
    std::time::Duration::from_secs(4),
    std::time::Duration::from_secs(8),
];
/// A failed read this soon after a write or switch settled starts a recovery.
const RECENT_WRITE_MS: u64 = 15_000;

/// Linux does not reliably report desktop app lifecycle; window visibility is authoritative.
pub fn should_watch_actively(any_window_visible: bool, lifecycle: Lifecycle, os: Os) -> bool {
    any_window_visible && (os == Os::Linux || lifecycle != Lifecycle::Background)
}

/// Ignore work-area changes (Dock/taskbar auto-hide) and enumeration order.
pub fn display_topology_signature(list: &[Display]) -> Vec<Display> {
    let mut list = list.to_vec();
    for display in &mut list {
        display.visible_bounds = display.bounds;
        display.cutouts.clear();
    }
    list.sort_by_key(|display| display.id.0);
    list
}

/// What a recovery resolves when it ends.
#[derive(Clone, Debug, PartialEq)]
enum RecoveryOwner {
    /// A setting write whose outcome is deferred: the asked value stays on the row meanwhile.
    Row { id: &'static str, ticket: u64, value: i32, text: String },
    /// A mode switch to `target` from `from`, applying `profile`; `error` is what the call failed with.
    Mode { target: &'static str, from: &'static str, profile: ModeProfile, error: DeviceError },
}

/// The one bounded schedule of reads after a write or switch left the monitor unreadable (it
/// re-enumerates on USB) or its read-back unverified. It reads only; it never writes.
#[derive(Clone, Debug, PartialEq)]
struct Recovery {
    generation: u64,
    attempt: usize,
    /// The values on screen are from the last good read, not the current device.
    stale: bool,
    owner: Option<RecoveryOwner>,
}

/// Errors a monitor that is re-enumerating produces.
fn reconnect_class(e: &DeviceError) -> bool {
    matches!(e, DeviceError::NotFound | DeviceError::Unverified(_) | DeviceError::Hid(_) | DeviceError::Timeout)
}

#[cfg(test)]
mod watch_tests {
    use super::*;
    use nsh_core::desktop::DisplayId;

    #[test]
    fn switch_effect_risk_is_fail_closed() {
        let model = ModelId::Mpg322urQdOledX24;
        let effects = |id| [Effect { id, from: 1, to: 0 }];
        assert!(!has_risky_effects(model, &[]));
        assert!(!has_risky_effects(model, &effects("brightness")));
        for id in ["ai_brightness", "adaptive_dim", "unknown_setting"] {
            assert!(has_risky_effects(model, &effects(id)), "{id}");
        }
    }

    #[test]
    fn active_watch_requires_a_visible_window_but_not_focus() {
        for os in [Os::MacOs, Os::Windows, Os::Linux] {
            for lifecycle in [Lifecycle::Active, Lifecycle::Inactive, Lifecycle::Background] {
                assert!(!should_watch_actively(false, lifecycle, os));
                assert_eq!(
                    should_watch_actively(true, lifecycle, os),
                    os == Os::Linux || lifecycle != Lifecycle::Background
                );
            }
        }
    }

    #[test]
    fn topology_ignores_work_area_cutouts_and_order_not_identity_or_geometry() {
        let bounds = Bounds { origin: point(px(0.0), px(0.0)), size: size(px(960.0), px(680.0)) };
        let a = Display::new(DisplayId(1), bounds, bounds, true);
        let b = Display::new(DisplayId(2), bounds, bounds, false);
        let expected = display_topology_signature(&[a.clone(), b.clone()]);
        let mut modified = a.clone();
        modified.visible_bounds.origin.y = px(24.0);
        modified.cutouts.push(bounds);
        assert_eq!(expected, display_topology_signature(&[b.clone(), modified]));
        for change in 0..6 {
            let mut changed = a.clone();
            match change {
                0 => changed.id = DisplayId(3),
                1 => changed.bounds.origin.x = px(960.0),
                2 => changed.bounds.size.width = px(760.0),
                3 => changed.scale_factor = 2.0,
                4 => changed.refresh_rate = Some(240.0),
                _ => changed.primary = false,
            }
            assert_ne!(expected, display_topology_signature(&[changed, b.clone()]));
        }
        assert_ne!(expected, display_topology_signature(&[a]));
    }
}

/// How long the controls stay locked after Panel Protect starts.
pub const CLEANING_MS: u64 = 10 * 60 * 1000;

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

struct OpenReminderDialog {
    id: u64,
    closer: Option<DialogCloser>,
    suppressed: Rc<Cell<bool>>,
}

#[derive(Clone, Copy)]
pub struct Store {
    read: Signal<Option<DeviceRead>>,
    snapshot: Signal<Option<Snapshot>>,
    loaded: Signal<bool>,
    busy: Signal<bool>,
    /// A setting id whose write is in flight (row spinner).
    writing: Signal<Option<&'static str>>,
    /// The value the user asked for, per setting, from the request until its write flow ends:
    /// what the controls show meanwhile ([`Store::shown_value`]).
    optimistic: Signal<BTreeMap<&'static str, i32>>,
    /// Which write flow (ticket) owns each optimistic value.
    optimistic_owner: Stored<BTreeMap<&'static str, u64>>,
    ticket_seq: Stored<u64>,
    /// Why the last write of a setting failed, until its next write is requested.
    row_errors: Signal<BTreeMap<&'static str, String>>,
    /// Setting write flows (one `set_setting`, one `run_settings`) from request to end.
    write_flows: Stored<u32>,
    error: Signal<Option<DeviceError>>,
    profiles: Signal<Profiles>,
    profile_store: Stored<Arc<dyn ProfileStore>>,
    /// Legacy copies are retained in NSH until the file writer acknowledges their migration.
    migration_pending: Signal<bool>,
    /// The current mode's settings as of the latest trusted live read in this session (never
    /// persisted): what [`Store::mode_sync`] compares a saved copy with.
    live: Signal<Option<LiveCapture>>,
    /// The displayed monitor and its mode are known: a read succeeded and nothing since said
    /// the monitor is gone, ambiguous or in an unknown state ([`Store::lose_target`]).
    established: Stored<bool>,
    /// The last auto-backup could not be saved; its error was shown once. Every later read
    /// retries; the toast shows again only after a save has succeeded in between.
    backup_save_failed: Signal<bool>,
    /// A mode switch owns the switch flow, from its request to its completion (single flight).
    switching: Stored<bool>,
    /// Flows waiting for the monitor (a switch, a color's channel writes), first come first
    /// served: each end of a busy call hands the monitor to the first of them.
    turn_waiters: Stored<VecDeque<Rc<Turn>>>,
    /// The latest commit of each color control (keyed by its first channel id): an older
    /// commit's channels not yet sent are dropped once a newer one exists.
    color_commits: Stored<BTreeMap<&'static str, u64>>,
    color_commit_seq: Stored<u64>,
    prefs: Signal<Prefs>,
    usage: Signal<BTreeMap<String, Usage>>,
    cleaning_until: Signal<Option<u64>>,
    now_ms: Signal<u64>,
    pending_reminders: Signal<Vec<PendingReminder>>,
    reminder_dialog_open: Stored<Option<OpenReminderDialog>>,
    reminder_reply_in_flight: Stored<HashSet<u64>>,
    desired_reminders: Stored<bool>,
    reminder_toggle_gen: Stored<u64>,
    read_revision: Stored<u64>,
    pending_refresh: Stored<bool>,
    recovery: Signal<Option<Recovery>>,
    recovery_seq: Stored<u64>,
    /// When the last write or switch outcome settled.
    last_settled_ms: Stored<Option<u64>>,
    /// A stable read succeeded since the last minute tick.
    ok_this_minute: Stored<bool>,
    ticks: Stored<u32>,
    #[cfg(target_os = "macos")]
    pub(crate) main_open: Signal<bool>,
    visible_windows: Signal<BTreeSet<&'static str>>,
    desired_watch_mode: Stored<WatchMode>,
    sent_watch_mode: Stored<WatchMode>,
    watch_mode_syncing: Stored<bool>,
    probe_in_flight: Stored<bool>,
    probe_pending: Stored<bool>,
}

impl Store {
    fn new() -> Self {
        Storage::remove_item("exposure_v1");
        let prefs = load::<Prefs>(PREFS_KEY).unwrap_or_default();
        let initial_reminders = prefs.panel_reminders;
        let profile_store = resolve_profile_store();
        let legacy = profile_store.is_legacy_nsh_storage();
        let mut migration_pending = false;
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
                    Err(error) => log::warn!("could not load profiles: {error}"),
                    _ => {}
                }
                if !legacy && Storage::get_item(PROFILES_KEY).is_some() {
                    match NshStorageProfileStore.load() {
                        Ok(LoadOutcome::Loaded(profiles)) => {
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
        Store {
            read: signal(None),
            snapshot: signal(None),
            loaded: signal(false),
            busy: signal(false),
            writing: signal(None),
            optimistic: signal(BTreeMap::new()),
            optimistic_owner: stored(BTreeMap::new()),
            ticket_seq: stored(0),
            row_errors: signal(BTreeMap::new()),
            write_flows: stored(0),
            error: signal(None),
            profiles: signal(profiles),
            profile_store: stored(profile_store),
            migration_pending: signal(migration_pending),
            live: signal(None),
            established: stored(false),
            backup_save_failed: signal(false),
            switching: stored(false),
            turn_waiters: stored(VecDeque::new()),
            color_commits: stored(BTreeMap::new()),
            color_commit_seq: stored(0),
            prefs: signal(prefs),
            usage: signal(load(USAGE_KEY).unwrap_or_default()),
            cleaning_until: signal(None),
            now_ms: signal(unix_ms() as u64),
            pending_reminders: signal(Vec::new()),
            reminder_dialog_open: stored(None),
            reminder_reply_in_flight: stored(HashSet::new()),
            desired_reminders: stored(initial_reminders),
            reminder_toggle_gen: stored(0),
            read_revision: stored(0),
            pending_refresh: stored(false),
            recovery: signal(None),
            recovery_seq: stored(0),
            last_settled_ms: stored(None),
            ok_this_minute: stored(false),
            ticks: stored(0),
            #[cfg(target_os = "macos")]
            main_open: signal(false),
            visible_windows: signal(BTreeSet::new()),
            desired_watch_mode: stored(WatchMode::Off),
            sent_watch_mode: stored(WatchMode::Off),
            watch_mode_syncing: stored(false),
            probe_in_flight: stored(false),
            probe_pending: stored(false),
        }
    }
}

/// NSH creates global defaults under the surface's detached owner.
struct Slot(Store);

impl Default for Slot {
    fn default() -> Self {
        Self(Store::new())
    }
}

/// The app's store, made on first use (storage is read then).
pub fn store() -> Store {
    global::<Slot>().with_untracked(|slot| slot.0)
}

fn load<T: serde::de::DeserializeOwned>(key: &str) -> Option<T> {
    let text = Storage::get_item(key)?;
    match serde_json::from_str(&text) {
        Ok(v) => Some(v),
        Err(e) => {
            log::warn!("ignoring stored {key}: {e}");
            None
        }
    }
}

/// Whether NSH accepted preferences or usage (not an acknowledgement of a native disk write).
/// Profiles must use `Store::persist_profiles`, which waits for the file writer.
fn save_quiet<T: serde::Serialize>(key: &str, value: &T) -> bool {
    let text = serde_json::to_string(value).expect("serializable state");
    Storage::set_item(key, text).is_ok()
}

fn try_save<T: serde::Serialize>(key: &str, value: &T) -> bool {
    if !save_quiet(key, value) {
        ui::toast(Tone::Danger, t(Key::SaveFailed));
        return false;
    }
    true
}

fn save<T: serde::Serialize>(key: &str, value: &T) {
    let _ = try_save(key, value);
}

fn profile_save_error_text(error: &ProfileStoreError) -> String {
    match error {
        ProfileStoreError::QuotaExceeded => t(Key::SaveFailed).to_string(),
        ProfileStoreError::Io(error) => tf(Key::ProfileSaveFailed, &[("error", error.as_str())]),
    }
}

/// Per-launch tag scoping OS notification IDs to this process session so a surviving
/// OS notification from a previous launch can never open a new session's dialog.
pub fn reminder_session_tag() -> &'static str {
    static SESSION_TAG: OnceLock<String> = OnceLock::new();
    SESSION_TAG.get_or_init(|| {
        let startup_ms =
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0);
        format!("{}-{:x}", std::process::id(), startup_ms)
    })
}

/// Session-scoped OS notification ID for pending Panel Protect reminder `id`.
pub fn reminder_notification_id(id: u64) -> String {
    format!("{REMINDER_NOTIF_PREFIX}{}:{id}", reminder_session_tag())
}

fn parse_reminder_notification_id(raw: &str) -> Option<u64> {
    let rest = raw.strip_prefix(REMINDER_NOTIF_PREFIX)?;
    let (tag, id_str) = rest.split_once(':')?;
    if tag != reminder_session_tag() {
        return None;
    }
    id_str.parse().ok()
}

/// Human-readable monitor identification for multi-monitor notifications, banners, and dialogs.
pub fn reminder_monitor_label(pending: &PendingReminder, product: Option<&str>) -> String {
    let short = pending.model.info().short_name;
    if let Some(serial) = pending.serial.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        format!("{short} ({serial})")
    } else if let Some(prod) = product.map(str::trim).filter(|s| !s.is_empty()) {
        format!("{short} ({prod})")
    } else {
        format!("{short} ({})", pending.device_path)
    }
}

/// Localized event-specific title and body for Panel Protect reminder notifications & dialogs.
pub fn reminder_copy(event: ReminderEvent, lang: Lang) -> (String, String) {
    let (title_key, body_key) = match event {
        ReminderEvent::ShortTime => (Key::ReminderShortTitle, Key::ReminderShortBody),
        ReminderEvent::LongTime => (Key::ReminderLongTitle, Key::ReminderLongBody),
        ReminderEvent::ForcedShortTime => (Key::ReminderForcedShortTitle, Key::ReminderForcedShortBody),
        ReminderEvent::ForcedLongTime => (Key::ReminderForcedLongTitle, Key::ReminderForcedLongBody),
        ReminderEvent::ShortTimeWithLater => (Key::ReminderShortWithLaterTitle, Key::ReminderShortWithLaterBody),
    };
    (i18n::text(title_key, lang).to_string(), i18n::text(body_key, lang).to_string())
}

/// Short localized summary for the Overview and Tray pending-reminder banners.
pub fn reminder_banner_text(pending: &PendingReminder, lang: Lang) -> String {
    let title = reminder_copy(pending.event, lang).0;
    let monitor = reminder_monitor_label(pending, None);
    format!("{title} — {monitor}")
}

/// The user-facing text of a device error.
pub fn error_text(e: &DeviceError) -> String {
    match e {
        DeviceError::NotFound => t(Key::NotFound).into(),
        DeviceError::MultipleDevices(n) => tf(Key::MultipleDevices, &[("n", &n.to_string())]),
        DeviceError::Busy => t(Key::Busy).into(),
        DeviceError::Timeout => t(Key::Timeout).into(),
        DeviceError::Unsupported => t(Key::Unsupported).into(),
        DeviceError::StaleReminder => t(Key::ReminderStale).into(),
        DeviceError::InvalidReply(_) => t(Key::ReminderInvalidReply).into(),
        DeviceError::Hid(m) | DeviceError::Unverified(m) => m.clone(),
        DeviceError::Refused(r) => refusal_text(r),
    }
}

pub fn refusal_text(r: &Refusal) -> String {
    match r {
        Refusal::HdrUnknown => t(Key::HdrUnknown).into(),
        Refusal::NotAvailableInHdr { id } => {
            tf(Key::SettingNotAvailableInHdr, &[("label", &setting_label(id, i18n::current()))])
        }
        Refusal::ModeNotAvailableInHdr { .. } => t(Key::ReasonHdrMonitor).into(),
        Refusal::NotAvailable { id } => tf(Key::SettingNotAvailable, &[("label", &setting_label(id, i18n::current()))]),
        Refusal::ModeUnavailable { .. } => t(Key::ModeUnavailable).into(),
        Refusal::WrongModel { .. } => t(Key::WrongModel).into(),
        Refusal::ReadOnlyModel { .. } => t(Key::ReadOnlyModel).into(),
        Refusal::ModeChanged { .. } => t(Key::ModeChanged).into(),
        other => other.to_string(),
    }
}

/// The toast of a mode switch that did not happen.
fn switch_failed_text(target: &str, e: &DeviceError) -> String {
    tf(Key::SwitchFailed, &[("mode", &i18n::mode_label(target, i18n::current())), ("reason", &error_text(e))])
}

/// The dialog body of a review: the requested change first, then what else it changes.
fn review_body(review: &Review) -> String {
    let lang = i18n::current();
    let change = match &review.change {
        Change::Setting { id, from, to } => format!(
            "{}: {} → {}",
            setting_label(id, lang),
            i18n::option_label(id, *from, lang),
            i18n::option_label(id, *to, lang)
        ),
        Change::Mode { from, to } if from == to => {
            tf(Key::ConfirmModeRestore, &[("mode", &i18n::mode_label(to, lang))])
        }
        Change::Mode { from, to } => {
            tf(Key::ConfirmModeChange, &[("from", &i18n::mode_label(from, lang)), ("to", &i18n::mode_label(to, lang))])
        }
    };
    let effects = effect_lines(&review.effects);
    if effects.is_empty() { change } else { format!("{change}\n{effects}") }
}

fn effect_lines(effects: &[Effect]) -> String {
    let lang = i18n::current();
    effects
        .iter()
        .map(|e| {
            format!(
                "{}: {} → {}",
                setting_label(e.id, lang),
                i18n::option_label(e.id, e.from, lang),
                i18n::option_label(e.id, e.to, lang)
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Fail closed: only catalogued Safe effects may bypass a saved-switch prompt.
fn has_risky_effects(model: ModelId, effects: &[Effect]) -> bool {
    effects.iter().any(|effect| model.catalog().iter().find(|s| s.id == effect.id).is_none_or(|s| s.risk != Risk::Safe))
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
    profile: ModeProfile,
    target: DeviceTarget,
    mode: &'static str,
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

/// The monitor handed from the busy call that just ended to the waiting switch.
#[derive(Default)]
struct Turn {
    given: Cell<bool>,
    waker: RefCell<Option<Waker>>,
}

impl Turn {
    fn give(&self) {
        self.given.set(true);
        if let Some(w) = self.waker.borrow_mut().take() {
            w.wake();
        }
    }
}

/// Resolves once the turn is given. (The switch tasks are detached and run to completion; a
/// task dropped while waiting, at app exit, takes the monitor with it.)
struct WaitTurn(Rc<Turn>);

impl Future for WaitTurn {
    type Output = ();
    fn poll(self: Pin<&mut Self>, cx: &mut TaskContext<'_>) -> Poll<()> {
        if self.0.given.get() {
            return Poll::Ready(());
        }
        *self.0.waker.borrow_mut() = Some(cx.waker().clone());
        Poll::Pending
    }
}

/// The plan a write needs confirmed: what the dialog lists, the picture mode the monitor was in
/// when it was planned, and the fingerprint the confirmed send must carry.
struct Review {
    change: Change,
    effects: Vec<Effect>,
    from_mode: &'static str,
    fingerprint: PlanFingerprint,
}

/// What a write was asked for: the displayed monitor, and for a mode-scoped setting the mode on
/// screen. A write that waited is sent only while it still holds. `pinned` (the mode on screen
/// whatever the setting) and `scoped` are not part of what must still hold.
#[derive(Clone)]
struct WriteAim {
    target: Option<DeviceTarget>,
    model: Option<ModelId>,
    mode: Option<&'static str>,
    scoped: bool,
    pinned: Option<&'static str>,
}

impl PartialEq for WriteAim {
    fn eq(&self, other: &Self) -> bool {
        self.target == other.target && self.model == other.model && self.mode == other.mode
    }
}

/// Why a request that waited is not sent.
enum Gone {
    Superseded,
    Retargeted,
}

/// How [`Store::write_after_begin`] ended (the monitor is released in every case).
enum WriteEnd {
    Done(bool),
    Superseded,
    Stopped,
}

impl From<Gone> for WriteEnd {
    fn from(g: Gone) -> Self {
        match g {
            Gone::Superseded => WriteEnd::Superseded,
            Gone::Retargeted => WriteEnd::Stopped,
        }
    }
}

/// What a mode switch applies: the mode's saved copy, or an offer from an import or restore.
#[derive(Debug, Clone)]
enum SwitchRequest {
    /// A saved copy's mode, the monitor shown when the user asked (the switch is refused if
    /// another monitor is displayed by the time it runs or is confirmed), and the mode on screen
    /// then: the one the switch starts from, whatever later reads show.
    Saved(&'static str, Option<DeviceTarget>, &'static str),
    Offer(ApplyOffer),
}

impl Store {
    /// Owned by the window content, not the process-wide store: closing removes its vote.
    pub fn track_window(&self, id: &'static str, win: WindowRef) {
        let visible = self.visible_windows;
        effect(move || {
            let shown = win.state().is_none_or(|state| state.visible);
            // Only the window state drives this effect, not the shared visibility set.
            untracked(|| {
                visible.update(|windows| {
                    if shown {
                        windows.insert(id);
                    } else {
                        windows.remove(id);
                    }
                })
            });
        });
        cleanup(move || {
            // NSH 0.11.0 keeps Signal::is_live private; try_get is its public liveness guard.
            if let Some(mut windows) = visible.try_get() {
                windows.remove(id);
                visible.try_set(windows);
            }
        });
    }

    fn sync_watch_mode(&self, mode: WatchMode) {
        self.desired_watch_mode.replace(mode);
        if self.watch_mode_syncing.replace(true) {
            return;
        }
        let this = *self;
        Owner::detached().run(move || {
            spawn(async move {
                loop {
                    let wanted = this.desired_watch_mode.with(|mode| *mode);
                    let previous = this.sent_watch_mode.with(|mode| *mode);
                    if wanted == previous {
                        break;
                    }
                    match blocking(move || backend().set_watch_mode(wanted)).await {
                        Ok(Ok(())) => {
                            this.sent_watch_mode.replace(wanted);
                            if previous == WatchMode::Background && wanted == WatchMode::Active {
                                this.refresh_if_idle();
                            }
                        }
                        result => {
                            log::debug!("could not synchronize daemon watch mode: {result:?}");
                            // Don't spin on an unavailable backend; a later transition retries.
                            if this.desired_watch_mode.with(|mode| *mode) == wanted {
                                break;
                            }
                        }
                    }
                }
                this.watch_mode_syncing.replace(false);
            })
        });
    }

    fn trigger_probe(&self) {
        self.probe_pending.replace(true);
        if self.probe_in_flight.replace(true) {
            return;
        }
        let this = *self;
        Owner::detached().run(move || {
            spawn(async move {
                while this.probe_pending.replace(false) {
                    let result = blocking(|| backend().probe_devices()).await;
                    if !matches!(result, Ok(Ok(()))) {
                        log::debug!("could not probe devices: {result:?}");
                    }
                }
                this.probe_in_flight.replace(false);
            })
        });
    }

    fn refresh_if_idle(&self) {
        if !self.busy.get_untracked() {
            self.refresh();
        }
    }

    // ---- readsimpl Store {
    // ---- reads -------------------------------------------------------------------------

    pub fn read(&self) -> Option<DeviceRead> {
        self.read.get()
    }
    pub fn snapshot(&self) -> Option<Snapshot> {
        self.snapshot.get()
    }
    pub fn loaded(&self) -> bool {
        self.loaded.get()
    }
    pub fn busy(&self) -> bool {
        self.busy.get()
    }
    pub fn writing(&self) -> Option<&'static str> {
        self.writing.get()
    }
    /// What a control of `id` shows: the value the user asked for while its write is under way,
    /// else the monitor's. Availability and gates keep reading [`Store::value`].
    pub fn shown_value(&self, id: &str) -> Option<i32> {
        self.optimistic.with(|m| m.get(id).copied()).or_else(|| self.value(id))
    }
    /// A write of `id` is requested or in flight.
    pub fn row_writing(&self, id: &str) -> bool {
        self.optimistic.with(|m| m.contains_key(id))
    }
    /// Why the last write of `id` failed.
    pub fn row_error(&self, id: &str) -> Option<String> {
        self.row_errors.with(|m| m.get(id).cloned())
    }
    pub fn error(&self) -> Option<DeviceError> {
        self.error.get()
    }
    pub fn model(&self) -> Option<ModelId> {
        self.read.with(|r| r.as_ref().map(|r| r.model))
    }
    pub fn info(&self) -> Option<&'static ModelInfo> {
        self.model().map(ModelId::info)
    }
    /// A connected model MonControl only reads: every write and mode switch is refused.
    pub fn read_only_model(&self) -> bool {
        self.info().is_some_and(|i| !i.writable)
    }
    /// Whether this build can try writes on the connected read-only model at all.
    pub fn experimental_offered(&self) -> bool {
        self.model().is_some_and(|m| short_write::supports(m, "brightness"))
    }
    /// The user turned experimental writes on for the connected model.
    pub fn experimental_on(&self) -> bool {
        self.experimental_offered()
            && self.info().is_some_and(|i| self.prefs.with(|p| p.experimental_models.iter().any(|k| k == i.key)))
    }
    /// Whether `id` is written as an experiment on the connected model.
    pub fn experimental(&self, id: &str) -> bool {
        self.experimental_on() && self.model().is_some_and(|m| short_write::supports(m, id))
    }
    /// Why an experimental write is refused now, as the planner will: HDR must be known and
    /// off, and the picture mode known.
    pub fn experimental_block(&self) -> Option<String> {
        self.read.with(|r| match r.as_ref().map(|r| (r.model, &r.values)) {
            Some((ModelId::Short(m), values)) => match m.hdr(values) {
                Some(false) => {
                    ModelId::Short(m).recognized_mode(values).is_none().then(|| t(Key::ExperimentalModeUnknown).into())
                }
                Some(true) => Some(t(Key::ReasonHdrMonitor).into()),
                None => Some(t(Key::ExperimentalHdrUnknown).into()),
            },
            _ => None,
        })
    }
    pub fn set_experimental(&self, on: bool) {
        let Some(key) = untracked(|| self.info()).map(|i| i.key) else { return };
        self.update_prefs(|p| {
            p.experimental_models.retain(|k| k != key);
            if on {
                p.experimental_models.push(key.to_string());
            }
        });
        if on {
            self.row_errors.update(|m| m.clear());
        }
    }
    pub fn hdr(&self) -> bool {
        self.read.with(|r| r.as_ref().is_some_and(|r| r.hdr == Some(true)))
    }
    pub fn setting(&self, id: &str) -> Option<SettingView> {
        self.snapshot.with(|s| s.as_ref().and_then(|s| s.settings.iter().find(|x| x.id == id).cloned()))
    }
    pub fn value(&self, id: &str) -> Option<i32> {
        self.snapshot.with(|s| s.as_ref().and_then(|s| s.settings.iter().find(|x| x.id == id).map(|x| x.value)))
    }
    pub fn mode(&self) -> Option<&'static str> {
        self.snapshot.with(|s| s.as_ref().map(|s| s.mode))
    }
    pub fn prefs(&self) -> Prefs {
        self.prefs.get()
    }
    #[cfg(target_os = "macos")]
    pub fn main_window_open(&self) -> bool {
        self.main_open.get()
    }

    /// Whether the app keeps running in the tray after its window closes (the user's choice, else
    /// the platform default).
    pub fn keep_running(&self) -> bool {
        self.prefs.with(|p| p.keep_running).unwrap_or_else(|| crate::prefs::keep_running_default(os()))
    }
    pub fn panel_reminders_enabled(&self) -> bool {
        self.prefs.with(|p| p.panel_reminders)
    }
    pub fn pending_reminders(&self) -> Vec<PendingReminder> {
        self.pending_reminders.get()
    }
    fn pending_reminder_by_id(&self, id: u64) -> Option<PendingReminder> {
        self.pending_reminders.with_untracked(|list| list.iter().find(|p| p.id == id).cloned())
    }
    pub fn current_target(&self) -> Option<DeviceTarget> {
        self.read.with_untracked(|r| r.as_ref().map(DeviceRead::target))
    }
    pub fn profiles(&self) -> Profiles {
        self.profiles.get()
    }
    pub fn stored_profiles_for_model(&self, model: ModelId) -> Vec<StoredProfile> {
        self.profiles
            .with(|m| model.picture_modes().iter().filter_map(|&mode| m.get(&(model, mode)).cloned()).collect())
    }
    /// Whether the connected model has saved copies to back up (reactive).
    pub fn has_stored_profiles(&self) -> bool {
        self.model().is_some_and(|m| !self.stored_profiles_for_model(m).is_empty())
    }
    pub fn profile(&self, model: ModelId, mode: &str) -> Option<StoredProfile> {
        self.profiles.with(|p| p.iter().find(|((m, k), _)| *m == model && *k == mode).map(|(_, v)| v.clone()))
    }
    /// Sync status of picture mode `mode`'s saved copy on the connected model (reactive).
    /// Without a monitor there is no model to look the copy up for, so this is `NotSaved`.
    pub fn mode_sync(&self, mode: &str) -> ModeSync {
        let Some(model) = self.model() else { return ModeSync::NotSaved };
        let Some(saved) = self.profile(model, mode) else { return ModeSync::NotSaved };
        // Only the current mode has live settings to compare with; `live` is that mode's, and
        // only the settings the monitor reports available are compared. A matching copy must
        // also have an acknowledged backup, including any pending legacy migration.
        let synced = self.live.with(|live| live.as_ref().is_some_and(|l| l.matches(&saved.profile)));
        if synced && !self.backup_save_failed.get() && !self.migration_pending.get() {
            ModeSync::Synced
        } else {
            ModeSync::Saved
        }
    }
    pub fn usage(&self) -> Option<Usage> {
        let key = self.info()?.key;
        Some(self.usage.with(|u| u.get(key).copied().unwrap_or_default()))
    }
    pub fn now_ms(&self) -> u64 {
        self.now_ms.get()
    }
    /// Minutes left in a running cleaning, `None` when not cleaning.
    pub fn cleaning_minutes_left(&self) -> Option<u64> {
        let until = self.cleaning_until.get()?;
        let now = self.now_ms.get();
        (until > now).then(|| (until - now).div_ceil(60_000))
    }
    pub fn cleaning(&self) -> bool {
        self.cleaning_minutes_left().is_some()
    }
    /// Why writes are off right now, if they are.
    pub fn write_block(&self) -> Option<String> {
        if self.read.with(|r| r.is_none()) {
            return Some(t(Key::NotConnected).into());
        }
        if self.read_only_model() {
            return Some(t(Key::ReadOnlyModel).into());
        }
        self.busy_block()
    }

    /// [`Store::write_block`] for setting `id`, which may be open to experimental writes.
    pub fn setting_block(&self, id: &str) -> Option<String> {
        if self.experimental(id) { self.busy_block() } else { self.write_block() }
    }

    /// Why nothing is written now whatever the model: Panel Protect or a reconnecting monitor.
    fn busy_block(&self) -> Option<String> {
        if self.cleaning() {
            return Some(tf(Key::Cleaning, &[("n", &self.cleaning_minutes_left().unwrap_or(0).to_string())]));
        }
        if self.recovery.with(|r| r.as_ref().is_some_and(|r| r.stale)) {
            return Some(t(Key::Reconnecting).into());
        }
        None
    }

    /// A mode switch's outcome is deferred until the monitor is readable again.
    pub fn reconnecting_mode(&self) -> bool {
        self.recovery.with(|r| matches!(r.as_ref().and_then(|r| r.owner.as_ref()), Some(RecoveryOwner::Mode { .. })))
    }

    /// Why switching to picture mode `mode` is not possible now, if it is not.
    pub fn mode_block(&self, mode: &str) -> Option<String> {
        if self.read_only_model() {
            return Some(t(Key::ReadOnlyModel).into());
        }
        let blocked = self.model()?.mode_blocked_while_hdr(mode);
        // The monitor drops these modes in HDR too, so HDR is the reason to show.
        if self.hdr() && blocked {
            return Some(t(Key::ReasonHdrMonitor).into());
        }
        if !self.snapshot.with(|s| s.as_ref().is_some_and(|s| s.available_modes.contains(&mode))) {
            return Some(t(Key::ModeDisabled).into());
        }
        if self.mode_sync(mode) == ModeSync::NotSaved {
            return Some(t(Key::ModeNotSavedHint).into());
        }
        None
    }

    // ---- preferences -------------------------------------------------------------------

    pub fn update_prefs(&self, f: impl FnOnce(&mut Prefs)) {
        self.prefs.update(f);
        self.apply_language();
        self.save_prefs();
    }

    pub(crate) fn save_prefs(&self) {
        self.prefs.with_untracked(|p| save(PREFS_KEY, p));
    }

    pub fn apply_language(&self) {
        let p = self.prefs.get_untracked();
        i18n::set_current(i18n::resolve(&p.language, Some(locale().as_str())));
    }

    // ---- Panel Protect reminders -------------------------------------------------------

    /// Close any active OS notification and open reminder dialog for `id`, and remove `id` from
    /// `pending_reminders`. Setting `suppressed` before calling `closer.close()` guarantees
    /// the dialog's await continuation treats the close as already handled (zero sends).
    fn clear_reminder_ui(&self, id: u64) {
        if self.pending_reminders.with_untracked(|list| list.iter().any(|p| p.id == id)) {
            self.pending_reminders.update(|list| list.retain(|p| p.id != id));
        }
        self.reminder_reply_in_flight.with(|set| {
            set.remove(&id);
        });
        notifications::close(reminder_notification_id(id));
        let closer = self.reminder_dialog_open.with(|open| {
            if open.as_ref().is_some_and(|d| d.id == id) {
                open.take().and_then(|d| {
                    d.suppressed.set(true);
                    d.closer
                })
            } else {
                None
            }
        });
        if let Some(c) = closer {
            c.close();
        }
    }

    fn clear_all_reminder_ui(&self) {
        let ids: Vec<u64> = self.pending_reminders.with_untracked(|list| list.iter().map(|p| p.id).collect());
        for id in ids {
            self.clear_reminder_ui(id);
        }
        if let Some(d) = self.reminder_dialog_open.replace(None) {
            d.suppressed.set(true);
            if let Some(c) = d.closer {
                c.close();
            }
        }
    }

    fn reminder_product_for_path(&self, device_path: &str) -> Option<String> {
        self.read.with_untracked(|r| r.as_ref().filter(|r| r.path == device_path).and_then(|r| r.product.clone()))
    }

    /// Opt in or out of Panel Protect reminder polling & OS notification delivery.
    ///
    /// Disabling is never dropped: it immediately advances the generation counter, records
    /// `desired_reminders = false`, persists `panel_reminders = false`, clears reminder UI,
    /// and disables daemon polling. Any in-flight enable re-checks the generation counter and
    /// `desired_reminders` before and after awaiting permission and enabling the daemon.
    pub fn set_panel_reminders(&self, enabled: bool) {
        let toggle_gen = self.reminder_toggle_gen.with(|g| {
            *g = g.wrapping_add(1);
            *g
        });
        self.desired_reminders.replace(enabled);
        let this = *self;

        if !enabled {
            this.update_prefs(|p| p.panel_reminders = false);
            this.clear_all_reminder_ui();
            Owner::detached().run(move || {
                spawn(async move {
                    let res = blocking(|| backend().set_reminders_enabled(false)).await;
                    if this.reminder_toggle_gen.with(|g| *g) != toggle_gen {
                        return;
                    }
                    match res {
                        Ok(Ok(())) => {}
                        Ok(Err(e)) => ui::toast(Tone::Danger, error_text(&e)),
                        Err(e) => ui::toast(Tone::Danger, e.to_string()),
                    }
                });
            });
            return;
        }

        Owner::detached().run(move || {
            spawn(async move {
                let is_owner = blocking(|| backend().is_ipc_owner()).await.unwrap_or(false);
                if this.reminder_toggle_gen.with(|g| *g) != toggle_gen || !this.desired_reminders.with(|d| *d) {
                    return;
                }
                if !is_owner {
                    this.desired_reminders.replace(false);
                    this.update_prefs(|p| p.panel_reminders = false);
                    ui::toast(Tone::Info, t(Key::ReminderNeedsExclusiveOwner));
                    return;
                }

                let perm = notifications::request_permission().await;
                if this.reminder_toggle_gen.with(|g| *g) != toggle_gen || !this.desired_reminders.with(|d| *d) {
                    return;
                }
                match perm {
                    NotificationPermission::Granted => {
                        this.update_prefs(|p| p.panel_reminders = true);
                        let res = blocking(|| backend().set_reminders_enabled(true)).await;
                        // If the user turned reminders off while `set_reminders_enabled(true)` was
                        // in flight, force-disable again so Off wins regardless of worker ordering.
                        if this.reminder_toggle_gen.with(|g| *g) != toggle_gen || !this.desired_reminders.with(|d| *d) {
                            if !this.desired_reminders.with(|d| *d) {
                                let _ = blocking(|| backend().set_reminders_enabled(false)).await;
                            }
                            return;
                        }
                        match res {
                            Ok(Ok(())) => {}
                            Ok(Err(e)) => {
                                this.desired_reminders.replace(false);
                                this.update_prefs(|p| p.panel_reminders = false);
                                ui::toast(Tone::Danger, error_text(&e));
                            }
                            Err(e) => {
                                this.desired_reminders.replace(false);
                                this.update_prefs(|p| p.panel_reminders = false);
                                ui::toast(Tone::Danger, e.to_string());
                            }
                        }
                    }
                    NotificationPermission::Denied => {
                        this.desired_reminders.replace(false);
                        this.update_prefs(|p| p.panel_reminders = false);
                        ui::toast(Tone::Info, t(Key::ReminderPermissionDenied));
                    }
                    NotificationPermission::Unavailable | NotificationPermission::Default => {
                        this.desired_reminders.replace(false);
                        this.update_prefs(|p| p.panel_reminders = false);
                        ui::toast(Tone::Info, t(Key::ReminderPermissionUnavailable));
                    }
                }
            });
        });
    }

    /// Open the native multi-choice decision dialog for pending reminder `id`.
    ///
    /// Puts ALL explicit scaler replies (`execute`, optional `later`, AND explicit `cancel`) as
    /// regular `.action(...)` buttons and binds the native `.cancel` role (Escape) to a dedicated
    /// `"dismiss"` action that dismisses locally with ZERO HID sends.
    pub fn open_reminder_dialog(&self, id: u64) {
        let Some(pending) = self.pending_reminder_by_id(id) else {
            return;
        };
        if self.reminder_reply_in_flight.with(|set| set.contains(&id)) {
            return;
        }
        if self.reminder_dialog_open.with(|open| open.as_ref().is_some_and(|d| d.id == id)) {
            return;
        }
        // Replacing a dialog for a different monitor suppresses its auto-dismiss continuation
        // so the other monitor's reminder stays reviewable in `pending_reminders`.
        if let Some(old) = self.reminder_dialog_open.replace(None) {
            old.suppressed.set(true);
            if let Some(c) = old.closer {
                c.close();
            }
        }

        let lang = i18n::current();
        let (title, body) = reminder_copy(pending.event, lang);
        let product = self.reminder_product_for_path(&pending.device_path);
        let monitor_label = reminder_monitor_label(&pending, product.as_deref());
        let full_body = format!("{monitor_label}\n{body}");

        let mut actions = Vec::new();
        for choice in &pending.choices {
            match choice {
                ReminderReply::Execute => {
                    actions.push(("execute", i18n::text(Key::ReminderActionExecute, lang).to_string()));
                }
                ReminderReply::Later => {
                    actions.push(("later", i18n::text(Key::ReminderActionLater, lang).to_string()));
                }
                ReminderReply::Cancel => {
                    actions.push(("cancel", i18n::text(Key::Cancel, lang).to_string()));
                }
            }
        }
        let cancel = ("dismiss", i18n::text(Key::ReminderActionDismiss, lang).to_string());

        let (answer, closer) = ui::show_choices(ChoiceDialog { title, body: full_body, actions, cancel });
        let suppressed = Rc::new(Cell::new(false));
        self.reminder_dialog_open.replace(Some(OpenReminderDialog { id, closer, suppressed: Rc::clone(&suppressed) }));

        let this = *self;
        // Run detached from whichever transient view (Overview banner / tray popup) triggered
        // the dialog so updating `pending_reminders` or closing the tray popup never cancels
        // the in-flight HID reply or toast.
        Owner::detached().run(move || {
            spawn(async move {
                let chosen = answer.await.ok().and_then(|r| r.action);
                log::info!("panel protect dialog resolved: id={id}, chosen={chosen:?}");
                this.reminder_dialog_open.with(|open| {
                    if open.as_ref().is_some_and(|d| d.id == id) {
                        *open = None;
                    }
                });
                if suppressed.get() {
                    return;
                }

                // Re-verify the reminder is still active before taking any action (disconnect/disable/expiry safe).
                let Some(still_pending) = this.pending_reminder_by_id(id) else {
                    notifications::close(reminder_notification_id(id));
                    return;
                };

                let reply = match chosen.as_deref() {
                    Some("execute") => ReminderReply::Execute,
                    Some("later") => ReminderReply::Later,
                    Some("cancel") => ReminderReply::Cancel,
                    Some("dismiss") | None => {
                        // Dismissed via Escape / Dismiss button / close -> ZERO HID sends.
                        this.clear_reminder_ui(id);
                        let _ = blocking(move || backend().dismiss_reminder(id)).await;
                        return;
                    }
                    Some(_) => {
                        this.clear_reminder_ui(id);
                        let _ = blocking(move || backend().dismiss_reminder(id)).await;
                        return;
                    }
                };

                // Guard against double-submit WITHOUT clearing `pending_reminders` before
                // `reply_reminder` returns so a pre-send transient error keeps it reviewable.
                if !this.reminder_reply_in_flight.with(|set| set.insert(id)) {
                    return;
                }

                let path = still_pending.device_path;
                let model = still_pending.model;
                let event = still_pending.event;
                let res = blocking(move || {
                    noted_command(
                        format!("answer the Panel Protect reminder: {reply:?}"),
                        backend().reply_reminder(id, &path, event, reply),
                        |accepted| {
                            if *accepted { "sent, accepted" } else { "sent, not acknowledged" }
                        },
                    )
                })
                .await;
                this.reminder_reply_in_flight.with(|set| {
                    set.remove(&id);
                });

                match res {
                    Ok(Ok(accepted)) => {
                        this.clear_reminder_ui(id);
                        match reply {
                            ReminderReply::Execute => {
                                if accepted {
                                    let now = unix_ms() as u64;
                                    this.now_ms.set(now);
                                    this.update_usage_for_model(model, |u| usage::mark_cleaned(u, now));
                                    this.cleaning_until.set(Some(now + CLEANING_MS));
                                    ui::toast(Tone::Success, t(Key::ReminderExecuteSent));
                                } else {
                                    ui::toast(Tone::Info, t(Key::ReminderExecuteSentNoAck));
                                }
                            }
                            ReminderReply::Later => {
                                if accepted {
                                    ui::toast(Tone::Info, t(Key::ReminderLaterSent));
                                } else {
                                    ui::toast(Tone::Info, t(Key::ReminderLaterSentNoAck));
                                }
                            }
                            ReminderReply::Cancel => {
                                if accepted {
                                    ui::toast(Tone::Info, t(Key::ReminderCancelSent));
                                } else {
                                    ui::toast(Tone::Info, t(Key::ReminderCancelSentNoAck));
                                }
                            }
                        }
                    }
                    Ok(Err(e @ (DeviceError::StaleReminder | DeviceError::InvalidReply(_)))) => {
                        this.clear_reminder_ui(id);
                        ui::toast(Tone::Danger, error_text(&e));
                    }
                    Ok(Err(e)) => {
                        // Keep `id` in `pending_reminders` for pre-send transient errors; if the
                        // worker already consumed the reminder it emitted `ReminderCleared`.
                        ui::toast(Tone::Danger, error_text(&e));
                    }
                    Err(e) => ui::toast(Tone::Danger, e.to_string()),
                }
            });
        });
    }

    fn handle_daemon_event(&self, ev: DaemonEvent) {
        match ev {
            DaemonEvent::Activate => crate::show_main_window(),
            DaemonEvent::DevicesChanged(devices) => {
                if devices.is_empty() {
                    if self.recovery.with_untracked(|recovery| recovery.is_some()) {
                        // Never end the bounded post-write recovery on a topology hint.
                        self.lose_target();
                    } else if self.read.with_untracked(Option::is_some)
                        || !self.loaded.get_untracked()
                        || self.error.get_untracked() != Some(DeviceError::NotFound)
                    {
                        // Includes the recent-write protection in refresh().
                        self.refresh();
                    }
                } else {
                    self.refresh();
                }
            }
            DaemonEvent::DeviceUpdated(read) => {
                // Only an invalidation: events can arrive after newer reads, so their payload is
                // never shown or backed up. The displayed monitor (path and serial), or any when
                // none is displayed, is read again; other monitors' events are ignored.
                let matches_displayed = self
                    .read
                    .with_untracked(|cur| cur.as_ref().is_none_or(|c| c.path == read.path && c.serial == read.serial));
                if matches_displayed {
                    self.refresh();
                }
            }
            DaemonEvent::ReminderDue(pending) => {
                let id = pending.id;
                if self.pending_reminders.with_untracked(|list| list.iter().any(|p| p.id == id)) {
                    return;
                }
                let (title, body) = reminder_copy(pending.event, i18n::current());
                let product = self.reminder_product_for_path(&pending.device_path);
                let monitor_label = reminder_monitor_label(&pending, product.as_deref());
                let full_body = format!("{monitor_label}\n{body}");
                self.pending_reminders.update(|list| list.push(pending));

                let this = *self;
                Owner::detached().run(move || {
                    spawn(async move {
                        let notif = Notification::new(reminder_notification_id(id), title, full_body);
                        let shown = notifications::show(notif).await;
                        log::info!("panel protect OS notification: id={id}, shown={shown}");
                        let still_active =
                            this.pending_reminders.with_untracked(|list| list.iter().any(|p| p.id == id));
                        if shown {
                            if !still_active {
                                notifications::close(reminder_notification_id(id));
                            }
                            return;
                        }
                        // OS notification delivery failed at runtime:
                        // 1. Stop future polling immediately so subsequent reminders return to the monitor's OSD.
                        this.reminder_toggle_gen.with(|g| {
                            *g = g.wrapping_add(1);
                        });
                        this.desired_reminders.replace(false);
                        this.update_prefs(|p| p.panel_reminders = false);
                        let _ = blocking(|| backend().pause_reminder_polling()).await;
                        ui::toast(Tone::Danger, t(Key::ReminderDeliveryFailed));
                        // 2. Open the native decision dialog immediately so this already-consumed event is not lost.
                        let still_active_now =
                            this.pending_reminders.with_untracked(|list| list.iter().any(|p| p.id == id));
                        if still_active_now {
                            crate::show_main_window();
                            this.open_reminder_dialog(id);
                        }
                    });
                });
            }
            DaemonEvent::ReminderCleared { id, reason } => {
                let displayed_path = self.read.with_untracked(|r| r.as_ref().map(|r| r.path.clone()));
                let gone = reason == ReminderClearReason::Disconnected
                    && self.pending_reminder_by_id(id).is_some_and(|p| Some(&p.device_path) == displayed_path.as_ref());
                if gone {
                    self.lose_target();
                }
                self.clear_reminder_ui(id);
            }
        }
    }

    // ---- device ------------------------------------------------------------------------

    fn accept(&self, r: DeviceRead) {
        match r.model.snapshot(&r.values, &r.status) {
            Ok(snap) => {
                // Auto-backup: the current mode's saved copy follows the device.
                let live = live_capture(&r, &snap);
                if let Some(l) = &live
                    && backend().backs_up_profiles()
                {
                    self.back_up_live(l);
                }
                self.live.set(live);
                self.established.replace(true);
                self.snapshot.set(Some(snap));
                self.read.set(Some(r));
                self.read_revision.with(|rev| {
                    *rev = rev.wrapping_add(1);
                });
                self.error.set(None);
                self.ok_this_minute.replace(true);
            }
            Err(e) => self.error.set(Some(DeviceError::Hid(e.to_string()))),
        }
    }

    /// A good read that is not a mismatch's: take it in and end any recovery.
    fn accept_good(&self, r: DeviceRead) {
        self.accept(r);
        if let Some(rec) = self.recovery.with_untracked(Clone::clone) {
            self.recovery.set(None);
            self.resolve_owner(rec.owner, None);
        }
    }

    /// A recovery ended: the owner row shows the device's value (and says so when it isn't the
    /// asked one), or fails when `gave_up` carries the error text.
    fn resolve_owner(&self, owner: Option<RecoveryOwner>, gave_up: Option<&str>) {
        let (id, ticket, value, text) = match owner {
            Some(RecoveryOwner::Row { id, ticket, value, text }) => (id, ticket, value, text),
            Some(RecoveryOwner::Mode { target, from, profile, error }) => {
                let reached = gave_up.is_none()
                    && self.mode() == Some(target)
                    && (target != from
                        || self.live.with_untracked(|l| l.as_ref().is_some_and(|l| l.matches(&profile))));
                if !reached {
                    ui::toast(Tone::Danger, switch_failed_text(target, &error));
                }
                return;
            }
            None => return,
        };
        if !self.owns(id, ticket) {
            return;
        }
        if gave_up.is_some() || self.value(id) != Some(value) {
            self.fail_row(id, ticket, text.clone());
            self.toast_failure(Some((id, ticket)), text);
        } else {
            self.unexpect(id, ticket);
        }
    }

    /// Start the recovery schedule, or fold the trigger into the one running: it turns stale for
    /// an error-class trigger and takes the owner only if it has none. Never a second timer.
    fn start_recovery(&self, stale: bool, owner: Option<RecoveryOwner>) {
        if self.recovery.with_untracked(|r| r.is_some()) {
            self.recovery.update(|r| {
                if let Some(r) = r {
                    r.stale |= stale;
                    if r.owner.is_none() {
                        r.owner = owner;
                    }
                }
            });
            return;
        }
        let generation = self.recovery_seq.with(|n| {
            *n += 1;
            *n
        });
        self.recovery.set(Some(Recovery { generation, attempt: 0, stale, owner }));
        self.schedule_recovery(generation, 0);
    }

    fn schedule_recovery(&self, generation: u64, attempt: usize) {
        let this = *self;
        Owner::detached().run(move || {
            set_timeout(RECOVERY_BACKOFF[attempt], move || this.recovery_attempt(generation));
        });
    }

    fn recovering(&self, generation: u64) -> Option<usize> {
        self.recovery.with_untracked(|r| r.as_ref().filter(|r| r.generation == generation).map(|r| r.attempt))
    }

    /// One read of the recovery: nothing else is ever sent.
    fn recovery_attempt(&self, generation: u64) {
        if self.recovering(generation).is_none() {
            return;
        }
        let this = *self;
        Owner::detached().run(move || {
            spawn(async move {
                this.take_turn().await;
                let Some(attempt) = this.recovering(generation) else {
                    this.end_busy();
                    return;
                };
                let result = blocking(|| backend().read()).await;
                this.loaded.set(true);
                let error = match result {
                    Ok(Ok(r)) => {
                        this.accept_good(r);
                        None
                    }
                    Ok(Err(e)) => Some(e),
                    Err(e) => Some(DeviceError::Hid(e.to_string())),
                };
                if let (Some(e), Some(_)) = (error, this.recovering(generation)) {
                    if attempt + 1 < RECOVERY_BACKOFF.len() {
                        this.recovery.update(|r| {
                            if let Some(r) = r {
                                r.attempt = attempt + 1;
                            }
                        });
                        this.schedule_recovery(generation, attempt + 1);
                    } else {
                        this.give_up_recovery(e);
                    }
                }
                this.end_busy();
            });
        });
    }

    /// The last attempt failed: the owner fails, and the error shows as a normal read's does.
    fn give_up_recovery(&self, e: DeviceError) {
        let owner = self.recovery.with_untracked(|r| r.as_ref().and_then(|r| r.owner.clone()));
        self.recovery.set(None);
        let text = error_text(&e);
        self.resolve_owner(owner, Some(&text));
        if e == DeviceError::NotFound {
            self.read.set(None);
            self.snapshot.set(None);
        }
        self.note_error(&e);
        self.error.set(Some(e));
    }

    /// Acknowledge persistence before publishing copies or deleting their legacy source.
    fn persist_profiles(&self, profiles: &Profiles) -> Result<(), ProfileStoreError> {
        self.profile_store.with(|store| store.save(profiles))?;
        if self.migration_pending.get_untracked() {
            self.migration_pending.set(false);
            Storage::remove_item(PROFILES_KEY);
        }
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
        let previous = self.profiles.with_untracked(|m| m.get(&key).cloned());
        let p = live.merged_with(previous.as_ref().map(|s| &s.profile));
        if previous.as_ref().is_some_and(|s| s.profile == p && s.source == Source::FromMonitor)
            && !self.migration_pending.get_untracked()
            && !self.backup_save_failed.get_untracked()
        {
            return;
        }
        let mut candidate = self.profiles.with_untracked(Clone::clone);
        candidate.insert(key, StoredProfile { profile: p, source: Source::FromMonitor });
        match self.persist_profiles(&candidate) {
            Ok(()) => {
                self.profiles.set(candidate);
                self.backup_save_failed.set(false);
            }
            Err(error) => {
                let already_failed = self.backup_save_failed.get_untracked();
                self.backup_save_failed.set(true);
                if !already_failed {
                    ui::toast(Tone::Danger, profile_save_error_text(&error));
                }
            }
        }
    }

    /// The connected model and the recognized mode on screen, while established.
    pub fn current_key(&self) -> Option<(ModelId, &'static str)> {
        if !self.established.with(|e| *e) {
            return None;
        }
        self.read.with_untracked(|r| r.as_ref().and_then(|r| r.model.recognized_mode(&r.values).map(|m| (r.model, m))))
    }

    /// Save `copies` as imported in one write (nothing is published unless storage took it),
    /// except the copy of the mode on screen, which becomes an offer or is skipped
    /// ([`SavedCopies`]). With no established monitor, every copy is just saved.
    fn save_copies(&self, copies: Vec<ModeProfile>) -> Result<SavedCopies, PersistFailed> {
        let on_screen = self.current_key().zip(self.current_target());
        let mut out = SavedCopies { saved: 0, current: None, skipped: None };
        let mut candidate = self.profiles.with_untracked(Clone::clone);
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
        if out.saved > 0 {
            if let Err(error) = self.persist_profiles(&candidate) {
                ui::toast(Tone::Danger, profile_save_error_text(&error));
                return Err(PersistFailed);
            }
            self.profiles.set(candidate);
        }
        Ok(out)
    }

    /// The displayed monitor is gone, ambiguous, or in a state no read has confirmed: nothing is
    /// on screen any more for offers, and there are no live settings to compare with. Saved
    /// copies stay; the next successful read establishes the monitor again.
    fn lose_target(&self) {
        self.established.replace(false);
        self.live.set(None);
    }

    /// What a failed device call says about the displayed monitor.
    fn note_error(&self, e: &DeviceError) {
        match e {
            DeviceError::NotFound | DeviceError::MultipleDevices(_) | DeviceError::Unverified(_) => self.lose_target(),
            // The monitor is in HDR now: its settings can't be compared until it is SDR again.
            DeviceError::Refused(Refusal::HdrUnknown) => self.live.set(None),
            _ => {}
        }
    }

    /// The one end of every call that set `busy` (reads, writes, a switch's steps, Panel
    /// Protect). A waiting switch gets the monitor next, without it going idle in between, so a
    /// stream of refreshes can't starve it; otherwise the monitor is free and a refresh asked
    /// for meanwhile runs.
    fn end_busy(&self) {
        if let Some(turn) = self.turn_waiters.with(|w| w.pop_front()) {
            turn.give();
            return;
        }
        self.busy.set(false);
        if self.pending_refresh.replace(false) {
            self.refresh();
        }
    }

    /// Wait until the monitor is free, then hold it (`busy`). Waiters are served in order.
    async fn take_turn(self) {
        if !self.busy.get_untracked() {
            self.busy.set(true);
            return;
        }
        let turn = Rc::new(Turn::default());
        self.turn_waiters.with(|w| w.push_back(turn.clone()));
        WaitTurn(turn).await;
    }

    pub fn refresh(&self) {
        if self.busy.get_untracked() {
            self.pending_refresh.replace(true);
            return;
        }
        self.busy.set(true);
        let this = *self;
        Owner::detached().run(move || {
            spawn(async move {
                let result = blocking(|| backend().read()).await;
                this.loaded.set(true);
                match result {
                    Ok(Ok(r)) => this.accept_good(r),
                    Ok(Err(e)) if this.recovery.with_untracked(|r| r.is_some()) => this.note_error(&e),
                    Ok(Err(e)) if reconnect_class(&e) && this.settled_recently() => {
                        this.note_error(&e);
                        this.start_recovery(true, None);
                    }
                    Ok(Err(e)) => {
                        if e == DeviceError::NotFound {
                            this.read.set(None);
                            this.snapshot.set(None);
                        }
                        this.note_error(&e);
                        this.error.set(Some(e));
                    }
                    Err(e) => this.error.set(Some(DeviceError::Hid(e.to_string()))),
                }
                this.end_busy();
            });
        });
    }

    fn settled_recently(&self) -> bool {
        let now = unix_ms() as u64;
        self.last_settled_ms.with(|t| t.is_some_and(|t| now.saturating_sub(t) < RECENT_WRITE_MS))
    }

    /// Hold the monitor for a write now, or tell the user it is busy (Panel Protect doesn't wait).
    fn try_begin_write(&self) -> bool {
        if self.busy.get_untracked() {
            ui::toast(Tone::Info, t(Key::Communicating));
            return false;
        }
        if let Some(reason) = untracked(|| self.write_block()) {
            ui::toast(Tone::Danger, reason);
            return false;
        }
        self.busy.set(true);
        true
    }

    /// Wait for the monitor's turn (a read in flight finishes first) and hold it for a write;
    /// false (nothing held) when writes are off.
    async fn begin_write(self) -> bool {
        self.begin_unless(|s| s.write_block()).await
    }

    async fn begin_unless(self, block: impl Fn(&Self) -> Option<String>) -> bool {
        self.take_turn().await;
        if let Some(reason) = untracked(|| block(&self)) {
            ui::toast(Tone::Danger, reason);
            self.end_busy();
            return false;
        }
        true
    }

    fn finish_write(
        &self,
        result: Result<Result<WriteOutcome, DeviceError>, String>,
        row: Option<(&'static str, u64)>,
        pinned: Option<&'static str>,
    ) -> Option<Review> {
        let needs = self.settle(result, row, pinned, None);
        self.end_busy();
        needs
    }

    /// `value` is asked for `id`: the controls show it from now on, and a failure shown on the
    /// row is forgotten. The ticket marks the flow that owns it.
    fn expect(&self, id: &'static str, value: i32) -> u64 {
        let ticket = self.ticket_seq.with(|n| {
            *n += 1;
            *n
        });
        batch(|| {
            self.row_errors.update(|m| {
                m.remove(id);
            });
            self.optimistic_owner.with(|m| m.insert(id, ticket));
            self.optimistic.update(|m| {
                m.insert(id, value);
            });
        });
        ticket
    }

    /// What a write of `id` asked for, as the app shows it now.
    fn aim(&self, id: &str) -> WriteAim {
        let pinned = self.current_key().map(|(_, mode)| mode);
        let scoped =
            self.read.with_untracked(|r| r.as_ref().is_some_and(|r| r.model.mode_scoped_settings().contains(&id)));
        let model = self.read.with_untracked(|r| r.as_ref().map(|r| r.model));
        WriteAim { target: self.current_target(), model, mode: pinned.filter(|_| scoped), scoped, pinned }
    }

    /// `ticket` is still the request that owns `id`'s asked value.
    fn owns(&self, id: &str, ticket: u64) -> bool {
        self.optimistic_owner.with(|m| m.get(id) == Some(&ticket))
    }

    /// May request `ticket` of `id`, aimed at `aim`, still be sent now (the monitor is held)? A
    /// newer request owns it silently; a changed monitor or picture mode drops it with a toast.
    fn still_wanted(&self, id: &'static str, ticket: u64, aim: &WriteAim) -> Result<(), Gone> {
        if !self.owns(id, ticket) {
            return Err(Gone::Superseded);
        }
        let now = self.aim(id);
        if now != *aim || (now.scoped && now.mode.is_none()) {
            self.unexpect(id, ticket);
            ui::toast(Tone::Info, t(Key::WriteTargetChanged));
            return Err(Gone::Retargeted);
        }
        Ok(())
    }

    /// The flow `ticket` ends for `id`: the controls show the monitor's value again, unless a
    /// newer request owns it.
    fn unexpect(&self, id: &'static str, ticket: u64) {
        if self.optimistic_owner.with(|m| m.get(id) == Some(&ticket)) {
            self.optimistic_owner.with(|m| m.remove(id));
            self.optimistic.update(|m| {
                m.remove(id);
            });
        }
    }

    /// The end of a write flow: `unexpect`, except for a row whose outcome a recovery still defers.
    fn release(&self, id: &'static str, ticket: u64) {
        let deferred = self.recovery.with_untracked(|r| {
            r.as_ref().is_some_and(
                |r| matches!(&r.owner, Some(RecoveryOwner::Row { id: i, ticket: t, .. }) if *i == id && *t == ticket),
            )
        });
        if !deferred {
            self.unexpect(id, ticket);
        }
    }

    /// The write flow `ticket` of `id` failed with `text`: the row says so in the same update
    /// that takes the asked value back.
    fn fail_row(&self, id: &'static str, ticket: u64, text: String) {
        batch(|| {
            if self.optimistic_owner.with(|m| m.get(id) == Some(&ticket)) {
                self.row_errors.update(|m| {
                    m.insert(id, text);
                });
            }
            self.unexpect(id, ticket);
        });
    }

    /// Take in a write call's outcome (read-back, error toast, the row's value and error); the
    /// plan it needs reviewed (its effects and fingerprint), if that is why it stopped: it asked
    /// for confirmation, or the monitor changed since the last review. Leaves `busy` to the caller.
    ///
    /// `pinned` is the picture mode the flow was asked in. A refusal because the monitor is in
    /// another mode, or a plan made from another mode, stops the flow: the displayed monitor is
    /// forgotten until a fresh read, which is requested.
    fn settle(
        &self,
        result: Result<Result<WriteOutcome, DeviceError>, String>,
        row: Option<(&'static str, u64)>,
        pinned: Option<&'static str>,
        switch: Option<&ModeProfile>,
    ) -> Option<Review> {
        self.writing.set(None);
        self.last_settled_ms.replace(Some(unix_ms() as u64));
        let mut needs = None;
        let failed = |text: String| {
            if let Some((id, ticket)) = row {
                self.fail_row(id, ticket, text);
            }
        };
        match result {
            Ok(Ok(WriteOutcome::Applied(r) | WriteOutcome::NoChange(r))) => batch(|| {
                if let Some((id, ticket)) = row {
                    self.unexpect(id, ticket);
                }
                self.accept_good(r);
            }),
            Ok(Ok(WriteOutcome::Mismatch { read, offsets })) => {
                let text = tf(Key::Mismatch, &[("n", &offsets.len().to_string())]);
                batch(|| {
                    failed(text.clone());
                    self.accept(read);
                });
                self.toast_failure(row, text);
                // The verification failed, so the read-back may have caught the panel mid-change: look again.
                self.start_recovery(false, None);
            }
            Ok(Err(DeviceError::Refused(Refusal::NeedsConfirmation {
                effects,
                change: Some(change),
                from_mode: Some(from_mode),
                fingerprint: Some(fingerprint),
                ..
            })))
            | Ok(Err(DeviceError::Refused(Refusal::PlanChanged { effects, change, from_mode, fingerprint, .. }))) => {
                if pinned == Some(from_mode) {
                    needs = Some(Review { change, effects, from_mode, fingerprint });
                } else {
                    self.mode_changed(failed);
                }
            }
            Ok(Err(DeviceError::Refused(Refusal::ModeChanged { .. }))) => self.mode_changed(failed),
            Ok(Err(e)) if reconnect_class(&e) => {
                self.note_error(&e);
                let owner = match row {
                    Some((id, ticket)) => {
                        self.optimistic.with_untracked(|m| m.get(id).copied()).filter(|_| self.owns(id, ticket)).map(
                            |value| RecoveryOwner::Row {
                                id,
                                ticket,
                                value,
                                text: tf(Key::RowWriteFailed, &[("reason", &error_text(&e))]),
                            },
                        )
                    }
                    None => switch.map(|p| RecoveryOwner::Mode {
                        target: p.mode,
                        from: pinned.unwrap_or(p.mode),
                        profile: p.clone(),
                        error: e.clone(),
                    }),
                };
                self.start_recovery(true, owner);
            }
            Ok(Err(e)) => {
                self.note_error(&e);
                let text = match switch {
                    Some(p) => switch_failed_text(p.mode, &e),
                    None => error_text(&e),
                };
                failed(tf(Key::RowWriteFailed, &[("reason", &error_text(&e))]));
                self.toast_failure(row, text);
            }
            Err(e) => {
                failed(tf(Key::RowWriteFailed, &[("reason", &e)]));
                let text = match switch {
                    Some(p) => switch_failed_text(p.mode, &DeviceError::Hid(e)),
                    None => e,
                };
                self.toast_failure(row, text);
            }
        }
        needs
    }

    /// The monitor is in another picture mode than the flow was asked in: nothing was sent, the
    /// displayed mode can't be trusted until a fresh read, and the flow ends.
    fn mode_changed(&self, failed: impl Fn(String)) {
        self.lose_target();
        self.refresh();
        let text = t(Key::ModeChanged).to_string();
        failed(tf(Key::RowWriteFailed, &[("reason", &text)]));
        ui::toast(Tone::Danger, text);
    }

    /// A failed write's toast. When the row carries the error (a single setting's write), the main
    /// window's row already says it, so only the tray panel shows the toast.
    fn toast_failure(&self, row: Option<(&'static str, u64)>, text: String) {
        if row.is_some() {
            ui::toast_besides_row(Tone::Danger, text);
        } else {
            ui::toast(Tone::Danger, text);
        }
    }

    /// A write (or a mode switch) is under way or queued.
    fn write_in_flight(&self) -> bool {
        self.writing.get_untracked().is_some() || self.switching.with(|s| *s) || self.write_flows.with(|n| *n > 0)
    }

    fn end_flow(&self) {
        self.write_flows.with(|n| *n = n.saturating_sub(1));
    }

    /// Write one setting. Asks first when the change has side effects, pinning the displayed
    /// monitor identity and re-prompting if a concurrent update changed the side effects. The
    /// controls show `value` from now until the flow ends. A second request while a write (or a
    /// mode switch) is under way is dropped with a toast; one made during a read waits for its
    /// turn.
    pub fn set_setting(&self, id: &'static str, value: i32) {
        if self.write_in_flight() {
            ui::toast(Tone::Info, t(Key::Communicating));
            return;
        }
        if let Some(reason) = untracked(|| self.setting_block(id)) {
            ui::toast(Tone::Danger, reason);
            return;
        }
        let aim = self.aim(id);
        let ticket = self.expect(id, value);
        self.write_flows.with(|n| *n += 1);
        let this = *self;
        // Detached from the triggering view so a concurrent DeviceUpdated or page switch
        // never cancels an in-flight write or open confirmation dialog.
        Owner::detached().run(move || {
            spawn(async move {
                if this.begin_unless(|s| s.setting_block(id)).await {
                    this.write_after_begin(id, value, ticket, aim).await;
                }
                this.release(id, ticket);
                this.end_flow();
            });
        });
    }

    /// Several settings, one after another (a color's changed channels): each is planned,
    /// confirmed if it has side effects, sent and verified on its own, exactly as `set_setting`.
    /// Each waits for the monitor rather than giving up when it is busy: the daemon reports
    /// every write (`DeviceUpdated`), and the read that starts makes the monitor busy right as
    /// the next channel is due. Stops at the first that does not complete (writes off, refused,
    /// canceled or failed).
    pub fn set_settings(&self, writes: Vec<(&'static str, i32)>) {
        self.run_settings(writes, None);
    }

    /// Commit only the axes edited since opening, X then Y. Ownership stays per setting:
    /// a later X-only edit must not discard an earlier diagonal edit's pending Y.
    pub fn set_position(&self, ids: [&'static str; 2], from: [i32; 2], to: [i32; 2]) {
        let writes = (0..2).filter(|&i| from[i] != to[i]).map(|i| (ids[i], to[i])).collect::<Vec<_>>();
        if !writes.is_empty() {
            self.run_settings(writes, None);
        }
    }

    /// Commit a color (an RGB triple `ids`) chosen from `from`, the color the user started from:
    /// only the channels that differ between the two are written, decided now, so a read that
    /// lands before the writes run can't add a channel the user didn't touch. A newer commit for
    /// the same control drops this one's channels not yet sent; the newest color wins.
    pub fn set_color(&self, ids: [&'static str; 3], from: [i32; 3], to: [i32; 3]) {
        let writes: Vec<(&'static str, i32)> = (0..3).filter(|&i| from[i] != to[i]).map(|i| (ids[i], to[i])).collect();
        if writes.is_empty() {
            return;
        }
        let seq = self.color_commit_seq.with(|n| {
            *n += 1;
            *n
        });
        self.color_commits.with(|m| m.insert(ids[0], seq));
        self.run_settings(writes, Some((ids[0], seq)));
    }

    /// `set_settings`, optionally as commit `seq` of color control `key` (dropped once a newer
    /// commit of that control exists). Every channel's asked value shows from the request.
    fn run_settings(&self, writes: Vec<(&'static str, i32)>, commit: Option<(&'static str, u64)>) {
        let this = *self;
        let writes: Vec<(&'static str, i32, u64, WriteAim)> = writes
            .into_iter()
            .map(|(id, value)| {
                let aim = this.aim(id);
                (id, value, this.expect(id, value), aim)
            })
            .collect();
        this.write_flows.with(|n| *n += 1);
        Owner::detached().run(move || {
            spawn(async move {
                let superseded =
                    || commit.is_some_and(|(key, seq)| this.color_commits.with(|m| m.get(key) != Some(&seq)));
                for (id, value, ticket, aim) in &writes {
                    let (id, value, ticket) = (*id, *value, *ticket);
                    if superseded() {
                        break;
                    }
                    if !this.owns(id, ticket) {
                        continue;
                    }
                    this.take_turn().await;
                    if superseded() {
                        this.end_busy();
                        break;
                    }
                    if let Some(reason) = untracked(|| this.write_block()) {
                        ui::toast(Tone::Danger, reason);
                        this.end_busy();
                        break;
                    }
                    match this.write_after_begin(id, value, ticket, aim.clone()).await {
                        WriteEnd::Done(true) | WriteEnd::Superseded => {}
                        WriteEnd::Done(false) | WriteEnd::Stopped => break,
                    }
                }
                for &(id, _, ticket, _) in &writes {
                    this.release(id, ticket);
                }
                this.end_flow();
            });
        });
    }

    /// The body of one write once the monitor is held: it sends only if the request still
    /// stands (before the first send, and again once the confirmation's turn is held), to the
    /// monitor it was asked of. The turn is kept from the effects' recheck through the confirmed
    /// send, so no read changes the effects in between.
    async fn write_after_begin(self, id: &'static str, value: i32, ticket: u64, aim: WriteAim) -> WriteEnd {
        if let Err(gone) = self.still_wanted(id, ticket, &aim) {
            self.end_busy();
            return gone.into();
        }
        if untracked(|| self.experimental(id)) {
            return self.experimental_after_begin(id, value, ticket, aim).await;
        }
        let target = aim.target.clone();
        self.writing.set(Some(id));
        let this = self;
        let t1 = target.clone();
        let row = Some((id, ticket));
        let first = blocking(move || noted(format!("set {id} = {value}"), backend().set(t1.as_ref(), id, value, None)))
            .await
            .map_err(|e| e.to_string());
        let ok = matches!(first, Ok(Ok(WriteOutcome::Applied(_) | WriteOutcome::NoChange(_))));
        let Some(mut review) = this.finish_write(first, row, aim.pinned) else {
            return WriteEnd::Done(ok);
        };

        loop {
            let lang = i18n::current();
            let answer = ui::ask(ui::Confirm {
                title: tf(Key::ConfirmSetTitle, &[("label", &setting_label(id, lang))]),
                body: review_body(&review),
                confirm: ("apply", t(Key::Apply).into()),
                destructive: false,
                cancel: ("cancel", t(Key::Cancel).into()),
            })
            .await;
            if answer.as_deref() != Some("apply") || !this.begin_write().await {
                this.unexpect(id, ticket);
                this.refresh();
                return WriteEnd::Stopped;
            }
            if let Err(gone) = this.still_wanted(id, ticket, &aim) {
                this.end_busy();
                return gone.into();
            }
            this.writing.set(Some(id));

            // The daemon sends only the reviewed plan: if the monitor changed since, it sends
            // nothing and returns the new plan, which is asked again.
            let reviewed = Reviewed { fingerprint: review.fingerprint, from_mode: Some(review.from_mode) };
            let t2 = target.clone();
            let second = blocking(move || {
                noted(format!("set {id} = {value}"), backend().set(t2.as_ref(), id, value, Some(&reviewed)))
            })
            .await
            .map_err(|e| e.to_string());
            let ok = matches!(second, Ok(Ok(WriteOutcome::Applied(_) | WriteOutcome::NoChange(_))));
            match this.finish_write(second, row, aim.pinned) {
                Some(new_review) => review = new_review,
                None => return WriteEnd::Done(ok),
            }
        }
    }

    /// `write_after_begin` for a read-only model's experiment. Anything but the expected read-back
    /// turns experimental writes off for the model, so nothing more is sent until the user turns
    /// them on again.
    async fn experimental_after_begin(self, id: &'static str, value: i32, ticket: u64, aim: WriteAim) -> WriteEnd {
        let row = Some((id, ticket));
        let (Some(target), Some(model), Some(mode)) = (aim.target, aim.model, aim.pinned) else {
            self.finish_write(Ok(Err(DeviceError::Refused(Refusal::StartingModeUnknown))), row, None);
            return WriteEnd::Done(false);
        };
        self.writing.set(Some(id));
        let result = blocking(move || {
            noted_experimental(id, value, mode, backend().experimental_set(&target, model, id, value, mode))
        })
        .await
        .map_err(|e| e.to_string());
        let sent = match result {
            Ok(Ok(sent)) => sent,
            other => {
                if matches!(other, Ok(Err(DeviceError::Unverified(_))) | Err(_)) {
                    self.set_experimental(false);
                    ui::toast(Tone::Danger, t(Key::ExperimentalStopped));
                }
                self.finish_write(other.map(|r| r.map(|_| unreachable!("handled above"))), row, Some(mode));
                return WriteEnd::Done(false);
            }
        };
        self.writing.set(None);
        self.last_settled_ms.replace(Some(unix_ms() as u64));
        let ok = sent.write.unexpected.is_empty();
        batch(|| {
            if ok {
                self.unexpect(id, ticket);
            } else {
                self.set_experimental(false);
                let found = sent.write.read_back.filter(|v| *v != value);
                let text = match found {
                    Some(found) => {
                        tf(Key::ExperimentalDiffers, &[("value", &value.to_string()), ("found", &found.to_string())])
                    }
                    None => t(Key::ExperimentalUnexpected).to_string(),
                };
                self.fail_row(id, ticket, text);
                ui::toast(Tone::Danger, t(Key::ExperimentalStopped));
            }
            match sent.read {
                Some(read) => self.accept_good(read),
                None => {
                    self.pending_refresh.replace(true);
                }
            }
        });
        self.end_busy();
        WriteEnd::Done(ok)
    }

    /// Switch picture mode, restoring its stored profile. Always confirmed, pinning the
    /// displayed monitor identity and re-prompting if side effects changed concurrently.
    pub fn switch_mode(&self, mode: &'static str) {
        let Some(model) = self.model() else { return };
        // Switching applies the mode's saved copy; a mode with none ("Not saved") can't be
        // switched to (no mode-only write exists).
        if self.profile(model, mode).is_none() {
            ui::toast(Tone::Info, t(Key::ModeNotSavedHint));
            return;
        }
        let Some((_, from_mode)) = self.current_key() else {
            ui::toast(Tone::Danger, t(Key::ModeChanged));
            return;
        };
        self.start_switch(SwitchRequest::Saved(mode, self.current_target(), from_mode));
    }

    /// Apply an import's or restore's copy of the mode on screen ("Apply now?" answered yes):
    /// the same confirmed `plan_switch_mode` flow as [`Store::switch_mode`], refused (nothing
    /// sent) unless the same monitor still shows the same mode, with the HDR reports agreeing.
    pub fn apply_offer(&self, offer: ApplyOffer) {
        self.start_switch(SwitchRequest::Offer(offer));
    }

    /// One switch at a time: it owns the flow from here to its end. Another request meanwhile is
    /// refused with a toast.
    fn start_switch(&self, req: SwitchRequest) {
        if self.switching.replace(true) {
            ui::toast(Tone::Info, t(Key::AlreadySwitching));
            return;
        }
        let this = *self;
        Owner::detached().run(move || {
            spawn(async move {
                this.run_switch(req).await;
                this.switching.replace(false);
            });
        });
    }

    /// The profile and pinned monitor a switch request applies now, or `None` (with a toast)
    /// when it can't: writes are off (cleaning, no monitor), the saved copy is gone, or an
    /// offer no longer matches the monitor and mode it was made for.
    fn switch_preconditions(&self, req: &SwitchRequest) -> Option<(ModeProfile, Option<DeviceTarget>)> {
        if let Some(reason) = untracked(|| self.write_block()) {
            ui::toast(Tone::Danger, reason);
            return None;
        }
        match req {
            SwitchRequest::Saved(mode, asked_on, _) => {
                if self.current_target() != *asked_on {
                    ui::toast(Tone::Danger, t(Key::WriteTargetChanged));
                    return None;
                }
                let model = untracked(|| self.model())?;
                let Some(saved) = untracked(|| self.profile(model, mode)) else {
                    ui::toast(Tone::Info, t(Key::ModeNotSavedHint));
                    return None;
                };
                Some((saved.profile, asked_on.clone()))
            }
            SwitchRequest::Offer(o) => {
                let same = self.current_target().as_ref() == Some(&o.target)
                    && self.current_key() == Some((o.profile.model, o.mode))
                    && self.read.with_untracked(|r| {
                        r.as_ref().is_some_and(|r| r.model.hdr_from_status(&r.status) == Ok(r.hdr) && r.hdr.is_some())
                    });
                if !same {
                    ui::toast(Tone::Danger, t(Key::OfferStale));
                    return None;
                }
                Some((o.profile.clone(), Some(o.target.clone())))
            }
        }
    }

    /// A switch: plan, confirm, send. It waits for the monitor whenever it is busy (when asked
    /// and after the confirmation) instead of giving up, then checks again what it applies and
    /// to which monitor; changed effects are asked again. Every step ends through `end_busy`.
    async fn run_switch(self, req: SwitchRequest) {
        self.take_turn().await;
        let Some((mut profile, mut target)) = self.switch_preconditions(&req) else {
            self.end_busy();
            return;
        };
        let mode = profile.mode;
        let from_mode = self.starting_mode(&req);
        self.writing.set(Some("mode"));
        let (p1, t1) = (profile.clone(), target.clone());
        let first =
            blocking(move || noted(format!("switch to mode {mode}"), backend().switch_mode(t1.as_ref(), &p1, None)))
                .await
                .map_err(|e| e.to_string());
        let reviewed = self.settle(first, None, Some(from_mode), Some(&profile));
        self.end_busy();
        let Some(mut review) = reviewed else { return };
        let mut prompt_required = matches!(req, SwitchRequest::Offer(_))
            || self.prefs.with_untracked(|p| p.confirm_mode_switch)
            || has_risky_effects(profile.model, &review.effects);
        let mut retry = false;

        loop {
            if prompt_required {
                let allow_remember = !retry
                    && matches!(req, SwitchRequest::Saved(..))
                    && !has_risky_effects(profile.model, &review.effects)
                    && self.prefs.with_untracked(|p| p.confirm_mode_switch);
                let lang = i18n::current();
                let title = tf(
                    if review.effects.is_empty() { Key::ConfirmModeTitleOnly } else { Key::ConfirmModeTitle },
                    &[("mode", &i18n::mode_label(mode, lang)), ("n", &review.effects.len().to_string())],
                );
                let answer = if allow_remember {
                    let (answer, _) = ui::show_choices(ChoiceDialog {
                        title,
                        body: review_body(&review),
                        actions: vec![
                            ("apply", t(Key::Apply).into()),
                            ("apply_always", t(Key::ApplyDontAskAgain).into()),
                        ],
                        cancel: ("cancel", t(Key::Cancel).into()),
                    });
                    answer.await.ok().and_then(|r| r.action)
                } else {
                    ui::ask(ui::Confirm {
                        title,
                        body: review_body(&review),
                        confirm: ("apply", t(Key::Apply).into()),
                        destructive: false,
                        cancel: ("cancel", t(Key::Cancel).into()),
                    })
                    .await
                };
                match answer.as_deref() {
                    Some("apply_always") if allow_remember => self.update_prefs(|p| p.confirm_mode_switch = false),
                    Some("apply") => {}
                    _ => {
                        self.refresh();
                        return;
                    }
                }
            }
            // Wait for any call in flight (a focus refresh, say), then check again.
            self.take_turn().await;
            let Some((now_profile, now_target)) = self.switch_preconditions(&req) else {
                self.end_busy();
                return;
            };
            self.writing.set(Some("mode"));
            (profile, target) = (now_profile, now_target);
            // The daemon sends only the reviewed plan, from the mode it was reviewed in: if the
            // monitor or the copy changed meanwhile it sends nothing and the new plan is asked.
            let reviewed = Reviewed { fingerprint: review.fingerprint, from_mode: Some(from_mode) };
            let (p2, t2) = (profile.clone(), target.clone());
            let second = blocking(move || {
                noted(format!("switch to mode {mode}"), backend().switch_mode(t2.as_ref(), &p2, Some(&reviewed)))
            })
            .await
            .map_err(|e| e.to_string());
            let again = self.settle(second, None, Some(from_mode), Some(&profile));
            self.end_busy();
            match again {
                Some(new_review) => {
                    review = new_review;
                    prompt_required = true;
                    retry = true;
                }
                None => return,
            }
        }
    }

    /// The picture mode a switch request starts from: the offer's own mode (it applies in
    /// place), or the mode on screen when a saved copy was asked for. Fixed at the request, never
    /// recomputed from later reads.
    fn starting_mode(&self, req: &SwitchRequest) -> &'static str {
        match req {
            SwitchRequest::Offer(o) => o.mode,
            SwitchRequest::Saved(_, _, from_mode) => from_mode,
        }
    }

    /// Ask, then start the short Panel Protect maintenance on the pinned displayed monitor.
    pub fn start_cleaning(&self) {
        let target = self.current_target();
        let this = *self;
        Owner::detached().run(move || {
            spawn(async move {
                let answer = ui::ask(ui::Confirm {
                    title: t(Key::CleanTitle).into(),
                    body: t(Key::CleanBody).into(),
                    confirm: ("start", t(Key::CleanStart).into()),
                    destructive: false,
                    cancel: ("cancel", t(Key::Cancel).into()),
                })
                .await;
                if answer.as_deref() == Some("start") {
                    this.run_cleaning(target).await;
                }
            });
        });
    }

    /// The displayed monitor's identity, tracked: what the tray's inline confirmation is armed for.
    pub fn displayed_target(&self) -> Option<DeviceTarget> {
        self.read.with(|r| r.as_ref().map(DeviceRead::target))
    }

    /// Start Panel Protect without asking: for the tray's own inline confirmation (a native
    /// sheet of the popup would close with it). `armed_for` is the monitor shown when the user
    /// armed it; if another one is shown now, nothing is sent.
    pub fn start_cleaning_confirmed(&self, armed_for: DeviceTarget) {
        if self.current_target().as_ref() != Some(&armed_for) {
            ui::toast(Tone::Danger, t(Key::WriteTargetChanged));
            return;
        }
        let this = *self;
        Owner::detached().run(move || {
            spawn(async move { this.run_cleaning(Some(armed_for)).await });
        });
    }

    async fn run_cleaning(self, target: Option<DeviceTarget>) {
        if !self.try_begin_write() {
            return;
        }
        let result = blocking(move || {
            noted_command("start Panel Protect".into(), backend().panel_protect(target.as_ref()), |()| "sent")
        })
        .await;
        match result {
            Ok(Ok(())) => {
                let now = unix_ms() as u64;
                self.update_usage(|u| usage::mark_cleaned(u, now));
                self.cleaning_until.set(Some(now + CLEANING_MS));
                ui::toast(Tone::Success, t(Key::CleanStarted));
            }
            Ok(Err(e)) => {
                self.note_error(&e);
                ui::toast(Tone::Danger, error_text(&e));
            }
            Err(e) => ui::toast(Tone::Danger, e.to_string()),
        }
        self.end_busy();
    }

    /// The user says the screen is back.
    pub fn end_cleaning(&self) {
        self.cleaning_until.set(None);
        self.refresh();
    }

    // ---- profiles ----------------------------------------------------------------------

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

    // ---- usage -------------------------------------------------------------------------

    fn update_usage(&self, f: impl FnOnce(&mut Usage)) {
        let Some(model) = untracked(|| self.model()) else { return };
        self.update_usage_for_model(model, f);
    }

    fn update_usage_for_model(&self, model: ModelId, f: impl FnOnce(&mut Usage)) {
        self.usage.update(|u| f(u.entry(model.info().key.to_string()).or_default()));
        save(USAGE_KEY, &self.usage.get_untracked());
    }

    pub fn persist_all(&self) {
        save(USAGE_KEY, &self.usage.get_untracked());
    }

    /// Once a minute: count usage, expire cleaning, and refresh even while hidden.
    pub fn minute(&self) {
        self.now_ms.set(unix_ms() as u64);
        let ok = self.ok_this_minute.replace(false);
        if let Some(info) = untracked(|| self.info()) {
            self.usage.update(|u| usage::tick(u.entry(info.key.to_string()).or_default(), ok, 60));
            let n = self.ticks.with(|t| {
                *t += 1;
                *t
            });
            if n.is_multiple_of(5) {
                save(USAGE_KEY, &self.usage.get_untracked());
            }
        }
        if self.cleaning_until.get_untracked().is_some_and(|u| u <= self.now_ms.get_untracked()) {
            self.cleaning_until.set(None);
        }
        self.refresh();
    }
}

/// Start the store's background work: first read, daemon event pump, notification press pump,
/// silent startup permission check for persisted reminder opt-in, minute ticks, and quit cleanup.
pub fn start() {
    // A primary app startup may update a stale managed copy, never repoint a Unix symlink.
    // Keep both the status check and filesystem work off the UI thread, with no toast.
    if !crate::device::is_demo_mode() {
        spawn(async {
            let result = blocking(crate::cli_install::maybe_silent_update_on_startup).await;
            if let Err(err) = result {
                log::warn!("managed moncontrol CLI startup check failed: {err:?}");
            }
        });
    }
    start_preview();
}

/// Start store flows for isolated previews, without changing the user's CLI installation.
/// Previews deliberately do not claim the app endpoint or perform app-launch maintenance.
pub(crate) fn start_preview() {
    let s = store();
    // Initialize surface-wide state before mounting any localized window content.
    Owner::detached().run(|| {
        s.apply_language();
        s.refresh();
    });

    effect(move || {
        let visible = s.visible_windows.with(|windows| !windows.is_empty());
        let mode =
            if should_watch_actively(visible, lifecycle(), os()) { WatchMode::Active } else { WatchMode::Background };
        s.sync_watch_mode(mode);
    });
    let topology = stored(None);
    effect(move || {
        let signature = display_topology_signature(&displays());
        let previous = topology.replace(Some(signature.clone()));
        if previous.is_some_and(|previous| previous != signature) {
            s.trigger_probe();
        }
    });
    let wake = stored(None);
    effect(move || {
        let count = wake_count();
        if wake.replace(Some(count)).is_some_and(|previous| previous != count) {
            s.trigger_probe();
            if s.desired_watch_mode.with(|mode| *mode) == WatchMode::Active {
                s.refresh_if_idle();
            }
        }
    });

    // Daemon event pump (CLI writes -> instant UI refresh; reminder due/cleared events).
    let event_dev = backend();
    spawn(async move {
        loop {
            let dev = event_dev.clone();
            let ev = match blocking(move || dev.next_event()).await {
                Ok(Some(ev)) => ev,
                _ => break,
            };
            s.handle_daemon_event(ev);
        }
    });

    // OS notification press pump: focuses the app and opens the native choice dialog.
    // Never transmits Execute directly on notification click; ignores stale/cross-session/unknown ids.
    spawn(async move {
        while let Some(pressed_id) = notifications::next_press().await {
            let Some(id) = parse_reminder_notification_id(&pressed_id) else {
                continue;
            };
            if s.pending_reminders.with_untracked(|list| list.iter().any(|p| p.id == id)) {
                crate::show_main_window();
                s.open_reminder_dialog(id);
            }
        }
    });

    // If the user previously opted in, silently check IPC ownership and notification permission
    // without prompting. Only enable polling if still owner + Granted + user hasn't toggled off;
    // otherwise reset persisted preference to false.
    if s.prefs.with_untracked(|p| p.panel_reminders) {
        let startup_gen = s.reminder_toggle_gen.with(|g| *g);
        let init_dev = backend();
        spawn(async move {
            let dev_owner = init_dev.clone();
            let is_owner = blocking(move || dev_owner.is_ipc_owner()).await.unwrap_or(false);
            if s.reminder_toggle_gen.with(|g| *g) != startup_gen || !s.desired_reminders.with(|d| *d) {
                return;
            }
            if !is_owner {
                s.desired_reminders.replace(false);
                s.update_prefs(|p| p.panel_reminders = false);
                return;
            }

            let perm = notifications::permission().await;
            if s.reminder_toggle_gen.with(|g| *g) != startup_gen || !s.desired_reminders.with(|d| *d) {
                return;
            }
            if perm == NotificationPermission::Granted {
                let dev_enable = init_dev.clone();
                let res = blocking(move || dev_enable.set_reminders_enabled(true)).await;
                if s.reminder_toggle_gen.with(|g| *g) != startup_gen || !s.desired_reminders.with(|d| *d) {
                    if !s.desired_reminders.with(|d| *d) {
                        let dev_disable = init_dev.clone();
                        let _ = blocking(move || dev_disable.set_reminders_enabled(false)).await;
                    }
                    return;
                }
                if !matches!(res, Ok(Ok(()))) {
                    s.desired_reminders.replace(false);
                    s.update_prefs(|p| p.panel_reminders = false);
                }
            } else {
                s.desired_reminders.replace(false);
                s.update_prefs(|p| p.panel_reminders = false);
            }
        });
    }

    set_interval(std::time::Duration::from_secs(60), move || s.minute());

    let quit_dev = backend();
    nsh_core::element::desktop::on_app_quit(move || {
        s.persist_all();
        let dev = quit_dev.clone();
        async move {
            let _ = blocking(move || {
                let _ = dev.set_watch_mode(WatchMode::Off);
                let _ = dev.set_reminders_enabled(false);
                notifications::shutdown();
                dev.shutdown();
            })
            .await;
        }
    });
}
