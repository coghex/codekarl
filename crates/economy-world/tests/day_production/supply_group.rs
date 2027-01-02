//! Whole-day supply group test (moved from `ck-economy` in CK-924).

use ck_economy::internal::testing::supply_group_preferred_is_single_good;
use ck_economy_market::internal::swap::trader_view_with_taste;
use ck_economy_production::internal::opening::groups;
use ck_economy_production::internal::testing::{cached_plan, supply_group_plan};
use ck_sim::exact_ratio::ExactRatio;

use super::*;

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

#[test]
fn a_curing_recipe_in_a_group_is_planned_end_to_end() {
    let mut rules = shipped();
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

    let fish = good(&rules, "white_fish");
    let salt = good(&rules, "sea_salt");
    let wood = good(&rules, "hardwood");
    let clay = good(&rules, "clay");
    let method = rules
        .buildings
        .iter()
        .find(|building| building.id == "farm")
        .unwrap()
        .methods
        .iter()
        .position(|method| method.id == "fish_curing")
        .unwrap();
    let mut place = place(&rules, 1);
    let farm = add_building(&rules, &mut place, "farm", 1);
    place.buildings[farm].method_levels.fill(0);
    place.buildings[farm].method_levels[method] = 1;
    sync_levels(&rules, &mut place.buildings[farm]);
    own(&mut place, farm, 0, 1);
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
    assert!(supply_group_preferred_is_single_good(group, clay));
    assert_eq!(group.recipes.len(), 2);

    // 2. The fish allow 111/100 curing batches: 3 fish, 111/400 salt and 111/20000 hardwood are claimed, each rounded up to
    // whole units.
    let mut stock = place.buildings[farm].stock.clone();
    let mut pantry = vec![ExactRatio::ZERO; rules.goods.len()];
    supply_group_plan(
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
    let cached = cached_plan(&rules, &place, farm, &prices, "fixture").unwrap();
    assert_eq!(
        (
            cached.protected[fish],
            cached.protected[salt],
            cached.protected[wood]
        ),
        (3, 1, 1)
    );

    // 4. The owning pop's trader view is built.
    trader_view_with_taste(&rules, &place, 0, None).unwrap();

    // 6. One day of the live economy runs.
    prepare_test_people(&mut place);
    let mut state = world(vec![place]);
    let date = Date {
        year: 768,
        month: 11,
        day: 1,
        hour: 12,
    };
    run_daily_economy(&rules, &mut state, date).unwrap();
}
