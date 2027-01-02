//! CK-813: a workshop's need of materials is one need in days of work, asked for in the best material as far as it is on offer and in
//! the next for the rest.

use super::*;
use crate::budget::Destination;
use crate::fixtures::{place, rules, set_price, warm_by_turf};
use crate::market::own_supply::supply_own_buildings;
use crate::swap_tests::{add_building, small};
use ck_economy::fixtures::good;
use ck_economy_consumption::fixtures::settle_the_rest;
use ck_economy_consumption::fixtures::{spare, want};
use ck_economy_production::fixtures::building_wants;

/// What the workshop's household pays with, at a price of 1.
const HERBS: &str = "herbs";

struct Noon {
    rules: Rules,
    place: PlaceState,
    shop: usize,
}

/// A place whose peasants own a farm that only weaves or only tans, with a year of all else it needs, `held` of its materials and
/// `purse` to spend. The monks and the labourers want what they pay with.
fn noon(method: &str, held: &[(&str, u64)], purse: u64) -> Noon {
    let mut rules = rules();
    let herbs = good(&rules, HERBS);
    rules.goods[herbs].base_price = 1;
    // The farm has room for whatever it lacks.
    for item in &mut rules.goods {
        item.volume_ml = 1;
    }
    let kinds = rules.buildings.iter_mut();
    let kind = kinds.into_iter().find(|kind| kind.id == "farm").unwrap();
    kind.market_capacity_ml_per_unit = 1_000_000_000;
    kind.market_capacity_g_per_unit = 1_000_000_000;
    let level = kind.methods.iter().position(|item| item.id == method);
    let mut place = place(&rules, 3);
    small(&mut place, 1000);
    place.pops[PEASANT].consumption.status_pm = 1000;
    for seller in [CLERGY, THIRD] {
        place.pops[seller].consumption.status_pm = 0;
    }
    set_price(&rules, &mut place, HERBS, 1);
    settle_the_rest(&rules, &mut place, &[]);
    warm_by_turf(&rules, &mut place);
    place.buildings.clear();
    for pop in &mut place.pops {
        pop.employment.clear();
    }
    let shop = add_building(&rules, &mut place, "farm", 1);
    let building = &mut place.buildings[shop];
    building.method_levels[level.unwrap()] = 1;
    building.opening_owner = Some(u32::try_from(PEASANT).unwrap());
    crate::tests::sync_levels(&rules, building);
    let materials: &[&str] = match method {
        "weaving" => &["wool", "flax", "hemp"],
        _ => &["hides", "sheepskins"],
    };
    for _ in 0..8 {
        let wants = building_wants(&rules, &place, shop).wants;
        for (held, want) in place.buildings[shop].stock.iter_mut().zip(wants) {
            *held += want;
        }
    }
    for id in materials {
        place.buildings[shop].stock[good(&rules, id)] = 0;
    }
    for &(id, units) in held {
        place.buildings[shop].stock[good(&rules, id)] = units;
    }
    spare(&rules, &mut place, PEASANT, HERBS, purse);
    for seller in [CLERGY, THIRD] {
        want(&rules, &mut place, seller, HERBS, 10_000);
    }
    Noon { rules, place, shop }
}

/// The units the workshop asks for of each material on the day's first list and after the second sharing, and what it receives.
fn sold<const N: usize>(
    noon: &Noon,
    ids: [&str; N],
    offers: &[(usize, &str, u64)],
) -> [[u64; N]; 3] {
    let Noon { rules, place, shop } = noon;
    let mut place = place.clone();
    for &(seller, id, units) in offers {
        place.pops[seller].stock[good(rules, id)] += units;
    }
    let day = PlaceDay::new_with(rules, &place, &place.prices_milli, Vec::new()).unwrap();
    let places = vec![place.clone()];
    let mut group = GroupMarket::new(rules, 0, &[0], places, vec![day], vec![vec![false]]);
    let asked = |group: &GroupMarket<'_>| {
        ids.map(|id| {
            let of = Destination::BuildingInput {
                building: *shop,
                good: good(rules, id),
            };
            let rows = &group.days[0].book.funded.as_ref().unwrap()[PEASANT];
            let rows: Vec<_> = rows.iter().filter(|row| row.destination == of).collect();
            assert!(rows.len() < 2, "{id} is asked for once");
            rows.first()
                .map_or(0, |row| u64::try_from(row.units).unwrap())
        })
    };
    let first = asked(&group);
    group.share_out_again().unwrap();
    let second = asked(&group);
    group.run().unwrap();
    let got = ids.map(|id| {
        let good = good(rules, id);
        group.places[0].buildings[*shop].stock[good] - place.buildings[*shop].stock[good]
    });
    [first, second, got]
}

