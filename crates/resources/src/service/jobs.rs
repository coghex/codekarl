//! Public status/stats value types, jobs, file loading, and job outputs.

use std::fmt;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
#[cfg(feature = "test-support")]
use std::sync::PoisonError;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::assets::OpenReserveError;
use crate::budget::DecodeLimits;
use crate::ledger::{BudgetKind, BudgetStats};
use crate::pixels::{CpuPixels, PixelRevision};
use crate::registry::{RegistryStats, TextureKey};
use crate::unwind;

use super::core::Shared;
#[cfg(test)]
use super::core::Stage;
use super::errors::AdmitError;
use super::state::Ticket;

// ---------------------------------------------------------------------------------------------
// Public value types
// ---------------------------------------------------------------------------------------------

/// A resource's state, in the precedence order of the design: a shown revision makes it `Ready` (`CpuReady` headless)
/// even while a replacement is in flight, committed or failed; otherwise a committed revision awaiting adoption is
/// `Uploading`; otherwise `Failed` if the latest request failed, else `Pending` (queued), `Decoding` (executing) or
/// `Uploading` (waiting for upload, or taken).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatusState {
    /// Queued, not yet taken by a job.
    Pending,
    /// A job is executing.
    Decoding,
    /// Waiting for upload, taken by the backend, or committed and awaiting adoption.
    Uploading,
    /// Headless: a revision finished and is shown.
    CpuReady,
    /// A revision was adopted by the backend.
    Ready,
    /// The latest request failed and nothing is shown.
    Failed,
}

/// The shown revision and its size.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShownRevision {
    /// The revision.
    pub revision: u64,
    /// Its width in pixels.
    pub width: u32,
    /// Its height in pixels.
    pub height: u32,
}

/// An error text: stored (charged to metadata while stored) or a fixed message used when the charge was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ErrorText {
    /// The stored text.
    Stored(Arc<str>),
    /// The fixed message for the kind of failure.
    Fixed(&'static str),
}

/// The last error, with the revision that failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResourceError {
    /// The revision whose job or upload failed.
    pub revision: u64,
    /// What went wrong (at most [`crate::MAX_ERROR_BYTES`] bytes).
    pub text: ErrorText,
}

impl ResourceError {
    /// The text.
    #[must_use]
    pub fn message(&self) -> &str {
        match &self.text {
            ErrorText::Stored(text) => text,
            ErrorText::Fixed(text) => text,
        }
    }
}

/// A snapshot of a resource (never a wait).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextureStatus {
    /// The state.
    pub state: StatusState,
    /// The latest admitted revision.
    pub requested: u64,
    /// The latest revision the backend committed, if any.
    pub committed: Option<u64>,
    /// The latest adopted revision with its size, if any.
    pub shown: Option<ShownRevision>,
    /// The last error, if any.
    pub error: Option<ResourceError>,
}

/// The service's numbers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ServiceStats {
    /// Job slots.
    pub jobs: BudgetStats,
    /// CPU pixel bytes.
    pub cpu_pixels: BudgetStats,
    /// Metadata bytes.
    pub metadata: BudgetStats,
    /// The registry's counters.
    pub registry: RegistryStats,
    /// What the file sources and the loader threads have done.
    pub loaders: LoaderStats,
}

/// What the file sources and the loader threads have done.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LoaderStats {
    /// Jobs whose work panicked: each was caught and its request failed.
    pub job_panics: u64,
    /// Loader threads that ended by a failure of their loop outside any job.
    pub loop_failures: u64,
    /// File reservation attempts: the first of every file job and every retry.
    pub reservation_attempts: u64,
    /// Times a file job joined the deferred queue, a return after a refused retry included.
    pub deferrals: u64,
    /// File jobs in the deferred queue now.
    pub deferred_now: usize,
    /// File jobs whose decode finished over the service's life (read-only diagnostics: no behaviour depends on it).
    pub files_decoded: u64,
    /// The decoded pixel bytes of those files.
    pub decoded_bytes: u64,
    /// The most requests that waited in the service's request queues at once.
    pub queue_depth_peak: u64,
    /// Retirements finished inline, by a late completion or a late backend proof after the pool's shutdown.
    pub inline_finishes: u64,
    /// Inline retirements the registry refused (cannot happen by construction).
    pub inline_refusals: u64,
    /// Resources still referenced when `finish_teardown` ran.
    pub referenced_at_teardown: u64,
}

/// What `maintain` did.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Maintained {
    /// Retiring resources it started to clean up.
    pub started: usize,
    /// Resources whose retirement it finished (their slots are free at the next generation).
    pub finished: usize,
}

