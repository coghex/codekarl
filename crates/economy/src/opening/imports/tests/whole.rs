//! D. The whole function.

use super::common::{Table, add_workshop, good, handoff, ok, place, recipe_of, rules, run, state};
use crate::opening::imports::ImportReport;
use crate::opening_replay::StageAHandoff;
use crate::{EconomyState, Rules};

/// Three places: a home with a workshop that wants fuel, and two makers of salt, fuel and fish that also want things of each other.
fn world() -> (Rules, EconomyState, StageAHandoff, Table) {
    let mut rules = rules();
    recipe_of(
        &mut rules,
        crate::RecipeInput::Class("fuel".to_owned()),
        1000,
        1,
        100,
    );
    let mut home = place(&rules, "home", 6, 4);
    let works = add_workshop(&rules, &mut home);
    home.buildings[works].stock[good(&rules, "hardwood")] = 90;
    home.pops[0].stock[good(&rules, "sea_salt")] = 55;
    let mut north = place(&rules, "north", 60, 40);
    north.pops[0].stock[good(&rules, "white_fish")] = 5;
    let south = place(&rules, "south", 60, 40);
    let state = state(vec![home, north, south]);
    let handoff = handoff(
        &rules,
        &state,
        &[
            ("north", "sea_salt", 500, 500),
            ("north", "hardwood", 500, 40),
            ("south", "white_fish", 500, 500),
            ("south", "peat", 500, 500),
            ("south", "hardwood", 500, 500),
        ],
    );
    let table = Table::new(&[
        ("home", "north", 4),
        ("home", "south", 9),
        ("north", "south", 6),
    ]);
    (rules, state, handoff, table)
}

/// The units of each good in a place: its pops' stocks and its buildings'.
fn physical(rules: &Rules, state: &EconomyState) -> Vec<u64> {
    let mut total = vec![0; rules.goods.len()];
    for place in &state.places {
        for pop in &place.pops {
            for (sum, units) in total.iter_mut().zip(&pop.stock) {
                *sum += units;
            }
        }
        for building in &place.buildings {
            for (sum, units) in total.iter_mut().zip(&building.stock) {
                *sum += units;
            }
        }
    }
    total
}

fn same(a: &EconomyState, b: &EconomyState) -> bool {
    a == b
}

#[test]
fn the_count_holds_and_the_reports_totals_are_the_change_in_stock() {
    let (rules, mut state, handoff, mut table) = world();
    let before = physical(&rules, &state);
    let report = ok(&rules, &mut state, &handoff, &mut table);
    let after = physical(&rules, &state);
    let mut moved = 0;
    for good in 0..rules.goods.len() {
        let accepted = report.goods[good].0 + report.building_goods[good].0;
        assert_eq!(after[good], before[good] + accepted);
        assert_eq!(report.dispatched[good], accepted + report.lost[good]);
        moved += accepted;
    }
    assert!(moved > 0);
}

#[test]
fn a_second_run_from_the_same_inputs_gives_an_equal_state_and_report() {
    let (rules, state, handoff, _) = world();
    let (mut first, mut second) = (state.clone(), state);
    let table = |()| {
        Table::new(&[
            ("home", "north", 4),
            ("home", "south", 9),
            ("north", "south", 6),
        ])
    };
    let one: ImportReport = run(&rules, &mut first, &handoff, &mut table(())).unwrap();
    let two: ImportReport = run(&rules, &mut second, &handoff, &mut table(())).unwrap();
    assert_eq!(one, two);
    assert!(same(&first, &second));
}

/// What the function may change, set to what it started with in `after`.
fn restore_allowed(after: &mut EconomyState, before: &EconomyState) {
    for (place, was) in after.places.iter_mut().zip(&before.places) {
        for (pop, was) in place.pops.iter_mut().zip(&was.pops) {
            pop.stock.clone_from(&was.stock);
            pop.consumption.stock_spoilage = was.consumption.stock_spoilage.clone();
        }
        for (building, was) in place.buildings.iter_mut().zip(&was.buildings) {
            building.stock.clone_from(&was.stock);
            building
                .storehouse_accounts
                .clone_from(&was.storehouse_accounts);
            building.recipe_state.stock_spoilage = was.recipe_state.stock_spoilage.clone();
            building.recipe_state.communal_spoilage = was.recipe_state.communal_spoilage.clone();
            building.recipe_state.account_spoilage = was.recipe_state.account_spoilage.clone();
        }
    }
}

#[test]
fn nothing_but_stocks_accounts_and_their_ages_changes() {
    let (rules, state, handoff, mut table) = world();
    let mut after = state.clone();
    ok(&rules, &mut after, &handoff, &mut table);
    assert!(!same(&after, &state), "the case must change something");
    restore_allowed(&mut after, &state);
    assert!(same(&after, &state));
}

#[test]
fn a_handoff_or_state_that_does_not_fit_is_refused_and_nothing_is_changed() {
    let (rules, state, good_handoff, _) = world();
    let mut refusals: Vec<(&str, StageAHandoff)> = Vec::new();
    let mut missing = good_handoff.clone();
    missing.places.pop();
    refusals.push(("a place missing", missing));
    let mut reordered = good_handoff.clone();
    reordered.places.swap(1, 2);
    refusals.push(("places out of order", reordered));
    let mut short = good_handoff.clone();
    short.places[1].gross_produced.pop();
    refusals.push(("a short gross vector", short));
    let mut short_surplus = good_handoff.clone();
    short_surplus.places[2].export_surplus.pop();
    refusals.push(("a short surplus vector", short_surplus));
    let mut version = good_handoff.clone();
    version.rule_version += 1;
    refusals.push(("another rule version", version));
    for (what, bad) in refusals {
        let mut copy = state.clone();
        let mut table = Table::new(&[("home", "north", 4)]);
        assert!(run(&rules, &mut copy, &bad, &mut table).is_err(), "{what}");
        assert!(same(&copy, &state), "{what}");
    }
    for clear in 0..3 {
        let mut copy = state.clone();
        match clear {
            0 => copy.places[1].prices_milli.clear(),
            1 => copy.places[2].month_opening_prices_milli.clear(),
            _ => copy.places[0].price_drift_carries.clear(),
        }
        let before = copy.clone();
        let mut table = Table::new(&[("home", "north", 4)]);
        assert!(
            run(&rules, &mut copy, &good_handoff, &mut table).is_err(),
            "prices {clear}"
        );
        assert!(same(&copy, &before), "prices {clear}");
    }
}
