//! What only the tests of `ck-economy-production` need of the private parts of this crate. It is in no production build.

pub use ck_economy::internal::production_tests::*;
/// Of `building_condition`.
pub mod building_condition {
    pub use crate::building_condition::repair_progress::take_daily_repair_work;
}

/// Of `upkeep`.
pub mod upkeep {
    pub use crate::upkeep::allocate;
    pub use crate::upkeep::allocate_building;
    pub use crate::upkeep::daily_tools::DailyNeed;
    pub use crate::upkeep::daily_tools::Need;
    pub use crate::upkeep::daily_tools::allocate_building_daily;
    pub use crate::upkeep::level_needs::Allocation;
    /// Of `upkeep::level_needs`.
    ///
    /// # Errors
    /// Returns an error for a class that upkeep does not use, or an amount below zero.
    pub fn need_order(needs: &[Need]) -> Result<Vec<usize>, crate::DataError> {
        crate::upkeep::level_needs::need_order(needs)
    }
}
