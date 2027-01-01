//! Fair payments: the bounded search, and one noon with a visiting merchant.

use super::*;
use crate::TradeOrders as _;
use crate::market::fair_payment::{Basket, PayGood, Terms, search};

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

/// Units by good.
pub(super) type Paid = Vec<(usize, u64)>;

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

#[test]
fn a_noon_refuses_unfair_payments_and_goes_on() {
    let mut rules = herd_rules();
    let mut state = two_places(&mut rules);
    let [barley, fish, oats, herbs] =
        ["barley", "white_fish", "oats", "herbs"].map(|id| good(&rules, id));
    spare(&rules, &mut state.places[1], THIRD, "oats", 2);
    state
        .order_trade(&rules, 0, PEASANT, the_plan(&rules, 6, 5), hours(at(10, 5)))
        .unwrap();
    for hour in 5..=11 {
        tick(&rules, &mut state, at(10, hour));
    }
    let trip = state.places[0].trade.expeditions[0].clone();
    let mut visit = Visit::new(&rules, &state.places[0], 0, trip).unwrap();
    visit.cargo[barley] = 1;
    let mut place = state.places[1].clone();
    // A buyer who holds none of what it wants values it at one and a half times these: the seller
    // counts barley at 100 and oats at 51.
    for (good, price) in [(barley, 67), (oats, 34), (fish, 60), (herbs, 70)] {
        place.prices_milli[good] = price;
    }
    let wants = |good, units: u128| Want {
        tier: 0,
        units,
        value: 1_000_000,
        funded: units,
        funded_value: 1_000_000,
        destination: Destination::Household(good),
    };
    let market = |wanted: [(usize, u64); 2]| {
        let mut visit = visit.clone();
        visit.expedition.plan.wanted.fill(0);
        for (good, units) in wanted {
            visit.expedition.plan.wanted[good] = units;
        }
        let day = PlaceDay::new_with(&rules, &place, &place.prices_milli, vec![visit]).unwrap();
        let mut group = GroupMarket::new(
            &rules,
            1,
            &[1],
            vec![place.clone()],
            vec![day],
            vec![vec![false]],
        );
        let book = &mut group.days[0].book;
        let rows = book.funded.as_mut().unwrap();
        rows[CLERGY] = vec![wants(barley, 1), wants(oats, 2)];
        rows[THIRD] = vec![wants(fish, 1)];
        for (pop, good, units) in [(CLERGY, barley, 1), (CLERGY, oats, 2), (THIRD, fish, 1)] {
            book.target[pop][good] = units;
        }
        group
    };
    let find = |group: &GroupMarket<'_>, kind: ParticipantKind| {
        group
            .participants
            .iter()
            .position(|part| part.kind == kind)
            .unwrap()
    };
    let merchant = |group: &GroupMarket<'_>| {
        group
            .participants
            .iter()
            .position(|part| part.is_caravan())
            .unwrap()
    };
    let sale = |group: &GroupMarket<'_>, id, good, ask, amount| Sale {
        id,
        seller: find(group, ParticipantKind::Pop(CLERGY)),
        local_place: 0,
        good,
        pm: 1000,
        animals: Vec::new(),
        ask,
        amount,
        bids: Vec::new(),
    };

    // The merchant's one bushel is worth 100: too much for the fish at 40, which it values at 90, and fair for herbs at 95.
    let mut group = market([(fish, 1), (herbs, 1)]);
    group.sales = vec![sale(&group, 0, fish, 40, 1), sale(&group, 1, herbs, 95, 1)];
    let buyer = merchant(&group);
    group.place_bid_turn(1, buyer, None).unwrap();
    assert!(group.sales[0].bids.is_empty());
    assert_eq!(group.settle_round(1).unwrap(), 1);
    assert_eq!((group.trace[0].good, group.trace[0].quantity), (herbs, 1));
    assert_eq!(group.trace[0].payment, vec![(barley, 1)]);

    // The merchant could pay 50 for two fish, but the second bid of 60 sets the price, and one fish is worth 90 to it.
    let mut group = market([(fish, 2), (herbs, 0)]);
    let buyer = merchant(&group);
    let next = find(&group, ParticipantKind::Pop(THIRD));
    let mut fish_sale = sale(&group, 0, fish, 50, 2);
    fish_sale.bids = [(buyer, 100, 2), (next, 60, 1)]
        .map(|(buyer, quote, want)| Bid::new(buyer, quote, want))
        .to_vec();
    group.sales = vec![fish_sale];
    assert_eq!(group.settle_round(1).unwrap(), 1);
    let visit = &group.days[0].visitors[0];
    assert_eq!((visit.cargo[barley], visit.received[fish]), (1, 0));
    assert!(!visit.pool_barred && !visit.traded_today);
    let fill = &group.trace[0];
    assert_eq!(fill.buyer, ParticipantKind::Pop(THIRD));
    assert_eq!((fill.quantity, fill.price_milli), (1, 50));
    assert_eq!(fill.payment, vec![(oats, 1)]);
}
