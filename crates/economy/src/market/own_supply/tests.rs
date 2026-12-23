//! CK-658: owners supply their own buildings, and a workshop keeps a month of materials.

use super::*;
use crate::fixtures::{PEASANT, THIRD, good, settle_the_rest, world};
use crate::swap_tests::add_building;

const DATE: ck_sim::Date = ck_sim::Date {
    year: 768,
    month: 10,
    day: 9,
    hour: 12,
};

/// A one-level workshop nobody works in.
fn wright(rules: &Rules, place: &mut PlaceState) -> usize {
    let building =
        crate::craft_workshop(rules, place.pops.len(), "wright", 1, Some("gaelic".into())).unwrap();
    place.buildings.push(building);
    for pop in &mut place.pops {
        pop.employment.push(crate::Employment::default());
    }
    place.buildings.len() - 1
}

fn owned(rules: &Rules, place: &mut PlaceState, kind: &str, units: u32, pop: usize) -> usize {
    let building = if kind == "wright" {
        wright(rules, place)
    } else {
        add_building(rules, place, kind, units)
    };
    place.buildings[building].opening_owner = Some(u32::try_from(pop).unwrap());
    building
}

fn want(rules: &Rules, place: &PlaceState, building: usize, good: usize) -> u64 {
    let mut view = place.clone();
    crate::budget::building_plan(rules, place, &mut view, building, &place.prices_milli)
        .unwrap()
        .unwrap()
        .wants[good]
}

/// Stocks a building so that it still wants exactly `units`.
fn wanting(rules: &Rules, place: &mut PlaceState, building: usize, good: usize, units: u64) {
    place.buildings[building].stock[good] = want(rules, place, building, good) - units;
    assert_eq!(want(rules, place, building, good), units);
}

fn total(place: &PlaceState, good: usize) -> u64 {
    let homes = place.pops.iter().map(|pop| pop.stock[good]);
    let buildings = place.buildings.iter().map(|building| building.stock[good]);
    homes.chain(buildings).sum()
}

fn step(rules: &Rules, place: &mut PlaceState) -> BuildingParts {
    let prices = place.prices_milli.clone();
    supply_own_buildings(rules, place, &prices, &PlaceEstateLocks::default()).unwrap()
}

fn day(rules: &Rules, place: PlaceState) -> PlaceState {
    let mut state = world(vec![place]);
    crate::run_daily_economy(rules, &mut state, DATE).unwrap();
    state.places.remove(0)
}

#[test]
fn ck658_a_household_fills_its_farm_and_its_wright_before_the_market() {
    let rules = crate::fixtures::rules();
    let (beam, wood) = (good(&rules, "hewn_timber_hard"), good(&rules, "hardwood"));
    let mut place = crate::fixtures::place(&rules, 1);
    settle_the_rest(&rules, &mut place, &[]);
    let farm = owned(&rules, &mut place, "farm", 100, PEASANT);
    let camp = owned(&rules, &mut place, "lumber_camp", 10, PEASANT);
    let shop = owned(&rules, &mut place, "wright", 1, PEASANT);
    wanting(&rules, &mut place, farm, beam, 8);
    wanting(&rules, &mut place, camp, beam, 0);
    wanting(&rules, &mut place, shop, beam, 0);
    let farm_beams = place.buildings[farm].stock[beam];
    let shop_beams = place.buildings[shop].stock[beam];
    place.buildings[shop].stock[beam] += 5;
    place.buildings[camp].stock[wood] = 2000;

    let mut noon = place.clone();
    step(&rules, &mut noon);
    for item in 0..rules.goods.len() {
        assert_eq!(total(&noon, item), total(&place, item));
    }
    assert_eq!(noon.buildings[farm].stock[beam], farm_beams + 5);
    let gained = |place: &PlaceState| place.buildings[shop].earnings.figures().0;
    let worth = i64::try_from(5 * place.prices_milli[beam]).unwrap();
    assert_eq!(gained(&noon) - gained(&place), worth);
    assert_eq!(want(&rules, &noon, farm, beam), 3);
    assert_eq!(noon.buildings[shop].stock[wood], 750);

    let evening = day(&rules, place);
    assert_eq!(evening.buildings[farm].stock[beam], farm_beams + 5);
    assert_eq!(evening.buildings[shop].stock[beam], shop_beams);
    assert_eq!(evening.buildings[shop].stock[wood], 750);
}

#[test]
fn ck658_an_owner_never_sends_another_owners_part() {
    let rules = crate::fixtures::rules();
    let beam = good(&rules, "hewn_timber_hard");
    let mut place = crate::fixtures::place(&rules, 3);
    settle_the_rest(&rules, &mut place, &[]);
    let farms = [(); 2].map(|()| owned(&rules, &mut place, "farm", 100, PEASANT));
    let shop = wright(&rules, &mut place);
    for pop in [PEASANT, THIRD] {
        let job = crate::Employment {
            workers: 1,
            jobs: std::collections::BTreeMap::from([("wrights".to_owned(), 1)]),
            ..crate::Employment::default()
        };
        place.buildings[shop].employment[pop] = job.clone();
        place.pops[pop].employment[shop] = job;
    }
    for farm in farms {
        // A farm at work sets its upkeep aside, so none of its own beams are spare.
        place.buildings[farm].level_records = place.buildings[shop].level_records.clone();
        wanting(&rules, &mut place, farm, beam, 4);
    }
    wanting(&rules, &mut place, shop, beam, 0);
    place.buildings[shop].stock[beam] += 10;
    let before = farms.map(|farm| place.buildings[farm].stock[beam]);

    let parts = step(&rules, &mut place);
    let sent = [0, 1].map(|at| place.buildings[farms[at]].stock[beam] - before[at]);
    assert_eq!(sent, [4, 1]);
    let prices = place.prices_milli.clone();
    let market = crate::market::PlaceDay::new_with_locks(
        &rules,
        &place,
        &prices,
        Vec::new(),
        None,
        PlaceEstateLocks::default(),
        Some(parts),
    )
    .unwrap();
    let left = |pop: usize| -> u128 {
        let parts = market.parts.spare.iter();
        parts.map(|building| building[pop][beam]).sum()
    };
    assert_eq!((left(PEASANT), left(THIRD)), (0, 5));
}

