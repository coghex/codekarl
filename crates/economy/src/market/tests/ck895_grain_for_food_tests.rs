//! Grain of the last resort for food, as the market itself has it after each deal (CK-895).

use super::ck720_whole_unit_tests::{noon as quiet, resident, wants};
use super::ck762_fuel_sale_tests::{alone, market, merchant};
use super::*;
use crate::contracts::PlaceEstateLocks;
use crate::fixtures::noon;
use crate::food_plan::{GrainPlace, kept_at};
use crate::swap_tests::grain_for_food::{HOME, SELLER, barter};

#[test]
fn ck895_a_caravan_takes_no_more_grain_than_it_lacks() {
    // Of two bushels the home keeps one. Both together are worth a bag to the merchant, if it lacks two of them.
    // It asks half of the day's price, and pays more for grain the more it still lacks: 150 for a bushel, and 116 or 125 if it has some.
    for (wanted, had, price, deal) in [
        (1, 0, 600_000, false),
        (2, 0, 600_000, true),
        (3, 2, 464_000, false),
        (4, 2, 500_000, true),
    ] {
        let mut case = barter(2, 2, 0, 0);
        case.place.now = ck_sim::GameTime::from_date(noon(768, 9, 30)).unwrap();
        case.place.trade.jobs.clear();
        let locks = PlaceEstateLocks::default();
        let kept = kept_at(&case.rules, &case.place, HOME, &locks).unwrap();
        assert_eq!(kept.for_food(), [(GrainPlace::Store, case.oats, 1)]);
        case.place.prices_milli[case.oats] = 100_000;
        case.place.prices_milli[case.meal] = price;
        let mut visit = merchant(&case.rules);
        let trip = &mut visit.expedition;
        for row in [
            &mut visit.cargo,
            &mut visit.received,
            &mut trip.cargo,
            &mut trip.sold,
            &mut trip.received,
            &mut trip.received_live,
            &mut trip.plan.wanted,
        ] {
            row.clear();
            row.resize(case.rules.goods.len(), 0);
        }
        visit.cargo[case.meal] = 1;
        (trip.plan.wanted[case.oats], trip.received[case.oats]) = (wanted, had);
        let place = case.place.clone();
        let done = market(
            &case.rules,
            vec![place],
            vec![vec![false]],
            vec![visit],
            false,
            None,
        );
        let found: Vec<_> = done.trace.iter().map(|fill| fill.payment.clone()).collect();
        // The free bushel and the kept one are two rows of the same payment.
        let pays = if deal {
            vec![vec![(case.oats, 1), (case.oats, 1)]]
        } else {
            vec![]
        };
        assert_eq!(found, pays, "{wanted} {had}");
        let stock = &done.places[0].pops[HOME].stock;
        assert_eq!(
            [case.oats, case.meal].map(|at| stock[at]),
            if deal { [0, 1] } else { [2, 0] }
        );
        let trip = &done.days[0].as_ref().unwrap().visitors[0].expedition;
        assert_eq!(trip.received[case.oats], had + if deal { 2 } else { 0 });
    }
}

#[test]
fn ck895_both_homes_are_reckoned_again_after_a_deal() {
    let locks = PlaceEstateLocks::default();
    for wanted in [0, 1, 5, 6, 20] {
        let case = barter(2, 13, 50, wanted);
        let before = kept_at(&case.rules, &case.place, HOME, &locks).unwrap();
        let done = alone(&case.rules, case.place.clone());
        assert_eq!(done.trace.is_empty(), wanted == 0);
        let day = done.days[0].as_ref().unwrap();
        for pop in [HOME, SELLER] {
            let now = kept_at(&case.rules, &done.places[0], pop, &locks).unwrap();
            assert_eq!(day.parts.food.home(pop).unwrap().grain, now, "{wanted}");
            if pop == HOME {
                assert_eq!(now == before, wanted == 0);
                let stock = done.places[0].pops[pop].stock[case.oats];
                let free = u128::from(stock - now.of(case.oats, true));
                assert_eq!(
                    day.book.raw_position(pop, case.oats).spare,
                    free,
                    "{wanted}"
                );
            }
        }
    }
}

