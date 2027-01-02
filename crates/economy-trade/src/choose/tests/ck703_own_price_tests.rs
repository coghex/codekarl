//! A trip is weighed at the trader's own prices, and a good is wanted or spare in a look, never both (CK-703).

use super::ck683_look_tests::{WITH_CART, barley_for, cask_trade, look, look_with};
use super::journey_forecasts::NoWays;
use super::*;
use crate::fixtures::{
    CLERGY, PEASANT, THIRD, good, herd_rules, place, seed_planning_cells, set_price, world,
};
use crate::fixtures::{add_building, own};
use crate::swap::TraderView;
use ck_economy_consumption::fixtures::{settle_the_rest, spare, target, want};

fn view(rules: &Rules, state: &EconomyState) -> TraderView {
    swap::trader_view(rules, &state.places[0], PEASANT).unwrap()
}

/// The peasant's wants from this view of itself, with these goods already coming home.
fn wants(
    rules: &Rules,
    state: &EconomyState,
    view: &TraderView,
    coming: Option<&Vec<u64>>,
) -> Vec<Want> {
    Looker {
        rules,
        state,
        now: 0,
        ways: &mut NoWays,
        observer: &mut (),
        cache: &mut LookCache::new(state.places.len()),
        opening: false,
        reason: "",
        chosen: None,
        rotation: None,
    }
    .wants(view, coming)
}

/// The cart's plan, if one gains, for a peasant who sees itself as `view`.
fn cart_plan(
    rules: &Rules,
    state: &EconomyState,
    view: &TraderView,
    wants: &[Want],
) -> Option<Worked> {
    let parties = BTreeMap::from([(WITH_CART.party(rules), vec!["dest".to_owned()])]);
    let (dest_want, _) = swap::place_totals(rules, &state.places[1]).unwrap();
    look_with(
        rules,
        state,
        view,
        wants,
        &dest_want,
        &mut || 2,
        |evaluation| evaluation.cheapest(&[WITH_CART], &parties),
    )
    .unwrap()
}

/// Units of one good.
fn units(rules: &Rules, good: usize, units: u64) -> Vec<u64> {
    let mut row = vec![0; rules.goods.len()];
    row[good] = units;
    row
}

#[test]
fn ck703_a_trip_that_loses_at_the_days_prices_gains_at_the_traders_own() {
    let (rules, mut state, _) = cask_trade(20);
    let (fish, barley) = (good(&rules, "white_fish"), good(&rules, "barley"));
    // A cask costs 2 at both ends, and the peasant has none. Barley costs 1, and it has a third more than its target.
    set_price(&rules, &mut state.places[0], "white_fish", 2);
    let full = target(&rules, &state.places[0], PEASANT, "white_fish");
    want(&rules, &mut state.places[0], PEASANT, "white_fish", full);
    let kept = target(&rules, &state.places[0], PEASANT, "barley");
    spare(
        &rules,
        &mut state.places[0],
        PEASANT,
        "barley",
        kept.div_ceil(3),
    );
    // The carter misses a day's work on a farm.
    let home = &mut state.places[0];
    let farm = add_building(&rules, home, "farm", 0);
    own(home, farm, PEASANT, 600);
    let offers = &mut home.buildings[farm].wage_offers;
    offers.insert("peasant_labour".into(), 60_000);
    let view = view(&rules, &state);
    let wants = wants(&rules, &state, &view, None);
    let worked = cart_plan(&rules, &state, &view, &wants).expect("the look chooses the trip");
    let taken = barley_for(&rules, 3);
    assert_eq!(worked.plan.wanted, units(&rules, fish, 3));
    assert_eq!(worked.plan.cargo, units(&rules, barley, taken));
    let taken = i128::from(taken);
    assert!(worked.cost > 0 && 3 * 2000 - taken * 1000 - worked.cost < 0);
    // Three casks at one and a half times 2, and each barley at one less half a third.
    let (kept, more) = (i128::from(kept), i128::from(kept.div_ceil(3)));
    let asking = 1000 * (2 * kept - more) / (2 * kept);
    assert_eq!(worked.gain, 3 * 3000 - taken * asking - worked.cost);
}

