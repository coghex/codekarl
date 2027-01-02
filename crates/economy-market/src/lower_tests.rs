//! Tests of goods, homes and stores through the orders and prices of the market.

use super::*;
use crate::fixtures::{
    direct_diet_fixture, flatten_pasture, good_at, inland_pop, reserve_test_building,
    reserve_test_place, reserve_test_pop, shipped_production_fixture, shipped_rules, tiny_rules,
};
use ck_economy::internal::market_tests::{
    WAGE_HISTORY_MONTHS, building_supply_protection, food_target_units, live_food_target_units,
    record_trial_contacts, rent_basket_milli, run_daily_consumption_with_ledger,
    storehouse_physical_stock, tier_target_units, trial_target_goods,
};
use std::{ops::Not, path::Path};

mod batch19_parity;
mod clothing_orders;
mod comfort_orders;
mod culture_arrivals;
mod culture_profiles;
mod food_lots_kept;
mod food_receipts;
mod food_to_the_harvest;
mod fuel_balances;
mod fuel_comfort;
mod fuel_opening;
mod hearth;
mod home_goods;
mod inland_diet;
mod market_prices;
mod rules_class_index;
mod soap;
mod status_herds;
mod stock_reservations;
mod stone_iron;
mod stored_feed_owners;
mod tallow;
