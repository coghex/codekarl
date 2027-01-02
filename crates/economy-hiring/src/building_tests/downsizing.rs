//! What a building that gives up units keeps.

use crate::fixtures::{level_farms::beekeepers_farm as farm, lose_units as settle};

#[test]
fn a_downsize_takes_the_unused_units_then_the_ordered_records_and_a_ruin() {
    let (rules, mut place, farm) = farm(7, true, 15);
    // The order the look saved: the paused record, then the poorest working beekeeper.
    settle(&rules, &mut place, farm, &[7, 3]);
    let building = &place.buildings[farm];
    assert_eq!(building.units, 10);
    let numbers = building.level_records.len();
    assert_eq!(numbers, 6);
    assert_eq!(building.condition.ruins.len(), 1);
    assert_eq!(building.condition.ruins[0].units, 5);
    // Every remaining unit is used: five of mixed farming and five beekeepers.
    let def = crate::staffed_production::definition(&rules, building).unwrap();
    let used = building
        .level_records
        .iter()
        .map(|record| def.methods[record.method as usize].size_units)
        .sum::<u32>();
    assert_eq!(used, 10);
}

#[test]
fn a_small_building_loses_all_its_units() {
    let (rules, mut place, farm) = farm(0, false, 5);
    settle(&rules, &mut place, farm, &[0]);
    let building = &place.buildings[farm];
    assert_eq!(building.units, 0);
    assert!(building.level_records.is_empty());
    assert!(building.condition.ruins_only);
}
