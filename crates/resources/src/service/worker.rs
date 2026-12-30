//! Job dispatch, completion acceptance, deferral, and inline finishing for [`super::ResourceService`].

use std::sync::Arc;
use std::sync::atomic::Ordering;

use crate::ledger::{BudgetKind, Ledger, Shortfall};
use crate::registry::{HandleError, Lifecycle, TextureKey, TextureRef};

#[cfg(test)]
use super::core::Stage;
use super::core::{Core, Deferred, Owed, Retry};
use super::errors::AdmitError;
use super::jobs::{Job, JobOutput, JobResult, JobWork, TextureStatus};
use super::state::{Discards, ErrorKind, Request, ResourceState, Sized, Source, Ticket};
use super::{JOB_VISITS, Mode, ResourceService};

/// The capacity refusal of `budget`.
pub(super) fn capacity(budget: BudgetKind, short: Shortfall) -> AdmitError {
    AdmitError::Capacity {
        budget,
        requested: short.requested,
        available: short.available,
    }
}

/// Whether the decision recorded no deferral (a decision that never came counts as none).
pub(super) fn verdict_not_deferred(verdict: Option<&Verdict>) -> bool {
    verdict.is_none_or(|verdict| verdict.deferral.is_none())
}

/// A queued request replaced in place: its source is dropped later (outside the locks), and its job slot and place are
/// handed to the new request.
pub(super) fn take_over(old: Request, discards: &mut Discards) -> (Ticket, u64) {
    let Request {
        source,
        ticket,
        stamp,
        ..
    } = old;
    if let Source::Pixels(pixels) = source {
        discards.pixels.push(pixels);
    }
    (ticket, stamp)
}

/// After a request was (re)queued on `key`'s resource: a deferred request it replaces leaves the deferred queue (and
/// file admission reopens if that empties it); a resource with no job executing goes into its queue unless it is in one
/// already (a replaced request keeps its place); the loaders are woken.
pub(super) fn requeue(
    core: &mut Core,
    ledger: &Ledger,
    key: TextureKey,
    file: bool,
    runnable: bool,
    owed: &mut Owed,
) {
    if core.undefer(key) {
        core.settle(ledger);
    }
    if runnable && !core.is_queued(key) {
        owed.jobs = core.jobs.is_empty() && core.file_jobs.is_empty();
        if file {
            core.push_file_job(key);
        } else {
            core.push_job(key);
        }
    }
    owed.loaders = true;
}

/// Where a finished job's output lands.
#[derive(Clone, Copy)]
pub(super) struct Landing {
    pub(super) revision: u64,
    /// Whether the result is accepted: a live resource, the service open, the revision still the requested one.
    pub(super) accept: bool,
    /// The admission stamp a deferred request takes.
    pub(super) deferred_stamp: u64,
}

/// What recording a job's result did.
pub(super) struct Recorded {
    /// A finished revision now waits for upload.
    pub(super) upload: bool,
    /// The job was deferred: the epoch read before its refused attempt.
    pub(super) deferral: Option<u64>,
}

