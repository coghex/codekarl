//! What only the tests of `ck-economy-opening-replay` need of the private parts of this crate. It is in no production build.

pub use ck_economy::internal::replay_testing::*;
/// Parts of `church_light`.
pub mod church_light {
    /// Lights the lamps of every church of the place for a day of play.
    ///
    /// # Errors
    /// Returns an error for invalid locks, plans or balances.
    pub fn burn(
        rules: &ck_economy::Rules,
        place: &mut ck_economy::PlaceState,
        date: crate::Date,
        prices: &[u64],
        locks: &ck_economy::contracts::PlaceEstateLocks,
        opened: &mut [u64],
    ) -> Result<(), ck_economy::DataError> {
        crate::church_light::burn(rules, place, date, prices, locks, opened)
    }
}

/// Parts of `daily_recipe::keeping`.
pub mod keeping {
    /// How often this thread has planned a batch again.
    #[must_use]
    pub fn planned_again() -> usize {
        crate::daily_recipe::keeping::PLANNED_AGAIN.get()
    }
}
