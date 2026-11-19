//! The app's one store (`global::<Store>()`): the latest device read, preferences, usage,
//! stored mode profiles and exposure maps. Signals are private; screens call the methods.
//!
//! Device calls run in `blocking(..)` and write back on the engine thread. While one is in
//! flight a refresh is only remembered (`pending_refresh`) and a write is refused with a toast.

use crate::device::{backend, DeviceError, DeviceRead, WriteOutcome};
use crate::exposure::ExposureMap;
use crate::i18n::{self, setting_label, t, tf, Key};
use crate::prefs::Prefs;
use crate::ui::{self, Tone};
use crate::usage::{self, Usage};
use moncontrol_protocol::model::{ModelId, Snapshot};
use moncontrol_protocol::plan::{Effect, Refusal};
use moncontrol_protocol::profiles::{ImportedProfile, ModeProfile};
use moncontrol_protocol::{ModelInfo, SettingView};
use nsh_core::prelude::*;
use nsh_core::storage::Storage;
use nsh_core::time::unix_ms;
use std::collections::BTreeMap;

pub const PREFS_KEY: &str = "prefs_v1";
const USAGE_KEY: &str = "usage_v1";
const PROFILES_KEY: &str = "mode_profiles_v1";
const EXPOSURE_KEY: &str = "exposure_v1";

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
    exposure: Signal<BTreeMap<String, ExposureMap>>,
    latest_grid: Signal<Option<Vec<f64>>>,
    capture_error: Signal<Option<crate::exposure::capture::CaptureError>>,
    cleaning_until: Signal<Option<u64>>,
    now_ms: Signal<u64>,
    pending_refresh: Stored<bool>,
    /// A stable read succeeded since the last minute tick.
    ok_this_minute: Stored<bool>,
    ticks: Stored<u32>,
    samples: Stored<u32>,
}

