//! Whole-day fuel-floor test (moved from `ck-economy` in CK-924).

use ck_economy_consumption::fixtures::settle_the_rest;
use std::collections::BTreeMap;

use ck_economy_consumption::internal::testing::fuel_floors;
use ck_economy_market::internal::testing::run_lone_group_market;

use super::*;

const LENGTHS: [u8; 12] = [31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];

fn on(year: u16, month: u8, day: u8) -> Date {
    noon(year, month, day)
}

fn fuel_rules() -> Rules {
    let mut rules = rules();
    rules.fuel_near_pm = 83;
    for item in &mut rules.goods {
        (item.volume_ml, item.weight_g) = (0, 1);
    }
    let [oats, peat] = ["oats", "peat"].map(|id| good(&rules, id));
    rules.goods[oats].kcal /= 1000;
    rules.goods[peat].base_price = 8;
    for kind in &mut rules.pop_types {
        kind.fuel_need_milli_day = 1000;
    }
    let farm = rules.buildings.iter_mut().find(|item| item.id == "farm");
    let farm = farm.unwrap();
    (
        farm.market_capacity_ml_per_unit,
        farm.market_capacity_g_per_unit,
    ) = (1_000_000_000, 1_000_000_000);
    rules
}

fn homes(rules: &Rules, homes: &[(u64, u64)]) -> PlaceState {
    let mut place = place(rules, 1);
    place.dh_month_days = vec![9, 9, 9, 9, 8, 8, 8, 8, 8, 8, 8, 8];
    place.pops = vec![place.pops[0].clone(); homes.len()];
    for (pop, &(people, _)) in homes.iter().enumerate() {
        let mut one = place.clone();
        small(&mut one, people);
        place.pops[pop] = one.pops.swap_remove(pop);
    }
    settle_the_rest(rules, &mut place, &["hardwood"]);
    for (pop, &(_, hardwood)) in homes.iter().enumerate() {
        for item in 0..rules.goods.len() {
            if rules.goods[item].category_supplied("fuel", 1) > 0 {
                place.pops[pop].stock[item] = 0;
            }
        }
        place.pops[pop].consumption.hearth_milli = 0;
        place.pops[pop].stock[good(rules, "hardwood")] = hardwood;
        if pop > 0 {
            place.pops[pop].stock[good(rules, "oats")] += 1_000_000;
        }
    }
    let oats = &mut place.pops[0].stock[good(rules, "oats")];
    *oats /= 2;
    let wool = good(rules, "wool");
    place.pops[0].stock[wool] += 90_000;
    place.prices_milli[wool] = 1;
    for (id, price) in [("hardwood", 10), ("oats", 1)] {
        set_price(rules, &mut place, id, price);
    }
    let pool = add_building(rules, &mut place, "farm", 1);
    place.buildings[pool].levels = 0;
    place
}

fn rules_of(camp: u64, bog: u64) -> Rules {
    let mut rules = fuel_rules();
    for kind in &mut rules.pop_types {
        (
            kind.fuel_need_milli_day,
            kind.fuel_heat_micro_per_degree_day,
        ) = (0, 240_000);
    }
    let peat = good(&rules, "peat");
    rules.goods[peat].supplies.insert("fuel".into(), 1000);
    for (kind, method, made, loads) in [
        ("lumber_camp", "woodcutting", "hardwood", camp),
        ("farm", "turf_cutting", "peat", bog),
    ] {
        let kind = rules.buildings.iter_mut().find(|item| item.id == kind);
        let methods = &mut kind.unwrap().methods;
        let method = methods.iter_mut().find(|item| item.id == method).unwrap();
        method.annual_output = BTreeMap::from([(made.to_owned(), loads)]);
    }
    rules.seasons.insert(
        "hardwood".into(),
        vec![250, 250, 0, 0, 0, 0, 0, 0, 0, 0, 250, 250],
    );
    rules
        .seasons
        .insert("peat".into(), vec![0, 0, 0, 0, 0, 0, 0, 500, 500, 0, 0, 0]);
    rules
}

