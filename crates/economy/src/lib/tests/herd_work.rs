//! Tests for herd work.

use super::*;

#[test]
fn herder_soft_cap_can_be_below_the_land_limit() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let mut state = shipped_production_fixture(&rules);
    let building = &mut state.places[0].buildings[0];
    building.kind = "demesne".into();
    building.levels = 4;
    let definition = rules
        .buildings
        .iter()
        .find(|item| item.id == "demesne")
        .unwrap();
    let method = definition
        .methods
        .iter()
        .position(|item| item.herding.as_deref() == Some("cattle"))
        .unwrap();
    building.method_levels = vec![0; definition.methods.len()];
    building.method_levels[method] = 4;
    building.level_records = (0..4)
        .map(|number| {
            level(
                number,
                u32::try_from(method).unwrap(),
                Some("pasture"),
                MATURE_PAYDAYS,
            )
        })
        .collect();
    building.employment[0].jobs.insert("herder".into(), 1);
    assert_eq!(herd_maximums(&rules, building).unwrap()[0], Some(40));
}
