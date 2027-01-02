//! The animals of a place, on grass and in the stall, and the upkeep of its buildings and tools; with the land that both stand on.

#![deny(unsafe_code)]

use ck_economy::internal::herds::{
    active_herd_rooms, attributed_job_days_exact, contract_data, economy_state, ground_capacity,
    herd, herd_rules, herd_standard_level, is_craft_workshop, land_claims, ledger_ops, market_data,
    method_rules, missing_data, ore_claims, owner_shares_readonly, ownership_shares, rules_data,
    spoilage, state_records, status_rules, tools_goods, trade_data, workshop_earnings,
};
use ck_economy::{
    BuildingCost, BuildingForm, BuildingState, BuildingType, DataError, EconomyState, HerdSpecies,
    JobPool, LandCounts, PlaceState, ProductionJob, RecipeInput, Rules, StatusOrder, away, bigint,
    building_job_pools, contracts, derive_level_sums, fractions, herd_maximums,
    resolve_owner_shares, working_method_levels,
};
use ck_sim::Date;
use std::collections::BTreeMap;

pub mod building_condition;
pub mod common_grazing;
pub mod grazing;
mod herd_capacity;
pub mod herd_condition;
pub mod internal;
mod land_limits;
mod manure;
mod resident_signals;
pub mod status;
pub mod stored_feed;
pub mod upkeep;

use herd_capacity::herd_levels;
use herd_capacity::herding_care_exact;

pub use land_limits::building_footprint;
pub use land_limits::can_build;
pub use land_limits::max_buildable_m2;
pub use land_limits::natural_shelter;
pub use land_limits::validate_water_access;

#[cfg(test)]
use ck_economy::*;
#[cfg(test)]
use ck_economy_test_support as fixtures;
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
mod lower_tests;
