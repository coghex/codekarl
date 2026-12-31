//! Public and test-only methods on [`Logger`].

use std::collections::{BTreeSet, VecDeque};
use std::fmt;
use std::io::{self, Write};
#[cfg(test)]
use std::sync::MutexGuard;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, PoisonError, RwLock, TryLockError};
use std::thread;
use std::time::{Duration, Instant};

use crate::Level;

use super::writer::writer_main;
use super::{
    Admission, DEFAULT_CAPACITY, FlushOutcome, Gate, LONGEST_WAIT, Logger, Prepared, Queue,
    RESERVE_SLOTS, Settings, Shared, locked, prepare, render,
};
#[cfg(test)]
use super::{Entry, Probe, ReservePoint};

impl Logger {
    /// Starts a logger with the default queue capacity of 4096 records.
    ///
    /// # Errors
    ///
    /// Returns the error from the operating system when the writer thread cannot be started.
    pub fn new(sink: Box<dyn Write + Send>, settings: Settings) -> io::Result<Self> {
        Self::with_capacity(sink, settings, DEFAULT_CAPACITY)
    }

    /// Starts a logger whose queue holds `capacity` records (a capacity of 0 is raised to 1).
    ///
    /// # Errors
    ///
    /// Returns the error from the operating system when the writer thread cannot be started.
    pub fn with_capacity(
        sink: Box<dyn Write + Send>,
        settings: Settings,
        capacity: usize,
    ) -> io::Result<Self> {
        Self::start(sink, settings, capacity, writer_main)
    }

    /// Starts a logger whose writer thread runs `body`: always [`writer_main`], except in the one test
    /// that shows what the thread did without its catch.
    pub(super) fn start(
        sink: Box<dyn Write + Send>,
        settings: Settings,
        capacity: usize,
        body: fn(&Shared, Box<dyn Write + Send>),
    ) -> io::Result<Self> {
        let capacity = capacity.max(1);
        let (timestamps, colour) = (settings.timestamps, settings.colour);
        let shared = Arc::new(Shared {
            settings: RwLock::new(Arc::new(settings)),
            queue: Mutex::new(Queue {
                records: VecDeque::with_capacity(capacity.min(1024)),
                closed: false,
            }),
            space: Condvar::new(),
            capacity,
            stop: AtomicBool::new(false),
            queued: AtomicUsize::new(0),
            in_flight: AtomicBool::new(false),
            dropped_total: AtomicU64::new(0),
            dropped_pending: AtomicU64::new(0),
            flush_requested: AtomicU64::new(0),
            gate: Mutex::new(Gate {
                sink_error: None,
                exited: false,
                flushed: 0,
                watermark: 0,
                ahead: BTreeSet::new(),
                #[cfg(test)]
                ahead_peak: 0,
            }),
            changed: Condvar::new(),
            reserve: (0..RESERVE_SLOTS).map(|_| Mutex::new(None)).collect(),
            reserve_cursor: AtomicUsize::new(0),
            reserved: AtomicUsize::new(0),
            publishing: AtomicUsize::new(0),
            reserve_closed: AtomicBool::new(false),
            next_seq: AtomicU64::new(0),
            flag_timestamps: AtomicBool::new(timestamps),
            flag_colour: AtomicBool::new(colour),
            #[cfg(test)]
            probes: Mutex::new(None),
            #[cfg(test)]
            rescued: AtomicBool::new(false),
            #[cfg(test)]
            pauses: Mutex::new(None),
        });
        let writer = Arc::clone(&shared);
        let handle = thread::Builder::new()
            .name("ck-log-writer".to_owned())
            .spawn(move || body(&writer, sink))?;
        Ok(Self {
            shared,
            thread: handle.thread().clone(),
            handle: Some(handle),
        })
    }

    /// Replaces the filter and format for records emitted afterwards.
    ///
    /// The settings' write lock is held only to swap one `Arc`.
    pub fn set_settings(&self, settings: Settings) {
        let new = Arc::new(settings);
        let (timestamps, colour) = (new.timestamps, new.colour);
        let old = {
            let mut current = self
                .shared
                .settings
                .write()
                .unwrap_or_else(PoisonError::into_inner);
            std::mem::replace(&mut *current, new)
        };
        drop(old);
        // After the swap, so an error record that reads them sees either the old or the new pair.
        self.shared
            .flag_timestamps
            .store(timestamps, Ordering::SeqCst);
        self.shared.flag_colour.store(colour, Ordering::SeqCst);
    }

