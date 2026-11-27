//! The app's one store (`global::<Store>()`): the latest device read, preferences, usage,
//! stored mode profiles, and opt-in Panel Protect reminder state. Signals are private; screens
//! call the methods.
//!
//! Device calls run in `blocking(..)` and write back on the engine thread. While one is in
//! flight a refresh is only remembered (`pending_refresh`) and a write is refused with a toast.

use crate::device::{backend, DeviceError, DeviceRead, DeviceTarget, WriteOutcome};
use crate::i18n::{self, setting_label, t, tf, Key, Lang};
use crate::notifications::{self, Notification, NotificationPermission};
use crate::prefs::Prefs;
use crate::ui::{self, ChoiceDialog, Tone};
use crate::usage::{self, Usage};
use moncontrol_daemon::{DaemonEvent, PendingReminder};
use moncontrol_protocol::model::{ModelId, Snapshot};
use moncontrol_protocol::plan::{Effect, Refusal};
use moncontrol_protocol::profiles::{ImportedProfile, ModeProfile};
use moncontrol_protocol::reminder::{ReminderEvent, ReminderReply};
use moncontrol_protocol::{ModelInfo, SettingView};
use nsh_core::element::DialogCloser;
use nsh_core::prelude::*;
use nsh_core::storage::Storage;
use nsh_core::time::unix_ms;
use std::cell::Cell;
use std::collections::{BTreeMap, HashSet};
use std::rc::Rc;
use std::sync::OnceLock;

pub const PREFS_KEY: &str = "prefs_v1";
const USAGE_KEY: &str = "usage_v1";
const PROFILES_KEY: &str = "mode_profiles_v1";
const REMINDER_NOTIF_PREFIX: &str = "panel-reminder:";

/// How long the controls stay locked after Panel Protect starts.
pub const CLEANING_MS: u64 = 10 * 60 * 1000;

/// Where a stored mode profile came from.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Source {
    Imported,
    FromMonitor,
}

#[derive(Clone, Debug, PartialEq)]
pub struct StoredProfile {
    pub profile: ModeProfile,
    pub source: Source,
}

pub type Profiles = BTreeMap<(ModelId, &'static str), StoredProfile>;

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
    error: Signal<Option<DeviceError>>,
    profiles: Signal<Profiles>,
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
    /// A stable read succeeded since the last minute tick.
    ok_this_minute: Stored<bool>,
    ticks: Stored<u32>,
}

impl Store {
    fn new() -> Self {
        let _ = Storage::remove_item("exposure_v1");
        let prefs = load::<Prefs>(PREFS_KEY).unwrap_or_default();
        let initial_reminders = prefs.panel_reminders;
        // `[{"profile": ModeProfile::to_json, "source": "imported" | "monitor"}]`
        let profiles = load::<Vec<serde_json::Value>>(PROFILES_KEY)
            .unwrap_or_default()
            .iter()
            .filter_map(|v| match ModeProfile::from_json(&v["profile"]) {
                Ok(p) => {
                    let source = if v["source"] == "monitor" { Source::FromMonitor } else { Source::Imported };
                    Some(((p.model, p.mode), StoredProfile { profile: p, source }))
                }
                Err(e) => {
                    log::warn!("dropping stored profile: {e}");
                    None
                }
            })
            .collect();
        Store {
            read: signal(None),
            snapshot: signal(None),
            loaded: signal(false),
            busy: signal(false),
            writing: signal(None),
            error: signal(None),
            profiles: signal(profiles),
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
            ok_this_minute: stored(false),
            ticks: stored(0),
        }
    }
}

/// Holder for the one store of the surface.
#[derive(Default, Clone, Copy)]
struct Slot(Option<Store>);

