//! CK-576 (opening stocks, slice 1): the grouped planner takes three or more disjoint requirements.
//!
//! Both cases use the shipped rules. One `fish_curing` batch needs 1 effective unit of `fresh_fish` (a `white_fish` supplies
//! 37/100), 1/4 of `salt` (a `sea_salt` supplies 1) and 5/1000 of `fuel` (a `hardwood` supplies 1).

use super::*;
use crate::{Date, Method, RecipeInput};
use std::collections::BTreeMap;

fn q(numerator: i128, denominator: i128) -> ExactRatio {
    ExactRatio::from_signed(numerator, denominator)
}

fn curing(rules: &Rules) -> &Method {
    rules
        .buildings
        .iter()
        .find(|building| building.id == "farm")
        .unwrap()
        .methods
        .iter()
        .find(|method| method.id == "fish_curing")
        .unwrap()
}

fn base_prices(rules: &Rules) -> Vec<u64> {
    rules
        .goods
        .iter()
        .map(|good| good.base_price * 1000)
        .collect()
}

/// A balance of zero but for the named goods, in thousandths of a unit.
fn held(rules: &Rules, goods: &[(&str, i128)]) -> Vec<ExactRatio> {
    let mut balance = vec![ExactRatio::ZERO; rules.goods.len()];
    for (id, milli) in goods {
        balance[crate::fixtures::good(rules, id)] = q(*milli, 1000);
    }
    balance
}

#[test]
fn three_disjoint_requirements_are_limited_by_the_scarcest() {
    let rules = crate::fixtures::shipped();
    let prices = base_prices(&rules);
    let method = curing(&rules);
    let requirements = recipe_batch::requirements(&rules, method, &method.recipes[0]).unwrap();
    assert_eq!(requirements.len(), 3);
    let all = vec![true; requirements.len()];
    let batches = |balance: &[ExactRatio], maximum: ExactRatio| {
        complete_batches(&rules, &prices, balance, &requirements, &all, &maximum).unwrap()
    };

    let enough = held(
        &rules,
        &[("white_fish", 3000), ("sea_salt", 1000), ("hardwood", 5)],
    );
    // The three limits are 111/100 (fish), 4 (salt) and 1 (fuel).
    assert_eq!(batches(&enough, q(100, 1)), q(1, 1));
    assert_eq!(batches(&enough, q(1, 2)), q(1, 2));
    let short_fuel = held(
        &rules,
        &[("white_fish", 3000), ("sea_salt", 1000), ("hardwood", 2)],
    );
    assert_eq!(batches(&short_fuel, q(100, 1)), q(2, 5));
    let no_salt = held(&rules, &[("white_fish", 3000), ("hardwood", 5)]);
    assert_eq!(batches(&no_salt, q(100, 1)), q(0, 1));

    // Two of three requirements asking the same fuel class share every member: refused whatever is held.
    let shared = [
        requirements[2].clone(),
        requirements[1].clone(),
        requirements[2].clone(),
    ];
    for balance in [&enough, &no_salt] {
        let error = complete_batches(
            &rules,
            &prices,
            balance,
            &shared,
            &[true, true, true],
            &q(100, 1),
        )
        .unwrap_err();
        assert_eq!(error.entry, "supply.group");
        assert_eq!(error.problem, "three or more requirements share a good");
    }
    let error = complete_batches(&rules, &prices, &enough, &[], &[], &q(100, 1)).unwrap_err();
    assert_eq!(error.problem, "unsupported requirements");
}