    /// Emits one record, losslessly: it may wait, but contention and a full open queue never drop it.
    ///
    /// The record is filtered and formatted in the calling thread, with the timestamp taken now. The
    /// settings and the queue lock are taken with blocking calls (held only to read an `Arc` or to
    /// push), and when the queue is full the call waits, without a timeout, until the writer has
    /// taken records. If the sink never makes progress the call waits indefinitely, as a write to a
    /// full pipe does: code that owns deadlines must use [`log_within`](Self::log_within) instead
    /// (see the crate documentation).
    ///
    /// The record is lost, and counted, only if the queue has closed because the sink failed, if its
    /// `category` is not valid (see [`is_valid_category`](crate::filter::is_valid_category)) or if its `message` fails to format.
    pub fn log(&self, level: Level, category: &str, message: impl fmt::Display) {
        let shared = &*self.shared;
        let settings = shared.read_settings();
        match prepare(&settings, level, category, &message) {
            Prepared::Filtered => {}
            Prepared::Invalid => shared.count_dropped(1),
            Prepared::Line(line) => {
                if shared.admit_waiting(line, level) {
                    self.thread.unpark();
                } else {
                    shared.count_dropped(1);
                }
            }
        }
    }

    /// Emits one record, waiting like [`log`](Self::log) but never past `deadline`.
    ///
    /// It never calls a blocking lock, a blocking settings read or a condition-variable wait. It
    /// tries the settings and the queue lock without waiting (spinning, then yielding) until the
    /// deadline, and on a full open queue releases the lock and parks for at most 1 ms (or the time
    /// left) before it looks again. A deadline at or before the call allows one attempt per phase.
    /// It returns at most about one attempt plus one 1 ms park after the deadline, whatever any
    /// other thread holds. Caller formatting and operating-system scheduling are outside that bound.
    ///
    /// **It can drop** whenever admission cannot complete by the deadline: lock contention lasting
    /// past it, a queue that stays full (or whose freed slots other producers keep taking) while
    /// the output is healthy but slower than the producers, a stalled sink, or a closed queue. Every
    /// drop is counted and makes the final flush `Incomplete`. Code on a control path uses this,
    /// never the waiting `log` (see the crate documentation).
    ///
    /// **An error record is reserved.** At [`Level::Error`] the call reads no filter and takes no
    /// settings lock, and when normal admission fails by the deadline the record goes to the
    /// reserve and the result is `Queued`; it is lost and counted only if all [`RESERVE_SLOTS`]
    /// slots are occupied or every free slot is contended, or the logger is closed. See the module
    /// documentation.
    pub fn log_within(
        &self,
        level: Level,
        category: &str,
        message: impl fmt::Display,
        deadline: Instant,
    ) -> Admission {
        let shared = &*self.shared;
        if level == Level::Error {
            return self.log_error_within(category, &message, deadline);
        }
        let Some(settings) = shared.read_settings_within(deadline) else {
            shared.count_dropped(1);
            return Admission::Dropped;
        };
        match prepare(&settings, level, category, &message) {
            Prepared::Filtered => Admission::Filtered,
            Prepared::Invalid => {
                shared.count_dropped(1);
                Admission::Dropped
            }
            Prepared::Line(line) => self.finish(shared.admit_within(line, level, deadline).is_ok()),
        }
    }

