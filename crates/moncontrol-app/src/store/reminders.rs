//! Panel Protect polling intent and outstanding reminders. Store owns the native UI.
use moncontrol_daemon::PendingReminder;
use nsh_core::prelude::*;
use std::collections::HashSet;

#[derive(Clone, Copy)]
pub(super) struct ReminderState {
    pending: Signal<Vec<PendingReminder>>,
    replying: Stored<HashSet<u64>>,
    desired: Stored<bool>,
    generation: Stored<u64>,
}

impl ReminderState {
    pub(super) fn new(enabled: bool) -> Self {
        Self {
            pending: signal(Vec::new()),
            replying: stored(HashSet::new()),
            desired: stored(enabled),
            generation: stored(0),
        }
    }

    // A second On after Off must not revive the first permission request.
    pub(super) fn toggle(&self, enabled: bool) -> u64 {
        self.desired.replace(enabled);
        self.generation.with(|g| {
            *g = g.wrapping_add(1);
            *g
        })
    }

    pub(super) fn generation(&self) -> u64 {
        self.generation.with(|g| *g)
    }

    pub(super) fn desired(&self) -> bool {
        self.desired.with(|d| *d)
    }

    pub(super) fn still_enabling(&self, generation: u64) -> bool {
        self.generation() == generation && self.desired()
    }

    pub(super) fn enable_failed(&self) {
        self.desired.replace(false);
    }

    pub(super) fn pending(&self) -> Vec<PendingReminder> {
        self.pending.get()
    }

    pub(super) fn ids(&self) -> Vec<u64> {
        self.pending.with_untracked(|list| list.iter().map(|p| p.id).collect())
    }

    pub(super) fn contains(&self, id: u64) -> bool {
        self.pending.with_untracked(|list| list.iter().any(|p| p.id == id))
    }

    pub(super) fn find(&self, id: u64) -> Option<PendingReminder> {
        self.pending.with_untracked(|list| list.iter().find(|p| p.id == id).cloned())
    }

    pub(super) fn enqueue(&self, pending: PendingReminder) -> bool {
        if self.contains(pending.id) {
            return false;
        }
        self.pending.update(|list| list.push(pending));
        true
    }

    pub(super) fn clear(&self, id: u64) {
        if self.contains(id) {
            self.pending.update(|list| list.retain(|p| p.id != id));
        }
        self.finish_reply(id);
    }

    pub(super) fn replying(&self, id: u64) -> bool {
        self.replying.with(|set| set.contains(&id))
    }

    // Keep the banner until the outcome is known. A pre-send error allows another attempt.
    pub(super) fn begin_reply(&self, id: u64) -> bool {
        self.replying.with(|set| set.insert(id))
    }

    pub(super) fn finish_reply(&self, id: u64) {
        self.replying.with(|set| {
            set.remove(&id);
        });
    }
}
