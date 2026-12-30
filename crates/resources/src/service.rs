//! The resource service: a state machine with no threads of its own (`docs/scene-design.md` §4.3, §4.4, §5.1–5.3,
//! §6.1–6.2, §7.1–7.3, §8.3). The [`LoaderPool`](crate::LoaderPool) supplies the threads that run it; the service is
//! equally driven by hand (the stepped methods below), which is how most of its tests run it.
//!
//! # What it does
//!
//! Callers admit requests cheaply and transactionally ([`ResourceService::create_from_pixels`],
//! [`ResourceService::replace_pixels`]); a stepped executor turns each into an immutable [`PixelRevision`]
//! ([`ResourceService::take_job`], [`Job::run`], [`ResourceService::complete`]); a backend pulls finished revisions,
//! commits the current one by compare-and-commit and acknowledges that frames use it ([`ResourceService::take_uploads`],
//! [`ResourceService::try_commit`], [`ResourceService::adopted`]); and a retiring resource is cleaned up by
//! [`ResourceService::maintain`] and the backend's [`ResourceService::retired`], with no call from the code that dropped
//! its last reference.
//!
//! # Three revisions
//!
//! Each resource has a **requested** revision (the latest admitted), a **committed** one (the latest the backend
//! committed; frames may already use it) and a **shown** one (the latest the backend acknowledged; in a headless run,
//! the latest finished). `shown <= committed <= requested` whenever each exists. Readiness and the shown size refer
//! only to the shown revision: a commit never manufactures an adoption, and a failure never removes or advances one.
//!
//! # Locks
//!
//! One short service lock; the registry's lock is taken only inside it or alone, never the other way round. The
//! decision to accept a result, a commit or an adoption is made under the *registry* lock
//! ([`TextureRegistry::with_entry_lifecycle`]), nested inside the service lock, so a last-reference drop (which needs the
//! registry lock to make the entry retiring) falls either before the decision or after it: the decision is the
//! linearisation point. No pixel buffer, [`CpuPixels`], [`Job`], [`PixelRevision`] or resource state is dropped while
//! either lock is held, and no callback runs under either: values to drop are collected and dropped after the locks are
//! released, and the wakes are called after them. **Nothing waits** except the one method a loader thread sleeps in
//! ([`ResourceService::wait_for_work`]); every caller-side and backend-side method is non-blocking.
//!
//! # File sources and the CPU budget
//!
//! [`ResourceService::load`] admits a PNG file by name with no file-system call; the file is opened and decoded by a
//! job, with the decoded size reserved from the CPU budget before the decoder allocates it. A reservation refused
//! while finished pixels are still in transit (waiting for the backend, held by it) is not a failure: the job waits in
//! the **deferred queue** for those bytes to return, and is retried one at a time, in the order the jobs were taken,
//! when the capacity epoch has changed (`Capacity` in the ledger describes the handshake that loses no return). A
//! refusal with nothing in transit is a capacity error.

use std::fmt;
use std::sync::Arc;
#[cfg(test)]
use std::sync::PoisonError;
#[cfg(test)]
use std::sync::atomic::Ordering;

#[cfg(test)]
use crate::assets::Assets;
#[cfg(test)]
use crate::budget::MAX_SIDE;
#[cfg(test)]
use crate::ledger::{BudgetKind, LedgerIdsExhausted};
#[cfg(test)]
use crate::limits::{LimitsError, MAX_ERROR_BYTES, MAX_PATH_BYTES, ResourceLimits};
#[cfg(test)]
use crate::pixels::{CpuPixels, PixelRevision};
use crate::registry::TextureKey;
#[cfg(test)]
use crate::registry::{HandleError, TextureRef, TextureRegistry};

mod api;
mod core;
mod errors;
mod jobs;
mod state;
mod teardown;
mod worker;

