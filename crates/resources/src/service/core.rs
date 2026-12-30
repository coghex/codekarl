//! Internal mutex-guarded queues, wake notifications, and shared service state.

use std::collections::VecDeque;
use std::ops::{Deref, DerefMut};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock, PoisonError, Weak};

use crate::assets::Assets;
use crate::ledger::Ledger;
use crate::limits::ResourceLimits;
use crate::queue::IndexedQueue;
use crate::registry::{TextureKey, TextureRegistry};

use super::state::ResourceState;
use super::{Mode, ServiceWakes};

// ---------------------------------------------------------------------------------------------
// The service
// ---------------------------------------------------------------------------------------------

/// The service lock's guard. In tests it also records, per thread, that the lock is held (`lockdebug`).
pub(super) struct Guard<'a, T> {
    pub(super) guard: MutexGuard<'a, T>,
    #[cfg(test)]
    pub(super) _held: crate::lockdebug::Held,
}

impl<T> Deref for Guard<'_, T> {
    type Target = T;

    fn deref(&self) -> &T {
        &self.guard
    }
}

impl<T> DerefMut for Guard<'_, T> {
    fn deref_mut(&mut self) -> &mut T {
        &mut self.guard
    }
}

impl<T> Guard<'_, T> {
    /// Waits on `condvar`, releasing the lock while it waits (in tests the thread does not count as holding it).
    pub(super) fn wait(self, condvar: &Condvar) -> Self {
        let Guard {
            guard,
            #[cfg(test)]
                _held: held,
        } = self;
        #[cfg(test)]
        drop(held);
        let guard = condvar.wait(guard).unwrap_or_else(PoisonError::into_inner);
        Guard {
            guard,
            #[cfg(test)]
            _held: crate::lockdebug::Held::new(),
        }
    }
}

/// A file job whose reservation was refused while finished pixels were in transit. Its request, with the job slot and
/// the job's metadata, waits in the resource's `queued` field; this is its place in the deferred queue.
pub(super) struct Deferred {
    pub(super) key: TextureKey,
    pub(super) revision: u64,
    /// The take sequence the job received when a loader took it: the order of the deferred queue.
    pub(super) seq: u64,
    /// The capacity epoch read before the refused attempt.
    pub(super) epoch: u64,
}

/// The one deferred job being retried: its outcome is not decided yet.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Retry {
    pub(super) key: TextureKey,
    pub(super) revision: u64,
}

/// What the service lock protects: the queues, the flags.
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent flags of one state under one lock"
)]
pub(super) struct Core {
    pub(super) closed: bool,
    pub(super) detached: bool,
    /// Resources with a queued CPU request and no executing job, oldest first. Each is in it once, and a resource
    /// whose request is dropped leaves it at once, so it holds only live work and `take_job` never scans stale
    /// entries.
    pub(super) jobs: IndexedQueue,
    /// The same for file requests. They are taken only while the deferred queue is empty and no retry is in flight.
    pub(super) file_jobs: IndexedQueue,
    /// File jobs waiting for CPU bytes to return, in take order (lowest sequence first). At most one per loader.
    pub(super) deferred: Vec<Deferred>,
    /// The deferred job being retried, if any: file admission stays closed until its outcome is decided.
    pub(super) retrying: Option<Retry>,
    /// The front of the deferred queue is eligible whatever the epoch (a retry was just decided, with bytes possibly
    /// left): set when a retry's reservation succeeds or fails for good, cleared when the front is taken.
    pub(super) front_now: bool,
    /// The next take sequence of a file job.
    pub(super) next_seq: u64,
    /// The next admission stamp (see [`Request::stamp`]).
    pub(super) next_stamp: u64,
    /// The most requests that waited in the two request queues at once (read-only diagnostics, updated under the lock the push
    /// already holds).
    pub(super) queue_peak: usize,
    /// The loader threads are asked to end.
    pub(super) loaders_stop: bool,
    /// Resources with a revision waiting for upload, oldest first. A superseded or dropped revision leaves the queue
    /// when it is dropped; a replacement takes its place at the back when its own job completes.
    pub(super) uploads: IndexedQueue,
    /// Retiring resources the backend must retire.
    pub(super) backend_retire: VecDeque<TextureKey>,
    /// Retiring resources whose clean-up has started and whose retirement is not finished (the *pending-finish set*:
    /// drained from the registry's FIFO, but blocked by a job still executing or a backend proof awaited). Each is in
    /// it once; a resource leaves it in O(1) when its retirement is finished inline.
    pub(super) finishing: IndexedQueue,
    /// How many finishing resources `maintain` has found blocked since the last event that could unblock one (a
    /// backend proof, a discarded completion, a detach, a new retirement). When it reaches the number of finishing
    /// resources a whole scan has found only blocked work, and `maintain` stops asking to be called again.
    pub(super) blocked_streak: usize,
    /// Queued resources examined by `take_job` and `take_uploads` so far (tests only).
    #[cfg(test)]
    pub(super) visited: usize,
}

