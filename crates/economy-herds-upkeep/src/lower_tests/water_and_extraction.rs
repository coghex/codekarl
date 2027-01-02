//! Tests for the access to water.

use crate::fixtures::{flatten_pasture, shipped_production_fixture, shipped_rules};
use crate::*;
use ck_sim::Canonical;
use std::collections::BTreeMap;

#[test]
fn water_conditions_round_trip_and_invalid_roughness_and_ponds_are_refused() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let mut state = shipped_production_fixture(&rules);
    state.waters.seed = 921;
    state.places[0].waters.oily_share_pm = 420;
    state.places[0].waters.abundance_pm = 1450;
    let bytes = state.to_bytes().unwrap();
    let loaded = EconomyState::from_bytes(&bytes).unwrap();
    assert_eq!(loaded.to_bytes().unwrap(), bytes);
    assert_eq!(loaded.waters, state.waters);
    assert_eq!(loaded.places[0].waters, state.places[0].waters);
    let lands = BTreeMap::from([(
        "fixture".into(),
        LandCounts {
            sea: 1,
            ..LandCounts::default()
        },
    )]);
    state.places[0].waters.rough_pm[0] = 901;
    assert!(
        validate_water_access(&rules, &lands, &state)
            .unwrap_err()
            .contains("water conditions")
    );
    state.places[0].waters.rough_pm[0] = 900;
    let farm = rules.buildings.iter().find(|b| b.id == "farm").unwrap();
    let pond = farm
        .methods
        .iter()
        .position(|m| m.id == "pond_fishing")
        .unwrap();
    state.places[0].buildings[0].level_records[0].method = u32::try_from(pond).unwrap();
    assert!(
        validate_water_access(&rules, &lands, &state)
            .unwrap_err()
            .contains("pond_fishing")
    );
}
