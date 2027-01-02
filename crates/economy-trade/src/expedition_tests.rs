//! CK-432 (trade part C): expeditions.
//!
//! The cases are the spec's coverage for C (section 12): a plan carried out with the slowest member setting the pace, the clipped
//! journey and hourly unloading; a cart and a boat with a transfer and a ford; people on foot driving pigs; a return that would not
//! assign refused at the swap; the crew and the drovers; arrival before and at noon, each also after a save; and an expired job's
//! animal going to a herd on unloading. Each runs on the swap tests' fixture place and its rules. Nothing sleeps and nothing reads a
//! counter added for it.

use super::expedition::{Delays, assign_leg, pace_of, ratio, species_of};
use super::trade_data::expedition::{Assigned, Speed, Term};
use std::collections::BTreeMap;

use ck_sim::{Canonical, GameTime, Reader};

use super::fixtures::{
    CLERGY, PEASANT, THIRD, add_building, capacity, cattle_farm, good, head, herd_rules,
    leave_nobody, own, place, set_price, stock, storehouse,
};
use super::*;

mod clock;
mod dispatch_wages_and_livestock;
mod pace_and_loads;
mod provisions_and_delays;
pub(crate) use clock::tick;
mod support;
mod teams;
mod transfers_and_cargo;
mod trip_lifecycle_and_map;
mod validation_and_reload;
mod wear_timing_and_averages;

pub(crate) use ck_economy_consumption::fixtures::expeditions::two_places;
pub(crate) use fixtures::expeditions::{
    add_vehicle, at, date_of, fixed_leg, hours, kind, the_plan, trip_expedition,
};
use fixtures::expeditions::{goods, vehicles};
pub(crate) use support::{cattle_trip, run_trip};
use support::{first_noon_plan, four_hour_road, road};
