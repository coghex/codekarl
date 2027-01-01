//! CK-720: a payment in whole units is also fair when it is worth no more than the buyer's bid.

use super::ck656_fair_payment_tests::{Paid, plain};
use super::*;
use crate::TradeOrders as _;
use crate::fixtures::settle_the_rest;
use crate::market::fair_payment::{Basket, PayGood, Terms, search};
use crate::swap_tests::{add_building, capacity, own};

const ANY: fn(u64, &Basket) -> bool = |_, _| true;

/// The amount found, its payment and what the deal is worth, and the amounts that reached the check.
fn find(
    goods: &[(u128, u128)],
    (price, bid): (u128, u128),
    start: u64,
    check: impl Fn(u64, &Basket) -> bool,
) -> (Option<(u64, Paid, u128)>, Vec<u64>) {
    let goods = goods
        .iter()
        .enumerate()
        .map(|(good, &(worth, most))| PayGood {
            ware: good.into(),
            worth,
            most,
            held: false,
        })
        .collect::<Vec<_>>();
    let mut checked = Vec::new();
    let found = search(
        &goods,
        Terms { price, bid },
        start,
        false,
        |q, basket, value| {
            checked.push(q);
            Ok(check(q, basket).then(|| (q, plain(basket), value)))
        },
    );
    (found.unwrap(), checked)
}

#[test]
fn ck720_a_payment_may_reach_the_bid_where_none_is_within_a_tenth() {
    // Barley worth 173 and an amount asked at 50 each, for one good and then with a second one beside it.
    let one: &[_] = &[(173, 10)];
    for (bid, start, expected) in [
        (150, 4, Some((4, vec![(0, 2)], 346))),
        (80, 4, Some((3, vec![(0, 1)], 173))),
        (50, 4, None),
        (86, 2, None),
        (87, 2, Some((2, vec![(0, 1)], 173))),
    ] {
        assert_eq!(find(one, (50, bid), start, ANY).0, expected, "{bid}");
    }
    let honey: &[_] = &[(173, 10), (40, 10)];
    assert_eq!(
        find(honey, (50, 150), 4, ANY).0,
        Some((4, vec![(0, 1), (1, 1)], 200)),
        "a payment within a tenth comes first and keeps the price"
    );
    let dear_honey: &[_] = &[(173, 10), (80, 5)];
    assert_eq!(
        find(dear_honey, (50, 150), 4, ANY).0,
        Some((4, vec![(1, 3)], 240))
    );

    // Where the first amount has a payment within a tenth, the bid changes nothing.
    for (goods, price, start, basket) in [
        (
            &[(115_000, 10), (8_000, 40)][..],
            40_000,
            5,
            vec![(0, 1), (1, 11)],
        ),
        (&[(100, 1)], 90, 1, vec![(0, 1)]),
        (&[(70, 9), (50, 9)], 100, 1, vec![(1, 2)]),
    ] {
        for bid in [price, price * 10] {
            let expected = Some((start, basket.clone(), price * u128::from(start)));
            assert_eq!(find(goods, (price, bid), start, ANY).0, expected);
        }
    }
}

#[test]
fn ck720_one_payment_decides_an_amount_and_the_tries_stay_bounded() {
    let dear_honey: &[_] = &[(173, 10), (80, 5)];
    let (found, checked) = find(dear_honey, (50, 150), 4, |_, basket| {
        plain(basket) != [(1, 3)]
    });
    assert_eq!(found, Some((3, vec![(1, 2)], 150)));
    assert_eq!(checked, [4, 3]);
    // Two units for five are refused, and the four that one unit pays for exactly are still found.
    let (found, checked) = find(&[(100, 2)], (25, 60), 5, |_, basket| {
        plain(basket) != [(0, 2)]
    });
    assert_eq!(found, Some((4, vec![(0, 1)], 100)));
    assert_eq!(checked, [5, 4]);

    let one: &[_] = &[(173, 10)];
    let six = Some((6, vec![(0, 2)], 346));
    let up_to_six = find(one, (50, 150), 8, |q, _| q <= 6);
    assert_eq!(up_to_six, (six.clone(), vec![8, 6, 7]));
    assert_eq!(find(one, (50, 60), 8, ANY), (six, vec![6]));

    let three: &[_] = &[(1_730, 10), (800, 5), (700, 5)];
    let (found, checked) = find(three, (50, 1_000), 31, |q, _| q <= 1);
    assert_eq!((found, checked), (None, vec![31, 15, 7, 3]));
    assert_eq!(
        find(three, (50, 1_000), 15, |q, _| q <= 1).0,
        Some((1, vec![(2, 1)], 700))
    );
    let two: &[_] = &[(1_730, 10), (800, 5)];
    let last = find(two, (50, 1_000), 46, |q, _| q <= 1);
    let expected = Some((1, vec![(1, 1)], 800));
    assert_eq!(last, (expected, vec![46, 23, 16, 8, 4, 2, 1]));
}