#[test]
fn ck658_two_stores_of_one_owner_keep_their_own_upkeep_goods() {
    let rules = crate::fixtures::rules();
    let beam = good(&rules, "hewn_timber_hard");
    let mut place = crate::fixtures::place(&rules, 1);
    settle_the_rest(&rules, &mut place, &[]);
    let stores = [(); 2].map(|()| owned(&rules, &mut place, "barn", 20, PEASANT));
    let full = want(&rules, &place, stores[0], beam);
    // Both short by two: nothing moves. When the second has three more than its upkeep, the first gets the two it lacks.
    for (second, expected) in [
        (full - 2, [full - 2, full - 2]),
        (full + 3, [full, full + 1]),
    ] {
        place.buildings[stores[0]].stock[beam] = full - 2;
        place.buildings[stores[1]].stock[beam] = second;
        let mut noon = place.clone();
        step(&rules, &mut noon);
        assert_eq!(
            stores.map(|store| noon.buildings[store].stock[beam]),
            expected
        );
    }
}

#[test]
fn ck658_wood_that_serves_a_workshops_repairs_does_not_count_for_its_month() {
    let rules = crate::fixtures::rules();
    let wood = good(&rules, "hardwood");
    let mut place = crate::fixtures::place(&rules, 1);
    settle_the_rest(&rules, &mut place, &[]);
    // Dear brushwood, so that the walls ask for the wood the wright works with.
    place.prices_milli[wood] = 5000;
    place.prices_milli[good(&rules, "brushwood")] = 10_000;
    let camp = owned(&rules, &mut place, "lumber_camp", 10, PEASANT);
    let shop = owned(&rules, &mut place, "wright", 1, PEASANT);
    place.buildings[shop].form = crate::BuildingForm::WattleClay;
    place.buildings[camp].stock[wood] = 2000;
    // One load for a year of upkeep and 750 for 30 days of work.
    for held in [0, 1, 750, 751] {
        place.buildings[shop].stock[wood] = held;
        let mut noon = place.clone();
        step(&rules, &mut noon);
        assert_eq!(noon.buildings[shop].stock[wood], 751, "{held} loads held");
        assert_eq!(noon.buildings[camp].stock[wood], 2000 - (751 - held));
        assert!(want(&rules, &noon, shop, wood) > 0);
    }
}

#[test]
fn ck658_firewood_stays_home_and_a_workshop_keeps_its_month_until_the_home_is_short() {
    let rules = crate::fixtures::rules();
    let (wood, brush) = (good(&rules, "hardwood"), good(&rules, "brushwood"));
    for (days_at_home, at_the_wright) in [(40, 1000), (10, 750)] {
        let mut place = crate::fixtures::place(&rules, 1);
        place.dh_months = vec![2000; 12];
        settle_the_rest(&rules, &mut place, &["hardwood"]);
        // Dear brushwood, so that the farm's repairs ask for the wood a hearth burns.
        place.prices_milli[wood] = 5000;
        place.prices_milli[brush] = 10_000;
        let farm = owned(&rules, &mut place, "farm", 100, PEASANT);
        let shop = owned(&rules, &mut place, "wright", 1, PEASANT);
        let year = crate::fuel::fuel_year_target(&rules, &place, &place.pops[PEASANT]).unwrap();
        let comfort = 100;
        assert!(
            crate::fuel::comfort_target(&rules, &place, &place.pops[PEASANT]).unwrap()
                > u128::from(comfort) * 1000
        );
        let at_home = u64::try_from(year * days_at_home / 365_000).unwrap();
        place.pops[PEASANT].stock[wood] = at_home + comfort;
        place.pops[PEASANT].consumption.comfort_milli = comfort * 1000;
        place.buildings[shop].stock[wood] = at_the_wright;
        assert!(want(&rules, &place, farm, wood) > 0);

        let mut noon = place.clone();
        step(&rules, &mut noon);
        assert_eq!(noon.pops[PEASANT].stock[wood], at_home + comfort);
        assert_eq!(noon.buildings[farm].stock[wood], 0);

        let near = year * u128::from(rules.fuel_near_pm) / 1000;
        let short = near.saturating_sub(u128::from(at_home) * 1000);
        let evening = day(&rules, place);
        assert_eq!(evening.buildings[farm].stock[wood], 0);
        assert!(want(&rules, &evening, farm, wood) > 0);
        assert_eq!(short == 0, days_at_home == 40);
        assert_eq!(
            u128::from(evening.buildings[shop].stock[wood]),
            750 - short.div_ceil(1000)
        );
    }
}
