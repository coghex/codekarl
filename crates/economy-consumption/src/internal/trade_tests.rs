//! The part of `ck_economy::internal::trade_tests` that came here with its modules, and the rest of it.

#[cfg(any(test, feature = "test-fixtures"))]
pub use crate::food_draw::butcher_emergency;
pub use crate::food_targets::live_pop_target_units;
pub use ck_economy_production::internal::trade_tests::*;

/// What a home keeps to eat.
pub mod food_plan {
    pub use crate::food_plan::short::{FOOD_DAYS_KEPT, short_of_food_at_with_deductions};
}

/// The arithmetic of meals.
pub mod food_energy {

    /// What a home does when it has nothing else to eat.
    pub mod last_resort {
        pub use crate::food_energy::last_resort::emergency_half;
    }
}
