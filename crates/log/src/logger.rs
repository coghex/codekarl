//! The logger: a bounded queue, one writer thread and a sink.
//!
//! # Concurrency design
//!
//! Records are formatted in the calling thread and handed, whole, to one writer thread through a
//! bounded queue (`Mutex<Queue>`, with a *space* condition variable on the same mutex). The writer
//! is the only code that writes to the sink; it holds the queue lock only to swap the queued
//! records out, never during sink I/O, and notifies every space waiter after each take.
//!
//! There are three ways in:
//!
//! - [`Logger::log`] is **lossless and may wait**. It reads the settings and takes the queue lock
//!   with blocking calls (each first tries without waiting, so that a test can observe the
//!   collision), and when the queue is full and open it waits on the space condition variable,
//!   rechecking capacity and closure after every wake. It has no timeout: if the sink never makes
//!   progress, the emitter waits, as a program writing to a full pipe does. It drops a record only
//!   if the queue is closed (the sink failed), or the category is invalid or the message does not
//!   format.
//! - [`Logger::log_within`] waits like `log` but never past a deadline. It never calls a blocking
//!   lock, a blocking settings read or a condition-variable wait (`Condvar::wait_timeout` would
//!   re-acquire the queue mutex without a bound): it polls with `try_read` and `try_lock`, and on a
//!   full queue it releases the lock and parks for at most 1 ms. It returns at most about one
//!   attempt plus one park slice after its deadline whatever any other thread holds, and it can
//!   drop whenever admission cannot complete by then.
//! - [`Logger::try_log`] waits not at all: one `try_read`, a bounded number of `try_lock`
//!   attempts, and an immediate drop if the queue is full or closed. It can drop under ordinary
//!   lock contention.
//!
//! **Control-path rule.** Code that owns deadlines, cancellation or the process exit (a
//! supervisor, a runtime's lifecycle, the executable's main thread, the panic hook) must emit every
//! record, ordinary progress and failure records included, through `log_within` (or `try_log`
//! where no wait at all is acceptable), never through the waiting `log`: a full queue behind a
//! stalled sink would otherwise stall the code that is supposed to enforce the deadlines. The
//! deadline is the earlier of a preferred allowance (100 ms unless the caller configures another)
//! and the code's own next deadline, never extended to make room for logging; a deadline that has
//! already passed means one non-waiting attempt per phase. Ordinary producers (services, Lua VMs,
//! application code) use the waiting `log`.
//!
//! ## Closed state
//!
//! When the writer ends for any reason (a failed sink write or flush, a panic in the sink, or a
//! stop), it sets `closed` under the queue mutex and notifies **all** space waiters. A waiter that
//! finds the queue closed returns without enqueueing and counts its record as dropped once; every
//! later caller of any entry point finds it closed and drops and counts at once. Records queued or
//! in flight when the sink failed are counted once by the writer. A record is never counted twice.
//!
//! ## Errors are reserved
//!
//! Progress records may be dropped under load; **error records are reserved**. A [`Level::Error`]
//! record given to [`Logger::log_within`] never reads the filter (every filter admits an error) and
//! never takes the settings lock: it is formatted with a retained snapshot of the two format flags,
//! which `set_settings` updates after it stores the new settings. If normal admission fails by the
//! deadline (the queue is full, or its lock is not acquired in time; an expired deadline makes one
//! normal attempt first), the record goes to a separate **reserve** of [`RESERVE_SLOTS`] slots and
//! the call returns [`Admission::Queued`].
//!
//! - **Publication never waits.** A producer try-locks the reserve's slots, one after another from
//!   a rotating start, and publishes into the first free one. A contended or occupied slot is
//!   skipped. It never blocks, and never takes the queue lock or the settings lock. The record is
//!   dropped and counted only if no slot can be taken: all 1024 hold unwritten records, or every
//!   free slot is contended at once.
//! - **Closure.** A producer first marks a publication in progress (an atomic count), then checks
//!   the reserve's closed flag; if closed it unmarks and drops and counts the record, otherwise it
//!   publishes and then unmarks. When the writer ends it sets the flag, then *waits* until no
//!   publication is in progress (only the writer ever waits), then drains the reserve for its final
//!   count. A record that returned `Queued` is therefore either written or counted dropped exactly
//!   once.
//! - **Order.** Before it takes each new batch from the queue, and before it answers a flush ticket,
//!   the writer takes and writes every reserved record, oldest (by sequence number) first. A batch
//!   already taken is written to completion first. For ordinary records A and B and a reserved error
//!   E the output can therefore be E, A, B or A, E, B or A, B, E. Records admitted normally keep
//!   their relative order; the reserved errors are the exception.
//!
//! ## Error delivery
//!
//! Each error-level record receives a unique **sequence number** from an atomic counter at the
//! moment its admission is committed: while the queue lock is held for the push, or while the
//! reserve slot is held after the closed check passed. A refused record never has a number. The
//! number travels with the record. The writer marks it **delivered** only after the record's write
//! and the sink flush that follows it both succeeded (it flushes right after writing any record that
//! carries a number). It keeps the *contiguous delivered watermark* W, the largest n such that every
//! number 1..=n is delivered, and a set of numbers delivered out of order (a reserved error can
//! overtake an earlier error that is still in the queue) that is emptied as W passes them.
//!
//! **Bound on that set.** A number enters it only while a smaller number is undelivered; let P be
//! the smallest undelivered one. A reserve pass collects *every* slot first, sorts what it found by
//! number, writes and flushes it, and marks it delivered in one step; a queue batch (at most
//! `capacity` records, in number order) is written, flushed and marked the same way. Each writer
//! iteration is one reserve pass followed by one queue batch. The numbers above P that are
//! delivered before P itself are:
//!
//! - P is in the ordinary queue: the one reserve pass of the iteration that takes P, at most
//!   [`RESERVE_SLOTS`] numbers. P's own batch is marked together with P.
//! - P is in the reserve, stored just after the pass went by its slot: the other slots that pass
//!   collected (at most `RESERVE_SLOTS - 1`, the slot P sits in being the one it missed), then the
//!   batch of the same iteration (at most `capacity`). The next pass collects P, since a number is
//!   taken and stored under one slot lock that the writer waits for, and marks it with everything
//!   else it finds, so P is not missed twice.
//! - P was assigned during the iteration's reserve write or its batch: at most that batch.
//!
//! The set therefore never holds more than `RESERVE_SLOTS - 1 + capacity` numbers (1027 at capacity
//! 4); it is emptied as the watermark passes them. The 1024 slots alone would not bound it, and
//! the larger of the two alone is not enough (the second case adds them).
//!
//! [`Logger::await_errors`] snapshots the highest number given out and waits until W reaches it.
//!
//! ## Flush
//!
//! Every `flush` call is a *request*: it draws a ticket, and the writer, after it has written and
//! drained everything it has taken, flushes the sink once more and publishes the highest ticket
//! that flush covers. `flush` is `Complete` only when its own ticket is covered by such a
//! successful sink flush (so a logger that never emitted, or filtered everything, still flushes its
//! sink), nothing is queued or in flight, the sink never failed and no record was ever dropped.
//! The caller never touches the sink, and `flush` is bounded by its own deadline even while
//! emitters are waiting for space: it waits on a separate gate lock, which no emitter takes.
//!
//! ## Outstanding-work accounting
//!
//! `queued` counts records admitted but not yet taken by the writer; `in_flight` is true from the
//! moment the writer takes records (it is set under the queue lock, *before* `queued` is reduced)
//! until the records have been written and the sink flushed. A reader therefore loads `queued`
//! first and `in_flight` second: if it sees `queued == 0` because the writer took a batch, the
//! earlier `in_flight` store is visible too, so a batch that is still unwritten is never mistaken
//! for completed work.
//!
//! The queue's capacity is a logical bound kept in `capacity`; it is compared with the queue's
//! `len()`, never its allocation, so swapping buffers does not change it.

