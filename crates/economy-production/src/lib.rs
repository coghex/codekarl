//! The workshops and the fields.

#![deny(unsafe_code)]

use ck_economy::internal::production::{
    PendingOverflow, WAGE_HISTORY_MONTHS, attributed_job_days_exact, building_records,
    contract_data, core_errors, daily_rounding, debit_storehouse, food_credit, food_rules,
    good_staffing, ground_capacity, herd, herd_standard_level, herding_soft_maximums_exact,
    household_rules, is_craft_workshop, land_claims, ledger_ops, level_records, manager_factor,
    manure, method_rules, method_suitability_pm, missing_data, mul_div_floor,
    no_building_fuel_reserves, owner_shares_readonly, ownership_shares, pool_staffing,
    production_season, receive_own_make_with_caps, receive_pop, record_food_receipt,
    record_shared_food_payment, rules_data, spoilage, staffed_production, standing_job_pools,
    standing_places, state_records, stock_receipts, storage_capacity, storage_keeper_pool,
    stored_feed, trade_data, water, workshop_earnings,
};
use ck_economy::{
    BuildingForm, BuildingState, BuildingType, DataError, Digging, EconomyState, Employment,
    FarmlandQuality, Good, JobPool, LandCounts, LevelRecord, LocalTools, MATURE_PAYDAYS, Method,
    PlaceProductionLedger, PlaceState, PlaceWaters, PopState, ProductionJob, ProductionLedger,
    Recipe, RecipeInput, RecipeState, Rules, WorkInHand, WorkersPart, away, bigint, body,
    building_job_pools, contracts, derive_level_sums, fractions, herd_maximums, herd_rooms,
    herd_supplies, is_farm_like, largest_remainder, level_job_pools, population,
    resolved_owner_shares_readonly, staffed_job_days, wages, working_method_levels,
};
use ck_economy_herds_upkeep::internal::production::{
    building_condition, herd_condition, herding_care_exact, upkeep,
};
use ck_economy_herds_upkeep::status;
use ck_sim::Date;
use ck_sim::days_in_month;
use std::collections::BTreeMap;

mod church_light;
pub mod daily_capacity;
pub mod daily_production;
pub mod daily_recipe;
pub mod daily_stage;
mod forecast;
pub mod fuel;
mod level_validation;
mod live_caps;
mod opening_hands;
mod opening_recipes;
mod payday_credits;
mod payday_plan;
mod production_validation;
pub mod recipe;
pub mod recipe_batch;
mod salting;
mod seasonal_accounts;
mod start_formulas;
pub mod supply;
mod to_order;
mod wage_offers;
mod wage_payments;
mod workers_part;
mod workshop_store;

use live_caps::LiveCaps;
use live_caps::building_good_cap;
use live_caps::receive_building;
use live_caps::receive_storehouse;
use production_validation::check_level_records;
use production_validation::check_production_carries;
use production_validation::check_recipe_state;
use seasonal_accounts::seasonal_accounts;
use wage_payments::payday_division;

#[cfg(any(test, feature = "test-fixtures"))]
#[doc(hidden)]
pub mod fixtures;
pub mod internal;
#[cfg(test)]
use ck_economy::*;
/// The shared fixtures by the names that they have in the tests of `ck-economy`.
#[cfg(test)]
mod swap_tests {
    pub(crate) use crate::fixtures::*;
}
#[cfg(test)]
mod tests {}
#[cfg(test)]
mod lower_tests;

pub use level_validation::validate_level_records;
pub use production_validation::validate_switch_years;
pub use seasonal_accounts::farmed_suitability;
