//! The replay of the year before the start, on a place that the whole start has built.

use super::*;
use crate::fixtures::{replay::*, *};
use crate::opening_replay::*;
use ck_sim::exact_ratio::ExactRatio as Ratio;

mod cap_tests;
mod room_proof;
mod sea_catch;
mod stage_a;
mod whole_window;
mod year_twice;

/// The common ground that the herds of a place alone on its map use in the year before.
fn common(
    rules: &Rules,
    place: &PlaceState,
    land: &LandCounts,
    start: Date,
) -> ck_economy_herds_upkeep::common_grazing::Year {
    let lands = BTreeMap::from([(place.id.clone(), land.clone())]);
    let places = std::slice::from_ref(place);
    ck_economy_herds_upkeep::common_grazing::year_before(rules, places, &lands, start)
        .unwrap()
        .remove(0)
}
