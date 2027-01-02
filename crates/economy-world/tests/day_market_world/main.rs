//! Whole-day market, planning, contract, security and food-ledger tests moved from `ck-economy` (DT-5, CK-924).

#![expect(
    clippy::unwrap_used,
    reason = "the helpers of tests: a failure to build a place is a failing test"
)]

use ck_economy_world::fixtures::*;
use ck_economy_world::*;
use ck_sim::{Canonical, Date, GameTime};

mod swap {
    pub(crate) use ck_economy_market::internal::swap::run_noon_exchange;
}
mod trade {
    pub(crate) use ck_economy_trade::internal::trade::{
        count_days_away, start_ready, take_waiting,
    };
}
mod expedition {
    pub(crate) use ck_economy::internal::trade_tests::food_expedition::feed;
}

mod batch19_parity;
mod ck762_floor;
mod clientship_hospitality;
mod contracts_due_stage;
mod culture_arrivals;
mod digging;
mod food_energy_ledger_holds_and_noon;
mod fuel_offers;
mod funding;
mod keeper_debt;
mod market_neighbours_and_save_reload;
mod noon_parity;
mod own_supply;
mod repair_stock;
mod security_lifecycle;
mod security_modifiers;
mod security_support;
mod smithing_at_noon;
mod soap;
mod status_sampling;
mod swap_daily_timing;
mod tallow;
