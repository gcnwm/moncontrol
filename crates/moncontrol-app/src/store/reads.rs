//! Device observation, stable reads and bounded read-only recovery.
use super::*;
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
pub(super) enum RecoveryOwner {
    /// A setting write whose outcome is deferred: the asked value stays on the row meanwhile.
    Row { id: &'static str, ticket: u64, value: i32, text: String },
    /// A mode switch to `target` from `from`, applying `profile`; `error` is what the call failed with.
    Mode { target: &'static str, from: &'static str, profile: ModeProfile, error: DeviceError },
}

/// The one bounded schedule of reads after a write or switch left the monitor unreadable (it
/// re-enumerates on USB) or its read-back unverified. It reads only; it never writes.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Recovery {
    generation: u64,
    attempt: usize,
    /// The values on screen are from the last good read, not the current device.
    pub(super) stale: bool,
    pub(super) owner: Option<RecoveryOwner>,
}

/// Errors a monitor that is re-enumerating produces.
pub(super) fn reconnect_class(e: &DeviceError) -> bool {
    matches!(e, DeviceError::NotFound | DeviceError::Unverified(_) | DeviceError::Hid(_) | DeviceError::Timeout)
}

impl Store {
    /// Owned by the window content, not the process-wide store: closing removes its vote.
    pub fn track_window(&self, id: &'static str, win: WindowRef) {
        let visible = self.visible_windows;
        effect(move || {
            let shown = win.state().is_none_or(|state| state.visible);
            // Only the window state drives this effect, not the shared visibility set.
            untracked(|| {
                // Signal::update always notifies, even on a resize with unchanged visibility.
                if visible.with(|windows| windows.contains(id)) == shown {
                    return;
                }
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
            // The signal may already be disposed when the window owner is cleaned up.
            if let Some(mut windows) = visible.try_get()
                && windows.remove(id)
            {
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
    pub fn read(&self) -> Option<DeviceRead> {
        self.read.get()
    }
    pub fn snapshot(&self) -> Option<Snapshot> {
        self.snapshot.get()
    }
    pub fn loaded(&self) -> bool {
        self.loaded.get()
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
    pub(super) fn accept(&self, r: DeviceRead) {
        match r.model.snapshot(&r.values, &r.status) {
            Ok(snap) => {
                self.copies.observe(&r, &snap);
                self.established.replace(true);
                self.snapshot.set(Some(snap));
                self.read.set(Some(r));
                self.read_revision.with(|rev| {
                    *rev = rev.wrapping_add(1);
                });
                self.error.set(None);
                self.usage.record_read();
            }
            Err(e) => self.error.set(Some(DeviceError::Hid(e.to_string()))),
        }
    }

    /// A good read that is not a mismatch's: take it in and end any recovery.
    pub(super) fn accept_good(&self, r: DeviceRead) {
        self.accept(r);
        if let Some(rec) = self.recovery.with_untracked(Clone::clone) {
            self.recovery.set(None);
            self.resolve_owner(rec.owner, None);
        }
    }

    /// Start the recovery schedule, or fold the trigger into the one running: it turns stale for
    /// an error-class trigger and takes the owner only if it has none. Never a second timer.
    pub(super) fn start_recovery(&self, stale: bool, owner: Option<RecoveryOwner>) {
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

    /// The connected model and the recognized mode on screen, while established.
    pub fn current_key(&self) -> Option<(ModelId, &'static str)> {
        if !self.established.with(|e| *e) {
            return None;
        }
        self.read.with_untracked(|r| r.as_ref().and_then(|r| r.model.recognized_mode(&r.values).map(|m| (r.model, m))))
    }

    /// The displayed monitor is gone, ambiguous, or in a state no read has confirmed: nothing is
    /// on screen any more for offers, and there are no live settings to compare with. Saved
    /// copies stay; the next successful read establishes the monitor again.
    pub(super) fn lose_target(&self) {
        self.established.replace(false);
        self.copies.forget_live();
    }

    /// What a failed device call says about the displayed monitor.
    pub(super) fn note_error(&self, e: &DeviceError) {
        match e {
            DeviceError::NotFound | DeviceError::MultipleDevices(_) | DeviceError::Unverified(_) => self.lose_target(),
            // Wait for both HDR checks to confirm SDR again.
            DeviceError::Refused(Refusal::HdrUnknown) => self.copies.forget_live(),
            _ => {}
        }
    }

    pub fn refresh(&self) {
        if !self.begin_refresh() {
            return;
        }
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

    pub(super) fn watch(self) {
        let s = self;
        effect(move || {
            let visible = s.visible_windows.with(|windows| !windows.is_empty());
            let mode = if should_watch_actively(visible, lifecycle(), os()) {
                WatchMode::Active
            } else {
                WatchMode::Background
            };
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
    }
}
