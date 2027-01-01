//! What the crates above this one need of its private parts: the day's step, and the start of the economy. It is no interface for other
//! callers, and `ck-economy-world` does not pass it on.

/// Trade jobs and their crews.
pub mod trade {
    pub use crate::trade::attendance::{accumulate_sick_days, count_days_away, take_days_away};
    pub use crate::trade::lifecycle::{
        give_freed_boats, give_vehicle, start_new_job, start_ready_with_locks,
    };
    pub use crate::trade::stock::take_waiting_with_locks;
    #[cfg(any(test, feature = "test-fixtures"))]
    pub use crate::trade::{lifecycle::start_ready, stock::take_waiting};

    /// Fills a trade job with what it lacks and its trader holds.
    ///
    /// # Errors
    /// Returns an error for a job or stock that does not fit the rules.
    #[cfg(any(test, feature = "test-fixtures"))]
    pub fn fill_job_with_locks(
        rules: &crate::Rules,
        place: &mut crate::PlaceState,
        prices: &[u64],
        index: usize,
        locks: &crate::contracts::PlaceEstateLocks,
        store: &mut crate::food_lots::FoodStore<'_>,
    ) -> Result<(), crate::DataError> {
        crate::trade::stock::fill_job_with_locks(rules, place, prices, index, locks, store)
    }
}

/// The trips under way.
pub mod expedition {
    pub use crate::expedition::dispatch_and_returns::{complete_return, plan_ticks};
    #[cfg(any(test, feature = "test-fixtures"))]
    pub use crate::expedition::hourly_travel_and_noon::advance_opening;
}

/// How a trader chooses a trip.
pub mod choose {
    pub use crate::choose::look_search::{LookTaste, look_taste};
    pub use crate::choose::trade_looks::run_first_looks;
    #[cfg(any(test, feature = "test-fixtures"))]
    pub use crate::choose::trade_looks::run_looks_worked;
}
