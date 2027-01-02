//! Tests for owner shares.

use super::*;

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
