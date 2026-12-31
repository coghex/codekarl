//! The journeys of expeditions on the travel network (CK-432, trade spec 11b.3 rules 6 and 10 and section 7 rule 4).
//!
//! An expedition's way is the quickest itinerary CK-402 finds between two places, **clipped** at both ends: it starts from the first
//! point of the itinerary 2 km (in a straight line) from the sending place's centre and ends at the first later point within 2 km of
//! the destination's centre. Each leg of it is given to the economy as a [`ck_economy::Leg`]: the work and speed of each stretch, the
//! fixed delays that no pace changes, and a frozen path of the points it runs through, so the economy can time it at any pace (rule 6
//! scales each profile speed by the pace), carry the fractions of an hour from leg to leg and place the expedition on its way after a
//! save whatever the network becomes.
//!
//! **Where the clip keeps what.** A water leg keeps the work of each of its steps in proportion to the part of that step the clip
//! keeps, at that step's own speed; a landing's fixed delay lies at the shore, at the end of a boarding approach and the start of a
//! landing one, and is kept when the shore lies on the kept journey. A land or tidal stretch's work, and the wades, fords and tide wait
//! of a stretch, are kept in proportion to the length of the stretch that is kept: the network does not say where along a stretch a
//! ford or a wade lies, so this is the one approximation, applied to nothing else. A delay-only transfer (no ground approach, as at a
//! strait) takes the mode of the leg beside it, so a journey that is all on water needs no land carriers.

use std::collections::BTreeMap;

use ck_economy::Leg;
use ck_sim::exact_ratio::ExactRatio;
use ck_sim::travel::{TravelProfile, TravelRules, WayState};

use super::stretch_tables::StretchTables;
use super::travel::TravelPlanner;

mod builder;
mod clipper;
#[cfg(test)]
mod tests;
mod whole_clip;

use self::builder::adopt_neighbouring_modes;
use self::clipper::Along;
pub(crate) use self::clipper::Cut;
#[cfg(test)]
use self::clipper::{Bends, Clipper, SAMPLE_MM, Samples, chord_entry, crossing_span};
#[cfg(test)]
use super::stretch_tables;
#[cfg(test)]
use super::travel::{Routes, TripKind, TripLeg, WaterStep};
#[cfg(test)]
use ck_economy::{Delays, Mode, Speed, Term};
#[cfg(test)]
use num_bigint::BigInt;

/// The fixed-point units in a cell side (the drawing positions of CK-402).
const CELL_UNITS: i64 = 32768;

fn whole(value: i64) -> ExactRatio {
    ExactRatio::from(value)
}

fn ratio(numer: i64, denom: i64) -> ExactRatio {
    ExactRatio::from_signed(i128::from(numer), i128::from(denom))
}

/// A point of the map in fixed-point cell units.
type Point = (ExactRatio, ExactRatio);

fn centre(scenario: &ck_map::Scenario, cell: [i32; 2]) -> Point {
    let origin = scenario.map.data.crop.origin;
    (
        whole((i64::from(origin.x) + i64::from(cell[0])) * CELL_UNITS + CELL_UNITS / 2),
        whole((i64::from(origin.y) + i64::from(cell[1])) * CELL_UNITS + CELL_UNITS / 2),
    )
}

fn distance_squared(a: &Point, b: &Point) -> ExactRatio {
    let dx = &a.0 - &b.0;
    let dy = &a.1 - &b.1;
    &dx * &dx + &dy * &dy
}

/// The part of `[a0, a1]` that lies in `[b0, b1]`, as a length.
fn overlap(a0: &ExactRatio, a1: &ExactRatio, b0: &ExactRatio, b1: &ExactRatio) -> ExactRatio {
    let low = a0.max(b0);
    let high = a1.min(b1);
    if high > low { high - low } else { whole(0) }
}

/// The visiting circles a way is clipped by: the centre of each of its two places and its radius, in fixed-point map units.
pub(crate) struct Circles {
    pub(crate) home: Point,
    pub(crate) away: Point,
    pub(crate) leave: ExactRatio,
    pub(crate) arrive: ExactRatio,
}

/// One way of a journey: its legs for the economy.
#[derive(Debug, PartialEq)]
pub(crate) struct Journey {
    /// The legs, in the order they are travelled.
    pub(crate) legs: Vec<Leg>,
    /// The point the way ends at (the first point within the visiting radius of its destination), in fixed-point cell units, rounded to
    /// whole map units like the legs' paths: where an expedition on it waits, and the plan's `arrival` for a way with no leg.
    pub(crate) arrival: [i64; 2],
}

/// What clipping a way says when it never leaves the visiting radius of its first place (the opening reads it as a way of no time).
pub(crate) const WITHIN_RADIUS: &str = "the way never leaves the radius of its first place";

impl Journey {
    /// The point of the map an expedition has reached when `done` of leg `index` of the journey is done, in fixed-point cell units
    /// (32,768 to a cell side), read from the leg's frozen path by its movement, or `None` for a leg that does not exist or has no
    /// path. It does not depend on the pace.
    #[must_use]
    pub(crate) fn position(&self, index: usize, done: &ExactRatio) -> Option<Point> {
        self.legs.get(index)?.position(done)
    }
}

/// The planner a builder reads: its own, or one a caller keeps for many builders (the trade look's caches, CK-433).
#[expect(
    clippy::large_enum_variant,
    reason = "A builder holds one planner for the length of a call; boxing it would only add an allocation."
)]
enum PlannerRef<'a> {
    Owned(TravelPlanner),
    Shared(&'a TravelPlanner),
}