const SKINS: [&str; 2] = ["hides", "sheepskins"];

/// A tanner with four of the 366 days of the year without material.
fn tanner(purse: u64) -> Noon {
    noon("tanning", &[("sheepskins", 724)], purse)
}

#[test]
fn ck813_skins_fill_the_days_that_the_hides_on_offer_leave() {
    let noon = tanner(5000);
    let hide_and_skins = [(CLERGY, "hides", 1), (THIRD, "sheepskins", 50)];
    let [first, second, got] = sold(&noon, SKINS, &hide_and_skins);
    assert_eq!((first, second, got), ([2, 0], [1, 4], [1, 4]));
    // Only skins, then hides enough.
    let [_, second, got] = sold(&noon, SKINS, &[(THIRD, "sheepskins", 50)]);
    assert_eq!((second, got), ([0, 8], [0, 8]));
    let enough = [(CLERGY, "hides", 5), (THIRD, "sheepskins", 50)];
    let [_, second, got] = sold(&noon, SKINS, &enough);
    assert_eq!((second, got), ([2, 0], [2, 0]));
    // With neither on offer the first list stands.
    assert_eq!(sold(&noon, SKINS, &[]), [[2, 0], [2, 0], [0, 0]]);
}

#[test]
fn ck813_a_weaver_goes_on_to_flax_and_then_to_hemp() {
    // 34 pounds of wool leave 37⅓ of the 366 days. Two pounds more leave 18, one pound of flax is 20.3 days.
    let noon = noon("weaving", &[("wool", 34)], 20_000);
    let yarns = ["wool", "flax", "hemp"];
    let offers = [(CLERGY, "wool", 2), (THIRD, "flax", 1), (THIRD, "hemp", 5)];
    let [first, second, got] = sold(&noon, yarns, &offers);
    assert_eq!((first, second, got), ([4, 0, 0], [2, 1, 0], [2, 1, 0]));
    let [_, second, got] = sold(&noon, yarns, &[(THIRD, "hemp", 5)]);
    assert_eq!((second, got), ([0, 0, 2], [0, 0, 2]));
}

/// The first of a row of places whose neighbours have nothing but these offers of (place, seller, good, units).
fn in_a_row(noon: &Noon, offers: &[(usize, usize, &str, u64)]) -> [[u64; 2]; 2] {
    let Noon { rules, place, shop } = noon;
    let mut other = place.clone();
    // Its farm has a market and no work.
    other.buildings[*shop].method_levels.fill(0);
    crate::tests::sync_levels(rules, &mut other.buildings[*shop]);
    let mut places = vec![place.clone(), other.clone(), other];
    for &(at, seller, id, units) in offers {
        places[at].pops[seller].stock[good(rules, id)] += units;
    }
    let day = |place: &PlaceState| PlaceDay::new_with(rules, place, &place.prices_milli, vec![]);
    let days = places.iter().map(|place| day(place).unwrap()).collect();
    let row = |a: usize| (0..3).map(|b| a.abs_diff(b) == 1).collect();
    let mut group = GroupMarket::new(
        rules,
        0,
        &[0, 1, 2],
        places,
        days,
        (0..3).map(row).collect(),
    );
    group.share_out_again().unwrap();
    let rows = &group.days[0].book.funded.as_ref().unwrap()[PEASANT];
    let asked = SKINS.map(|id| {
        let of = Destination::BuildingInput {
            building: *shop,
            good: good(rules, id),
        };
        let mut rows = rows.iter().filter(|row| row.destination == of);
        rows.next()
            .map_or(0, |row| u64::try_from(row.units).unwrap())
    });
    group.run().unwrap();
    let stock = |place: &PlaceState, id: &str| place.buildings[*shop].stock[good(rules, id)];
    [
        asked,
        SKINS.map(|id| stock(&group.places[0], id) - stock(place, id)),
    ]
}

#[test]
fn ck813_hides_out_of_reach_are_none() {
    let noon = tanner(5000);
    let skins = (1, THIRD, "sheepskins", 50);
    let near = in_a_row(&noon, &[(1, CLERGY, "hides", 1), skins]);
    assert_eq!(near, [[1, 4], [1, 4]]);
    let far = in_a_row(&noon, &[(2, CLERGY, "hides", 1), skins]);
    assert_eq!(far, [[0, 8], [0, 8]]);
}

