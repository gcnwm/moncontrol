//! FIFO access to the monitor, optimistic rows and reviewed write sequences.
use super::*;
/// The monitor handed from the busy call that just ended to the waiting switch.
#[derive(Default)]
pub(super) struct Turn {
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

impl Store {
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
    /// The one end of every call that set `busy` (reads, writes, a switch's steps, Panel
    /// Protect). A waiting switch gets the monitor next, without it going idle in between, so a
    /// stream of refreshes can't starve it; otherwise the monitor is free and a refresh asked
    /// for meanwhile runs.
    pub(super) fn end_busy(&self) {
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
    pub(super) async fn take_turn(self) {
        if self.try_hold_monitor() {
            return;
        }
        let turn = Rc::new(Turn::default());
        self.turn_waiters.with(|w| w.push_back(turn.clone()));
        WaitTurn(turn).await;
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
    pub(super) fn expect(&self, id: &'static str, value: i32) -> u64 {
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
    pub(super) fn aim(&self, id: &str) -> WriteAim {
        let pinned = self.current_key().map(|(_, mode)| mode);
        let scoped =
            self.read.with_untracked(|r| r.as_ref().is_some_and(|r| r.model.mode_scoped_settings().contains(&id)));
        let model = self.read.with_untracked(|r| r.as_ref().map(|r| r.model));
        WriteAim { target: self.current_target(), model, mode: pinned.filter(|_| scoped), scoped, pinned }
    }

    /// `ticket` is still the request that owns `id`'s asked value.
    pub(super) fn owns(&self, id: &str, ticket: u64) -> bool {
        self.optimistic_owner.with(|m| m.get(id) == Some(&ticket))
    }

    /// The flow `ticket` ends for `id`: the controls show the monitor's value again, unless a
    /// newer request owns it.
    pub(super) fn unexpect(&self, id: &'static str, ticket: u64) {
        if self.optimistic_owner.with(|m| m.get(id) == Some(&ticket)) {
            self.optimistic_owner.with(|m| m.remove(id));
            self.optimistic.update(|m| {
                m.remove(id);
            });
        }
    }

    /// The end of a write flow: `unexpect`, except for a row whose outcome a recovery still defers.
    pub(super) fn release(&self, id: &'static str, ticket: u64) {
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
    pub(super) fn fail_row(&self, id: &'static str, ticket: u64, text: String) {
        batch(|| {
            if self.optimistic_owner.with(|m| m.get(id) == Some(&ticket)) {
                self.row_errors.update(|m| {
                    m.insert(id, text);
                });
            }
            self.unexpect(id, ticket);
        });
    }

    /// A write (or a mode switch) is under way or queued.
    pub(super) fn write_in_flight(&self) -> bool {
        self.writing.get_untracked().is_some() || self.switching.with(|s| *s) || self.write_flows.with(|n| *n > 0)
    }

    pub(super) fn end_flow(&self) {
        self.write_flows.with(|n| *n = n.saturating_sub(1));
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
        this.start_flow();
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
                    if !this.check_write_allowed() {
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
    pub(super) async fn write_after_begin(self, id: &'static str, value: i32, ticket: u64, aim: WriteAim) -> WriteEnd {
        if let Err(gone) = self.still_wanted(id, ticket, &aim) {
            self.end_busy();
            return gone.into();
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
            if !Self::confirm_setting(id, &review).await || !this.begin_write().await {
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
            || self.prefs.confirm_mode_switch()
            || has_risky_effects(profile.model, &review.effects);
        let mut retry = false;

        loop {
            if prompt_required {
                let allow_remember = !retry
                    && matches!(req, SwitchRequest::Saved(..))
                    && !has_risky_effects(profile.model, &review.effects)
                    && self.prefs.confirm_mode_switch();
                if !self.confirm_switch(mode, &review, allow_remember).await {
                    self.refresh();
                    return;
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

    /// One switch at a time: it owns the flow from here to its end. Another request meanwhile is
    /// refused with a toast.
    pub(super) fn try_start_switch(&self, req: SwitchRequest) -> bool {
        if self.switching.replace(true) {
            return false;
        }
        let this = *self;
        Owner::detached().run(move || {
            spawn(async move {
                this.run_switch(req).await;
                this.switching.replace(false);
            });
        });
        true
    }

    pub(super) fn begin_refresh(&self) -> bool {
        if self.try_hold_monitor() {
            return true;
        }
        self.pending_refresh.replace(true);
        false
    }

    pub(super) fn try_hold_monitor(&self) -> bool {
        if self.busy.get_untracked() {
            return false;
        }
        self.busy.set(true);
        true
    }
    pub(super) fn start_flow(&self) {
        self.write_flows.with(|n| *n += 1);
    }
    pub(super) fn write_settled(&self) {
        self.writing.set(None);
        self.last_settled_ms.replace(Some(unix_ms() as u64));
    }
}