#[test]
fn a_curing_recipe_in_a_group_is_planned_end_to_end() {
    let mut rules = crate::fixtures::shipped();
    // A second, much cheaper way to make cured fish whose one input nothing in the curer's classes can serve.
    let mut alternative = curing(&rules).recipes[0].clone();
    alternative.input = RecipeInput::Good("clay".into());
    alternative.input_units = 1;
    alternative.input_denominator = 1000;
    alternative.extra_inputs.clear();
    rules
        .buildings
        .iter_mut()
        .find(|building| building.id == "farm")
        .unwrap()
        .methods
        .iter_mut()
        .find(|method| method.id == "fish_curing")
        .unwrap()
        .recipes
        .push(alternative);
    rules.validate("fixture").unwrap();

    let fish = crate::fixtures::good(&rules, "white_fish");
    let salt = crate::fixtures::good(&rules, "sea_salt");
    let wood = crate::fixtures::good(&rules, "hardwood");
    let clay = crate::fixtures::good(&rules, "clay");
    let method = rules
        .buildings
        .iter()
        .find(|building| building.id == "farm")
        .unwrap()
        .methods
        .iter()
        .position(|method| method.id == "fish_curing")
        .unwrap();
    let mut place = crate::fixtures::place(&rules, 1);
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    place.buildings[farm].method_levels.fill(0);
    place.buildings[farm].method_levels[method] = 1;
    crate::tests::sync_levels(&rules, &mut place.buildings[farm]);
    crate::swap_tests::own(&mut place, farm, 0, 1);
    place.buildings[farm].stock[fish] = 3;
    place.buildings[farm].stock[salt] = 1;
    place.buildings[farm].stock[wood] = 1;
    place.prices_milli[clay] = 1;
    let prices = place.prices_milli.clone();
    let definition = rules
        .buildings
        .iter()
        .find(|building| building.id == "farm")
        .unwrap();

    // 1. One group, whose preferred recipe is the added one: curing is the alternative that goes through the limit.
    let found = groups(
        &rules,
        definition,
        &place.buildings[farm],
        place.supply_year,
        &prices,
    )
    .unwrap();
    assert_eq!(found.len(), 1);
    let group = &found[0];
    assert!(matches!(
        group.recipes[group.preferred].requirements.as_slice(),
        [only] if matches!(only.input, Input::Good(index) if index == clay)
    ));
    assert_eq!(group.recipes.len(), 2);

    // 2. The fish allow 111/100 curing batches: 3 fish, 111/400 salt and 111/20000 hardwood are claimed, each rounded up to
    // whole units.
    let mut stock = place.buildings[farm].stock.clone();
    let mut pantry = vec![ExactRatio::ZERO; rules.goods.len()];
    plan(
        &rules,
        &place.buildings[farm],
        &prices,
        &mut stock,
        &mut pantry,
        group,
    )
    .unwrap();
    assert_eq!((stock[fish], stock[salt], stock[wood]), (0, 0, 0));

    // 3. The building's cached plan protects all of it.
    let cached = crate::supply::cached_plan(&rules, &place, farm, &prices, "fixture").unwrap();
    assert_eq!(
        (
            cached.protected[fish],
            cached.protected[salt],
            cached.protected[wood]
        ),
        (3, 1, 1)
    );

    // 4. The owning pop's trader view is built.
    crate::swap::trader_view_with_taste(&rules, &place, 0, None).unwrap();

    // 6. One day of the live economy runs.
    crate::tests::prepare_test_people(&mut place);
    let mut state = crate::fixtures::world(vec![place]);
    let date = Date {
        year: 768,
        month: 11,
        day: 1,
        hour: 12,
    };
    crate::run_daily_economy(&rules, &mut state, date).unwrap();
}

#[test]
fn the_owned_curing_group_survives_the_deferred_opening_and_first_noon() {
    let mut rules = crate::fixtures::shipped();
    rules.expedition.looks = true;
    let mut alternative = curing(&rules).recipes[0].clone();
    alternative.input = RecipeInput::Good("clay".into());
    alternative.input_units = 1;
    alternative.input_denominator = 1000;
    alternative.extra_inputs.clear();
    let definition = rules
        .buildings
        .iter_mut()
        .find(|building| building.id == "farm")
        .unwrap();
    let curing_index = definition
        .methods
        .iter()
        .position(|method| method.id == "fish_curing")
        .unwrap();
    definition.methods[curing_index].recipes.push(alternative);
    let units = definition.methods[curing_index].size_units;
    let scenario_data = crate::noble_tests::start_data(None, 0, 0, 1);
    let starts = [crate::StartLocation {
        id: "fort".into(),
        kind: "ringfort".into(),
        size: 1,
        latitude_e4: 530_000,
        land: crate::noble_tests::pasture(100, 1000),
    }];
    let date = Date {
        year: 768,
        month: 11,
        day: 1,
        hour: 0,
    };
    let (mut state, _) =
        crate::build_structural_state(&rules, &scenario_data, &starts, date, 42, &BTreeMap::new())
            .unwrap();
    let place = &mut state.places[0];
    let farm = place
        .buildings
        .iter()
        .position(|building| building.kind == "farm")
        .unwrap();
    let building = &mut place.buildings[farm];
    building.method_levels.fill(0);
    building.method_levels[curing_index] = 1;
    building.levels = 1;
    building.units = units;
    building.herds.fill(0);
    building.stock.fill(0);
    building.recipe_state.fleece.clear();
    crate::tests::sync_levels(&rules, building);
    crate::fill_starting_employment(&rules, &mut place.pops, &mut place.buildings);
    let (handoff, _) = crate::complete_stage_a(
        &rules,
        &scenario_data,
        &starts,
        date,
        &crate::OpeningPeople::unnamed(42),
        &mut state,
    )
    .unwrap();
    let place = &state.places[0];
    let building = &place.buildings[farm];
    assert_eq!(building.method_levels[curing_index], 1);
    assert!(building.employment.iter().any(|entry| entry.workers > 0));
    let (shares, abandoned) = crate::owner_shares_readonly(place, farm).unwrap();
    assert!(!abandoned && shares.iter().any(|share| *share > 0));
    let definition = rules
        .buildings
        .iter()
        .find(|building| building.id == "farm")
        .unwrap();
    assert_eq!(
        groups(
            &rules,
            definition,
            building,
            place.supply_year,
            &place.prices_milli
        )
        .unwrap()[0]
            .recipes
            .len(),
        2
    );
    let mut ways = crate::opening::imports::tests::common::Table::new(&[]);
    let start = ck_sim::GameTime::from_date(date).unwrap().hours();
    crate::run_opening(
        &rules,
        &mut state,
        &handoff,
        None,
        start,
        42,
        &mut ways,
        &mut (),
    )
    .unwrap();
    crate::run_daily_economy(&rules, &mut state, Date { hour: 12, ..date }).unwrap();
}
