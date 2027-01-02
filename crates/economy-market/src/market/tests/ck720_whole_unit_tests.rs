//! CK-720: a payment in whole units is also fair when it is worth no more than the buyer's bid.

use super::ck656_fair_payment_tests::plain;
use super::*;
use crate::market::fair_payment::{Basket, PayGood, Terms, search};
use crate::market::testing::{Paid, deals, offer, quiet as noon, resident, wants};
use crate::swap_tests::{add_building, capacity, own};
use ck_economy::fixtures::good;
use ck_economy_consumption::fixtures::expeditions::two_places;
use ck_economy_consumption::fixtures::settle_the_rest;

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
        let running = |index: usize| crate::earnings_figures(&group.places[0].buildings[index]).0;
        assert_eq!((running(wright), running(kiln)), earned);
    }
}
