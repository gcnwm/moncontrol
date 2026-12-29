use super::{load, save};
use crate::usage::{self, Usage};
use moncontrol_protocol::{ModelInfo, model::ModelId};
use nsh_core::prelude::*;
use nsh_core::storage::StorageFull;
use std::collections::BTreeMap;

const USAGE_KEY: &str = "usage_v1";

#[derive(Clone, Copy)]
pub(super) struct UsageState {
    by_model: Signal<BTreeMap<String, Usage>>,
    ok_this_minute: Stored<bool>,
    ticks: Stored<u32>,
}

impl UsageState {
    pub(super) fn load() -> Self {
        Self { by_model: signal(load(USAGE_KEY).unwrap_or_default()), ok_this_minute: stored(false), ticks: stored(0) }
    }

    pub(super) fn get(&self, key: &str) -> Usage {
        self.by_model.with(|u| u.get(key).copied().unwrap_or_default())
    }

    pub(super) fn record_read(&self) {
        self.ok_this_minute.replace(true);
    }

    pub(super) fn mark_cleaned(&self, model: ModelId, now: u64) -> Result<(), StorageFull> {
        self.by_model.update(|u| usage::mark_cleaned(u.entry(model.info().key.to_string()).or_default(), now));
        self.save()
    }

    pub(super) fn save(&self) -> Result<(), StorageFull> {
        self.by_model.with_untracked(|u| save(USAGE_KEY, u))
    }

    pub(super) fn minute(&self, info: Option<&ModelInfo>) -> Result<(), StorageFull> {
        // Consume the read even on disconnect so it cannot count toward a later minute.
        let ok = self.ok_this_minute.replace(false);
        if let Some(info) = info {
            self.by_model.update(|u| usage::tick(u.entry(info.key.to_string()).or_default(), ok, 60));
            let n = self.ticks.with(|t| {
                *t += 1;
                *t
            });
            if n.is_multiple_of(5) {
                self.save()?;
            }
        }
        Ok(())
    }
}
