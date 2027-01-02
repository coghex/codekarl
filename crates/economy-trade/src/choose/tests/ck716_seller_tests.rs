//! A look counts on offer what the market will sell to that trader (CK-716).

use super::ck683_look_tests::{WITH_CART, best_plan, cask_trade};
use super::*;
use crate::TradeOrders as _;
use crate::expedition::Delays;
use crate::expedition_tests::{at, hours, tick};
use crate::fixtures::{CLERGY, PEASANT, THIRD, good, seed_planning_cells, set_price};
use crate::fixtures::{add_building, capacity, own};
use ck_economy_consumption::fixtures::{settle_the_rest, spare, want};

/// The peasant's plan with its cart at the second place, two hours away, where other plans have spoken for `spoken`.
fn plan_there(
    rules: &Rules,
    state: &EconomyState,
    wants: &[Want],
    spoken: &[u64],
) -> Option<Worked> {
    let view = swap::trader_view(rules, &state.places[0], PEASANT).unwrap();
    let home = CachedPlace::build(rules, state, 0).unwrap();
    let input = LookInputs {
        rules,
        state,
        now: 0,
        opening: false,
        home: 0,
        pop: PEASANT,
        limit: 100,
        view: &view,
        wants,
        cargo_goods: &cargo_goods(rules, &view),
        available: None,
        makeable: None,
        home_snapshot: &home.snapshot,
        home_entry: &home,
        own_food_parties: &BTreeMap::new(),
    };
    work_destination(
        &input,
        1,
        &[WITH_CART],
        &BTreeMap::from([(WITH_CART.party(rules), vec!["dest".to_owned()])]),
        &LookCache::new(state.places.len()),
        spoken,
        &mut |_: &str, _: &str, _: &Party, _: Modes, _: Way| {
            Ok(Some(Journey {
                legs: vec![Leg {
                    tide: None,
                    mode: Mode::Land,
                    terms: Vec::new(),
                    fixed: whole(2),
                    delays: Delays::Along,
                    key: [0; 4],
                    along: Vec::new(),
                    path: Vec::new(),
                }],
                arrival: [0, 0],
            }))
        },
    )
    .worked
    .unwrap()
}

/// The monks have the casks and want four herbs. The third household has oats and wants barley.
fn two_households() -> (Rules, EconomyState, Vec<Want>) {
    let (rules, mut state, wants) = cask_trade(20);
    let dest = &mut state.places[1];
    settle_the_rest(&rules, dest, &["white_fish"]);
    want(&rules, dest, CLERGY, "herbs", 4);
    spare(&rules, dest, THIRD, "oats", 1000);
    want(&rules, dest, THIRD, "barley", 60);
    seed_planning_cells(&mut state);
    (rules, state, wants)
}

fn nothing(rules: &Rules) -> Vec<u64> {
    vec![0; rules.goods.len()]
}

#[test]
fn ck716_a_household_offers_what_it_has_over_its_own_want() {
    let herbs = |wanted: u64, spoken: u64| {
        let (rules, mut state, _) = cask_trade(20);
        let herbs = good(&rules, "herbs");
        for (place, price) in state.places.iter_mut().zip([40, 2]) {
            set_price(&rules, place, "herbs", price);
        }
        want(&rules, &mut state.places[0], PEASANT, "herbs", 15);
        // The monks lack herbs in their store, and the farm they own has ten to offer.
        let dest = &mut state.places[1];
        let farm = add_building(&rules, dest, "farm", 1);
        own(dest, farm, CLERGY, 1);
        settle_the_rest(&rules, dest, &[]);
        want(&rules, dest, CLERGY, "barley", 60);
        want(&rules, dest, CLERGY, "herbs", wanted);
        spare(&rules, dest, CLERGY, "oats", 1000);
        dest.buildings[farm].stock[herbs] = 100_000;
        let offered = swap::place_totals(&rules, dest).unwrap().1[herbs];
        dest.buildings[farm].stock[herbs] -= u64::try_from(offered).unwrap() - 10;
        let totals = swap::place_totals(&rules, dest).unwrap();
        assert_eq!((totals.0[herbs], totals.1[herbs]), (wanted.into(), 10));
        let wants = [Want {
            good: herbs,
            deficit: 15,
            tier: 0,
            share_pm: 1000,
        }];
        let mut taken = nothing(&rules);
        taken[herbs] = spoken;
        plan_there(&rules, &state, &wants, &taken).map(|worked| worked.plan.wanted[herbs])
    };
    assert_eq!(herbs(10, 0), None);
    assert_eq!(herbs(4, 0), Some(6));
    assert_eq!(herbs(4, 2), Some(4));
}