impl Store {
    fn new() -> Self {
        let prefs = load::<Prefs>(PREFS_KEY).unwrap_or_default();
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
        let exposure: BTreeMap<String, ExposureMap> =
            load::<BTreeMap<String, ExposureMap>>(EXPOSURE_KEY).unwrap_or_default().into_iter().filter(|(_, m)| m.is_valid()).collect();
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
            exposure: signal(exposure),
            latest_grid: signal(None),
            capture_error: signal(None),
            cleaning_until: signal(None),
            now_ms: signal(unix_ms() as u64),
            pending_refresh: stored(false),
            ok_this_minute: stored(false),
            ticks: stored(0),
            samples: stored(0),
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

fn save<T: serde::Serialize>(key: &str, value: &T) {
    let text = serde_json::to_string(value).expect("serializable state");
    if Storage::set_item(key, text).is_err() {
        ui::toast(Tone::Danger, t(Key::SaveFailed));
    }
}

/// The user-facing text of a device error.
pub fn error_text(e: &DeviceError) -> String {
    match e {
        DeviceError::NotFound => t(Key::NotFound).into(),
        DeviceError::Busy => t(Key::Busy).into(),
        DeviceError::Timeout => t(Key::Timeout).into(),
        DeviceError::Unsupported => t(Key::Unsupported).into(),
        DeviceError::Hid(m) => m.clone(),
        DeviceError::Refused(r) => refusal_text(r),
    }
}

pub fn refusal_text(r: &Refusal) -> String {
    match r {
        Refusal::HdrActive => t(Key::HdrActive).into(),
        Refusal::NotAvailable { .. } => t(Key::NotAvailable).into(),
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
    pub fn profiles(&self) -> Profiles {
        self.profiles.get()
    }
    pub fn profile(&self, model: ModelId, mode: &str) -> Option<StoredProfile> {
        self.profiles.with(|p| p.iter().find(|((m, k), _)| *m == model && *k == mode).map(|(_, v)| v.clone()))
    }
    pub fn usage(&self) -> Option<Usage> {
        let key = self.info()?.key;
        Some(self.usage.with(|u| u.get(key).copied().unwrap_or_default()))
    }
    pub fn exposure(&self) -> Option<ExposureMap> {
        let key = self.info()?.key;
        Some(self.exposure.with(|e| e.get(key).cloned().unwrap_or_default()))
    }
    pub fn latest_grid(&self) -> Option<Vec<f64>> {
        self.latest_grid.get()
    }
    pub fn capture_error(&self) -> Option<crate::exposure::capture::CaptureError> {
        self.capture_error.get()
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

    // ---- device ------------------------------------------------------------------------

    fn accept(&self, r: DeviceRead) {
        match r.model.snapshot(&r.values, &r.status) {
            Ok(snap) => {
                if let Ok(p) = r.model.capture_profile(&r.values, &r.status) {
                    self.remember_profile(p, Source::FromMonitor);
                }
                self.snapshot.set(Some(snap));
                self.read.set(Some(r));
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
        let list: Vec<serde_json::Value> = self.profiles.with_untracked(|m| {
            m.values()
                .map(|s| {
                    let source = if s.source == Source::FromMonitor { "monitor" } else { "imported" };
                    serde_json::json!({ "profile": s.profile.to_json(), "source": source })
                })
                .collect()
        });
        save(PROFILES_KEY, &list);
    }

    pub fn refresh(&self) {
        if self.busy.get_untracked() {
            self.pending_refresh.replace(true);
            return;
        }
        self.busy.set(true);
        let this = *self;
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

    /// Write one setting. Asks first when the change has side effects.
    pub fn set_setting(&self, id: &'static str, value: i32) {
        if !self.begin_write() {
            return;
        }
        self.writing.set(Some(id));
        let this = *self;
        spawn(async move {
            let first = blocking(move || backend().set(id, value, false)).await.map_err(|e| e.to_string());
            let Some(effects) = this.finish_write(first) else { return };
            let lang = i18n::current();
            let answer = ui::ask(ui::Confirm {
                title: tf(Key::ConfirmSetTitle, &[("label", &setting_label(id, lang))]),
                body: effect_lines(&effects),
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
            let second = blocking(move || backend().set(id, value, true)).await.map_err(|e| e.to_string());
            this.finish_write(second);
        });
    }

    /// Switch picture mode, restoring its stored profile. Always confirmed.
    pub fn switch_mode(&self, mode: &'static str) {
        let Some(model) = self.model() else { return };
        let Some(target) = self.profile(model, mode) else {
            ui::toast(Tone::Info, t(Key::NeedsImport));
            return;
        };
        if !self.begin_write() {
            return;
        }
        self.writing.set(Some("mode"));
        let this = *self;
        let profile = target.profile;
        spawn(async move {
            let p1 = profile.clone();
            let first = blocking(move || backend().switch_mode(&p1, false)).await.map_err(|e| e.to_string());
            let Some(effects) = this.finish_write(first) else { return };
            let lang = i18n::current();
            let answer = ui::ask(ui::Confirm {
                title: tf(Key::ConfirmModeTitle, &[("mode", &i18n::mode_label(mode, lang)), ("n", &effects.len().to_string())]),
                body: effect_lines(&effects),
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
            let second = blocking(move || backend().switch_mode(&profile, true)).await.map_err(|e| e.to_string());
            this.finish_write(second);
        });
    }

    /// Ask, then start the short Panel Protect maintenance.
    pub fn start_cleaning(&self) {
        let this = *self;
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
            let result = blocking(|| backend().panel_protect()).await;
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

    // ---- usage and exposure ------------------------------------------------------------

    fn update_usage(&self, f: impl FnOnce(&mut Usage)) {
        let Some(info) = untracked(|| self.info()) else { return };
        self.usage.update(|u| f(u.entry(info.key.to_string()).or_default()));
        save(USAGE_KEY, &self.usage.get_untracked());
    }

    pub fn persist_all(&self) {
        save(USAGE_KEY, &self.usage.get_untracked());
        save(EXPOSURE_KEY, &self.exposure.get_untracked());
    }

    /// Once a minute: count usage, refresh, sample exposure.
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
        if self.prefs.with_untracked(|p| p.exposure_enabled) {
            self.sample_exposure();
        }
    }

    pub fn sample_exposure(&self) {
        let Some(info) = untracked(|| self.info()) else { return };
        let this = *self;
        spawn(async move {
            let result = blocking(move || crate::exposure::capture::capture(info)).await;
            match result {
                Ok(Ok(grid)) => {
                    let now = unix_ms() as u64;
                    this.capture_error.set(None);
                    this.latest_grid.set(Some(grid.to_vec()));
                    this.exposure.update(|e| e.entry(info.key.to_string()).or_default().add(&grid, crate::exposure::SAMPLE_SECS, now));
                    let n = this.samples.with(|s| {
                        *s += 1;
                        *s
                    });
                    if n % 5 == 0 {
                        save(EXPOSURE_KEY, &this.exposure.get_untracked());
                    }
                }
                Ok(Err(e)) => this.capture_error.set(Some(e)),
                Err(e) => this.capture_error.set(Some(crate::exposure::capture::CaptureError::Other(e.to_string()))),
            }
        });
    }
}

/// Start the store's background work: first read, minute ticks, saving on quit.
pub fn start() {
    let s = store();
    s.apply_language();
    s.refresh();
    set_interval(std::time::Duration::from_secs(60), move || s.minute());
    nsh_core::element::desktop::on_app_quit(move || {
        s.persist_all();
        async {}
    });
}
