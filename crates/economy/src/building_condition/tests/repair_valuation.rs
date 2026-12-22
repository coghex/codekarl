//! Repair choices, prices, producer staffing, and standing capacity.

use super::*;

#[test]
fn ck499_producer_workday_price_weights_places_before_days() {
    use ck_sim::exact_ratio::ExactRatio as R;
    let price = producer_workday_price(&[(4, 3000), (1, 5000)], 30)
        .unwrap()
        .unwrap();
    assert_eq!(price, R::from_signed(340, 3));
    assert!(producer_workday_price(&[], 30).unwrap().is_none());
    assert!(producer_workday_price(&[(1, 3000)], 0).is_err());
}

#[test]
fn ck499_repair_selects_all_class_members_before_scaling() {
    use ck_sim::exact_ratio::ExactRatio as R;
    let q = |n: i64, d: i64| R::from_signed(i128::from(n), i128::from(d));
    for second_member in [true, false] {
        let mut rules = crate::fixtures::shipped();
        let mut place = crate::fixtures::place(&rules, 1);
        let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 5);
        crate::swap_tests::own(&mut place, farm, 0, 1);
        let structural_key = place.buildings[farm].form.key();
        *rules
            .building_costs
            .get_mut("farm")
            .unwrap()
            .get_mut(structural_key)
            .unwrap() = crate::BuildingCost {
            wood: 60,
            work_days: 460,
            ..crate::BuildingCost::default()
        };
        let brush = crate::fixtures::good(&rules, "brushwood");
        let wood = crate::fixtures::good(&rules, "hardwood");
        let stone = crate::fixtures::good(&rules, "stone");
        place.prices_milli[brush] = 1;
        place.prices_milli[wood] = 10;
        place.buildings[farm].stock[stone] = 1;
        place.buildings[farm]
            .recipe_state
            .pantry_milli
            .insert("brushwood".into(), 600);
        if second_member {
            place.buildings[farm]
                .recipe_state
                .pantry_milli
                .insert("hardwood".into(), 300);
        }
        place.buildings[farm].condition.value = 60_000;
        place.buildings[farm].condition.repair_intent = Some(RepairIntent {
            target: 120_000,
            remaining_materials: std::collections::BTreeMap::new(),
            plan: None,
        });
        let prices = place.prices_milli.clone();
        let zero = vec![0; rules.goods.len()];
        assert!(
            plan_repair_from_classes(
                &rules,
                &mut place,
                &crate::contracts::ContractBook::default(),
                farm,
                &prices,
                &zero,
                &zero,
            )
            .unwrap()
        );
        let plan = place.buildings[farm]
            .condition
            .repair_intent
            .as_ref()
            .unwrap()
            .plan
            .as_ref()
            .unwrap();
        let brush = u32::try_from(brush).unwrap();
        let wood = u32::try_from(wood).unwrap();
        assert_eq!(plan.needs[&brush].0, q(3, 5));
        if second_member {
            assert_eq!(plan.progress.0, q(1200, 1));
            assert_eq!(plan.needs[&wood].0, q(46, 1000));
        } else {
            assert_eq!(plan.progress.0, q(360_000, 323));
            assert!(!plan.needs.contains_key(&wood));
        }
    }
}

#[test]
fn ck499_standing_units_count_storage_levels_and_partial_production_capacity() {
    let rules = crate::fixtures::shipped();
    let mut place = crate::fixtures::place(&rules, 1);
    let store = crate::swap_tests::add_building(&rules, &mut place, "storehouse", 2);
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    place.buildings[farm].units = 1;
    let definition = |kind: &str| rules.buildings.iter().find(|item| item.id == kind).unwrap();
    assert_eq!(
        standing_units(definition("storehouse"), &place.buildings[store]).unwrap(),
        10
    );
    assert_eq!(
        standing_units(definition("farm"), &place.buildings[farm]).unwrap(),
        1
    );
}

#[test]
fn ck499_profitable_repair_intent_persists_until_target_or_abandonment() {
    use ck_sim::Canonical;
    use ck_sim::exact_ratio::ExactRatio as R;
    let rules = crate::fixtures::shipped();
    let mut place = crate::fixtures::place(&rules, 1);
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    let definition = rules
        .buildings
        .iter()
        .find(|item| item.id == "farm")
        .unwrap();
    let method = definition
        .methods
        .iter()
        .position(|item| item.id == "mixed_farming")
        .unwrap();
    place.buildings[farm].units = 5;
    place.buildings[farm].method_levels[method] = 1;
    crate::tests::sync_levels(&rules, &mut place.buildings[farm]);
    place.buildings[farm].condition.value = 30_000;
    place.buildings[farm]
        .wage_offers
        .insert("peasant_labour".into(), 1000);
    let prices = rules
        .goods
        .iter()
        .map(|good| good.base_price * 1000)
        .collect::<Vec<_>>();
    let date = ck_sim::Date {
        year: 768,
        month: 4,
        day: 1,
        hour: 12,
    };
    assert!(!refresh_repair_intent(&rules, &mut place.buildings[farm], &prices, date).unwrap());
    place.buildings[farm]
        .condition
        .production_value
        .months
        .push(1_000_000);
    assert!(refresh_repair_intent(&rules, &mut place.buildings[farm], &prices, date).unwrap());
    assert_eq!(
        place.buildings[farm]
            .condition
            .repair_intent
            .as_ref()
            .unwrap()
            .target,
        120_000
    );
    let intent = place.buildings[farm]
        .condition
        .repair_intent
        .as_ref()
        .unwrap();
    assert_eq!(intent.remaining_materials["straw"].0, R::from(213));
    let restored = RepairIntent::from_bytes(&intent.to_bytes().unwrap()).unwrap();
    assert_eq!(restored, *intent);
    let mut collapsed = place.buildings[farm].clone();
    collapsed.units = 1;
    collapsed.level_records.clear();
    collapsed.method_levels[method] = 0;
    assert!(refresh_repair_intent(&rules, &mut collapsed, &prices, date).unwrap());
    assert_eq!(
        collapsed
            .condition
            .repair_intent
            .as_ref()
            .unwrap()
            .remaining_materials["straw"]
            .0,
        R::from_signed(213, 5)
    );
    place.buildings[farm].condition.value = 110_000;
    assert!(refresh_repair_intent(&rules, &mut place.buildings[farm], &prices, date).unwrap());
    assert_eq!(
        place.buildings[farm]
            .condition
            .repair_intent
            .as_ref()
            .unwrap()
            .remaining_materials["straw"]
            .0,
        R::from_signed(71, 3)
    );
    place.buildings[farm].abandoned = true;
    assert!(!refresh_repair_intent(&rules, &mut place.buildings[farm], &prices, date).unwrap());
    assert!(place.buildings[farm].condition.repair_intent.is_none());
}

