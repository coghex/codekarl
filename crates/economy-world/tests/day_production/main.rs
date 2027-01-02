//! Whole-day production and planning tests moved from `ck-economy` (DT-4, CK-924).

#![expect(
    clippy::unwrap_used,
    reason = "the helpers of tests: a failure to build a place is a failing test"
)]

use ck_economy_world::fixtures::*;
use ck_economy_world::*;
use ck_sim::{Canonical, Date, GameTime};

mod boat_wear;
mod evening_keeping;
mod evening_keeping_salted_orders;
mod harvest;
mod opening;
mod supply_cache;
mod supply_group;
mod to_order;
mod tool_inputs;
mod water_and_extraction;
mod wood_fuels;
mod workers_part;
mod workshop_earnings;
mod workshops;
