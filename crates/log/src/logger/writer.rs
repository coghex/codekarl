//! Background writer thread, batch draining, sink flushing, and panic-safe exit accounting.

use std::collections::VecDeque;
use std::io::{self, Write};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::Ordering;
use std::thread;
use std::time::SystemTime;

use crate::{Level, format, unwind};

use super::{Entry, IDLE_WAIT, Shared, locked};

/// Closes the logger when the writer thread ends, however it ends (normal stop, sink failure or a
/// panic in the sink).
///
/// It owns the writer's local `batch`, so that whatever was taken from the queue and not delivered
/// is counted exactly once on every way out: after an `io::Error`, the failing record and the rest
/// of the batch are still in it, and on a panic the record the sink was holding is too (a record
/// leaves the batch only after its write has succeeded).
struct Exit<'a> {
    shared: &'a Shared,
    /// The kind of the sink error that stopped the writer, if one did.
    error: Option<io::ErrorKind>,
    /// The records the writer has taken from the queue or the reserve and not yet delivered.
    batch: VecDeque<Entry>,
}

impl Drop for Exit<'_> {
    fn drop(&mut self) {
        let shared = self.shared;
        let error = self
            .error
            .take()
            .or_else(|| thread::panicking().then_some(io::ErrorKind::Other));
        let mut lost = u64::try_from(self.batch.len()).unwrap_or(u64::MAX);
        self.batch.clear();
        lost += close_reserve(shared);
        let leftover = {
            let mut queue = locked(&shared.queue);
            queue.closed = true;
            let leftover = std::mem::take(&mut queue.records);
            shared.queued.fetch_sub(leftover.len(), Ordering::SeqCst);
            // Every space waiter wakes, finds the queue closed and counts its own record.
            shared.space.notify_all();
            leftover
        };
        lost += u64::try_from(leftover.len()).unwrap_or(u64::MAX);
        drop(leftover);
        if lost > 0 {
            shared.count_dropped(lost);
        }
        let mut gate = locked(&shared.gate);
        if gate.sink_error.is_none() {
            gate.sink_error = error;
        }
        shared.in_flight.store(false, Ordering::SeqCst);
        gate.exited = true;
        shared.changed.notify_all();
    }
}

/// Closes the reserve and counts what it still holds: sets the closed flag, waits (the writer is
/// the only code that ever waits) until no publication is in progress, then takes every record out.
/// Returns how many it took; they are counted dropped by the caller.
fn close_reserve(shared: &Shared) -> u64 {
    shared.reserve_closed.store(true, Ordering::SeqCst);
    while shared.publishing.load(Ordering::SeqCst) != 0 {
        thread::yield_now();
    }
    let mut stranded = VecDeque::new();
    let count = shared.drain_reserve(&mut stranded);
    shared.queued.fetch_sub(count, Ordering::SeqCst);
    shared.reserved.fetch_sub(count, Ordering::SeqCst);
    u64::try_from(count).unwrap_or(u64::MAX)
}

/// Moves every reserved record into `batch` (which must be empty), oldest first, and marks the writer
/// in flight. `in_flight` is set before `queued` is reduced, as for the queue.
fn take_reserved(shared: &Shared, batch: &mut VecDeque<Entry>) -> bool {
    debug_assert!(batch.is_empty());
    if shared.reserved.load(Ordering::SeqCst) == 0 {
        return false;
    }
    shared.in_flight.store(true, Ordering::SeqCst);
    let count = shared.drain_reserve(batch);
    shared.queued.fetch_sub(count, Ordering::SeqCst);
    shared.reserved.fetch_sub(count, Ordering::SeqCst);
    count > 0
}

/// Moves every queued record into `batch` (which must be empty) and marks the writer in flight.
///
/// `in_flight` is set under the queue lock and before `queued` is reduced: see the module
/// documentation.
fn take_batch(shared: &Shared, batch: &mut VecDeque<Entry>) -> bool {
    debug_assert!(batch.is_empty());
    let mut queue = locked(&shared.queue);
    if queue.records.is_empty() {
        return false;
    }
    shared.in_flight.store(true, Ordering::SeqCst);
    std::mem::swap(&mut queue.records, batch);
    shared.queued.fetch_sub(batch.len(), Ordering::SeqCst);
    // Room has been made: every emitter waiting for space looks again.
    shared.space.notify_all();
    true
}

