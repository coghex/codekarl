use super::*;
use crate::{
    BuildingState, Employment,
    fixtures::{good, place, shipped},
    swap_tests::{add_building, building_state, storehouse},
    tests::sync_levels,
};
use std::collections::BTreeMap;

mod calendar_production;
mod consumption;
mod craft;
mod field_ground;
mod herd;
mod last_summer;
mod local_materials;
mod payday;
mod protection;
mod recipes;
mod room_proof;
mod sea_catch;
mod sharing;
mod spoilage;
mod stage_a;
mod storage;
mod whole_window;
mod workshop_month;

fn date(year: u16, month: u8, day: u8, hour: u8) -> Date {
    Date {
        year,
        month,
        day,
        hour,
    }
}

/// A month in which each building made these units and still keeps them.
fn made_and_kept(rules: &Rules, place: &PlaceState, units: &[(usize, usize, u64)]) -> MonthMake {
    let mut make = MonthMake::new(rules, place);
    for &(building, good, amount) in units {
        make.kept[building][good] = amount;
        make.made[building][good] = amount;
    }
    make
}

fn land(fertility: u16) -> LandCounts {
    LandCounts {
        fertile_cells: 1,
        fertility_pm: BTreeMap::from([("pasture".into(), u64::from(fertility))]),
        ..LandCounts::default()
    }
}

fn farm(rules: &Rules, levels: &[(&str, u32)], ground: &str) -> BuildingState {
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
    let pools = crate::building_job_pools(def, &building.method_levels).unwrap();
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

fn empty_fixture(rules: &Rules, building: BuildingState) -> PlaceState {
    let mut place = place(rules, 1);
    place.pops[0].cells = crate::population::Population::default();
    place.pops[0].employment = vec![building.employment[0].clone()];
    place.buildings.push(building);
    place
}

fn raw_window(rules: &Rules, building: BuildingState, land: &LandCounts, start: Date) -> Vec<u64> {
    let place = empty_fixture(rules, building);
    let window = calendar::window(start).unwrap();
    let mut production = Production::new(rules, &place, window[0]).unwrap();
    let mut total = vec![0; rules.goods.len()];
    for day in window {
        production.advance_month(rules, day).unwrap();
        let output = production
            .day(rules, &place.buildings[0], land, 0, day)
            .unwrap();
        add_stock(&mut total, &output).unwrap();
    }
    total
}
