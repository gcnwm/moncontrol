//! The app's one store (`global::<Store>()`): the latest device read, preferences, usage,
//! stored mode profiles, and opt-in Panel Protect reminder state. Signals are private; screens
//! call the methods.
//!
//! Device calls run in `blocking(..)` and write back on the engine thread. While one is in
//! flight a refresh is only remembered (`pending_refresh`) and a write is refused with a toast;
//! a mode switch (one at a time) waits for it instead and then goes first (`end_busy`).

mod preferences;
mod profiles;
mod reads;
mod reminders;
mod usage;
mod writes;
use reads::{Recovery, RecoveryOwner, reconnect_class};
pub use reads::{display_topology_signature, should_watch_actively};
use writes::Turn;

pub use preferences::PREFS_KEY;
use preferences::Preferences;
use reminders::ReminderState;
use usage::UsageState;

use profiles::ProfileState;
pub use profiles::{ApplyOffer, ModeSync, PersistFailed, SavedCopies};

use crate::device::{DeviceError, DeviceRead, DeviceTarget, WriteOutcome, backend};
use crate::diagnostics::{noted, noted_command};
use crate::i18n::{self, Key, Lang, setting_label, t, tf};
use crate::notifications::{self, Notification, NotificationPermission};
use crate::prefs::Prefs;
pub use crate::profile_store::{Profiles, Source, StoredProfile};
use crate::ui::{self, ChoiceDialog, Tone};
use crate::usage::Usage;
use moncontrol_daemon::{DaemonEvent, PendingReminder, ReminderClearReason, WatchMode};
use moncontrol_protocol::catalog::Risk;
use moncontrol_protocol::model::{ModelId, Snapshot};
use moncontrol_protocol::plan::{Change, Effect, PlanFingerprint, Refusal, Reviewed};
use moncontrol_protocol::profiles::ModeProfile;
use moncontrol_protocol::reminder::{ReminderEvent, ReminderReply};
use moncontrol_protocol::{ModelInfo, SettingView};
use nsh_core::desktop::Display;
use nsh_core::element::DialogCloser;
use nsh_core::element::desktop::{WindowRef, displays};
use nsh_core::platform::{Lifecycle, Os};
use nsh_core::prelude::*;
use nsh_core::storage::{Storage, StorageFull};
use nsh_core::time::unix_ms;
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::future::Future;
use std::pin::Pin;
use std::rc::Rc;
use std::sync::OnceLock;
use std::task::{Context as TaskContext, Poll, Waker};

const REMINDER_NOTIF_PREFIX: &str = "panel-reminder:";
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
    copies: ProfileState,
    /// The displayed monitor and its mode are known: a read succeeded and nothing since said
    /// the monitor is gone, ambiguous or in an unknown state ([`Store::lose_target`]).
    established: Stored<bool>,
    /// A mode switch owns the switch flow, from its request to its completion (single flight).
    switching: Stored<bool>,
    /// Flows waiting for the monitor (a switch, a color's channel writes), first come first
    /// served: each end of a busy call hands the monitor to the first of them.
    turn_waiters: Stored<VecDeque<Rc<Turn>>>,
    /// The latest commit of each color control (keyed by its first channel id): an older
    /// commit's channels not yet sent are dropped once a newer one exists.
    color_commits: Stored<BTreeMap<&'static str, u64>>,
    color_commit_seq: Stored<u64>,
    prefs: Preferences,
    usage: UsageState,
    now_ms: Signal<u64>,
    reminders: ReminderState,
    reminder_dialog_open: Stored<Option<OpenReminderDialog>>,
    read_revision: Stored<u64>,
    pending_refresh: Stored<bool>,
    recovery: Signal<Option<Recovery>>,
    recovery_seq: Stored<u64>,
    /// When the last write or switch outcome settled.
    last_settled_ms: Stored<Option<u64>>,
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
        let prefs = Preferences::load();
        let initial_reminders = prefs.reminders_untracked();
        let copies = ProfileState::load();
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
            copies,
            established: stored(false),
            switching: stored(false),
            turn_waiters: stored(VecDeque::new()),
            color_commits: stored(BTreeMap::new()),
            color_commit_seq: stored(0),
            prefs,
            usage: UsageState::load(),
            now_ms: signal(unix_ms() as u64),
            reminders: ReminderState::new(initial_reminders),
            reminder_dialog_open: stored(None),
            read_revision: stored(0),
            pending_refresh: stored(false),
            recovery: signal(None),
            recovery_seq: stored(0),
            last_settled_ms: stored(None),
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
fn save<T: serde::Serialize>(key: &str, value: &T) -> Result<(), StorageFull> {
    let text = serde_json::to_string(value).expect("serializable state");
    Storage::set_item(key, text).inspect_err(|error| log::warn!("saving {key}: {error:?}"))
}

