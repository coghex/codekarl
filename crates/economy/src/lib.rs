//! Validated economy data and deterministic milestone 9 economy systems and saved state.
//!
//! This crate is independent of maps, windows, Lua and renderers. The application
//! supplies authored scenario data and derived land counts through plain integers.

#![deny(unsafe_code)]
#![cfg_attr(
    test,
    expect(
        clippy::large_stack_arrays,
        reason = "the test harness's generated table of every test in this crate is over 16 KiB once the crate has more than 2,048 tests"
    )
)]

use std::{collections::BTreeMap, error::Error, fmt, fs, path::Path};

use ck_sim::{Canonical, CanonicalError, Date, Reader, days_in_month, encode_length};
use rayon::prelude::*;
use serde::Deserialize;

use start_levels::{Candidate, StartDemand};

pub mod animal_lots;
pub mod away;
pub mod bigint;
pub mod births;
pub mod boat_wear;
pub mod body;
mod budget;
pub mod building_condition;
mod choose;
mod church_light;
pub mod clientship;
pub mod clothing;
pub mod cold;
mod comfort_groups;
pub mod common_grazing;
pub mod condition_opening;
pub mod condition_seed;
pub mod condition_start;
pub mod conditions;
pub mod contracts;
pub mod culture_goods;
pub mod daily_capacity;
pub mod daily_ledger;
pub mod daily_production;
pub mod daily_recipe;
pub mod daily_rounding;
pub mod daily_stage;
pub mod deaths;
pub mod diet_classes;
pub mod diet_rows;
mod digging;
pub mod disease;
pub mod disease_data;
pub mod events;
mod expedition;
mod food_credit;
pub mod food_energy;
pub mod food_expedition;
mod food_lots;
pub mod food_plan;
mod forecast;
pub mod fractions;
mod free_ground;
mod fresh_food;
pub mod fuel;
pub mod genetics;
pub mod good_categories;
pub mod good_market;
pub mod grazing;
mod ground_capacity;
mod herd;
pub mod herd_condition;
mod job_ranking;
pub mod keeper_debt;
mod land_claims;
pub mod lifecycle;
pub mod local_tools;
mod look_days;
mod lost_jobs;
mod manure;
pub(crate) mod market;
mod night_soil;
mod opening;
mod opening_fresh_food;
mod opening_recipes;
pub mod opening_replay;
pub mod ore_claims;
pub mod peoples;
pub mod personality;
pub mod place_accidents;
pub mod place_ageing;
pub mod place_births;
pub mod place_death_plan;
pub mod place_deaths;
pub mod place_deliveries;
pub mod place_demography;
pub mod place_disability;
pub mod place_disease;
pub mod place_hiring;
pub mod place_hour;
pub mod place_movement;
pub mod place_steady;
pub mod population;
pub mod population_transfer;
pub mod recipe;
pub mod recipe_batch;
pub mod roster;
pub(crate) mod rules_class_index;
mod salting;
pub mod security;
mod shared;
pub mod spoilage;
pub mod staged_assets;
mod start_levels;
pub mod status;
pub mod stored_feed;
pub mod structural_losses;
pub mod structural_month;
pub mod supply;
mod swap;
/// Read-only comparisons of production methods.
pub mod switching;
mod to_order;
mod trade;
mod trade_data;
pub mod upkeep;
mod vacated_jobs;
mod wage_offers;
pub mod wages;
mod water;
pub mod weight;
mod worker_settlement;
pub mod workshop_earnings;
mod workshop_store;
pub use choose::{
    ConcurrentJourney, FirstLooks, Journey, LookEvent, LookObserver, LookReport, LookTrace, Modes,
    Paces, Party, Way, Ways, fastest_paces,
};
pub use events::{Epithet, EpithetScope, EpithetTrigger, EventRules};
pub use genetics::{Genetics, PopGenetics};
pub use lifecycle::LifeCycle;
pub use opening::imports::{ImportReport, import_goods};
pub use opening::{OpeningReport, run_opening};
pub use peoples::Peoples;
pub use personality::Personality;
pub use trade::{
    run_trade_hour, run_trade_hour_with_looks, run_trade_hour_with_looks_and_quality,
    run_trade_hour_with_quality, validate_trade_state, validate_trade_state_at,
};
pub use trade_data::expedition::{
    Assigned, Delays, DrivenAnimal, Expedition, ExpeditionRules, ExpeditionVehicle, Group, Hours,
    Leg, Limiter, MOST_LEG_PATH, Mode, PanelMetrics, Phase, Plan, Speed, Term,
};
pub use trade_data::{
    BuildParts, Hands, Job, JobKind, Look, PlaceTrade, TakenApart, TradeCounters, Trip, Vehicle,
    VehicleAnimal, VehicleInput, VehicleKind, VehicleWear,
};

