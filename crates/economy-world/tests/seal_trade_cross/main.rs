//! Cases of one hour or one pass that join the lower economy with the trade above it: contracts and estates, food, households, the noon
//! market and the swap.
//!
//! They read as they did in `ck-economy` (CK-925): this root has the names that they use there, and each file keeps its own helpers.

#![expect(
    clippy::unwrap_used,
    reason = "the helpers of tests: a failure to build a place is a failing test"
)]
#![expect(
    unused_qualifications,
    reason = "the tests keep the paths that they had in `ck-economy`"
)]

use ck_economy::internal::{
    food_lots,
    opening::owner_shares_readonly,
    trade::{
        TasteSnapshot, building_market_sells, ownership_shares, pop_market_holding, trade_data,
    },
    trade_tests::food_expedition,
};
use ck_economy_market::internal::market_prices::update_daily_prices_at;
use ck_economy_trade::internal::trade;
use ck_economy_world::fixtures as swap_tests;
use ck_economy_world::fixtures::{self, expeditions as expedition_tests};
use ck_economy_world::*;

mod common;
mod contracts;
mod food;
mod household_and_liquidation;
mod market;
mod swap;