#[test]
fn ck813_what_the_owner_brings_is_not_ordered_as_well() {
    // The month lacks two days and the year 338.
    let mut noon = noon("tanning", &[("sheepskins", 56)], 5000);
    let offers = [(CLERGY, "hides", 1), (THIRD, "sheepskins", 50)];
    let [without, ..] = sold(&noon, SKINS, &offers);
    let hides = good(&noon.rules, "hides");
    noon.place.pops[PEASANT].stock[hides] += 1;
    let prices = noon.place.prices_milli.clone();
    let locks = PlaceEstateLocks::default();
    supply_own_buildings(&noon.rules, &mut noon.place, &prices, &locks, None, None).unwrap();
    assert_eq!(noon.place.pops[PEASANT].stock[hides], 0);
    assert_eq!(noon.place.buildings[noon.shop].stock[hides], 1);
    let [first, second, got] = sold(&noon, SKINS, &offers);
    assert_eq!((without, first), ([169, 0], [168, 0]));
    assert_eq!((second, got), ([1, 50], [1, 50]));
}

#[test]
fn ck813_a_workshop_with_little_room_buys_what_fits() {
    let mut noon = noon("tanning", &[], 5000);
    // The farm's 100 litres take two hides of 30 and then a skin of 20.
    for (id, ml) in [("hides", 30_000), ("sheepskins", 20_000)] {
        let good = good(&noon.rules, id);
        noon.rules.goods[good].volume_ml = ml;
    }
    noon.rules = noon.rules.clone();
    let offers = [(CLERGY, "hides", 2), (THIRD, "sheepskins", 50)];
    let [_, second, got] = sold(&noon, SKINS, &offers);
    assert_eq!((second, got), ([2, 1], [2, 1]));
}

#[test]
fn ck813_two_tanners_never_get_the_same_hide() {
    let mut noon = tanner(5000);
    let second = noon.place.buildings[noon.shop].clone();
    noon.place.buildings.push(second);
    for pop in &mut noon.place.pops {
        let job = pop.employment[noon.shop].clone();
        pop.employment.push(job);
    }
    let Noon { rules, place, shop } = &noon;
    let mut place = place.clone();
    let [hides, skins] = SKINS.map(|id| good(rules, id));
    place.pops[CLERGY].stock[hides] += 1;
    place.pops[THIRD].stock[skins] += 50;
    let day = PlaceDay::new_with(rules, &place, &place.prices_milli, Vec::new()).unwrap();
    let places = vec![place.clone()];
    let mut group = GroupMarket::new(rules, 0, &[0], places, vec![day], vec![vec![false]]);
    group.share_out_again().unwrap();
    group.run().unwrap();
    let after = &group.places[0];
    let got = [*shop, shop + 1].map(|at| {
        [hides, skins].map(|id| after.buildings[at].stock[id] - place.buildings[at].stock[id])
    });
    // One household pays for both. The first tanner's order takes the one hide, and the second asks for skins alone (CK-872).
    assert_eq!(got, [[1, 4], [0, 8]]);
    assert_eq!(
        after.pops[CLERGY].stock[hides],
        place.pops[CLERGY].stock[hides] - 1
    );
}

#[test]
fn ck813_a_hide_for_another_use_is_not_tanned_as_well() {
    let mut noon = tanner(5000);
    let mut kinds = noon.rules.buildings.iter_mut();
    let kind = kinds.find(|kind| kind.id == "farm").unwrap();
    let boiling = kind
        .methods
        .iter()
        .position(|item| item.id == "bone_boiling")
        .unwrap();
    let recipes = &mut kind.methods[boiling].recipes;
    recipes.truncate(1);
    recipes[0].input = crate::RecipeInput::Good("hides".into());
    recipes[0].extra_inputs.clear();
    // A hide for a hundred days of work.
    (recipes[0].input_units, recipes[0].input_denominator) = (1, 1);
    recipes[0].work_milli = 100_000;
    noon.rules = noon.rules.clone();
    let building = &mut noon.place.buildings[noon.shop];
    building.method_levels[boiling] = 1;
    crate::tests::sync_levels(&noon.rules, building);
    let plan = building_wants(&noon.rules, &noon.place, noon.shop);
    let hides = good(&noon.rules, "hides");
    let members = plan.choices[0].members.iter();
    let tanned: u64 = members
        .filter(|item| item.good == hides)
        .map(|item| item.wanted)
        .sum();
    let other = plan.wants[hides] - tanned;
    assert!(tanned == 2 && other > 0);
    // The other use has the hides first. One more is tanned, and skins fill the other two days.
    for (more, skins) in [(0, 8), (1, 4)] {
        let offers = [(CLERGY, "hides", other + more), (THIRD, "sheepskins", 50)];
        let [_, second, got] = sold(&noon, SKINS, &offers);
        assert_eq!(
            (second, got),
            ([other + more, skins], [other + more, skins])
        );
    }
}