#[cfg(test)]
mod building_materials_tests;
#[cfg(test)]
mod choose_tests;
#[cfg(test)]
mod clientship_tests;
#[cfg(test)]
mod culture_arrival_tests;
#[cfg(test)]
mod events_tests;
#[cfg(test)]
mod expedition_tests;
/// The fixture places and rules of the economy's own tests, which the application's tests of what reads the economy share (CK-433).
#[doc(hidden)]
pub mod fixtures;
#[cfg(test)]
mod genetics_tests;
#[cfg(test)]
mod lifecycle_tests;
#[cfg(test)]
mod lumber_camp_tests;
#[cfg(test)]
mod noble_tests;
#[cfg(test)]
mod opening_tests;
#[cfg(test)]
mod personality_tests;
#[cfg(test)]
mod start_levels_tests;
#[cfg(test)]
mod stone_iron_tests;
#[cfg(test)]
mod swap_tests;
#[cfg(test)]
mod tide_tests;
#[cfg(test)]
mod trade_tests;
#[cfg(test)]
mod workshop_store_tests;

#[cfg(test)]
#[path = "lib/tests.rs"]
pub(crate) mod tests;

#[cfg(test)]
#[path = "lib/character_floor_tests.rs"]
mod character_floor_tests;

#[cfg(test)]
#[path = "lib/owner_shares_readonly_tests.rs"]
mod owner_shares_readonly_tests;

#[cfg(test)]
mod market_tests;
#[cfg(test)]
mod stone_iron_daily_tests;

