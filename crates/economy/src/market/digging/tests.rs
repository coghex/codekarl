//! CK-680: digging by the day at noon, for the owners' own buildings and for paying orders.

use super::*;
use crate::fixtures::{CLERGY, PEASANT, THIRD, good, settle_the_rest, spare, want, world};
use crate::swap_tests::{add_building, capacity, own};
use crate::{Digging, LandCounts, NearbyPlace};

const DAY: u64 = 1_000_000;

/// A farm a household owns by working it, with levels enough that its store limits nothing, which may dig for `days`.
fn digger(rules: &Rules, place: &mut PlaceState, pop: usize, days: u64) -> usize {
    let building = add_building(rules, place, "farm", 100);
    let farm = &mut place.buildings[building];
    farm.method_levels[0] = 20;
    crate::tests::sync_levels(rules, farm);
    own(place, building, pop, 1);
    satisfy(rules, place, building);
    place.buildings[building].digging = Digging {
        allowance: days * DAY,
        morning: 1000 * DAY,
        owed: 0,
    };
    building
}

/// A dry stone workshop of a household that wants nothing.
fn shop(rules: &Rules, place: &mut PlaceState, kind: &str, pop: usize) -> usize {
    let mut building =
        crate::craft_workshop(rules, place.pops.len(), kind, 1, Some("gaelic".into())).unwrap();
    building.form = crate::BuildingForm::Drystone;
    building.opening_owner = Some(u32::try_from(pop).unwrap());
    place.buildings.push(building);
    for pop in &mut place.pops {
        pop.employment.push(crate::Employment::default());
    }
    let index = place.buildings.len() - 1;
    satisfy(rules, place, index);
    index
}

