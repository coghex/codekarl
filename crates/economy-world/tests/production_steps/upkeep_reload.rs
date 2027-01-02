//! Upkeep that is set aside, through a reload.

use ck_economy::EconomyState;
use ck_economy::internal::production_tests::state_records::HoldSplit;
use ck_economy_herds_upkeep::internal::production_tests::upkeep::{
    DailyNeed, allocate_building_daily,
};
use ck_economy_production::fixtures::{
    add_building, generic_test_wood_tool, good, place, rules, world,
};
use ck_economy_production::internal::opening_replay::check_recipe_state;

#[test]
fn ck519_reserved_and_upkeep_pantry_survives_reload() {
    use ck_sim::Canonical;

    let mut rules = rules();
    generic_test_wood_tool(&mut rules);
    let wood = good(&rules, "hardwood");
    let mut place = place(&rules, 1);
    let farm = add_building(&rules, &mut place, "farm", 1);
    let building = &mut place.buildings[farm];
    building.stock[wood] = 1;
    building
        .recipe_state
        .pantry_milli
        .insert("hardwood".into(), 900);
    let mut reserved_pantry = vec![0; rules.goods.len()];
    reserved_pantry[wood] = 900;
    let prices = rules
        .goods
        .iter()
        .map(|good| good.base_price)
        .collect::<Vec<_>>();
    let needs = [DailyNeed {
        level: 0,
        class: "tools".into(),
        milli: 200,
        own_supply_micro: 0,
    }];
    let (_, opened) = allocate_building_daily(
        &rules,
        &prices,
        building,
        &vec![0; rules.goods.len()],
        &reserved_pantry,
        &vec![HoldSplit::default(); rules.goods.len()],
        &needs,
    )
    .unwrap();
    assert_eq!(opened[wood], 1);
    assert_eq!(building.recipe_state.pantry_milli["hardwood"], 1700);
    let definition = rules
        .buildings
        .iter()
        .find(|item| item.id == "farm")
        .unwrap();
    check_recipe_state(&rules, definition, building, "farm").unwrap();
    let world = world(vec![place]);
    let loaded = EconomyState::from_bytes(&world.to_bytes().unwrap()).unwrap();
    let loaded_building = &loaded.places[0].buildings[farm];
    assert_eq!(loaded_building.recipe_state.pantry_milli["hardwood"], 1700);
    check_recipe_state(&rules, definition, loaded_building, "farm").unwrap();
    let mut invalid = loaded_building.clone();
    invalid
        .recipe_state
        .output_milli
        .insert("hardwood".into(), 1000);
    assert!(check_recipe_state(&rules, definition, &invalid, "farm").is_err());
}
