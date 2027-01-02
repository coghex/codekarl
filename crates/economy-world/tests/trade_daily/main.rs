//! The trade cases that run whole days (CK-917): the noon, the payday and the supper of `ck-economy-world` with jobs, crews and trips under
//! way. The cases of a single hour or pass are in `ck-economy-trade`.

#![expect(
    clippy::unwrap_used,
    reason = "the helpers of tests: a failure to build a place is a failing test"
)]

use ck_economy_consumption::fixtures::expeditions::one_hand_at_home;
use std::{collections::BTreeMap, path::Path};

use ck_economy_world::fixtures::{self, expeditions::*, *};
use ck_economy_world::*;
use ck_sim::{Canonical, Date, GameTime, Reader};

use ck_economy::internal::total_stored_goods;
use ck_economy::internal::trade::pop_market_holding;
use ck_economy::internal::trade_tests::ordinary_places_per_level;
use ck_economy_market::internal::market_prices::update_daily_prices_at;
use orders::saved_trade_state;
use table::{Table, fixed, step};
use trade_data::expedition::ratio;

/// The parts of the lower crates that the shared files below name as `ck-economy-trade` does.
mod trade {
    pub(crate) use ck_economy::internal::trade::trade_data::pop_wage;
    pub(crate) use ck_economy_trade::internal::trade::*;
}
mod choose {
    pub(crate) mod trade_looks {
        pub(crate) use ck_economy_trade::internal::choose::run_looks_worked;
    }
}
mod expedition {
    pub(crate) use ck_economy::internal::trade_tests::food_expedition::feed;
}
mod swap {
    pub(crate) use ck_economy_market::internal::swap::run_noon_exchange;
}
mod trade_data {
    pub(crate) use ck_economy::internal::trade::trade_data::convert;
    pub(crate) mod expedition {
        pub(crate) use ck_economy::internal::trade::trade_data::expedition::*;
        pub(crate) use ck_economy::internal::trade_tests::trade_data::expedition::ratio;
    }
}

#[path = "../../../economy-trade/src/trade_tests/orders.rs"]
mod orders;
#[path = "../../../economy-trade/src/choose_tests/table.rs"]
mod table;

mod animal_method_jobs;
mod clocks;
mod crew_attendance;
mod disease_onsets;
mod eight_markets;
mod everyone_away;
mod expedition_leave;
mod fed_teams;
mod hourly_world;
mod noon_hiring;
mod owners_back;
mod population_accounting;
mod provisions_and_delays;
mod save_validation;
mod teams;
mod vehicle_builds;
mod wear_timing_and_averages;

// These timing witnesses end their first exchange once four fish have been bought.
fn first_noon_plan(rules: &Rules, out: u64, back: u64) -> Plan {
    let mut plan = the_plan(rules, out, back);
    plan.wanted[good(rules, "white_fish")] = 4;
    plan
}

/// Two traders' jobs and a build that frees the one hand at home at noon of `day` of March: the place of the case.
fn competing_hands(day: u8) -> (Rules, EconomyState) {
    let (rules, mut state) = one_hand_at_home();
    let start = hours(at(day, 8));
    for pop in [PEASANT, CLERGY, THIRD] {
        state
            .order_build(&rules, 0, pop, "hand_cart", start)
            .unwrap();
    }
    (rules, state)
}
