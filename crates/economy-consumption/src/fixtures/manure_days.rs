//! Farms that gather manure, and their days.

use crate::daily_stage::raw_place::RawPlaceDay;
use ck_economy::fixtures::hearths::MANURE;
use ck_economy::fixtures::{add_building, flatten_pasture, own, shipped, sync_levels, world};
use ck_economy::internal::consumption::daily_production::PresentCrews;
use ck_economy::{
    EconomyState, FarmlandQuality, PlaceState, Rules, level_job_pools, working_method_levels,
};
use ck_sim::Date;

/// A farm of one household with these levels and heads, where a level of cattle has room for fifty.
pub fn farm(rules: &Rules, levels: &[(&str, u32)], heads: &[(&str, u64)]) -> EconomyState {
    let definition = rules.buildings.iter().find(|b| b.id == "farm").unwrap();
    let mut place = ck_economy::fixtures::place(rules, 1);
    let farm = add_building(rules, &mut place, "farm", 1);
    own(&mut place, farm, 0, 10);
    let building = &mut place.buildings[farm];
    for &(id, count) in levels {
        let method = definition.methods.iter().position(|m| m.id == id).unwrap();
        building.method_levels[method] = count;
    }
    building.levels = levels.iter().map(|&(_, count)| count).sum();
    sync_levels(rules, building);
    building.herds = rules
        .herd_species
        .iter()
        .map(|species| {
            let of = heads.iter().find(|(animal, _)| *animal == species.animal);
            of.map_or(0, |&(_, count)| count)
        })
        .collect();
    world(vec![place])
}

pub fn rules() -> Rules {
    let mut rules = shipped();
    flatten_pasture(&mut rules);
    let farm = rules.buildings.iter_mut().find(|b| b.id == "farm").unwrap();
    farm.herds.get_mut("cattle").unwrap().maximum = 50;
    rules
}

/// One raw day with this much of each place's work done, in thousandths; gives the bundles made.
pub fn day(rules: &Rules, state: &mut EconomyState, date: Date, work_pm: u64) -> u64 {
    let place = &mut state.places[0];
    let kind = &place.buildings[0].kind;
    let definition = rules.buildings.iter().find(|b| b.id == *kind).unwrap();
    let levels = working_method_levels(&place.buildings[0]).unwrap();
    let today = level_job_pools(definition, &levels)
        .unwrap()
        .iter()
        .map(|pool| ((0, 0, pool.job.id.clone()), pool.places * 1000 * work_pm))
        .collect();
    let goods = rules.goods.len();
    let prices = place.prices_milli.clone();
    // What the building has no room for goes to the owner's home.
    let held = |place: &PlaceState| {
        let manure = ck_economy::fixtures::good(rules, MANURE);
        place.buildings[0].stock[manure] + place.pops[0].stock[manure]
    };
    let before = held(place);
    let made = RawPlaceDay {
        rules,
        contracts: &state.contracts,
        waters: &place.waters.clone(),
        seed: 0,
        date,
        quality_pm: &FarmlandQuality::uniform(rules.fertility_reference_pm),
        prices: &prices,
        today: &today,
        crews: &PresentCrews::new(),
        reserved_stock: &[vec![0; goods]],
        reserved_pantry_milli: &[vec![0; goods]],
    }
    .settle(place)
    .unwrap()
    .ledger
    .produced[ck_economy::fixtures::good(rules, MANURE)];
    assert_eq!(held(place) - before, made);
    made
}

/// The days from 9 October of a year.
pub fn from_october(year: u16) -> impl Iterator<Item = Date> {
    (9..=31)
        .map(|day| (10, day))
        .chain((1..=30).map(|day| (11, day)))
        .map(move |(month, day)| Date {
            year,
            month,
            day,
            hour: 12,
        })
}

pub const HERDERS: &[(&str, u32)] = &[("cattle_herding", 2), ("milking", 1), ("butchering", 1)];