use core::Shared;
#[cfg(test)]
use core::{Deferred, Retry};
#[cfg(test)]
pub(crate) use core::{Hook, Stage};
pub use errors::{AdmitError, Decoded, LegacyAdmitError, LegacyBudget, Refused, ServiceError};
#[cfg(test)]
use jobs::bump;
pub use jobs::{
    CommitOutcome, ErrorText, Job, JobFailure, JobOutput, LoaderStats, Maintained, ResourceError,
    ServiceStats, ShownRevision, StatusState, TextureStatus, UploadRequest,
};
pub use state::ResourceState;
#[cfg(test)]
use state::truncate;
use state::{Request, Ticket};
pub(crate) use worker::Work;

/// A wake: called after the locks are released, when a queue goes from empty to non-empty. A wake is not a delivery
/// (it may be spurious, and none is lost because the queues hold the work). It must be short and must not block.
pub type ServiceWake = Arc<dyn Fn() + Send + Sync>;

/// The optional wakes of a service.
#[derive(Clone, Default)]
pub struct ServiceWakes {
    /// A queued request is ready to be taken by [`ResourceService::take_job`].
    pub jobs: Option<ServiceWake>,
    /// A finished revision is ready for [`ResourceService::take_uploads`].
    pub uploads: Option<ServiceWake>,
    /// Retirement work is pending: the registry reported a retiring resource (so [`ResourceService::maintain`] has
    /// work), or the backend has something to retire ([`ResourceService::take_retirements`]).
    pub retirements: Option<ServiceWake>,
}

impl fmt::Debug for ServiceWakes {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ServiceWakes")
            .field("jobs", &self.jobs.is_some())
            .field("uploads", &self.uploads.is_some())
            .field("retirements", &self.retirements.is_some())
            .finish()
    }
}

/// Whether there is a backend.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// No backend: a finished job makes its revision shown at once with the state `cpu_ready`, and the pixels are
    /// dropped.
    Headless,
    /// A backend pulls finished revisions and acknowledges adoption.
    Backend,
}

/// Rounds up to a multiple of 64.
const fn round_up_64(bytes: usize) -> u64 {
    (bytes as u64).div_ceil(64) * 64
}

/// The metadata charged for one resource: the size of its record, of its key and of the queue entries that can name
/// it (a job, an upload and a retirement queue entry, and one finishing entry), rounded up to 64 bytes.
pub(crate) const RESOURCE_METADATA_BYTES: u64 =
    round_up_64(size_of::<ResourceState>() + 4 * size_of::<TextureKey>());

/// The metadata charged for one job (a queued or executing request): the size of its request, its output and its
/// reservations, rounded up to 64 bytes.
pub(crate) const JOB_METADATA_BYTES: u64 =
    round_up_64(size_of::<Request>() + size_of::<JobOutput>() + size_of::<Ticket>());

/// How many queued resources one [`ResourceService::take_job`] looks at. A queued resource whose retirement the
/// registry has begun (its last reference dropped, on a thread that never calls the service) can only be passed over,
/// and [`ResourceService::maintain`] removes it; the budget keeps one step's work independent of how many there are.
const JOB_VISITS: usize = 8;

/// How many queued resources one [`ResourceService::take_uploads`] may pass over, beyond the `limit` it was asked to
/// move: the same bound, for the same resources.
const UPLOAD_SKIPS: usize = 8;

/// The resource service: a cloneable handle on shared state (clones share one budget ledger, so their reservations are
/// interchangeable).
#[derive(Clone)]
pub struct ResourceService {
    shared: Arc<Shared>,
}

impl fmt::Debug for ResourceService {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ResourceService")
            .field("mode", &self.shared.mode)
            .field("ledger", &self.shared.ledger.id())
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod deferral_tests;
#[cfg(test)]
mod file_tests;
#[cfg(test)]
mod teardown_tests;
#[cfg(test)]
mod tests;

#[cfg(test)]
impl ResourceService {
    /// Runs `gate` inside the critical section of every acceptance (`complete`, `try_commit`, `adopted`), under the
    /// registry lock (tests only).
    pub(crate) fn set_gate(&self, gate: Option<Arc<dyn Fn() + Send + Sync>>) {
        *self
            .shared
            .gate
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = gate;
    }

