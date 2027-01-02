//! CK-678: money set aside for goods that nobody sells goes to the household's other wishes.

use ck_economy_market::internal::testing::{Destination, NoonGroup, NoonVisit};

use crate::TradeOrders as _;
use crate::common::tick;
use crate::fixtures::expeditions::{at, hours, the_plan};
use crate::fixtures::{CLERGY, PEASANT, good, herd_rules, place};
use ck_economy_consumption::fixtures::expeditions::two_places;
use ck_economy_consumption::fixtures::{settle_the_rest, spare};

#[test]
fn ck678_a_good_is_on_offer_if_another_can_sell_it_here() {
    let mut rules = herd_rules();
    let mut state = two_places(&mut rules);
    let plan = the_plan(&rules, 6, 5);
    state
        .order_trade(&rules, 0, PEASANT, plan, hours(at(10, 5)))
        .unwrap();
    for hour in 5..=11 {
        tick(&rules, &mut state, at(10, hour));
    }
    let trip = state.places[0].trade.expeditions[0].clone();
    let mut settled = place(&rules, 2);
    settle_the_rest(&rules, &mut settled, &[]);
    // Whether the peasants of the first place find it on offer: they then share their budget between it and the herbs, which the
    // monks beside them always sell. The second place is joined to theirs and the third is not.
    let on_offer = |sellers: &[(usize, usize)], id: &str, wish: Destination, visited: bool| {
        let mut places = vec![settled.clone(); 3];
        spare(&rules, &mut places[0], CLERGY, "herbs", 10);
        for &(at, pop) in sellers {
            spare(&rules, &mut places[at], pop, id, 2000);
        }
        let visits = if visited {
            vec![NoonVisit::new(&rules, &state.places[0], 0, trip.clone()).unwrap()]
        } else {
            Vec::new()
        };
        let joined = [[0, 1, 0], [1, 0, 0], [0, 0, 0]].map(|row| row.map(|yes| yes == 1).to_vec());
        let mut group = NoonGroup::joined(&rules, places, visits, joined.to_vec());
        let herbs = Destination::Household(good(&rules, "herbs"));
        let wishes = [(4, 1000, 1000, wish), (4, 1000, 1000, herbs)];
        let (first, second) = group.share(1000, &wishes);
        assert_eq!(first, vec![(500, 500), (500, 500)]);
        assert_eq!(second[0], first[0]);
        match second[1] {
            (500, 500) => true,
            (1000, 1000) => false,
            other => panic!("{other:?}"),
        }
    };
    let wish = |id: &str| Destination::Household(good(&rules, id));
    let tools = wish("iron_tools");
    assert!(on_offer(&[(1, CLERGY)], "iron_tools", tools, false));
    assert!(!on_offer(&[(2, CLERGY)], "iron_tools", tools, false));
    // Its own goods are not on offer to a household, though its neighbours could buy them.
    assert!(!on_offer(&[(0, PEASANT)], "iron_tools", tools, false));
    assert!(on_offer(
        &[(0, PEASANT), (1, CLERGY)],
        "iron_tools",
        tools,
        false
    ));
    // What a visiting trader has brought is.
    assert!(!on_offer(&[], "barley", wish("barley"), false));
    assert!(on_offer(&[], "barley", wish("barley"), true));
    // Any fuel answers a wish for fuel.
    for wish in [Destination::Fuel, Destination::ComfortFuel] {
        assert!(!on_offer(&[], "peat", wish, false));
        assert!(on_offer(&[(1, CLERGY)], "peat", wish, false));
    }
}
