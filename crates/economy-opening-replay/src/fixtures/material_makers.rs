//! Workshops with all their workers, and what stands in them.

use ck_economy::fixtures::{building_state, good, sync_levels};
use ck_economy::{BuildingState, Employment, PlaceState, Rules, level_job_pools};
use std::collections::BTreeMap;

pub fn staffed(rules: &Rules, kind: &str, ground: Option<&str>) -> BuildingState {
    let mut building = building_state(rules, kind, 1, 1);
    building.method_levels[0] = 1;
    sync_levels(rules, &mut building);
    for record in &mut building.level_records {
        record.ground = ground.map(Into::into);
    }
    let def = rules.buildings.iter().find(|b| b.id == kind).unwrap();
    let jobs = level_job_pools(def, &building.method_levels)
        .unwrap()
        .iter()
        .map(|pool| (pool.job.id.clone(), pool.places))
        .collect::<BTreeMap<_, _>>();
    building.employment[0] = Employment {
        workers: jobs.values().sum(),
        jobs,
        ..Employment::default()
    };
    building
}

pub fn stock(rules: &Rules, place: &mut PlaceState, b: usize, amounts: &[(&str, u64)]) {
    for &(id, units) in amounts {
        place.buildings[b].stock[good(rules, id)] = units;
    }
}
