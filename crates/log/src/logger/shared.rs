//! Internal queue, reserve, backpressure, and flush coordination on `Shared`.

use std::collections::VecDeque;
use std::sync::atomic::Ordering;
use std::sync::{Arc, PoisonError, TryLockError};
use std::thread;
use std::time::Instant;

use crate::Level;

use super::{
    ADMISSION_ATTEMPTS, Entry, Queue, RESERVE_SLOTS, SPACE_POLL, Settings, Shared, locked, poll,
};
#[cfg(test)]
use super::{Probe, ReservePoint};

impl Shared {
    pub(super) fn count_dropped(&self, records: u64) {
        self.dropped_pending.fetch_add(records, Ordering::SeqCst);
        self.dropped_total.fetch_add(records, Ordering::SeqCst);
    }

    #[cfg(test)]
    pub(super) fn probe(&self, event: Probe) {
        if let Some(sender) = locked(&self.probes).as_ref() {
            let _ = sender.send(event);
        }
    }

    /// Wakes `flush` callers and `Logger::drop`. Takes the gate so that a waiter that has read the
    /// counters cannot miss the change.
    pub(super) fn wake_waiters(&self) {
        let _gate = locked(&self.gate);
        self.changed.notify_all();
    }

    /// Records that a successful sink flush covers every `flush` ticket up to `requested`.
    pub(super) fn publish_flushed(&self, requested: u64) {
        let mut gate = locked(&self.gate);
        gate.flushed = gate.flushed.max(requested);
        self.changed.notify_all();
    }

    /// The current settings; may wait for a settings swap, so only the writer calls it.
    pub(super) fn current_settings(&self) -> Arc<Settings> {
        let guard = self.settings.read().unwrap_or_else(PoisonError::into_inner);
        Arc::clone(&guard)
    }

    /// The settings for `log`: tries without waiting, and waits only if a swap is in progress.
    pub(super) fn read_settings(&self) -> Arc<Settings> {
        match self.settings.try_read() {
            Ok(guard) => Arc::clone(&guard),
            Err(TryLockError::Poisoned(poisoned)) => Arc::clone(&poisoned.into_inner()),
            Err(TryLockError::WouldBlock) => {
                #[cfg(test)]
                self.probe(Probe::SettingsContended);
                self.current_settings()
            }
        }
    }

    /// Pushes `line`; the caller holds the queue lock and has checked closure and capacity. An error
    /// record receives its sequence number here, while the lock is held, so a refused record never
    /// has one.
    pub(super) fn push(&self, queue: &mut Queue, line: String, level: Level) {
        let seq = if level == Level::Error {
            self.next_seq.fetch_add(1, Ordering::SeqCst) + 1
        } else {
            0
        };
        queue.records.push_back(Entry { line, seq });
        self.queued.fetch_add(1, Ordering::SeqCst);
    }

    /// Admits `line` for `log`: waits for the queue lock, and for space while the queue is full and
    /// open, without a timeout. Returns `false` if the queue is closed.
    pub(super) fn admit_waiting(&self, line: String, level: Level) -> bool {
        let mut queue = match self.queue.try_lock() {
            Ok(guard) => guard,
            Err(TryLockError::Poisoned(poisoned)) => poisoned.into_inner(),
            Err(TryLockError::WouldBlock) => {
                #[cfg(test)]
                self.probe(Probe::QueueContended);
                locked(&self.queue)
            }
        };
        loop {
            if queue.closed {
                return false;
            }
            if queue.records.len() < self.capacity {
                self.push(&mut queue, line, level);
                return true;
            }
            // Every wake, spurious or not, comes back to the checks above.
            #[cfg(test)]
            if self.rescued.load(Ordering::SeqCst) {
                return false;
            }
            #[cfg(test)]
            self.probe(Probe::SpaceWait(thread::current().id()));
            queue = self
                .space
                .wait(queue)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }

    /// Admits `line` for `try_log`: a bounded number of `try_lock` attempts, and an immediate drop
    /// if the queue is full or closed.
    pub(super) fn admit_try(&self, line: String, level: Level) -> bool {
        for _ in 0..ADMISSION_ATTEMPTS {
            let mut queue = match self.queue.try_lock() {
                Ok(guard) => guard,
                Err(TryLockError::Poisoned(poisoned)) => poisoned.into_inner(),
                Err(TryLockError::WouldBlock) => {
                    std::hint::spin_loop();
                    continue;
                }
            };
            if queue.closed || queue.records.len() >= self.capacity {
                return false;
            }
            self.push(&mut queue, line, level);
            return true;
        }
        false
    }

    // BEGIN non-waiting admission: the code between these markers must not call a blocking lock,
    // a blocking settings read or a condition-variable wait (a structural test checks this).

    /// The settings for `log_within`: `try_read` until `deadline`.
    pub(super) fn read_settings_within(&self, deadline: Instant) -> Option<Arc<Settings>> {
        poll(deadline, || {
            #[cfg(test)]
            self.probe(Probe::SettingsAttempt);
            match self.settings.try_read() {
                Ok(guard) => Some(Arc::clone(&guard)),
                Err(TryLockError::Poisoned(poisoned)) => Some(Arc::clone(&poisoned.into_inner())),
                Err(TryLockError::WouldBlock) => None,
            }
        })
    }

    /// Admits `line` for `log_within`: `try_lock` until `deadline`; on a full open queue it releases
    /// the lock and parks for at most [`SPACE_POLL`] (or the time left) before it looks again. A
    /// record that is not admitted is handed back, for the reserve.
    pub(super) fn admit_within(
        &self,
        line: String,
        level: Level,
        deadline: Instant,
    ) -> Result<(), String> {
        loop {
            let queue = poll(deadline, || {
                #[cfg(test)]
                self.probe(Probe::QueueAttempt);
                match self.queue.try_lock() {
                    Ok(guard) => Some(guard),
                    Err(TryLockError::Poisoned(poisoned)) => Some(poisoned.into_inner()),
                    Err(TryLockError::WouldBlock) => None,
                }
            });
            let Some(mut queue) = queue else {
                return Err(line);
            };
            if queue.closed {
                return Err(line);
            }
            if queue.records.len() < self.capacity {
                self.push(&mut queue, line, level);
                return Ok(());
            }
            drop(queue);
            #[cfg(test)]
            self.probe(Probe::SpacePoll);
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(line);
            }
            thread::park_timeout(left.min(SPACE_POLL));
        }
    }

