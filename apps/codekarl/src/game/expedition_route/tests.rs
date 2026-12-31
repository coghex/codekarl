//! Unit tests for expedition journey timing, freezing, bends, and clipping.

use ck_sim::{Canonical, Reader};

use super::*;

mod clipping_and_samples;
mod freezing_and_bends;

/// The shipped scenario, rules and the starting state of every stretch.
fn world() -> (ck_map::Scenario, TravelRules, BTreeMap<u64, WayState>) {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let scenario = ck_map::load_scenario(root.join("assets/scenarios/ireland-768")).unwrap();
    let rules =
        TravelRules::parse(&std::fs::read_to_string(root.join("assets/game/travel.toml")).unwrap())
            .unwrap();
    let n = scenario.network.as_ref().unwrap();
    let states = n
        .stretches
        .iter()
        .map(|way| {
            (
                way.id,
                WayState {
                    road: way.category == ck_map::LandCategory::Road,
                    level: way.level,
                    condition: 1000,
                },
            )
        })
        .collect();
    (scenario, rules, states)
}

fn node(scenario: &ck_map::Scenario, name: &str) -> u64 {
    scenario
        .network
        .as_ref()
        .unwrap()
        .place_node(name)
        .unwrap()
        .id
}

fn hours_of(journey: &Journey, pace: u32) -> ExactRatio {
    journey
        .legs
        .iter()
        .fold(whole(0), |sum, leg| sum + leg.hours(pace))
}
