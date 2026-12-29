//! CK-762: a home keeps the fuel it needs until its own camp or bog gives again.

use super::ck762_fuel_sale_tests::{Homes, fuel_rules, held, homes, market};
use super::*;
use crate::fuel::floor::floors;
use crate::swap_tests::add_building;
use crate::{Date, FarmlandQuality};

const LENGTHS: [u8; 12] = [31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];

fn on(year: u16, month: u8, day: u8) -> Date {
    crate::fixtures::noon(year, month, day)
}

/// The rules of the fuel sales, where a home burns by the cold alone, a load of turf is as good as one of wood, and one level of a camp
/// and of a bog makes so many loads a year.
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

/// These homes on a day of `month`, before which every day of a year was as cold: ten people burn 1,000 loads a year.
fn flat(rules: &Rules, list: Homes<'_>, month: u8) -> PlaceState {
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

/// Adds one level of a camp or a bog with these owners.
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
    building.level_records = vec![crate::tests::level(
        0,
        u32::try_from(method).unwrap(),
        Some(ground),
        13,
    )]
    .into();
    building.method_levels.fill(0);
    building.method_levels[method] = 1;
    building.paused_owners = owners.iter().copied().collect();
    index
}

/// The homes' floors at a noon, and the wood that each then holds after the market.
fn noon(rules: &Rules, place: &PlaceState, date: Date) -> (Vec<u128>, Vec<u64>) {
    let (lands, qualities) = (BTreeMap::new(), BTreeMap::new());
    let floors = floors(rules, place, &FarmlandQuality::uniform(0), date).unwrap();
    let day = NoonDay::new(rules, std::slice::from_ref(place), date, &lands, &qualities);
    let alone = vec![vec![false]];
    let places = vec![place.clone()];
    let done = market(rules, places, alone, Vec::new(), false, Some(&day));
    (floors, held(rules, &done.places[0], "hardwood"))
}

/// People and the record of cold are whole numbers, so a home's need may differ from the round figure by a few hundredths of a load.
#[track_caller]
fn near(floor: u128, wanted: u128) {
    assert!(floor.abs_diff(wanted) <= 60, "{floor} is not {wanted}");
}

#[test]
fn ck762_a_home_with_a_camp_keeps_its_need_until_the_cutting() {
    let rules = rules_of(1000, 0);
    let run = |list: Homes<'_>, date: Date| {
        let mut place = flat(&rules, list, date.month);
        works(&rules, &mut place, "lumber_camp", &[(0, 1000)]);
        noon(&rules, &place, date)
    };
    let (march, sold) = run(&[(10, 680), (2, 0)], on(769, 3, 1));
    near(march[0], 671_233);
    assert_eq!(sold, [672, 8]);
    assert_eq!(run(&[(10, 671), (2, 0)], on(769, 3, 1)).1, [671, 0]);
    // In the season it counts on the cuts from the next day on. The day's own cut may already lie at home.
    let (january, sold) = run(&[(10, 350), (2, 0)], on(769, 1, 1));
    near(january[0], 340_942);
    assert_eq!(sold, [341, 9]);
    let (eve, sold) = run(&[(10, 680), (2, 0)], on(769, 2, 28));
    near(eve[0], 673_973);
    assert_eq!(sold, [674, 6]);
    // It never sells below the bar, however much is still to come.
    let (november, sold) = run(&[(10, 130), (2, 0), (1, 0)], on(768, 11, 1));
    near(november[0], 8_334);
    assert_eq!(sold, [106, 16, 8]);
}