/// The app's store, made on first use (storage is read then).
pub fn store() -> Store {
    let slot = global::<Slot>();
    if let Some(s) = slot.with_untracked(|s| s.0) {
        return s;
    }
    let s = Owner::detached().run(Store::new);
    slot.set(Slot(Some(s)));
    s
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

fn try_save<T: serde::Serialize>(key: &str, value: &T) -> bool {
    let text = serde_json::to_string(value).expect("serializable state");
    if Storage::set_item(key, text).is_err() {
        ui::toast(Tone::Danger, t(Key::SaveFailed));
        return false;
    }
    true
}

fn save<T: serde::Serialize>(key: &str, value: &T) {
    let _ = try_save(key, value);
}

fn serialize_profiles(profiles: &Profiles) -> Vec<serde_json::Value> {
    profiles
        .values()
        .map(|s| {
            let source = if s.source == Source::FromMonitor { "monitor" } else { "imported" };
            serde_json::json!({ "profile": s.profile.to_json(), "source": source })
        })
        .collect()
}

/// Per-launch tag scoping OS notification IDs to this process session so a surviving
/// OS notification from a previous launch can never open a new session's dialog.
pub fn reminder_session_tag() -> &'static str {
    static SESSION_TAG: OnceLock<String> = OnceLock::new();
    SESSION_TAG.get_or_init(|| {
        let startup_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0);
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
    if let Some(serial) = pending
        .serial
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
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
        DeviceError::Hid(m) => m.clone(),
        DeviceError::Refused(r) => refusal_text(r),
    }
}