/// Records a finished job's output in the resource under the registry lock (the acceptance decision): shown at once
/// (headless), waiting for upload, an error, or a deferral that puts the request back with its job slot; a result that is
/// not accepted goes to `discards` to be dropped outside the locks.
pub(super) fn record_result(
    state: &mut ResourceState,
    landing: Landing,
    ledger: &Arc<Ledger>,
    (result, ticket): (&mut Option<JobResult>, &mut Option<Ticket>),
    discards: &mut Discards,
) -> Recorded {
    let Landing {
        revision,
        accept,
        deferred_stamp,
    } = landing;
    let mut recorded = Recorded {
        upload: false,
        deferral: None,
    };
    match result.take() {
        Some(JobResult::Done(pixels)) if accept && state.headless => {
            state.show(
                Sized {
                    revision,
                    width: pixels.width(),
                    height: pixels.height(),
                },
                discards,
            );
            discards.revisions.push(pixels);
        }
        Some(JobResult::Done(pixels)) if accept => {
            if let Some(old) = state.waiting.replace(pixels) {
                discards.revisions.push(old);
            }
            recorded.upload = true;
        }
        Some(JobResult::Failed(failure)) if accept => {
            state.record_error(ledger, revision, ErrorKind::Job, failure.message, discards);
        }
        Some(JobResult::Deferred { epoch }) if accept => {
            // The request goes back into the resource with its job slot and metadata; nothing image-sized is held.
            if let Some(ticket) = ticket.take() {
                state.queued = Some(Request {
                    revision,
                    source: Source::File,
                    ticket,
                    stamp: deferred_stamp,
                });
                recorded.deferral = Some(epoch);
            }
        }
        Some(JobResult::Done(pixels)) => discards.revisions.push(pixels),
        Some(JobResult::Failed(failure)) => discards.strings.push(failure.message),
        Some(JobResult::Deferred { .. }) | None => {}
    }
    recorded
}

/// How a job ended, as `complete` hands it to the bookkeeping under the service lock.
#[derive(Clone, Copy)]
pub(super) struct Ended {
    pub(super) key: TextureKey,
    pub(super) revision: u64,
    pub(super) seq: u64,
    pub(super) retry: bool,
}

/// What a decision made under the registry lock tells the service to do next.
#[derive(Default)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent facts about one decision"
)]
pub(super) struct Verdict {
    /// A finished revision was queued for upload.
    pub(super) upload: bool,
    /// The resource has a queued successor that may now be taken.
    pub(super) successor: bool,
    /// The successor (or the resource) is a file resource.
    pub(super) file: bool,
    /// The resource is retiring and its executing job has ended: retirement may proceed.
    pub(super) retiring: bool,
    /// The retirement can be finished inline: the service is closed, the resource was drained from the registry's
    /// queue and nothing is left to wait for.
    pub(super) finish: bool,
    /// The job was deferred (the capacity epoch read before its refused attempt): its request waits in the resource.
    pub(super) deferral: Option<u64>,
}

/// What a loader thread should do next.
pub(crate) enum Work {
    /// Retirement work is pending: run [`ResourceService::maintain`].
    Retire,
    /// A job to run and complete.
    Job(Job),
    /// The pool is ending: leave the loop.
    Stop,
}

impl ResourceService {
    /// Passes through to the registry: whether `key` has live public ownership.
    ///
    /// # Errors
    ///
    /// [`HandleError`] as for [`crate::TextureRegistry::check`].
    pub fn check(&self, key: TextureKey) -> Result<(), HandleError> {
        self.shared.registry.check(key)
    }

    /// Passes through to the registry: a retained reference to the resource of `key` (it needs live public ownership).
    ///
    /// # Errors
    ///
    /// [`HandleError`] as for [`crate::TextureRegistry::retain`].
    pub fn retain(&self, key: TextureKey) -> Result<TextureRef<ResourceState>, HandleError> {
        self.shared.registry.retain(key)
    }

    /// Passes through to the registry: ends public ownership of `key`. When no reference remains the resource becomes
    /// retiring and the retirement work is flagged; [`maintain`](Self::maintain) does the rest.
    ///
    /// # Errors
    ///
    /// [`HandleError`] as for [`crate::TextureRegistry::release`].
    pub fn release(&self, key: TextureKey) -> Result<(), HandleError> {
        self.shared.registry.release(key)
    }

    /// A snapshot of the resource of `key`, whatever its ownership; it never waits.
    ///
    /// # Errors
    ///
    /// [`HandleError::Foreign`], or [`HandleError::Stale`] once the resource's retirement has finished.
    pub fn status(&self, key: TextureKey) -> Result<TextureStatus, HandleError> {
        self.shared
            .registry
            .with_entry_value(key, |state| state.status())
    }

