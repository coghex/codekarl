//! A monastery that owes its labourers wages, whose owners are about to die or leave.

use std::collections::BTreeMap;

use ck_sim::Canonical;

use crate::{
    EconomyState, Rules,
    fixtures::{flatten_pasture, prepare_test_people, shipped_production_fixture, shipped_rules},
    level_job_pools, population, validate_level_records, validate_wage_state,
};

/// The state after a save and a load, which must be valid as it stands: nobody has worked out the owners again.
pub fn saved(rules: &Rules, state: &EconomyState) -> EconomyState {
    let loaded = EconomyState::from_bytes(&state.to_bytes().unwrap()).unwrap();
    validate_level_records(rules, &loaded).unwrap();
    validate_wage_state(rules, &loaded).unwrap();
    loaded
}

/// Buildings of [`indebted_monastery`]; its storehouse comes after them.
pub const FARM: usize = 0;

pub const MONASTERY: usize = 1;

pub const MAN: population::PersonCell = population::PersonCell {
    sex: population::Sex::Man,
    stage: population::Stage::Adult,
    childhood_mark: false,
};

/// A place with a farm worked by peasants (pop 0) and a monastery that is behind on the wages of its five labourers (pop 2). Pop 1,
/// with `men` and `elders`, owns the monastery and works nowhere: as its clergy, or as its heir if it is of another kind.
pub fn indebted_monastery(kind: &str, men: u64, elders: u64) -> (Rules, EconomyState) {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let mut state = shipped_production_fixture(&rules);
    state.next_pop_serial = 100;
    let place = &mut state.places[0];
    // Two peasants have no work, and the farm has two free places.
    let staff = &mut place.buildings[FARM].employment[0];
    staff.workers = 8;
    staff.jobs.insert("peasant_labour".into(), 8);
    place.pops[0].employment[FARM] = staff.clone();
    place.pops[1].kind = kind.into();
    place.pops[1].workers = men;
    place.pops[1].dependents = elders;
    for (id, pop) in (1..).zip(&mut place.pops) {
        pop.id = id;
        pop.consumption.pantry_kcal = vec![0; rules.goods.len()];
        pop.consumption.ticking_carries = vec![0; rules.goods.len()];
    }
    for building in &mut place.buildings {
        let kind = rules
            .buildings
            .iter()
            .find(|item| item.id == building.kind)
            .unwrap();
        if !kind.methods.is_empty() {
            building.wage_offers = level_job_pools(kind, &vec![1; kind.methods.len()])
                .unwrap()
                .into_iter()
                .map(|pool| (pool.job.id, 0))
                .collect();
        }
    }
    let monastery = &mut place.buildings[MONASTERY];
    monastery.heir = (kind != "clergy").then_some(1);
    monastery.wage_arrears = BTreeMap::from([(2, 4_000)]);
    monastery.wage_current = BTreeMap::from([(2, 3_000)]);
    prepare_test_people(place);
    saved(&rules, &state);
    (rules, state)
}

/// The state loads as it stands, and the labourers own the monastery, which owes them nothing.
pub fn assert_labourers_inherited(rules: &Rules, state: &EconomyState) {
    let loaded = saved(rules, state);
    let monastery = &loaded.places[0].buildings[MONASTERY];
    assert_eq!(monastery.heir, Some(2));
    assert!(!monastery.abandoned);
    assert!(monastery.wage_arrears.is_empty());
    assert!(monastery.wage_current.is_empty());
}