fn wants(rules: &Rules, place: &PlaceState, building: usize) -> Vec<u64> {
    let mut view = place.clone();
    crate::budget::building_plan(rules, place, &mut view, building, &place.prices_milli)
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

/// The noon of the tenth of a month at places that all lie beside each other, and the units dug at each by good.
fn noon_on(
    rules: &Rules,
    places: &mut Vec<PlaceState>,
    (year, month): (u16, u8),
    land: &LandCounts,
) -> Vec<Vec<u64>> {
    let date = crate::Date {
        year,
        month,
        day: 10,
        hour: 12,
    };
    let ids = places
        .iter()
        .map(|place| place.id.clone())
        .collect::<Vec<_>>();
    let lands = ids.iter().map(|id| (id.clone(), land.clone())).collect();
    let near = |id: &String| NearbyPlace {
        id: id.clone(),
        distance_m: 1000,
    };
    let neighbours = ids
        .iter()
        .map(|id| {
            let others = ids.iter().filter(|other| *other != id);
            (id.clone(), others.map(near).collect())
        })
        .collect();
    let mut state = world(std::mem::take(places));
    let prices = state
        .places
        .iter()
        .map(|place| place.prices_milli.clone())
        .collect::<Vec<_>>();
    let qualities = BTreeMap::new();
    let day = crate::market::NoonDay::new(rules, &state.places, date, &lands, &qualities);
    // The market itself refuses a noon whose stocks do not add up with what was dug.
    let outcome = crate::market::run_noon_market(
        rules,
        &mut state,
        &prices,
        &neighbours,
        12,
        None,
        Some(&day),
    )
    .unwrap();
    *places = state.places;
    outcome
        .segments
        .iter()
        .map(|segment| {
            let dug = segment.entered.get(crate::market::DUG).cloned();
            dug.unwrap_or_else(|| vec![0; rules.goods.len()])
        })
        .collect()
}

fn noon(rules: &Rules, places: &mut Vec<PlaceState>, month: u8) -> Vec<Vec<u64>> {
    noon_on(rules, places, (768, month), &ground())
}

/// The shipped rules with herbs at a value of one, so that they pay for any whole load.
fn herb_rules() -> Rules {
    let mut rules = crate::fixtures::rules();
    let herbs = good(&rules, "herbs");
    rules.goods[herbs].base_price = 1;
    rules
}

/// Peasants, monks and labourers with nothing to spare and nothing they want, and a market with room for all.
fn village(rules: &mut Rules) -> PlaceState {
    let mut place = crate::fixtures::place(rules, 3);
    capacity(rules, &mut place, PEASANT, 1_000_000_000);
    satisfy(rules, &mut place, 0);
    settle_the_rest(rules, &mut place, &[]);
    place
}

/// The labourers' bloomery without ore, in a village where they can pay for `loads` and the peasants want the price of `wanted`.
fn labourers_bloomery(rules: &Rules, place: &mut PlaceState, loads: u64, wanted: u64) -> usize {
    let smelter = shop(rules, place, "bloomery", THIRD);
    place.buildings[smelter].stock[good(rules, "bog_ore")] = 0;
    pay(rules, place, loads, wanted);
    smelter
}

fn pay(rules: &Rules, place: &mut PlaceState, loads: u64, wanted: u64) {
    let price = rules.goods[good(rules, "bog_ore")].base_price;
    spare(rules, place, THIRD, "herbs", loads * price);
    want(rules, place, PEASANT, "herbs", wanted * price);
}

#[test]
fn a_household_digs_into_its_own_bloomery_unpaid_and_only_in_season() {
    let mut rules = crate::fixtures::rules();
    let mut place = village(&mut rules);
    let [ore, stone] = ["bog_ore", "stone"].map(|id| good(&rules, id));
    let farm = digger(&rules, &mut place, PEASANT, 12);
    let smelter = shop(&rules, &mut place, "bloomery", PEASANT);
    for item in [ore, stone] {
        place.buildings[smelter].stock[item] = 0;
    }
    let lacks = wants(&rules, &place, smelter);
    assert_eq!((lacks[ore], lacks[stone]), (110, 4));

    // Four loads of stone cost 0.4 of a day; the 11.6 left pay for 34 loads of ore, over three months of the bloomery's work.
    let mut may = vec![place.clone()];
    let dug = noon(&rules, &mut may, 5);
    assert_eq!((dug[0][ore], dug[0][stone]), (34, 4));
    assert_eq!(dug[0].iter().sum::<u64>(), 38);
    let shop = &may[0].buildings[smelter];
    assert_eq!((shop.stock[ore], shop.stock[stone]), (34, 4));
    let state = may[0].buildings[farm].digging;
    assert_eq!(state.owed, 400_000 + 11_333_334);
    assert_eq!(state.allowance, 12 * DAY - state.owed);
    // Made by the farm, which keeps none; nothing is paid and no workshop has an income.
    assert_eq!(may[0].buildings[farm].stock, place.buildings[farm].stock);
    assert_eq!(may[0].buildings[farm].current_made[ore], 34);
    assert!(may[0].buildings[farm].monthly_make.is_empty());
    assert_eq!(shop.earnings, place.buildings[smelter].earnings);
    for (after, before) in may[0].pops.iter().zip(&place.pops) {
        assert_eq!(after.stock, before.stock);
    }

    let dug = noon(&rules, &mut vec![place], 10);
    assert_eq!((dug[0][ore], dug[0][stone]), (0, 4));
}

#[test]
fn only_what_a_budget_pays_for_is_dug_and_it_is_sold() {
    let mut rules = herb_rules();
    let mut place = village(&mut rules);
    let [ore, stone] = ["bog_ore", "stone"].map(|id| good(&rules, id));
    let farm = digger(&rules, &mut place, PEASANT, 100);

    // The monks want 110 loads of ore and have no money; the labourers pay for their wright's stone.
    let mut poor = place.clone();
    let smelter = shop(&rules, &mut poor, "bloomery", CLERGY);
    poor.buildings[smelter].stock[ore] = 0;
    let wright = shop(&rules, &mut poor, "wright", THIRD);
    poor.buildings[wright].stock[stone] = 0;
    pay(&rules, &mut poor, 20, 20);
    let mut poor = vec![poor];
    let dug = noon(&rules, &mut poor, 5);
    assert_eq!((dug[0][ore], dug[0][stone]), (0, 4));
    assert_eq!(poor[0].buildings[wright].stock[stone], 4);

    let smelter = labourers_bloomery(&rules, &mut place, 40, 40);
    let mut places = vec![place.clone()];
    let dug = noon(&rules, &mut places, 5);
    assert_eq!(dug[0][ore], 40);
    assert_eq!(places[0].buildings[smelter].stock[ore], 40);
    assert_eq!(
        places[0].buildings[farm].stock[ore],
        place.buildings[farm].stock[ore]
    );
}

#[test]
fn what_is_not_sold_stays_and_stops_the_order_until_it_is_bought() {
    let mut rules = herb_rules();
    let mut place = village(&mut rules);
    let ore = good(&rules, "bog_ore");
    let farm = digger(&rules, &mut place, PEASANT, 100);
    let other = digger(&rules, &mut place, CLERGY, 50);
    let smelter = labourers_bloomery(&rules, &mut place, 20, 12);
    let at = |places: &[PlaceState]| {
        [smelter, farm, other].map(|building| places[0].buildings[building].stock[ore])
    };

    let mut places = vec![place];
    assert_eq!(noon(&rules, &mut places, 5)[0][ore], 20);
    assert_eq!(at(&places), [8, 12, 0]);
    // The budget pays for twenty again and the peasants want nothing for it: neither they nor the monks dig.
    pay(&rules, &mut places[0], 20, 0);
    assert_eq!(noon(&rules, &mut places, 5)[0][ore], 0);
    assert_eq!(at(&places), [8, 12, 0]);
    pay(&rules, &mut places[0], 40, 40);
    assert_eq!(noon(&rules, &mut places, 5)[0][ore], 0);
    assert_eq!(at(&places), [20, 0, 0]);
    pay(&rules, &mut places[0], 40, 40);
    assert_eq!(noon(&rules, &mut places, 5)[0][ore], 40);
    assert_eq!(at(&places), [60, 0, 0]);
}

#[test]
fn a_part_owner_buys_the_others_part_and_fetches_its_own_the_next_noon() {
    let mut rules = herb_rules();
    let mut place = village(&mut rules);
    let ore = good(&rules, "bog_ore");
    let farm = digger(&rules, &mut place, PEASANT, 100);
    own(&mut place, farm, THIRD, 1);
    digger(&rules, &mut place, CLERGY, 50);
    let smelter = labourers_bloomery(&rules, &mut place, 40, 40);
    // Over a month of its work already.
    place.buildings[smelter].stock[ore] = 30;

    let mut places = vec![place];
    assert_eq!(noon(&rules, &mut places, 5)[0][ore], 40);
    assert_eq!(places[0].buildings[smelter].stock[ore], 50);
    assert_eq!(places[0].buildings[farm].stock[ore], 20);
    // The store divides the twenty left again: ten come over unpaid beyond a month's work, and the peasants' ten are bought first.
    pay(&rules, &mut places[0], 40, 40);
    assert_eq!(noon(&rules, &mut places, 5)[0][ore], 0);
    let ores = |place: &PlaceState| [smelter, farm].map(|index| place.buildings[index].stock[ore]);
    assert_eq!(ores(&places[0]), [70, 0]);
    pay(&rules, &mut places[0], 10, 10);
    assert_eq!(noon(&rules, &mut places, 5)[0][ore], 10);
}

#[test]
fn a_digger_the_payer_shares_in_is_asked_first_then_the_most_days_far_or_near() {
    let mut rules = herb_rules();
    let mut home = village(&mut rules);
    let ore = good(&rules, "bog_ore");
    let shared = digger(&rules, &mut home, PEASANT, 2);
    own(&mut home, shared, THIRD, 1);
    let near = digger(&rules, &mut home, CLERGY, 1);
    labourers_bloomery(&rules, &mut home, 40, 40);
    let mut east = village(&mut rules);
    east.id = "east".into();
    let few = digger(&rules, &mut east, PEASANT, 6);
    let mut west = village(&mut rules);
    west.id = "west".into();
    let most = digger(&rules, &mut west, PEASANT, 20);

    let mut places = vec![home, east, west];
    let dug = noon(&rules, &mut places, 5);
    // Six loads by the shared farm's two days, the rest by the twenty days of the west.
    assert_eq!([0, 1, 2].map(|place| dug[place][ore]), [6, 0, 34]);
    let left = |place: usize, building: usize| places[place].buildings[building].digging.allowance;
    assert_eq!(left(0, shared), 0);
    assert_eq!(left(0, near), DAY);
    assert_eq!(left(1, few), 6 * DAY);
    assert_eq!(left(2, most), 20 * DAY - 11_333_334);
}

#[test]
fn a_noon_is_limited_by_the_mornings_work_and_a_year_by_the_ground() {
    let mut rules = crate::fixtures::rules();
    let mut place = village(&mut rules);
    let ore = good(&rules, "bog_ore");
    let farm = digger(&rules, &mut place, PEASANT, 12);
    let smelter = shop(&rules, &mut place, "bloomery", PEASANT);
    place.buildings[smelter].stock[ore] = 0;
    let dig = |place: &PlaceState, when, land: &LandCounts| {
        let mut places = vec![place.clone()];
        let units = noon_on(&rules, &mut places, when, land)[0][ore];
        (units, places.remove(0))
    };

    // Five workers came and the farm owes three days: it has two days for digging, however large its allowance.
    let mut short = place.clone();
    short.buildings[farm].digging.morning = 5 * DAY;
    short.buildings[farm].digging.owed = 3 * DAY;
    let (units, after) = dig(&short, (768, 5), &ground());
    assert_eq!(units, 6);
    assert_eq!(after.buildings[farm].digging.owed, 5 * DAY);
    assert_eq!(dig(&after, (768, 5), &ground()).0, 0);

    // Ground for 16 loads a year.
    let mut poor = LandCounts::default();
    assert_eq!(dig(&place, (768, 5), &poor).0, 0);
    poor.material_pm.insert("iron_ore".into(), 6);
    let (units, after) = dig(&place, (768, 5), &poor);
    assert_eq!(units, 16);
    assert_eq!(dig(&after, (768, 6), &poor).0, 0);
    assert_eq!(dig(&after, (769, 5), &poor).0, 16);
}

#[test]
fn fresh_ore_pays_for_tools_and_changes_no_budget() {
    let mut rules = herb_rules();
    let mut place = village(&mut rules);
    let [ore, tools] = ["bog_ore", "iron_tools"].map(|id| good(&rules, id));
    let farm = digger(&rules, &mut place, PEASANT, 100);
    let smelter = shop(&rules, &mut place, "bloomery", THIRD);
    place.buildings[smelter].stock[ore] = 0;
    place.buildings[farm].stock[tools] -= 1;
    // The peasants' budget is honey, which nobody wants; the labourers have tools to spare and want ore.
    spare(&rules, &mut place, PEASANT, "honey", 1000);
    spare(&rules, &mut place, THIRD, "iron_tools", 3);

    let mut places = vec![place.clone()];
    let prices = place.prices_milli.clone();
    let day = crate::market::PlaceDay::new_with(&rules, &place, &prices, Vec::new()).unwrap();
    let lands = BTreeMap::from([(place.id.clone(), ground())]);
    let date = crate::Date {
        year: 768,
        month: 5,
        day: 10,
        hour: 12,
    };
    let may = DigDay::new(&rules, &places, date, &lands);
    let mut digging = [PlaceDigging::new(&rules, &place, &may, 0)];
    let alone = vec![vec![false]];
    let mut group = GroupMarket::new(&rules, 0, &[0], places.clone(), vec![day], alone);
    let paid = format!("{:?}", group.days[0].book.funded);
    group.dig_for_paying_orders(&mut digging).unwrap();
    assert!(digging[0].made(&rules)[ore] > 0);
    assert_eq!(format!("{:?}", group.days[0].book.funded), paid);
    // The initially empty digger must now be indexed for its owner so participant_spare sees fresh ore.
    let peasant_part = group
        .participants
        .iter()
        .position(|p| p.local_place == 0 && p.kind == ParticipantKind::Pop(PEASANT))
        .unwrap();
    assert!(
        group.participant_spare(peasant_part, ore).unwrap()
            >= u128::from(digging[0].made(&rules)[ore])
    );

    assert!(noon(&rules, &mut places, 5)[0][ore] > 0);
    let after = &places[0];
    assert_eq!(
        after.buildings[farm].stock[tools],
        place.buildings[farm].stock[tools] + 1
    );
    assert_eq!(after.pops[PEASANT].stock, place.pops[PEASANT].stock);
    // Nothing is dug in October, and then there is nothing to pay the labourers with.
    let mut october = vec![place.clone()];
    noon(&rules, &mut october, 10);
    assert_eq!(
        october[0].buildings[farm].stock[tools],
        place.buildings[farm].stock[tools]
    );
}

/// One whole day at a village, from its morning's work to its evening.
fn whole_day(rules: &Rules, state: &mut crate::EconomyState, day: u8, land: LandCounts) {
    let date = crate::Date {
        year: 768,
        month: 5,
        day,
        hour: 12,
    };
    crate::run_daily_economy_with_land(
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
    let mut rules = crate::fixtures::rules();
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
    crate::tests::sync_levels(&rules, building);
    own(&mut place, abbey, CLERGY, 100);
    let fishers = crate::Employment {
        workers: 100,
        jobs: BTreeMap::from([("fishers".to_owned(), 100)]),
        ..crate::Employment::default()
    };
    place.buildings[abbey].employment[THIRD] = fishers.clone();
    place.pops[THIRD].employment[abbey] = fishers;
    satisfy(&rules, &mut place, abbey);
    place.buildings[abbey].stock[barley] = 100_000;
    let smelter = shop(&rules, &mut place, "bloomery", CLERGY);
    place.buildings[smelter].stock[ore] = 0;
    crate::tests::prepare_test_people(&mut place);
    place.month_opening_prices_milli = place.prices_milli.clone();
    let mut start = world(vec![place]);
    crate::rehydrate_market_prices(&rules, &mut start).unwrap();
    crate::fixtures::save_fixture_prices(&mut start);

    let run = |owed, land| {
        let mut state = start.clone();
        state.places[0].buildings[abbey].digging.owed = owed;
        whole_day(&rules, &mut state, 10, land);
        state
    };
    let made = |state: &crate::EconomyState| {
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
    let worked = |state: &crate::EconomyState| state.places[0].trade.worked_days_millionths.clone();
    assert!(!worked(&whole).is_empty());
    assert_eq!(worked(&whole), worked(&half));
    assert_eq!(
        whole.places[0].buildings[abbey].employment,
        half.places[0].buildings[abbey].employment
    );

    // A fiftieth of 200 workers digs twelve loads a day, and the next day's work is a fiftieth less.
    let mut dug = run(0, ground());
    let digging = |state: &crate::EconomyState| {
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

#[test]
fn a_saved_game_digs_on_as_the_running_one_over_the_new_year() {
    use ck_sim::{Canonical, Reader};
    let mut rules = crate::fixtures::rules();
    let mut place = village(&mut rules);
    let stone = good(&rules, "stone");
    let farm = digger(&rules, &mut place, PEASANT, 12);
    let wright = shop(&rules, &mut place, "wright", PEASANT);
    place.buildings[wright].stock[stone] = 0;
    let mut places = vec![place];
    let old_year = noon_on(&rules, &mut places, (768, 12), &ground());
    assert_eq!(old_year[0][stone], 4);
    places[0].buildings[farm].digging.allowance = 999_999;

    let mut state = world(places);
    crate::fixtures::save_fixture_prices(&mut state);
    let mut bytes = Vec::new();
    state.encode(&mut bytes).unwrap();
    let mut loaded = crate::EconomyState::decode(&mut Reader::new(&bytes)).unwrap();
    crate::rehydrate_market_prices(&rules, &mut loaded).unwrap();
    let mut both = [state.places, loaded.places];
    let mut dug = both.iter_mut().map(|places| {
        places[0].buildings[farm]
            .digging
            .start_morning(100 * DAY, 20, true);
        places[0].buildings[wright].stock[stone] = 0;
        let dug = noon_on(&rules, places, (769, 1), &ground());
        (
            dug,
            places[0].buildings[farm].digging,
            places[0].dug_ground.clone(),
        )
    });
    let [running, loaded] = [dug.next().unwrap(), dug.next().unwrap()];
    assert_eq!(running, loaded);
    assert_eq!(running.0[0][stone], 4);
    assert!(
        running
            .2
            .iter()
            .any(|ground| (ground.year, ground.units) == (769, 4))
    );
}
