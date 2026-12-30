//! Backend upload handoff, commit/adoption, maintenance, and teardown for [`super::ResourceService`].

use std::sync::atomic::Ordering;

use crate::registry::{Lifecycle, TextureKey};

use super::core::Owed;
use super::jobs::{CommitOutcome, Maintained, UploadRequest};
use super::state::{Discards, ErrorKind, Sized};
use super::{Mode, ResourceService, UPLOAD_SKIPS};

impl ResourceService {
    /// Moves at most `limit` revisions that finished their job and wait for upload to the backend, oldest first. The
    /// backend drops each `Arc<PixelRevision>` when it no longer needs the CPU bytes, which returns them.
    ///
    /// A step is bounded: it looks at no more than `limit` plus a fixed number of queued resources (the ones whose
    /// retirement has begun and [`maintain`](Self::maintain) has not yet cleaned up can only be passed over). A
    /// return smaller than `limit` therefore does not mean the queue is empty; when the budget ended with work
    /// still queued the uploads wake is called again.
    pub fn take_uploads(&self, out: &mut Vec<UploadRequest>, limit: usize) -> usize {
        // Reserved before the lock, so nothing below allocates under it.
        out.reserve(
            limit.min(usize::try_from(self.shared.limits.max_textures).unwrap_or(usize::MAX)),
        );
        let mut core = self.shared.lock();
        if core.detached {
            return 0;
        }
        // The step looks at no more than `limit` plus a fixed number of resources, whatever is queued behind them.
        let visit_budget = limit.saturating_add(UPLOAD_SKIPS);
        let mut moved = 0;
        let mut visits = 0;
        while moved < limit && visits < visit_budget {
            let Some(key) = core.uploads.pop_front() else {
                break;
            };
            visits += 1;
            let taken = self
                .shared
                .registry
                .with_entry_lifecycle(key, |life, state| {
                    if life == Lifecycle::Retiring {
                        return None;
                    }
                    let pixels = state.waiting.take()?;
                    state.taken = Some(Sized {
                        revision: pixels.revision(),
                        width: pixels.width(),
                        height: pixels.height(),
                    });
                    Some(UploadRequest {
                        key,
                        revision: pixels.revision(),
                        pixels,
                    })
                });
            if let Ok(Some(upload)) = taken {
                out.push(upload);
                moved += 1;
            }
        }
        #[cfg(test)]
        {
            core.visited += visits;
        }
        // The budget ended with work still queued: ask to be called again, so nothing is lost.
        let again = moved < limit && !core.uploads.is_empty();
        drop(core);
        if again {
            self.fire(Owed {
                uploads: true,
                ..Owed::default()
            });
        }
        moved
    }

    /// The compare-and-commit: commits `revision` only if it is the resource's current requested revision, the backend
    /// took it, and the resource is neither retiring (decided under the registry lock) nor closed nor detached. The
    /// committed revision may be used by future frames; it is shown only when [`adopted`](Self::adopted). Otherwise
    /// `Rejected`, and the backend retires its prepared native revision. The ordering is the lock's: a request admitted
    /// before the commit makes the candidate superseded; one admitted after it is a later replacement.
    #[must_use]
    pub fn try_commit(&self, key: TextureKey, revision: u64) -> CommitOutcome {
        let core = self.shared.lock();
        if core.closed || core.detached {
            return CommitOutcome::Rejected;
        }
        #[cfg(test)]
        let gate = self.shared.gate();
        let outcome = self
            .shared
            .registry
            .with_entry_lifecycle(key, |life, state| {
                #[cfg(test)]
                if let Some(gate) = &gate {
                    gate();
                }
                let taken = state.taken.filter(|taken| taken.revision == revision);
                if taken.is_some() {
                    state.taken = None;
                }
                match taken {
                    Some(taken) if life != Lifecycle::Retiring && state.requested == revision => {
                        state.committed = Some(taken);
                        CommitOutcome::Committed
                    }
                    _ => CommitOutcome::Rejected,
                }
            })
            .unwrap_or(CommitOutcome::Rejected);
        drop(core);
        outcome
    }