#[path = "lib/building_orders.rs"]
mod building_orders;
#[path = "lib/building_records.rs"]
mod building_records;
#[path = "lib/construction_rules.rs"]
mod construction_rules;
#[path = "lib/counter_records.rs"]
mod counter_records;
#[path = "lib/culture_targets.rs"]
mod culture_targets;
#[path = "lib/daily_consumption.rs"]
mod daily_consumption;
#[path = "lib/evening_keeping.rs"]
mod evening_keeping;
#[path = "lib/evening_meal.rs"]
mod evening_meal;
#[path = "lib/level_records.rs"]
mod level_records;
#[path = "lib/workers_part.rs"]
mod workers_part;
pub use workers_part::{FoodPart, WorkersPart};
#[path = "lib/supper_state.rs"]
mod supper_state;
pub use supper_state::{MealRecord, SupperState, initialize_supper, validate_supper_state_at};
#[path = "lib/daily_requests.rs"]
mod daily_requests;
#[path = "lib/daily_sequence.rs"]
mod daily_sequence;
#[path = "lib/economy_codec.rs"]
mod economy_codec;
#[path = "lib/economy_state.rs"]
mod economy_state;
#[path = "lib/employment_records.rs"]
mod employment_records;
#[path = "lib/food_draw.rs"]
mod food_draw;
#[path = "lib/food_targets.rs"]
mod food_targets;
#[path = "lib/herd_capacity.rs"]
mod herd_capacity;
#[path = "lib/herd_opening.rs"]
mod herd_opening;
#[path = "lib/home_goods.rs"]
mod home_goods;
#[path = "lib/household_rules.rs"]
mod household_rules;
#[path = "lib/household_state.rs"]
mod household_state;
#[path = "lib/household_validation.rs"]
mod household_validation;
#[path = "lib/housing_fill.rs"]
mod housing_fill;
#[path = "lib/land_limits.rs"]
mod land_limits;
#[path = "lib/last_person_assets.rs"]
mod last_person_assets;
#[path = "lib/level_validation.rs"]
mod level_validation;
#[path = "lib/liquidation_payday.rs"]
mod liquidation_payday;
#[path = "lib/local_employment.rs"]
mod local_employment;
#[path = "lib/market_orders.rs"]
mod market_orders;
#[path = "lib/market_prices.rs"]
mod market_prices;
#[path = "lib/math.rs"]
mod math;
#[path = "lib/meal_energy.rs"]
mod meal_energy;
#[path = "lib/method_rules.rs"]
mod method_rules;
#[path = "lib/movement_assets.rs"]
mod movement_assets;
#[path = "lib/named_population.rs"]
mod named_population;
#[path = "lib/opening_buildings.rs"]
mod opening_buildings;
#[path = "lib/opening_employment.rs"]
mod opening_employment;
#[path = "lib/opening_free_ground.rs"]
mod opening_free_ground;
#[path = "lib/opening_hands.rs"]
mod opening_hands;
#[path = "lib/opening_house_places.rs"]
mod opening_house_places;
#[path = "lib/opening_level_selection.rs"]
mod opening_level_selection;
#[path = "lib/opening_operations.rs"]
mod opening_operations;
#[path = "lib/opening_population.rs"]
mod opening_population;
#[path = "lib/opening_shearing.rs"]
mod opening_shearing;
#[path = "lib/overflow_routes.rs"]
mod overflow_routes;
#[path = "lib/overflow_settlement.rs"]
mod overflow_settlement;
#[path = "lib/owner_turn.rs"]
mod owner_turn;
#[path = "lib/ownership_shares.rs"]
mod ownership_shares;
#[path = "lib/payday_credits.rs"]
mod payday_credits;
#[path = "lib/payday_plan.rs"]
mod payday_plan;
#[path = "lib/pop_diets.rs"]
mod pop_diets;
#[path = "lib/population_moves.rs"]
mod population_moves;
#[path = "lib/production_ledgers.rs"]
mod production_ledgers;
#[path = "lib/production_payday.rs"]
mod production_payday;
#[path = "lib/production_validation.rs"]
mod production_validation;
#[path = "lib/recruitment.rs"]
mod recruitment;
#[path = "lib/rent_collection.rs"]
mod rent_collection;
#[path = "lib/rules_data.rs"]
mod rules_data;
#[path = "lib/rules_validation.rs"]
mod rules_validation;
#[path = "lib/salt_asks.rs"]
mod salt_asks;
#[path = "lib/satisfaction.rs"]
mod satisfaction;
#[path = "lib/scenario_rules.rs"]
mod scenario_rules;
#[path = "lib/seasonal_accounts.rs"]
mod seasonal_accounts;
#[path = "lib/staffed_production.rs"]
mod staffed_production;
#[path = "lib/start_formulas.rs"]
mod start_formulas;
#[path = "lib/start_requests.rs"]
mod start_requests;
#[path = "lib/starting_state_builder.rs"]
mod starting_state_builder;
#[path = "lib/stock_ledger.rs"]
mod stock_ledger;
#[path = "lib/stock_receipts.rs"]
mod stock_receipts;
#[path = "lib/storage_capacity.rs"]
mod storage_capacity;
#[path = "lib/storage_opening.rs"]
mod storage_opening;
#[path = "lib/storehouse_payments.rs"]
mod storehouse_payments;
#[path = "lib/wage_payments.rs"]
mod wage_payments;

use building_orders::building_market_sells;
use building_orders::building_market_sells_with_status;
use building_orders::building_supply_protection;
use building_orders::keep_no_fresh_food_for_keeping;
use building_orders::no_building_fuel_reserves;
use building_orders::one_building_protection;
pub(crate) use building_orders::unlocked_buildings;
pub(crate) use building_orders::unlocked_supply_protection;

pub use building_records::BuildingState;
pub use building_records::LevelRecord;
pub use building_records::MATURE_PAYDAYS;
pub use building_records::RecipeFraction;
pub use building_records::RecipeState;
pub use building_records::StorageIdentity;
pub use building_records::StorehouseAccounts;
pub use building_records::WorkInHand;
use building_records::decode_level_records;
use building_records::encode_level_records;
pub use level_records::LevelRecords;