use std::collections::{BTreeSet, VecDeque};
use std::fmt::{self, Write as _};
use std::io;
#[cfg(test)]
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError, RwLock};
use std::thread::{self, JoinHandle, Thread};
use std::time::{Duration, Instant, SystemTime};

use crate::filter::is_valid_category;
#[cfg(test)]
use crate::unwind;
use crate::{Filter, Level, format};
#[cfg(test)]
use writer::run_writer;

/// The default queue capacity, in records.
const DEFAULT_CAPACITY: usize = 4096;
/// How many error records the reserve holds at most.
pub const RESERVE_SLOTS: usize = 1024;
/// How many times `try_log` tries the queue lock before it drops its record.
const ADMISSION_ATTEMPTS: u32 = 64;
/// How many attempts `log_within` spins before it starts to yield between attempts.
const SPIN_ATTEMPTS: u32 = 64;
/// The longest `log_within` parks between looks at a full queue.
const SPACE_POLL: Duration = Duration::from_millis(1);
/// How long an idle writer waits before it looks again (a missed wake-up only delays it).
const IDLE_WAIT: Duration = Duration::from_millis(50);
/// How long dropping a logger waits for an idle writer thread to finish.
const EXIT_GRACE: Duration = Duration::from_millis(50);
/// How often dropping a logger looks at whether the writer thread has finished.
const EXIT_POLL: Duration = Duration::from_micros(200);
/// The longest single wait of a flush, so that an enormous deadline cannot overflow a timer.
const LONGEST_WAIT: Duration = Duration::from_secs(1);

