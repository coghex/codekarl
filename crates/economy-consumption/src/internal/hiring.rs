//! The part of `ck_economy::internal::hiring` that came here with its modules, and the rest of it.

pub use crate::left_assets::transfer_movement_assets;
pub use crate::rent_collection::collect_monthly_rent_traced;
pub use crate::storehouse_payments::charge_storehouse_fees_traced;
pub use ck_economy_production::internal::hiring::*;

/// What a home keeps to eat.
pub mod food_plan {
    pub use crate::food_plan::work::renew;

    /// The days of alms.
    pub mod alms {
        pub use crate::food_plan::alms::alms_day_of;
    }
}

/// Fuel.
pub mod fuel {
    pub use ck_economy_production::internal::hiring::fuel::*;

    pub use crate::fuel::initial_cold_coverage;
}

/// What the last person of a pop leaves.
pub mod last_person_assets {
    pub use crate::left_assets::pass_on_after_move;
}

/// Night soil.
pub mod night_soil {
    pub use ck_economy::internal::hiring::night_soil::*;

    pub use crate::dated_alms::arrive;
}
