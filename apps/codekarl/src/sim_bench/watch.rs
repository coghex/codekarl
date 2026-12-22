//! Splits what the hours cost into days and phases.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use super::counter::{Cost, Counter};
use crate::game::phases::{Phase, PhaseObserver};

/// The phases, and after them what no phase covers.
pub(super) const PARTS: usize = Phase::ALL.len() + 1;
const OTHER: usize = Phase::ALL.len();

/// The name of a part.
pub(super) fn part_name(part: usize) -> &'static str {
    Phase::ALL.get(part).map_or("other", |phase| phase.name())
}

/// What some hours cost, by part, and how many times each part ran (for what no phase covers, the hours).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Parts {
    pub(super) cost: [Cost; PARTS],
    pub(super) calls: [u64; PARTS],
}

impl Parts {
    pub(super) fn total(&self) -> Cost {
        self.cost.iter().copied().sum()
    }

    pub(super) const fn hours(&self) -> u64 {
        self.calls[OTHER]
    }

    pub(super) fn add(&mut self, other: &Self) {
        for (sum, cost) in self.cost.iter_mut().zip(other.cost) {
            *sum += cost;
        }
        for (sum, calls) in self.calls.iter_mut().zip(other.calls) {
            *sum += calls;
        }
    }
}

/// Watches the hours. Whatever is spent between two readings goes to the one part that was innermost then, so the parts never overlap and
/// always add up to the hours. Nothing is counted outside an hour.
pub(super) struct Watch {
    counter: Arc<dyn Counter>,
    tally: Mutex<Tally>,
}

#[derive(Default)]
struct Tally {
    in_hour: bool,
    last: Cost,
    /// The phases begun and not ended, the innermost last.
    open: Vec<usize>,
    parts: Parts,
    /// Why a reading failed: the hour it failed in is not a result.
    failure: Option<String>,
}

impl Tally {
    fn charge(&mut self, counter: &dyn Counter) {
        let spent = counter.read().and_then(|now| {
            let spent = now
                .since(self.last)
                .ok_or("the process's counters went backwards")?;
            self.last = now;
            Ok(spent)
        });
        match spent {
            Ok(spent) => self.parts.cost[self.open.last().copied().unwrap_or(OTHER)] += spent,
            Err(failure) => {
                self.failure.get_or_insert(failure);
            }
        }
    }
}

impl Watch {
    pub(super) fn new(counter: Arc<dyn Counter>) -> Self {
        Self {
            counter,
            tally: Mutex::default(),
        }
    }

    fn tally(&self) -> MutexGuard<'_, Tally> {
        self.tally.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Runs `hour` and counts it.
    ///
    /// # Errors
    /// A counter that could not be read.
    pub(super) fn hour(&self, hour: impl FnOnce()) -> Result<(), String> {
        {
            let mut tally = self.tally();
            tally.last = self.counter.read()?;
            tally.open.clear();
            tally.in_hour = true;
        }
        hour();
        let mut tally = self.tally();
        tally.charge(&*self.counter);
        tally.in_hour = false;
        tally.parts.calls[OTHER] += 1;
        tally.failure.take().map_or(Ok(()), Err)
    }

    /// What the hours since the last call cost.
    pub(super) fn take(&self) -> Parts {
        std::mem::take(&mut self.tally().parts)
    }
}

impl PhaseObserver for Watch {
    fn enter(&self, phase: Phase) {
        let mut tally = self.tally();
        if tally.in_hour {
            tally.charge(&*self.counter);
            tally.open.push(phase as usize);
            tally.parts.calls[phase as usize] += 1;
        }
    }

    fn leave(&self) {
        let mut tally = self.tally();
        if tally.in_hour {
            tally.charge(&*self.counter);
            tally.open.pop();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    /// Reads whatever the test has spent so far.
    #[derive(Default)]
    struct Spent(AtomicU64);

    impl Spent {
        fn spend(&self, amount: u64) {
            self.0.fetch_add(amount, Ordering::SeqCst);
        }
    }

    impl Counter for Spent {
        fn read(&self) -> Result<Cost, String> {
            let now = self.0.load(Ordering::SeqCst);
            Ok(Cost {
                instructions: now,
                cycles: 2 * now,
                cpu_ns: 3 * now,
                wall_ns: 4 * now,
            })
        }
    }

    #[test]
    fn a_nested_phase_is_charged_once_and_the_parts_add_up_to_the_total() {
        let spent = Arc::new(Spent::default());
        let watch = Watch::new(Arc::clone(&spent) as Arc<dyn Counter>);
        // Outside an hour nothing is counted, whatever is entered.
        spent.spend(1_000);
        watch.enter(Phase::Census);
        spent.spend(1_000);
        watch.leave();
        watch
            .hour(|| {
                spent.spend(1);
                watch.enter(Phase::TradeHour);
                spent.spend(10);
                watch.enter(Phase::TraderLooks);
                spent.spend(100);
                watch.leave();
                spent.spend(20);
                watch.leave();
                spent.spend(2);
                watch.enter(Phase::Census);
                spent.spend(5);
                watch.leave();
            })
            .unwrap();
        spent.spend(1_000);
        let parts = watch.take();
        let of = |phase: Phase| {
            (
                parts.cost[phase as usize].instructions,
                parts.calls[phase as usize],
            )
        };
        assert_eq!(of(Phase::TradeHour), (30, 1));
        assert_eq!(of(Phase::TraderLooks), (100, 1));
        assert_eq!(of(Phase::Census), (5, 1));
        assert_eq!((parts.cost[OTHER].instructions, parts.hours()), (3, 1));
        assert_eq!(
            parts.total(),
            Cost {
                instructions: 138,
                cycles: 276,
                cpu_ns: 414,
                wall_ns: 552,
            }
        );
        assert_eq!(watch.take(), Parts::default());
    }

    #[test]
    fn every_phase_has_its_own_place_and_name() {
        let mut names: Vec<_> = (0..PARTS).map(part_name).collect();
        for (place, phase) in Phase::ALL.into_iter().enumerate() {
            assert_eq!(phase as usize, place);
        }
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), PARTS);
    }
}