/// Monks with herbs to spare who want barley, labourers with barley who lack herbs, and a visiting trader like them.
struct Fair {
    rules: Rules,
    place: PlaceState,
    visit: Visit,
    barley: usize,
    herbs: usize,
}

impl Fair {
    fn new() -> Self {
        let mut rules = herd_rules();
        let mut state = two_places(&mut rules);
        let (barley, herbs) = (good(&rules, "barley"), good(&rules, "herbs"));
        state
            .order_trade(&rules, 0, PEASANT, the_plan(&rules, 6, 5), hours(at(10, 5)))
            .unwrap();
        for hour in 5..=11 {
            tick(&rules, &mut state, at(10, hour));
        }
        let trip = state.places[0].trade.expeditions[0].clone();
        let mut visit = Visit::new(&rules, &state.places[0], 0, trip).unwrap();
        visit.cargo.fill(0);
        visit.cargo[barley] = 10;
        visit.expedition.plan.wanted.fill(0);
        let mut place = state.places.remove(1);
        capacity(&mut rules, &mut place, PEASANT, 1_000_000_000);
        settle_the_rest(&rules, &mut place, &[]);
        spare(&rules, &mut place, CLERGY, "herbs", 20);
        spare(&rules, &mut place, THIRD, "barley", 10);
        place.pops[CLERGY].stock[barley] = 0;
        place.pops[THIRD].stock[herbs] = 0;
        // The monks count a bushel as 173, whether they want one or ten of the thousand they aim for.
        place.prices_milli[barley] = 173;
        Self {
            rules,
            place,
            visit,
            barley,
            herbs,
        }
    }

    /// The market at a price of herbs. The visitor and the labourers each want four, and the visitor has `received` as many as
    /// that before.
    fn market(&self, herbs_price: u64, received: u64, barley_wanted: u128) -> GroupMarket<'_> {
        let mut place = self.place.clone();
        place.prices_milli[self.herbs] = herbs_price;
        let mut visit = self.visit.clone();
        visit.expedition.plan.wanted[self.herbs] = 4 + received;
        visit.expedition.received[self.herbs] = received;
        let mut group = noon(&self.rules, &place, vec![visit]);
        wants(&mut group, CLERGY, self.barley, barley_wanted, 1000);
        wants(&mut group, THIRD, self.herbs, 4, 4);
        group
    }

    /// Puts four herbs of the monks on sale at 50.
    fn offer(&self, group: &mut GroupMarket<'_>, bids: &[(usize, u128)]) {
        let bids = bids
            .iter()
            .map(|&(buyer, quote)| Bid::new(buyer, quote, 4))
            .collect();
        offer(group, CLERGY, self.herbs, bids);
    }
}

pub(super) fn noon<'a>(
    rules: &'a Rules,
    place: &PlaceState,
    visits: Vec<Visit>,
) -> GroupMarket<'a> {
    let day = PlaceDay::new_with(rules, place, &place.prices_milli, visits).unwrap();
    let places = vec![place.clone()];
    let mut group = GroupMarket::new(rules, 1, &[1], places, vec![day], vec![vec![false]]);
    let book = &mut group.days[0].book;
    book.funded.iter_mut().flatten().for_each(Vec::clear);
    book.hungry.fill(false);
    group
}

