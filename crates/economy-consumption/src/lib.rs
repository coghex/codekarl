//! What homes eat, burn and wear, and what a day makes before the market: the meals, the plans of food and fuel, the rents and the fees of
//! storehouses, and what goes on as alms.

#![deny(unsafe_code)]

use ck_economy::BuildingState;
use ck_economy::BuildingType;
use ck_economy::CounterBuckets;
use ck_economy::DailyConsumptionLedger;
use ck_economy::DataError;
use ck_economy::EconomyState;
use ck_economy::Employment;
use ck_economy::Expedition;
use ck_economy::FarmlandQuality;
use ck_economy::Good;
use ck_economy::HousingFill;
use ck_economy::JobPool;
use ck_economy::LandCounts;
use ck_economy::LevelRecord;
use ck_economy::Method;
use ck_economy::MovedAssets;
use ck_economy::Phase;
use ck_economy::PlaceProductionLedger;
use ck_economy::PlaceState;
use ck_economy::PlaceWaters;
use ck_economy::PopConsumption;
use ck_economy::PopHousing;
use ck_economy::PopState;
use ck_economy::ProductionLedger;
use ck_economy::RecipeFraction;
use ck_economy::RecipeInput;
use ck_economy::Rules;
use ck_economy::WorkersPart;
use ck_economy::bigint;
use ck_economy::building_job_pools;
use ck_economy::cold;
use ck_economy::contracts;
use ck_economy::daily_ledger;
use ck_economy::daily_rounding;
use ck_economy::deaths;
use ck_economy::diet_rows;
use ck_economy::fractions;
use ck_economy::herd_maximums;
use ck_economy::herd_supplies;
use ck_economy::largest_remainder;
use ck_economy::population;
#[cfg(any(test, feature = "test-fixtures"))]
use ck_economy::rehydrate_market_prices;
use ck_economy::resolve_owner_shares;
use ck_economy::resolved_owner_shares_readonly;
use ck_economy::staffed_job_days;
use ck_economy::value_at_price;
use ck_economy::wages;
use ck_economy::working_method_levels;
use ck_economy_herds_upkeep::building_condition;
use ck_economy_herds_upkeep::status;
use ck_economy_production::daily_capacity;
use ck_economy_production::recipe_batch;
#[cfg(test)]
use ck_sim::Canonical;
use ck_sim::Date;
use rayon::prelude::*;
use std::collections::BTreeMap;
// The modules keep the names that they have in `ck-economy`.
use ck_economy::internal::consumption::GoodsMovements;
use ck_economy::internal::consumption::HomeSize;
use ck_economy::internal::consumption::ReceiptCaps;
use ck_economy::internal::consumption::TasteSnapshot;
use ck_economy::internal::consumption::WAGE_HISTORY_MONTHS;
use ck_economy::internal::consumption::add_counter_units;
use ck_economy::internal::consumption::add_daily_good;
use ck_economy::internal::consumption::apportion_food;
use ck_economy::internal::consumption::body;
use ck_economy::internal::consumption::building_market_holding;
use ck_economy::internal::consumption::building_records;
use ck_economy::internal::consumption::contract_data;
use ck_economy::internal::consumption::core_errors;
use ck_economy::internal::consumption::counter_records;
use ck_economy::internal::consumption::credit_benefits;
#[cfg(any(test, feature = "test-fixtures"))]
use ck_economy::internal::consumption::daily_ownership;
use ck_economy::internal::consumption::debit_storehouse;
use ck_economy::internal::consumption::drift_value;
use ck_economy::internal::consumption::economy_state;
use ck_economy::internal::consumption::food_credit;
use ck_economy::internal::consumption::food_rules;
use ck_economy::internal::consumption::good_staffing;
use ck_economy::internal::consumption::herding_soft_maximums_exact;
use ck_economy::internal::consumption::household_state;
use ck_economy::internal::consumption::is_craft_workshop;
use ck_economy::internal::consumption::last_person_assets;
use ck_economy::internal::consumption::ledger_ops;
use ck_economy::internal::consumption::live_species;
use ck_economy::internal::consumption::method_suitability_pm;
use ck_economy::internal::consumption::missing_data;
use ck_economy::internal::consumption::movement_assets;
use ck_economy::internal::consumption::mul_div_floor;
use ck_economy::internal::consumption::needs_draw_order;
use ck_economy::internal::consumption::ore_claims;
use ck_economy::internal::consumption::overflow_routes;
use ck_economy::internal::consumption::overflow_settlement;
use ck_economy::internal::consumption::ownership_shares;
use ck_economy::internal::consumption::pop_market_holding;
use ck_economy::internal::consumption::pop_store_accepts;
use ck_economy::internal::consumption::population_moves;
use ck_economy::internal::consumption::production_ledgers;
use ck_economy::internal::consumption::production_season;
use ck_economy::internal::consumption::receive_pop;
use ck_economy::internal::consumption::record_loss;
use ck_economy::internal::consumption::record_stock_change;
use ck_economy::internal::consumption::resolve_owner_shares_for;
use ck_economy::internal::consumption::route_pop_surplus;
use ck_economy::internal::consumption::route_pop_surplus_excluding;
use ck_economy::internal::consumption::rules_data;
use ck_economy::internal::consumption::settle_overflow_credited;
use ck_economy::internal::consumption::spoilage;
use ck_economy::internal::consumption::staged_assets;
use ck_economy::internal::consumption::state_records;
use ck_economy::internal::consumption::storehouse_physical_stock_checked;
use ck_economy::internal::consumption::storehouses;
use ck_economy::internal::consumption::sum_world_stock;
use ck_economy::internal::consumption::supper_state;
use ck_economy::internal::consumption::tools_goods;
use ck_economy::internal::consumption::total_herds;
#[cfg(test)]
use ck_economy::internal::consumption::total_state_stored_goods;
use ck_economy::internal::consumption::total_stored_goods;
use ck_economy::internal::consumption::trade_data;
use ck_economy::internal::consumption::water;
use ck_economy::internal::consumption::workshop_earnings;
use ck_economy_herds_upkeep::internal::consumption::grazing;
use ck_economy_herds_upkeep::internal::consumption::herd_condition;
use ck_economy_herds_upkeep::internal::consumption::herd_levels;
use ck_economy_herds_upkeep::internal::consumption::manure;
use ck_economy_herds_upkeep::internal::consumption::market_data;
use ck_economy_herds_upkeep::internal::consumption::upkeep;
use ck_economy_production::internal::consumption::LiveCaps;
use ck_economy_production::internal::consumption::church_light;
use ck_economy_production::internal::consumption::daily_production;
use ck_economy_production::internal::consumption::daily_recipe;
use ck_economy_production::internal::consumption::fuel_credit;
use ck_economy_production::internal::consumption::opening_output_for_records;
use ck_economy_production::internal::consumption::recipe;
use ck_economy_production::internal::consumption::salting;
use ck_economy_production::internal::consumption::start_formulas;
use ck_economy_production::internal::consumption::stock_receipts;
use ck_economy_production::internal::consumption::storage_capacity;
use ck_economy_production::internal::consumption::supply;
use ck_economy_production::internal::consumption::to_order;
use ck_economy_production::internal::consumption::wage_offers;
use ck_economy_production::internal::consumption::workers_part;
use ck_economy_production::internal::consumption::workshop_store;