#[test]
fn ck703_what_the_trader_does_not_want_adds_nothing_to_the_gain() {
    let (rules, state, _) = cask_trade(20);
    let (fish, herbs) = (good(&rules, "white_fish"), good(&rules, "herbs"));
    let mut view = view(&rules, &state);
    assert_eq!((view.deficit[fish], view.deficit[herbs]), (20, 0));
    let received = |view: &TraderView, coming: Option<&Vec<u64>>, good: usize| {
        let wants = wants(&rules, &state, view, coming);
        let (dest_want, _) = swap::place_totals(&rules, &state.places[1]).unwrap();
        look_with(
            &rules,
            &state,
            view,
            &wants,
            &dest_want,
            &mut || 2,
            |evaluation| evaluation.input.worth_received(&units(&rules, good, 5)),
        )
    };
    assert!(received(&view, None, fish) > 0);
    assert_eq!(received(&view, None, herbs), 0);
    // Twelve casks are on the way and its share of what its buildings offer is eight: it wants none.
    view.spare[fish] = 8;
    assert_eq!(received(&view, Some(&units(&rules, fish, 12)), fish), 0);
    assert!(received(&view, Some(&units(&rules, fish, 11)), fish) > 0);
}

#[test]
fn ck703_a_good_is_wanted_or_spare_and_never_both() {
    let (rules, state, _) = cask_trade(20);
    let (fish, barley, herbs) = (
        good(&rules, "white_fish"),
        good(&rules, "barley"),
        good(&rules, "herbs"),
    );
    let mut view = view(&rules, &state);
    let look_at = |view: &TraderView, coming: u64, good: usize| {
        let row = units(&rules, good, coming);
        let wants = wants(&rules, &state, view, Some(&row));
        let want = wants.iter().find(|want| want.good == good);
        let (dest_want, _) = swap::place_totals(&rules, &state.places[1]).unwrap();
        let spare = look_with(
            &rules,
            &state,
            view,
            &wants,
            &dest_want,
            &mut || 2,
            |evaluation| evaluation.input.cargo_spare(good),
        );
        (want.map_or(0, |want| want.deficit), spare)
    };
    for (deficit, spare, coming, both) in [
        (15, 10, 0, (5, 0)),
        (15, 10, 3, (2, 0)),
        (10, 10, 0, (0, 0)),
        (5, 10, 0, (0, 5)),
    ] {
        (view.deficit[herbs], view.spare[herbs]) = (deficit, spare);
        assert_eq!(look_at(&view, coming, herbs), both);
    }
    // A hungry trader plans for food only.
    (view.deficit[herbs], view.spare[herbs]) = (15, 10);
    view.hungry = true;
    assert_eq!(look_at(&view, 0, herbs).0, 0);
    assert_eq!(look_at(&view, 0, fish).0, 20);
    view.hungry = false;
    // Of 60 barley to offer it lacks 56 itself, so the cart takes 4, where the casks would pay for more.
    assert_eq!(view.spare[barley], 60);
    view.deficit[barley] = 56;
    let casks = wants(&rules, &state, &view, None);
    let casks: Vec<Want> = casks.into_iter().filter(|want| want.good == fish).collect();
    let worked = cart_plan(&rules, &state, &view, &casks).unwrap();
    assert!(barley_for(&rules, 3) > 4);
    assert_eq!(worked.plan.cargo, units(&rules, barley, 4));
}

#[test]
fn ck703_fuel_and_clothing_are_priced_by_the_markets_targets() {
    let mut rules = herd_rules();
    let wood = good(&rules, "hardwood");
    let cloth = rules
        .goods
        .iter()
        .position(|item| item.clothing_person_days > 0)
        .unwrap();
    let mut home = place(&rules, 2);
    settle_the_rest(&rules, &mut home, &[]);
    // One load gives a hundredth of the year's heat and one piece a hundredth of the year's clothing.
    let pop = &home.pops[PEASANT];
    let heat = crate::market::pop_fuel_target_heat(&rules, &home, pop).unwrap();
    let wear = u128::from(crate::clothing::daily_need(&pop.cells).unwrap()) * 365;
    rules.goods[wood]
        .supplies
        .insert("fuel".into(), u64::try_from(heat.div_ceil(100)).unwrap());
    rules.goods[cloth].clothing_person_days = u64::try_from(wear.div_ceil(1000)).unwrap();
    for item in [wood, cloth] {
        rules.goods[item].pop_limit_milli = 1_000_000;
        home.prices_milli[item] = 8000;
        home.pops[PEASANT].stock[item] = 0;
    }
    home.pops[PEASANT].consumption.hearth_milli = 0;
    home.pops[PEASANT].clothing_state.balance_tenths = 0;
    for item in [wood, cloth] {
        for (held, willing, asking) in [(99, 8040, 8000), (100, 0, 8000), (110, 0, 7600)] {
            let mut home = home.clone();
            home.pops[PEASANT].stock[item] = held;
            let state = world(vec![home.clone(), home]);
            let view = view(&rules, &state);
            assert_eq!((view.target[item], view.price_target[item]), (0, 100));
            let wants = wants(&rules, &state, &view, None);
            let one = units(&rules, item, 1);
            let worths = look(&rules, &state, &wants, &mut || 2, |evaluation| {
                (
                    evaluation.input.worth_received(&one),
                    evaluation.input.worth_given(&one),
                )
            });
            assert_eq!(worths, (willing, asking), "{} {held}", rules.goods[item].id);
        }
    }
}

