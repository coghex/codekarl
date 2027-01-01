//! Maps with ground outside a place's own land, and farms on ground of two qualities.

use std::collections::BTreeMap;

use super::{farm_with, level, level_rules, shipped_production_fixture, shipped_rules};
use crate::{EconomyState, LandCounts, Rules};

/// Pasture of 600 and bog of 300, twice as many cells of bog: 400 on average.
pub fn pasture_and_bog() -> LandCounts {
    LandCounts {
        land_cells: BTreeMap::from([("pasture".into(), 10), ("bog".into(), 20)]),
        fertility_pm: BTreeMap::from([("pasture".into(), 6_000), ("bog".into(), 6_000)]),
        fertile_cells: 30,
        fertile_cells_by_terrain: BTreeMap::from([("pasture".into(), 10), ("bog".into(), 20)]),
        ..LandCounts::default()
    }
}

/// Rules whose only crop is oats, sown by the farm's first method and reaped in October: 700 on pasture, 500 on bog.
pub fn oats_only(annual: u64) -> Rules {
    let mut rules = level_rules();
    rules.fertility_reference_pm = 550;
    let farm = rules.buildings.iter_mut().find(|b| b.id == "farm").unwrap();
    let field = &mut farm.methods[0];
    assert_eq!(field.resource, "usable_land");
    field.annual_output = BTreeMap::from([("oats".into(), annual)]);
    field.byproducts.clear();
    field.weight_byproducts.clear();
    field.score_share_pm = BTreeMap::from([("oats".into(), 1000)]);
    let mut season = vec![0; 12];
    season[9] = 1000;
    rules.seasons.insert("grain".into(), season);
    for (ground, suitability) in [("pasture", 700), ("bog", 500)] {
        let table = rules.suitability.get_mut(ground).unwrap();
        table.insert("oats".into(), suitability);
    }
    rules
}

/// One farm with a field on pasture, a field on bog and a paused field on pasture.
pub fn two_fields(annual: u64) -> (Rules, EconomyState) {
    let rules = oats_only(annual);
    let mut state = shipped_production_fixture(&level_rules());
    let mut paused = level(2, 0, Some("pasture"), 13);
    paused.paused = true;
    paused.paydays_at_pause = Some(13);
    paused.paused_month = Some((768, 9));
    farm_with(
        &rules,
        &mut state,
        vec![
            level(0, 0, Some("pasture"), 13),
            level(1, 0, Some("bog"), 13),
            paused,
        ],
    );
    // The paused field employs nobody.
    let place = &mut state.places[0];
    let crew = &mut place.buildings[0].employment[0];
    crew.workers = crew.workers / 3 * 2;
    crew.jobs.insert("peasant_labour".into(), crew.workers);
    place.pops[0].employment[0] = crew.clone();
    (rules, state)
}

/// The shipped rules with farms whose upkeep takes no wood, so that every load a test gives one is spare.
pub fn rules_without_farm_upkeep() -> Rules {
    let mut rules = shipped_rules();
    for cost in rules.building_costs.get_mut("farm").unwrap().values_mut() {
        (cost.timber, cost.wood) = (0, 0);
    }
    rules
}