pub use construction_rules::BuildMethod;
pub use construction_rules::BuildingCost;
pub use construction_rules::BuildingForm;
pub use construction_rules::BuildingType;

pub use counter_records::CounterBuckets;
pub use counter_records::MonthlyCounters;
use counter_records::add_counter_units;
use counter_records::decode_counters;
use counter_records::decode_place_counters;
use counter_records::encode_counters;
use counter_records::encode_place_counters;
use counter_records::prepare_place_counters;
use counter_records::roll_counter_month;
use counter_records::roll_counter_month_preserving_demography;
use counter_records::{record_loss, record_place_loss};

use culture_targets::credit_culture_use;
pub use culture_targets::culture_trial_places;
pub use culture_targets::live_comfort_targets_cultured;
use culture_targets::record_trial_contacts;
#[cfg(test)]
use culture_targets::trial_target_goods;
pub use culture_targets::validate_culture_goods;

pub use daily_consumption::run_daily_consumption;
#[cfg(test)]
use daily_consumption::run_daily_consumption_at_prices;
#[cfg(test)]
pub(crate) use daily_consumption::run_daily_consumption_at_prices_with_stages;
#[cfg(test)]
use daily_consumption::run_daily_consumption_with_ledger;
#[cfg(test)]
use daily_consumption::shed_pop_surplus;
pub use supper_state::{run_supper, run_supper_staged};

pub use daily_requests::JointDailyInputs;
use daily_requests::OrderedProduction;
use daily_requests::record_degree_hours;
use daily_requests::replay_ordered_production;
pub use daily_requests::run_daily_economy_with_climate;
pub use daily_requests::run_daily_economy_with_context;
pub use daily_requests::run_daily_economy_with_degree_hours;
pub use daily_requests::run_daily_economy_with_floors;
pub use daily_requests::run_daily_economy_with_land;
pub use daily_requests::run_daily_economy_with_quality;
pub use daily_requests::run_daily_economy_with_trade_neighbours;
pub use daily_requests::run_joint_daily_economy;
pub use daily_requests::{run_daily_economy, run_noon_economy};

use daily_sequence::run_daily_economy_impl;

pub use economy_state::EconomyState;
#[doc(hidden)]
pub use economy_state::HeldPeasant;
#[doc(hidden)]
pub use economy_state::OpeningPeasantReservations;
pub use economy_state::PlaceState;
pub use economy_state::PlaceWaters;
pub use economy_state::Waters;
use economy_state::allocate_pop_id;

pub use employment_records::Employment;
pub use employment_records::SexCounts;
use employment_records::decode_employment;
use employment_records::encode_employment;

#[cfg(test)]
use food_draw::butcher_emergency;
use food_draw::butcher_emergency_with_locks;
use food_draw::daily_ownership;
use food_draw::debit_storehouse;
#[cfg(test)]
use food_draw::draw_pop;
#[cfg(test)]
use food_draw::held_hunger;

#[cfg(test)]
use food_targets::direct_food_targets;
use food_targets::food_target_units;
use food_targets::food_total;
use food_targets::live_food_targets;
pub use food_targets::live_food_targets_cultured;
use food_targets::normalized_diet_shares;
#[cfg(test)]
use food_targets::pop_target_units;
#[cfg(test)]
use food_targets::projected_buy_units;
use food_targets::projected_orders_with;
use food_targets::projected_pop_food_units;
#[cfg(test)]
use food_targets::projected_pop_order_units;
use food_targets::projected_pop_orders;
use food_targets::tier_target_units;
#[cfg(test)]
use food_targets::tier_target_units_for_days;

pub use fuel::initialize_cold_coverage;