    /// A snapshot of the resource a retained reference holds; it never waits.
    #[must_use]
    pub fn status_of(&self, reference: &TextureRef<ResourceState>) -> TextureStatus {
        reference.with_value(|state| state.status())
    }

    // -----------------------------------------------------------------------------------------
    // The stepped executor
    // -----------------------------------------------------------------------------------------

    /// Hands out the oldest queued request as a [`Job`]: it becomes executing. Jobs come out FIFO across resources and
    /// never two at once for one resource.
    ///
    /// File jobs are taken in order too, but only while the deferred queue is empty and no retry is in flight; a CPU
    /// request may go ahead of a file job that has to wait (its bytes were reserved at admission). When the deferred
    /// queue's front is eligible (the capacity epoch changed since its refused attempt) it is handed out first, alone,
    /// as a retry.
    ///
    /// The step is bounded: it looks at no more than eight queued resources, the ones whose retirement the
    /// registry has begun and [`maintain`](Self::maintain) has not yet cleaned up being the only ones it can pass
    /// over. If that budget ends before a job is found while work is still queued, the jobs wake is called again, so
    /// the work is not lost and the caller is asked to come back.
    #[must_use]
    pub fn take_job(&self) -> Option<Job> {
        let mut core = self.shared.lock();
        let (job, more) = self.take_locked(&mut core);
        drop(core);
        if more {
            self.fire(Owed {
                jobs: true,
                ..Owed::default()
            });
        }
        job
    }

    /// `take_job` under the service lock. Also says whether the step's budget ended with eligible work still queued.
    pub(super) fn take_locked(&self, core: &mut Core) -> (Option<Job>, bool) {
        let epoch = self.shared.ledger.capacity.epoch();
        let mut job = None;
        let mut visits = 0;
        // A deferred job whose bytes may have returned goes first, alone: the front, by take order.
        while job.is_none() && visits < JOB_VISITS && core.front_eligible(epoch) {
            visits += 1;
            let entry = core.deferred.remove(0);
            let taken = self
                .shared
                .registry
                .with_entry_lifecycle(entry.key, |life, state| {
                    if life == Lifecycle::Retiring || state.discard || state.executing.is_some() {
                        return None;
                    }
                    let request = state.queued.take()?;
                    state.executing = Some(request.revision);
                    Some(self.job_of(entry.key, request, state, entry.seq, true))
                })
                .ok()
                .flatten();
            if taken.is_some() {
                core.retrying = Some(Retry {
                    key: entry.key,
                    revision: entry.revision,
                });
                core.front_now = false;
            }
            // Otherwise the entry is retiring: `maintain` takes its request and returns the job slot.
            job = taken;
        }
        // Then the older head of the two ordinary queues. A file head waits while file admission is closed.
        while job.is_none() && visits < JOB_VISITS {
            let cpu = core.jobs.front();
            let file = if core.file_admission_open() {
                core.file_jobs.front()
            } else {
                None
            };
            let (key, is_file) = match (cpu, file) {
                (None, None) => break,
                (Some(key), None) => (key, false),
                (None, Some(key)) => (key, true),
                (Some(cpu), Some(file)) => {
                    if self.stamp_of(cpu) <= self.stamp_of(file) {
                        (cpu, false)
                    } else {
                        (file, true)
                    }
                }
            };
            if is_file {
                core.file_jobs.pop_front();
            } else {
                core.jobs.pop_front();
            }
            visits += 1;
            let seq = core.next_seq;
            job = self
                .shared
                .registry
                .with_entry_lifecycle(key, |life, state| {
                    if life == Lifecycle::Retiring || state.executing.is_some() || state.discard {
                        return None;
                    }
                    let request = state.queued.take()?;
                    state.executing = Some(request.revision);
                    Some(self.job_of(key, request, state, seq, false))
                })
                .ok()
                .flatten();
            if job.is_some() && is_file {
                core.next_seq += 1;
            }
        }
        core.settle(&self.shared.ledger);
        #[cfg(test)]
        {
            core.visited += visits;
        }
        let more = job.is_none()
            && (!core.jobs.is_empty()
                || (core.file_admission_open() && !core.file_jobs.is_empty())
                || core.front_eligible(epoch));
        (job, more)
    }