#[test]
fn ck499_repair_valuation_reads_raw_producer_offers_and_opening_prices() {
    let rules = crate::fixtures::shipped();
    let mut place = crate::fixtures::place(&rules, 1);
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 5);
    let definition = rules
        .buildings
        .iter()
        .find(|kind| kind.id == "farm")
        .unwrap();
    let method = definition
        .methods
        .iter()
        .position(|method| method.id == "mixed_farming")
        .unwrap();
    place.buildings[farm].method_levels[method] = 1;
    crate::tests::sync_levels(&rules, &mut place.buildings[farm]);
    let building = &mut place.buildings[farm];
    building.condition.value = 30_000;
    building.condition.production_value.months = vec![10_000; 12];
    building.wage_offers.insert("peasant_labour".into(), 3000);
    let prices = rules
        .goods
        .iter()
        .map(|good| good.base_price * 1000)
        .collect::<Vec<_>>();
    let date = ck_sim::Date {
        year: 768,
        month: 3,
        day: 1,
        hour: 12,
    };
    let first = repair_economics_for_building(&rules, building, &prices, date)
        .unwrap()
        .unwrap();
    building.wage_offers.insert("peasant_labour".into(), 6000);
    let second = repair_economics_for_building(&rules, building, &prices, date)
        .unwrap()
        .unwrap();
    assert_eq!(first.gain_milli, second.gain_milli);
    assert!(second.cost_milli > first.cost_milli);
}

#[test]
fn ck499_fully_paused_producers_have_no_new_repair_decision() {
    let rules = crate::fixtures::shipped();
    let mut place = crate::fixtures::place(&rules, 1);
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    let definition = rules
        .buildings
        .iter()
        .find(|item| item.id == "farm")
        .unwrap();
    let method = definition
        .methods
        .iter()
        .position(|item| item.id == "mixed_farming")
        .unwrap();
    let building = &mut place.buildings[farm];
    building.units = 5;
    building.method_levels[method] = 1;
    crate::tests::sync_levels(&rules, building);
    building.level_records[0].paused = true;
    building.condition.value = 30_000;
    building.condition.production_value.months.push(1_000_000);
    let prices = rules
        .goods
        .iter()
        .map(|good| good.base_price * 1000)
        .collect::<Vec<_>>();
    let date = ck_sim::Date {
        year: 768,
        month: 4,
        day: 1,
        hour: 12,
    };
    assert!(!refresh_repair_intent(&rules, building, &prices, date).unwrap());
    assert!(building.condition.repair_intent.is_none());
    building.employment[0]
        .jobs
        .insert("peasant_labour".into(), 1);
    assert!(!has_filled_producer(&rules, building).unwrap());
    building.level_records[0].paused = false;
    assert!(has_filled_producer(&rules, building).unwrap());
    building.employment[0].jobs.clear();
    assert!(!has_filled_producer(&rules, building).unwrap());
}

#[test]
fn ck499_repair_decision_values_full_condition_output_and_partial_units() {
    use ck_sim::exact_ratio::ExactRatio as R;
    let ring = ProductionValueRing {
        months: vec![10; 12],
        ..ProductionValueRing::default()
    };
    let cost = crate::BuildingCost {
        timber: 100,
        work_days: 10,
        ..crate::BuildingCost::default()
    };
    let prices = std::collections::BTreeMap::from([("timber".to_owned(), R::from(1000))]);
    let work = R::from(1000);
    let full = repair_economics(30_000, 5, &ring, &cost, &prices, &work)
        .unwrap()
        .unwrap();
    assert_eq!(full.gain_milli, R::from(60_000));
    assert_eq!(full.cost_milli, R::from(82_500));
    assert!(!full.worthwhile());
    let one = repair_economics(30_000, 1, &ring, &cost, &prices, &work)
        .unwrap()
        .unwrap();
    assert_eq!(one.cost_milli, R::from(16_500));
    assert!(one.worthwhile());
    assert!(
        repair_economics(108_000, 5, &ring, &cost, &prices, &work)
            .unwrap()
            .is_none()
    );
    assert!(
        repair_economics(
            30_000,
            5,
            &ProductionValueRing::default(),
            &cost,
            &prices,
            &work
        )
        .unwrap()
        .is_none()
    );
}
