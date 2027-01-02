//! CK-729: monks and nobles keep a store of light, tallow or beeswax, order what it lacks as one good and offer what is beyond it.

use super::*;
use crate::budget::Destination;
use crate::fixtures::{place, rules, shipped};
use crate::swap_tests::{capacity, small};
use ck_economy::fixtures::good;
use ck_economy_consumption::fixtures::settle_the_rest;

const TALLOW: &str = "tallow";
const WAX: &str = "beeswax";

/// The common rules, with the shipped comforts of monks and nobles.
fn light_rules() -> Rules {
    let (mut rules, shipped) = (rules(), shipped());
    for kind in ["clergy", "noble"] {
        let list = shipped.comfort_profiles[kind].clone();
        rules.comfort_profiles.insert(kind.into(), list);
    }
    rules.pop_types = shipped.pop_types;
    rules
}

/// Three households of this many people, the second of this kind, who have a year of everything and their comfort heat, but this
/// light and this much wood beyond the year's.
fn households(
    rules: &Rules,
    kind: &str,
    people: u64,
    light: &[(&str, u64)],
    wood: u64,
) -> PlaceState {
    let mut place = place(rules, 3);
    place.pops[CLERGY].kind = kind.into();
    small(&mut place, people);
    settle_the_rest(rules, &mut place, &[]);
    let hardwood = good(rules, "hardwood");
    let supply = rules.goods[hardwood].category_supplied("fuel", 1);
    for pop in 0..place.pops.len() {
        let comfort = fuel::comfort_target(rules, &place, &place.pops[pop]).unwrap();
        let heat = fuel::fuel_year_target(rules, &place, &place.pops[pop]).unwrap() + comfort;
        let pop = &mut place.pops[pop];
        for item in 0..rules.goods.len() {
            if rules.goods[item].category_supplied("fuel", 1) > 0 {
                pop.stock[item] = 0;
            }
        }
        pop.stock[good(rules, WAX)] = 0;
        pop.stock[hardwood] = u64::try_from(heat / supply).unwrap() + wood;
        pop.consumption.hearth_milli = u64::try_from(heat % supply).unwrap();
        pop.consumption.comfort_milli = u64::try_from(comfort).unwrap();
    }
    for &(id, units) in light {
        place.pops[CLERGY].stock[good(rules, id)] = units;
    }
    place
}

fn day(rules: &Rules, place: &PlaceState) -> PlaceDay {
    PlaceDay::new_with(rules, place, &place.prices_milli, Vec::new()).unwrap()
}

/// What the second household orders of tallow and of wax as a comfort, near its store and for the rest of it.
fn orders(rules: &Rules, place: &PlaceState) -> [[u128; 2]; 2] {
    let day = day(rules, place);
    let rows = &day.book.funded.as_ref().unwrap()[CLERGY];
    [TALLOW, WAX].map(|id| {
        [4, 5].map(|tier| {
            rows.iter()
                .filter(|row| {
                    row.tier == tier && row.destination == Destination::Household(good(rules, id))
                })
                .map(|row| row.units)
                .sum()
        })
    })
}

/// What a household offers of these goods of its own.
fn offers<const N: usize>(
    rules: &Rules,
    place: &PlaceState,
    pop: usize,
    ids: [&str; N],
) -> [u128; N] {
    let day = day(rules, place);
    let step = crate::daily_market_orders(rules, place).unwrap();
    ids.map(|id| {
        let item = good(rules, id);
        let own = day.book.raw_position(pop, item).spare;
        let others = (0..place.pops.len())
            .filter(|&other| other != pop)
            .map(|other| day.book.raw_position(other, item).spare)
            .sum::<u128>();
        assert_eq!(
            step.sell_units[item],
            own + others,
            "{id}: the price step sees the same"
        );
        own
    })
}

#[test]
fn ck729_the_store_is_ordered_as_the_good_cheapest_for_its_light() {
    let mut rules = light_rules();
    let monk = households(&rules, "clergy", 1, &[], 0);
    assert_eq!(orders(&rules, &monk), [[1, 1], [0, 0]], "1.92 of tallow");
    // Without a culture the rules' prices choose; make wax the cheaper there.
    let wax = good(&rules, WAX);
    rules.goods[wax].base_price = 149;
    let monk = households(&rules, "clergy", 1, &[], 0);
    assert_eq!(orders(&rules, &monk), [[0, 0], [1, 0]]);
    for kind in ["labourer", "peasant"] {
        let place = households(&rules, kind, 1, &[], 0);
        assert_eq!(orders(&rules, &place), [[0, 0], [0, 0]], "{kind}");
    }
}

#[test]
fn ck729_a_noble_wants_light_where_nobody_holds_any() {
    let rules = light_rules();
    let place = households(&rules, "noble", 1, &[], 0);
    assert_eq!(orders(&rules, &place), [[1, 2], [0, 0]], "2.016 of tallow");
}

