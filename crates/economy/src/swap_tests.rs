//! CK-391 (trade slice 3a): the daily swap between two pops of one place.
//!
//! Each case is one place with fixture rules and prices set by the fixture. A pop's spare and want are set against its real target, so
//! the literals of the spec's worked cases are the pairs and stores asserted. None sleeps and none reads a counter added for it.

use std::{collections::BTreeMap, path::Path};

pub(crate) use super::fixtures::{
    CLERGY, PEASANT, THIRD, good, herd_rules, place, rules, set_price, settle_the_rest, shipped,
    spare, target, want,
};
use super::market::PlacePool;
use super::swap::{Position, pop_position};
use super::*;

mod allowance;
mod condition_prices;
mod daily_timing;
pub(crate) mod grain_for_food;
mod herds;
mod hunger_and_fuel;
mod neighbours;
mod positions;
mod storage;
mod support;

pub(crate) use super::fixtures::{
    account, add_building, building_state, capacity, cattle_farm, head, hire_kinds, leave_nobody,
    own, small, stock, storehouse,
};
use daily_timing::{fort, on};
pub(crate) use support::exchange;
use support::{
    at_its_limit, example_a, fill_grain_room_to, goods_everywhere, hunger_rules, position, total,
};