/// What a logger does with the records it is given.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    /// Which records are emitted.
    pub filter: Filter,
    /// Whether each line starts with a UTC timestamp.
    pub timestamps: bool,
    /// Whether the level is wrapped in an ANSI colour (see [`ColourMode`](crate::ColourMode)).
    pub colour: bool,
}

/// How a [`Logger::flush`] ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FlushOutcome {
    /// Every record admitted so far was written and the sink flushed, none was ever dropped and the
    /// sink never failed.
    Complete,
    /// The writer did not finish in time, or records were lost.
    Incomplete {
        /// Records admitted but not yet taken by the writer.
        queued: usize,
        /// Whether the writer was inside a write or flush of the sink.
        in_flight: bool,
        /// Every record dropped since the logger started (never reset).
        dropped: u64,
        /// The kind of the first sink error, if the sink failed.
        sink_error: Option<io::ErrorKind>,
    },
}

/// What `try_log` and `log_within` did with a record.
///
/// Only a [`Dropped`](Self::Dropped) record is lost, and every loss is counted: it makes the final
/// flush `Incomplete`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[must_use]
pub enum Admission {
    /// The record was queued for the writer.
    Queued,
    /// The filter rejected the record. Nothing is lost and nothing is counted.
    Filtered,
    /// The record was dropped and counted: it could not be admitted in time, the queue is closed,
    /// its category is invalid or its message failed to format.
    Dropped,
}

/// One admitted record: its formatted line and, for an error-level record, its delivery sequence
/// number (0 for every other level).
pub(crate) struct Entry {
    line: String,
    seq: u64,
}

/// One reserve slot: empty, or holding an error record that the writer has not yet taken.
type Slot = Mutex<Option<Entry>>;

/// The queue and its closed flag, both protected by [`Shared::queue`].
struct Queue {
    records: VecDeque<Entry>,
    /// The writer has gone: every record is dropped and counted.
    closed: bool,
}

/// State shared by the logger handle and its writer thread.
struct Shared {
    settings: RwLock<Arc<Settings>>,
    queue: Mutex<Queue>,
    /// Notified (with the queue mutex) when the writer has taken records or the queue has closed.
    space: Condvar,
    capacity: usize,
    /// Asks the writer to drain the queue and exit.
    stop: AtomicBool,
    queued: AtomicUsize,
    in_flight: AtomicBool,
    dropped_total: AtomicU64,
    dropped_pending: AtomicU64,
    /// Tickets drawn by `flush` calls; the writer's next sink flush covers every ticket drawn so far.
    flush_requested: AtomicU64,
    gate: Mutex<Gate>,
    changed: Condvar,
    /// The reserve: [`RESERVE_SLOTS`] slots, each try-locked by producers (never waited for).
    reserve: Box<[Slot]>,
    /// Where the next publication starts looking for a free slot.
    reserve_cursor: AtomicUsize,
    /// Records published into the reserve and not yet taken by the writer.
    reserved: AtomicUsize,
    /// Publications in progress (marked before the closed check, unmarked after the publish).
    publishing: AtomicUsize,
    /// The reserve takes no more records: the writer is ending.
    reserve_closed: AtomicBool,
    /// The highest error sequence number given out.
    next_seq: AtomicU64,
    /// The retained format flags that an error record uses instead of the settings lock.
    flag_timestamps: AtomicBool,
    flag_colour: AtomicBool,
    /// Where tests receive the emitter-side rendezvous events (see [`Probe`]).
    #[cfg(test)]
    probes: Mutex<Option<std::sync::mpsc::Sender<Probe>>>,
    /// Set by a failing test so that no emitter waits for space any more (see `rescue_waiters`).
    #[cfg(test)]
    rescued: AtomicBool,
    /// Called at the reserve's interleaving points, so that a test can pause a producer there.
    #[cfg(test)]
    pauses: Mutex<Option<PauseHook>>,
}

/// What a test installs to pause a reserve producer at its interleaving points.
#[cfg(test)]
type PauseHook = Arc<dyn Fn(ReservePoint) + Send + Sync>;

/// A point in the reserve's publication where a test can pause the producer.
#[cfg(test)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ReservePoint {
    /// The publication is marked in progress; the closed flag has not been read yet.
    Marked,
    /// The closed flag was read and was clear; no slot has been taken yet.
    Checked,
    /// The record is in its slot (the slot lock is released); the mark has not been removed yet.
    Stored,
    /// The writer's reserve scan has looked at this slot (its lock is released) and has not moved on.
    Scanned(usize),
}