    /// The admission stamp of `key`'s queued request (zero for a queued entry that has none: it is passed over first).
    pub(super) fn stamp_of(&self, key: TextureKey) -> u64 {
        self.shared
            .registry
            .with_entry_value(key, |state| {
                state.queued.as_ref().map(|request| request.stamp)
            })
            .ok()
            .flatten()
            .unwrap_or(0)
    }

    /// The job of `request` on `key`'s resource.
    pub(super) fn job_of(
        &self,
        key: TextureKey,
        request: Request,
        state: &ResourceState,
        seq: u64,
        retry: bool,
    ) -> Job {
        let Request {
            revision,
            source,
            ticket,
            ..
        } = request;
        let (work, seq) = match source {
            Source::Pixels(pixels) => (JobWork::Pixels(pixels), 0),
            Source::File => (
                JobWork::File {
                    name: state
                        .file
                        .as_ref()
                        .map_or_else(|| Arc::from(""), |file| Arc::clone(&file.name)),
                },
                seq,
            ),
        };
        Job {
            key,
            revision,
            work,
            ticket,
            seq,
            retry,
            shared: Arc::clone(&self.shared),
        }
    }

    /// **For the loader threads only** (it blocks): the next thing a loader should do, sleeping until there is
    /// something. The runnable predicate is evaluated under the service lock, and every notifier changes the state it
    /// reads under that lock or takes it before notifying, so no wake is lost and nothing polls or sleeps on a timer:
    ///
    /// - the loaders are told to stop: [`Work::Stop`];
    /// - retirement work is pending: [`Work::Retire`];
    /// - a job can be taken (see [`take_job`](Self::take_job): a CPU request; the deferred queue's front when the
    ///   capacity epoch changed since its refused attempt and no retry is in flight; a file request when the deferred
    ///   queue is empty and no retry is in flight): [`Work::Job`].
    ///
    /// A spurious or unrelated wake re-evaluates the predicate and never retries the front while the epoch is
    /// unchanged. Every other method of the service is non-blocking.
    pub(crate) fn wait_for_work(&self) -> Work {
        let mut core = self.shared.lock();
        loop {
            if core.loaders_stop {
                return Work::Stop;
            }
            if self.shared.notify.retirement_pending.load(Ordering::SeqCst) {
                return Work::Retire;
            }
            let (job, more) = self.take_locked(&mut core);
            if let Some(job) = job {
                return Work::Job(job);
            }
            if !more {
                // Counted while the lock is still held: a returner that wants to wake this loader needs the lock.
                #[cfg(test)]
                self.shared.waiting.fetch_add(1, Ordering::SeqCst);
                core = core.wait(&self.shared.wake);
                #[cfg(test)]
                self.shared.waiting.fetch_sub(1, Ordering::SeqCst);
            }
        }
    }

    /// Asks the loader threads to end (their `wait_for_work` returns [`Work::Stop`]) and wakes them.
    pub(crate) fn stop_loaders(&self) {
        self.shared.lock().loaders_stop = true;
        self.shared.wake.notify_all();
    }

    /// Lets loader threads run again (a pool being started; a stop that was only a failed start's clean-up).
    pub(crate) fn allow_loaders(&self) {
        self.shared.lock().loaders_stop = false;
    }

    /// Records that a loader thread ended by a failure of its loop outside any job.
    pub(crate) fn count_loop_failure(&self) {
        self.shared
            .counters
            .loop_failures
            .fetch_add(1, Ordering::SeqCst);
    }

