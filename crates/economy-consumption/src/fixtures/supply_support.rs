//! Places and rules that the tests of more than one crate share (from `support.rs`).

use crate::Rules;
use ck_economy::fixtures::supply_support::rules;

/// Shared supply fixture for daily price and owner-draw tests.
#[expect(
    clippy::unwrap_used,
    reason = "test-fixture helper shared via test-fixtures"
)]
pub fn survival_draw_fixture() -> (Rules, crate::PlaceState, usize, usize) {
    use ck_economy::fixtures::add_building;
    use ck_economy::fixtures::good;
    use ck_economy::fixtures::own;
    use ck_economy::fixtures::place;
    let rules = rules();
    let mut place = place(&rules, 1);
    let farm = add_building(&rules, &mut place, "farm", 2);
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
    place.buildings[farm].method_levels[method] = 2;
    for number in 0..2 {
        place.buildings[farm]
            .level_records
            .push(ck_economy::fixtures::level(
                number,
                u32::try_from(method).unwrap(),
                Some("pasture"),
                13,
            ));
    }
    let definition = rules.buildings.iter().find(|def| def.id == "farm").unwrap();
    for record in &mut place.buildings[farm].level_records {
        record.unpaid_work = ck_economy::internal::seasonal_accounts(
            &rules,
            definition,
            &definition.methods[method],
        );
    }
    let wood = good(&rules, "hardwood");
    place.pops[0].workers = 1;
    place.pops[0].dependents = 0;
    place.pops[0].stock.fill(0);
    place.pops[0].stock[wood] = 9;
    place.pops[0].consumption.comfort_milli = 0;
    place.pops[0].consumption.hearth_milli = 600;
    place.dh_months = vec![0; 12];
    place.dh_months[0] = 61_277;
    assert_eq!(
        ck_economy::fuel::fuel_year_target(&rules, &place, &place.pops[0]).unwrap(),
        9_700
    );
    assert_eq!(
        crate::fuel::comfort_target(&rules, &place, &place.pops[0]).unwrap(),
        1_200
    );
    place.buildings[farm].stock[wood] = 2;
    (rules, place, farm, wood)
}