    /// Emits one record without waiting at all: one `try_read` of the settings, a bounded number of
    /// `try_lock` attempts, and an immediate drop if the queue is full or closed.
    ///
    /// **It can drop under ordinary lock contention**, so it is only for code that cannot wait even
    /// briefly; a control path uses [`log_within`](Self::log_within). Every drop is counted.
    pub fn try_log(&self, level: Level, category: &str, message: impl fmt::Display) -> Admission {
        let shared = &*self.shared;
        let settings = match shared.settings.try_read() {
            Ok(guard) => Arc::clone(&guard),
            Err(TryLockError::Poisoned(poisoned)) => Arc::clone(&poisoned.into_inner()),
            Err(TryLockError::WouldBlock) => {
                shared.count_dropped(1);
                return Admission::Dropped;
            }
        };
        match prepare(&settings, level, category, &message) {
            Prepared::Filtered => Admission::Filtered,
            Prepared::Invalid => {
                shared.count_dropped(1);
                Admission::Dropped
            }
            Prepared::Line(line) => self.finish(shared.admit_try(line, level)),
        }
    }

    /// `log_within` for an error record: no filter and no settings lock (the retained format flags
    /// stand in), normal admission by the deadline, and then the reserve instead of a drop.
    fn log_error_within(
        &self,
        category: &str,
        message: &dyn fmt::Display,
        deadline: Instant,
    ) -> Admission {
        let shared = &*self.shared;
        let timestamps = shared.flag_timestamps.load(Ordering::SeqCst);
        let colour = shared.flag_colour.load(Ordering::SeqCst);
        match render(timestamps, colour, Level::Error, category, message) {
            // `render` never reports `Filtered`; an error is admitted by every filter.
            Prepared::Filtered => Admission::Filtered,
            Prepared::Invalid => {
                shared.count_dropped(1);
                Admission::Dropped
            }
            Prepared::Line(line) => match shared.admit_within(line, Level::Error, deadline) {
                Ok(()) => self.finish(true),
                Err(line) => self.finish(shared.publish_reserved(line)),
            },
        }
    }

    /// Wakes the writer for an admitted record, or counts a dropped one.
    fn finish(&self, admitted: bool) -> Admission {
        if admitted {
            self.thread.unpark();
            Admission::Queued
        } else {
            self.shared.count_dropped(1);
            Admission::Dropped
        }
    }

