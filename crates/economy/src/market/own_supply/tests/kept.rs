//! CK-712: what a household's workshops still need of one another is not on offer.

use std::collections::BTreeMap;

use super::*;
use crate::budget::Destination;

struct Shops {
    rules: Rules,
    place: PlaceState,
    coal: usize,
    pile: usize,
    bloomery: usize,
    smithy: usize,
}

/// A household's pile with 784 sacks, and its bloomery and smithy with a month of materials each.
fn shops(pops: usize) -> Shops {
    let rules = crate::fixtures::rules();
    let [coal, bars] = ["charcoal", "wrought_iron"].map(|id| good(&rules, id));
    let mut place = crate::fixtures::place(&rules, pops);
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

fn parts(rules: &Rules, place: &PlaceState) -> BuildingParts {
    BuildingParts::new_with(rules, place, &place.prices_milli, 0).unwrap()
}

/// Each household's part of a good in all buildings.
fn offered(parts: &BuildingParts, good: usize) -> Vec<u128> {
    let pops = parts.spare[0].len();
    let part = |pop: usize| parts.spare.iter().map(|building| building[pop][good]).sum();
    (0..pops).map(part).collect()
}

fn funded(rules: &Rules, place: &PlaceState) -> crate::budget::OrdersWithParts {
    let prices = &place.prices_milli;
    crate::budget::orders_with_views_and_parts(rules, place, place, prices, None, None, None, None)
        .unwrap()
}

/// What a workshop orders, by good.
fn orders(rules: &Rules, place: &PlaceState, shop: usize) -> BTreeMap<usize, u128> {
    let rows = funded(rules, place).funded.into_iter().flatten();
    rows.filter_map(|row| match row.destination {
        Destination::BuildingInput { building, good } if building == shop => {
            Some((good, row.units))
        }
        _ => None,
    })
    .collect()
}

/// What a job of the household loads when it lacks `units` of a good.
fn loads(rules: &Rules, place: &PlaceState, pop: usize, good: usize, units: u64) -> u64 {
    let mut place = place.clone();
    let mut goods = vec![0; rules.goods.len()];
    goods[good] = units;
    let prices: Vec<u64> = rules
        .goods
        .iter()
        .map(|good| good.base_price * 1000)
        .collect();
    let locks = PlaceEstateLocks::default();
    let mut store = crate::food_lots::FoodStore::plain(rules, &place, &locks, &prices).unwrap();
    crate::trade::take(
        rules,
        &mut place,
        &prices,
        pop,
        &goods,
        &vec![0; rules.herd_species.len()],
        &locks,
        &vec![0; rules.goods.len()],
        &mut crate::spoilage::Ages::default(),
        false,
        &mut store,
    )
    .unwrap()
    .goods[good]
}

#[test]
fn sacks_the_other_workshops_want_are_neither_offered_nor_ordered() {
    let shops = shops(1);
    let (rules, coal) = (&shops.rules, shops.coal);
    let wants = [shops.bloomery, shops.smithy].map(|shop| want(rules, &shops.place, shop, coal));
    assert!(wants.iter().sum::<u64>() > 784);
    assert_eq!(offered(&parts(rules, &shops.place), coal), [0]);
    let market = crate::daily_market_orders(rules, &shops.place).unwrap();
    assert_eq!((market.buy_units[coal], market.sell_units[coal]), (0, 0));
    let current = 10_500;
    let target = crate::market_prices::daily_price_target(rules, &rules.goods[coal], current, 0, 0);
    assert_eq!(target.unwrap(), current);

    // A household with no other workshop offers all of them, and its budget counts them.
    let mut alone = crate::fixtures::place(rules, 1);
    settle_the_rest(rules, &mut alone, &[]);
    let pile = full_shop(rules, &mut alone, "charcoal_pile", Some(PEASANT));
    let gain = |place: &PlaceState, pile: usize| {
        let budget = |sacks| {
            let mut place = place.clone();
            place.buildings[pile].stock[coal] = sacks;
            funded(rules, &place).budgets[PEASANT]
        };
        budget(784) - budget(0)
    };
    let worth = 784 * u128::from(rules.goods[coal].base_price) * 1000;
    assert_eq!(gain(&alone, pile), worth);
    assert_eq!(gain(&shops.place, shops.pile), 0);
    alone.buildings[pile].stock[coal] = 784;
    assert_eq!(offered(&parts(rules, &alone), coal), [784]);
}

#[test]
fn a_workshop_orders_only_what_its_owners_do_not_keep_for_it() {
    let Shops {
        rules,
        mut place,
        coal,
        pile,
        bloomery,
        ..
    } = shops(1);
    let ore = good(&rules, "bog_ore");
    place.buildings[bloomery].stock[ore] = 0;
    leave_room(&rules, &mut place, bloomery, coal, 6);
    let with_sacks = orders(&rules, &place, bloomery);
    place.buildings[pile].stock[coal] = 0;
    let mut without = orders(&rules, &place, bloomery);
    assert_eq!(without.remove(&coal), Some(6));
    assert!(without.values().any(|&units| units > 0));
    assert_eq!(with_sacks, without);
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
    crate::fixtures::spare(&rules, &mut place, THIRD, "herbs", 40);
    crate::fixtures::want(&rules, &mut place, PEASANT, "herbs", 40);
    crate::swap_tests::capacity(&mut rules, &mut place, PEASANT, 100_000_000);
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

#[test]
fn a_waiting_job_loads_only_what_is_free() {
    let Shops {
        rules,
        mut place,
        coal,
        pile,
        bloomery,
        smithy,
    } = shops(3);
    assert_eq!(loads(&rules, &place, PEASANT, coal, 50), 0);
    let view = crate::swap::trader_view(&rules, &place, PEASANT).unwrap();
    assert_eq!(view.spare[coal], 0);

    // Claims of 300 leave 484 free.
    fill(&rules, &mut place, smithy);
    place.buildings[bloomery].stock[coal] += want(&rules, &place, bloomery, coal) - 300;
    assert_eq!(loads(&rules, &place, PEASANT, coal, 50), 50);
    assert_eq!(loads(&rules, &place, PEASANT, coal, 1000), 484);

    // The other half of the pile belongs to a household with no workshop of its own.
    place.buildings[pile].opening_owner = None;
    shared(&mut place, pile, "colliers", [PEASANT, THIRD]);
    assert_eq!(loads(&rules, &place, THIRD, coal, 1000), 392);
    assert_eq!(loads(&rules, &place, PEASANT, coal, 1000), 92);
}

#[test]
fn wood_tools_and_ore_are_offered_as_before() {
    let Shops {
        rules,
        mut place,
        pile,
        bloomery,
        smithy,
        ..
    } = shops(1);
    let [wood, tools, ore] = ["hardwood", "iron_tools", "bog_ore"].map(|id| good(&rules, id));
    let wright = full_shop(&rules, &mut place, "wright", Some(PEASANT));
    let camp = owned(&rules, &mut place, "lumber_camp", 10, PEASANT);
    let farm = owned(&rules, &mut place, "farm", 100, PEASANT);
    fill(&rules, &mut place, camp);
    fill(&rules, &mut place, farm);
    place.buildings[pile].stock[wood] = 0;
    place.buildings[bloomery].stock[ore] = 0;
    place.buildings[farm].stock[tools] = 0;
    let before = parts(&rules, &place).spare;
    for (shop, good, units) in [
        (wright, wood, 10),
        (camp, wood, 500),
        (smithy, tools, 7),
        (smithy, ore, 20),
    ] {
        place.buildings[shop].stock[good] += units;
    }
    let after = parts(&rules, &place).spare;
    let more = |shop: usize, good: usize| after[shop][PEASANT][good] - before[shop][PEASANT][good];
    assert_eq!((more(wright, wood), more(camp, wood)), (10, 500));
    assert_eq!((more(smithy, tools), more(smithy, ore)), (7, 20));
    assert!(loads(&rules, &place, PEASANT, wood, 10) == 10);
    assert!(orders(&rules, &place, pile)[&wood] > 0);
}

#[test]
fn ck716_a_look_counts_no_kept_sacks_on_offer() {
    let shops = shops(1);
    let (rules, coal) = (&shops.rules, shops.coal);
    let seen = |place: &PlaceState| {
        let snapshot =
            crate::swap::PlaceMarketSnapshot::new(rules, place, None, &PlaceEstateLocks::default())
                .unwrap();
        snapshot.households()[PEASANT].surplus[coal]
    };
    assert_eq!(seen(&shops.place), 0);
    let mut alone = crate::fixtures::place(rules, 1);
    settle_the_rest(rules, &mut alone, &[]);
    let pile = full_shop(rules, &mut alone, "charcoal_pile", Some(PEASANT));
    alone.buildings[pile].stock[coal] = 784;
    assert_eq!(seen(&alone), 784);
}
