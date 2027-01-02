//! Whole days of the cases that were the tests of the stages of the day: raw work, recipes, herds, repairs and rounding.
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

use ck_economy::internal::{
    daily_stage::{RawBuildingDay, RawPlaceDay},
    food_lots,
    testing::*,
};
use ck_economy_market::internal::testing::*;
use ck_economy_trade::internal::trade;
use ck_economy_world::fixtures;
use ck_economy_world::fixtures as swap_tests;
use ck_economy_world::fixtures as tests;
use ck_economy_world::fixtures::live_day::*;
use ck_economy_world::*;

mod live_day_processing;
mod local_tools;
mod month_rounding;
mod morning_dairy;
mod morning_herds;
mod prepaid_and_closing;
mod prepaid_rounding;
mod production_value;
mod structural_and_repair;
mod whole_carcasses;
