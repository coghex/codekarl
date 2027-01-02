//! Opening market caravans, upkeep reservations, and return-capacity tests.

use super::*;
use crate::clock::tick;
use crate::fixtures::expeditions::{at, hours, the_plan};
use ck_economy_consumption::fixtures::expeditions::two_places;

fn assert_ck477_settling_keeps_market_membership(rules: &Rules, state: &EconomyState) {
    let membership: Vec<Vec<u32>> = state
        .places
        .iter()
        .map(|place| place.market.0.keys().copied().collect())
        .collect();
    let mut settling = state.clone();
    let iterations = opening::settle_prices(rules, &mut settling, hours(at(10, 5))).unwrap();
    assert!(iterations.iter().any(|count| *count > 1));
    for (place, expected) in settling.places.iter().zip(&membership) {
        assert_eq!(
            place.market.0.keys().copied().collect::<Vec<_>>(),
            *expected
        );
        assert!(place.market.0.values().all(|entry| entry.absent_days == 0));
    }
}

fn assert_ck477_first_live_membership(rules: &Rules, state: &EconomyState, barley_key: u32) {
    // The first live snapshot sees the placed cargo gone from home and present
    // in the buyer's stock. Opening iterations did not age the old membership.
    assert_eq!(state.places[0].market.0[&barley_key].absent_days, 0);
    let mut markets: Vec<_> = state
        .places
        .iter()
        .map(|place| place.market.clone())
        .collect();
    good_market::advance_markets(rules, state, &mut markets, hours(at(10, 13))).unwrap();
    assert_eq!(markets[0].0[&barley_key].absent_days, 1);
    assert!(!markets[0].0[&barley_key].present_today);
    assert!(markets[1].0[&barley_key].present_today);
    assert_eq!(
        markets[1].0[&barley_key].price_milli,
        rules.goods[usize::try_from(barley_key).unwrap()].base_price * 1000
    );
}

fn dispatch_ck477_trial_caravan(rules: &Rules, state: &mut EconomyState) {
    let plan = the_plan(rules, 6, 5);
    state
        .order_trade(rules, 0, PEASANT, plan, hours(at(10, 5)))
        .unwrap();
    for hour in 5..=11 {
        tick(rules, state, at(10, hour));
    }
}

#[test]
fn ck477_staged_cargo_makes_an_unknown_food_available_for_a_funded_trial() {
    let mut rules = herd_rules();
    let mut state = two_places(&mut rules);
    let barley = good(&rules, "barley");
    let fish = good(&rules, "white_fish");
    // The pool's dormant farm recipes would otherwise make barley a functional member.
    for definition in &mut rules.buildings {
        for method in &mut definition.methods {
            for recipe in &mut method.recipes {
                if matches!(&recipe.input, RecipeInput::Good(id) if id == "barley") {
                    recipe.input = RecipeInput::Good("oats".into());
                }
            }
        }
    }
    rules
        .diet_profiles
        .insert("clergy".into(), BTreeMap::from([("barley".into(), 1000)]));
    // The only resident barley at home is the cargo placed on the trip.
    for pop in &mut state.places[0].pops {
        pop.stock[barley] = 0;
        pop.consumption.pantry_kcal[barley] = 0;
    }
    state.places[0].pops[PEASANT].stock[barley] = 10;
    for pop in &mut state.places[1].pops {
        pop.stock[barley] = 0;
        pop.consumption.pantry_kcal[barley] = 0;
    }
    state.places[1].pops[CLERGY].stock[fish] = 100;
    let mut entries = vec![
        culture_goods::CultureGood {
            known: true,
            factor_pm: 1000,
            used_year: 0,
            wanted_year: 0,
            arrival: None,
            comparison: None,
            skipped_year: None,
        };
        rules.goods.len()
    ];
    entries[barley].known = false;
    for place in &state.places {
        for pop in &place.pops {
            state
                .culture_goods
                .insert(pop.culture.clone(), entries.clone());
        }
    }
    let mut markets: Vec<_> = state
        .places
        .iter()
        .map(|place| place.market.clone())
        .collect();
    good_market::opening_markets(&rules, &state, &mut markets, hours(at(10, 5))).unwrap();
    for (place, market) in state.places.iter_mut().zip(markets) {
        place.market = market;
    }
    rehydrate_market_prices(&rules, &mut state).unwrap();
    assert!(
        !state.places[1]
            .market
            .0
            .contains_key(&u32::try_from(barley).unwrap())
    );
    let barley_key = u32::try_from(barley).unwrap();
    assert!(state.places[0].market.0[&barley_key].present_today);
    assert_ck477_settling_keeps_market_membership(&rules, &state);
    dispatch_ck477_trial_caravan(&rules, &mut state);
    let prices: Vec<_> = state
        .places
        .iter()
        .map(|place| place.prices_milli.clone())
        .collect();
    let outcome = market::run_opening_market(
        &rules,
        &mut state,
        &prices,
        &BTreeMap::new(),
        hours(at(10, 12)),
    )
    .unwrap();
    let entry = &state.places[1].market.0[&u32::try_from(barley).unwrap()];
    assert_eq!(entry.price_milli, rules.goods[barley].base_price * 1000);
    assert!(entry.present_today);
    assert!(
        outcome.trace.iter().any(|fill| fill.good == barley
            && fill.buyer_place == 1
            && matches!(
                fill.seller,
                ParticipantKind::Caravan {
                    expedition_number: 1,
                    ..
                }
            )
            && matches!(fill.buyer, ParticipantKind::Pop(_))
            && fill.quantity > 0),
        "trial must be funded and traded: {:?}",
        outcome.trace
    );
    assert_ck477_first_live_membership(&rules, &state, barley_key);
}