/// Writes every record in `batch`, whole, in order, and notes the sequence number of each error
/// record in `written`. A record leaves the batch only after its write succeeded, so on an error
/// (or a panic in the sink) the failing record and the rest of the batch are still in it for
/// [`Exit`] to count.
fn write_batch(
    sink: &mut dyn Write,
    batch: &mut VecDeque<Entry>,
    written: &mut Vec<u64>,
) -> Result<(), io::ErrorKind> {
    while let Some(entry) = batch.front() {
        sink.write_all(entry.line.as_bytes())
            .map_err(|error| error.kind())?;
        if entry.seq != 0 {
            written.push(entry.seq);
        }
        batch.pop_front();
    }
    Ok(())
}

/// Which store a writer pass takes records from.
#[derive(Clone, Copy)]
enum Source {
    Reserve,
    Queue,
}

/// The body of the writer thread: [`run_writer`] inside the thread's one `catch_unwind`.
///
/// The catch is entered once per thread, around the whole of `run_writer`, and adds nothing to the
/// per-record path. [`Exit`] is a local of `run_writer`, so it is dropped during the unwind, inside this
/// catch: `thread::panicking()` still tells it the writer is panicking, and its accounting is as before.
/// The payload is the sink's (arbitrary code), so it is disposed of here, on the writer, and the thread
/// ends normally: neither `Logger::drop`'s join nor, for a detached writer, the standard library's
/// `Packet::drop` (which aborts if the drop of an unconsumed result panics) is left a payload to drop.
pub(super) fn writer_main(shared: &Shared, sink: Box<dyn Write + Send>) {
    if let Err(payload) = catch_unwind(AssertUnwindSafe(|| run_writer(shared, sink))) {
        unwind::dispose(payload);
    }
}

/// The writer thread: the only code that writes to the sink.
///
/// Each pass takes every reserved record first and writes it, then takes the queued batch and writes
/// it, so a reserved error goes out before the next batch is taken and a batch already taken is
/// written to completion. After a pass that wrote an error record the sink is flushed at once, and
/// only then are those records' sequence numbers marked delivered.
pub(super) fn run_writer(shared: &Shared, mut sink: Box<dyn Write + Send>) {
    let mut exit = Exit {
        shared,
        error: None,
        batch: VecDeque::new(),
    };
    let mut written: Vec<u64> = Vec::new();
    let mut unflushed = false;
    let mut served = 0_u64;
    loop {
        let mut worked = false;
        for source in [Source::Reserve, Source::Queue] {
            let taken = match source {
                Source::Reserve => take_reserved(shared, &mut exit.batch),
                Source::Queue => take_batch(shared, &mut exit.batch),
            };
            if !taken {
                continue;
            }
            worked = true;
            if let Err(kind) = write_batch(&mut *sink, &mut exit.batch, &mut written) {
                exit.error = Some(kind);
                return;
            }
            unflushed = true;
            if !written.is_empty() {
                if let Err(error) = sink.flush() {
                    exit.error = Some(error.kind());
                    return;
                }
                unflushed = false;
                shared.mark_delivered(&mut written);
            }
        }
        if worked || shared.reserved.load(Ordering::SeqCst) > 0 {
            continue;
        }
        if shared.dropped_pending.load(Ordering::SeqCst) > 0 {
            shared.in_flight.store(true, Ordering::SeqCst);
            let count = shared.dropped_pending.swap(0, Ordering::SeqCst);
            if count > 0 {
                let settings = shared.current_settings();
                let warning = format::line(
                    Level::Warn,
                    "log",
                    &format!("{count} record(s) dropped"),
                    settings.timestamps.then(SystemTime::now),
                    settings.colour,
                );
                if let Err(error) = sink.write_all(warning.as_bytes()) {
                    exit.error = Some(error.kind());
                    return;
                }
                unflushed = true;
            }
            continue;
        }
        let requested = shared.flush_requested.load(Ordering::SeqCst);
        if unflushed || requested > served {
            shared.in_flight.store(true, Ordering::SeqCst);
            if let Err(error) = sink.flush() {
                exit.error = Some(error.kind());
                return;
            }
            unflushed = false;
            served = requested;
            shared.publish_flushed(requested);
        }
        if shared.in_flight.swap(false, Ordering::SeqCst) {
            shared.wake_waiters();
        }
        if shared.stop.load(Ordering::SeqCst) {
            if locked(&shared.queue).records.is_empty()
                && shared.reserved.load(Ordering::SeqCst) == 0
            {
                return;
            }
            continue;
        }
        thread::park_timeout(IDLE_WAIT);
    }
}
