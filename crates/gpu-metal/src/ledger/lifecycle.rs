//! Failure observation, adoption, frame tickets, proof, release, shutdown, and stats for [`TextureLedger`].

use std::{
    cell::{Cell, RefCell},
    hash::Hash,
    time::{Duration, Instant},
};

use crate::{
    bindless::MembershipBudget,
    hash::{FrameMap, FrameSet},
    textures::{PreparedTexture, TextureOwner, TextureStats},
};

#[cfg(feature = "spare-faults")]
use super::SpareFault;
use super::reap::{latch_failure, reap_completed_ticket, release_retired};
use super::ticket::{TicketPhase, release_pins};
use super::{
    FrameTicket, LedgerCleanup, LedgerError, LedgerEvent, LedgerProof, LedgerStats, RevisionId,
    RevisionState, TextureLedger, faults,
};

#[expect(
    clippy::missing_errors_doc,
    reason = "all operation errors are described by the public LedgerError or Error type"
)]
impl<K: Copy + Eq + Hash + Send + 'static> TextureLedger<K> {
    /// A **non-destructive** look for a GPU failure (a store batch that completed with an error, a frame whose
    /// completion carried one): it submits nothing, polls no upload, reaps no ticket and releases no texture, so it
    /// is safe while the end is not yet proven. The failure is latched like the ordinary pump's and returned once;
    /// the ordinary pump never reports it again.
    pub fn observe_failure(&self) -> Option<String> {
        let store_failure = self
            .owner
            .borrow()
            .as_ref()
            .and_then(TextureOwner::peek_failure);
        let mut state = self.state.borrow_mut();
        if let Some(message) = store_failure {
            latch_failure(&mut state, message);
        }
        let frame_failure = state
            .pending
            .as_ref()
            .filter(|ticket| ticket.completion.is_done())
            .and_then(|ticket| ticket.completion.status().err());
        if let Some(message) = frame_failure {
            latch_failure(&mut state, message);
        }
        let position = state
            .events
            .iter()
            .position(|event| matches!(event, LedgerEvent::GpuFailure { .. }))?;
        match state.events.remove(position) {
            Some(LedgerEvent::GpuFailure { message }) => Some(message),
            _ => None,
        }
    }

    /// Whether the store's submitted upload batch has completed and is still held, unpolled (tests only: a phase
    /// handshake; it takes and releases nothing).
    #[doc(hidden)]
    #[must_use]
    pub fn completion_arrived_unpolled(&self) -> bool {
        self.owner
            .borrow()
            .as_ref()
            .is_some_and(TextureOwner::completion_arrived_unpolled)
    }

    /// Whether the store holds a prepared, closed envelope not yet submitted (tests only: a phase handshake; it
    /// takes and releases nothing).
    #[doc(hidden)]
    #[must_use]
    pub fn envelope_ready_unsubmitted(&self) -> bool {
        self.owner
            .borrow()
            .as_ref()
            .is_some_and(TextureOwner::envelope_ready_unsubmitted)
    }

    /// Whether committed revisions wait for a frame boundary (the presenter then wants a frame, so adoption does
    /// not wait for an unrelated redraw).
    #[must_use]
    pub fn has_committed(&self) -> bool {
        !self.state.borrow().committed.is_empty()
    }

    /// Whether bounded release work is waiting (a retired revision whose last pin just went): the presenter then runs
    /// another ordinary pass instead of sleeping, so a released hold's revision is freed, and its key's retirement
    /// reported, without waiting for an unrelated wake.
    #[must_use]
    pub fn has_release_work(&self) -> bool {
        !self.state.borrow().release_candidates.is_empty()
    }

    /// Marks `key` as the current frame's compatibility key (one slot: a later call replaces it, `None` clears it), so a
    /// failed upload of it is also reported as [`LedgerEvent::CompatUploadFailed`] by the next [`pump`](Self::pump). This
    /// affects failure reporting only; it does not change active mappings or table contents.
    pub fn set_compat_key(&self, key: Option<K>) {
        self.state.borrow_mut().compat_key = key;
    }

    /// Whether `key` has something a frame could draw or will draw at its next boundary: a committed revision waiting for
    /// adoption, or an active one. The gate's readiness predicate: a persistent fact, not an edge, so it cannot be lost.
    #[must_use]
    pub fn has_committed_or_active(&self, key: K) -> bool {
        let state = self.state.borrow();
        state.committed.iter().any(|id| id.key == key)
            || state
                .keys
                .get(&key)
                .is_some_and(|entry| entry.active.is_some())
    }

    /// Holds one revision of `key` for the presenter: the last compatibility image it drew. The hold is a pin: the
    /// revision stays alive and resolvable through [`FrameTicket::resolve_revision`] after the key retired or newer
    /// revisions were adopted, and the key's [`LedgerEvent::KeyRetired`] waits for it. Holding a different revision
    /// releases the previous hold (one slot), so at most one old revision is held; holding the held one again changes
    /// nothing. A Building ticket's held-revision lookup is checked against the current hold on every call, not cached:
    /// replacing or releasing the hold can make a repeated lookup return `None`. It cannot return a wrong slot because the
    /// lookup requires the exact currently held key and revision.
    ///
    /// # Errors
    ///
    /// [`LedgerError::UnknownRevision`] if the revision is not live or has no texture.
    pub fn hold_compat(&self, key: K, revision: u64) -> Result<(), LedgerError> {
        let mut state = self.state.borrow_mut();
        let id = RevisionId { key, revision };
        if state.compat_hold == Some(id) {
            return Ok(());
        }
        {
            let item = state
                .keys
                .get_mut(&key)
                .and_then(|entry| entry.revisions.get_mut(&revision))
                .filter(|item| item.texture.is_some())
                .ok_or(LedgerError::UnknownRevision)?;
            item.pins += 1;
        }
        state.live_pins += 1;
        if let Some(previous) = state.compat_hold.replace(id) {
            release_pins(&mut state, vec![previous]);
        }
        Ok(())
    }

    /// Releases the compatibility hold, if any (the frame drawn has no compatibility quad), immediately, including while a
    /// ticket is Building. A revision that was only kept alive by the hold is then released by the ordinary bounded release
    /// work. Repeated held-revision lookups on an open ticket then return `None`, since they are validated against the current
    /// hold; table-version pins still prevent a stale or wrong table slot from being returned.
    pub fn release_compat_hold(&self) {
        let mut state = self.state.borrow_mut();
        if let Some(previous) = state.compat_hold.take() {
            release_pins(&mut state, vec![previous]);
        }
    }

    /// The revision held now, if any.
    #[must_use]
    pub fn compat_hold(&self) -> Option<(K, u64)> {
        self.state
            .borrow()
            .compat_hold
            .map(|id| (id.key, id.revision))
    }

    /// One owner pass that adopts committed revisions in commit order, up to both supplied and configured caps. Adoption
    /// alone is deferred while a ticket is Building; the other public mapping-mutating entry points act immediately as
    /// documented. Adoption changes active mappings and publishes table entries together.
    /// This invocation has its own 1,024 membership-change budget and at most one residency commit. While a frame ticket is
    /// Building, committed revisions remain pending and no active mapping or table publication changes; adoption resumes after
    /// the ticket's resolution closes at submit preparation or an explicit ending.
    #[expect(
        clippy::too_many_lines,
        reason = "publication, revision adoption, table catch-up and retirement share one ordered owner pass"
    )]
    pub fn adopt(&self, limit: usize, out: &mut Vec<(K, u64)>) {
        let mut displaced = Vec::new();
        let mut wake_room = false;
        let mut bindless = self.bindless.borrow_mut();
        let mut membership_dirty = false;
        let mut membership_edits = 0;
        let mut residency_budget = bindless
            .as_ref()
            .map(|_| MembershipBudget::new(self.residency_budget_per_pass));
        {
            let mut state = self.state.borrow_mut();
            let cap = limit.min(self.limits.max_adoptions_per_frame);
            let mut adopted = 0;
            let resolution_open = state.building;
            if let Some(bindless) = bindless.as_mut()
                && let Err(error) = bindless.tables.catch_up(state.table_pins)
            {
                latch_failure(
                    &mut state,
                    format!("bindless table catch-up failed: {error}"),
                );
            }
            let needs_publication = !resolution_open && !state.committed.is_empty();
            let published = bindless.as_mut().is_none_or(|item| {
                item.tables
                    .publish_if_ready(state.table_pins, needs_publication)
            });
            let mut remaining = state.committed.len();
            while published && !resolution_open && adopted < cap && remaining > 0 {
                remaining -= 1;
                let Some(id) = state.committed.pop_front() else {
                    break;
                };
                let (transfer, released_old) = {
                    let Some(entry) = state.keys.get_mut(&id.key) else {
                        continue;
                    };
                    let Some(next) = entry.revisions.get(&id.revision) else {
                        continue;
                    };
                    if next.state != RevisionState::Committed || next.texture.is_none() {
                        continue;
                    }
                    if let Some(bindless) = bindless.as_ref()
                        && next.native_slot.is_none_or(|slot| {
                            bindless.tables.contents(bindless.tables.current(), slot)
                                != next.texture.as_ref().map(PreparedTexture::resource_id)
                        })
                    {
                        state.committed.push_front(id);
                        continue;
                    }
                    let old_baseline = entry.baseline;
                    let mut charge_delta = 0_isize;
                    if let Some(old) = old_baseline.filter(|old| *old != id.revision) {
                        if let Some(previous) = entry.revisions.get_mut(&old)
                            && !previous.extra
                        {
                            previous.extra = true;
                            charge_delta += 1;
                        }
                        if let Some(next) = entry.revisions.get_mut(&id.revision)
                            && next.extra
                        {
                            next.extra = false;
                            charge_delta -= 1;
                        }
                    }
                    let mut released_old = None;
                    if let Some(old_active) = entry.active.replace(id.revision)
                        && old_active != id.revision
                        && let Some(old) = entry.revisions.get_mut(&old_active)
                    {
                        old.state = RevisionState::Retired;
                        if old.pins == 0 && !old.release_queued {
                            old.release_queued = true;
                            released_old = Some(old.id);
                        }
                    }
                    entry.baseline = Some(id.revision);
                    if let Some(next) = entry.revisions.get_mut(&id.revision) {
                        next.state = RevisionState::Active;
                    }
                    (charge_delta, released_old)
                };
                if let Some(old) = released_old {
                    state.release_candidates.push_back(old);
                }
                if transfer != 0 {
                    state.extra_charges = state.extra_charges.saturating_add_signed(transfer);
                    state.extra_peak = state.extra_peak.max(state.extra_charges);
                    if transfer < 0 {
                        wake_room = true;
                    }
                }
                out.push((id.key, id.revision));
                adopted += 1;
            }
            state.adoptions_last = adopted;
            state.adoptions_peak = state.adoptions_peak.max(adopted);
            if adopted != 0 {
                let now = crate::metrics::now_ns();
                state.adoptions_total = state.adoptions_total.saturating_add(adopted as u64);
                if state.first_adopted_ns == 0 {
                    state.first_adopted_ns = now;
                }
                state.last_adopted_ns = now;
            }
            reap_completed_ticket(&mut state);
            if let Some(bindless) = bindless.as_mut()
                && let Err(error) = bindless.tables.catch_up(state.table_pins)
            {
                latch_failure(
                    &mut state,
                    format!("bindless table catch-up failed: {error}"),
                );
            }
            membership_dirty |= release_retired(
                &mut state,
                &mut displaced,
                &mut wake_room,
                bindless.as_mut(),
                &mut residency_budget,
                &mut membership_edits,
            );
        }
        if membership_dirty && let Some(bindless) = bindless.as_mut() {
            bindless.commit();
        }
        {
            let mut state = self.state.borrow_mut();
            state.residency_changes_last_pass = membership_edits;
            state.residency_commits_last_pass = usize::from(membership_dirty);
        }
        drop(displaced);
        if wake_room {
            self.wake_room();
        }
    }

    /// Opens the single building frame ticket.
    pub fn begin_frame(&self) -> Result<FrameTicket<'_, K>, LedgerError> {
        let table_version = self
            .bindless
            .borrow()
            .as_ref()
            .map(|bindless| bindless.tables.current());
        let mut state = self.state.borrow_mut();
        state.frames_begun = true;
        if state.ending || state.failure_latched {
            return Err(LedgerError::Ended);
        }
        reap_completed_ticket(&mut state);
        if state.ending || state.failure_latched {
            return Err(LedgerError::Ended);
        }
        if state.building || state.submitting {
            return Err(LedgerError::TicketBusy);
        }
        state.building = true;
        if let Some(version) = table_version {
            state.table_pins[version] += 1;
        }
        let spare_resolved = state.spare_resolved.take().unwrap_or_default();
        let spare_pinned = state.spare_pinned.take().unwrap_or_default();
        Ok(FrameTicket {
            ledger: self,
            pins: RefCell::new(Vec::new()),
            pinned: RefCell::new(spare_pinned),
            resolved: RefCell::new(spare_resolved),
            completion: RefCell::new(None),
            table_version,
            phase: Cell::new(TicketPhase::Building),
        })
    }

    /// Switches on one deliberate defect of the ticket-map reuse (the negative controls of its checks; built only with the
    /// `spare-faults` feature).
    #[cfg(feature = "spare-faults")]
    #[doc(hidden)]
    pub fn test_spare_fault(&self, fault: SpareFault) {
        let mut state = self.state.borrow_mut();
        match fault {
            SpareFault::SkipClear => state.faults.skip_clear = true,
            SpareFault::KeepOversized => state.faults.keep_oversized = true,
            SpareFault::ExplicitOnly => state.faults.explicit_only = true,
            SpareFault::AlwaysApply => state.faults.always_apply = true,
        }
    }

    /// Sets how many entries a ticket's map may have held for the ledger to keep it (empty, with its capacity) for the next ticket;
    /// 0, the default, keeps none. The scene sets it to the most distinct keys one frame resolves.
    ///
    /// It can be set **once, and only before the first [`begin_frame`](Self::begin_frame)** (whether or not that call succeeded), so
    /// the limit never changes while a ticket or a kept map can exist and the capacity bound it gives holds for the ledger's life.
    pub fn set_spare_limit(&self, entries: usize) -> Result<(), LedgerError> {
        let mut state = self.state.borrow_mut();
        if !faults(&state).always_apply
            && (state.spare_limit_set || state.frames_begun || state.building || state.submitting)
        {
            return Err(LedgerError::SpareLimitFixed);
        }
        state.spare_limit = entries;
        state.spare_limit_set = true;
        Ok(())
    }

    /// Proves worker, uploads and frame outcomes against one absolute deadline.
    pub fn prove(&self, deadline: Instant) -> LedgerProof {
        self.state.borrow_mut().ending = true;
        {
            let state = self.state.borrow();
            let reason = if state.building || state.submitting {
                Some("frame ticket is building or submitting")
            } else if !state.uncertain.is_empty() {
                Some("frame outcome is uncertain")
            } else {
                None
            };
            if let Some(reason) = reason {
                return LedgerProof {
                    ledger_id: self.id,
                    store: None,
                    complete: false,
                    reason: Some(reason.to_owned()),
                };
            }
        }
        loop {
            let pending = self
                .state
                .borrow()
                .pending
                .as_ref()
                .is_some_and(|ticket| !ticket.completion.is_done());
            if !pending {
                let mut state = self.state.borrow_mut();
                reap_completed_ticket(&mut state);
                break;
            }
            let now = Instant::now();
            if now >= deadline {
                return LedgerProof {
                    ledger_id: self.id,
                    store: None,
                    complete: false,
                    reason: Some("frame token remained outstanding".to_owned()),
                };
            }
            std::thread::sleep(
                deadline
                    .saturating_duration_since(now)
                    .min(Duration::from_millis(1)),
            );
        }
        let store = self
            .owner
            .borrow_mut()
            .as_mut()
            .map(|owner| owner.prove(deadline));
        let Some(store) = store else {
            return LedgerProof {
                ledger_id: self.id,
                store: None,
                complete: false,
                reason: Some("upload owner already released".to_owned()),
            };
        };
        let complete = store.is_complete();
        let reason = if store.is_complete() {
            None
        } else {
            Some("upload worker or token remained outstanding".to_owned())
        };
        LedgerProof {
            ledger_id: self.id,
            store: Some(store),
            complete,
            reason,
        }
    }

    /// Releases revisions first and the upload store second, only with this ledger's complete proof.
    pub fn release(&self, proof: LedgerProof) -> Result<(), String> {
        if proof.ledger_id != self.id || !proof.complete {
            return Err(proof
                .reason
                .unwrap_or_else(|| "proof incomplete or belongs to another ledger".to_owned()));
        }
        if self.released.get() {
            return Ok(());
        }
        let store = proof
            .store
            .ok_or_else(|| "proof has no upload-store component".to_owned())?;
        let mut displaced = Vec::new();
        {
            let mut state = self.state.borrow_mut();
            let mut bindless = self.bindless.borrow_mut();
            for (_, mut entry) in state.keys.drain() {
                for (_, mut revision) in entry.revisions.drain() {
                    if let Some(texture) = revision.texture.take() {
                        if let Some(bindless) = bindless.as_mut() {
                            bindless.residency.remove(texture.metal());
                        }
                        displaced.push(texture);
                    }
                }
            }
            if let Some(bindless) = bindless.as_mut() {
                if let Some(checker) = bindless.checker.take() {
                    bindless.residency.remove(checker);
                }
                bindless.tables.remove_residency(&mut bindless.residency);
                bindless.commit();
            }
            // Completed but not yet admitted textures have no residency membership; drop them with the proven ledger.
            state.completed_pending.clear();
            state.committed.clear();
            state.compat_hold = None;
            state.pending.take();
            state.baseline_charges = 0;
            state.extra_charges = 0;
            state.live_pins = 0;
        }
        // Detach the set only after its removals are committed, and before releasing its textures.
        drop(self.bindless.borrow_mut().take());
        drop(displaced);
        if let Some(owner) = self.owner.borrow_mut().as_mut() {
            owner.release(store);
        }
        self.released.set(true);
        Ok(())
    }

    /// Performs proof then release with one deadline.
    pub fn shutdown(&self, deadline: Instant) -> LedgerCleanup {
        let proof = self.prove(deadline);
        if !proof.complete {
            return LedgerCleanup::Unproven {
                reason: proof
                    .reason
                    .unwrap_or_else(|| "ledger proof incomplete".to_owned()),
            };
        }
        match self.release(proof) {
            Ok(()) => LedgerCleanup::Proven,
            Err(reason) => LedgerCleanup::Unproven { reason },
        }
    }

    /// The upload store's counters alone (cumulative uploads and texture creations included): constant work, unlike
    /// [`stats`](Self::stats), which also counts every revision.
    #[must_use]
    pub fn upload_stats(&self) -> TextureStats {
        self.owner
            .borrow()
            .as_ref()
            .map(TextureOwner::stats)
            .unwrap_or_default()
    }

    /// The revisions adopted over the ledger's life and the times (`CLOCK_UPTIME_RAW` ns) of the first and the latest boundary that
    /// adopted any: a light read, for the presenter's timing record.
    #[must_use]
    pub fn adoption_counts(&self) -> (u64, u64, u64) {
        let state = self.state.borrow();
        (
            state.adoptions_total,
            state.first_adopted_ns,
            state.last_adopted_ns,
        )
    }

    /// Returns bounded ledger and upload-store counters.
    #[must_use]
    pub fn stats(&self) -> LedgerStats {
        let ledger_state = self.state.borrow();
        let mut stats = LedgerStats {
            baseline_charges: ledger_state.baseline_charges,
            extra_revisions: ledger_state.extra_charges,
            extra_revisions_peak: ledger_state.extra_peak,
            refused_key_retiring: ledger_state.refused_key_retiring,
            refused_protocol: ledger_state.refused_protocol,
            adoptions_last_boundary: ledger_state.adoptions_last,
            adoptions_peak_boundary: ledger_state.adoptions_peak,
            adoptions_total: ledger_state.adoptions_total,
            first_adopted_ns: ledger_state.first_adopted_ns,
            last_adopted_ns: ledger_state.last_adopted_ns,
            live_pins: ledger_state.live_pins,
            tickets_building: usize::from(ledger_state.building),
            tickets_submitting: usize::from(ledger_state.submitting),
            tickets_submitted_pending: usize::from(ledger_state.pending.is_some()),
            tickets_uncertain: ledger_state.uncertain.len(),
            releases: ledger_state.releases,
            compat_held_revision: ledger_state.compat_hold.map_or(0, |id| id.revision),
            ..LedgerStats::default()
        };
        stats.spare_ticket_entries = ledger_state
            .spare_resolved
            .as_ref()
            .map_or(0, FrameMap::len)
            + ledger_state.spare_pinned.as_ref().map_or(0, FrameSet::len);
        stats.spare_ticket_capacity = ledger_state
            .spare_resolved
            .as_ref()
            .map_or(0, FrameMap::capacity)
            + ledger_state
                .spare_pinned
                .as_ref()
                .map_or(0, FrameSet::capacity);
        stats.residency_changes_last_pass = ledger_state.residency_changes_last_pass;
        stats.residency_commits_last_pass = ledger_state.residency_commits_last_pass;
        for entry in ledger_state.keys.values() {
            for rev in entry.revisions.values() {
                match rev.state {
                    RevisionState::InFlight => stats.in_flight += 1,
                    RevisionState::Prepared => stats.prepared += 1,
                    RevisionState::Committed => stats.committed_waiting_for_boundary += 1,
                    RevisionState::Active => stats.active += 1,
                    RevisionState::Retired => stats.retired += 1,
                }
            }
        }
        if let Some(owner) = self.owner.borrow().as_ref() {
            stats.upload = owner.stats();
        }
        stats
    }

    pub(super) fn wake_room(&self) {
        if let Some(wake) = &self.wakes.room {
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| wake()));
        }
    }
}

impl<K: Copy + Eq + Hash + Send + 'static> Drop for TextureLedger<K> {
    fn drop(&mut self) {
        if self.released.get() {
            return;
        }
        let state = std::mem::take(self.state.get_mut());
        std::mem::forget(state);
        if let Some(owner) = self.owner.get_mut().take() {
            std::mem::forget(owner);
        }
        std::mem::forget(self.bindless.get_mut().take());
    }
}
