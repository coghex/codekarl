//! Whole-day digging test (moved from `ck-economy` in CK-924).

use ck_economy_consumption::fixtures::settle_the_rest;
use std::collections::BTreeMap;

use super::*;

const DAY: u64 = 1_000_000;

/// A dry stone workshop of a household that wants nothing.
fn shop(rules: &Rules, place: &mut PlaceState, kind: &str, pop: usize) -> usize {
    let mut building =
        craft_workshop(rules, place.pops.len(), kind, 1, Some("gaelic".into())).unwrap();
    building.form = BuildingForm::Drystone;
    building.opening_owner = Some(u32::try_from(pop).unwrap());
    place.buildings.push(building);
    for pop in &mut place.pops {
        pop.employment.push(Employment::default());
    }
    let index = place.buildings.len() - 1;
    satisfy(rules, place, index);
    index
}

fn wants(rules: &Rules, place: &PlaceState, building: usize) -> Vec<u64> {
    let mut view = place.clone();
    ck_economy_production::internal::testing::building_plan(
        rules,
        place,
        &mut view,
        building,
        &place.prices_milli,
    )
    .unwrap()
    .unwrap()
    .wants
}

fn satisfy(rules: &Rules, place: &mut PlaceState, building: usize) {
    for _ in 0..8 {
        let wants = wants(rules, place, building);
        if wants.iter().all(|&units| units == 0) {
            return;
        }
        for (held, units) in place.buildings[building].stock.iter_mut().zip(wants) {
            *held += units;
        }
    }
    panic!("the building always wants something");
}

/// Rich ground everywhere.
fn ground() -> LandCounts {
    let mut land = LandCounts::default();
    for material in [
        "clay",
        "fieldstone",
        "quality_stone",
        "limestone",
        "iron_ore",
    ] {
        land.material_pm.insert(material.into(), 1_000_000);
    }
    land
}

/// Peasants, monks and labourers with nothing to spare and nothing they want, and a market with room for all.
fn village(rules: &mut Rules) -> PlaceState {
    let mut place = place(rules, 3);
    capacity(rules, &mut place, PEASANT, 1_000_000_000);
    satisfy(rules, &mut place, 0);
    settle_the_rest(rules, &mut place, &[]);
    place
}

/// One whole day at a village, from its morning's work to its evening.
fn whole_day(rules: &Rules, state: &mut EconomyState, day: u8, land: LandCounts) {
    let date = Date {
        year: 768,
        month: 5,
        day,
        hour: 12,
    };
    run_daily_economy_with_land(
        rules,
        state,
        date,
        &BTreeMap::new(),
        &BTreeMap::new(),
        &BTreeMap::new(),
        &BTreeMap::new(),
        &BTreeMap::from([("fixture".to_owned(), land)]),
    )
    .unwrap();
}

#[test]
fn the_next_mornings_raw_work_and_recipes_give_way_alike_and_wages_do_not() {
    let mut rules = rules();
    let mut place = village(&mut rules);
    let [ore, barley, ale] = ["bog_ore", "barley", "ale"].map(|id| good(&rules, id));
    // A hundred monks brew and a hundred hired fishers fish.
    let abbey = add_building(&rules, &mut place, "monastery", 200);
    let kind = rules.buildings.iter().find(|kind| kind.id == "monastery");
    let building = &mut place.buildings[abbey];
    for (method, levels) in kind
        .unwrap()
        .methods
        .iter()
        .zip(&mut building.method_levels)
    {
        match method.id.as_str() {
            "brewing" => *levels = 100,
            "river_fishing" => *levels = 50,
            _ => {}
        }
    }
    sync_levels(&rules, building);
    own(&mut place, abbey, CLERGY, 100);
    let fishers = Employment {
        workers: 100,
        jobs: BTreeMap::from([("fishers".to_owned(), 100)]),
        ..Employment::default()
    };
    place.buildings[abbey].employment[THIRD] = fishers.clone();
    place.pops[THIRD].employment[abbey] = fishers;
    satisfy(&rules, &mut place, abbey);
    place.buildings[abbey].stock[barley] = 100_000;
    let smelter = shop(&rules, &mut place, "bloomery", CLERGY);
    place.buildings[smelter].stock[ore] = 0;
    prepare_test_people(&mut place);
    place.month_opening_prices_milli = place.prices_milli.clone();
    let mut start = world(vec![place]);
    rehydrate_market_prices(&rules, &mut start).unwrap();
    save_fixture_prices(&mut start);

    let run = |owed, land| {
        let mut state = start.clone();
        state.places[0].buildings[abbey].digging.owed = owed;
        whole_day(&rules, &mut state, 10, land);
        state
    };
    let made = |state: &EconomyState| {
        let made = &state.places[0].buildings[abbey].current_made;
        let fish = made.iter().zip(&rules.goods);
        let fish = fish.filter(|(_, item)| item.id != "ale" && item.id != "bog_ore");
        (made[ale], fish.map(|(units, _)| units).sum::<u64>())
    };
    let whole = run(0, LandCounts::default());
    let half = run(100 * DAY, LandCounts::default());
    assert_eq!(made(&whole), (1000, 791));
    // Half the days are owed: half the ale and half the fish.
    assert_eq!(made(&half), (500, 395));
    assert_eq!(half.places[0].buildings[abbey].digging.owed, 0);
    let worked = |state: &EconomyState| state.places[0].trade.worked_days_millionths.clone();
    assert!(!worked(&whole).is_empty());
    assert_eq!(worked(&whole), worked(&half));
    assert_eq!(
        whole.places[0].buildings[abbey].employment,
        half.places[0].buildings[abbey].employment
    );

    // A fiftieth of 200 workers digs twelve loads a day, and the next day's work is a fiftieth less.
    let mut dug = run(0, ground());
    let digging = |state: &EconomyState| {
        let place = &state.places[0];
        let ore = place.buildings[smelter].stock[ore];
        (ore, place.buildings[abbey].digging.owed)
    };
    assert_eq!(digging(&dug), (12, 4 * DAY));
    assert_eq!(made(&dug), (1000, 791));
    whole_day(&rules, &mut dug, 11, ground());
    assert_eq!(digging(&dug), (24, 4 * DAY));
    assert_eq!(made(&dug).0, 1980);
}
