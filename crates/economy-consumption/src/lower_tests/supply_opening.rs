//! Fuel comfort and survival draws.

use crate::fixtures::supply_support::survival_draw_fixture;
use crate::fuel;

#[test]
fn opening_fuel_assigns_only_surplus_to_comfort() {
    let (mut rules, mut place, _, wood) = survival_draw_fixture();
    rules.goods[wood].pop_limit_milli = 10_000;
    place.pops[0].stock.fill(0);
    place.pops[0].consumption.hearth_milli = 0;
    place.pops[0].stock[wood] = 10;
    fuel::assign_comfort_with_locks(
        &rules,
        &mut place,
        &ck_economy::contracts::PlaceEstateLocks::default(),
    )
    .unwrap();
    assert_eq!(place.pops[0].stock[wood], 10);
    assert_eq!(place.pops[0].consumption.comfort_milli, 300);
}

#[test]
fn later_survival_draw_is_bounded_by_stock_and_personal_room() {
    let (mut rules, mut place, farm, wood) = survival_draw_fixture();
    place.dh_months[0] = 100_000;
    place.pops[0].consumption.hearth_milli = 0;
    let prices = place.prices_milli.clone();
    let mut ledger = crate::DailyConsumptionLedger {
        opened: vec![0; rules.goods.len()],
        ..Default::default()
    };
    let mut stock_limited = place.clone();
    stock_limited.buildings[farm].stock[wood] = 1;
    fuel::draw_and_burn(&rules, &mut stock_limited, 0, &prices, &mut ledger).unwrap();
    assert_eq!(stock_limited.buildings[farm].stock[wood], 0);

    rules.goods[wood].pop_limit_milli = 10_000;
    let mut room_limited = place;
    let mut ledger = crate::DailyConsumptionLedger {
        opened: vec![0; rules.goods.len()],
        ..Default::default()
    };
    fuel::draw_and_burn(&rules, &mut room_limited, 0, &prices, &mut ledger).unwrap();
    assert_eq!(room_limited.buildings[farm].stock[wood], 1);
}

#[test]
fn later_survival_draw_uses_unassigned_before_assigned_stock() {
    let (rules, mut place, farm, wood) = survival_draw_fixture();
    // Keep one load beyond the eighteen assigned to the existing purposes.
    place.buildings[farm].stock[wood] = 19;
    let prices = place.prices_milli.clone();
    let (_, protected) = crate::building_supply_protection(&rules, &place, &prices).unwrap();
    assert_eq!(protected[farm][wood], 18);
    let mut ledger = crate::DailyConsumptionLedger {
        opened: vec![0; rules.goods.len()],
        ..Default::default()
    };
    fuel::draw_and_burn(&rules, &mut place, 0, &prices, &mut ledger).unwrap();
    assert_eq!(place.buildings[farm].stock[wood], 18);
}