/// A finished revision waiting for the backend.
#[derive(Debug)]
pub struct UploadRequest {
    /// The texture.
    pub key: TextureKey,
    /// The revision.
    pub revision: u64,
    /// The pixels; dropping this `Arc` when the backend no longer needs the CPU bytes returns their reservation.
    pub pixels: Arc<PixelRevision>,
}

/// The answer of a compare-and-commit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommitOutcome {
    /// The revision is now the committed one; future frames may use it.
    Committed,
    /// Superseded, retiring, closed or detached: the backend retires its prepared native revision.
    Rejected,
}

/// Why a job failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JobFailure {
    /// What went wrong.
    pub message: String,
}

/// What a job runs.
pub(super) enum JobWork {
    /// The CPU work of a Rust buffer (the checks or the premultiplication).
    Pixels(CpuPixels),
    /// Opening and decoding the resource's file.
    File { name: Arc<str> },
}

/// A request handed to an executor: it names its key and revision and owns its source and its job slot. **It holds the
/// [`TextureKey`], never a [`crate::TextureRef`]**: a job holding a reference would keep the entry live, so releasing the last
/// public token and destroying the last quad would no longer begin retirement and cancel the job.
pub struct Job {
    pub(super) key: TextureKey,
    pub(super) revision: u64,
    pub(super) work: JobWork,
    pub(super) ticket: Ticket,
    /// The take sequence of a file job (zero for a CPU job): the order file jobs were taken in.
    pub(super) seq: u64,
    /// Whether this is the retry of a deferred file job.
    pub(super) retry: bool,
    pub(super) shared: Arc<Shared>,
}

impl Job {
    /// The texture.
    #[must_use]
    pub fn key(&self) -> TextureKey {
        self.key
    }

    /// The revision.
    #[must_use]
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// The job's work, with no lock held: the checks or the premultiplication of a Rust buffer, or, for a file, opening
    /// and decoding it under a CPU reservation made before the decoder allocates the image (a reservation refused
    /// while finished pixels are in transit makes the output a *deferral*, which [`super::ResourceService::complete`] turns
    /// into a wait for those bytes). A file job takes the service lock only for one brief moment, between the
    /// decoder's header checks and its allocation, and only when it is the retry of a deferred job.
    ///
    /// A panic in the work is caught here: the request fails with a bounded message naming it, its reservations
    /// return as the work unwinds, the payload is disposed of without unwinding again, and the caller gets an output
    /// like any other.
    #[must_use]
    pub fn run(self) -> JobOutput {
        let Self {
            key,
            revision,
            work,
            ticket,
            seq,
            retry,
            shared,
        } = self;
        let outcome = catch_unwind(AssertUnwindSafe(|| {
            #[cfg(test)]
            shared.at(Stage::Run, key);
            match work {
                JobWork::Pixels(pixels) => match pixels.into_revision(key, revision) {
                    Ok(revision) => JobResult::Done(revision),
                    Err(message) => JobResult::Failed(JobFailure { message }),
                },
                JobWork::File { name } => load_file(&shared, &name, key, revision, retry),
            }
        }));
        let result = match outcome {
            Ok(result) => result,
            Err(payload) => {
                let text = unwind::message(&payload);
                unwind::dispose(payload);
                shared.counters.job_panics.fetch_add(1, Ordering::SeqCst);
                JobResult::Failed(JobFailure {
                    message: format!("the loader panicked: {text}"),
                })
            }
        };
        #[cfg(test)]
        shared.at(Stage::Ran, key);
        JobOutput {
            key,
            revision,
            ticket,
            seq,
            retry,
            result,
        }
    }
}

impl fmt::Debug for Job {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Job")
            .field("key", &self.key)
            .field("revision", &self.revision)
            .finish_non_exhaustive()
    }
}

/// A refused CPU reservation of a file job.
pub(super) struct Refusal {
    pub(super) requested: u64,
    pub(super) available: u64,
    /// The capacity epoch read before the attempt.
    pub(super) epoch: u64,
    /// Whether finished pixels were in transit, so the bytes may return without any loader's help.
    pub(super) deferrable: bool,
}

/// Adds `by` to a diagnostics counter, stopping at the maximum instead of wrapping (a counter at the maximum is a lower bound).
pub(super) fn bump(counter: &AtomicU64, by: u64) {
    let _ = counter.fetch_update(Ordering::SeqCst, Ordering::SeqCst, |value| {
        Some(value.saturating_add(by))
    });
}