    /// The backend's acknowledgement that frames now use the committed revision: only then does it become the shown
    /// revision and the resource `ready` for it. An acknowledgement for anything but the current committed revision is
    /// ignored. An error older than the shown revision is cleared.
    pub fn adopted(&self, key: TextureKey, revision: u64) {
        let mut discards = Discards::default();
        {
            let core = self.shared.lock();
            #[cfg(test)]
            let gate = self.shared.gate();
            let _ = self
                .shared
                .registry
                .with_entry_lifecycle(key, |life, state| {
                    #[cfg(test)]
                    if let Some(gate) = &gate {
                        gate();
                    }
                    if life == Lifecycle::Retiring {
                        return;
                    }
                    if let Some(committed) = state.committed
                        && committed.revision == revision
                        && state.shown.is_none_or(|shown| shown.revision < revision)
                    {
                        state.show(committed, &mut discards);
                    }
                });
            drop(core);
        }
        drop(discards);
    }

    /// A resource-level upload failure (for example an over-budget texture). For the current requested revision it is
    /// recorded like a failed job: the committed and shown revisions are unchanged. For any other revision it is
    /// ignored. GPU failures that are not resource errors never come here.
    pub fn upload_failed(&self, key: TextureKey, revision: u64, message: &str) {
        let mut discards = Discards::default();
        {
            let core = self.shared.lock();
            let ledger = &self.shared.ledger;
            let message = message.to_owned();
            let _ = self
                .shared
                .registry
                .with_entry_lifecycle(key, |life, state| {
                    if life == Lifecycle::Retiring || state.requested != revision {
                        discards.strings.push(message);
                        return;
                    }
                    if state.taken.is_some_and(|taken| taken.revision == revision) {
                        state.taken = None;
                    }
                    state.record_error(ledger, revision, ErrorKind::Upload, message, &mut discards);
                });
            drop(core);
        }
        drop(discards);
    }

    /// Moves at most `limit` retiring resources the backend must retire (it calls [`retired`](Self::retired) for each
    /// once no native revision of that key remains in use) into `out`, oldest first.
    pub fn take_retirements(&self, out: &mut Vec<TextureKey>, limit: usize) -> usize {
        out.reserve(
            limit.min(usize::try_from(self.shared.limits.max_textures).unwrap_or(usize::MAX)),
        );
        let mut core = self.shared.lock();
        let mut moved = 0;
        while moved < limit {
            let Some(key) = core.backend_retire.pop_front() else {
                break;
            };
            out.push(key);
            moved += 1;
        }
        moved
    }

    /// The backend's proof that no native revision of the retiring `key` remains in use. After [`close`](Self::close)
    /// (the pool's shutdown) a proof that is the last thing a drained retiring resource waited for finishes its
    /// retirement inline; a resource not yet drained is left to the next drain.
    pub fn retired(&self, key: TextureKey) {
        let mut discards = Discards::default();
        let mut finish = false;
        let known = {
            let mut core = self.shared.lock();
            let inline = core.closed;
            let known = self
                .shared
                .registry
                .with_entry_lifecycle(key, |life, state| {
                    if life == Lifecycle::Retiring {
                        state.backend_retired = true;
                        finish = inline && state.in_finishing && state.executing.is_none();
                        if finish {
                            state.in_finishing = false;
                        }
                        true
                    } else {
                        false
                    }
                })
                .unwrap_or(false);
            if known {
                // This proof may unblock a finishing resource that `maintain` has already found blocked.
                core.blocked_streak = 0;
            }
            if finish {
                core.finishing.remove(key.slot());
            }
            known
        };
        if finish {
            self.finish_inline(key, &mut discards);
        }
        drop(discards);
        if known && !finish {
            self.fire(Owed {
                retirements: true,
                ..Owed::default()
            });
        }
    }

    /// The backend handoff closes (shutdown closes it before stopping the GPU). Afterwards no upload is offered,
    /// revisions waiting for upload are dropped, any later [`try_commit`](Self::try_commit) is rejected, job results are
    /// discarded, and retirement no longer waits for [`retired`](Self::retired). A headless service has no backend: this
    /// does nothing.
    pub fn detach_backend(&self) {
        if self.shared.mode == Mode::Headless {
            return;
        }
        let mut discards = Discards::default();
        let owed;
        {
            let mut core = self.shared.lock();
            if core.detached {
                return;
            }
            core.detached = true;
            core.blocked_streak = 0;
            while let Some(key) = core.uploads.pop_front() {
                let _ = self.shared.registry.with_entry_value(key, |state| {
                    if let Some(waiting) = state.waiting.take() {
                        discards.revisions.push(waiting);
                    }
                });
            }
            core.backend_retire.clear();
            owed = Owed {
                retirements: !core.finishing.is_empty(),
                ..Owed::default()
            };
        }
        drop(discards);
        self.fire(owed);
    }

