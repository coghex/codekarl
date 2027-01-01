//! CK-432 (trade part C): expeditions.
//!
//! The cases are the spec's coverage for C (section 12): a plan carried out with the slowest member setting the pace, the clipped
//! journey and hourly unloading; a cart and a boat with a transfer and a ford; people on foot driving pigs; a return that would not
//! assign refused at the swap; the crew and the drovers; arrival before and at noon, each also after a save; and an expired job's
//! animal going to a herd on unloading. Each runs on the swap tests' fixture place and its rules. Nothing sleeps and nothing reads a
//! counter added for it.

use super::expedition::{Assigned, Delays, assign_leg, pace_of, ratio, species_of};
use std::collections::BTreeMap;

use ck_sim::{Canonical, GameTime, Reader};

use super::swap_tests::{
    CLERGY, PEASANT, THIRD, add_building, capacity, cattle_farm, good, head, herd_rules,
    leave_nobody, own, place, set_price, settle_the_rest, spare, stock, storehouse, target, want,
};
use super::*;

mod dispatch_wages_and_livestock;
mod pace_and_loads;
mod provisions_and_delays;
mod teams;
mod transfers_and_cargo;
mod trip_lifecycle_and_map;
mod validation_and_reload;
mod wear_timing_and_averages;

pub(crate) use super::fixtures::expeditions::{
    add_vehicle, at, cattle_trip, date_of, fixed_leg, hours, kind, run_trip, the_plan, tick,
    trip_expedition, two_places,
};
use super::fixtures::expeditions::{first_noon_plan, four_hour_road, goods, road, vehicles};