/// A point in an emitter's path that a test can wait for, so that it never relies on a sleep or a
/// snapshot of a flag.
#[cfg(test)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Probe {
    /// `log` found the settings lock held and is about to wait for it.
    SettingsContended,
    /// `log` found the queue lock held and is about to wait for it.
    QueueContended,
    /// `log` found the queue full and is about to wait for space (it holds the queue lock).
    SpaceWait(thread::ThreadId),
    /// `log_within` found the queue full, released the lock and is about to park.
    SpacePoll,
    /// `log_within` tries to read the settings.
    SettingsAttempt,
    /// `log_within` tries to take the queue lock.
    QueueAttempt,
    /// `await_errors` has taken its target and is about to wait for the watermark.
    AwaitWait,
}

/// What `flush` and the writer coordinate on, under [`Shared::gate`].
struct Gate {
    sink_error: Option<io::ErrorKind>,
    /// The writer thread's body has finished (its sink may still be dropping).
    exited: bool,
    /// The highest `flush` ticket covered by a successful sink flush.
    flushed: u64,
    /// The contiguous delivered watermark: every error number up to it is written and flushed.
    watermark: u64,
    /// Error numbers delivered ahead of the watermark (a smaller one is still undelivered).
    ahead: BTreeSet<u64>,
    /// The most numbers `ahead` ever held (read by tests, to check the bound).
    #[cfg(test)]
    ahead_peak: usize,
}

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Repeats `attempt` until it yields a value or `deadline` has passed: spinning for the first
/// [`SPIN_ATTEMPTS`] attempts and yielding after that. A deadline at or before the call allows
/// exactly one attempt. It never waits on anything but the clock.
fn poll<T>(deadline: Instant, mut attempt: impl FnMut() -> Option<T>) -> Option<T> {
    let mut attempts = 0_u32;
    loop {
        if let Some(found) = attempt() {
            return Some(found);
        }
        if Instant::now() >= deadline {
            return None;
        }
        attempts = attempts.saturating_add(1);
        if attempts < SPIN_ATTEMPTS {
            std::hint::spin_loop();
        } else {
            thread::yield_now();
        }
    }
}

/// What formatting a record produced.
enum Prepared {
    /// The formatted line, ready to queue.
    Line(String),
    /// The filter rejected the record.
    Filtered,
    /// The category is invalid or the message failed to format: the record is a counted loss.
    Invalid,
}

/// Filters and formats one record in the calling thread, taking the timestamp now.
fn prepare(
    settings: &Settings,
    level: Level,
    category: &str,
    message: &dyn fmt::Display,
) -> Prepared {
    if !settings.filter.allows(level, category) {
        return Prepared::Filtered;
    }
    render(
        settings.timestamps,
        settings.colour,
        level,
        category,
        message,
    )
}

/// Formats one record in the calling thread, taking the timestamp now; the filter has already
/// admitted it.
fn render(
    timestamps: bool,
    colour: bool,
    level: Level,
    category: &str,
    message: &dyn fmt::Display,
) -> Prepared {
    let mut text = String::new();
    if !is_valid_category(category) || write!(text, "{message}").is_err() {
        return Prepared::Invalid;
    }
    let time = timestamps.then(SystemTime::now);
    Prepared::Line(format::line(level, category, &text, time, colour))
}

/// A logger with one writer thread and a bounded queue.
///
/// [`log`](Self::log) never loses a record to contention or to a full open queue, but it may wait;
/// [`log_within`](Self::log_within) and [`try_log`](Self::try_log) are the bounded and the
/// non-waiting ways in. See the [crate documentation](crate) for the guarantees, the control-path
/// rule and their scope.
pub struct Logger {
    shared: Arc<Shared>,
    thread: Thread,
    handle: Option<JoinHandle<()>>,
}

impl fmt::Debug for Logger {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Logger")
            .field("capacity", &self.shared.capacity)
            .finish_non_exhaustive()
    }
}

impl Drop for Logger {
    /// Asks the writer to drain the queue and exit, and waits briefly for an idle writer. The wait
    /// ends when the writer *thread* has finished (`JoinHandle::is_finished`), not when the writer
    /// says it is done, because the sink is dropped after that: a sink destructor can block too. A
    /// writer that is inside a write, or has not finished within the grace period, is detached and
    /// ends by itself; the sink is never destroyed by the thread that drops the logger.
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::SeqCst);
        self.thread.unpark();
        let Some(handle) = self.handle.take() else {
            return;
        };
        if self.shared.in_flight.load(Ordering::SeqCst) {
            return;
        }
        let deadline = Instant::now() + EXIT_GRACE;
        while !handle.is_finished() {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return;
            }
            thread::sleep(remaining.min(EXIT_POLL));
        }
        // The thread has finished, so this returns at once. `writer_main` catches the sink's panic and
        // disposes of its payload on the writer, so the join carries no payload: there is nothing to
        // drop here that could panic.
        let _ = handle.join();
    }
}

mod handle;
mod shared;
mod writer;

#[cfg(test)]
mod tests;