pub use herd_capacity::HerdCapacity;
pub use herd_capacity::HerdProduct;
pub use herd_capacity::HerdSpecies;
pub use herd_capacity::HerdYield;
pub(crate) use herd_capacity::herd_levels;
pub use herd_capacity::herd_maximums;
pub use herd_capacity::herd_rooms;
pub(crate) use herd_capacity::herd_standard_level;
pub use herd_capacity::herd_supplies;
use herd_capacity::herd_wants_with_status;
use herd_capacity::herding_care;
use herd_capacity::herding_soft_maximums_exact;
pub(crate) use herd_capacity::live_species;
use herd_capacity::{active_herd_rooms, herding_care_exact};

#[cfg(test)]
use herd_opening::herd_counts;
use herd_opening::horse_keep_chance;
use herd_opening::opening_herds;
use herd_opening::owned_horse_grazing;

pub use household_rules::FOOD_NEED;
pub use household_rules::FUEL_NEED;
pub use household_rules::Good;
pub use household_rules::GoodsClass;
pub use household_rules::PopType;
pub use household_rules::SexShares;
use household_rules::default_activity;
use household_rules::default_clothing_near_pm;
use household_rules::default_hire_pm;
use household_rules::default_leave_pm;
use household_rules::default_near_pm;
use household_rules::default_security_points;
use household_rules::default_status_points;
pub use night_soil::MealOutput;

pub use household_state::PopConsumption;
pub use household_state::PopState;
use household_state::decode_pop_consumption;
use household_state::encode_pop_consumption;

pub use household_validation::validate_death_plans;
pub use household_validation::validate_food_state;
pub use household_validation::validate_fuel_state;
pub use household_validation::validate_wage_state;

pub use housing_fill::HousingFill;
pub use housing_fill::PopHousing;
#[cfg(test)]
use housing_fill::allocate_people;
use housing_fill::give;
pub use housing_fill::housing_fill;

pub use digging::{Digging, DugGood, DugGround};
pub use land_limits::LandCounts;
pub use land_limits::building_footprint;
pub use land_limits::can_build;
use land_limits::choose_terrain;
pub use land_limits::max_buildable_m2;
pub use land_limits::natural_shelter;
pub use land_limits::validate_water_access;
pub use land_limits::water_access;
pub use land_limits::{FarmlandQuality, mean_fertility};
pub use local_tools::LocalTools;
pub use shared::Shared;
pub use to_order::{Order, ToOrder};

pub use level_validation::derive_level_sums;
pub use level_validation::validate_level_records;

#[cfg(test)]
use liquidation_payday::liquidate_insolvent;
use liquidation_payday::liquidate_insolvent_with_locks;

#[cfg(test)]
use local_employment::JobBudget;
#[cfg(test)]
use local_employment::assign_job;
#[cfg(test)]
use local_employment::assign_worker;
#[cfg(test)]
use local_employment::fill_local_hiring;
use local_employment::fill_monthly_hiring;
#[cfg(test)]
use local_employment::hire_offer_turn;
#[cfg(test)]
use local_employment::hire_special_turn;
use local_employment::hiring_cap;
#[cfg(test)]
use local_employment::leave_allowance;
#[cfg(test)]
use local_employment::release_excess_employment;
#[cfg(test)]
use local_employment::tag_moved_job;
#[cfg(test)]
use local_employment::unemployed_workers;

pub use market_orders::DailyMarketOrders;
pub use market_orders::PopMarketOrders;
pub use market_orders::StatusOrder;
use market_orders::TasteSnapshot;
use market_orders::build_market_sell_preps_at_prices;
use market_orders::building_market_holding;
#[cfg(any(test, feature = "test-fixtures"))]
use market_orders::daily_market_orders;
use market_orders::daily_market_orders_with_pop_orders;
#[cfg(any(test, feature = "test-fixtures"))]
use market_orders::daily_market_orders_with_taste;
#[cfg(test)]
use market_orders::daily_market_orders_with_views;
use market_orders::finalize_market_orders;
#[cfg(test)]
use market_orders::live_food_target_units;
use market_orders::live_pop_target_units;
use market_orders::pop_market_holding;
use market_orders::pop_target_from_food;