fn report_save(result: Result<(), StorageFull>) {
    if result.is_err() {
        ui::toast(Tone::Danger, t(Key::SaveFailed));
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
    // ---- reads -------------------------------------------------------------------------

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
        self.prefs.keep_running()
    }
    pub fn panel_reminders_enabled(&self) -> bool {
        self.prefs.reminders()
    }
    pub fn pending_reminders(&self) -> Vec<PendingReminder> {
        self.reminders.pending()
    }
    pub fn current_target(&self) -> Option<DeviceTarget> {
        self.read.with_untracked(|r| r.as_ref().map(DeviceRead::target))
    }
    pub fn usage(&self) -> Option<Usage> {
        Some(self.usage.get(self.info()?.key))
    }
    pub fn now_ms(&self) -> u64 {
        self.now_ms.get()
    }
    /// Why writes are off right now, if they are.
    pub fn write_block(&self) -> Option<String> {
        if self.read.with(|r| r.is_none()) {
            return Some(t(Key::NotConnected).into());
        }
        if self.read_only_model() {
            return Some(t(Key::ReadOnlyModel).into());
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
        report_save(self.prefs.update(f));
    }

    pub(crate) fn save_prefs(&self) {
        report_save(self.prefs.save());
    }

    pub fn apply_language(&self) {
        self.prefs.apply_language();
    }

    // ---- Panel Protect reminders -------------------------------------------------------

    /// Close any active OS notification and open reminder dialog for `id`, and remove `id` from
    /// `pending_reminders`. Setting `suppressed` before calling `closer.close()` guarantees
    /// the dialog's await continuation treats the close as already handled (zero sends).
    fn clear_reminder_ui(&self, id: u64) {
        self.reminders.clear(id);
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
        for id in self.reminders.ids() {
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
    /// the new intent, persists `panel_reminders = false`, clears reminder UI,
    /// and disables daemon polling. Any in-flight enable re-checks the generation counter and
    /// the current intent before and after awaiting permission and enabling the daemon.
    pub fn set_panel_reminders(&self, enabled: bool) {
        let toggle_gen = self.reminders.toggle(enabled);
        let this = *self;

        if !enabled {
            this.update_prefs(|p| p.panel_reminders = false);
            this.clear_all_reminder_ui();
            Owner::detached().run(move || {
                spawn(async move {
                    let res = blocking(|| backend().set_reminders_enabled(false)).await;
                    if this.reminders.generation() != toggle_gen {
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
                if !this.reminders.still_enabling(toggle_gen) {
                    return;
                }
                if !is_owner {
                    this.reminders.enable_failed();
                    this.update_prefs(|p| p.panel_reminders = false);
                    ui::toast(Tone::Info, t(Key::ReminderNeedsExclusiveOwner));
                    return;
                }

                let perm = notifications::request_permission().await;
                if !this.reminders.still_enabling(toggle_gen) {
                    return;
                }
                match perm {
                    NotificationPermission::Granted => {
                        this.update_prefs(|p| p.panel_reminders = true);
                        let res = blocking(|| backend().set_reminders_enabled(true)).await;
                        // If the user turned reminders off while `set_reminders_enabled(true)` was
                        // in flight, force-disable again so Off wins regardless of worker ordering.
                        if !this.reminders.still_enabling(toggle_gen) {
                            if !this.reminders.desired() {
                                let _ = blocking(|| backend().set_reminders_enabled(false)).await;
                            }
                            return;
                        }
                        match res {
                            Ok(Ok(())) => {}
                            Ok(Err(e)) => {
                                this.reminders.enable_failed();
                                this.update_prefs(|p| p.panel_reminders = false);
                                ui::toast(Tone::Danger, error_text(&e));
                            }
                            Err(e) => {
                                this.reminders.enable_failed();
                                this.update_prefs(|p| p.panel_reminders = false);
                                ui::toast(Tone::Danger, e.to_string());
                            }
                        }
                    }
                    NotificationPermission::Denied => {
                        this.reminders.enable_failed();
                        this.update_prefs(|p| p.panel_reminders = false);
                        ui::toast(Tone::Info, t(Key::ReminderPermissionDenied));
                    }
                    NotificationPermission::Unavailable | NotificationPermission::Default => {
                        this.reminders.enable_failed();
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
        let Some(pending) = self.reminders.find(id) else {
            return;
        };
        if self.reminders.replying(id) {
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
                let Some(still_pending) = this.reminders.find(id) else {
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
                if !this.reminders.begin_reply(id) {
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
                this.reminders.finish_reply(id);

                match res {
                    Ok(Ok(accepted)) => {
                        this.clear_reminder_ui(id);
                        match reply {
                            ReminderReply::Execute => {
                                if accepted {
                                    let now = unix_ms() as u64;
                                    this.now_ms.set(now);
                                    report_save(this.usage.mark_cleaned(model, now));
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
                let (title, body) = reminder_copy(pending.event, i18n::current());
                let product = self.reminder_product_for_path(&pending.device_path);
                let monitor_label = reminder_monitor_label(&pending, product.as_deref());
                let full_body = format!("{monitor_label}\n{body}");
                if !self.reminders.enqueue(pending) {
                    return;
                }

                let this = *self;
                Owner::detached().run(move || {
                    spawn(async move {
                        let notif = Notification::new(reminder_notification_id(id), title, full_body);
                        let shown = notifications::show(notif).await;
                        log::info!("panel protect OS notification: id={id}, shown={shown}");
                        let still_active = this.reminders.contains(id);
                        if shown {
                            if !still_active {
                                notifications::close(reminder_notification_id(id));
                            }
                            return;
                        }
                        // OS notification delivery failed at runtime:
                        // 1. Stop future polling immediately so subsequent reminders return to the monitor's OSD.
                        this.reminders.toggle(false);
                        this.update_prefs(|p| p.panel_reminders = false);
                        let _ = blocking(|| backend().pause_reminder_polling()).await;
                        ui::toast(Tone::Danger, t(Key::ReminderDeliveryFailed));
                        // 2. Open the native decision dialog immediately so this already-consumed event is not lost.
                        let still_active_now = this.reminders.contains(id);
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
                    && self.reminders.find(id).is_some_and(|p| Some(&p.device_path) == displayed_path.as_ref());
                if gone {
                    self.lose_target();
                }
                self.clear_reminder_ui(id);
            }
        }
    }

    // ---- device ------------------------------------------------------------------------

    /// A recovery ended: the owner row shows the device's value (and says so when it isn't the
    /// asked one), or fails when `gave_up` carries the error text.
    fn resolve_owner(&self, owner: Option<RecoveryOwner>, gave_up: Option<&str>) {
        let (id, ticket, value, text) = match owner {
            Some(RecoveryOwner::Row { id, ticket, value, text }) => (id, ticket, value, text),
            Some(RecoveryOwner::Mode { target, from, profile, error }) => {
                let reached = gave_up.is_none()
                    && self.mode() == Some(target)
                    && (target != from || self.copies.matches_live(&profile));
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

    /// Hold the monitor for a write now, or tell the user it is busy (Panel Protect doesn't wait).
    fn try_begin_write(&self) -> bool {
        if self.busy.get_untracked() {
            ui::toast(Tone::Info, t(Key::Communicating));
            return false;
        }
        if !self.check_write_allowed() {
            return false;
        }
        self.try_hold_monitor()
    }

    fn check_write_allowed(&self) -> bool {
        if let Some(reason) = untracked(|| self.write_block()) {
            ui::toast(Tone::Danger, reason);
            return false;
        }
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
        self.write_settled();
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
        if let Some(reason) = untracked(|| self.write_block()) {
            ui::toast(Tone::Danger, reason);
            return;
        }
        let aim = self.aim(id);
        let ticket = self.expect(id, value);
        self.start_flow();
        let this = *self;
        // Detached from the triggering view so a concurrent DeviceUpdated or page switch
        // never cancels an in-flight write or open confirmation dialog.
        Owner::detached().run(move || {
            spawn(async move {
                if this.begin_unless(|s| s.write_block()).await {
                    this.write_after_begin(id, value, ticket, aim).await;
                }
                this.release(id, ticket);
                this.end_flow();
            });
        });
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

    fn start_switch(&self, req: SwitchRequest) {
        if !self.try_start_switch(req) {
            ui::toast(Tone::Info, t(Key::AlreadySwitching));
        }
    }
    async fn confirm_setting(id: &'static str, review: &Review) -> bool {
        let lang = i18n::current();
        let answer = ui::ask(ui::Confirm {
            title: tf(Key::ConfirmSetTitle, &[("label", &setting_label(id, lang))]),
            body: review_body(review),
            confirm: ("apply", t(Key::Apply).into()),
            destructive: false,
            cancel: ("cancel", t(Key::Cancel).into()),
        })
        .await;

        answer.as_deref() == Some("apply")
    }
    async fn confirm_switch(&self, mode: &'static str, review: &Review, allow_remember: bool) -> bool {
        let lang = i18n::current();
        let title = tf(
            if review.effects.is_empty() { Key::ConfirmModeTitleOnly } else { Key::ConfirmModeTitle },
            &[("mode", &i18n::mode_label(mode, lang)), ("n", &review.effects.len().to_string())],
        );
        let answer = if allow_remember {
            let (answer, _) = ui::show_choices(ChoiceDialog {
                title,
                body: review_body(review),
                actions: vec![("apply", t(Key::Apply).into()), ("apply_always", t(Key::ApplyDontAskAgain).into())],
                cancel: ("cancel", t(Key::Cancel).into()),
            });
            answer.await.ok().and_then(|r| r.action)
        } else {
            ui::ask(ui::Confirm {
                title,
                body: review_body(review),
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
                return false;
            }
        }

        true
    }
    /// The profile and pinned monitor a switch request applies now, or `None` (with a toast)
    /// when it can't: writes are off (no monitor, a read-only model), the saved copy is gone, or an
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
                if let Some(model) = untracked(|| self.model()) {
                    report_save(self.usage.mark_cleaned(model, now));
                }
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

    // ---- usage -------------------------------------------------------------------------

    pub fn persist_all(&self) {
        report_save(self.usage.save());
    }

    /// Once a minute: count usage and refresh even while hidden.
    pub fn minute(&self) {
        self.now_ms.set(unix_ms() as u64);
        report_save(self.usage.minute(untracked(|| self.info())));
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

    s.watch();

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
            if s.reminders.contains(id) {
                crate::show_main_window();
                s.open_reminder_dialog(id);
            }
        }
    });

    // If the user previously opted in, silently check IPC ownership and notification permission
    // without prompting. Only enable polling if still owner + Granted + user hasn't toggled off;
    // otherwise reset persisted preference to false.
    if s.prefs.reminders_untracked() {
        let startup_gen = s.reminders.generation();
        let init_dev = backend();
        spawn(async move {
            let dev_owner = init_dev.clone();
            let is_owner = blocking(move || dev_owner.is_ipc_owner()).await.unwrap_or(false);
            if !s.reminders.still_enabling(startup_gen) {
                return;
            }
            if !is_owner {
                s.reminders.enable_failed();
                s.update_prefs(|p| p.panel_reminders = false);
                return;
            }

            let perm = notifications::permission().await;
            if !s.reminders.still_enabling(startup_gen) {
                return;
            }
            if perm == NotificationPermission::Granted {
                let dev_enable = init_dev.clone();
                let res = blocking(move || dev_enable.set_reminders_enabled(true)).await;
                if !s.reminders.still_enabling(startup_gen) {
                    if !s.reminders.desired() {
                        let dev_disable = init_dev.clone();
                        let _ = blocking(move || dev_disable.set_reminders_enabled(false)).await;
                    }
                    return;
                }
                if !matches!(res, Ok(Ok(()))) {
                    s.reminders.enable_failed();
                    s.update_prefs(|p| p.panel_reminders = false);
                }
            } else {
                s.reminders.enable_failed();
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