#[test]
fn ck895_the_owners_of_a_barn_are_reckoned_again_after_a_deal_of_one() {
    // The third home has other food. With or without flour that it was promised of the same barn, and with unequal shares.
    for shares in [[1, 1], [3, 1], [1, 3]] {
        for (flour, wanted) in [(0, 4), (0, 20), (20, 4), (20, 20)] {
            let mut case = barter(3, 0, 50, wanted);
            let farm = crate::swap_tests::add_building(&case.rules, &mut case.place, "farm", 1);
            for (pop, share) in [HOME, 2].into_iter().zip(shares) {
                crate::swap_tests::own(&mut case.place, farm, pop, share);
            }
            case.place.buildings[farm].stock[case.oats] = 26;
            if flour > 0 {
                let mut bags = case.bags(3, &[(GrainPlace::Share(farm), flour)]);
                bags.pop = 2;
                bags.grain[0].source.pop = 2;
                assert_eq!(case.accept(&[bags], &[]).unwrap()[0].bags, flour);
            }
            let done = alone(&case.rules, case.place.clone());
            assert!(!done.trace.is_empty(), "{shares:?} {flour} {wanted}");
            let day = done.days[0].as_ref().unwrap();
            let lots = day.parts.food.left();
            let left = done.places[0].buildings[farm].stock[case.oats];
            assert_eq!(lots.free(farm, case.oats), Some(left));
            for pop in [HOME, 2] {
                let place = &done.places[0];
                let now = crate::food_plan::kept_with(&case.rules, place, pop, lots).unwrap();
                assert_eq!(day.parts.food.home(pop).unwrap().grain, now);
                let spare =
                    lots.of(farm, pop, case.oats) - now.at(GrainPlace::Share(farm), case.oats);
                assert_eq!(day.parts.spare[farm][pop][case.oats], spare.into());
            }
            // The mill still has its four bushels of the third home's share, when the barn is divided again.
            if flour > 0 {
                let again = crate::food_lots::FoodLots::divide(
                    &case.rules,
                    &done.places[0],
                    &case.place.prices_milli,
                );
                assert!(
                    again.unwrap().of(farm, 2, case.oats) >= 4,
                    "{shares:?} {wanted}"
                );
            }
        }
    }
}

/// Puts goods of homes on sale, lets one home bid for the last of them, and gives what was sold, what was paid and what is still on offer.
fn settle(
    group: &mut GroupMarket<'_>,
    offers: &[(usize, usize, u128)],
    buyer: usize,
) -> (u64, Vec<(usize, u64)>, Vec<u128>) {
    let sale = |(id, &(pop, good, amount)): (usize, &(usize, usize, u128))| {
        let seller = resident(group, pop);
        Sale {
            id,
            seller,
            local_place: 0,
            good,
            pm: 1000,
            animals: Vec::new(),
            ask: group.participant_asking_price(seller, good, amount),
            amount,
            bids: Vec::new(),
        }
    };
    group.sales = offers.iter().enumerate().map(sale).collect();
    let buyer = resident(group, buyer);
    group.place_bid_turn(1, buyer, None).unwrap();
    assert_eq!(group.settle_round(1).unwrap(), 1);
    let fill = group.trace.last().unwrap();
    let open = group.sales.iter().map(|sale| sale.amount).collect();
    (fill.quantity, fill.payment.clone(), open)
}

/// The market of a lone place as it stands when every home knows what it may spend.
fn budgeted(case: &crate::food_plan::reader_tests::Case) -> GroupMarket<'_> {
    let place = case.place.clone();
    let day = PlaceDay::new_with_locks_and_orders(
        &case.rules,
        &place,
        &place.prices_milli,
        Vec::new(),
        None,
        PlaceEstateLocks::default(),
        None,
        true,
    );
    let days = vec![day.unwrap()];
    let mut group = GroupMarket::new(&case.rules, 1, &[1], vec![place], days, vec![vec![false]]);
    group.share_out_again().unwrap();
    group
}

