//! Buildings with work of a month behind them.

use crate::fixtures::{add_building, place, sync_levels};
use ck_economy::population::Population;
use ck_economy::{Employment, PlaceState, Rules};
use std::collections::BTreeMap;

pub fn method(rules: &Rules, id: &str) -> usize {
    let farm = rules.buildings.iter().find(|kind| kind.id == "farm");
    let mut methods = farm.unwrap().methods.iter();
    methods.position(|method| method.id == id).unwrap()
}

pub fn staffed(place: &mut PlaceState, b: usize, p: usize, job: &str, workers: u64) {
    let entry = Employment {
        workers,
        jobs: BTreeMap::from([(job.into(), workers)]),
        ..Employment::default()
    };
    place.buildings[b].employment[p] = entry.clone();
    place.pops[p].employment[b] = entry;
}

pub fn working_building(
    rules: &Rules,
    place: &mut PlaceState,
    kind: &str,
    method: usize,
    levels: u32,
) -> usize {
    let b = add_building(rules, place, kind, levels);
    place.buildings[b].method_levels[method] = levels;
    sync_levels(rules, &mut place.buildings[b]);
    b
}

pub fn fixture(rules: &Rules, kind: &str, method: usize, count: usize) -> PlaceState {
    let mut place = place(rules, count.min(3));
    if count > 3 {
        place.pops.resize(count, place.pops[2].clone());
    }
    for pop in &mut place.pops {
        pop.cells = Population::default();
    }
    let b = working_building(rules, &mut place, kind, method, 1);
    place.buildings[b].heir = Some(u32::try_from(count - 1).unwrap());
    let def = rules.buildings.iter().find(|def| def.id == kind).unwrap();
    let job = &def.methods[method].jobs[0].id;
    staffed(&mut place, b, 0, job, 1);
    place
}
