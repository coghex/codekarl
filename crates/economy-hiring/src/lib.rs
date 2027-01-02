//! Who works where: the month of hiring, moves between places, the way back to work, and what the hour and the month take from a
//! place by birth, age, accident, sickness, death and decay.

#![deny(unsafe_code)]

use ck_economy::{
    BuildingState, BuildingType, CounterBuckets, DataError, EconomyState, Employment,
    FarmlandQuality, JobPool, LandCounts, Method, NearbyPlace, PlaceProductionLedger, PlaceState,
    PlaceWaters, PopState, ProductionJob, ProductionLedger, Rules, SexCounts, SexShares, away,
    births, body, building_job_pools, condition_start, contracts, daily_ledger, fractions,
    herd_rooms, housing_fill, largest_remainder, level_job_pools, place_births, place_disability,
    population, population_transfer, resolve_owner_shares, security, wages, working_method_levels,
};
use ck_economy_consumption::food_energy;
use ck_economy_herds_upkeep::herd_condition;
use ck_economy_production::supply;
use ck_sim::Date;
// The modules keep the names that they have in `ck-economy`.
use ck_economy::internal::hiring::{
    BorrowedJobPool, ForgottenOwner, accrue_leave, add_counter_units,
    borrowed_building_job_pools_into, building_owners, cold, contract_data, death_risks, deaths,
    diet_rows, drift_value, economy_state, end_worked_days, ensure_pop_with_estates,
    fill_monthly_hiring, give, hiring_cap, local_employment, lost_jobs, missing_data,
    owner_pop_kind, place_ageing, place_disease, reconcile_intervening_stock, resolve_emptied_pop,
    resolve_owner_shares_for, resolve_place_ownership, satisfaction_adjusted, settle_overflow,
    source_order, staffed_production, staged_assets, state_records, storage_keeper_pool,
    total_herds, total_stored_goods, trade_data,
};
use ck_economy_consumption::internal::hiring::{
    charge_storehouse_fees_traced, collect_monthly_rent_traced, food_plan, fuel,
    last_person_assets, night_soil, transfer_movement_assets,
};
use ck_economy_herds_upkeep::internal::hiring::building_condition;
use ck_economy_production::internal::hiring::{forecast, recipe, to_order};

mod harvest_labour;
pub mod internal;
mod job_ranking;
pub mod place_accidents;
pub mod place_death_plan;
pub mod place_deaths;
pub mod place_deliveries;
pub mod place_demography;
pub mod place_hiring;
pub mod place_hour;
pub mod place_movement;
pub mod structural_losses;
pub mod structural_month;
mod vacated_jobs;
mod worker_settlement;

#[cfg(any(test, feature = "test-fixtures"))]
#[doc(hidden)]
pub mod fixtures;

#[cfg(any(test, feature = "test-fixtures"))]
use ck_economy::internal::hiring::standing_job_pools;
#[cfg(test)]
use ck_economy::*;
#[cfg(test)]
use ck_economy_herds_upkeep::upkeep;
#[cfg(test)]
use ck_economy_production::*;

/// The shared fixtures by the names that they have in the tests of `ck-economy`.
#[cfg(test)]
mod swap_tests {
    pub(crate) use ck_economy_test_support::*;
}
#[cfg(test)]
mod tests {
    pub(crate) use ck_economy_test_support::*;
}

#[cfg(test)]
mod building_tests;
#[cfg(test)]
mod lower_tests;
#[cfg(test)]
mod movement_tests;