use market_prices::daily_price_target;
pub use market_prices::rehydrate_market_prices;
pub use market_prices::target_price;
#[cfg(test)]
use market_prices::update_daily_prices;
use market_prices::update_daily_prices_at;
use market_prices::update_daily_prices_selected;
pub use market_prices::value_at_price;
use market_prices::{apply_daily_price_step, validate_saved_prices_for_step};
pub use math::largest_remainder;

use meal_energy::consume_pop_energy;
use meal_energy::finish_pop_energy_meal;

pub use method_rules::LookCadence;
pub use method_rules::Method;
pub use method_rules::PhysicalByproduct;
pub use method_rules::ProductionJob;
pub use method_rules::ProductionRatio;
pub use method_rules::Recipe;
pub use method_rules::RecipeIngredient;
pub use method_rules::RecipeInput;
pub use method_rules::SpoilageModifiers;
pub use method_rules::WeightByproduct;
#[cfg(test)]
use method_rules::ordinary_places_per_level;

pub use movement_assets::PlannedLevels;
pub use movement_assets::PlannedMove;
pub use movement_assets::PlannedSource;
pub(crate) use movement_assets::end_worked_days;
use movement_assets::transfer_last_work;
pub(crate) use movement_assets::transfer_movement_assets;
use movement_assets::transfer_wage_claims;

pub use named_population::HeadUndo;
pub use named_population::MoveUndo;
#[cfg(test)]
use named_population::select_provisional_release;

use opening_buildings::assign_opening_owners;
use opening_buildings::camp_building;
pub use opening_buildings::craft_workshop;
use opening_buildings::place_camp;
pub use opening_buildings::wright_workshop;

use opening_employment::fill_starting_employment;
pub use opening_employment::reconcile_named_staff;

use opening_free_ground::{CampsByNeed, FreeGround, camp_owner, own_level};

use opening_level_selection::Placing;
#[cfg(test)]
use opening_level_selection::assign_building_levels;
use opening_level_selection::level_candidates;
use opening_level_selection::{
    BuildingAssignment, Ground, KeptLevels, Opening, Site, counts_hands,
};
use opening_level_selection::{
    Clothing, LaterCamps, divide_clothed, empty_crafts, stands_settled, year_of_wear,
};
use opening_level_selection::{
    PlaceNeed, cheapest_pan, divide_place, has_salt_pans, with_dairy_herds,
};
use opening_level_selection::{Short, keeps_sheep, kept_levels};

use opening_population::EstateHousehold;
use opening_population::culture_populations;
use opening_population::labourer_household_heads;
use opening_population::make_pop;
#[cfg(test)]
use opening_population::merge_into_cohort;

use opening_shearing::place_opening_shearing;
use opening_shearing::report_unstaffed_shearers;
use opening_shearing::settle_shearers;
use opening_shearing::trade_food_for_opening_shearing;

use overflow_routes::alms_order;
use overflow_routes::open_to_surplus;
use overflow_routes::place_surplus;
use overflow_routes::resolve_all_shares;
pub(crate) use overflow_routes::room_past_store;
pub use overflow_routes::route_daily_raw;
pub use overflow_routes::route_daily_recipe;
use overflow_routes::route_past_account;
use overflow_routes::route_pop_surplus;
use overflow_routes::route_pop_surplus_aged;
use overflow_routes::route_pop_surplus_excluding;
use overflow_routes::storehouse_accounts;
use overflow_routes::{Landing, LiveSurplus, Reach, Reckoned, Rooms, Route, Surplus, give_away};
use overflow_routes::{needs_draw_order, storehouses};

use overflow_settlement::receive_goods;
use overflow_settlement::settle_overflow;
use overflow_settlement::settle_overflow_credited;
#[cfg(test)]
use overflow_settlement::settle_overflow_tracked;
use overflow_settlement::settle_own_output;

use owner_turn::TurnPool;
use owner_turn::{FreshRights, OwnerTurn};
use ownership_shares::ForgottenOwner;
use ownership_shares::is_craft_workshop;
pub use ownership_shares::is_farm_like;
use ownership_shares::is_workshop_or_camp;
use ownership_shares::opening_recipe_culture;
use ownership_shares::record_workshop_owners;
use ownership_shares::resolve_emptied_pop;
pub use ownership_shares::resolve_owner_shares;
use ownership_shares::resolve_owner_shares_for;
use ownership_shares::resolve_place_ownership;
pub use ownership_shares::resolved_owner_shares_readonly;
use ownership_shares::storage_keeper_pool;
#[cfg(test)]
use ownership_shares::update_recipe_culture;
pub(crate) use ownership_shares::{
    building_owners, contract_owner_shares, owner_pop_kind, owner_shares_readonly,
};

