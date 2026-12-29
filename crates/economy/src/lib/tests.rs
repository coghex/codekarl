//! Test modules for the economy crate root.

use super::*;

#[path = "tests/alms_and_overflow.rs"]
mod alms_and_overflow;
#[path = "tests/bone.rs"]
mod bone;
#[path = "tests/bone_boiling.rs"]
pub(crate) mod bone_boiling;
#[path = "tests/brewing.rs"]
mod brewing;
#[path = "tests/building_levels.rs"]
mod building_levels;
#[path = "tests/character_departure.rs"]
mod character_departure;
#[path = "tests/character_moves.rs"]
mod character_moves;
#[path = "tests/church_light.rs"]
mod church_light;
#[path = "tests/cloth_and_leather.rs"]
mod cloth_and_leather;
#[path = "tests/clothing.rs"]
mod clothing_tests;
#[path = "tests/comfort_orders.rs"]
mod comfort_orders;
#[path = "tests/construction.rs"]
mod construction;
#[path = "tests/culture_goods.rs"]
mod culture_goods_tests;
#[path = "tests/daily_food.rs"]
mod daily_food;
#[path = "tests/daily_ledger.rs"]
mod daily_ledger_tests;
#[path = "tests/dairy_spoilage.rs"]
mod dairy_spoilage;
#[path = "tests/economy_save.rs"]
mod economy_save;
#[path = "tests/emergency_butchering.rs"]
mod emergency_butchering;
#[path = "tests/field_ground.rs"]
pub(crate) mod field_ground;
#[path = "tests/food_receipts.rs"]
mod food_receipts;
#[path = "tests/food_to_the_harvest.rs"]
mod food_to_the_harvest;
#[path = "tests/fuel_balances.rs"]
mod fuel_balances;
#[path = "tests/fuel_comfort.rs"]
mod fuel_comfort;
#[path = "tests/fuel_opening.rs"]
mod fuel_opening;
#[path = "tests/fuel_stacks.rs"]
mod fuel_stacks;
#[path = "tests/fuel_storage.rs"]
mod fuel_storage;
#[path = "tests/herd_opening.rs"]
mod herd_opening;
#[path = "tests/herd_pause_witness.rs"]
mod herd_pause_witness;
#[path = "tests/herd_products.rs"]
mod herd_products;
#[path = "tests/herd_seeding.rs"]
mod herd_seeding;
#[path = "tests/herd_work.rs"]
mod herd_work;
#[path = "tests/housing.rs"]
mod housing;
#[path = "tests/inland_diet.rs"]
mod inland_diet;
#[path = "tests/job_attendance.rs"]
mod job_attendance;
#[path = "tests/last_person_assets.rs"]
mod last_person_assets;
#[path = "tests/level_look.rs"]
mod level_look;
#[path = "tests/level_paydays.rs"]
mod level_paydays;
#[path = "tests/liquidation.rs"]
mod liquidation;
#[path = "tests/market_prices.rs"]
mod market_prices;
#[path = "tests/opening_jobs.rs"]
mod opening_jobs;
#[path = "tests/opening_land.rs"]
mod opening_land;
#[path = "tests/opening_outputs.rs"]
mod opening_outputs;
#[path = "tests/opening_wages.rs"]
mod opening_wages;
#[path = "tests/owner_order.rs"]
pub(crate) mod owner_order;
#[path = "tests/owner_shares.rs"]
mod owner_shares;
#[path = "tests/payday_month.rs"]
mod payday_month;
#[path = "tests/population_state.rs"]
mod population_state;
#[path = "tests/production_fixtures.rs"]
mod production_fixtures;
#[path = "tests/production_receipts.rs"]
mod production_receipts;
#[path = "tests/production_staffing.rs"]
mod production_staffing;
#[path = "tests/recipe_capacity.rs"]
mod recipe_capacity;
#[path = "tests/recipe_credit.rs"]
mod recipe_credit;
#[path = "tests/recipes.rs"]
mod recipes;
#[path = "tests/recruitment.rs"]
mod recruitment;
#[path = "tests/satisfaction.rs"]
mod satisfaction;
#[path = "tests/seasonal_levels.rs"]
mod seasonal_levels;
#[path = "tests/shearing_opening.rs"]
mod shearing_opening;
#[path = "tests/shipped_data.rs"]
mod shipped_data;
#[path = "tests/shipped_levels_witness.rs"]
mod shipped_levels_witness;
#[path = "tests/soap.rs"]
mod soap;
#[path = "tests/step_errors.rs"]
mod step_errors;
#[path = "tests/stock_capacity.rs"]
mod stock_capacity;
#[path = "tests/storage_keeper_pay.rs"]
mod storage_keeper_pay;
#[path = "tests/storage_opening.rs"]
mod storage_opening;
#[path = "tests/storage_receipts.rs"]
mod storage_receipts;
#[path = "tests/storehouse_fees.rs"]
mod storehouse_fees;
#[path = "tests/support.rs"]
mod support;
#[path = "tests/tallow.rs"]
mod tallow;
#[path = "tests/validation.rs"]
mod validation;
#[path = "tests/wages.rs"]
mod wages_tests;
#[path = "tests/water_and_extraction.rs"]
mod water_and_extraction;
#[path = "tests/worker_moves.rs"]
mod worker_moves;
use production_fixtures::{FLAT, sync_all_levels};
pub(crate) use production_fixtures::{
    farm_with, flatten_pasture, homes_keep_none, level, level_rules, set_monastery_staffing,
    shipped_production_fixture, stock_fixture_upkeep, sync_levels, two_method_staffing_fixture,
    with_farm_wood,
};
use recruitment::monastery_movement_fixture;
use step_errors::accounting_state;
use support::{
    add_empty_comfort_profile, add_fixture_maintenance_goods, daily_accounting_fixture,
    direct_diet_fixture, employed_place, fixture_culture, inland_pop, install_fixture_herds, jobs,
    provisional_accounting_state, reserve_test_building, reserve_test_place, reserve_test_pop,
    stock_daily_fixture_upkeep, tiny_start_data,
};
pub(crate) use support::{
    good_at, prepare_test_people, seed_test_worked_days, shipped_rules, tiny_rules,
};
