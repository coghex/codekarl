//! A workshop of one kind with its workers (CK-497).

#![expect(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    reason = "test fixtures: a failure to build one is a failing test"
)]

use std::collections::BTreeMap;

use crate::{Employment, PlaceState, Rules, craft_workshop, fixtures};

pub fn staffed_workshop(kind: &str, workers: u64) -> (Rules, PlaceState) {
    let rules = fixtures::rules();
    let mut place = fixtures::place(&rules, 1);
    let job = rules
        .buildings
        .iter()
        .find(|b| b.id == kind)
        .unwrap()
        .methods[0]
        .jobs[0]
        .id
        .clone();
    let mut building = craft_workshop(&rules, 1, kind, 1, Some("isles".into())).unwrap();
    let employment = Employment {
        workers,
        jobs: BTreeMap::from([(job, workers)]),
        ..Employment::default()
    };
    building.employment[0] = employment.clone();
    place.pops[0].employment.push(employment);
    place.buildings.push(building);
    (rules, place)
}
