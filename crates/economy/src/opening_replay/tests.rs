use super::*;
use crate::{
    BuildingState, Employment, LevelRecord,
    fixtures::{good, place, shipped},
    fuel::Origin,
    swap_tests::{add_building, building_state, storehouse},
    tests::sync_levels,
};
use std::collections::BTreeMap;

/// The common ground that the herds of a place alone on its map use in the year before.
fn common(
    rules: &Rules,
    place: &PlaceState,
    land: &LandCounts,
    start: Date,
) -> crate::common_grazing::Year {
    let lands = BTreeMap::from([(place.id.clone(), land.clone())]);
    let places = std::slice::from_ref(place);
    crate::common_grazing::year_before(rules, places, &lands, start)
        .unwrap()
        .remove(0)
}

mod calendar_production;
mod consumption;
mod craft;
mod field_ground;
mod firewood;
mod herd;
mod home_fuel;
mod homes_before_workshops;
mod keeping;
mod last_summer;
mod local_materials;
mod manure;
mod material;
mod owner_order;
mod payday;
mod protection;
mod recipes;
mod room_proof;
mod salt;
mod salt_containers;
mod sea_catch;
mod sharing;
mod spoilage;
mod stage_a;
mod storage;
mod whole_window;
mod workers_part;
mod workshop_month;
mod year_twice;

fn date(year: u16, month: u8, day: u8, hour: u8) -> Date {
    Date {
        year,
        month,
        day,
        hour,
    }
}

/// The building made these units in the month and still keeps them.
fn add_make(make: &mut MonthMake, building: usize, good: usize, amount: u64) {
    make.kept[building][good] = amount;
    make.made[building][good] = amount;
    make.part.grow(building, good, amount).unwrap();
    make.part.stored();
}

/// A month in which each building made these units and still keeps them.
fn made_and_kept(rules: &Rules, place: &PlaceState, units: &[(usize, usize, u64)]) -> MonthMake {
    let mut make = MonthMake::new(rules, place).unwrap();
    for &(building, good, amount) in units {
        add_make(&mut make, building, good, amount);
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
    let pools = crate::level_job_pools(def, &building.method_levels).unwrap();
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

#[test]
fn the_year_before_counts_each_level_at_its_carrying_factor_once() {
    let rules = shipped();
    // From the start of a year that is not a leap year, so the window holds the whole of it.
    let made = |kind: &str, factors: &[u16], goods: [&str; 2]| {
        let mut building = if kind == "farm" {
            farm(&rules, &[("turf_cutting", 1)], "bog")
        } else {
            local_materials::staffed(&rules, kind, Some("forest"))
        };
        let record = building.level_records[0].clone();
        let method = record.method as usize;
        building.method_levels[method] = u32::try_from(factors.len()).unwrap();
        building.level_records = factors
            .iter()
            .zip(0..)
            .map(|(&factor, number)| LevelRecord {
                number,
                ore_factor_pm: factor,
                weight_pm: factor,
                boat: None,
                boat_wear: crate::boat_wear::BoatWear::default(),
                ..record.clone()
            })
            .collect();
        let def = rules.buildings.iter().find(|b| b.id == kind).unwrap();
        let jobs = crate::level_job_pools(def, &building.method_levels)
            .unwrap()
            .iter()
            .map(|pool| (pool.job.id.clone(), pool.places))
            .collect::<BTreeMap<_, _>>();
        building.employment[0].workers = jobs.values().sum();
        building.employment[0].jobs = jobs;
        let land = LandCounts::default();
        let total = raw_window(&rules, building, &land, date(770, 1, 1, 0));
        goods.map(|id| total[good(&rules, id)])
    };
    // The last fraction of a unit may still be carried when the year ends.
    let near = |made: [u64; 2], whole: [u64; 2]| {
        assert!(
            made.iter()
                .zip(whole)
                .all(|(made, whole)| (whole.saturating_sub(1)..=whole).contains(made)),
            "{made:?} of {whole:?}"
        );
    };
    let wood = |factors: &[u16]| made("lumber_camp", factors, ["hardwood", "brushwood"]);
    near(wood(&[1000]), [12_000, 3_000]);
    near(wood(&[500]), [6_000, 1_500]);
    near(wood(&[1000, 500]), [18_000, 4_500]);
    let turf = |factors: &[u16]| made("farm", factors, ["peat", "peat"]);
    near(turf(&[1000]), [16_000, 16_000]);
    near(turf(&[833]), [13_328, 13_328]);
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