#[test]
fn ck703_the_yearly_test_credits_the_spare_once() {
    let (rules, mut state, _) = cask_trade(20);
    let herbs = good(&rules, "herbs");
    let home = &mut state.places[0];
    // The peasant lacks 15 herbs itself, and the farm it owns has 10 to offer.
    want(&rules, home, PEASANT, "herbs", 15);
    let farm = add_building(&rules, home, "farm", 1);
    own(home, farm, PEASANT, 1);
    // It offers what it holds above a reserve for its owners.
    home.buildings[farm].stock[herbs] = 100_000;
    let offered = u64::try_from(view(&rules, &state).spare[herbs]).unwrap();
    state.places[0].buildings[farm].stock[herbs] -= offered - 10;
    let trips = |state: &EconomyState| {
        let view = view(&rules, state);
        assert_eq!((view.deficit[herbs], view.spare[herbs]), (15, 10));
        let wants = wants(&rules, state, &view, None);
        let mut worked = cart_plan(&rules, state, &view, &wants).unwrap();
        worked.plan.wanted = units(&rules, herbs, 1);
        look(&rules, state, &wants, &mut || 2, |evaluation| {
            evaluation.input.trips_a_year(&worked)
        })
    };
    assert_eq!(trips(&state), 5);
    // Another household offers 5 herbs, of which a third one takes 2.
    let home = &mut state.places[0];
    spare(&rules, home, CLERGY, "herbs", 5);
    want(&rules, home, THIRD, "herbs", 2);
    spare(&rules, home, THIRD, "oats", 1000);
    seed_planning_cells(&mut state);
    assert_eq!(trips(&state), 2);
}

#[test]
fn ck729_a_trader_lacking_only_light_plans_tallow_with_the_comforts() {
    let (mut rules, state, _) = cask_trade(20);
    let shipped = crate::fixtures::shipped();
    let list = shipped.comfort_profiles["clergy"].clone();
    rules.comfort_profiles.insert("clergy".into(), list);
    let (tallow, wood) = (good(&rules, "tallow"), good(&rules, "hardwood"));
    let mut state = state;
    let monks = |state: &EconomyState| {
        let view = swap::trader_view(&rules, &state.places[0], CLERGY).unwrap();
        let mut coming = vec![0; rules.goods.len()];
        coming[tallow] = 3;
        let all = wants(&rules, state, &view, Some(&coming));
        let want = all.iter().find(|want| want.good == tallow).unwrap();
        (
            view.deficit[tallow] - want.deficit,
            want.tier,
            view.deficit[tallow],
        )
    };
    let monastery = &mut state.places[0].pops[CLERGY];
    monastery.stock[tallow] = 0;
    monastery.stock[good(&rules, "beeswax")] = 0;
    monastery.stock[wood] += 10_000;
    let people = u128::from(monastery.workers + monastery.dependents);
    let light = (people * 192).div_ceil(100);
    assert_eq!(monks(&state), (3, 1, light));
    // One load short of the year's heat: the same tallow is a necessity, and both lacks are one.
    let pop = &state.places[0].pops[CLERGY];
    let heat = crate::fuel::fuel_year_target(&rules, &state.places[0], pop).unwrap();
    let supply = rules.goods[wood].category_supplied("fuel", 1);
    let pop = &mut state.places[0].pops[CLERGY];
    pop.stock[wood] = u64::try_from(heat / supply).unwrap() - 1;
    pop.consumption.hearth_milli = u64::try_from(heat % supply).unwrap();
    pop.consumption.comfort_milli = 0;
    assert_eq!(monks(&state), (3, 0, light + supply.div_ceil(22)));
}
