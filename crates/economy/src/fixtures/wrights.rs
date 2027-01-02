//! A wright's workshop and the pops that work it (CK-495).

#![expect(
    clippy::unwrap_used,
    reason = "test fixtures: a failure to build one is a failing test"
)]

use std::collections::BTreeMap;

use crate::{
    EconomyState, Employment, Rules,
    fixtures::{good_at, shipped_production_fixture},
    wright_workshop,
};

/// A wright's workshop of `levels` levels added to the fixture's place, with `wrights` of its peasant pop employed in it.
pub fn add_wright(rules: &Rules, state: &mut EconomyState, levels: u32, wrights: u64) -> usize {
    let place = &mut state.places[0];
    let mut building = wright_workshop(rules, place.pops.len(), levels, None).unwrap();
    let entry = Employment {
        sex_jobs: BTreeMap::new(),
        jobs: BTreeMap::from([("wrights".to_owned(), wrights)]),
        workers: wrights,
        labour: BTreeMap::new(),
    };
    for (index, pop) in place.pops.iter_mut().enumerate() {
        if index == 0 {
            pop.workers += wrights;
            pop.employment.push(entry.clone());
        } else {
            pop.employment.push(Employment::default());
        }
    }
    building.employment[0] = entry;
    place.buildings.push(building);
    place.buildings.len() - 1
}

/// A fixture place with a wright's workshop of one level whose four wrights are three of the peasant pop (slot 0) and one of the labourer
/// pop (slot 2), with `loads` of hardwood in its stock.
pub fn workshop_place(rules: &Rules, loads: u64) -> (EconomyState, usize) {
    let mut state = shipped_production_fixture(rules);
    add_wright(rules, &mut state, 1, 3);
    let place = &mut state.places[0];
    // The workshop stands alone in its place.
    let building = place.buildings.pop().unwrap();
    place.buildings = vec![building];
    for pop in &mut place.pops {
        let entry = pop.employment.pop().unwrap();
        pop.employment = vec![entry];
    }
    let workshop = 0;
    place.pops[2].workers += 1;
    let entry = Employment {
        sex_jobs: BTreeMap::new(),
        jobs: BTreeMap::from([("wrights".to_owned(), 1)]),
        workers: 1,
        labour: BTreeMap::new(),
    };
    place.buildings[workshop].employment[2] = entry.clone();
    place.pops[2].employment[workshop] = entry;
    place.buildings[workshop].stock[good_at(rules, "hardwood")] = loads;
    place.buildings[workshop]
        .recipe_state
        .pantry_milli
        .insert("iron_tools".into(), 1000);
    // The wrights work for nothing, so that the profit of a level is that of its recipe.
    place.buildings[workshop].wage_offers = BTreeMap::from([("wrights".to_owned(), 0)]);
    place.prices_milli = rules
        .goods
        .iter()
        .map(|good| good.base_price * 1000)
        .collect();
    (state, workshop)
}