    /// Records a job's output. A result that is superseded, or whose resource is retiring or whose service is closed or
    /// detached, is **discarded**: its pixels and reservations are dropped outside the locks and no content, readiness or
    /// error changes. Either way the job slot and the job's metadata return, the resource's executing-job bookkeeping is
    /// cleared, and a queued successor can be taken (or the retirement proceed).
    ///
    /// A file job's *deferral* (its reservation was refused while finished pixels were in transit) is an acceptance
    /// decision like this one, made under the registry lock: if the resource is retiring (its last reference dropped,
    /// not yet seen by [`maintain`](Self::maintain)) or the request is superseded, the job is discarded and its job
    /// slot returns; otherwise it joins the deferred queue, keeping its job slot and metadata and holding nothing
    /// image-sized.
    ///
    /// **After [`close`](Self::close)** (the pool's shutdown) a late completion may only clear its job's executing
    /// bookkeeping and return its job slot, job metadata and CPU bytes; it never queues an upload, changes a status,
    /// shows content or reopens admission. If it clears the last executing job of a retiring resource that
    /// `maintain` (or [`finish_teardown`](Self::finish_teardown)) had already drained and that waits for no backend
    /// proof, it finishes the retirement itself, inline; a resource not yet drained is left to the next drain.
    pub fn complete(&self, output: JobOutput) {
        let JobOutput {
            key,
            revision,
            ticket,
            seq,
            retry,
            result,
        } = output;
        let mut discards = Discards::default();
        let mut owed = Owed::default();
        let mut ticket = Some(ticket);
        let mut result = Some(result);
        let (finish, recorded) = {
            let mut core = self.shared.lock();
            let allowed = !core.closed && !core.detached;
            let inline = core.closed;
            let no_backend = self.shared.mode == Mode::Headless || core.detached;
            let deferred_stamp = if matches!(result, Some(JobResult::Deferred { .. })) {
                core.stamp()
            } else {
                0
            };
            let ledger = &self.shared.ledger;
            #[cfg(test)]
            let gate = self.shared.gate();
            let verdict = self
                .shared
                .registry
                .with_entry_lifecycle(key, |life, state| {
                    #[cfg(test)]
                    if let Some(gate) = &gate {
                        gate();
                    }
                    let cleared = state.executing == Some(revision);
                    if cleared {
                        state.executing = None;
                    }
                    let live = matches!(life, Lifecycle::Live { .. });
                    let accept = live && allowed && !state.discard && state.requested == revision;
                    let mut verdict = Verdict::default();
                    let recorded = record_result(
                        state,
                        Landing {
                            revision,
                            accept,
                            deferred_stamp,
                        },
                        ledger,
                        (&mut result, &mut ticket),
                        &mut discards,
                    );
                    verdict.upload = recorded.upload;
                    verdict.deferral = recorded.deferral;
                    verdict.file = state.file.is_some();
                    verdict.successor = cleared
                        && live
                        && !state.discard
                        && state.queued.is_some()
                        && verdict.deferral.is_none();
                    verdict.retiring = cleared && !live;
                    verdict.finish = verdict.retiring
                        && inline
                        && state.in_finishing
                        && state.executing.is_none()
                        && (state.backend_retired || no_backend);
                    if verdict.finish {
                        state.in_finishing = false;
                    }
                    verdict
                });
            // An entry that is gone (it cannot be, while a job executes) leaves nothing to record.
            let ended = Ended {
                key,
                revision,
                seq,
                retry,
            };
            self.after_decision(&mut core, ended, verdict.as_ref().ok(), &mut owed)
        };
        match result.take() {
            Some(JobResult::Done(pixels)) => discards.revisions.push(pixels),
            Some(JobResult::Failed(failure)) => discards.strings.push(failure.message),
            Some(JobResult::Deferred { .. }) | None => {}
        }
        if let Some(key) = finish {
            self.finish_inline(key, &mut discards);
            #[cfg(test)]
            self.shared.at(Stage::Finished, key);
        }
        #[cfg(test)]
        self.shared.at(Stage::Published, key);
        drop(discards);
        drop(ticket);
        self.fire(owed);
        #[cfg(test)]
        if recorded {
            self.shared.at(Stage::Recorded, key);
        }
        let _ = recorded;
        #[cfg(test)]
        self.shared.at(Stage::Completed, key);
    }