/// A file job's work: the reservation is made between the decoder's header checks and its allocation (`§7.2`).
pub(super) fn load_file(
    shared: &Arc<Shared>,
    name: &str,
    key: TextureKey,
    revision: u64,
    retry: bool,
) -> JobResult {
    let Some(assets) = shared.assets.as_ref() else {
        return JobResult::Failed(JobFailure {
            message: AdmitError::NoAssets.to_string(),
        });
    };
    let ledger = &shared.ledger;
    // A test may hold this job before it opens its path (feature `test-support`; no such check exists without it).
    #[cfg(feature = "test-support")]
    {
        let gate = shared
            .job_gate
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        if let Some(gate) = gate {
            gate.pass(name);
        }
    }
    let opened = assets.open_reserving(name, &DecodeLimits::SHIPPED, |bytes| {
        #[cfg(test)]
        shared.at(Stage::BeforeAttempt, key);
        shared.counters.attempts.fetch_add(1, Ordering::SeqCst);
        // (1) The epoch is read before the attempt.
        let epoch = ledger.capacity.epoch();
        match ledger.reserve(BudgetKind::CpuPixelBytes, bytes) {
            Ok(reservation) => {
                if retry {
                    shared.retry_reserved(key, revision);
                }
                #[cfg(test)]
                shared.at(Stage::Reserved, key);
                Ok(reservation)
            }
            Err(short) => {
                #[cfg(test)]
                shared.at(Stage::Refused, key);
                // Bytes in transit return without any loader's help. So do bytes that returned since the attempt
                // (the epoch moved): the refusal may already be stale, and a retry will settle it.
                let deferrable =
                    ledger.capacity.in_transit() > 0 || ledger.capacity.epoch() != epoch;
                #[cfg(test)]
                shared.at(Stage::Checked, key);
                if deferrable {
                    // (2) A return from here on must notify.
                    ledger.capacity.raise_deferral();
                    #[cfg(test)]
                    shared.at(Stage::FlagRaised, key);
                }
                Err(Refusal {
                    requested: short.requested,
                    available: short.available,
                    epoch,
                    deferrable,
                })
            }
        }
    });
    match opened {
        Ok((image, reservation)) => {
            // Read-only diagnostics: one more file decoded, and its decoded bytes.
            bump(&shared.counters.files_decoded, 1);
            bump(&shared.counters.decoded_bytes, image.pixels().len() as u64);
            JobResult::Done(PixelRevision::from_decoded(
                key,
                revision,
                image,
                reservation,
            ))
        }
        Err(OpenReserveError::Assets(error)) => JobResult::Failed(JobFailure {
            message: error.to_string(),
        }),
        Err(OpenReserveError::Refused(refusal)) if refusal.deferrable => JobResult::Deferred {
            epoch: refusal.epoch,
        },
        Err(OpenReserveError::Refused(refusal)) => JobResult::Failed(JobFailure {
            message: AdmitError::Capacity {
                budget: BudgetKind::CpuPixelBytes,
                requested: refusal.requested,
                available: refusal.available,
            }
            .to_string(),
        }),
    }
}

/// How a job ended.
pub(super) enum JobResult {
    /// It produced the revision.
    Done(Arc<PixelRevision>),
    /// It failed.
    Failed(JobFailure),
    /// A file job's reservation was refused while finished pixels were in transit: it waits for them to return.
    Deferred {
        /// The capacity epoch read before the refused attempt.
        epoch: u64,
    },
}

/// What a job produced, to hand to [`super::ResourceService::complete`].
pub struct JobOutput {
    pub(super) key: TextureKey,
    pub(super) revision: u64,
    pub(super) ticket: Ticket,
    pub(super) seq: u64,
    pub(super) retry: bool,
    pub(super) result: JobResult,
}

impl JobOutput {
    /// The texture.
    #[must_use]
    pub fn key(&self) -> TextureKey {
        self.key
    }

    /// The revision.
    #[must_use]
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// Whether the job succeeded.
    #[must_use]
    pub fn is_ok(&self) -> bool {
        matches!(self.result, JobResult::Done(_))
    }

    /// Whether the job waits for CPU bytes to return rather than having ended.
    #[must_use]
    pub fn is_deferred(&self) -> bool {
        matches!(self.result, JobResult::Deferred { .. })
    }
}

impl fmt::Debug for JobOutput {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("JobOutput")
            .field("key", &self.key)
            .field("revision", &self.revision)
            .field("ok", &self.is_ok())
            .field("deferred", &self.is_deferred())
            .finish_non_exhaustive()
    }
}