    /// Waits at most `deadline` until every error-level record admitted before this call, by either
    /// route (the queue or the reserve), has been written and the sink flushed after it.
    ///
    /// It snapshots the highest error sequence number given out so far and waits for the contiguous
    /// delivered watermark to reach it, so a reserved error written early cannot stand in for an
    /// earlier one still in the queue. It returns `true` at once when no error is undelivered
    /// (whatever progress records are pending), and `false` at the deadline or as soon as the
    /// writer has ended with an error undelivered. Errors admitted after the call are outside it.
    #[must_use]
    pub fn await_errors(&self, deadline: Duration) -> bool {
        let shared = &*self.shared;
        let target = shared.next_seq.load(Ordering::SeqCst);
        let limit = Instant::now().checked_add(deadline);
        let mut gate = locked(&shared.gate);
        #[cfg(test)]
        let mut announced = false;
        loop {
            if gate.watermark >= target {
                return true;
            }
            #[cfg(test)]
            if !announced {
                announced = true;
                shared.probe(Probe::AwaitWait);
            }
            let remaining = limit.map_or(LONGEST_WAIT, |limit| {
                limit.saturating_duration_since(Instant::now())
            });
            if gate.exited || remaining.is_zero() {
                return false;
            }
            gate = shared
                .changed
                .wait_timeout(gate, remaining.min(LONGEST_WAIT))
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
    }

    /// Waits at most `deadline` for the writer to finish what was admitted before this call and to
    /// flush the sink.
    ///
    /// The call asks the writer to flush its sink (even if nothing was ever emitted). The outcome is
    /// [`FlushOutcome::Complete`] only when, before the deadline, that sink flush succeeded, nothing
    /// is queued, the writer is not inside a write or flush, the sink never failed and no record has
    /// ever been dropped. The calling thread never touches the sink, and a writer blocked in a write
    /// or flush is never joined: the result is then `Incomplete` when the deadline passes, even
    /// while emitters are waiting for space.
    #[must_use]
    pub fn flush(&self, deadline: Duration) -> FlushOutcome {
        let shared = &*self.shared;
        let limit = Instant::now().checked_add(deadline);
        let ticket = shared.flush_requested.fetch_add(1, Ordering::SeqCst) + 1;
        self.thread.unpark();
        let mut gate = locked(&shared.gate);
        loop {
            // `queued` before `in_flight`: see the module documentation.
            let queued = shared.queued.load(Ordering::SeqCst);
            let in_flight = shared.in_flight.load(Ordering::SeqCst);
            let dropped = shared.dropped_total.load(Ordering::SeqCst);
            let sink_error = gate.sink_error;
            let settled = queued == 0 && !in_flight && gate.flushed >= ticket;
            if settled && dropped == 0 && sink_error.is_none() {
                return FlushOutcome::Complete;
            }
            let remaining = limit.map_or(LONGEST_WAIT, |limit| {
                limit.saturating_duration_since(Instant::now())
            });
            if settled || gate.exited || remaining.is_zero() {
                return FlushOutcome::Incomplete {
                    queued,
                    in_flight,
                    dropped,
                    sink_error,
                };
            }
            gate = shared
                .changed
                .wait_timeout(gate, remaining.min(LONGEST_WAIT))
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
    }
}

#[cfg(test)]
impl Logger {
    /// Holds the settings' write lock, as `set_settings` does while it swaps.
    pub(crate) fn hold_settings(&self) -> std::sync::RwLockWriteGuard<'_, Arc<Settings>> {
        self.shared
            .settings
            .write()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// Holds the queue lock, as the writer does while it moves records out.
    pub(super) fn hold_queue(&self) -> MutexGuard<'_, Queue> {
        locked(&self.shared.queue)
    }

    /// Lets every emitter waiting for space go, now and later (they drop their record and return),
    /// so that a test that fails while emitters wait ends with its assertion instead of a hang.
    pub(crate) fn rescue_waiters(&self) {
        self.shared.rescued.store(true, Ordering::SeqCst);
        let _queue = locked(&self.shared.queue);
        self.shared.space.notify_all();
    }

    /// Whether the queue has closed.
    pub(crate) fn is_closed(&self) -> bool {
        locked(&self.shared.queue).closed
    }

    /// Whether the reserve has closed.
    pub(crate) fn reserve_closed(&self) -> bool {
        self.shared.reserve_closed.load(Ordering::SeqCst)
    }

    /// How many records the reserve holds.
    pub(crate) fn reserved(&self) -> usize {
        self.shared.reserved.load(Ordering::SeqCst)
    }

    /// The contiguous delivered watermark, the numbers delivered ahead of it, and the most numbers
    /// that set ever held.
    pub(crate) fn delivery(&self) -> (u64, Vec<u64>, usize) {
        let gate = locked(&self.shared.gate);
        (
            gate.watermark,
            gate.ahead.iter().copied().collect(),
            gate.ahead_peak,
        )
    }

    /// The highest error sequence number given out.
    pub(crate) fn highest_sequence(&self) -> u64 {
        self.shared.next_seq.load(Ordering::SeqCst)
    }

    /// Holds the reserve slots `range`, as a producer does while it publishes.
    pub(crate) fn hold_slots(
        &self,
        range: std::ops::Range<usize>,
    ) -> Vec<MutexGuard<'_, Option<Entry>>> {
        self.shared.reserve[range].iter().map(locked).collect()
    }

    /// Where the next reserve publication starts looking for a free slot.
    pub(crate) fn set_reserve_cursor(&self, slot: usize) {
        self.shared.reserve_cursor.store(slot, Ordering::SeqCst);
    }

    /// Pauses a reserve producer at the given points through `hook`, until the test releases it.
    pub(crate) fn set_pause(&self, hook: impl Fn(ReservePoint) + Send + Sync + 'static) {
        *locked(&self.shared.pauses) = Some(Arc::new(hook));
    }

    /// Every record dropped so far.
    pub(crate) fn dropped_total(&self) -> u64 {
        self.shared.dropped_total.load(Ordering::SeqCst)
    }

    /// Starts reporting the emitter-side rendezvous events to the returned receiver.
    pub(crate) fn probes(&self) -> std::sync::mpsc::Receiver<Probe> {
        let (sender, receiver) = std::sync::mpsc::channel();
        *locked(&self.shared.probes) = Some(sender);
        receiver
    }
}