pub fn refusal_text(r: &Refusal) -> String {
    match r {
        Refusal::HdrActive => t(Key::HdrActive).into(),
        Refusal::NotAvailable { id } => tf(Key::SettingNotAvailable, &[("label", &setting_label(id, i18n::current()))]),
        Refusal::ModeUnavailable { .. } => t(Key::ModeUnavailable).into(),
        Refusal::WrongModel { .. } => t(Key::WrongModel).into(),
        other => other.to_string(),
    }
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

impl Store {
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
    pub fn error(&self) -> Option<DeviceError> {
        self.error.get()
    }
    pub fn model(&self) -> Option<ModelId> {
        self.read.with(|r| r.as_ref().map(|r| r.model))
    }
    pub fn info(&self) -> Option<&'static ModelInfo> {
        self.model().map(ModelId::info)
    }
    pub fn hdr(&self) -> bool {
        self.read.with(|r| r.as_ref().is_some_and(|r| r.hdr))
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
    pub fn panel_reminders_enabled(&self) -> bool {
        self.prefs.with(|p| p.panel_reminders)
    }
    pub fn pending_reminders(&self) -> Vec<PendingReminder> {
        self.pending_reminders.get()
    }
    fn pending_reminder_by_id(&self, id: u64) -> Option<PendingReminder> {
        self.pending_reminders
            .with_untracked(|list| list.iter().find(|p| p.id == id).cloned())
    }
    fn current_target(&self) -> Option<DeviceTarget> {
        self.read.with_untracked(|r| r.as_ref().map(DeviceRead::target))
    }
    pub fn profiles(&self) -> Profiles {
        self.profiles.get()
    }
    pub fn stored_profiles_for_model(&self, model: ModelId) -> Vec<StoredProfile> {
        self.profiles.with(|m| {
            model
                .picture_modes()
                .iter()
                .filter_map(|&mode| m.get(&(model, mode)).cloned())
                .collect()
        })
    }
    pub fn profile(&self, model: ModelId, mode: &str) -> Option<StoredProfile> {
        self.profiles.with(|p| p.iter().find(|((m, k), _)| *m == model && *k == mode).map(|(_, v)| v.clone()))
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
        if self.hdr() {
            return Some(t(Key::HdrActive).into());
        }
        if self.cleaning() {
            return Some(tf(Key::Cleaning, &[("n", &self.cleaning_minutes_left().unwrap_or(0).to_string())]));
        }
        None
    }

    /// Why switching to picture mode `mode` is not possible now, if it is not.
    pub fn mode_block(&self, mode: &str) -> Option<String> {
        let model = self.model()?;
        if !self.snapshot.with(|s| s.as_ref().is_some_and(|s| s.available_modes.contains(&mode))) {
            return Some(t(Key::ModeDisabled).into());
        }
        // Every write is refused while HDR is on (the protocol's HDR rule), so this covers the
        // modes `mode_blocked_while_hdr` names too.
        if self.hdr() {
            return Some(t(Key::BlockedInHdr).into());
        }
        if self.profile(model, mode).is_none() {
            return Some(t(Key::NeedsImport).into());
        }
        None
    }

    // ---- preferences -------------------------------------------------------------------

    pub fn update_prefs(&self, f: impl FnOnce(&mut Prefs)) {
        self.prefs.update(f);
        let p = self.prefs.get_untracked();
        i18n::set_current(i18n::resolve(&p.language, Some(locale().as_str())));
        save(PREFS_KEY, &p);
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
        if self
            .pending_reminders
            .with_untracked(|list| list.iter().any(|p| p.id == id))
        {
            self.pending_reminders
                .update(|list| list.retain(|p| p.id != id));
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
        let ids: Vec<u64> = self
            .pending_reminders
            .with_untracked(|list| list.iter().map(|p| p.id).collect());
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
        self.read.with_untracked(|r| {
            r.as_ref()
                .filter(|r| r.path == device_path)
                .and_then(|r| r.product.clone())
        })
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
                let is_owner = blocking(|| backend().is_ipc_owner())
                    .await
                    .unwrap_or(false);
                if this.reminder_toggle_gen.with(|g| *g) != toggle_gen
                    || !this.desired_reminders.with(|d| *d)
                {
                    return;
                }
                if !is_owner {
                    this.desired_reminders.replace(false);
                    this.update_prefs(|p| p.panel_reminders = false);
                    ui::toast(Tone::Info, t(Key::ReminderNeedsExclusiveOwner));
                    return;
                }

                let perm = notifications::request_permission().await;
                if this.reminder_toggle_gen.with(|g| *g) != toggle_gen
                    || !this.desired_reminders.with(|d| *d)
                {
                    return;
                }
                match perm {
                    NotificationPermission::Granted => {
                        this.update_prefs(|p| p.panel_reminders = true);
                        let res = blocking(|| backend().set_reminders_enabled(true)).await;
                        // If the user turned reminders off while `set_reminders_enabled(true)` was
                        // in flight, force-disable again so Off wins regardless of worker ordering.
                        if this.reminder_toggle_gen.with(|g| *g) != toggle_gen
                            || !this.desired_reminders.with(|d| *d)
                        {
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
        if self
            .reminder_dialog_open
            .with(|open| open.as_ref().is_some_and(|d| d.id == id))
        {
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
                    actions.push((
                        "execute",
                        i18n::text(Key::ReminderActionExecute, lang).to_string(),
                    ));
                }
                ReminderReply::Later => {
                    actions.push((
                        "later",
                        i18n::text(Key::ReminderActionLater, lang).to_string(),
                    ));
                }
                ReminderReply::Cancel => {
                    actions.push(("cancel", i18n::text(Key::Cancel, lang).to_string()));
                }
            }
        }
        let cancel = (
            "dismiss",
            i18n::text(Key::ReminderActionDismiss, lang).to_string(),
        );

        let (answer, closer) = ui::show_choices(ChoiceDialog {
            title,
            body: full_body,
            actions,
            cancel,
        });
        let suppressed = Rc::new(Cell::new(false));
        self.reminder_dialog_open.replace(Some(OpenReminderDialog {
            id,
            closer,
            suppressed: Rc::clone(&suppressed),
        }));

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
                let res =
                    blocking(move || backend().reply_reminder(id, &path, event, reply)).await;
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
            DaemonEvent::DeviceUpdated(read) => {
                // Only update the displayed monitor if nothing is displayed yet OR the update
                // belongs to the exact currently displayed monitor path.
                let matches_displayed = self
                    .read
                    .with_untracked(|cur| cur.as_ref().is_none_or(|c| c.path == read.path));
                if matches_displayed {
                    self.loaded.set(true);
                    self.accept(read.into());
                }
            }
            DaemonEvent::ReminderDue(pending) => {
                let id = pending.id;
                if self
                    .pending_reminders
                    .with_untracked(|list| list.iter().any(|p| p.id == id))
                {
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
                        let notif =
                            Notification::new(reminder_notification_id(id), title, full_body);
                        let shown = notifications::show(notif).await;
                        log::info!("panel protect OS notification: id={id}, shown={shown}");
                        let still_active = this
                            .pending_reminders
                            .with_untracked(|list| list.iter().any(|p| p.id == id));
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
                        let still_active_now = this
                            .pending_reminders
                            .with_untracked(|list| list.iter().any(|p| p.id == id));
                        if still_active_now {
                            crate::show_main_window();
                            this.open_reminder_dialog(id);
                        }
                    });
                });
            }
            DaemonEvent::ReminderCleared { id, .. } => {
                self.clear_reminder_ui(id);
            }
        }
    }

    // ---- device ------------------------------------------------------------------------

    fn accept(&self, r: DeviceRead) {
        match r.model.snapshot(&r.values, &r.status) {
            Ok(snap) => {
                if let Ok(p) = r.model.capture_profile(&r.values, &r.status) {
                    self.remember_profile(p, Source::FromMonitor);
                }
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

    /// A profile read from the device replaces only another one read from the device:
    /// an imported profile of that mode stays until the user imports again.
    fn remember_profile(&self, p: ModeProfile, source: Source) {
        let key = (p.model, p.mode);
        let keep_import = source == Source::FromMonitor
            && self.profiles.with_untracked(|m| m.get(&key).is_some_and(|s| s.source == Source::Imported));
        if keep_import {
            return;
        }
        if self.profiles.with_untracked(|m| m.get(&key).is_some_and(|s| s.profile == p && s.source == source)) {
            return;
        }
        self.profiles.update(|m| {
            m.insert(key, StoredProfile { profile: p, source });
        });
        self.persist_profiles();
    }

    fn persist_profiles(&self) {
        let list = self.profiles.with_untracked(serialize_profiles);
        save(PROFILES_KEY, &list);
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
                this.busy.set(false);
                this.loaded.set(true);
                match result {
                    Ok(Ok(r)) => this.accept(r),
                    Ok(Err(e)) => {
                        if e == DeviceError::NotFound {
                            this.read.set(None);
                            this.snapshot.set(None);
                        }
                        this.error.set(Some(e));
                    }
                    Err(e) => this.error.set(Some(DeviceError::Hid(e.to_string()))),
                }
                if this.pending_refresh.replace(false) {
                    this.refresh();
                }
            });
        });
    }

    fn begin_write(&self) -> bool {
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

    fn finish_write(&self, result: Result<Result<WriteOutcome, DeviceError>, String>) -> Option<Vec<Effect>> {
        self.busy.set(false);
        self.writing.set(None);
        let mut needs = None;
        match result {
            Ok(Ok(WriteOutcome::Applied(r) | WriteOutcome::NoChange(r))) => self.accept(r),
            Ok(Ok(WriteOutcome::Mismatch { read, offsets })) => {
                self.accept(read);
                ui::toast(Tone::Danger, tf(Key::Mismatch, &[("n", &offsets.len().to_string())]));
            }
            Ok(Err(DeviceError::Refused(Refusal::NeedsConfirmation { effects, .. }))) => needs = Some(effects),
            Ok(Err(e)) => ui::toast(Tone::Danger, error_text(&e)),
            Err(e) => ui::toast(Tone::Danger, e),
        }
        if self.pending_refresh.replace(false) {
            self.refresh();
        }
        needs
    }

    /// Write one setting. Asks first when the change has side effects, pinning the displayed
    /// monitor identity and re-prompting if a concurrent update changed the side effects.
    pub fn set_setting(&self, id: &'static str, value: i32) {
        if !self.begin_write() {
            return;
        }
        let target = self.current_target();
        self.writing.set(Some(id));
        let this = *self;
        // Detached from the triggering view so a concurrent DeviceUpdated or page switch
        // never cancels an in-flight write or open confirmation dialog.
        Owner::detached().run(move || {
            spawn(async move {
                let t1 = target.clone();
                let first = blocking(move || backend().set(t1.as_ref(), id, value, false))
                    .await
                    .map_err(|e| e.to_string());
                let Some(mut reviewed_effects) = this.finish_write(first) else {
                    return;
                };

                loop {
                    let rev_before_prompt = this.read_revision.with(|r| *r);
                    let lang = i18n::current();
                    let answer = ui::ask(ui::Confirm {
                        title: tf(Key::ConfirmSetTitle, &[("label", &setting_label(id, lang))]),
                        body: effect_lines(&reviewed_effects),
                        confirm: ("apply", t(Key::Apply).into()),
                        destructive: false,
                        cancel: ("cancel", t(Key::Cancel).into()),
                    })
                    .await;
                    if answer.as_deref() != Some("apply") || !this.begin_write() {
                        this.refresh();
                        return;
                    }
                    this.writing.set(Some(id));

                    // Re-check unconfirmed effects if the displayed device state changed while the
                    // confirmation dialog was open so unreviewed side effects are never applied.
                    if this.read_revision.with(|r| *r) != rev_before_prompt {
                        let t_recheck = target.clone();
                        let recheck =
                            blocking(move || backend().set(t_recheck.as_ref(), id, value, false))
                                .await
                                .map_err(|e| e.to_string());
                        let Some(new_effects) = this.finish_write(recheck) else {
                            return;
                        };
                        if new_effects != reviewed_effects {
                            reviewed_effects = new_effects;
                            continue;
                        }
                        if !this.begin_write() {
                            this.refresh();
                            return;
                        }
                        this.writing.set(Some(id));
                    }

                    let t2 = target.clone();
                    let second = blocking(move || backend().set(t2.as_ref(), id, value, true))
                        .await
                        .map_err(|e| e.to_string());
                    this.finish_write(second);
                    return;
                }
            });
        });
    }

    /// Switch picture mode, restoring its stored profile. Always confirmed, pinning the
    /// displayed monitor identity and re-prompting if side effects changed concurrently.
    pub fn switch_mode(&self, mode: &'static str) {
        let Some(model) = self.model() else { return };
        let Some(stored_profile) = self.profile(model, mode) else {
            ui::toast(Tone::Info, t(Key::NeedsImport));
            return;
        };
        if !self.begin_write() {
            return;
        }
        let target = self.current_target();
        self.writing.set(Some("mode"));
        let this = *self;
        let profile = stored_profile.profile;
        Owner::detached().run(move || {
            spawn(async move {
                let p1 = profile.clone();
                let t1 = target.clone();
                let first = blocking(move || backend().switch_mode(t1.as_ref(), &p1, false))
                    .await
                    .map_err(|e| e.to_string());
                let Some(mut reviewed_effects) = this.finish_write(first) else {
                    return;
                };

                loop {
                    let rev_before_prompt = this.read_revision.with(|r| *r);
                    let lang = i18n::current();
                    let answer = ui::ask(ui::Confirm {
                        title: tf(
                            Key::ConfirmModeTitle,
                            &[
                                ("mode", &i18n::mode_label(mode, lang)),
                                ("n", &reviewed_effects.len().to_string()),
                            ],
                        ),
                        body: effect_lines(&reviewed_effects),
                        confirm: ("apply", t(Key::Apply).into()),
                        destructive: false,
                        cancel: ("cancel", t(Key::Cancel).into()),
                    })
                    .await;
                    if answer.as_deref() != Some("apply") || !this.begin_write() {
                        this.refresh();
                        return;
                    }
                    this.writing.set(Some("mode"));

                    if this.read_revision.with(|r| *r) != rev_before_prompt {
                        let p_recheck = profile.clone();
                        let t_recheck = target.clone();
                        let recheck = blocking(move || {
                            backend().switch_mode(t_recheck.as_ref(), &p_recheck, false)
                        })
                        .await
                        .map_err(|e| e.to_string());
                        let Some(new_effects) = this.finish_write(recheck) else {
                            return;
                        };
                        if new_effects != reviewed_effects {
                            reviewed_effects = new_effects;
                            continue;
                        }
                        if !this.begin_write() {
                            this.refresh();
                            return;
                        }
                        this.writing.set(Some("mode"));
                    }

                    let p2 = profile.clone();
                    let t2 = target.clone();
                    let second = blocking(move || backend().switch_mode(t2.as_ref(), &p2, true))
                        .await
                        .map_err(|e| e.to_string());
                    this.finish_write(second);
                    return;
                }
            });
        });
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
                if answer.as_deref() != Some("start") || !this.begin_write() {
                    return;
                }
                let result = blocking(move || backend().panel_protect(target.as_ref())).await;
                this.busy.set(false);
                match result {
                    Ok(Ok(())) => {
                        let now = unix_ms() as u64;
                        this.update_usage(|u| usage::mark_cleaned(u, now));
                        this.cleaning_until.set(Some(now + CLEANING_MS));
                        ui::toast(Tone::Success, t(Key::CleanStarted));
                    }
                    Ok(Err(e)) => ui::toast(Tone::Danger, error_text(&e)),
                    Err(e) => ui::toast(Tone::Danger, e.to_string()),
                }
            });
        });
    }

    /// The user says the screen is back.
    pub fn end_cleaning(&self) {
        self.cleaning_until.set(None);
        self.refresh();
    }

    // ---- profiles ----------------------------------------------------------------------

    /// Save chosen imported profiles; returns how many.
    pub fn save_imported(&self, chosen: Vec<ImportedProfile>) -> usize {
        let n = chosen.len();
        for i in chosen {
            self.remember_profile(i.profile, Source::Imported);
        }
        n
    }

    /// Insert restored profiles as [`Source::Imported`] after persisting once; leaves the store
    /// unchanged if persistence fails.
    pub fn restore_profiles(&self, profiles: Vec<ModeProfile>) -> Result<usize, ()> {
        let n = profiles.len();
        if n == 0 {
            return Ok(0);
        }
        let mut candidate = self.profiles.with_untracked(Clone::clone);
        for p in profiles {
            let key = (p.model, p.mode);
            candidate.insert(key, StoredProfile { profile: p, source: Source::Imported });
        }
        let list = serialize_profiles(&candidate);
        if !try_save(PROFILES_KEY, &list) {
            return Err(());
        }
        self.profiles.set(candidate);
        Ok(n)
    }

    // ---- usage -------------------------------------------------------------------------

    fn update_usage(&self, f: impl FnOnce(&mut Usage)) {
        let Some(model) = untracked(|| self.model()) else { return };
        self.update_usage_for_model(model, f);
    }

    fn update_usage_for_model(&self, model: ModelId, f: impl FnOnce(&mut Usage)) {
        self.usage
            .update(|u| f(u.entry(model.info().key.to_string()).or_default()));
        save(USAGE_KEY, &self.usage.get_untracked());
    }

    pub fn persist_all(&self) {
        save(USAGE_KEY, &self.usage.get_untracked());
    }

    /// Once a minute: count usage, refresh.
    pub fn minute(&self) {
        self.now_ms.set(unix_ms() as u64);
        let ok = self.ok_this_minute.replace(false);
        if let Some(info) = untracked(|| self.info()) {
            self.usage.update(|u| usage::tick(u.entry(info.key.to_string()).or_default(), ok, 60));
            let n = self.ticks.with(|t| {
                *t += 1;
                *t
            });
            if n % 5 == 0 {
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
    let s = store();
    s.apply_language();
    s.refresh();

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
            if s.pending_reminders
                .with_untracked(|list| list.iter().any(|p| p.id == id))
            {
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
            let is_owner = blocking(move || dev_owner.is_ipc_owner())
                .await
                .unwrap_or(false);
            if s.reminder_toggle_gen.with(|g| *g) != startup_gen
                || !s.desired_reminders.with(|d| *d)
            {
                return;
            }
            if !is_owner {
                s.desired_reminders.replace(false);
                s.update_prefs(|p| p.panel_reminders = false);
                return;
            }

            let perm = notifications::permission().await;
            if s.reminder_toggle_gen.with(|g| *g) != startup_gen
                || !s.desired_reminders.with(|d| *d)
            {
                return;
            }
            if perm == NotificationPermission::Granted {
                let dev_enable = init_dev.clone();
                let res = blocking(move || dev_enable.set_reminders_enabled(true)).await;
                if s.reminder_toggle_gen.with(|g| *g) != startup_gen
                    || !s.desired_reminders.with(|d| *d)
                {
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
                let _ = dev.set_reminders_enabled(false);
                notifications::shutdown();
                dev.shutdown();
            })
            .await;
        }
    });
}
