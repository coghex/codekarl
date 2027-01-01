//! Tests for economy save.

use super::*;

#[test]
fn economy_save_preserves_recipe_work_and_fleece() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let mut state = shipped_production_fixture(&rules);
    let recipe_state = &mut state.places[0].buildings[0].recipe_state;
    recipe_state.pantry_milli.insert("oats".into(), 250);
    recipe_state.output_milli.insert("beef".into(), 500);
    recipe_state.fleece.insert("sheep".into(), 60_000);
    recipe_state.culture = Some("connachta".into());
    recipe_state.work_in_hand.insert(
        "butchering".into(),
        WorkInHand {
            species: "cattle".into(),
            work_milli: 1000,
            outputs_milli: BTreeMap::from([("beef".into(), 110_000)]),
            ..WorkInHand::default()
        },
    );
    let expected = recipe_state.clone();
    let loaded = EconomyState::from_bytes(&state.to_bytes().unwrap()).unwrap();
    assert_eq!(loaded.places[0].buildings[0].recipe_state, expected);
}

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

#[test]
fn invalid_saved_food_is_rejected_before_play() {
    let rules = fixtures::rules();
    let mut state = fixtures::world(vec![fixtures::place(&rules, 1)]);
    assert!(validate_food_state(&rules, &state).is_ok());
    state.places[0].pops[0].consumption.protein_pm = 1001;
    assert!(validate_food_state(&rules, &state).is_err());
    state.places[0].pops[0].consumption.protein_pm = 0;
    let nonfood = fixtures::good(&rules, "herbs");
    state.places[0].pops[0].consumption.pantry_kcal = vec![0; rules.goods.len()];
    state.places[0].pops[0].consumption.pantry_kcal[nonfood] = 1;
    assert!(validate_food_state(&rules, &state).is_err());
}

#[test]
fn ck499_economy_schema_refuses_pre_condition_state_bytes() {
    let rules = fixtures::rules();
    let state = fixtures::world(vec![fixtures::place(&rules, 1)]);
    let bytes = state.to_bytes().unwrap();
    assert_eq!(
        EconomyState::from_bytes(&bytes)
            .unwrap()
            .to_bytes()
            .unwrap(),
        bytes
    );
    // The CK-680 layout has no value ahead in a contract's directions: its marker is refused.
    let mut previous = Vec::new();
    0x434b_3830_u32.encode(&mut previous).unwrap();
    previous.extend_from_slice(&bytes[size_of::<u32>()..]);
    assert!(matches!(
        EconomyState::from_bytes(&previous),
        Err(CanonicalError::BadTag {
            ty: "economy schema",
            ..
        })
    ));
    let old_shape = &bytes[size_of::<u32>()..];
    assert!(matches!(
        EconomyState::from_bytes(old_shape),
        Err(CanonicalError::BadTag {
            ty: "economy schema",
            ..
        })
    ));
}
