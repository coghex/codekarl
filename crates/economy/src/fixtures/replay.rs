//! A place with one farm for the replay of the year before the start, and its days.

use std::collections::BTreeMap;

use ck_sim::Date;

use super::{building_state, place, sync_levels};
use crate::{
    BuildingState, Employment, LandCounts, PlaceState, Rules, common_grazing, level_job_pools,
    population,
};

/// The common ground that the herds of a place alone on its map use in the year before.
pub fn common(
    rules: &Rules,
    place: &PlaceState,
    land: &LandCounts,
    start: Date,
) -> common_grazing::Year {
    let lands = BTreeMap::from([(place.id.clone(), land.clone())]);
    let places = std::slice::from_ref(place);
    common_grazing::year_before(rules, places, &lands, start)
        .unwrap()
        .remove(0)
}

pub fn date(year: u16, month: u8, day: u8, hour: u8) -> Date {
    Date {
        year,
        month,
        day,
        hour,
    }
}

pub fn farm(rules: &Rules, levels: &[(&str, u32)], ground: &str) -> BuildingState {
    let mut building = building_state(
        rules,
        "farm",
        levels.iter().map(|(_, count)| count).sum(),
        1,
    );
    let def = rules.buildings.iter().find(|b| b.id == "farm").unwrap();
    for (id, count) in levels {
        let index = def.methods.iter().position(|m| m.id == *id).unwrap();
        building.method_levels[index] = *count;
    }
    sync_levels(rules, &mut building);
    for record in &mut building.level_records {
        record.ground = Some(ground.into());
    }
    let pools = level_job_pools(def, &building.method_levels).unwrap();
    let jobs = pools
        .iter()
        .map(|p| (p.job.id.clone(), p.places))
        .collect::<BTreeMap<_, _>>();
    building.employment[0] = Employment {
        workers: jobs.values().sum(),
        jobs,
        ..Employment::default()
    };
    building
}

pub fn empty_fixture(rules: &Rules, building: BuildingState) -> PlaceState {
    let mut place = place(rules, 1);
    place.pops[0].cells = population::Population::default();
    place.pops[0].employment = vec![building.employment[0].clone()];
    place.buildings.push(building);
    place
}

pub fn land(fertility: u16) -> LandCounts {
    LandCounts {
        fertile_cells: 1,
        fertility_pm: BTreeMap::from([("pasture".into(), u64::from(fertility))]),
        ..LandCounts::default()
    }
}