impl std::ops::Deref for PlannerRef<'_> {
    type Target = TravelPlanner;

    fn deref(&self) -> &TravelPlanner {
        match self {
            Self::Owned(planner) => planner,
            Self::Shared(planner) => planner,
        }
    }
}

/// Builds journeys for one party over a scenario's network.
pub(crate) struct JourneyBuilder<'a> {
    scenario: &'a ck_map::Scenario,
    rules: &'a TravelRules,
    base: &'a TravelProfile,
    planner: PlannerRef<'a>,
    states: &'a BTreeMap<u64, WayState>,
    radius_m: u64,
    /// The exact tables of the land stretches a clip places points along, when the caller keeps them (CK-455).
    tables: Option<&'a StretchTables>,
}

/// The profile of an expedition at a pace (11b.3 rule 6): each path, road, river, lough and sea speed multiplied by the pace over 1000,
/// rounded down, at least 1, and the slowing unchanged.
#[must_use]
pub(crate) fn scaled_profile(profile: &TravelProfile, pace_pm: u32) -> TravelProfile {
    let scale = |speed: u64| (speed.saturating_mul(u64::from(pace_pm)) / 1000).max(1);
    TravelProfile {
        path: profile.path.map(|speeds| speeds.map(scale)),
        road: profile.road.map(|speeds| speeds.map(scale)),
        water_class: profile.water_class.clone(),
        river: profile.river.map(scale),
        lough: profile.lough.map(scale),
        sea: profile.sea.map(scale),
        slowing: profile.slowing,
    }
}

/// The profile of a party that moves at one pace on land and another on water (11b.3 rule 6 for each mode): the path and road speeds
/// scaled by the land pace, the river, lough and sea speeds by the water pace, each rounded down and at least 1. A pace of 0 is a mode the
/// party cannot go by with its load: its speeds are left out, so no search takes a way that needs them.
#[must_use]
pub(crate) fn scaled_by_mode(profile: &TravelProfile, paces: ck_economy::Paces) -> TravelProfile {
    let scale = |pace: u32| move |speed: u64| (speed.saturating_mul(u64::from(pace)) / 1000).max(1);
    let (land, water) = (scale(paces.land), scale(paces.water));
    TravelProfile {
        path: profile
            .path
            .filter(|_| paces.land != 0)
            .map(|speeds| speeds.map(land)),
        road: profile
            .road
            .filter(|_| paces.land != 0)
            .map(|speeds| speeds.map(land)),
        // The water capability goes as a unit: a class without its speeds is not a profile.
        water_class: profile.water_class.clone().filter(|_| paces.water != 0),
        river: profile.river.filter(|_| paces.water != 0).map(water),
        lough: profile.lough.filter(|_| paces.water != 0).map(water),
        sea: profile.sea.filter(|_| paces.water != 0).map(water),
        slowing: profile.slowing,
    }
}

/// The clipped way out and back between two places at a pace, as the `travel-times --expedition` report prints it: the legs, the
/// hours and where the clipped way starts and ends, in map cells.
///
/// # Errors
/// A message when a way cannot be found or placed.
pub(crate) fn report(
    scenario: &ck_map::Scenario,
    rules: &TravelRules,
    profile: &TravelProfile,
    states: &BTreeMap<u64, WayState>,
    ways: [(u64, u64); 2],
    pace_pm: u32,
) -> Result<String, String> {
    use std::fmt::Write;
    let effective = scaled_profile(profile, pace_pm);
    let builder = JourneyBuilder::new(scenario, rules, profile, &effective, states, 2000)?;
    let n = scenario.network.as_ref().ok_or("scenario has no network")?;
    let name = |id: u64| {
        n.nodes
            .iter()
            .find(|node| node.id == id)
            .and_then(|node| node.place.clone())
            .unwrap_or_else(|| id.to_string())
    };
    let cells = ExactRatio::from(CELL_UNITS);
    let mut output = String::new();
    for (label, (from, to)) in ["out", "back"].into_iter().zip(ways) {
        let journey = builder.way(from, to)?;
        let total = journey
            .legs
            .iter()
            .fold(whole(0), |sum, leg| sum + leg.hours(pace_pm));
        writeln!(
            output,
            "{label} {} -> {} at pace {pace_pm}: {} legs, {} h",
            name(from),
            name(to),
            journey.legs.len(),
            ck_sim::travel::shown_hours(&total)
        )
        .expect("string write");
        let point = |index: usize, done: i64| {
            journey.position(index, &whole(done)).map_or_else(
                || "unknown".to_owned(),
                |(x, y)| {
                    format!(
                        "({}, {})",
                        super::travel::thousandths(&(x / &cells)),
                        super::travel::thousandths(&(y / &cells))
                    )
                },
            )
        };
        if !journey.legs.is_empty() {
            writeln!(
                output,
                "  from {} to {}",
                point(0, 0),
                point(journey.legs.len() - 1, 1)
            )
            .expect("string write");
        }
        writeln!(
            output,
            "  arrives at ({}, {})",
            super::travel::thousandths(&(whole(journey.arrival[0]) / &cells)),
            super::travel::thousandths(&(whole(journey.arrival[1]) / &cells))
        )
        .expect("string write");
    }
    Ok(output)
}

#[cfg(test)]
#[path = "expedition_route_crossing_tests.rs"]
mod crossing_tests;

#[cfg(test)]
#[path = "expedition_route_whole_tests.rs"]
mod whole_tests;