impl Core {
    /// Queues a CPU request and notes the depth of the request queues.
    pub(super) fn push_job(&mut self, key: TextureKey) {
        self.jobs.push_back(key);
        self.queue_peak = self.queue_peak.max(self.jobs.len() + self.file_jobs.len());
    }

    /// Queues a file request and notes the depth of the request queues.
    pub(super) fn push_file_job(&mut self, key: TextureKey) {
        self.file_jobs.push_back(key);
        self.queue_peak = self.queue_peak.max(self.jobs.len() + self.file_jobs.len());
    }

    /// Whether the deferred queue's front may be retried now: nothing is being retried and the front's epoch is not the
    /// current one (or a retry was just decided).
    pub(super) fn front_eligible(&self, epoch: u64) -> bool {
        self.retrying.is_none()
            && self
                .deferred
                .first()
                .is_some_and(|front| self.front_now || front.epoch != epoch)
    }

    /// Whether a new file job may be taken from the ordinary queue.
    pub(super) fn file_admission_open(&self) -> bool {
        self.deferred.is_empty() && self.retrying.is_none()
    }

    /// The next admission stamp.
    pub(super) fn stamp(&mut self) -> u64 {
        let stamp = self.next_stamp;
        self.next_stamp += 1;
        stamp
    }

    /// Called wherever the deferred queue may have emptied: with no deferred job and no retry in flight the deferral flag
    /// is cleared (returners stop taking the service lock) and "eligible at once" lapses. Only under the service lock; a
    /// loader that raised the flag meanwhile raises it again as it records its deferral.
    pub(super) fn settle(&mut self, ledger: &Ledger) {
        if self.deferred.is_empty() {
            self.front_now = false;
            if self.retrying.is_none() {
                ledger.capacity.clear_deferral();
            }
        }
    }

    /// Takes `key` out of the deferred queue; whether it was there.
    pub(super) fn undefer(&mut self, key: TextureKey) -> bool {
        let before = self.deferred.len();
        self.deferred.retain(|entry| entry.key != key);
        self.deferred.len() != before
    }

    /// Whether `key` is in a queue of ready requests.
    pub(super) fn is_queued(&self, key: TextureKey) -> bool {
        self.jobs.contains(key.slot()) || self.file_jobs.contains(key.slot())
    }
}

/// Retirement work flagged by the registry's wake, and the wake hooks.
pub(super) struct Notify {
    pub(super) retirement_pending: AtomicBool,
    pub(super) wakes: ServiceWakes,
    /// The shared state the loader threads sleep in (set once, right after it exists).
    pub(super) shared: OnceLock<Weak<Shared>>,
}

impl Notify {
    pub(super) fn retirement_work(&self) {
        self.retirement_pending.store(true, Ordering::SeqCst);
        if let Some(wake) = &self.wakes.retirements {
            wake();
        }
        self.wake_loaders();
    }

    /// Wakes the loader threads (a no-op once the service is gone).
    pub(super) fn wake_loaders(&self) {
        if let Some(shared) = self.shared.get().and_then(Weak::upgrade) {
            shared.wake_loaders();
        }
    }
}

/// The numbers the loaders and the service keep outside the lock.
#[derive(Default)]
pub(super) struct Counters {
    /// Jobs whose work panicked (caught, the request failed).
    pub(super) job_panics: AtomicU64,
    /// Loader threads that ended by a failure of their loop outside any job.
    pub(super) loop_failures: AtomicU64,
    /// File reservation attempts (the first and every retry).
    pub(super) attempts: AtomicU64,
    /// File jobs that joined the deferred queue (the first deferral and every return to it).
    pub(super) deferrals: AtomicU64,
    /// Inline retirements the registry refused (cannot happen by construction).
    pub(super) finish_refused: AtomicU64,
    /// Retirements finished inline, by a late completion or a late backend proof.
    pub(super) inline_finished: AtomicU64,
    /// Entries still referenced when `finish_teardown` ran.
    pub(super) referenced_at_teardown: AtomicU64,
    /// File jobs whose decode finished (read-only diagnostics).
    pub(super) files_decoded: AtomicU64,
    /// The decoded pixel bytes of those files.
    pub(super) decoded_bytes: AtomicU64,
}

/// What the tests install to watch or hold the file job and loader protocols (tests only).
#[cfg(test)]
pub(crate) type Hook = Arc<dyn Fn(Stage, Option<TextureKey>) + Send + Sync>;