use payday_credits::PendingOverflow;
use payday_credits::record_food_kcal;
use payday_credits::record_food_payment;
use payday_credits::record_food_receipt;
use payday_credits::record_shared_food_kcal;
use payday_credits::record_shared_food_payment;
use payday_credits::record_shared_food_receipt;
#[cfg(test)]
use payday_credits::settle_claim_class;
#[cfg(test)]
use payday_credits::settle_claim_class_with_locks;
use payday_credits::take_food_credit;

#[cfg(test)]
use population_moves::ensure_pop;
use population_moves::ensure_pop_with_estates;
#[cfg(test)]
use population_moves::receive_pantry_share;
use population_moves::scaled_share;
#[cfg(test)]
use population_moves::transfer_pop;
use population_moves::weighted_average;

pub use production_ledgers::CellEnergyLedger;
pub use production_ledgers::PlaceProductionLedger;
pub use production_ledgers::ProductionLedger;
pub use production_ledgers::{DailyConsumptionLedger, PantryInterval, PantryMeal};

use production_payday::monthly_production;
#[cfg(test)]
use production_payday::payday_groups;
pub use production_payday::run_closing_payday;

use production_validation::check_level_records;
use production_validation::check_production_carries;
use production_validation::check_recipe_state;
#[cfg(test)]
use production_validation::check_unpaid_accounts;
pub use production_validation::validate_switch_years;

pub use recruitment::NearbyPlace;
use recruitment::accrue_leave;
#[cfg(test)]
use recruitment::move_open_positions;
#[cfg(test)]
use recruitment::move_open_positions_with_floors;
#[cfg(test)]
use recruitment::move_open_positions_with_serial;
#[cfg(test)]
use recruitment::move_recruits;
#[cfg(test)]
use recruitment::move_recruits_with_serial;
#[cfg(test)]
use recruitment::recruitable;
#[cfg(test)]
use recruitment::source_can_fill;
use recruitment::source_order;

#[cfg(test)]
use rent_collection::collect_monthly_rent;
use rent_collection::collect_monthly_rent_traced;
#[cfg(test)]
use rent_collection::rent_basket_milli;
#[cfg(test)]
use rent_collection::rent_payment_units;

pub use rules_data::DataError;
pub use rules_data::HerdOpening;
pub use rules_data::Rules;
use rules_data::load_demographic_rules;
use rules_data::load_travel;
use rules_data::missing_data;

use satisfaction::apportion_food;
use satisfaction::credit_benefits;
use satisfaction::curve_value;
use satisfaction::curve_value_signed;
use satisfaction::drift_value;
use satisfaction::satisfaction_adjusted;
#[cfg(test)]
use satisfaction::satisfaction_baseline;
pub use satisfaction::satisfaction_equilibrium;

pub use scenario_rules::CampStart;
pub use scenario_rules::NobleStart;
pub use scenario_rules::OpeningContract;
pub use scenario_rules::ScenarioEconomy;
pub use scenario_rules::StartDefaults;
pub use scenario_rules::StartOverride;
pub use scenario_rules::StartingBuildingForms;
pub use scenario_rules::StorageStart;
use scenario_rules::unique_ids;

#[cfg(test)]
use seasonal_accounts::accrue_unpaid_work;
pub use seasonal_accounts::farmed_suitability;
use seasonal_accounts::method_suitability_pm;
use seasonal_accounts::production_season;
use seasonal_accounts::seasonal_accounts;
use seasonal_accounts::seed_unpaid_work;

