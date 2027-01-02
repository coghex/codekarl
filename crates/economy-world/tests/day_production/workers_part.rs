//! Whole-day workers'-part test (moved from `ck-economy` in CK-924).

use std::collections::BTreeMap;

use ck_economy_production::internal::testing::workers_part_crew_balances;

use super::*;
use ck_economy_consumption::fixtures::workers_farm::Farm;
use ck_economy_world::fixtures::workers_farm::{HANDS, at, method};

fn farm_world(farm: Farm) -> (Rules, EconomyState) {
    let mut place = farm.place;
    for (index, pop) in place.pops.iter_mut().enumerate() {
        pop.id = ck_sim::pop_id(index as u64 + 1);
    }
    place.pops.truncate(2);
    for building in &mut place.buildings {
        building.employment.truncate(2);
    }
    (farm.rules, world(vec![place]))
}

fn reloaded(part: &WorkersPart) -> WorkersPart {
    WorkersPart::from_bytes(&part.to_bytes().unwrap()).unwrap()
}

/// Whole days up to the payday of 1 July, saved and read again each evening. The hands catch fish, and a curer works what is left of it.
#[test]
fn a_month_of_whole_days_keeps_the_part_within_the_store_and_the_wages() {
    let stock = [("oats", 200), ("sea_salt", 50), ("hardwood", 500)];
    let diet = [("oats", 650), ("fish", 350)];
    let mut farm = Farm::new(&diet, &["mixed_farming", "fish_curing"], &stock);
    let all_year = farm.rules.seasons["stone"].clone();
    farm.rules.seasons.insert("white_fish".into(), all_year);
    let making = method(&farm.rules, "mixed_farming");
    let mut kinds = farm.rules.buildings.iter_mut();
    let kind = kinds.find(|kind| kind.id == "farm");
    let making = &mut kind.unwrap().methods[making];
    making.producer = Some("peasant_labour".into());
    making.annual_output = BTreeMap::from([("white_fish".into(), 10_950)]);
    making.made_by.clear();
    making.byproducts.clear();
    making.weight_byproducts.clear();
    let job = Employment {
        workers: 5,
        jobs: BTreeMap::from([("peasant_labour".to_owned(), 5)]),
        ..Employment::default()
    };
    farm.place.buildings[0].employment[HANDS] = job.clone();
    farm.place.pops[HANDS].employment[0] = job;
    prepare_test_people(&mut farm.place);
    let offers = &mut farm.place.buildings[0].wage_offers;
    offers.insert("peasant_labour".into(), 100_000);
    sync_levels(&farm.rules, &mut farm.place.buildings[0]);
    let (fish, slot) = (farm.good("white_fish"), u32::try_from(HANDS).unwrap());
    let (rules, mut state) = farm_world(farm);
    let mut drew = 0;
    for day in 25..=31 {
        let (month, day) = if day > 30 { (7, day - 30) } else { (6, day) };
        run_noon_economy(&rules, &mut state, at(month, day, 12)).unwrap();
        let part = state.places[0].buildings[0].workers_part.clone();
        if month == 7 {
            // Payday took what they drew off the claim, and the month begins with the first day's make.
            assert!(!part.drawn.contains_key(&slot));
            break;
        }
        assert!(part.foods[&u32::try_from(fish).unwrap()].units > 0);
        for hour in 12..18 {
            run_trade_hour(&rules, &mut state, at(month, day, hour)).unwrap();
        }
        run_supper(&rules, &mut state, at(month, day, 18), &BTreeMap::new()).unwrap();
        let building = &state.places[0].buildings[0];
        assert!(building.workers_part.valid_for(&building.stock, 2));
        let now = building.workers_part.drawn.get(&slot).copied().unwrap_or(0);
        assert!(now >= drew);
        drew = now;
        let balances = workers_part_crew_balances(&state.places[0], 0, at(month, day, 18)).unwrap();
        assert!(balances.unwrap()[HANDS] < 1_000_000);
        validate_trade_state(&rules, &state).unwrap();
        reloaded(&building.workers_part);
        assert_eq!(reloaded(&building.workers_part), building.workers_part);
    }
    assert!(drew > 0);
}