/// A point in the file job and loader protocols a test can hold or fail (tests only).
#[cfg(test)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Stage {
    /// The start of a job's work, inside its panic boundary.
    Run,
    /// The end of a job's work, after its panic boundary (the output is made).
    Ran,
    /// A file job, before it reads the capacity epoch and makes its reservation attempt.
    BeforeAttempt,
    /// A file job's reservation was granted (and a retry's mark cleared); the decoder has not allocated yet.
    Reserved,
    /// A file job's attempt was refused; nothing has been looked at yet.
    Refused,
    /// The refusal was judged (deferrable or not); the deferral flag is not yet set.
    Checked,
    /// The flag is set; the output has not reached `complete` yet.
    FlagRaised,
    /// `complete` has recorded a deferral (the locks are released).
    Recorded,
    /// A loader thread is at the top of its loop.
    LoopTop,
    /// `complete` finished a retirement inline; its discards and the job's slot are not yet dropped.
    Finished,
    /// `complete` has published the job's result and left its locks; the discards and the job's ticket are not yet
    /// dropped (the request may already read as ready while its slot and bytes are still charged).
    Published,
    /// A job's ticket has returned its slot; its metadata charge is not yet returned.
    SlotReturned,
    /// `complete` is done: the discards and the ticket are dropped and the owed wakes fired.
    Completed,
}

pub(super) struct Shared {
    pub(super) mode: Mode,
    pub(super) limits: ResourceLimits,
    pub(super) registry: TextureRegistry<ResourceState>,
    pub(super) ledger: Arc<Ledger>,
    pub(super) notify: Arc<Notify>,
    pub(super) core: Mutex<Core>,
    /// Where the loader threads sleep: paired with `core`, whose state is the predicate they wait for.
    pub(super) wake: Condvar,
    /// The configured assets root, if any.
    pub(super) assets: Option<Arc<Assets>>,
    pub(super) counters: Counters,
    /// Called inside an acceptance's critical section (tests only).
    #[cfg(test)]
    pub(super) gate: Mutex<Option<Arc<dyn Fn() + Send + Sync>>>,
    /// How many loaders are inside `wait_for_work`'s wait (tests only).
    #[cfg(test)]
    pub(super) waiting: std::sync::atomic::AtomicUsize,
    /// Called at the points of the file job and loader protocols (tests only).
    #[cfg(test)]
    pub(super) hook: Mutex<Option<Hook>>,
    /// The hold a test of a crate built on the service puts on named file jobs (feature `test-support` only).
    #[cfg(feature = "test-support")]
    pub(super) job_gate: Mutex<Option<Arc<crate::jobgate::JobGate>>>,
}

impl Shared {
    pub(super) fn lock(&self) -> Guard<'_, Core> {
        let guard = self.core.lock().unwrap_or_else(PoisonError::into_inner);
        Guard {
            guard,
            #[cfg(test)]
            _held: crate::lockdebug::Held::new(),
        }
    }

    /// Wakes every sleeping loader after the state they wait on changed. The lock is taken and released first, so a
    /// loader that has checked its predicate but not yet begun to wait (it holds the lock until it does) cannot miss
    /// the notification. Never called with a lock of this crate held.
    pub(super) fn wake_loaders(&self) {
        #[cfg(test)]
        crate::lockdebug::must_be_free();
        drop(self.lock());
        self.wake.notify_all();
    }

    /// A retry's reservation succeeded: its outcome is decided, so file admission may reopen and the next deferred
    /// job is eligible at once for one attempt.
    pub(super) fn retry_reserved(&self, key: TextureKey, revision: u64) {
        {
            let mut core = self.lock();
            if core.retrying == Some(Retry { key, revision }) {
                core.retrying = None;
                core.front_now = !core.deferred.is_empty();
                core.settle(&self.ledger);
            }
        }
        self.wake.notify_all();
    }

    #[cfg(test)]
    pub(super) fn at(&self, stage: Stage, key: TextureKey) {
        self.hook_call(stage, Some(key));
    }

    #[cfg(test)]
    pub(super) fn hook_call(&self, stage: Stage, key: Option<TextureKey>) {
        let hook = self
            .hook
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        if let Some(hook) = hook {
            hook(stage, key);
        }
    }

    #[cfg(test)]
    pub(super) fn gate(&self) -> Option<Arc<dyn Fn() + Send + Sync>> {
        self.gate
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

/// Which wakes to call once the locks are released.
#[derive(Default, Clone, Copy)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "one independent flag per wake"
)]
pub(super) struct Owed {
    pub(super) jobs: bool,
    pub(super) uploads: bool,
    /// Retirement work is pending: set the flag and call the wake.
    pub(super) retirements: bool,
    /// The backend's retirement queue went non-empty: call the wake (the flag is not set).
    pub(super) backend: bool,
    /// What the loader threads wait for changed: wake them.
    pub(super) loaders: bool,
}
