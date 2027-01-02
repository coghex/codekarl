//! Whole-day bone-boiling test (moved from `ck-economy` in CK-924).

use std::collections::BTreeMap;

use ck_economy::internal::testing::look_fuel_is_not_asked;
use ck_economy::population::Population;
use ck_sim::{Canonical, Date, GameTime};

use super::*;

const BOILER: [&str; 1] = ["bone_boiling"];

fn method(rules: &Rules, id: &str) -> usize {
    let farm = rules.buildings.iter().find(|kind| kind.id == "farm");
    let mut methods = farm.unwrap().methods.iter();
    methods.position(|method| method.id == id).unwrap()
}

fn month_of_heat(rules: &Rules, place: &PlaceState, pop: usize) -> u64 {
    let year = fuel::fuel_year_target(rules, place, &place.pops[pop]).unwrap();
    u64::try_from(year * u128::from(rules.fuel_near_pm) / 1000).unwrap()
}

fn farm(rules: &Rules, levels: &[&str], stock: &[(&str, u64)]) -> PlaceState {
    let mut place = place(rules, 1);
    let farm = add_building(rules, &mut place, "farm", 1);
    own(&mut place, farm, 0, 1);
    let building = &mut place.buildings[farm];
    building.method_levels.fill(0);
    for id in levels {
        building.method_levels[method(rules, id)] = 1;
    }
    sync_levels(rules, building);
    building.stock.fill(0);
    for &(id, units) in stock {
        building.stock[good(rules, id)] = units;
    }
    prepare_test_people(&mut place);
    place.pops[0].stock.fill(0);
    place.pops[0].consumption.comfort_milli = 0;
    let line = month_of_heat(rules, &place, 0);
    place.pops[0].consumption.hearth_milli = line;
    place
}

/// A noon as the game runs it, with births, deaths and marriages after the day's work.
fn noon_of_the_game(rules: &Rules, state: &mut EconomyState, date: Date) {
    let place = &state.places[0];
    let id = || place.id.clone();
    let people = vec![Population::default(); place.pops.len()];
    let (named, shelter) = (
        BTreeMap::from([(id(), people)]),
        BTreeMap::from([(id(), 0)]),
    );
    let neighbours = BTreeMap::from([(id(), Vec::new())]);
    let land = BTreeMap::from([(id(), LandCounts::default())]);
    let inputs = JointDailyInputs {
        named: &named,
        quality: &BTreeMap::new(),
        shelter: &shelter,
        recruitment: &neighbours,
        disease_neighbours: &neighbours,
        disease_sea_neighbours: &neighbours,
        land: &land,
        trade: &neighbours,
        degree_hours: &shelter,
        seed: 0,
        latitudes: &BTreeMap::new(),
        marriage_law: false,
        grazing: grazing::GrazingAccess::all_open(),
    };
    run_joint_daily_economy(rules, state, date, &inputs).unwrap();
}

#[test]
fn ck809_nothing_of_the_mornings_answer_is_left_when_the_day_ends() {
    let rules = shipped_rules();
    let store = [("bone", 200), ("hardwood", 30)];
    for whole_game in [false, true] {
        let mut place = farm(&rules, &BOILER, &store);
        let cells: Vec<_> = place.pops.iter().map(|pop| pop.cells.clone()).collect();
        let start = GameTime::from_hours(0);
        let mut chance = ck_sim::Stream::new(0, "disease.place", start);
        let health = disease::seed_place(&rules.diseases.disease, &cells, &mut chance, false);
        for (pop, health) in place.pops.iter_mut().zip(health.unwrap()) {
            pop.disease_state = health;
        }
        let mut world = world(vec![place]);
        rehydrate_market_prices(&rules, &mut world).unwrap();
        // The first of a month weighs every building's work, any other day what stands.
        for day in [1, 2] {
            let mut state = world.clone();
            let date = Date {
                year: 768,
                month: 3,
                day,
                hour: 12,
            };
            if whole_game {
                noon_of_the_game(&rules, &mut state, date);
            } else {
                run_daily_economy(&rules, &mut state, date).unwrap();
            }
            for building in &state.places[0].buildings {
                assert!(look_fuel_is_not_asked(building), "{whole_game}");
                assert!(building.recipe_state.spare_fuel.is_none());
                assert!(building.recipe_state.spare_tallow.is_none());
            }
            let saved = EconomyState::from_bytes(&state.to_bytes().unwrap()).unwrap();
            assert_eq!(saved.places[0].buildings, state.places[0].buildings);
        }
    }
}
