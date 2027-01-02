//! The contracts between pops: how they are offered and made, paid from month to month and at a death, and ended; clientship; and the
//! security that a lord gives.

#![deny(unsafe_code)]

use ck_economy::{
    BuildingState, DataError, EconomyState, Good, Job, JobKind, NearbyPlace, PlaceState, PopState,
    Rules, ScenarioEconomy, herd_maximums,
};
// The modules keep the names that they have in `ck-economy`.
use ck_economy::internal::contracts::{
    GoodsMovements, LiveSurplus, Reach, Route, add_counter_units, animal_lots, contract_data,
    daily_ledger, daily_production, debit_storehouse, herd_standard_level, ledger_ops,
    missing_data, place_surplus, receive_pop, record_food_payment, record_food_receipt,
    record_shared_food_receipt, scenario_rules, split_with_caps, spoilage, total_stored_goods,
    wages, workshop_earnings,
};
use ck_economy_consumption::internal::contracts::{food_lots, food_plan, fuel, overflow_routes};
use ck_economy_herds_upkeep::internal::contracts::{herd_condition, status};
use ck_economy_production::internal::contracts::{receive_building, receive_storehouse};

pub mod clientship;
pub mod contracts;
pub mod internal;
pub mod security;

#[cfg(test)]
use ck_economy::*;
#[cfg(test)]
use ck_economy_herds_upkeep::building_condition;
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
mod clientship_tests;
#[cfg(test)]
mod lower_tests;
