//! The markets of places: what homes and workshops want to buy and sell, the prices of the day, and the exchange at noon.

#![deny(unsafe_code)]

use std::collections::BTreeMap;
#[cfg(test)]
use std::fs;

#[cfg(test)]
use ck_sim::Canonical;
use ck_sim::{Date, days_in_month};
use rayon::prelude::*;

use ck_economy::{
    BuildingState, DailyMarketOrders, DataError, EconomyState, FarmlandQuality, Good, LandCounts,
    LookCadence, NearbyPlace, Phase, PlaceState, PopMarketOrders, PopState, RecipeInput, Rules,
    StatusOrder, animal_lots, contracts, daily_ledger, food_expedition, largest_remainder,
    receipt_capacity_ml, store_capacity_ml, value_at_price,
};
use ck_economy_consumption::{
    clothing, culture_goods, diet_classes, live_comfort_targets_cultured,
};
use ck_economy_herds_upkeep::{building_condition, herd_condition};
use ck_economy_production::daily_production;
// The modules keep the names that they have in `ck-economy`.
use ck_economy::internal::market::{
    HomeSize, TasteSnapshot, add_counter_units, digging, drift_value, is_craft_workshop,
    live_species, market_data, missing_data, mul_div_floor, owner_shares_readonly,
    ownership_shares, pop_market_holding, pop_occupied_stock, pop_store_limits, receive_pop,
    staffed_production, total_stored_goods, trade_data, volume_used, workshop_earnings,
    workshop_store,
};
#[cfg(test)]
use ck_economy::*;
use ck_economy_consumption::internal::market::{
    building_market_sells_with_status, comfort_groups, food_lots, food_targets, home_goods,
    pop_target_from_food,
};
use ck_economy_herds_upkeep::internal::market::{
    herd_levels, herd_wants_with_status, resident_signals, stored_feed,
};
#[cfg(test)]
use ck_economy_herds_upkeep::upkeep;
use ck_economy_production::internal::market::{
    building_good_cap, church_light, receive_building, recipe_batch, stock_receipts,
    storage_capacity, storehouse_good_cap,
};

#[cfg(test)]
use ck_economy::internal::market_tests::{
    earnings_figures, empty_storehouse_accounts, free_in_lots, hold_room, pop_store_accepts,
    reserve_building_good, storehouse_group,
};
#[cfg(test)]
use ck_economy_consumption::internal::market::live_pop_target_units;
#[cfg(any(test, feature = "test-fixtures"))]
use ck_economy_consumption::internal::market::{building_market_sells, live_food_targets};
#[cfg(test)]
use ck_economy_consumption::internal::market_tests::{food_total, known_room, pop_diets};
#[cfg(test)]
use ck_economy_herds_upkeep::internal::market_tests::herd_capacity;
#[cfg(test)]
use ck_economy_production::internal::testing::building_plan;

mod budget;
#[cfg(any(test, feature = "test-fixtures"))]
#[doc(hidden)]
pub mod fixtures;
mod good_market;
pub mod internal;
mod look_days;
mod market;
#[path = "lib/market_orders.rs"]
mod market_orders;
#[path = "lib/market_prices.rs"]
mod market_prices;
mod swap;

/// The shared fixtures by the names that they have in the tests of `ck-economy`.
#[cfg(test)]
mod tests {
    pub(crate) use ck_economy_test_support::*;
}

#[cfg(test)]
mod lower_tests;
#[cfg(test)]
mod market_tests;
#[cfg(test)]
mod swap_tests;

use market_orders::{
    build_market_sell_preps_at_prices, daily_market_orders_with_pop_orders, finalize_market_orders,
};
#[cfg(test)]
use market_orders::{
    daily_market_orders, daily_market_orders_with_taste, daily_market_orders_with_views,
};
pub use market_prices::target_price;
#[cfg(test)]
use market_prices::update_daily_prices;
use market_prices::{apply_daily_price_step, daily_price_target, validate_saved_prices_for_step};

/// What this crate takes of `food_energy`: its internal parts, and for tests what it shows to everyone.
mod food_energy {
    #[cfg(test)]
    pub(crate) use ck_economy::food_energy::*;
    pub(crate) use ck_economy_consumption::internal::market::food_energy::*;
}

/// What this crate takes of `food_plan`: its internal parts, and for tests what it shows to everyone.
mod food_plan {
    #[cfg(test)]
    pub(crate) use ck_economy::food_plan::*;
    pub(crate) use ck_economy_consumption::internal::market::food_plan::*;
    #[cfg(test)]
    pub(crate) use ck_economy_consumption::internal::trade::food_plan::{kept_at, kept_with};
}

/// What this crate takes of `fuel`: its internal parts, and for tests what it shows to everyone.
mod fuel {
    #[cfg(test)]
    pub(crate) use ck_economy::fuel::*;
    pub(crate) use ck_economy_consumption::internal::market::fuel::*;
    #[cfg(test)]
    pub(crate) use ck_economy_production::internal::market_tests::fuel::*;
}

/// What this crate takes of `spoilage`: its internal parts, and for tests what it shows to everyone.
mod spoilage {
    pub(crate) use ck_economy::internal::market::spoilage::*;
    #[cfg(test)]
    pub(crate) use ck_economy::spoilage::*;
}

/// What this crate takes of `status`: its internal parts, and for tests what it shows to everyone.
mod status {
    pub(crate) use ck_economy_herds_upkeep::internal::market::status::*;
    #[cfg(test)]
    pub(crate) use ck_economy_herds_upkeep::status::*;
}

/// What this crate takes of `supply`: its internal parts, and for tests what it shows to everyone.
mod supply {
    pub(crate) use ck_economy_production::internal::market::supply::*;
    #[cfg(test)]
    pub(crate) use ck_economy_production::supply::*;
}
