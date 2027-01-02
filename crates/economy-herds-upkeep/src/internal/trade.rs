//! What `ck-economy-trade` needs of the private parts of this crate. An item leaves once the module that holds it has a crate of its own.

pub use crate::herd_capacity::herd_levels;
pub use ck_economy::internal::trade::*;

/// The condition of animals.
pub mod herd_condition {
    pub use crate::herd_condition::take_heads;
    pub use ck_economy::internal::trade::herd_condition::*;

    /// Refuse a saved economy with animals that cannot stand as it says. With the game hour `now` all animals at home must have been fed
    /// at the last noon before it, or have come since; without it no day of feeding is compared with the clock.
    ///
    /// # Errors
    /// Names the first place where they are.
    #[inline]
    pub fn validate(
        rules: &crate::Rules,
        state: &crate::EconomyState,
        now: Option<u64>,
    ) -> Result<(), crate::DataError> {
        crate::herd_condition::validate(rules, state, now)
    }
}

/// The standing of homes.
pub mod status {
    /// Rebuild the claim at a reader that carries the place's estate snapshot.
    #[inline]
    #[must_use]
    pub fn herd_plan_with_locks(
        rules: &crate::Rules,
        place: &crate::PlaceState,
        locks: &crate::contracts::PlaceEstateLocks,
        unlocked: bool,
    ) -> Option<crate::status::HerdPlan> {
        crate::status::herd_plan_with_locks(rules, place, locks, unlocked)
    }
}

/// Feed from the stores.
pub mod stored_feed {
    /// What each owner of a building has of `free` units of a good there, by their `shares`. What animals ate this noon comes off the part of
    /// their owner alone.
    ///
    /// # Errors
    /// Names what does not fit.
    #[inline]
    pub fn parts_of(
        building: &crate::BuildingState,
        good: usize,
        free: u128,
        shares: &[u64],
    ) -> Result<Vec<u128>, &'static str> {
        crate::stored_feed::parts_of(building, good, free, shares)
    }
}
