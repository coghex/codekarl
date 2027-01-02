//! Fair payments: the bounded search, and one noon with a visiting merchant.

use crate::market::fair_payment::{Basket, PayGood, Terms, search};
use crate::market::testing::Paid;

type Check = fn(u64, &Basket) -> bool;

/// Name, each good's worth and most units, price, starting amount, room, and the expected trade.
type Case = (
    &'static str,
    &'static [(u128, u128)],
    u128,
    u64,
    Check,
    Option<(u64, Paid)>,
);

pub(super) fn plain(basket: &Basket) -> Paid {
    basket
        .iter()
        .map(|&(ware, units)| (ware.good, units))
        .collect()
}

const FARM: &[(u128, u128)] = &[(115_000, 10), (8_000, 40)];

fn paid(basket: &Basket, good: usize) -> u64 {
    basket
        .iter()
        .find(|leg| leg.0.good == good)
        .map_or(0, |leg| leg.1)
}

fn free(good: usize, worth: u128, most: u128) -> PayGood {
    PayGood {
        ware: good.into(),
        worth,
        most,
        held: false,
    }
}

#[test]
fn search_finds_a_fair_payment_or_buys_nothing() {
    let any: Check = |_, _| true;
    let cases: &[Case] = &[
        (
            "5 beams",
            FARM,
            40_000,
            5,
            any,
            Some((5, vec![(0, 1), (1, 11)])),
        ),
        ("20 straw", FARM, 830, 20, any, Some((19, vec![(1, 2)]))),
        ("5 straw", FARM, 830, 5, any, None),
        (
            "a tenth over",
            &[(100, 1)],
            90,
            1,
            any,
            Some((1, vec![(0, 1)])),
        ),
        ("more than a tenth", &[(100, 1)], 89, 1, any, None),
        ("free", &[(100, 1)], 0, 3, any, Some((3, Vec::new()))),
        (
            "of two equal goods the earlier tops up",
            &[(100, 1), (30, 9), (30, 9)],
            57,
            1,
            any,
            Some((1, vec![(1, 2)])),
        ),
        (
            "without the first good",
            &[(70, 9), (50, 9)],
            100,
            1,
            any,
            Some((1, vec![(1, 2)])),
        ),
        (
            "tight market, an accepted miss",
            &[(100, 9)],
            60,
            5,
            |q, basket| q + paid(basket, 0) <= 5,
            None,
        ),
        (
            "tight seller's room",
            &[(100, 9), (20, 9)],
            60,
            5,
            |_, basket| paid(basket, 0) <= 1,
            Some((2, vec![(0, 1), (1, 1)])),
        ),
        (
            "tight buyer's room",
            &[(100, 9), (20, 9)],
            60,
            3,
            |q, basket| 2 * q <= paid(basket, 0) + 10 * paid(basket, 1),
            Some((2, vec![(0, 1), (1, 1)])),
        ),
    ];
    for (name, goods, price, start, check, expected) in cases {
        let goods: Vec<PayGood> = goods
            .iter()
            .enumerate()
            .map(|(good, &(worth, most))| free(good, worth, most))
            .collect();
        // A bid at the price leaves only the tenth.
        let terms = Terms {
            price: *price,
            bid: *price,
        };
        let found = search(&goods, terms, *start, false, |q, basket, _| {
            Ok(check(q, basket).then(|| (q, plain(basket))))
        });
        assert_eq!(&found.unwrap(), expected, "{name}");
    }

    let mut tested = 0;
    let goods = [free(0, 10, u64::MAX.into())];
    let found = search(
        &goods,
        Terms { price: 10, bid: 10 },
        u64::MAX,
        false,
        |_, _, _| {
            tested += 1;
            Ok(None::<()>)
        },
    );
    assert_eq!((found.unwrap(), tested), (None, 24));
}
