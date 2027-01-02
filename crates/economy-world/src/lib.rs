//! The daily and monthly step of the economy, above the crates that hold its systems. The application uses the whole economy through this
//! crate, which passes on all that `ck-economy`, `ck-economy-consumption`, `ck-economy-contracts`, `ck-economy-herds-upkeep`, `ck-economy-hiring`, `ck-economy-production`, `ck-economy-trade` and `ck-economy-opening` show except their `internal` parts.

#![deny(unsafe_code)]

pub use ck_economy::*;
#[expect(
    hidden_glob_reexports,
    reason = "named here, the internal parts are not passed on by the line above"
)]
use ck_economy_consumption::internal;
pub use ck_economy_consumption::{
    CarriedAssets, boat_wear, clothing, culture_goods, culture_trial_places, daily_stage,
    diet_classes, finish_noon, food_energy, food_plan, fuel, initialize_cold_coverage,
    live_comfort_targets_cultured, live_food_targets_cultured, route_daily_raw, route_daily_recipe,
    storage_keeper_claims, stored_feed, validate_culture_goods,
};
use ck_economy_contracts::internal as contract_step;
pub use ck_economy_contracts::{clientship, contracts, security};
pub use ck_economy_herds_upkeep::{
    building_condition, building_footprint, can_build, common_grazing, grazing, herd_condition,
    max_buildable_m2, natural_shelter, status, upkeep, validate_water_access,
};
use ck_economy_hiring::internal as hiring_step;
pub use ck_economy_hiring::{
    place_accidents, place_death_plan, place_deaths, place_deliveries, place_demography,
    place_hiring, place_hour, place_movement, structural_losses, structural_month,
};
use ck_economy_market::internal as market_step;
pub use ck_economy_market::target_price;
pub use ck_economy_opening::*;
pub use ck_economy_production::{
    daily_capacity, daily_production, daily_recipe, farmed_suitability, recipe, recipe_batch,
    supply, validate_level_records, validate_switch_years,
};
pub use ck_economy_switching::switching;
use ck_economy_trade::internal as trade_step;
pub use ck_economy_trade::*;

/// The replay of the year before the start: what it hands over, and the report on it. The application uses these names.
pub mod opening_replay {
    pub use ck_economy_opening_replay::{
        FoodReadiness, FuelCause, FuelReadiness, OPENING_STOCKS_RULE_VERSION, PlaceLedger,
        ProductionReadiness, ReadinessReport, StageAHandoff, StageAPlace, readiness_report,
    };
}

mod daily_consumption;
#[cfg(any(test, feature = "test-fixtures"))]
#[doc(hidden)]
pub mod fixtures;
mod step;

/// The planner, by the name that the step gives it.
use ck_economy_switching::internal as planner;
pub use daily_consumption::{run_daily_consumption, run_supper, run_supper_staged};
pub use step::{
    JointDailyInputs, run_closing_payday, run_daily_economy, run_daily_economy_with_climate,
    run_daily_economy_with_context, run_daily_economy_with_degree_hours,
    run_daily_economy_with_floors, run_daily_economy_with_land, run_daily_economy_with_quality,
    run_daily_economy_with_trade_neighbours, run_joint_daily_economy, run_noon_economy,
};

// The tests of the step's private parts.
#[cfg(test)]
mod daily_requests_degree_hour_tests;
#[cfg(test)]
mod daily_requests_step_error_tests;
#[cfg(test)]
mod daily_sequence_transaction_tests;
#[cfg(test)]
mod noon_retry_tests;
#[cfg(test)]
mod production_payday_tests;