#[test]
fn ck895_what_is_on_offer_loses_what_has_left_only_once() {
    // A home with other food sells ten bushels to two homes one after the other, or has them on offer and pays wool with some of them.
    let mut case = barter(3, 10, 0, 0);
    case.feed(HOME, 400);
    let wool = good(&case.rules, "wool");
    case.place.pops[2].stock[wool] = 500;
    case.rules.goods[wool].pop_limit_milli = 1_000_000;
    case.rules.goods[wool].stacked_outside = true;
    case.rules = case.rules.clone();
    (
        case.place.prices_milli[case.oats],
        case.place.prices_milli[wool],
    ) = (100, 100);
    let day = || {
        let mut group = quiet(&case.rules, &case.place, Vec::new());
        wants(&mut group, HOME, wool, 100, 1000);
        wants(&mut group, SELLER, case.oats, 4, 4);
        wants(&mut group, 2, case.oats, 6, 6);
        group
    };
    let mut group = day();
    let (sold, _, open) = settle(&mut group, &[(HOME, case.oats, 10)], SELLER);
    assert_eq!((sold, open), (4, vec![6]));
    let (sold, _, open) = settle(&mut group, &[(HOME, case.oats, 6)], 2);
    assert_eq!((sold, open), (6, vec![0]));

    let mut group = day();
    let offers = [(HOME, case.oats, 10), (SELLER, wool, 50)];
    let (_, paid, open) = settle(&mut group, &offers, HOME);
    let [(good, units)] = paid[..] else {
        panic!("one good pays")
    };
    assert!(good == case.oats && units > 0);
    assert_eq!(open[0], u128::from(10 - units));
}

#[test]
fn ck895_offers_of_a_hungry_home_and_its_fellow_owner_follow_a_deal() {
    // The home pays with bushels of a barn that the third home has a part of. Once it has all the food it needs, the third one has less to
    // keep for it, but what that had on offer does not grow. What stands above its surplus goes down to it.
    for (stock, bags, above, open, free) in [
        (26, 50, 0, [1, 0], [13, 0]),
        (60, 50, 0, [10, 0], [30, 21]),
        (60, 4, 0, [10, 7], [14, 11]),
        (60, 4, 10, [14, 7], [14, 11]),
    ] {
        let mut case = barter(3, 0, bags, 20);
        let farm = crate::swap_tests::add_building(&case.rules, &mut case.place, "farm", 1);
        for pop in [HOME, 2] {
            crate::swap_tests::own(&mut case.place, farm, pop, 1);
        }
        case.place.buildings[farm].stock[case.oats] = stock;
        let mut group = budgeted(&case);
        let surplus = |group: &GroupMarket<'_>| {
            [2, HOME].map(|pop| {
                let found = group.participant_surplus(resident(group, pop), case.oats);
                found.unwrap()
            })
        };
        let had = surplus(&group);
        let offers = [
            (2, case.oats, had[0] + above),
            (HOME, case.oats, had[1]),
            (SELLER, case.meal, bags.into()),
        ];
        let (_, paid, now) = settle(&mut group, &offers, HOME);
        assert!(paid.iter().all(|row| row.0 == case.oats));
        let found = (now[..2].to_vec(), surplus(&group));
        assert_eq!(found, (open.to_vec(), free), "{stock} {bags}");
    }
}

#[test]
fn ck895_an_offer_ends_with_a_payment_of_its_free_and_kept_bushels() {
    // Of two bushels one is free and on offer. A dear bag takes the kept one too, and a cheap one leaves that.
    let mut case = barter(2, 2, 1, 2);
    case.place.now = ck_sim::GameTime::from_date(noon(768, 9, 30)).unwrap();
    case.place.prices_milli[case.oats] = 100_000;
    for (price, pays) in [
        (200_000, vec![(case.oats, 1)]),
        (400_000, vec![(case.oats, 1), (case.oats, 1)]),
    ] {
        case.place.prices_milli[case.meal] = price;
        let mut group = budgeted(&case);
        let free = group.participant_surplus(resident(&group, HOME), case.oats);
        assert_eq!(free.unwrap(), 1);
        let offers = [(HOME, case.oats, 1), (SELLER, case.meal, 1)];
        assert_eq!(settle(&mut group, &offers, HOME), (1, pays, vec![0, 0]));
    }
}