    // END non-waiting admission

    // BEGIN non-waiting reserve publication: the code between these markers must not call a
    // blocking lock or a condition-variable wait (a structural test checks this).

    /// Publishes an error record into the reserve without waiting: marks a publication in progress,
    /// then checks the closed flag, then takes the first free slot it can try-lock. Returns `false`
    /// (the caller counts the loss) if the reserve is closed or no slot can be taken.
    pub(super) fn publish_reserved(&self, line: String) -> bool {
        self.publishing.fetch_add(1, Ordering::SeqCst);
        #[cfg(test)]
        self.pause(ReservePoint::Marked);
        let admitted = !self.reserve_closed.load(Ordering::SeqCst) && {
            #[cfg(test)]
            self.pause(ReservePoint::Checked);
            self.fill_slot(line)
        };
        #[cfg(test)]
        self.pause(ReservePoint::Stored);
        self.publishing.fetch_sub(1, Ordering::SeqCst);
        admitted
    }

    /// Stores `line` in the first free slot that can be try-locked, starting from a rotating slot.
    /// The number is taken, and both counts raised, while the slot is held, so the writer (which
    /// locks the slot to take the record) sees them all.
    pub(super) fn fill_slot(&self, line: String) -> bool {
        let start = self.reserve_cursor.fetch_add(1, Ordering::Relaxed) % RESERVE_SLOTS;
        for offset in 0..RESERVE_SLOTS {
            let slot = &self.reserve[(start + offset) % RESERVE_SLOTS];
            let mut held = match slot.try_lock() {
                Ok(guard) => guard,
                Err(TryLockError::Poisoned(poisoned)) => poisoned.into_inner(),
                Err(TryLockError::WouldBlock) => continue,
            };
            if held.is_some() {
                continue;
            }
            let seq = self.next_seq.fetch_add(1, Ordering::SeqCst) + 1;
            self.queued.fetch_add(1, Ordering::SeqCst);
            self.reserved.fetch_add(1, Ordering::SeqCst);
            *held = Some(Entry { line, seq });
            return true;
        }
        false
    }

    // END non-waiting reserve publication

    #[cfg(test)]
    pub(super) fn pause(&self, point: ReservePoint) {
        let hook = locked(&self.pauses).clone();
        if let Some(hook) = hook {
            hook(point);
        }
    }

    /// Takes every record out of the reserve, locking each slot, into `taken`.
    pub(super) fn drain_reserve(&self, taken: &mut VecDeque<Entry>) -> usize {
        let mut count = 0;
        let mut found = Vec::new();
        for (index, slot) in self.reserve.iter().enumerate() {
            if let Some(entry) = locked(slot).take() {
                found.push(entry);
                count += 1;
            }
            #[cfg(test)]
            self.pause(ReservePoint::Scanned(index));
            #[cfg(not(test))]
            let _ = index;
        }
        found.sort_by_key(|entry| entry.seq);
        taken.extend(found);
        count
    }

    /// Records that these error numbers were written and the sink flushed: advances the watermark
    /// over them and every number that was waiting behind them, and keeps the rest in the set.
    pub(super) fn mark_delivered(&self, written: &mut Vec<u64>) {
        if written.is_empty() {
            return;
        }
        written.sort_unstable();
        let mut gate = locked(&self.gate);
        for number in written.drain(..) {
            if number == gate.watermark + 1 {
                gate.watermark = number;
                loop {
                    let next = gate.watermark + 1;
                    if !gate.ahead.remove(&next) {
                        break;
                    }
                    gate.watermark = next;
                }
            } else {
                gate.ahead.insert(number);
            }
        }
        #[cfg(test)]
        {
            gate.ahead_peak = gate.ahead_peak.max(gate.ahead.len());
        }
        self.changed.notify_all();
    }
}
