//! Whole-day own-supply and workshop-keeping tests (moved from `ck-economy` in CK-924).

use ck_economy_consumption::fixtures::{settle_the_rest, spare};
use std::collections::BTreeMap;

use super::*;

struct Shops {
    rules: Rules,
    place: PlaceState,
    coal: usize,
    pile: usize,
    bloomery: usize,
    smithy: usize,
}

struct KeptParts {
    spare: Vec<Vec<Vec<u128>>>,
    cover: BTreeMap<(usize, usize), u128>,
}

fn step(rules: &Rules, place: &mut PlaceState) -> KeptParts {
    let locks = contracts::PlaceEstateLocks::default();
    let prices = place.prices_milli.clone();
    let (spare, cover) = ck_economy_market::internal::testing::supply_own_buildings_parts(
        rules, place, &prices, &locks, None, None,
    )
    .unwrap();
    KeptParts { spare, cover }
}

fn offered(parts: &KeptParts, good: usize) -> Vec<u128> {
    let pops = parts.spare[0].len();
    let part = |pop: usize| parts.spare.iter().map(|building| building[pop][good]).sum();
    (0..pops).map(part).collect()
}

const DATE: Date = Date {
    year: 768,
    month: 10,
    day: 9,
    hour: 12,
};

/// A one-level workshop nobody works in.
fn wright(rules: &Rules, place: &mut PlaceState) -> usize {
    let building =
        craft_workshop(rules, place.pops.len(), "wright", 1, Some("gaelic".into())).unwrap();
    place.buildings.push(building);
    for pop in &mut place.pops {
        pop.employment.push(Employment::default());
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
    ck_economy_production::internal::testing::building_plan(
        rules,
        place,
        &mut view,
        building,
        &place.prices_milli,
    )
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

fn day(rules: &Rules, place: PlaceState) -> PlaceState {
    let mut state = world(vec![place]);
    run_daily_economy(rules, &mut state, DATE).unwrap();
    state.places.remove(0)
}

/// A one-level workshop of a household that lacks nothing for its repairs or a year's work.
fn full_shop(rules: &Rules, place: &mut PlaceState, kind: &str, pop: Option<usize>) -> usize {
    let mut building =
        craft_workshop(rules, place.pops.len(), kind, 1, Some("gaelic".into())).unwrap();
    building.opening_owner = pop.map(|pop| u32::try_from(pop).unwrap());
    place.buildings.push(building);
    for pop in &mut place.pops {
        pop.employment.push(Employment::default());
    }
    let shop = place.buildings.len() - 1;
    fill(rules, place, shop);
    shop
}

fn fill(rules: &Rules, place: &mut PlaceState, building: usize) {
    for _ in 0..8 {
        for good in 0..rules.goods.len() {
            place.buildings[building].stock[good] += want(rules, place, building, good);
        }
    }
}

/// What a workshop's repairs and month still take of a good.
fn month_room(rules: &Rules, place: &PlaceState, building: usize, good: usize) -> u64 {
    let mut view = place.clone();
    let prices = &place.prices_milli;
    let plan = ck_economy_production::internal::testing::building_plan(
        rules, place, &mut view, building, prices,
    )
    .unwrap()
    .unwrap();
    let limits = ck_economy_market::internal::testing::OwnSupplyLimits::new(
        rules,
        place,
        &view,
        building,
        prices,
        &plan.wants,
    )
    .unwrap();
    limits.room(good).unwrap()
}

/// Stocks a workshop so that its month lacks exactly `units` of a good, and returns what it holds then.
fn lacking(rules: &Rules, place: &mut PlaceState, building: usize, good: usize, units: u64) -> u64 {
    place.buildings[building].stock[good] = 0;
    let month = month_room(rules, place, building, good);
    place.buildings[building].stock[good] = month - units;
    assert_eq!(month_room(rules, place, building, good), units);
    assert!(want(rules, place, building, good) > units);
    month - units
}

/// A household's pile with 784 sacks, and its bloomery and smithy with a month of materials each.
fn shops(pops: usize) -> Shops {
    let rules = rules();
    let [coal, bars] = ["charcoal", "wrought_iron"].map(|id| good(&rules, id));
    let mut place = place(&rules, pops);
    settle_the_rest(&rules, &mut place, &[]);
    let [pile, bloomery, smithy] = ["charcoal_pile", "bloomery", "smithy"]
        .map(|kind| full_shop(&rules, &mut place, kind, Some(PEASANT)));
    place.buildings[pile].stock[coal] = 784;
    for shop in [bloomery, smithy] {
        lacking(&rules, &mut place, shop, coal, 0);
    }
    lacking(&rules, &mut place, smithy, bars, 0);
    Shops {
        rules,
        place,
        coal,
        pile,
        bloomery,
        smithy,
    }
}

/// What a workshop orders, by good.
fn orders(rules: &Rules, place: &PlaceState, shop: usize) -> BTreeMap<usize, u128> {
    let (funded, _) = ck_economy_market::internal::testing::orders_with_views(
        rules,
        place,
        place,
        &place.prices_milli,
        None,
        None,
    )
    .unwrap();
    funded
        .into_iter()
        .flatten()
        .filter_map(|row| match row.destination {
            ck_economy_market::internal::budget::Destination::BuildingInput { building, good }
                if building == shop =>
            {
                Some((good, row.units))
            }
            _ => None,
        })
        .collect()
}

#[test]
fn ck658_a_household_fills_its_farm_and_its_wright_before_the_market() {
    let rules = rules();
    let (beam, wood) = (good(&rules, "hewn_timber_hard"), good(&rules, "hardwood"));
    let mut place = place(&rules, 1);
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
    let gained = |place: &PlaceState| place.buildings[shop].earnings.test_running();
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
fn ck658_firewood_stays_home_and_a_workshop_keeps_its_month_until_the_home_is_short() {
    let rules = rules();
    let (wood, brush) = (good(&rules, "hardwood"), good(&rules, "brushwood"));
    for (days_at_home, at_the_wright) in [(40, 1000), (10, 750)] {
        let mut place = place(&rules, 1);
        place.dh_months = vec![2000; 12];
        settle_the_rest(&rules, &mut place, &["hardwood"]);
        // Dear brushwood, so that the farm's repairs ask for the wood a hearth burns.
        place.prices_milli[wood] = 5000;
        place.prices_milli[brush] = 10_000;
        let farm = owned(&rules, &mut place, "farm", 100, PEASANT);
        let shop = owned(&rules, &mut place, "wright", 1, PEASANT);
        let year = fuel::fuel_year_target(&rules, &place, &place.pops[PEASANT]).unwrap();
        let comfort = 100;
        assert!(
            fuel::comfort_target(&rules, &place, &place.pops[PEASANT]).unwrap()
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

#[test]
fn at_noon_own_supply_comes_first_and_a_neighbour_gets_none_of_the_kept_sacks() {
    let Shops {
        mut rules,
        mut place,
        coal,
        pile,
        bloomery,
        smithy,
    } = shops(3);
    let neighbour = full_shop(&rules, &mut place, "smithy", Some(THIRD));
    lacking(&rules, &mut place, neighbour, coal, 0);
    place.buildings[neighbour].stock[coal] = 0;
    // The neighbour has herbs to pay with, and the pile's household lacks as many.
    spare(&rules, &mut place, THIRD, "herbs", 40);
    ck_economy_consumption::fixtures::want(&rules, &mut place, PEASANT, "herbs", 40);
    capacity(&mut rules, &mut place, PEASANT, 100_000_000);
    let held = lacking(&rules, &mut place, bloomery, coal, 6);
    assert!(orders(&rules, &place, neighbour)[&coal] > 0);

    let mut noon = place.clone();
    let kept = step(&rules, &mut noon);
    assert_eq!(noon.buildings[bloomery].stock[coal], held + 6);
    // Nobody has a part, so neither the exchange nor a visiting trader finds a sack.
    assert_eq!(offered(&kept, coal), [0, 0, 0]);
    let covered = [bloomery, smithy].map(|shop| kept.cover.get(&(shop, coal)).copied());
    assert_eq!(covered.into_iter().flatten().sum::<u128>(), 784 - 6);

    let evening = day(&rules, place.clone());
    assert_eq!(evening.buildings[neighbour].stock[coal], 0);
    assert_eq!(evening.buildings[pile].stock[coal], 784 - 6);
    // Without workshops of its own the pile's household sells to the neighbour.
    for shop in [bloomery, smithy] {
        place.buildings[shop].opening_owner = Some(1);
    }
    let evening = day(&rules, place);
    assert!(evening.buildings[neighbour].stock[coal] > 0);
}
