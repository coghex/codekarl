//! The planner of levels: what each building's look finds to add, give up or switch, and the moves that follow from it.

#![deny(unsafe_code)]

#[cfg_attr(
    not(test),
    expect(
        clippy::wildcard_imports,
        reason = "the planner names the economy's items by the paths that they have in `ck-economy`"
    )
)]
use ck_economy::{internal::*, *};
use ck_economy_market::internal::look_days;
use ck_sim::Date;

/// Read-only comparisons of production methods, and the moves that a building plans and makes.
pub mod switching;

/// What the day in `ck-economy-world` calls of the planner. It is no interface for other callers, and that crate does not pass it on.
pub mod internal {
    pub use crate::switching::look_dispatch::plan_place_switches;
    pub use crate::switching::monthly_pause::monthly_pause_seeded;
    pub use crate::switching::saved_moves::run_place_switches_with_estates;
    // The tests of whole days make moves and looks of their own with these.
    #[cfg(any(test, feature = "test-fixtures"))]
    pub use crate::switching::{
        chains::LevelGroup, level_settlement::make_move, look_dispatch::look_with_test_offers,
        monthly_pause::monthly_pause, saved_moves::run_place_switches,
    };
}

#[cfg(test)]
use ck_economy::internal::{
    food_targets::projected_pop_orders,
    production_validation::{check_level_records, check_production_carries},
    stock_receipts::{receive_building, receive_storehouse},
    storage_capacity::{store_capacity_ml, volume_used},
};
#[cfg(test)]
use ck_economy_market::internal::testing::daily_market_orders;
#[cfg(test)]
use ck_economy_test_support as fixtures;
#[cfg(test)]
use ck_sim::days_in_month;

/// The shared fixtures by the names that they have in the tests of `ck-economy`.
#[cfg(test)]
mod tests {
    pub(crate) use ck_economy_test_support::*;
}
#[cfg(test)]
mod swap_tests {
    pub(crate) use ck_economy_test_support::*;
}

mod boat_wear {
    pub(crate) use ck_economy::boat_wear::*;
}

mod body {
    pub(crate) use ck_economy::body::*;
}

mod building_condition {
    pub(crate) use ck_economy::building_condition::*;
}

mod contracts {
    pub(crate) use ck_economy::contracts::*;
}

#[cfg(test)]
mod daily_production {
    pub(crate) use ck_economy::daily_production::*;
    pub(crate) use ck_economy::internal::daily_production::*;
}

mod food_plan {
    pub(crate) use ck_economy::internal::food_plan::*;
}

mod fractions {
    pub use ck_economy::fractions::*;
}

mod fuel {
    pub(crate) use ck_economy::fuel::*;
    pub(crate) use ck_economy::internal::fuel::*;
}

mod herd_condition {
    pub(crate) use ck_economy::herd_condition::*;
}

mod ore_claims {
    pub(crate) use ck_economy::internal::ore_claims::*;
    pub(crate) use ck_economy::ore_claims::*;
}

#[cfg(test)]
mod place_hiring {
    pub(crate) use ck_economy::internal::place_hiring::*;
}

#[cfg(test)]
mod pop_diets {
    pub(crate) use ck_economy::internal::pop_diets::*;
}

#[cfg(test)]
mod recipe {
    pub(crate) use ck_economy::internal::recipe::*;
}

mod spoilage {
    pub(crate) use ck_economy::internal::spoilage::*;
}

mod structural_losses {
    pub(crate) use ck_economy::internal::structural_losses::*;
}

mod supply {
    pub(crate) use ck_economy::internal::supply::*;
    pub(crate) use ck_economy::supply::*;
}

#[cfg(test)]
mod trade {
    pub(crate) use ck_economy_trade::internal::trade::give_freed_boats;
}

mod upkeep {
    pub(crate) use ck_economy::internal::upkeep::*;
}

mod workshop_earnings {
    pub(crate) use ck_economy::workshop_earnings::*;
}