fn flat(rules: &Rules, list: &[(u64, u64)], month: u8) -> PlaceState {
    let mut place = homes(rules, list);
    let months = (0..12).map(|slot| (usize::from(month) - 1 + slot) % 12);
    place.dh_month_days = months.map(|month| LENGTHS[month]).collect();
    let mut gone = 0;
    let mut until = |days: u64| {
        gone += days;
        (gone * 100_000).div_ceil(365)
    };
    let ends: Vec<_> = place
        .dh_month_days
        .iter()
        .map(|days| until(u64::from(*days)))
        .collect();
    let starts = std::iter::once(&0).chain(&ends);
    place.dh_months = ends
        .iter()
        .zip(starts)
        .map(|(end, start)| end - start)
        .collect();
    place
}

fn works(rules: &Rules, place: &mut PlaceState, kind: &str, owners: &[(u32, u64)]) -> usize {
    let index = add_building(rules, place, kind, 1);
    let (method, ground) = match kind {
        "farm" => ("turf_cutting", "bog"),
        _ => ("woodcutting", "forest"),
    };
    let kind = rules.buildings.iter().find(|item| item.id == kind).unwrap();
    let methods = kind.methods.iter().position(|item| item.id == method);
    let method = methods.unwrap();
    let building = &mut place.buildings[index];
    building.level_records =
        vec![level(0, u32::try_from(method).unwrap(), Some(ground), 13)].into();
    building.method_levels.fill(0);
    building.method_levels[method] = 1;
    building.paused_owners = owners.iter().copied().collect();
    index
}

fn noon_pass(rules: &Rules, place: &PlaceState, date: Date) -> (Vec<u128>, Vec<u64>) {
    let floors = fuel_floors(rules, place, &FarmlandQuality::uniform(0), date).unwrap();
    let done = run_lone_group_market(rules, place.clone(), false, Some(date)).unwrap();
    let hardwood = good(rules, "hardwood");
    let held = done.pops.iter().map(|pop| pop.stock[hardwood]).collect();
    (floors, held)
}

#[test]
fn ck762_what_the_floor_counts_on_comes_home() {
    let rules = rules_of(1000, 0);
    let [oats, wood] = ["oats", "hardwood"].map(|id| good(&rules, id));
    let mut place = flat(&rules, &[(10, 350), (2, 0)], 1);
    let camp = works(&rules, &mut place, "lumber_camp", &[(0, 1000)]);
    let new_year = on(769, 1, 1);
    let (_, sold) = noon_pass(&rules, &place, new_year);
    assert_eq!(sold, [341, 9]);
    // From that noon on the other home has nothing to pay with, and nobody but the owner takes from the camp.
    for (pop, wood_held) in place.pops.iter_mut().zip(sold) {
        pop.stock[wood] = wood_held;
    }
    place.pops[1].stock[oats] -= 1_000_000;
    let hands = Employment {
        workers: 10,
        jobs: BTreeMap::from([("fellers".to_owned(), 10)]),
        ..Employment::default()
    };
    place.buildings[camp].employment[0] = hands.clone();
    place.pops[0].employment[camp] = hands;
    stock_fixture_upkeep(&rules, &mut place.buildings[camp]);
    let upkeep = u128::from(place.buildings[camp].stock[wood]) * 1000;
    prepare_test_people(&mut place);
    place.month_opening_prices_milli = place.prices_milli.clone();
    let mut state = world(vec![place]);
    rehydrate_market_prices(&rules, &mut state).unwrap();
    save_fixture_prices(&mut state);
    let cold = BTreeMap::from([(state.places[0].id.clone(), 274)]);
    let days = (1..=31)
        .map(|day| (1, day))
        .chain((1..=28).map(|day| (2, day)));
    for (month, day) in days {
        run_daily_economy_with_degree_hours(
            &rules,
            &mut state,
            on(769, month, day),
            &BTreeMap::new(),
            &BTreeMap::new(),
            &BTreeMap::new(),
            &BTreeMap::new(),
            &BTreeMap::new(),
            &BTreeMap::new(),
            &cold,
        )
        .unwrap();
    }
    let place = &state.places[0];
    let march = fuel_floors(&rules, place, &FarmlandQuality::uniform(0), on(769, 3, 1)).unwrap()[0];
    let heat = fuel::fuel_holding(&rules, &place.pops[0].stock, 0).unwrap();
    // The camp's wood for its upkeep was no part of the forecast.
    assert!(heat >= march + upkeep, "{heat} is under {march}");
}