    // -----------------------------------------------------------------------------------------
    // Retirement, close
    // -----------------------------------------------------------------------------------------

    /// Whether retirement work has been flagged (by the registry's retiring wake, a discarded completion, `retired` or
    /// `detach_backend`) since the last [`maintain`](Self::maintain).
    #[must_use]
    pub fn retirement_pending(&self) -> bool {
        self.shared.notify.retirement_pending.load(Ordering::SeqCst)
    }

    /// Processes retirement work, at most `limit` resources per step: for each newly retiring resource the queued
    /// request is dropped (pixels and reservations returned outside the locks), a revision waiting for upload is
    /// dropped, an executing job is marked discard-only, and in `Backend` mode with a backend attached the key is
    /// queued for [`take_retirements`](Self::take_retirements); then every retiring resource with no executing job
    /// and (`retired` received, or no backend) has its retirement finished: its slot is reusable at the next
    /// generation and its state is dropped outside every lock, returning its metadata charge. **No caller-side call is
    /// needed after the last reference drops** for this to be reachable.
    #[must_use]
    pub fn maintain(&self, limit: usize) -> Maintained {
        let cap = limit.min(usize::try_from(self.shared.limits.max_textures).unwrap_or(usize::MAX));
        let mut fresh: Vec<TextureKey> = Vec::with_capacity(cap);
        let mut ready: Vec<TextureKey> = Vec::with_capacity(cap);
        let mut discards = Discards::default();
        let mut owed = Owed::default();
        let mut done = Maintained::default();
        {
            let mut core = self.shared.lock();
            // Cleared before the registry is read: a wake after this point sets it again.
            self.shared
                .notify
                .retirement_pending
                .store(false, Ordering::SeqCst);
            self.shared.registry.drain_retiring(&mut fresh, limit);
            let more = fresh.len() >= limit && limit > 0;
            let backend = self.shared.mode == Mode::Backend && !core.detached;
            if !fresh.is_empty() {
                // New retirements: any blocked finishing resource may now be examined again.
                core.blocked_streak = 0;
            }
            for key in fresh.drain(..) {
                let _ = self.shared.registry.with_entry_lifecycle(key, |_, state| {
                    if let Some(request) = state.queued.take() {
                        discards.requests.push(request);
                    }
                    if let Some(waiting) = state.waiting.take() {
                        discards.revisions.push(waiting);
                    }
                    state.discard = true;
                    // A proof that arrived before this drain (the backend retiring on its own knowledge, after the
                    // pool's shutdown) is kept, not erased: the key is finished by this drain, not asked about again.
                    state.backend_retired = state.backend_retired || !backend;
                    state.in_finishing = true;
                });
                if backend {
                    owed.backend |= core.backend_retire.is_empty();
                    core.backend_retire.push_back(key);
                }
                // A retiring resource has no queued request and no waiting revision any more: it leaves the queues
                // at once (O(1) each), so they hold only live work.
                core.jobs.remove(key.slot());
                core.file_jobs.remove(key.slot());
                core.uploads.remove(key.slot());
                // A deferred job of a retiring resource is dropped wherever it is in the deferred queue (its request
                // was taken above); file admission reopens if that empties the queue.
                if core.undefer(key) {
                    owed.loaders = true;
                }
                core.finishing.push_back(key);
                done.started += 1;
            }
            let no_backend = self.shared.mode == Mode::Headless || core.detached;
            for _ in 0..core.finishing.len().min(limit) {
                let Some(key) = core.finishing.pop_front() else {
                    break;
                };
                let finishable = self.shared.registry.with_entry_lifecycle(key, |_, state| {
                    let finishable =
                        state.executing.is_none() && (state.backend_retired || no_backend);
                    if finishable {
                        state.in_finishing = false;
                    }
                    finishable
                });
                match finishable {
                    Ok(true) => ready.push(key),
                    Ok(false) => {
                        core.finishing.push_back(key);
                        core.blocked_streak += 1;
                    }
                    Err(_) => {}
                }
            }
            // The step is bounded, so work may be left unexamined: fresh retirements the registry still holds, or
            // finishing resources behind the ones this step looked at. Ask to be called again unless a whole scan
            // has found only blocked resources (then only an event that unblocks one asks again).
            let unexamined = core.blocked_streak < core.finishing.len();
            if limit > 0 && (more || unexamined) {
                owed.retirements = true;
            }
            core.settle(&self.shared.ledger);
        }
        for key in ready {
            if let Ok(state) = self.shared.registry.finish_retirement(key) {
                discards.states.push(state);
                done.finished += 1;
            }
        }
        drop(discards);
        self.fire(owed);
        done
    }