    /// The lengths of the job, upload, backend-retirement and finishing queues (tests only).
    pub(crate) fn queue_lengths(&self) -> [usize; 4] {
        let core = self.shared.lock();
        [
            core.jobs.len(),
            core.uploads.len(),
            core.backend_retire.len(),
            core.finishing.len(),
        ]
    }

    /// The queued keys of the job queue and the upload queue, oldest first (tests only).
    pub(crate) fn queued_keys(&self) -> (Vec<TextureKey>, Vec<TextureKey>) {
        let core = self.shared.lock();
        (core.jobs.keys(), core.uploads.keys())
    }

    /// The work the queues have done so far, as `(queued resources examined by take_job and take_uploads, nodes the two
    /// queues have read or written)` (tests only: a deterministic measure, instead of a time).
    pub(crate) fn work_done(&self) -> (usize, usize) {
        let core = self.shared.lock();
        (core.visited, core.jobs.touches() + core.uploads.touches())
    }

    /// Installs the hook called at the points of the file job and loader protocols (tests only).
    pub(crate) fn set_hook(&self, hook: Option<Hook>) {
        *self
            .shared
            .hook
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = hook;
    }

    /// A loader thread is at the top of its loop (tests only).
    pub(crate) fn at_loop_top(&self) {
        self.shared.hook_call(Stage::LoopTop, None);
    }

    /// The deferred queue, front first, as `(key, revision, take sequence, epoch)` (tests only).
    pub(crate) fn deferred(&self) -> Vec<(TextureKey, u64, u64, u64)> {
        let core = self.shared.lock();
        core.deferred
            .iter()
            .map(|entry| (entry.key, entry.revision, entry.seq, entry.epoch))
            .collect()
    }

    /// Whether a retry is in flight, and the deferral flag (tests only).
    pub(crate) fn retry_state(&self) -> (bool, bool) {
        let core = self.shared.lock();
        (
            core.retrying.is_some(),
            self.shared.ledger.capacity.deferral(),
        )
    }

    /// Puts a deferral record in the deferred queue by take sequence (tests only: the state rules, on the state).
    pub(crate) fn plant_deferral(&self, key: TextureKey, revision: u64, seq: u64, epoch: u64) {
        let mut core = self.shared.lock();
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
    }

    /// Marks `key`'s `revision` as the retry in flight (tests only).
    pub(crate) fn plant_retry(&self, key: TextureKey, revision: u64) {
        self.shared.lock().retrying = Some(Retry { key, revision });
    }

    /// A retry's reservation succeeded (tests only: the call a file job makes between its header checks and its
    /// allocation).
    pub(crate) fn retry_reserved(&self, key: TextureKey, revision: u64) {
        self.shared.retry_reserved(key, revision);
    }

    /// Whether the deferred queue's front may be retried now (tests only).
    pub(crate) fn front_eligible_now(&self) -> bool {
        let epoch = self.shared.ledger.capacity.epoch();
        self.shared.lock().front_eligible(epoch)
    }

    /// How many loaders are waiting for work (tests only).
    pub(crate) fn waiting_loaders(&self) -> usize {
        self.shared.waiting.load(Ordering::SeqCst)
    }

    /// Holds the gap between a revision's return of bytes and its in-transit decrement (tests only).
    pub(crate) fn set_transit_hook(&self, hook: Option<Arc<dyn Fn() + Send + Sync>>) {
        self.shared.ledger.capacity.set_transit_pause(hook);
    }

    /// Wakes the loaders for no reason (tests only: a spurious wake).
    pub(crate) fn poke(&self) {
        self.shared.wake_loaders();
    }

    /// The capacity epoch (tests only).
    pub(crate) fn capacity_epoch(&self) -> u64 {
        self.shared.ledger.capacity.epoch()
    }

    /// Sets the requested revision of a resource (tests only: reaching `u64::MAX` takes 2^64 requests otherwise).
    pub(crate) fn force_requested(&self, key: TextureKey, requested: u64) {
        self.shared
            .registry
            .with_entry_value(key, |state| state.requested = requested)
            .expect("a live resource");
    }

    /// The registry (tests only).
    pub(crate) fn registry(&self) -> &TextureRegistry<ResourceState> {
        &self.shared.registry
    }
}
