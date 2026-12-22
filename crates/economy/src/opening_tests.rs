//! CK-434 (trade part F): the opening.
//!
//! The cases are the spec's coverage for F (section 12): the worked amount of 11c.5 (38), goods competing for a store, an unreachable
//! producer, the same seed the same opening and another seed another, the fleets (an island monastery's currach), the one opening choice
//! (a vehicle of the trader's own before a new one, a new vehicle given with no inputs spent), trips part way out at draws 0 and 999 and a
//! one-hour trip against the unbroken game, a save before the first tick advanced past the first noon, and every good and hand counted
//! once. They run on the swap tests' fixture places with a table of ways in place of the network.

use std::collections::{BTreeMap, BTreeSet};

use ck_sim::Canonical;

use super::choose::{Journey, Party, Way, Ways};
use super::expedition::{Delays, Leg, Mode, Phase, ratio, whole};
use super::expedition_tests::{self, at, date_of, hours};
use super::fixtures::{dest_place, home_place, rules_with, world};
use super::opening::{opening_amount, run_opening};

use super::swap_tests::{
    CLERGY, PEASANT, add_building, cattle_farm, good, herd_rules, place, settle_the_rest,
};
use super::*;

/// A way that takes `hours` whatever the pace.
fn fixed(hours: u64) -> Leg {
    Leg {
        tide: None,
        mode: Mode::Land,
        terms: Vec::new(),
        fixed: ratio(u128::from(hours), 1),
        delays: Delays::Along,
        key: [0; 4],
        along: Vec::new(),
        path: Vec::new(),
    }
}

/// A table of ways between places by id, the islands, and the places a barge alone leaves from.
#[derive(Default)]
pub(super) struct Net {
    ways: BTreeMap<(String, String), u64>,
    islands: BTreeSet<String>,
    landings: BTreeSet<String>,
    /// The hours the clipped way is shorter than the centre-to-centre way by (the visiting radius at each end).
    clip: u64,
    /// The hours the clipped way to a place is shorter by, more than `clip`.
    clips: BTreeMap<String, u64>,
}

impl Net {
    fn both(mut self, a: &str, b: &str, hours: u64) -> Self {
        self.ways.insert((a.to_owned(), b.to_owned()), hours);
        self.ways.insert((b.to_owned(), a.to_owned()), hours);
        self
    }

    fn hours(&self, home: &str, other: &str, way: Way) -> Option<u64> {
        let key = match way {
            Way::Out => (home.to_owned(), other.to_owned()),
            Way::Back => (other.to_owned(), home.to_owned()),
        };
        self.ways.get(&key).copied()
    }
}

impl Ways for Net {
    fn neighbours(&self, _a: &str, _b: &str) -> bool {
        false
    }

    fn destinations(&mut self, home: &str, party: &Party) -> Result<Vec<String>, String> {
        if party.boat_only && !self.landings.contains(home) {
            return Ok(Vec::new());
        }
        Ok(self
            .ways
            .keys()
            .filter(|(from, to)| {
                from == home && self.ways.contains_key(&(to.clone(), home.to_owned()))
            })
            .map(|(_, to)| to.clone())
            .collect())
    }

    fn journey(
        &mut self,
        home: &str,
        other: &str,
        _party: &Party,
        _modes: Modes,
        way: Way,
    ) -> Result<Option<Journey>, String> {
        Ok(self.hours(home, other, way).map(|hours| Journey {
            legs: vec![fixed(hours.saturating_sub(
                self.clip + self.clips.get(other).copied().unwrap_or(0),
            ))],
            arrival: [0, 0],
        }))
    }

    fn freeze(
        &mut self,
        home: &str,
        other: &str,
        party: &Party,
        modes: Modes,
        way: Way,
    ) -> Result<Option<Journey>, String> {
        self.journey(home, other, party, modes, way)
    }

    fn island(&self, place: &str) -> bool {
        self.islands.contains(place)
    }
}

/// The first hour of the game in the cases: a morning in March, so the first noon is a few ticks off.
fn start() -> u64 {
    hours(at(10, 6))
}

/// The pops at `home` start with empty stores, so they want everything their diet names.
fn empty_home(rules: &Rules, id: &str) -> PlaceState {
    let mut home = place(rules, 3);
    id.clone_into(&mut home.id);
    home
}

/// The choice fixtures use a keeping fish so their large trade remains possible.
fn keeping_trade_rules(vehicles: &[&str]) -> Rules {
    let mut rules = rules_with(vehicles);
    for profile in rules.diet_profiles.values_mut() {
        for entry in ["fish", "white_fish"] {
            if let Some(share) = profile.remove(entry) {
                *profile.entry("cured_fish".into()).or_default() += share;
            }
        }
    }
    rules
}

/// A trader's world for the opening choice, with durable fish to exchange.
fn trade_world(rules: &Rules, owned: bool) -> EconomyState {
    let mut home = fixtures::home_place_for_good(rules, "home", "cured_fish", 4000, 4000);
    if !owned {
        home.trade.vehicles.clear();
    }
    let dest = fixtures::dest_place_for_good(rules, "dest", "cured_fish", 8000, 1500);
    world(vec![home, dest])
}

mod goods_grants;
mod journeys;
mod price_settling;
mod vehicle_pool;
mod vehicles;
