use super::{load, save};
use crate::i18n;
use crate::prefs::{Prefs, keep_running_default};
use nsh_core::prelude::*;
use nsh_core::storage::StorageFull;

pub const PREFS_KEY: &str = "prefs_v1";

#[derive(Clone, Copy)]
pub(super) struct Preferences(Signal<Prefs>);

impl Preferences {
    pub(super) fn load() -> Self {
        Self(signal(load(PREFS_KEY).unwrap_or_default()))
    }

    pub(super) fn get(&self) -> Prefs {
        self.0.get()
    }

    pub(super) fn keep_running(&self) -> bool {
        self.0.with(|p| p.keep_running).unwrap_or_else(|| keep_running_default(os()))
    }

    pub(super) fn reminders(&self) -> bool {
        self.0.with(|p| p.panel_reminders)
    }

    pub(super) fn reminders_untracked(&self) -> bool {
        self.0.with_untracked(|p| p.panel_reminders)
    }

    pub(super) fn confirm_mode_switch(&self) -> bool {
        self.0.with_untracked(|p| p.confirm_mode_switch)
    }

    pub(super) fn update(&self, f: impl FnOnce(&mut Prefs)) -> Result<(), StorageFull> {
        self.0.update(f);
        self.apply_language();
        self.save()
    }

    pub(super) fn save(&self) -> Result<(), StorageFull> {
        self.0.with_untracked(|p| save(PREFS_KEY, p))
    }

    pub(super) fn apply_language(&self) {
        let p = self.0.get_untracked();
        i18n::set_current(i18n::resolve(&p.language, Some(locale().as_str())));
    }
}
