//! CK-712: what a household's workshops still need of one another is not loaded for a job.

use std::collections::BTreeMap;

use ck_economy_market::internal::testing::{Destination, orders_with_views, spare_parts};

use crate::contracts::PlaceEstateLocks;
use crate::fixtures::own_shops::{Shops, fill, full_shop, owned, shared, shops, want};
use crate::fixtures::{PEASANT, THIRD, good};
use crate::{PlaceState, Rules};

/// What a workshop orders, by good.
fn orders(rules: &Rules, place: &PlaceState, shop: usize) -> BTreeMap<usize, u128> {
    let prices = &place.prices_milli;
    let (funded, _) = orders_with_views(rules, place, place, prices, None, None).unwrap();
    let rows = funded.into_iter().flatten();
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
    let mut store = ck_economy_consumption::internal::food_lots::FoodStore::plain(
        rules, &place, &locks, &prices,
    )
    .unwrap();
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
    let view = ck_economy_market::internal::swap::trader_view(&rules, &place, PEASANT).unwrap();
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
    let before = spare_parts(&rules, &place).unwrap();
    for (shop, good, units) in [
        (wright, wood, 10),
        (camp, wood, 500),
        (smithy, tools, 7),
        (smithy, ore, 20),
    ] {
        place.buildings[shop].stock[good] += units;
    }
    let after = spare_parts(&rules, &place).unwrap();
    let more = |shop: usize, good: usize| after[shop][PEASANT][good] - before[shop][PEASANT][good];
    assert_eq!((more(wright, wood), more(camp, wood)), (10, 500));
    assert_eq!((more(smithy, tools), more(smithy, ore)), (7, 20));
    assert!(loads(&rules, &place, PEASANT, wood, 10) == 10);
    assert!(orders(&rules, &place, pile)[&wood] > 0);
}