pub(super) fn wants(
    group: &mut GroupMarket<'_>,
    pop: usize,
    good: usize,
    units: u128,
    target: u128,
) {
    let book = &mut group.days[0].book;
    book.funded.as_mut().unwrap()[pop].push(Want {
        tier: 0,
        units,
        value: 1_000_000,
        funded: units,
        funded_value: 1_000_000,
        destination: Destination::Household(good),
    });
    book.target[pop][good] = target;
}

fn offer(group: &mut GroupMarket<'_>, seller: usize, good: usize, bids: Vec<Bid>) {
    group.sales = vec![Sale {
        id: 0,
        seller: resident(group, seller),
        local_place: 0,
        good,
        pm: 1000,
        animals: Vec::new(),
        ask: 50,
        amount: 4,
        bids,
    }];
}

pub(super) fn resident(group: &GroupMarket<'_>, pop: usize) -> usize {
    let kind = ParticipantKind::Pop(pop);
    let mut parts = group.participants.iter();
    parts.position(|part| part.kind == kind).unwrap()
}

fn visitor(group: &GroupMarket<'_>) -> usize {
    let mut parts = group.participants.iter();
    parts.position(|part| part.is_caravan()).unwrap()
}

/// A deal's amount, price, value and payment.
type Deal = (u64, u128, u128, Paid);

fn deals(group: &GroupMarket<'_>) -> Vec<Deal> {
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
        .collect()
}

#[test]
fn ck720_a_visitor_and_a_neighbour_buy_with_whole_bushels() {
    let fair = Fair::new();
    for visiting in [true, false] {
        let mut group = fair.market(100, 0, 10);
        fair.offer(&mut group, &[]);
        let buyer = if visiting {
            visitor(&group)
        } else {
            resident(&group, THIRD)
        };
        group.place_bid_turn(1, buyer, None).unwrap();
        assert_eq!(group.sales[0].bids[0].quote, 150);
        assert_eq!(group.settle_round(1).unwrap(), 1);
        assert_eq!(deals(&group), [(4, 50, 346, vec![(fair.barley, 2)])]);
        assert_eq!(group.sales[0].amount, 0);
    }

    // A seller with room for one bushel in its plans sells what one bushel pays for.
    let mut group = fair.market(100, 0, 1);
    let buyer = visitor(&group);
    fair.offer(&mut group, &[(buyer, 150)]);
    assert_eq!(group.settle_round(1).unwrap(), 1);
    assert_eq!(deals(&group), [(3, 50, 173, vec![(fair.barley, 1)])]);
}

#[test]
fn ck720_the_second_bid_is_the_floor_and_the_winners_own_bid_the_ceiling() {
    let fair = Fair::new();
    for (bid, deal) in [
        (150, (4, 100, 519, vec![(fair.barley, 3)])),
        (120, (3, 100, 346, vec![(fair.barley, 2)])),
    ] {
        let mut group = fair.market(100, 0, 10);
        let bids = [(visitor(&group), bid), (resident(&group, THIRD), 100)];
        fair.offer(&mut group, &bids);
        group.settle_round(1).unwrap();
        assert_eq!(deals(&group)[0], deal);
        assert_eq!(
            group.trace[0].buyer,
            group.participants[visitor(&group)].kind
        );
    }
}

