//! Fuel comfort and survival draws.

use super::*;

#[test]
fn field_tools_do_not_create_a_building_fuel_reserve() {
    use crate::swap_tests::{add_building, good, own};
    let rules = rules();
    let mut place = crate::swap_tests::place(&rules, 1);
    let farm = add_building(&rules, &mut place, "farm", 1);
    own(&mut place, farm, 0, 1);
    let method = rules
        .buildings
        .iter()
        .find(|def| def.id == "farm")
        .unwrap()
        .methods
        .iter()
        .position(|method| method.id == "mixed_farming")
        .unwrap();
    place.buildings[farm].units = 100;
    place.buildings[farm].method_levels[method] = 1;
    place.buildings[farm]
        .level_records
        .push(crate::tests::level(
            0,
            u32::try_from(method).unwrap(),
            Some("pasture"),
            13,
        ));
    let wood = good(&rules, "hardwood");
    place.buildings[farm].stock[wood] = 1;
    assert_eq!(
        crate::no_building_fuel_reserves(&rules, &place, &place.prices_milli)[farm][wood],
        0
    );
}