    /// What `complete` does under the service lock once the decision under the registry lock is made: the queues, the
    /// deferred queue, the retry's mark. Returns the key to finish inline, if any, and whether a deferral was recorded.
    pub(super) fn after_decision(
        &self,
        core: &mut Core,
        ended: Ended,
        decided: Option<&Verdict>,
        owed: &mut Owed,
    ) -> (Option<TextureKey>, bool) {
        let Ended {
            key,
            revision,
            seq,
            retry,
        } = ended;
        let ledger = &self.shared.ledger;
        let (mut finish, mut recorded) = (None, false);
        if let Some(verdict) = decided {
            if verdict.successor && !core.is_queued(key) {
                owed.jobs = core.jobs.is_empty() && core.file_jobs.is_empty();
                if verdict.file {
                    core.push_file_job(key);
                } else {
                    core.push_job(key);
                }
                owed.loaders = true;
            }
            if verdict.upload {
                // The finished revision takes its own place in upload order: the back of the queue, whatever
                // position an earlier, superseded revision of this resource had (it left the queue when it was
                // dropped).
                owed.uploads = core.uploads.is_empty();
                core.uploads.push_back(key);
            }
            if verdict.retiring {
                // A retiring resource's job ended: its retirement may be finishable now.
                core.blocked_streak = 0;
            }
            owed.retirements = verdict.retiring && !verdict.finish;
            if let Some(epoch) = verdict.deferral {
                // (3) The deferral is recorded under the service lock, in take order, and the flag is raised
                // again: a clear between the attempt and here loses nothing. (4) The comparison of the epoch
                // with the recorded one is the eligibility test itself, so a return at any point since the
                // attempt makes the front eligible.
                let at = core.deferred.partition_point(|entry| entry.seq < seq);
                core.deferred.insert(
                    at,
                    Deferred {
                        key,
                        revision,
                        seq,
                        epoch,
                    },
                );
                ledger.capacity.raise_deferral();
                self.shared
                    .counters
                    .deferrals
                    .fetch_add(1, Ordering::SeqCst);
                owed.loaders = true;
                recorded = true;
            }
            if verdict.finish {
                core.finishing.remove(key.slot());
                finish = Some(key);
            }
        }
        if retry && core.retrying == Some(Retry { key, revision }) {
            // The retry ended without having reserved (refused again, superseded, failed, discarded): its outcome
            // is decided. After a refusal that returned it to the queue it is the front again, not eligible until
            // the epoch changes; otherwise the next front is eligible at once.
            core.retrying = None;
            core.front_now = verdict_not_deferred(decided) && !core.deferred.is_empty();
            owed.loaders = true;
        }
        core.settle(ledger);
        (finish, recorded)
    }

    /// Finishes the retirement of `key` (drained, nothing left to wait for) on the calling thread, after the locks; the
    /// state is dropped later with `discards`. A refusal cannot happen by construction; if one does it is counted and
    /// asserted in debug builds, never ignored silently.
    pub(super) fn finish_inline(&self, key: TextureKey, discards: &mut Discards) {
        match self.shared.registry.finish_retirement(key) {
            Ok(state) => {
                self.shared
                    .counters
                    .inline_finished
                    .fetch_add(1, Ordering::SeqCst);
                discards.states.push(state);
            }
            Err(error) => {
                self.shared
                    .counters
                    .finish_refused
                    .fetch_add(1, Ordering::SeqCst);
                debug_assert!(false, "an inline retirement was refused: {error}");
            }
        }
    }

    // -----------------------------------------------------------------------------------------
    // The backend side
    // -----------------------------------------------------------------------------------------
}
