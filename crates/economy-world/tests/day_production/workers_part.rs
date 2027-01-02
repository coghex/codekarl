//! Whole-day workers'-part test (moved from `ck-economy` in CK-924).

use std::collections::BTreeMap;

use ck_economy::internal::testing::workers_part_crew_balances;

use super::*;

const OWNERS: usize = 0;
const HANDS: usize = 1;
const MORE_HANDS: usize = 2;

const FOODS: [&str; 6] = [
    "oats",
    "cow_milk",
    "white_fish",
    "butter",
    "buttermilk",
    "ale",
];

fn at(month: u8, day: u8, hour: u8) -> Date {
    Date {
        year: 768,
        month,
        day,
        hour,
    }
}

fn method(rules: &Rules, id: &str) -> usize {
    let farm = rules.buildings.iter().find(|kind| kind.id == "farm");
    let mut methods = farm.unwrap().methods.iter();
    methods.position(|method| method.id == id).unwrap()
}

struct Farm {
    rules: Rules,
    place: PlaceState,
}

impl Farm {
    fn new(diet: &[(&str, u16)], levels: &[&str], stock: &[(&str, u64)]) -> Self {
        let mut rules = shipped();
        flatten_pasture(&mut rules);
        enrich(&mut rules, "oats");
        for kind in ["peasant", "labourer"] {
            let diet = diet.iter().map(|&(id, share)| (id.to_owned(), share));
            rules.diet_profiles.insert(kind.into(), diet.collect());
        }
        for id in FOODS {
            let good = good(&rules, id);
            rules.goods[good].volume_ml = 1;
            rules.goods[good].pop_limit_milli = 1_000_000_000;
        }
        for kind in &mut rules.buildings {
            kind.labour_share_pm = 400;
        }
        let mut place = place(&rules, 3);
        for (pop, kind) in place
            .pops
            .iter_mut()
            .zip(["peasant", "labourer", "labourer"])
        {
            pop.kind = kind.into();
            (pop.workers, pop.dependents) = (10, 0);
        }
        (
            place.pops[MORE_HANDS].workers,
            place.pops[MORE_HANDS].dependents,
        ) = (0, 0);
        let farm = add_building(&rules, &mut place, "farm", 1);
        own(&mut place, farm, OWNERS, 1);
        let building = &mut place.buildings[farm];
        // Without an heir all who work at a farm own it.
        building.heir = Some(0);
        building.method_levels.fill(0);
        for id in levels {
            building.method_levels[method(&rules, id)] = 1;
        }
        sync_levels(&rules, building);
        for &(id, units) in stock {
            building.stock[good(&rules, id)] = units;
        }
        prepare_test_people(&mut place);
        for (index, pop) in place.pops.iter_mut().enumerate() {
            pop.id = ck_sim::pop_id(index as u64 + 1);
        }
        place.prices_milli.fill(1);
        Self { rules, place }
    }

    fn good(&self, id: &str) -> usize {
        good(&self.rules, id)
    }
}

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
