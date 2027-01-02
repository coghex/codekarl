//! Whole-day supply opening test (moved from `ck-economy` in CK-924).

use ck_economy_consumption::fixtures::supply_support::survival_draw_fixture;
use ck_economy_consumption::fuel::draw_and_burn;
use ck_economy_production::internal::testing::{supply_annual_targets, supply_plan_stock};

use super::*;

#[test]
fn owner_survival_draw_takes_assigned_wood_but_not_a_second_load_for_comfort() {
    let (rules, mut place, farm, wood) = survival_draw_fixture();
    let mut opened_pantry = place.clone();
    opened_pantry.buildings[farm]
        .recipe_state
        .pantry_milli
        .insert("hardwood".into(), 500);
    let mut live = EconomyState {
        places: vec![place.clone()],
        ..Default::default()
    };
    run_daily_economy(
        &rules,
        &mut live,
        Date {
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
    let mut ledger = DailyConsumptionLedger {
        opened: vec![0; rules.goods.len()],
        ..Default::default()
    };
    draw_and_burn(&rules, &mut place, 0, &prices, &mut ledger).unwrap();
    assert_eq!(
        place.buildings[farm].stock[wood], 1,
        "only one assigned load is needed for survival"
    );
    assert_eq!(place.pops[0].consumption.comfort_milli, 900);
    let mut pantry_ledger = DailyConsumptionLedger {
        opened: vec![0; rules.goods.len()],
        ..Default::default()
    };
    draw_and_burn(&rules, &mut opened_pantry, 0, &prices, &mut pantry_ledger).unwrap();
    assert_eq!(
        opened_pantry.buildings[farm].recipe_state.pantry_milli["hardwood"],
        500
    );
    assert_eq!(opened_pantry.buildings[farm].stock[wood], 1);
    let def = rules.building_def("farm").unwrap();
    let targets = supply_annual_targets(
        &rules,
        def,
        &place.buildings[farm],
        place.supply_year,
        &prices,
    )
    .unwrap();
    let wants = supply_plan_stock(&rules, &place.buildings[farm], &prices, &targets)
        .unwrap()
        .wants;
    // CK-499 orders cheaper brushwood and iron for structural shortfalls.
    assert_eq!(wants[wood], 0);
    assert!(wants[good(&rules, "brushwood")] > 0);
    assert!(wants[good(&rules, "iron_tools")] > 0);
}
