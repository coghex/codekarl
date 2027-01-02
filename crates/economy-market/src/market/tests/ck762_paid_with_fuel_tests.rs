//! CK-762: a home that sells fuel from under its year is paid by all it wishes for its own home, not only by what its budget pays for.

use super::ck762_fuel_sale_tests::{Homes, alone, fuel_rules, held};
use super::*;
use crate::budget::Destination;
use crate::swap_tests::add_building;
use ck_economy::fixtures::good;
use ck_economy_consumption::fixtures::fuel_homes::homes;

/// The homes of the first cases, but the seller has nothing above its targets and lacks this much oats.
fn poor(rules: &Rules, list: Homes<'_>, lack: u64) -> PlaceState {
    let mut place = homes(rules, list);
    let seller = &mut place.pops[0].stock;
    seller[good(rules, "wool")] -= 90_000;
    let oats = &mut seller[good(rules, "oats")];
    *oats = *oats * 2 - lack;
    place
}

/// A lone place's market after the second sharing.
fn shared(rules: &Rules, place: PlaceState) -> GroupMarket<'_> {
    let mut group = open(rules, place);
    group.set_fuel_bars(None, vec![Vec::new()]).unwrap();
    group.share_out_again().unwrap();
    group.note_unpaid();
    group
}

fn open(rules: &Rules, place: PlaceState) -> GroupMarket<'_> {
    let day = PlaceDay::new_with(rules, &place, &place.prices_milli, Vec::new()).unwrap();
    GroupMarket::new(rules, 0, &[0], vec![place], vec![day], vec![vec![false]])
}

/// Gives the seller only these wishes: units wanted and units paid for.
fn wishes(group: &mut GroupMarket<'_>, list: &[(Destination, u128, u128)]) {
    let row = |&(destination, units, funded)| Want {
        tier: 0,
        units,
        value: units * 1000,
        funded,
        funded_value: funded * 1000,
        destination,
    };
    let book = &mut group.days[0].book;
    book.funded.as_mut().unwrap()[0] = list.iter().map(row).collect();
    for &(destination, ..) in list {
        if let Destination::Household(good) = destination {
            book.target[0][good] = 10_000;
        }
    }
    group.set_fuel_bars(None, vec![Vec::new()]).unwrap();
    group.note_unpaid();
}

/// What the seller's budget still pays for of a good, and all it still wishes for.
fn left(group: &GroupMarket<'_>, good: usize) -> (u128, u128) {
    let book = &group.days[0].book;
    let whole = book.whole_wishes(0);
    (book.position(0, good).want, book.whole_want(&whole, good))
}

fn part(group: &GroupMarket<'_>, pop: usize) -> usize {
    let mut parts = group.participants.iter();
    parts
        .position(|part| part.kind == ParticipantKind::Pop(pop))
        .unwrap()
}

/// Settles a sale of the first home's hardwood at 50 a load to these homes' bids.
fn settle(group: &mut GroupMarket<'_>, wood: usize, bids: &[(usize, u128)]) {
    let bids = bids.iter();
    let bids = bids
        .map(|&(pop, quote)| Bid::new(part(group, pop), quote, 1000))
        .collect();
    group.sales = vec![Sale {
        id: 0,
        seller: part(group, 0),
        local_place: 0,
        good: wood,
        pm: 1000,
        animals: Vec::new(),
        ask: 50,
        amount: 1000,
        bids,
    }];
    group.settle_round(1).unwrap();
}

#[test]
fn ck762_a_seller_with_nothing_to_spare_is_paid_with_what_it_lacks() {
    let rules = fuel_rules();
    let oats = good(&rules, "oats");
    let list: Homes<'_> = &[(10, 130), (2, 0), (1, 0)];
    let target = poor(&rules, list, 0).pops[0].stock[oats];
    let noon = |lack| {
        let done = alone(&rules, poor(&rules, list, lack));
        let place = &done.places[0];
        (held(&rules, place, "hardwood"), place.pops[0].stock[oats])
    };
    let (wood, after) = noon(target / 2);
    assert_eq!(wood, [106, 16, 8]);
    assert!((target - target / 2 + 1..=target).contains(&after));

    // Without a wish for what the others can give, nothing moves.
    assert_eq!(noon(0), (vec![130, 0, 0], target));
}

