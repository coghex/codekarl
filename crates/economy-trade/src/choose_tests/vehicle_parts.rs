//! A look in play orders a vehicle only if its parts can be had at the trader's place now, and the order asks for those (CK-731 A).

use super::*;
use ck_economy_consumption::fixtures::{dest_place, home_place};

/// A home whose peasant has no vehicle, wants fish and has 40 barley spare, both light enough for a trip on foot to gain a little.
fn home(rules: &mut Rules) -> PlaceState {
    for item in &mut rules.goods {
        if ["barley", "white_fish"].contains(&item.id.as_str()) {
            item.weight_g = 2_000;
        }
    }
    let mut home = home_place(rules, "home", 40, 40);
    home.trade.vehicles.clear();
    home
}

/// What the peasant's look came to: the vehicle order it made, if any, and whether it sent or readied a party.
fn after_look(rules: &Rules, state: &mut EconomyState, leg: Leg) -> (Option<Job>, bool) {
    let before = state.places[0].trade.jobs.len();
    let mut ways = Table::default().both("home", "dest", vec![leg.clone()], vec![leg]);
    step(rules, state, &mut ways, hours(at(10, 2)));
    let order = state.places[0].trade.jobs[before..]
        .iter()
        .find(|job| job.pop == peasant() && matches!(job.kind, JobKind::Build { .. }))
        .cloned();
    (order, the_job(state, 0).is_some())
}

/// The peasant wants an ox cart, whose wood it has. The third household's farm keeps `cattle` head, seven of them for itself.
fn wants_an_ox(cattle: u64, price: u64) -> (Rules, EconomyState) {
    let mut rules = rules();
    let mut home = home(&mut rules);
    home.pops[PEASANT].stock[good(&rules, "hardwood")] += 4;
    set_price(&rules, &mut home, "cattle", price);
    cattle_farm(&rules, &mut home, cattle, &[(THIRD, 1)]);
    let dest = dest_place(&rules, "dest", 100, 100);
    let state = world(vec![home, dest]);
    (rules, state)
}

#[test]
fn a_look_orders_a_cart_whose_ox_is_on_offer_and_else_sends_a_party_on_foot() {
    let outcome = |cattle, price| {
        let (rules, mut state) = wants_an_ox(cattle, price);
        after_look(&rules, &mut state, fixed(6))
    };
    let (order, party) = outcome(7, 5);
    assert!(order.is_none() && party, "no ox on offer: it goes on foot");
    let (order, party) = outcome(8, 5);
    let order = order.expect("an ox on offer and the means to buy it");
    assert!(!party);
    assert_eq!(order.need_animals.iter().sum::<u64>(), 1);
    let (order, party) = outcome(8, 500);
    assert!(
        order.is_none() && party,
        "40 barley at 1 do not pay for an ox at 500"
    );
}

#[test]
fn an_animal_that_another_order_waits_for_is_not_to_be_had() {
    let (rules, mut state) = wants_an_ox(8, 5);
    let made = hours(at(10, 2)) - 1;
    state
        .order_build(&rules, 0, CLERGY, "ox_cart", made)
        .unwrap();
    let job = &state.places[0].trade.jobs[0];
    assert_eq!(job.animals.iter().sum::<u64>(), 0, "the monks wait for it");
    let (order, party) = after_look(&rules, &mut state, fixed(6));
    assert!(order.is_none() && party);
}

#[test]
fn a_category_is_filled_with_a_good_that_is_there_and_the_order_asks_for_that_one() {
    // A barge takes 8 wood and 8 fabric. Eight pounds of hemp cost less than the hide that supplies as much, but nobody has any.
    let outcome = |own_hides: u64| {
        let mut rules = rules_with(&["simple_barge"]);
        let mut home = home(&mut rules);
        for (id, price) in [("hemp", 1), ("linen", 1), ("hides", 20)] {
            set_price(&rules, &mut home, id, price);
            for pop in &mut home.pops {
                pop.stock[good(&rules, id)] = 0;
            }
        }
        home.pops[PEASANT].stock[good(&rules, "hides")] = own_hides;
        home.pops[PEASANT].stock[good(&rules, "hardwood")] += 8;
        let dest = dest_place(&rules, "dest", 100, 100);
        let mut state = world(vec![home, dest]);
        let (order, _) = after_look(&rules, &mut state, water(6));
        order.map(|job| ["hides", "hemp", "linen"].map(|id| job.need_goods[good(&rules, id)]))
    };
    assert_eq!(outcome(1), Some([1, 0, 0]));
    assert_eq!(outcome(0), None, "no fabric at all: no barge");
}

#[test]
fn ck882_a_look_seeks_an_ox_for_the_cart_that_lacks_one_and_sends_nothing_with_it() {
    for (cattle, ox) in [(8, true), (7, false)] {
        let (rules, mut state) = wants_an_ox(cattle, 5);
        let wood = state.places[0].pops[PEASANT].stock[good(&rules, "hardwood")];
        let kind = rules.vehicles.iter().position(|kind| kind.id == "ox_cart");
        let mut cart = Vehicle::given(&rules, (1, kind.unwrap(), PEASANT), |_| true).unwrap();
        cart.animals.fill(0);
        cart.conditions = herd_condition::Conditions::default();
        state.places[0].trade.vehicles.push(cart);
        state.trade.vehicles = 1;
        let (build, _) = after_look(&rules, &mut state, fixed(6));
        assert!(build.is_none(), "it has a cart");
        let trade = &state.places[0].trade;
        let orders = trade.jobs.iter().filter(|job| job.pop == peasant());
        let orders = orders.filter(|job| matches!(job.kind, JobKind::Replace { vehicle: 1, .. }));
        let orders = orders.collect::<Vec<_>>();
        assert_eq!(orders.len(), 1, "with {cattle} cattle about, an ox: {ox}");
        assert_eq!(orders[0].need_animals.iter().sum::<u64>(), 1);
        assert_eq!(orders[0].need_goods.iter().sum::<u64>(), 0);
        let stock = state.places[0].pops[PEASANT].stock[good(&rules, "hardwood")];
        assert_eq!(stock, wood, "its wood stays");
        assert!(trade.vehicles[0].free);
        validate_trade_state(&rules, &state).unwrap();
    }
}
