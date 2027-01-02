//! Tests for building levels.

use crate::fixtures::{farm_with, level, level_rules, shipped_production_fixture};
use crate::*;

#[test]
fn footprint_uses_building_units_not_method_levels() {
    let rules = level_rules();
    let mut state = shipped_production_fixture(&rules);
    farm_with(&rules, &mut state, vec![level(0, 0, Some("pasture"), 13)]);
    let farm = &mut state.places[0].buildings[0];
    farm.units = 7;
    assert_eq!(
        building_footprint(&rules, &state.places[0].buildings[..1]).unwrap(),
        2800
    );
    state.places[0].buildings[0].method_levels[0] = 0;
    assert_eq!(
        building_footprint(&rules, &state.places[0].buildings[..1]).unwrap(),
        2800
    );
}