pub use staffed_production::JobPool;
pub use staffed_production::attributed_job_days;
use staffed_production::attributed_job_days_exact;
pub use staffed_production::building_job_pools;
use staffed_production::good_staffing;
use staffed_production::idle_places;
pub use staffed_production::level_job_pools;
use staffed_production::manager_factor;
use staffed_production::pool_staffing;
pub use staffed_production::staffed_job_days;
use staffed_production::standing_job_pools;
pub use staffed_production::working_method_levels;
pub(crate) use staffed_production::{
    BorrowedJobPool, borrowed_building_job_pools_into, working_method_levels_cow,
};

use opening_house_places::place_staffing_report;
pub use opening_house_places::{NamedPeople, OpeningPeople, opening_staffing_report};
pub use opening_operations::{complete_stage_a, finalize_opening_cold};
pub use start_requests::StartFuelClimate;
pub use start_requests::StartLocation;
use start_requests::first_payday_for_start;
use start_requests::opening_fleece_for_payday;
pub use start_requests::starting_state;
pub use start_requests::starting_state_at;
pub use start_requests::starting_state_at_seed;
pub use start_requests::starting_state_at_seed_with_fuel_climate;
pub use start_requests::{
    build_structural_state, build_structural_state_with_ways, starting_state_for_opening,
};

use start_formulas::{
    LevelOutput, burns_only_fuel, carried, food_shares, fuel_credit, herd_draw, makes_clothing,
    opening_output_for_records, opening_output_of_herds, starting_method_output,
};

use starting_state_builder::starting_state_with_payday;

pub(crate) use stock_ledger::GoodsMovements;
use stock_ledger::add_daily_good;
use stock_ledger::mul_div_floor;
use stock_ledger::reconcile_intervening_stock;
use stock_ledger::record_stock_change;
use stock_ledger::sum_world_stock;
use stock_ledger::total_herds;
use stock_ledger::total_state_herds;
use stock_ledger::total_state_stored_goods;
use stock_ledger::total_stored_goods;

use stock_receipts::HomeSize;
use stock_receipts::building_room;
use stock_receipts::pop_occupied_stock;
use stock_receipts::pop_store_accepts;
use stock_receipts::pop_store_limits;
use stock_receipts::receive_building;
use stock_receipts::receive_building_with_caps;
use stock_receipts::receive_own_make_with_caps;
use stock_receipts::receive_pop;
use stock_receipts::receive_storehouse;
use stock_receipts::receive_storehouse_with_caps;
use stock_receipts::storehouse_physical_stock_checked;

use storage_capacity::building_good_cap;
use storage_capacity::building_good_cap_with_caps;
use storage_capacity::building_target_cap;
use storage_capacity::empty_storehouse_accounts;
use storage_capacity::kept_capacity_ml;
use storage_capacity::open_stack;
pub use storage_capacity::receipt_capacity_ml;
pub(crate) use storage_capacity::replayed_target_cap;
use storage_capacity::room_by_cap_and_volume;
use storage_capacity::split_with_caps;
use storage_capacity::standing_places;
pub use storage_capacity::store_capacity_ml;
use storage_capacity::storehouse_good_cap;
use storage_capacity::storehouse_good_cap_with_caps;
use storage_capacity::storehouse_group;
use storage_capacity::storehouse_group_levels;
use storage_capacity::storehouse_physical_stock;
use storage_capacity::volume_used;
use storage_capacity::{LiveCaps, ReceiptCaps};

use storage_opening::OpeningTurn;
use storage_opening::opening_storage;
use storage_opening::starting_vacancies;
use storage_opening::storehouse_kinds;

#[cfg(test)]
use storehouse_payments::charge_storehouse_fees;
use storehouse_payments::charge_storehouse_fees_traced;
#[cfg(test)]
use storehouse_payments::pay_storehouse_fee;
#[cfg(test)]
use storehouse_payments::pay_storehouse_fee_with_locks;
pub use storehouse_payments::storage_keeper_claims;
use storehouse_payments::storage_keeper_claims_with_days;

use upkeep::tools_goods;

use wage_payments::WAGE_HISTORY_MONTHS;
#[cfg(test)]
use wage_payments::pay_committed_wages;
use wage_payments::pay_committed_wages_with_locks;
use wage_payments::payday_division;
use wage_payments::pop_wage_per_head;
