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
        &crate::contracts::PlaceEstateLocks::default(),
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

#[test]
fn owner_survival_draw_takes_assigned_wood_but_not_a_second_load_for_comfort() {
    let (rules, mut place, farm, wood) = survival_draw_fixture();
    let mut opened_pantry = place.clone();
    opened_pantry.buildings[farm]
        .recipe_state
        .pantry_milli
        .insert("hardwood".into(), 500);
    let mut live = crate::EconomyState {
        places: vec![place.clone()],
        ..Default::default()
    };
    crate::run_daily_economy(
        &rules,
        &mut live,
        ck_sim::Date {
            year: 768,
            month: 1,
            day: 2,
            hour: 12,
        },
    )
    .unwrap();
    assert_eq!(
        live.places[0].buildings[farm].stock[wood], 1,
        "hardwood is no longer opened for tools before the household draw"
    );
    assert_eq!(live.places[0].pops[0].consumption.comfort_milli, 900);
    let prices = place.prices_milli.clone();
    let mut ledger = crate::DailyConsumptionLedger {
        opened: vec![0; rules.goods.len()],
        ..Default::default()
    };
    fuel::draw_and_burn(&rules, &mut place, 0, &prices, &mut ledger).unwrap();
    assert_eq!(
        place.buildings[farm].stock[wood], 1,
        "only one assigned load is needed for survival"
    );
    assert_eq!(place.pops[0].consumption.comfort_milli, 900);
    let mut pantry_ledger = crate::DailyConsumptionLedger {
        opened: vec![0; rules.goods.len()],
        ..Default::default()
    };
    fuel::draw_and_burn(&rules, &mut opened_pantry, 0, &prices, &mut pantry_ledger).unwrap();
    assert_eq!(
        opened_pantry.buildings[farm].recipe_state.pantry_milli["hardwood"],
        500
    );
    assert_eq!(opened_pantry.buildings[farm].stock[wood], 1);
    let definition = rules.buildings.iter().find(|def| def.id == "farm").unwrap();
    let targets = annual_targets(
        &rules,
        definition,
        &place.buildings[farm],
        place.supply_year,
        &prices,
    )
    .unwrap();
    let plan = plan_stock(&rules, &place.buildings[farm], &prices, &targets).unwrap();
    // CK-499 orders cheaper brushwood and iron for structural shortfalls.
    assert_eq!(plan.wants[wood], 0);
    assert!(plan.wants[crate::swap_tests::good(&rules, "brushwood")] > 0);
    assert!(plan.wants[crate::swap_tests::good(&rules, "iron_tools")] > 0);
}
