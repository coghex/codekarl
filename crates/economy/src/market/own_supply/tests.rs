//! CK-658: owners supply their own buildings, and a workshop keeps a month of materials.

use super::*;
use crate::fixtures::{PEASANT, THIRD, good, settle_the_rest, world};
use crate::swap_tests::add_building;

mod barn;
mod grain;
mod kept;
mod recipes;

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
    supply_own_buildings(
        rules,
        place,
        &prices,
        &PlaceEstateLocks::default(),
        None,
        None,
    )
    .unwrap()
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
            jobs: BTreeMap::from([("wrights".to_owned(), 1)]),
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

/// A one-level workshop of a household that lacks nothing for its repairs or a year's work.
fn full_shop(rules: &Rules, place: &mut PlaceState, kind: &str, pop: Option<usize>) -> usize {
    let mut building =
        crate::craft_workshop(rules, place.pops.len(), kind, 1, Some("gaelic".into())).unwrap();
    building.opening_owner = pop.map(|pop| u32::try_from(pop).unwrap());
    place.buildings.push(building);
    for pop in &mut place.pops {
        pop.employment.push(crate::Employment::default());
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
    let plan = crate::budget::building_plan(rules, place, &mut view, building, prices);
    let wants = plan.unwrap().unwrap().wants;
    let limits = Limits::new(rules, place, &view, building, prices, &wants).unwrap();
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

/// Gives a workshop to two households, one worker each.
fn shared(place: &mut PlaceState, building: usize, job: &str, pops: [usize; 2]) {
    for pop in pops {
        let job = crate::Employment {
            workers: 1,
            jobs: BTreeMap::from([(job.to_owned(), 1)]),
            ..crate::Employment::default()
        };
        place.buildings[building].employment[pop] = job.clone();
        place.pops[pop].employment[building] = job;
    }
}

/// Room for `units` more of a good in a store, the rest of it held for the day's own work.
fn leave_room(rules: &Rules, place: &mut PlaceState, building: usize, good: usize, units: u64) {
    let building = &mut place.buildings[building];
    let room = crate::stock_receipts::receipt_room(rules, building, good).unwrap();
    let held = room - units;
    let key = u32::try_from(good).unwrap();
    building.recipe_state.held_room.insert(key, held);
    assert_eq!(
        crate::stock_receipts::receipt_room(rules, building, good).unwrap(),
        units
    );
}

#[test]
fn ck687_a_workshop_takes_a_month_from_its_owners_other_workshops() {
    let rules = crate::fixtures::rules();
    let [coal, bars] = ["charcoal", "wrought_iron"].map(|id| good(&rules, id));
    let mut place = crate::fixtures::place(&rules, 1);
    settle_the_rest(&rules, &mut place, &[]);
    let pile = full_shop(&rules, &mut place, "charcoal_pile", Some(PEASANT));
    let bloomery = full_shop(&rules, &mut place, "bloomery", Some(PEASANT));
    let smithy = full_shop(&rules, &mut place, "smithy", Some(PEASANT));
    place.buildings[pile].stock[coal] = 976;
    let at_bloomery = lacking(&rules, &mut place, bloomery, coal, 6);
    let at_smithy = lacking(&rules, &mut place, smithy, coal, 3);
    let bars_held = lacking(&rules, &mut place, smithy, bars, 5);
    place.buildings[bloomery].stock[bars] = 400;
    let sold = |place: &PlaceState, shop: usize| place.buildings[shop].earnings.figures().0;
    let before = [pile, bloomery].map(|shop| sold(&place, shop));

    step(&rules, &mut place);
    let stock = |place: &PlaceState, shop: usize, good| place.buildings[shop].stock[good];
    assert_eq!(stock(&place, bloomery, coal), at_bloomery + 6);
    assert_eq!(stock(&place, smithy, coal), at_smithy + 3);
    assert_eq!(stock(&place, pile, coal), 976 - 9);
    assert_eq!(stock(&place, smithy, bars), bars_held + 5);
    assert_eq!(stock(&place, bloomery, bars), 395);
    for (at, (shop, units, good)) in [(pile, 9, coal), (bloomery, 5, bars)]
        .into_iter()
        .enumerate()
    {
        let worth = i64::try_from(units * place.prices_milli[good]).unwrap();
        assert_eq!(sold(&place, shop) - before[at], worth);
    }

    // With full months nothing moves, though both want a year.
    assert!(want(&rules, &place, bloomery, coal) > 0 && want(&rules, &place, smithy, bars) > 0);
    let full = place.clone();
    step(&rules, &mut place);
    for shop in [pile, bloomery, smithy] {
        assert_eq!(place.buildings[shop].stock, full.buildings[shop].stock);
    }
}

#[test]
fn ck687_a_short_pile_is_shared_by_what_each_lacks() {
    let rules = crate::fixtures::rules();
    let coal = good(&rules, "charcoal");
    for kinds in [["bloomery", "smithy"], ["smithy", "bloomery"]] {
        let mut place = crate::fixtures::place(&rules, 1);
        settle_the_rest(&rules, &mut place, &[]);
        let shops = kinds.map(|kind| full_shop(&rules, &mut place, kind, Some(PEASANT)));
        let pile = full_shop(&rules, &mut place, "charcoal_pile", Some(PEASANT));
        place.buildings[pile].stock[coal] = 7;
        let held = [0, 1].map(|at| {
            let lacks = if kinds[at] == "bloomery" { 6 } else { 3 };
            lacking(&rules, &mut place, shops[at], coal, lacks)
        });
        step(&rules, &mut place);
        let got = [0, 1].map(|at| place.buildings[shops[at]].stock[coal] - held[at]);
        let expected = if kinds[0] == "bloomery" {
            [5, 2]
        } else {
            [2, 5]
        };
        assert_eq!(got, expected);
        assert_eq!(place.buildings[pile].stock[coal], 0);
    }
}

#[test]
fn ck687_a_share_that_a_store_cannot_take_goes_to_the_other_workshop() {
    let rules = crate::fixtures::rules();
    let bars = good(&rules, "wrought_iron");
    for (space, expected) in [(0, [0, 3]), (1, [1, 2])] {
        let mut place = crate::fixtures::place(&rules, 1);
        settle_the_rest(&rules, &mut place, &[]);
        let bloomery = full_shop(&rules, &mut place, "bloomery", Some(PEASANT));
        let smithies = [(); 2].map(|()| full_shop(&rules, &mut place, "smithy", Some(PEASANT)));
        place.buildings[bloomery].stock[bars] = 3;
        let held = [(0, 6), (1, 3)]
            .map(|(at, lacks)| lacking(&rules, &mut place, smithies[at], bars, lacks));
        leave_room(&rules, &mut place, smithies[0], bars, space);
        let before = place.buildings[bloomery].earnings.figures().0;

        step(&rules, &mut place);
        let got = [0, 1].map(|at| place.buildings[smithies[at]].stock[bars] - held[at]);
        assert_eq!(got, expected);
        assert_eq!(place.buildings[bloomery].stock[bars], 0);
        let worth = i64::try_from(3 * place.prices_milli[bars]).unwrap();
        assert_eq!(
            place.buildings[bloomery].earnings.figures().0 - before,
            worth
        );
    }
}

#[test]
fn ck687_each_owner_shares_its_own_part() {
    let rules = crate::fixtures::rules();
    let coal = good(&rules, "charcoal");
    let mut place = crate::fixtures::place(&rules, 3);
    settle_the_rest(&rules, &mut place, &[]);
    let pile = full_shop(&rules, &mut place, "charcoal_pile", None);
    let bloomery = full_shop(&rules, &mut place, "bloomery", None);
    let smithy = full_shop(&rules, &mut place, "smithy", Some(THIRD));
    shared(&mut place, pile, "colliers", [PEASANT, THIRD]);
    shared(&mut place, bloomery, "smelters", [PEASANT, THIRD]);
    place.buildings[pile].stock[coal] = 8;
    let at_bloomery = lacking(&rules, &mut place, bloomery, coal, 6);
    let at_smithy = lacking(&rules, &mut place, smithy, coal, 3);

    // The first household's four go to the bloomery; the other's four are dealt over what it lacks still, two, and three.
    step(&rules, &mut place);
    assert_eq!(place.buildings[bloomery].stock[coal], at_bloomery + 6);
    assert_eq!(place.buildings[smithy].stock[coal], at_smithy + 2);
    assert_eq!(place.buildings[pile].stock[coal], 0);
}

#[test]
fn ck687_the_rest_of_own_supply_fills_only_what_is_still_open() {
    let mut rules = crate::fixtures::rules();
    let [wood, beam, tools] =
        ["hardwood", "hewn_timber_hard", "iron_tools"].map(|id| good(&rules, id));
    // Beams serve a pile as well as round wood here.
    rules.goods[beam].tags.push("roundwood".into());
    let mut place = crate::fixtures::place(&rules, 1);
    settle_the_rest(&rules, &mut place, &[]);
    let smithy = full_shop(&rules, &mut place, "smithy", Some(PEASANT));
    let pile = full_shop(&rules, &mut place, "charcoal_pile", Some(PEASANT));
    let camp = owned(&rules, &mut place, "lumber_camp", 10, PEASANT);
    let farm = owned(&rules, &mut place, "farm", 100, PEASANT);
    fill(&rules, &mut place, camp);
    let wood_held = lacking(&rules, &mut place, pile, wood, 40);
    place.buildings[smithy].stock[wood] += 30;
    place.buildings[camp].stock[wood] = 2000;
    // The two goods fill one lack, so what comes of one leaves less room for the other.
    let mut view = place.clone();
    let prices = &place.prices_milli;
    let plan = crate::budget::building_plan(&rules, &place, &mut view, pile, prices);
    let wants = plan.unwrap().unwrap().wants;
    let mut limits = Limits::new(&rules, &place, &view, pile, prices, &wants).unwrap();
    assert_eq!(limits.room(beam).unwrap(), 40);
    limits.count(wood, 30).unwrap();
    assert_eq!(limits.room(beam).unwrap(), 10);
    limits.count(beam, 10).unwrap();
    assert_eq!(limits.room(wood).unwrap(), 0);
    let materials = crate::supply::recipe_supplies(&rules, &place, pile, prices).unwrap();
    assert!(materials.contains(&wood) && materials.contains(&beam));
    // A farm at work, in an empty store, lacks a year's tools.
    place.buildings[farm].method_levels[0] = 20;
    crate::tests::sync_levels(&rules, &mut place.buildings[farm]);
    place.buildings[farm].stock.fill(0);
    let year = want(&rules, &place, farm, tools);
    place.buildings[smithy].stock[tools] += year + 5;
    let at_smithy = place.buildings[smithy].stock[tools];

    step(&rules, &mut place);
    assert_eq!(place.buildings[pile].stock[wood], wood_held + 40);
    assert_eq!(place.buildings[camp].stock[wood], 1990);
    assert_eq!(place.buildings[farm].stock[tools], year);
    assert_eq!(place.buildings[smithy].stock[tools], at_smithy - year);
}

#[test]
fn ck687_dug_goods_come_by_the_year_from_a_building_a_store_and_a_workshop() {
    let rules = crate::fixtures::rules();
    for (kind, dug) in [("bloomery", "bog_ore"), ("masons_yard", "quarry_stone")] {
        let dug = good(&rules, dug);
        let mut place = crate::fixtures::place(&rules, 1);
        // The cheapest of its class, which is what a plan asks for.
        place.prices_milli[dug] = 1000;
        settle_the_rest(&rules, &mut place, &[]);
        let farm = owned(&rules, &mut place, "farm", 100, PEASANT);
        fill(&rules, &mut place, farm);
        let pile = full_shop(&rules, &mut place, "charcoal_pile", Some(PEASANT));
        let shop = full_shop(&rules, &mut place, kind, Some(PEASANT));
        place.buildings[shop].stock[dug] = 0;
        let month = month_room(&rules, &place, shop, dug);
        let year = want(&rules, &place, shop, dug);
        assert!(year > 6 * month && month > 0, "{month} of {year}");
        place.buildings[farm].stock[dug] += 2 * month;
        place.pops[PEASANT].stock[dug] = 2 * month;
        place.buildings[pile].stock[dug] += 2 * month;

        step(&rules, &mut place);
        assert_eq!(place.buildings[shop].stock[dug], 6 * month);
    }
}

/// CK-686: turf stacked at a farm above its limit is its owner's to sell like any stock of the farm.
#[test]
fn an_owner_offers_turf_that_stands_stacked_at_the_farm() {
    let mut rules = crate::fixtures::rules();
    let peat = good(&rules, "peat");
    rules.goods[peat].pop_limit_milli = 60_000;
    let mut place = crate::fixtures::place(&rules, 1);
    settle_the_rest(&rules, &mut place, &[]);
    let farm = owned(&rules, &mut place, "farm", 1, PEASANT);
    let limit = crate::building_good_cap(&rules, &place.buildings[farm], peat).unwrap();
    place.buildings[farm].stock[peat] = limit;
    let full = step(&rules, &mut place.clone()).spare[farm][PEASANT][peat];
    let mut output = vec![0; rules.goods.len()];
    output[peat] = 300;
    let mut ledger =
        crate::PlaceProductionLedger::new(&place.id, rules.goods.len(), rules.herd_species.len());
    // The home is full, so the 300 loads stay at the farm.
    let pop = &mut place.pops[PEASANT];
    let people = pop.workers + pop.dependents;
    pop.stock[peat] =
        crate::pop_store_accepts(&rules, people, &vec![0; rules.goods.len()], peat, u64::MAX)
            .unwrap();
    crate::route_daily_raw(
        &rules,
        &mut place,
        farm,
        &output,
        crate::fixtures::noon(768, 3, 1),
        &mut ledger,
    )
    .unwrap();
    assert_eq!(
        (ledger.lost[peat], place.buildings[farm].stock[peat]),
        (0, limit + 300)
    );
    assert_eq!(
        step(&rules, &mut place).spare[farm][PEASANT][peat],
        full + 300
    );
}
