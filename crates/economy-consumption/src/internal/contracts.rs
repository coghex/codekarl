//! The part of `ck_economy::internal::contracts` that came here with its modules, and the rest of it.

pub use ck_economy_production::internal::contracts::*;

/// The food of a place by home.
pub mod food_lots {
    pub use ck_economy::internal::contracts::food_lots::*;

    pub use crate::food_lots::divide_lots;
}

/// What a home keeps to eat.
pub mod food_plan {
    pub use ck_economy::internal::contracts::food_plan::*;

    pub use crate::food_plan::home::kept_with;
    pub use crate::food_plan::work::{renew, tell};

    /// The days of alms.
    pub mod alms {
        pub use crate::food_plan::alms::alms_day_of;
    }
}

/// Fuel for homes.
pub mod fuel {
    pub use crate::fuel::debit_comfort_first;
}

/// Where goods go that have no room.
pub mod overflow_routes {
    pub use ck_economy::internal::contracts::overflow_routes::*;

    pub use crate::dated_alms::{alms_receivers, release_vehicles};
}