pub mod boat_wear;
mod building_orders;
pub mod clientship;
pub mod clothing;
mod comfort_groups;
pub mod culture_goods;
mod culture_targets;
pub mod daily_stage;
mod dated_alms;
pub mod diet_classes;
mod evening_keeping;
mod evening_meal;
mod food_draw;
pub mod food_energy;
mod food_lots;
pub mod food_plan;
mod food_targets;
mod fresh_food;
pub mod fuel;
mod home_goods;
pub mod internal;

#[cfg(any(test, feature = "test-fixtures"))]
#[doc(hidden)]
pub mod fixtures;
mod left_assets;
mod liquidation_payday;
mod meal_energy;
#[cfg(any(test, feature = "test-fixtures"))]
mod moved_workers;
mod owner_turn;
mod pop_diets;
mod rent_collection;
pub mod stored_feed;
mod storehouse_payments;

use building_orders::{
    building_market_sells, building_supply_protection, keep_no_fresh_food_for_keeping,
    one_building_protection, unlocked_buildings, unlocked_supply_protection,
};
#[cfg(test)]
use culture_targets::credit_culture_use;
pub use culture_targets::{
    culture_trial_places, live_comfort_targets_cultured, validate_culture_goods,
};
use dated_alms::receive_goods;
pub use dated_alms::{route_daily_raw, route_daily_recipe};
pub use evening_meal::finish_noon;
use food_draw::butcher_emergency_with_locks;
pub use food_targets::live_food_targets_cultured;
use food_targets::{
    food_target_units, food_total, normalized_diet_shares, projected_orders_with,
    projected_pop_food_units,
};
pub use fuel::initialize_cold_coverage;
pub use left_assets::CarriedAssets;
use owner_turn::{FreshRights, OwnerTurn, TurnPool};
pub use storehouse_payments::storage_keeper_claims;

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