#[test]
fn ck762_a_wish_is_filled_once() {
    let rules = fuel_rules();
    let [oats, wood] = ["oats", "hardwood"].map(|id| good(&rules, id));
    let list: Homes<'_> = &[(10, 130), (2, 0), (1, 0)];
    let target = poor(&rules, list, 0).pops[0].stock[oats];
    let place = poor(&rules, list, 80);
    let mut group = shared(&rules, place);
    assert_eq!(left(&group, oats), (0, 80));
    group.run().unwrap();
    let place = &group.places[0];
    let sold = 130 - place.pops[0].stock[wood];
    assert!((1..=8).contains(&sold), "{sold}");
    let received = place.pops[0].stock[oats] - (target - 80);
    assert!(received <= 80);
    assert_eq!(left(&group, oats), (0, u128::from(80 - received)));

    // Ten wished for and four paid: a home above the bar buys three loads of surplus, and one under it five from under the year.
    let mut place = poor(&rules, &[(10, 1003), (10, 500), (2, 11), (2, 0)], 100);
    (place.prices_milli[oats], place.prices_milli[wood]) = (50, 60);
    let mut group = open(&rules, place);
    wishes(&mut group, &[(Destination::Household(oats), 10, 4)]);
    settle(&mut group, wood, &[(1, 50)]);
    assert_eq!(left(&group, oats), (1, 7));
    settle(&mut group, wood, &[(2, 49)]);
    assert_eq!(left(&group, oats), (1, 7), "a bid that fails spends none");
    settle(&mut group, wood, &[(2, 50)]);
    assert_eq!(left(&group, oats), (0, 2));
    settle(&mut group, wood, &[(3, 50)]);
    assert_eq!(left(&group, oats), (0, 0));
    assert_eq!(
        held(&rules, &group.places[0], "hardwood"),
        [993, 503, 16, 2]
    );
}

#[test]
fn ck762_only_wishes_for_its_own_home_are_read_whole() {
    let rules = fuel_rules();
    let [fleece, wood] = ["wool", "hardwood"].map(|id| good(&rules, id));
    let sold = |wish: fn(usize, usize) -> Destination| {
        let mut place = poor(&rules, &[(10, 130), (2, 0)], 0);
        place.pops[1].stock[fleece] += 10_000;
        crate::fixtures::set_price(&rules, &mut place, "wool", 40);
        let camp = add_building(&rules, &mut place, "lumber_camp", 1);
        let mut group = open(&rules, place);
        wishes(&mut group, &[(wish(camp, fleece), 100_000, 0)]);
        group.run().unwrap();
        130 - group.places[0].pops[0].stock[wood]
    };
    assert_eq!(
        sold(|building, good| Destination::BuildingInput { building, good }),
        0
    );
    assert_eq!(sold(|_, good| Destination::Household(good)), 16);
}

