//! Tests that run whole days through the public interface and the shared fixtures: each topic keeps the name that it has in the tests of
//! `ck-economy`, where the cases that read private parts stay (CK-913).

#![expect(
    clippy::unwrap_used,
    reason = "the helpers of tests: a failure to build a place is a failing test"
)]

use std::{collections::BTreeMap, path::Path};

use ck_economy_world::fixtures::{self, *};
use ck_economy_world::*;
use ck_sim::{Canonical, Date};

mod camp_production;
mod daily_ledger;
mod daily_timing;
mod dairy_spoilage;
mod economy_save;
mod fuel_balances;
mod herd_opening;
mod herd_products;
mod herd_seeding;
mod herd_work;
mod level_look;
mod level_paydays;
mod noble_daily;
mod noble_stewards;
mod opening_history;
mod opening_wages;
mod owner_shares;
mod population_state;
mod production_staffing;
mod recipe_credit;
mod salting;
mod seasonal_levels;
mod shipped_levels_witness;
mod smithy_start;
mod step_errors;
mod storage_draws;
mod storage_fuel_draws;
mod storage_hiring;
mod storage_keeper_pay;
mod storehouse_fees;
mod storehouse_keeper_fees;
mod supply_group;
mod wages;
mod water_and_extraction;
