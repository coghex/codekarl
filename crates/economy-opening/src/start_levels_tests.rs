//! CK-404: a building's opening levels are filled by the place's needs, then its empty orders.
//!
//! One fixture serves the worked cases of the spec, in the units the start really uses. **Goods:**
//! oats, fish and beef, each with a hunger value of 365 hundredths a unit (a year's hunger of one
//! person is 36,500), base prices 2, 3 and 4; ale, a comfort with no hunger value, base price 5;
//! hardwood and peat, each supplying 365 thousandths of fuel a load. **A person** has a diet of 800
//! oats, 150 fish and 50 beef in the thousand and needs 4 thousandths of fuel a day. **A level a
//! year:** farming, the demesne's method and the plain monastery method make 900 oats and 100 beef;
//! fishing makes 800 fish; the wood focus makes 100 hardwood and 10 beef; turf cutting makes 100
//! peat and 10 beef. Fifty people unless a case says otherwise. Room is ample unless it says not.
//!
//! The cases reach the rule through the structural start: the order of a building's levels is read by
//! starting it with one more authored level at a time and seeing which method gained it.

use crate::fixtures::method_starts::{
    AMPLE, Place, building, farm_of, farming, good, land, letter, method, rules_with,
};
use std::collections::BTreeMap;

use super::*;

fn fishing() -> Method {
    method("fishing", "sea", "food", &[("white_fish", 800)])
}

fn wood() -> Method {
    method("wood", "sea", "fuel", &[("hardwood", 100), ("beef", 10)])
}

fn turf() -> Method {
    method(
        "turf",
        "usable_land",
        "fuel",
        &[("peat", 100), ("beef", 10)],
    )
}

/// Ale is the whole of a peasant's niceties, which it expects at `expectation_pm`: a yearly order
/// of 500 ale from fifty people at 100.
fn with_ale_order(rules: &mut Rules, expectation_pm: u16) {
    rules.pop_types[0].niceties_expectation_pm = expectation_pm;
    rules.comfort_profiles.get_mut("peasant").unwrap().insert(
        "niceties".to_owned(),
        BTreeMap::from([("ale".to_owned(), 1000)]),
    );
}

/// Place the levels of the given buildings directly, one after another, with one count of what
/// has been provided; return the method counts and the demand afterwards.
fn place_levels(
    rules: &Rules,
    pops: &[PopState],
    mut land_counts: LandCounts,
    chain: &[(&str, u32)],
) -> (Vec<Vec<u32>>, StartDemand) {
    let mut demand = StartDemand::new(rules, pops).unwrap();
    let mut remaining_sea = land_counts.sea;
    let quality = mean_fertility(&land_counts).unwrap();
    let mut counts = Vec::new();
    for (kind, wanted) in chain {
        let item = rules
            .buildings
            .iter()
            .find(|item| item.id == *kind)
            .unwrap();
        counts.push(
            assign_building_levels(
                rules,
                item,
                *wanted,
                &mut land_counts,
                &mut remaining_sea,
                &mut demand,
                &FarmlandQuality::uniform(quality),
            )
            .unwrap()
            .method_levels,
        );
    }
    (counts, demand)
}

fn peasants(rules: &Rules, people: u64) -> Vec<PopState> {
    vec![make_pop(rules, "peasant", "connachta", "christianity", people).unwrap()]
}

/// What the levels placed provide of each good, oats, fish, beef, ale, hardwood and peat in that order.
fn supply(rules: &Rules, demand: &StartDemand) -> [u128; 6] {
    ["oats", "white_fish", "beef", "ale", "hardwood", "peat"]
        .map(|id| demand.provided_goods()[units(rules, id)])
}

fn units(rules: &Rules, id: &str) -> usize {
    rules.goods.iter().position(|item| item.id == id).unwrap()
}

fn monastery_of(methods: Vec<Method>) -> BuildingType {
    building("monastery", methods)
}

mod allocation;
mod authored_rules;
mod demand;
