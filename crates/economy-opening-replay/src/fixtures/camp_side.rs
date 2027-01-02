//! Workshops beside a camp.

use ck_economy::fixtures::{building_state, place, sync_levels};
use ck_economy::{BuildingState, Employment, PlaceState, Rules, level_job_pools};
use std::collections::BTreeMap;

pub const SHOP: usize = 1;

pub fn staffed(rules: &Rules, kind: &str, levels: u32, ground: Option<&str>) -> BuildingState {
    let mut building = building_state(rules, kind, levels, 1);
    building.method_levels[0] = levels;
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

/// A camp and `shops`, all with their full number of workers, beside one household of a thousand peasants.
pub fn beside_a_camp(rules: &Rules, shops: &[&str]) -> PlaceState {
    let mut place = place(rules, 1);
    place
        .buildings
        .push(staffed(rules, "lumber_camp", 2, Some("forest")));
    for kind in shops {
        place.buildings.push(staffed(rules, kind, 1, None));
    }
    place.pops[0].employment = place
        .buildings
        .iter()
        .map(|building| building.employment[0].clone())
        .collect();
    place
}