#[test]
fn ck720_a_full_pool_is_tried_with_the_bid_that_failed() {
    let fair = Fair::new();
    // The visitor first bid 150 and has half of what it wants, so it bids 80 now. The labourers' 70 is the price, at which no
    // amount fits. At 150 four herbs for two bushels would, and the pool would be blamed.
    let mut group = fair.market(64, 4, 10);
    let bids = [(visitor(&group), 150), (resident(&group, THIRD), 70)];
    fair.offer(&mut group, &bids);
    group.settle_round(1).unwrap();
    assert_eq!(deals(&group), [(3, 50, 173, vec![(fair.barley, 1)])]);
    assert_eq!(group.trace[0].buyer, ParticipantKind::Pop(THIRD));
    assert!(!group.days[0].visitors[0].pool_barred);

    // What is left of the pool fits a herb and a bushel, so the sale stays open, but a bushel is too much for one herb.
    let mut group = fair.market(100, 0, 10);
    let bids = [(visitor(&group), 150)];
    fair.offer(&mut group, &bids);
    let [herb, bushel] = [fair.herbs, fair.barley].map(|good| &fair.rules.goods[good]);
    group.days[0].pool = PlacePool {
        volume_ml: u128::from(herb.volume_ml) + u128::from(bushel.volume_ml),
        weight_g: u128::from(herb.weight_g) + u128::from(bushel.weight_g),
    };
    assert_eq!(group.settle_round(1).unwrap(), 0);
    assert_eq!(group.sales[0].amount, 4);
    assert!(group.days[0].visitors[0].pool_barred);

    // A sale that closes asks with the least of the bids: 55 finds no payment at 50, and 80 finds three for a bushel.
    for (herbs_price, barred) in [(44, false), (64, true)] {
        let mut group = fair.market(herbs_price, 4, 10);
        let bids = [(visitor(&group), 150)];
        fair.offer(&mut group, &bids);
        group.record_barred_closure(0).unwrap();
        assert_eq!(group.days[0].visitors[0].pool_barred, barred);
    }
}

#[test]
fn ck720_workshops_earn_what_was_paid() {
    let mut rules = herd_rules();
    let mut place = two_places(&mut rules).places.remove(1);
    capacity(&mut rules, &mut place, PEASANT, 1_000_000_000);
    settle_the_rest(&rules, &mut place, &[]);
    let [beam, lime, oats] = ["hewn_timber_hard", "lime", "oats"].map(|id| good(&rules, id));
    let [wright, kiln] = [("wright", CLERGY), ("lime_kiln", THIRD)].map(|(kind, owner)| {
        let index = add_building(&rules, &mut place, kind, 1);
        own(&mut place, index, owner, 1);
        place.buildings[index].opening_owner = Some(u32::try_from(owner).unwrap());
        index
    });
    for (good, price) in [(beam, 100), (lime, 173), (oats, 40)] {
        place.prices_milli[good] = price;
    }
    for pop in [CLERGY, THIRD] {
        for good in [beam, lime, oats] {
            place.pops[pop].stock[good] = 0;
        }
    }
    // Beams and lime from the households' own stores, whether oats may pay too, the payment, and what each workshop earns.
    for (own_beams, own_lime, with_oats, payment, earned) in [
        (0, 0, false, vec![(lime, 2)], (346, 346)),
        (1, 1, false, vec![(lime, 2)], (259, 173)),
        (0, 0, true, vec![(lime, 1), (oats, 1)], (200, 162)),
    ] {
        let mut place = place.clone();
        place.buildings[wright].stock[beam] = 200;
        place.buildings[kiln].stock[lime] = 200;
        let mut group = noon(&rules, &place, Vec::new());
        let own = [
            (CLERGY, beam, own_beams),
            (THIRD, lime, own_lime),
            (THIRD, oats, u64::from(with_oats)),
        ];
        for (pop, good, units) in own {
            group.places[0].pops[pop].stock[good] = units;
            group.days[0].book.holding[pop][good] = units.into();
            group.days[0].book.target[pop][good] = 0;
        }
        wants(&mut group, CLERGY, lime, 10, 1000);
        wants(&mut group, CLERGY, oats, 10, 1000);
        wants(&mut group, THIRD, beam, 4, 4);
        let bids = vec![Bid::new(resident(&group, THIRD), 150, 4)];
        offer(&mut group, CLERGY, beam, bids);
        assert_eq!(group.settle_round(1).unwrap(), 1);
        let value = if with_oats { 200 } else { 346 };
        assert_eq!(deals(&group), [(4, 50, value, payment)]);
        let running = |index: usize| group.places[0].buildings[index].earnings.figures().0;
        assert_eq!((running(wright), running(kiln)), earned);
    }
}