#[test]
fn ck762_a_home_that_expects_no_fuel_keeps_its_year() {
    let october = on(768, 10, 9);
    let rules = rules_of(1500, 0);
    let place = flat(&rules, &[(10, 990), (2, 0)], 10);
    assert_eq!(
        noon(&rules, &place, october),
        (vec![1_000_000, 200_000], vec![990, 0])
    );
    // The camp belongs to a home that wants nothing here. The home that would sell has no share in it.
    let mut place = flat(&rules, &[(4, 244), (1, 0), (10, 900)], 10);
    works(&rules, &mut place, "lumber_camp", &[(2, 1000)]);
    let oats = good(&rules, "oats");
    assert!(place.pops[2].stock[oats] > 1_000_000);
    let (keeps, sold) = noon(&rules, &place, october);
    assert_eq!(keeps[..2], [400_000, 100_000]);
    assert!(keeps[2] < 100_000, "the owner may count on its camp");
    assert_eq!(sold, [244, 0, 900]);

    // Three loads a day in February and one on any other day. The record before each noon holds a common February, then a leap one.
    let uneven = |year, days: u8, held| {
        let mut place = flat(&rules, &[(1, held), (2, 0)], 10);
        place.dh_month_days[4] = days;
        let months = place.dh_month_days.iter().enumerate();
        place.dh_months = months
            .map(|(slot, days)| u64::from(*days) * if slot == 4 { 3_000 } else { 1_000 })
            .collect();
        // Two loads are worth more than this wool, so it puts them on sale first.
        place.pops[0].stock[good(&rules, "wool")] -= 89_000;
        noon(&rules, &place, on(year, 10, 9))
    };
    let (ahead, sold) = uneven(771, 28, 423);
    assert_eq!((ahead[0], sold), (421_000, vec![421, 2]));
    let (behind, sold) = uneven(772, 29, 423);
    assert_eq!((behind[0], sold), (424_000, vec![423, 0]));
}

#[test]
fn ck762_the_nearer_of_wood_and_turf_ends_the_floor() {
    let rules = rules_of(600, 400);
    let mut place = flat(&rules, &[(10, 430), (2, 0)], 3);
    works(&rules, &mut place, "lumber_camp", &[(0, 1000)]);
    works(&rules, &mut place, "farm", &[(0, 1000)]);
    let (turf, sold) = noon(&rules, &place, on(769, 3, 1));
    near(turf[0], 419_179);
    assert_eq!(sold, [420, 10]);
}

#[test]
fn ck762_co_owners_count_whole_loads_a_day() {
    let rules = rules_of(1000, 0);
    let mut place = flat(&rules, &[(10, 765), (2, 0), (10, 83)], 10);
    works(&rules, &mut place, "lumber_camp", &[(0, 500), (2, 500)]);
    let (half, sold) = noon(&rules, &place, on(768, 10, 9));
    // Eight loads a day, and half of its half to each: the other may sell its part before the evening's draw.
    near(half[0], 760_000);
    assert_eq!((half[2], sold), (half[0], vec![760, 5, 83]));

    // One load a day in November alone: the owner whose turn is last may get none.
    let mut rules = rules_of(30, 0);
    let mut season = vec![0; 12];
    season[10] = 1000;
    rules.seasons.insert("hardwood".into(), season);
    let mut place = flat(&rules, &[(10, 0), (2, 0), (4, 400)], 11);
    // The later owner has the wish and the means of the first home of the other cases.
    let [oats, wool] = ["oats", "wool"].map(|id| good(&rules, id));
    let later = &mut place.pops[2].stock;
    later[oats] = (later[oats] - 1_000_000) / 2;
    later[wool] += 90_000;
    works(&rules, &mut place, "lumber_camp", &[(0, 500), (2, 500)]);
    let (one, sold) = noon(&rules, &place, on(768, 11, 1));
    assert_eq!((one[2], sold[2]), (400_000, 400));
    // Alone it counts on the 29 loads from the next day on.
    let camp = place.buildings.last_mut().unwrap();
    camp.paused_owners = BTreeMap::from([(2, 1000)]);
    let (all, sold) = noon(&rules, &place, on(768, 11, 1));
    near(all[2], 371_000);
    assert_eq!(sold, [0, 16, 384]);
}

