//! Whole days of the cases that were the tests of the library root: ledger, paydays, prices, people and fees.
//! They read as they did in `ck-economy` (CK-923): this root has the names that they use there.

#![expect(
    clippy::unwrap_used,
    reason = "the helpers of tests: a failure to build a place is a failing test"
)]
#![expect(
    unused_qualifications,
    reason = "the tests keep the paths that they had in `ck-economy`"
)]

use std::collections::BTreeMap;

use ck_economy::internal::opening::fill_monthly_hiring;
use ck_economy::internal::{
    WAGE_HISTORY_MONTHS, missing_data, roll_counter_month, total_stored_goods,
};
use ck_economy_market::internal::market_prices::update_daily_prices_at;
use ck_economy_market::internal::testing::{
    apply_daily_price_step, daily_market_orders_with_pop_orders,
};
use ck_economy_production::internal::testing::*;
use ck_economy_production::internal::{daily_production, wage_offers};
use ck_economy_switching::internal as switching;
use ck_economy_trade::internal::trade;
use ck_economy_world::fixtures as swap_tests;
use ck_economy_world::fixtures::{self, *};
use ck_economy_world::fixtures::{expeditions as expedition_tests, fee_state::*, last_hand::*};
use ck_economy_world::*;
use ck_sim::{Canonical, Date, Reader};

mod daily_ledger;
mod economy_save;
mod job_attendance;
mod last_person_assets;
mod level_paydays;
mod liquidation;
mod market_prices;
mod population_state;
mod production_staffing;
mod recipe_credit;
mod satisfaction;
mod step_errors;
mod storehouse_fees;
mod wages;
