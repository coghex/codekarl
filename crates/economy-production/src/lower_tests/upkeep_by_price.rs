//! What upkeep and repair are planned from as prices change.

use crate::fixtures::{add_building, good, herd_rules, own, place};
use crate::supply::cached_plan;
use ck_economy::BuildingCost;
use ck_economy::building_condition::{RepairAmount, RepairIntent};
use std::collections::BTreeMap;

#[test]
fn ck477_prices_reassign_structural_upkeep_and_repair_without_spending_stock() {
    let mut rules = herd_rules();
    let wood = good(&rules, "hardwood");
    let brush = good(&rules, "brushwood");
    rules.building_class_values.insert(
        "wood".into(),
        BTreeMap::from([("hardwood".into(), 1000), ("brushwood".into(), 1000)]),
    );
    let mut home = place(&rules, 1);
    let farm = add_building(&rules, &mut home, "farm", 0);
    own(&mut home, farm, 0, 1);
    home.buildings[farm].units = 5;
    let building_form = home.buildings[farm].form.key().to_owned();
    *rules
        .building_costs
        .get_mut("farm")
        .unwrap()
        .get_mut(&building_form)
        .unwrap() = BuildingCost {
        wood: 300,
        work_days: 1,
        ..BuildingCost::default()
    };
    home.buildings[farm].condition.value = 60_000;
    let mut without_repair = home.clone();
    home.buildings[farm].condition.repair_intent = Some(RepairIntent {
        target: 120_000,
        remaining_materials: BTreeMap::from([(
            "wood".into(),
            RepairAmount(ck_sim::exact_ratio::ExactRatio::from(20)),
        )]),
        plan: None,
    });
    let mut low_wood = home.prices_milli.clone();
    low_wood[wood] = 1_000;
    low_wood[brush] = 10_000;
    let mut low_brush = low_wood.clone();
    low_brush[wood] = 10_000;
    low_brush[brush] = 1_000;
    let before = home.clone();
    let with_wood = cached_plan(&rules, &home, farm, &low_wood, "fixture").unwrap();
    let with_brush = cached_plan(&rules, &home, farm, &low_brush, "fixture").unwrap();
    let upkeep = cached_plan(&rules, &without_repair, farm, &low_wood, "fixture").unwrap();
    assert!(
        upkeep.wants[wood] > 0,
        "standing capacity makes upkeep demand"
    );
    assert!(
        with_wood.wants[wood] > upkeep.wants[wood],
        "repair adds demand"
    );
    assert_eq!(with_wood.wants[brush], 0);
    assert!(with_brush.wants[brush] > 0);
    assert_eq!(with_brush.wants[wood], 0);
    assert_eq!(
        home, before,
        "pricing both iterations does not spend the building or its stocks"
    );
    without_repair.buildings[farm].condition.repair_intent =
        home.buildings[farm].condition.repair_intent.clone();
    assert_eq!(without_repair, home);
}