#[test]
fn ck762_what_the_floor_counts_on_comes_home() {
    let rules = rules_of(1000, 0);
    let [oats, wood] = ["oats", "hardwood"].map(|id| good(&rules, id));
    let mut place = flat(&rules, &[(10, 350), (2, 0)], 1);
    let camp = works(&rules, &mut place, "lumber_camp", &[(0, 1000)]);
    let new_year = on(769, 1, 1);
    let (_, sold) = noon(&rules, &place, new_year);
    assert_eq!(sold, [341, 9]);
    // From that noon on the other home has nothing to pay with, and nobody but the owner takes from the camp.
    for (pop, wood_held) in place.pops.iter_mut().zip(sold) {
        pop.stock[wood] = wood_held;
    }
    place.pops[1].stock[oats] -= 1_000_000;
    let hands = crate::Employment {
        workers: 10,
        jobs: BTreeMap::from([("fellers".to_owned(), 10)]),
        ..crate::Employment::default()
    };
    place.buildings[camp].employment[0] = hands.clone();
    place.pops[0].employment[camp] = hands;
    crate::tests::stock_fixture_upkeep(&rules, &mut place.buildings[camp]);
    let upkeep = u128::from(place.buildings[camp].stock[wood]) * 1000;
    crate::tests::prepare_test_people(&mut place);
    place.month_opening_prices_milli = place.prices_milli.clone();
    let mut state = crate::fixtures::world(vec![place]);
    crate::rehydrate_market_prices(&rules, &mut state).unwrap();
    crate::fixtures::save_fixture_prices(&mut state);
    let cold = BTreeMap::from([(state.places[0].id.clone(), 274)]);
    let days = (1..=31)
        .map(|day| (1, day))
        .chain((1..=28).map(|day| (2, day)));
    for (month, day) in days {
        crate::run_daily_economy_with_degree_hours(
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
    let march = floors(&rules, place, &FarmlandQuality::uniform(0), on(769, 3, 1)).unwrap()[0];
    let heat = fuel::fuel_holding(&rules, &place.pops[0].stock, 0).unwrap();
    // The camp's wood for its upkeep was no part of the forecast.
    assert!(heat >= march + upkeep, "{heat} is under {march}");
}

#[test]
fn ck762_the_owner_counts_what_its_store_takes_and_its_workshop_leaves() {
    // One level as shipped cuts 107 loads a day in February, and its store takes 60.
    let mut rules = rules_of(12_000, 0);
    let wood = good(&rules, "hardwood");
    rules.goods[wood].pop_limit_milli = crate::fixtures::shipped().goods[wood].pop_limit_milli;
    let mut place = flat(&rules, &[(110, 6_740), (150, 0)], 2);
    works(&rules, &mut place, "lumber_camp", &[(0, 1000)]);
    let (floor, sold) = noon(&rules, &place, on(769, 2, 1));
    // The home burns 11,000 loads a year, 8,227 of them until the end of October. From the next day on 27 days bring 60 each.
    near(floor[0], 6_607_397);
    assert_eq!(sold, [6_608, 132]);

    // A kiln that burns three loads a day.
    let mut rules = rules_of(1000, 0);
    let kiln = rules
        .buildings
        .iter_mut()
        .find(|item| item.id == "lime_kiln");
    let recipe = &mut kiln.unwrap().methods[0].recipes[0];
    recipe.extra_inputs[0].quantity.numerator = 300;
    let mut place = flat(&rules, &[(10, 520), (2, 0)], 1);
    works(&rules, &mut place, "lumber_camp", &[(0, 1000)]);
    let kiln = add_building(&rules, &mut place, "lime_kiln", 1);
    let building = &mut place.buildings[kiln];
    building.level_records = vec![crate::tests::level(0, 0, None, 13)].into();
    building.paused_owners = BTreeMap::from([(0, 1000)]);
    let (floor, sold) = noon(&rules, &place, on(769, 1, 1));
    near(floor[0], 514_942);
    assert_eq!(sold, [515, 5]);
    // The barrels for its ten measures of lime a day are made of a fourth load.
    let kiln = rules
        .buildings
        .iter_mut()
        .find(|item| item.id == "lime_kiln");
    let barrels = crate::ProductionRatio {
        numerator: 1,
        denominator: 10,
    };
    let method = &mut kiln.unwrap().methods[0];
    method.containers_per_output = BTreeMap::from([("lime".to_owned(), barrels)]);
    let (floor, sold) = noon(&rules, &place, on(769, 1, 1));
    near(floor[0], 572_942);
    assert_eq!(sold, [520, 0]);

    // Salt pans on the farm that cuts the turf burn a load a day of it in their season, before the owner draws.
    let mut rules = rules_of(0, 400);
    let farm = rules.buildings.iter_mut().find(|item| item.id == "farm");
    let methods = &mut farm.unwrap().methods;
    let pans = methods.iter().position(|item| item.id == "salt_boiling");
    let pans = pans.unwrap();
    methods[pans].recipes[0].input_units = 25;
    methods[pans].recipes[0].input_denominator = 1;
    let mut place = flat(&rules, &[(10, 700), (2, 0)], 3);
    let farm = works(&rules, &mut place, "farm", &[(0, 1000)]);
    near(noon(&rules, &place, on(769, 3, 1)).0[0], 600_000);
    let building = &mut place.buildings[farm];
    building.levels = 2;
    building.method_levels[pans] = 1;
    let pans = crate::tests::level(1, u32::try_from(pans).unwrap(), None, 13);
    building.level_records.push(pans);
    near(noon(&rules, &place, on(769, 3, 1)).0[0], 661_000);
}