#[test]
fn ck762_a_payment_in_whole_units_may_cross_the_year() {
    // One load is a surplus and one is from under the year. The only payment is one unit worth 173, for two loads at 50.
    let rules = fuel_rules();
    let [oats, wood] = ["oats", "hardwood"].map(|id| good(&rules, id));
    let deal = |quote| {
        let mut place = poor(&rules, &[(10, 1001), (2, 14)], 100);
        (place.prices_milli[oats], place.prices_milli[wood]) = (173, 60);
        let mut group = open(&rules, place);
        wishes(&mut group, &[(Destination::Household(oats), 10, 0)]);
        settle(&mut group, wood, &[(1, quote)]);
        let fills = group.trace.iter();
        fills
            .map(|fill| {
                (
                    fill.quantity,
                    fill.price_milli,
                    fill.value_milli,
                    fill.payment.clone(),
                )
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(deal(86), []);
    assert_eq!(deal(87), [(2, 50, 173, vec![(oats, 1)])]);
}

#[test]
fn ck762_a_surplus_is_paid_for_by_the_budget_alone() {
    let rules = fuel_rules();
    let [oats, fleece, wood] = ["oats", "wool", "hardwood"].map(|id| good(&rules, id));
    // The seller has one load of surplus. Its budget pays for wool, which only the second home has, and not for oats.
    let noon = |held_by_third, bids: &[(usize, u128)]| {
        let mut place = poor(&rules, &[(10, 1001), (10, 500), (2, held_by_third)], 100);
        place.pops[1].stock[fleece] += 1000;
        for (item, price) in [(oats, 50), (fleece, 50), (wood, 60)] {
            place.prices_milli[item] = price;
        }
        let mut group = open(&rules, place);
        let list = [
            (Destination::Household(fleece), 5, 5),
            (Destination::Household(oats), 10, 0),
        ];
        wishes(&mut group, &list);
        settle(&mut group, wood, bids);
        let prices: Vec<_> = group.trace.iter().map(|fill| fill.price_milli).collect();
        (held(&rules, &group.places[0], "hardwood"), prices)
    };
    // With room for one load the cold home could only have the surplus, so its bid neither wins nor sets the price.
    assert_eq!(noon(15, &[(2, 80)]), (vec![1001, 500, 15], vec![]));
    assert_eq!(
        noon(15, &[(2, 80), (1, 60)]),
        (vec![1000, 501, 15], vec![50])
    );
    // With room for two it reaches under the year.
    assert_eq!(noon(14, &[(2, 80)]), (vec![999, 500, 16], vec![50]));
}

#[test]
fn ck762_a_deal_that_shrinks_to_the_surplus_is_bid_for_anew() {
    // The market has room for one load and one good against it, so the cold home can have the one load of surplus and no more.
    let rules = fuel_rules();
    let [oats, fleece, wood] = ["oats", "wool", "hardwood"].map(|id| good(&rules, id));
    let noon = |below: u128| {
        let mut place = poor(&rules, &[(10, 1001), (10, 500), (2, 14)], 100);
        place.pops[1].stock[fleece] += 1000;
        place.pops[2].stock[fleece] += 1;
        for (item, price) in [(oats, 50), (fleece, 50), (wood, 60)] {
            place.prices_milli[item] = price;
        }
        let mut group = open(&rules, place);
        let list = [
            (Destination::Household(fleece), 5, 5),
            (Destination::Household(oats), 10, 0),
        ];
        wishes(&mut group, &list);
        let [seller, cold] = [0, 2].map(|pop| part(&group, pop));
        let worth = group.seller_valuation(cold, seller, wood).unwrap();
        let paid = worth.total_worth;
        assert!((50..80).contains(&paid), "{paid}");
        group.days[0].pool.weight_g = 2;
        settle(&mut group, wood, &[(2, 80), (1, paid - below)]);
        held(&rules, &group.places[0], "hardwood")
    };
    // What the seller's budget pays for is all the cold home can bid with, so a home with an earlier turn wins the tie.
    assert_eq!(noon(0), [1000, 501, 14]);
    // The cold home still wins with the better bid.
    assert_eq!(noon(1), [1000, 500, 15]);
}

#[test]
fn ck762_a_bulky_paid_wish_does_not_close_the_sale() {
    let mut rules = fuel_rules();
    let [oats, fleece, wood] = ["oats", "wool", "hardwood"].map(|id| good(&rules, id));
    rules.goods[fleece].volume_ml = 2_000_000_000;
    let mut place = poor(&rules, &[(10, 130), (2, 0)], 1000);
    for pop in &mut place.pops {
        pop.stock[fleece] = 0;
    }
    let mut group = open(&rules, place);
    let list = [
        (Destination::Household(fleece), 1, 1),
        (Destination::Household(oats), 1000, 0),
    ];
    wishes(&mut group, &list);
    group.run().unwrap();
    assert_eq!(group.places[0].pops[1].stock[wood], 16);
}
