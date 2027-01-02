//! The daily and monthly step of the economy, above the crates that hold its systems. The application uses the whole economy through this
//! crate, which passes on all that `ck-economy`, `ck-economy-contracts`, `ck-economy-hiring`, `ck-economy-trade` and `ck-economy-opening` show except their `internal` parts.

#![deny(unsafe_code)]

#[expect(
    hidden_glob_reexports,
    reason = "named here, the internal parts are not passed on by the line above"
)]
use ck_economy::internal;
pub use ck_economy::*;
use ck_economy_contracts::internal as contract_step;
pub use ck_economy_contracts::{clientship, contracts, security};
use ck_economy_hiring::internal as hiring_step;
pub use ck_economy_hiring::{
    place_accidents, place_death_plan, place_deaths, place_deliveries, place_demography,
    place_hiring, place_hour, place_movement, structural_losses, structural_month,
};
use ck_economy_market::internal as market_step;
pub use ck_economy_market::target_price;
pub use ck_economy_opening::*;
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

#[cfg(any(test, feature = "test-fixtures"))]
#[doc(hidden)]
pub mod fixtures;
mod step;

/// The planner, by the name that the step gives it.
use ck_economy_switching::internal as planner;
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