    /// Whether [`close`](Self::close) has run: a read of the closed flag, never waiting on anything but the service's own
    /// short lock. A caller that checks it and then admits can still lose a race with a `close` that lands in between; the
    /// admission then fails with [`super::AdmitError::Ended`] by itself.
    #[must_use]
    pub fn is_closed(&self) -> bool {
        self.shared.lock().closed
    }

    /// Ends the run: closes the registry (public ownership ends everywhere), refuses every later admission with
    /// [`super::AdmitError::Ended`], drops queued requests and revisions waiting for upload (returning their reservations), and
    /// marks executing jobs discard-only. Retirement, [`maintain`](Self::maintain), the backend side and
    /// [`detach_backend`](Self::detach_backend) keep working so teardown can finish. After every resource has retired
    /// and every job and `Arc<PixelRevision>` is gone, all three budgets are back to zero reserved.
    ///
    /// **Its bound.** `close` is the one caller-side method that is not O(1): it costs O(capacity) for the registry
    /// close plus O(Q) for the Q queued requests and waiting revisions. Under the locks it only flips flags and *moves*
    /// those items out; after releasing them it drops them on the caller's thread, so their CPU, job and metadata
    /// reservations have returned when `close` returns, and the caller's thread pays for freeing the dropped buffers. No
    /// wall-clock bound is claimed. Executing jobs' reservations return when their [`complete`](Self::complete) discards
    /// them; revisions the backend holds return when it drops its `Arc`s; resource states return through `maintain`.
    pub fn close(&self) {
        let mut discards = Discards::default();
        {
            let mut core = self.shared.lock();
            if core.closed {
                return;
            }
            core.closed = true;
            core.jobs.clear();
            core.file_jobs.clear();
            core.uploads.clear();
            // Deferred requests are in their resources' `queued` field, taken below with every other.
            core.deferred.clear();
            core.settle(&self.shared.ledger);
            self.shared.registry.for_each_entry(|_, _, state| {
                if let Some(request) = state.queued.take() {
                    discards.requests.push(request);
                }
                if let Some(waiting) = state.waiting.take() {
                    discards.revisions.push(waiting);
                }
            });
        }
        // Alone, after the service lock: the registry's retiring wake runs with no lock of ours held.
        self.shared.registry.close();
        drop(discards);
    }

    /// Ends the retirement of everything, once, **after** the loader pool's shutdown, after the backend is detached
    /// ([`detach_backend`](Self::detach_backend), so retirement waits for no backend) and after every holder of
    /// `TextureRef`s (the scene, its frames, the VMs) is gone. On the caller's thread it drains every retiring entry from
    /// the registry's queue, finishes each one with no executing job and no backend awaited (its state is dropped after
    /// the locks), and leaves the rest in the pending-finish set, in O(capacity) (stated, like [`close`](Self::close);
    /// it is [`maintain`](Self::maintain) with no limit). A key in the pending-finish set finishes inline, at its job's
    /// late [`complete`](Self::complete) or its backend's late [`retired`](Self::retired).
    ///
    /// An entry whose last `TextureRef` is dropped only **after** this call is outside the contract (the composition
    /// must not let that happen): [`super::ServiceStats::loaders`] reports how many entries were still referenced when it ran,
    /// so the case is visible and not silent.
    #[must_use]
    pub fn finish_teardown(&self) -> Maintained {
        let done = self.maintain(usize::MAX);
        self.shared.counters.referenced_at_teardown.store(
            u64::from(self.shared.registry.stats().live),
            Ordering::SeqCst,
        );
        done
    }
}
