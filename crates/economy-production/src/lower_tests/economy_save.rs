//! Tests for economy save.

use crate::fixtures::{flatten_pasture, shipped_production_fixture, shipped_rules};
use crate::production_validation::check_recipe_state;

#[test]
fn saved_fleece_must_fit_the_corresponding_herd() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let mut state = shipped_production_fixture(&rules);
    let farm = rules
        .buildings
        .iter()
        .find(|building| building.id == "farm")
        .unwrap();
    let building = &mut state.places[0].buildings[0];
    building.recipe_state.fleece.insert("sheep".into(), 60_001);
    assert!(check_recipe_state(&rules, farm, building, "farm").is_err());
    building.recipe_state.fleece.insert("sheep".into(), 60_000);
    assert!(check_recipe_state(&rules, farm, building, "farm").is_ok());
    building.herds[2] = 0;
    assert!(check_recipe_state(&rules, farm, building, "farm").is_err());
}
