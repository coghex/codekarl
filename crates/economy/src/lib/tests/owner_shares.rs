//! Tests for owner shares.

use super::*;
use crate::fixtures::indebted_monastery::{MAN, assert_labourers_inherited, indebted_monastery};
use crate::fixtures::owner_shares::assert_late_refusal_rolls_back;

#[test]
fn heir_persists_until_its_pop_dies_then_the_next_worker_inherits() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let mut state = shipped_production_fixture(&rules);
    let place = &mut state.places[0];
    place.buildings[1].kind = "demesne".into();
    place.buildings[1].employment[1].workers = 3;
    place.buildings[1].employment[2].workers = 2;
    assert_eq!(resolve_owner_shares(place, 1).unwrap(), [0, 1000, 0]);
    place.buildings[1].employment[1].workers = 1;
    place.buildings[1].employment[2].workers = 5;
    let bytes = state.to_bytes().unwrap();
    let mut restored = EconomyState::from_bytes(&bytes).unwrap();
    assert_eq!(
        resolve_owner_shares(&mut restored.places[0], 1).unwrap(),
        [0, 1000, 0]
    );
    restored.places[0].pops[1].workers = 0;
    restored.places[0].pops[1].dependents = 0;
    assert_eq!(
        resolve_owner_shares(&mut restored.places[0], 1).unwrap(),
        [0, 0, 1000]
    );
    assert_eq!(restored.places[0].buildings[1].heir, Some(2));
}

#[test]
fn saved_paused_owners_require_live_unstaffed_farm_and_valid_shares() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let mut state = shipped_production_fixture(&rules);
    let place = &mut state.places[0];
    place.buildings[0].employment.fill(Employment::default());
    for pop in &mut place.pops {
        pop.employment[0] = Employment::default();
    }
    place.buildings[0].paused_owners = BTreeMap::from([(0, 1000)]);
    validate_level_records(&rules, &state).unwrap();
    state.places[0].buildings[0].employment[0].workers = 1;
    state.places[0].buildings[0].employment[0]
        .jobs
        .insert("peasant_labour".into(), 1);
    state.places[0].pops[0].employment[0] = state.places[0].buildings[0].employment[0].clone();
    let loaded = EconomyState::from_bytes(&state.to_bytes().unwrap()).unwrap();
    assert!(
        validate_level_records(&rules, &loaded)
            .unwrap_err()
            .contains("paused owner")
    );
    state.places[0].buildings[0].employment[0] = Employment::default();
    state.places[0].pops[0].employment[0] = Employment::default();
    state.places[0].buildings[0].paused_owners.insert(1, 1);
    assert!(
        validate_level_records(&rules, &state)
            .unwrap_err()
            .contains("paused owner shares")
    );
    state.places[0].buildings[0].paused_owners = BTreeMap::from([(0, 1000)]);
    state.places[0].pops[0].workers = 0;
    state.places[0].pops[0].dependents = 0;
    assert!(
        validate_level_records(&rules, &state)
            .unwrap_err()
            .contains("paused owner shares")
    );
}

#[test]
fn paused_farm_owners_survive_save_and_unfilled_reopening_until_hiring() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let mut state = shipped_production_fixture(&rules);
    let farm = &mut state.places[0].buildings[0];
    farm.employment.fill(Employment::default());
    farm.paused_owners = BTreeMap::from([(0, 600), (1, 400)]);
    let bytes = state.to_bytes().unwrap();
    let mut restored = EconomyState::from_bytes(&bytes).unwrap();
    let place = &mut restored.places[0];
    assert_eq!(resolve_owner_shares(place, 0).unwrap(), [600, 400, 0]);
    assert!(!place.buildings[0].abandoned);
    place.pops[1].workers = 0;
    place.pops[1].dependents = 0;
    assert_eq!(resolve_owner_shares(place, 0).unwrap(), [1000, 0, 0]);
    assert_eq!(
        place.buildings[0].paused_owners,
        BTreeMap::from([(0, 1000)])
    );
    place.buildings[0].employment[0].workers = 1;
    assert_eq!(resolve_owner_shares(place, 0).unwrap(), [1000, 0, 0]);
    assert!(place.buildings[0].paused_owners.is_empty());
}

#[test]
fn recipe_culture_starts_with_largest_owner_type_and_follows_owner_shares() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let mut state = shipped_production_fixture(&rules);
    let place = &mut state.places[0];
    let mut second = place.pops[0].clone();
    second.culture = "other".into();
    second.workers = place.pops[0].workers + 1;
    place.pops.push(second);
    assert_eq!(
        opening_recipe_culture(&place.pops, "farm").as_deref(),
        Some("other")
    );
    let building = &mut place.buildings[0];
    building.recipe_state.culture = Some("other".into());
    update_recipe_culture(&place.pops, building, &[600, 0, 0, 400]);
    assert_eq!(building.recipe_state.culture.as_deref(), Some("connachta"));
    building.abandoned = true;
    update_recipe_culture(&place.pops, building, &[0, 0, 0, 0]);
    assert_eq!(building.recipe_state.culture.as_deref(), Some("connachta"));
}

#[test]
fn emptied_pop_after_a_named_death_settles_owners_and_undo_restores_the_buildings() {
    let (rules, mut state) = indebted_monastery("clergy", 1, 0);
    let before = state.clone();
    let undo = state
        .remove_character_head_named("fixture", 1, MAN, "age")
        .unwrap();
    assert_labourers_inherited(&rules, &state);
    state.restore_character_head(&undo);
    assert_eq!(state.places[0].buildings, before.places[0].buildings);
    assert_eq!(state, before);
}

#[test]
fn emptied_pop_after_a_named_move_settles_owners_and_undo_restores_the_buildings() {
    let (rules, mut state) = indebted_monastery("clergy", 1, 0);
    let before = state.clone();
    let undo = state
        .move_character_head_named(("fixture", 1), ("fixture", 0), MAN)
        .unwrap();
    assert_eq!(state.places[0].pops[1].workers, 0);
    assert_labourers_inherited(&rules, &state);
    state.restore_character_move(&undo);
    assert_eq!(state.places[0].buildings, before.places[0].buildings);
    assert_eq!(state, before);
}

#[test]
fn emptied_pop_after_a_named_death_is_restored_when_a_later_building_is_refused() {
    assert_late_refusal_rolls_back(|_, state| {
        state
            .remove_character_head_named("fixture", 1, MAN, "age")
            .map(drop)
    });
}
