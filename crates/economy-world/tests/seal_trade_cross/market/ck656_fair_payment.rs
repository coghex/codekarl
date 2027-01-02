//! Fair payments: one noon with a visiting merchant.

use ck_economy_market::internal::testing::{
    Destination, NoonGroup, NoonPlace, NoonVisit, ParticipantKind, Want, fill_payment, fill_price,
};

use crate::TradeOrders as _;
use crate::common::tick;
use crate::fixtures::expeditions::{at, hours, the_plan};
use crate::fixtures::{CLERGY, PEASANT, THIRD, good, herd_rules};
use ck_economy_consumption::fixtures::expeditions::two_places;
use ck_economy_consumption::fixtures::spare;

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
    let mut visit = NoonVisit::new(&rules, &state.places[0], 0, trip).unwrap();
    visit.cargo_mut()[barley] = 1;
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
        visit.trip_mut().plan.wanted.fill(0);
        for (good, units) in wanted {
            visit.trip_mut().plan.wanted[good] = units;
        }
        let day = NoonPlace::new(&rules, &place, &place.prices_milli, vec![visit]).unwrap();
        let mut group = NoonGroup::new(
            &rules,
            1,
            &[1],
            vec![place.clone()],
            vec![day],
            vec![vec![false]],
        );
        group.set_funded(CLERGY, vec![wants(barley, 1), wants(oats, 2)]);
        group.set_funded(THIRD, vec![wants(fish, 1)]);
        for (pop, good, units) in [(CLERGY, barley, 1), (CLERGY, oats, 2), (THIRD, fish, 1)] {
            group.set_target(pop, good, units);
        }
        group
    };
    let find = |group: &NoonGroup<'_>, kind: ParticipantKind| group.turn_of(kind).unwrap();
    let merchant = |group: &NoonGroup<'_>| group.caravan().unwrap();
    let sale = |group: &mut NoonGroup<'_>, good, ask, amount, bids: &[(usize, u128, u128)]| {
        let seller = find(group, ParticipantKind::Pop(CLERGY));
        group.put_on_sale(seller, good, (ask, amount), bids);
    };

    // The merchant's one bushel is worth 100: too much for the fish at 40, which it values at 90, and fair for herbs at 95.
    let mut group = market([(fish, 1), (herbs, 1)]);
    sale(&mut group, fish, 40, 1, &[]);
    sale(&mut group, herbs, 95, 1, &[]);
    let buyer = merchant(&group);
    group.place_bid_turn(1, buyer, None).unwrap();
    assert!(group.sale_bids(0).is_empty());
    assert_eq!(group.settle_round(1).unwrap(), 1);
    assert_eq!(
        (group.trace()[0].good, group.trace()[0].quantity),
        (herbs, 1)
    );
    assert_eq!(fill_payment(&group.trace()[0]), vec![(barley, 1)]);

    // The merchant could pay 50 for two fish, but the second bid of 60 sets the price, and one fish is worth 90 to it.
    let mut group = market([(fish, 2), (herbs, 0)]);
    let buyer = merchant(&group);
    let next = find(&group, ParticipantKind::Pop(THIRD));
    sale(&mut group, fish, 50, 2, &[(buyer, 100, 2), (next, 60, 1)]);
    assert_eq!(group.settle_round(1).unwrap(), 1);
    let visit = group.visit(0);
    assert_eq!((visit.cargo()[barley], visit.received()[fish]), (1, 0));
    assert!(!visit.pool_barred() && !visit.traded_today());
    let fill = &group.trace()[0];
    assert_eq!(fill.buyer, ParticipantKind::Pop(THIRD));
    assert_eq!((fill.quantity, fill_price(fill)), (1, 50));
    assert_eq!(fill_payment(fill), vec![(oats, 1)]);
}