#[test]
fn ck716_the_holder_must_want_the_cargo_and_the_market_agrees() {
    let (mut rules, mut state, wants) = two_households();
    let (fish, barley, herbs) = (wants[0].good, good(&rules, "barley"), good(&rules, "herbs"));
    // The peasant has only barley to spare, which the holder of the casks does not want.
    let free = nothing(&rules);
    assert!(plan_there(&rules, &state, &wants, &free).is_none());
    // With one cask, the household that wants barley is the only seller.
    let mut one = state.clone();
    spare(&rules, &mut one.places[1], THIRD, "white_fish", 1);
    let plan = plan_there(&rules, &one, &wants, &free).unwrap().plan;
    assert_eq!(plan.wanted[fish], 1);
    spare(&rules, &mut state.places[0], PEASANT, "herbs", 20);
    let plan = plan_there(&rules, &state, &wants, &free).unwrap().plan;
    assert!(plan.wanted[fish] > 0);
    // The cargo is the four herbs that the monks want, and no barley for the household without casks.
    assert_eq!((plan.cargo[herbs], plan.cargo[barley]), (4, 0));
    capacity(&mut rules, &mut state.places[1], CLERGY, 10_000_000);
    for (cargo, sells) in [(barley, false), (herbs, true)] {
        let (mut state, mut plan) = (state.clone(), plan.clone());
        plan.cargo.fill(0);
        plan.cargo[cargo] = 4;
        state
            .order_trade(&rules, 0, PEASANT, plan, hours(at(10, 9)))
            .unwrap();
        for hour in 9..=12 {
            tick(&rules, &mut state, at(10, hour));
        }
        let trip = &state.places[0].trade.expeditions[0];
        assert_eq!(trip.received[fish] > 0, sells);
    }
}

#[test]
fn ck716_only_the_sellers_of_what_fits_size_the_cargo() {
    let cargo = |hide_weighs| {
        let (mut rules, mut state, mut wants) = two_households();
        let (barley, hides) = (good(&rules, "barley"), good(&rules, "hides"));
        spare(&rules, &mut state.places[0], PEASANT, "herbs", 20);
        spare(&rules, &mut state.places[1], THIRD, "hides", 5);
        rules.goods[hides].weight_g = hide_weighs;
        // The casks are wanted so much more that a hide gets only the room they leave.
        wants[0].deficit = 1_000_000_000_000;
        wants.push(Want {
            good: hides,
            deficit: 1,
            tier: 0,
            share_pm: 1,
        });
        let worked = plan_there(&rules, &state, &wants, &nothing(&rules)).unwrap();
        (worked.plan.wanted[hides], worked.plan.cargo[barley])
    };
    assert_eq!(cargo(25), (0, 0));
    let (hides, barley) = cargo(0);
    assert!(hides == 1 && barley > 0);
}

#[test]
fn ck716_one_household_that_holds_and_wants_changes_nothing() {
    let trade = cask_trade(20);
    let (rules, state, wants) = &trade;
    let Worked { plan, gain, .. } = plan_there(rules, state, wants, &nothing(rules)).unwrap();
    let there = (
        plan.wanted[wants[0].good],
        plan.cargo[good(rules, "barley")],
        gain,
    );
    // The same look with the whole place as one household.
    assert_eq!(there, best_plan(&trade));
}