#[test]
fn ck729_a_store_in_wax_orders_nothing_and_only_what_is_beyond_it_is_offered() {
    let rules = light_rules();
    for (held, offered) in [(1, 0), (2, 1)] {
        let place = households(&rules, "clergy", 1, &[(WAX, held)], 0);
        assert_eq!(orders(&rules, &place), [[0, 0], [0, 0]]);
        assert_eq!(offers(&rules, &place, CLERGY, [WAX]), [offered]);
    }
}

#[test]
fn ck729_tallow_in_the_store_is_not_offered_and_the_wood_offered_stays() {
    let rules = light_rules();
    for (kind, held, offered) in [("noble", 2, 0), ("noble", 5, 2), ("peasant", 5, 5)] {
        let place = households(&rules, kind, 1, &[(TALLOW, held)], 3);
        let offers = offers(&rules, &place, CLERGY, ["hardwood", TALLOW]);
        assert_eq!(offers, [3, offered], "{kind} with {held}");
    }
}

#[test]
fn ck729_light_alone_is_bid_for_against_the_store_and_heat_against_the_years_heat() {
    let rules = light_rules();
    let tallow = good(&rules, TALLOW);
    let bid = |place: &PlaceState| {
        let day = day(&rules, place);
        let target = day.book.price_target(&rules, CLERGY, tallow);
        let want = day.book.position(CLERGY, tallow).want;
        (want, target, willing_price(30_000, target, want))
    };
    let mut place = households(&rules, "clergy", 1, &[], 0);
    // Oats beyond their target pay for it.
    place.pops[CLERGY].stock[good(&rules, "oats")] += 500;
    assert_eq!(bid(&place), (2, 2, 45_000));
    place.pops[CLERGY].stock[good(&rules, "hardwood")] -= 1;
    let (_, target, price) = bid(&place);
    let heat = pop_fuel_target_heat(&rules, &place, &place.pops[CLERGY]).unwrap();
    assert_eq!(target, heat.div_ceil(22));
    assert!(price < 45_000);
}

#[test]
fn ck729_monks_buy_the_light_they_lack() {
    let mut rules = light_rules();
    let mut place = households(&rules, "clergy", 100, &[], 0);
    capacity(&mut rules, &mut place, PEASANT, 1_000_000_000);
    capacity(&mut rules, &mut place, CLERGY, 1_000_000_000);
    let [oats, tallow] = ["oats", TALLOW].map(|id| good(&rules, id));
    // The peasants can pay for oats with what this tallow is worth.
    place.pops[PEASANT].stock[tallow] = 900;
    place.pops[PEASANT].stock[oats] = 0;
    place.pops[CLERGY].stock[oats] += 500;
    // Their buildings lack nothing.
    for row in day(&rules, &place).book.funded.unwrap().iter().flatten() {
        if let Destination::BuildingInput { building, good } = row.destination {
            place.buildings[building].stock[good] += u64::try_from(row.units).unwrap();
        }
    }
    let first = day(&rules, &place);
    let places = vec![place.clone()];
    let mut group = GroupMarket::new(&rules, 0, &[0], places, vec![first], vec![vec![false]]);
    group.share_out_again().unwrap();
    group.run().unwrap();
    assert_eq!(group.places[0].pops[CLERGY].stock[tallow], 192);
    let book = &group.days[0].book;
    assert_eq!(
        book.raw_position(CLERGY, tallow),
        crate::swap::Position { spare: 0, want: 0 }
    );
}

#[test]
fn ck729_what_is_beyond_the_store_is_the_dearest_for_its_light() {
    let mut rules = light_rules();
    // Two of tallow at home and a pound of wax in the account: 5.08 beyond the store.
    let monk = |rules: &Rules| {
        let mut place = households(rules, "clergy", 1, &[(TALLOW, 2)], 0);
        let house = crate::swap_tests::add_building(rules, &mut place, "storehouse", 1);
        let mut accounts = crate::empty_storehouse_accounts(rules, 3);
        accounts.pops[CLERGY][good(rules, WAX)] = 1;
        place.buildings[house].storehouse_accounts = Some(accounts);
        place.buildings[house].stock.fill(0);
        place.buildings[house].stock[good(rules, WAX)] = 1;
        place
    };
    let own = |rules: &Rules| {
        let place = monk(rules);
        let day = day(rules, &place);
        [TALLOW, WAX].map(|id| day.book.raw_position(CLERGY, good(rules, id)).spare)
    };
    assert_eq!(own(&rules), [0, 1]);
    let tallow = good(&rules, TALLOW);
    rules.goods[tallow].base_price = 31;
    assert_eq!(own(&rules), [2, 0]);
}

#[test]
fn ck729_the_store_has_one_lack_whatever_its_members() {
    let rules = light_rules();
    // Three monks keep 5.76, of which 0.72 is near.
    let place = households(&rules, "clergy", 3, &[(WAX, 1), (TALLOW, 1)], 0);
    assert_eq!(orders(&rules, &place), [[0, 0], [0, 0]]);
    assert_eq!(offers(&rules, &place, CLERGY, [TALLOW, WAX]), [0, 0]);
    let place = households(&rules, "clergy", 3, &[(WAX, 1)], 0);
    assert_eq!(orders(&rules, &place), [[0, 1], [0, 0]]);
}
