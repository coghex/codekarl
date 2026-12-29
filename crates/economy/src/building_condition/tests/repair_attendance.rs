//! Repair work, attendance, and exact progress against backing.

use super::*;

#[test]
fn ck499_daily_repair_leaves_exact_work_in_real_producer_pool() {
    use ck_sim::exact_ratio::ExactRatio as R;
    let q = |n: i64, d: i64| RepairAmount(R::from_signed(i128::from(n), i128::from(d)));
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
    let active = crate::working_method_levels(building).unwrap();
    let pools = crate::level_job_pools(definition, &active).unwrap();
    building.condition.repair_intent = Some(RepairIntent {
        target: 120_000,
        remaining_materials: std::collections::BTreeMap::new(),
        plan: Some(RepairPlan {
            progress: q(3600, 1),
            work_days: q(138, 10),
            attended: q(0, 1),
            needs: std::collections::BTreeMap::new(),
            source_order: vec![],
        }),
    });
    let staffed = vec![1_000_000; pools.len()];
    let left = take_daily_repair_work(definition, building, &pools, &staffed, 30).unwrap();
    assert_eq!(left, vec![R::from_signed(27, 50)]);
    assert_eq!(
        crate::daily_production::remaining_raw_work_share(
            &definition.methods[method],
            "oats",
            &pools,
            &staffed,
            &left
        )
        .unwrap(),
        R::from_signed(27, 50)
    );
    assert_eq!(
        building
            .condition
            .repair_intent
            .as_ref()
            .unwrap()
            .plan
            .as_ref()
            .unwrap()
            .attended
            .0,
        R::from_signed(23, 50)
    );
}

#[test]
fn ck499_repair_requirements_keep_material_work_and_tools_exact() {
    use ck_sim::exact_ratio::ExactRatio as R;
    let rules = crate::fixtures::shipped();
    let cost = rules
        .building_cost("farm", crate::BuildingForm::WattleClay)
        .unwrap();
    let requirements = repair_requirements(cost, 5, &R::from(6000)).unwrap();
    assert_eq!(requirements.materials["timber"], R::from_signed(17, 2));
    assert_eq!(requirements.materials["straw"], R::from_signed(71, 5));
    assert_eq!(requirements.work_days, R::from(23));
    assert_eq!(requirements.tools, R::from_signed(23, 100));
    let partial = repair_requirements(cost, 1, &R::from(6000)).unwrap();
    assert_eq!(partial.work_days, R::from_signed(23, 5));
    assert!(repair_requirements(cost, 5, &R::from(-1)).is_err());
}

#[test]
fn ck499_mixed_repair_progress_and_debits_match_exact_attendance() {
    use ck_sim::exact_ratio::ExactRatio as R;
    use ck_sim::{Canonical, Reader};
    let q = |n: i64, d: i64| R::from_signed(i128::from(n), i128::from(d));
    let progress =
        repair_progress(&q(460, 120_000), &q(115, 1000), &q(23, 1000), &q(90_000, 1)).unwrap();
    assert_eq!(
        (progress.iron, progress.pairs, progress.work_days.clone()),
        (q(3000, 1), q(600, 1), q(69, 5))
    );
    let condition = StructuralCondition {
        repair_intent: Some(RepairIntent {
            target: 120_000,
            remaining_materials: std::collections::BTreeMap::new(),
            plan: Some(RepairPlan {
                progress: RepairAmount(q(3600, 1)),
                work_days: RepairAmount(progress.work_days),
                attended: RepairAmount(q(207, 20)),
                needs: std::collections::BTreeMap::from([
                    (0, RepairAmount(q(115, 1000))),
                    (1, RepairAmount(q(23, 1000))),
                    (2, RepairAmount(q(23, 1000))),
                ]),
                source_order: vec![RepairSource::Building],
            }),
        }),
        ..StructuralCondition::default()
    };
    let mut bytes = Vec::new();
    condition.encode(&mut bytes).unwrap();
    let loaded = StructuralCondition::decode(&mut Reader::new(&bytes)).unwrap();
    let held = std::collections::BTreeMap::from([(0, 115), (1, 23), (2, 23)]);
    let result = loaded
        .repair_intent
        .unwrap()
        .plan
        .unwrap()
        .commitment(&held)
        .unwrap();
    assert_eq!(result.progress, q(2700, 1));
    assert_eq!(
        result.debit_milli,
        std::collections::BTreeMap::from([(0, 87), (1, 18), (2, 18)])
    );
}

#[test]
fn ck499_one_day_repair_keeps_fraction_and_rounds_real_debits_up() {
    use ck_sim::Canonical;
    use ck_sim::exact_ratio::ExactRatio as R;
    let q = |n: i64, d: i64| R::from_signed(i128::from(n), i128::from(d));
    let rules = crate::fixtures::rules();
    let iron = crate::fixtures::good(&rules, "iron_tools");
    let straw = crate::fixtures::good(&rules, "straw");
    let iron_key = u32::try_from(iron).unwrap();
    let straw_key = u32::try_from(straw).unwrap();
    let mut place = crate::fixtures::place(&rules, 1);
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    let building = &mut place.buildings[farm];
    building.stock[iron] = 1;
    building.stock[straw] = 15;
    building.condition.value = 60_000;
    building.condition.repair_reserve.insert(
        RepairSource::Building,
        std::collections::BTreeMap::from([
            (iron_key, RepairReserveLot::new(230, 0, 1).unwrap()),
            (straw_key, RepairReserveLot::new(14_200, 0, 15).unwrap()),
        ]),
    );
    building.condition.repair_intent = Some(RepairIntent {
        target: 120_000,
        remaining_materials: std::collections::BTreeMap::new(),
        plan: Some(RepairPlan {
            progress: RepairAmount(q(6000, 1)),
            work_days: RepairAmount(q(23, 1)),
            attended: RepairAmount(q(1, 1)),
            needs: std::collections::BTreeMap::from([
                (iron_key, RepairAmount(q(23, 100))),
                (straw_key, RepairAmount(q(71, 5))),
            ]),
            source_order: vec![RepairSource::Building],
        }),
    });
    let saved = crate::fixtures::world(vec![place]);
    let mut loaded = crate::EconomyState::from_bytes(&saved.to_bytes().unwrap()).unwrap();
    let opened =
        commit_repair_building(&rules, &mut loaded.places[0], &loaded.contracts, farm).unwrap();
    assert_eq!((opened[iron], opened[straw]), (1, 1));
    let building = &loaded.places[0].buildings[farm];
    assert_eq!(building.condition.value, 60_260);
    assert_eq!(building.condition.recovery_carry, q(20, 23));
    assert_eq!(building.recipe_state.pantry_milli["iron_tools"], 990);
    assert_eq!(building.recipe_state.pantry_milli["straw"], 382);
    assert_eq!(building.stock[straw], 14);
}

#[test]
fn ck499_last_fraction_opens_one_milli_per_good_and_reaches_target() {
    use ck_sim::Canonical;
    use ck_sim::exact_ratio::ExactRatio as R;
    let q = |n: i64, d: i64| R::from_signed(i128::from(n), i128::from(d));
    let rules = crate::fixtures::rules();
    let iron = crate::fixtures::good(&rules, "iron_tools");
    let straw = crate::fixtures::good(&rules, "straw");
    let mut place = crate::fixtures::place(&rules, 1);
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    let building = &mut place.buildings[farm];
    building.stock[iron] = 1;
    building.stock[straw] = 1;
    building.condition.value = 119_999;
    building.condition.recovery_carry = q(20, 23);
    let iron_key = u32::try_from(iron).unwrap();
    let straw_key = u32::try_from(straw).unwrap();
    building.condition.repair_reserve.insert(
        RepairSource::Building,
        std::collections::BTreeMap::from([
            (iron_key, RepairReserveLot::new(1, 0, 1).unwrap()),
            (straw_key, RepairReserveLot::new(1, 0, 1).unwrap()),
        ]),
    );
    building.condition.repair_intent = Some(RepairIntent {
        target: 120_000,
        remaining_materials: std::collections::BTreeMap::new(),
        plan: Some(RepairPlan {
            progress: RepairAmount(q(3, 23)),
            work_days: RepairAmount(q(1, 2000)),
            attended: RepairAmount(q(1, 2000)),
            needs: std::collections::BTreeMap::from([
                (iron_key, RepairAmount(q(1, 200_000))),
                (straw_key, RepairAmount(q(71, 230_000))),
            ]),
            source_order: vec![RepairSource::Building],
        }),
    });
    let saved = crate::fixtures::world(vec![place]);
    let mut loaded = crate::EconomyState::from_bytes(&saved.to_bytes().unwrap()).unwrap();
    let opened =
        commit_repair_building(&rules, &mut loaded.places[0], &loaded.contracts, farm).unwrap();
    assert_eq!((opened[iron], opened[straw]), (1, 1));
    let building = &loaded.places[0].buildings[farm];
    assert_eq!(building.condition.value, 120_000);
    assert_eq!(building.condition.recovery_carry, q(0, 1));
    assert_eq!(building.recipe_state.pantry_milli["iron_tools"], 999);
    assert_eq!(building.recipe_state.pantry_milli["straw"], 999);
}

/// Three hundred thousandths of a load are one faggot's worth of wood, rounded up once (CK-825).
#[test]
fn ck825_three_tenths_of_a_load_cover_one_unit_of_wood_once() {
    use ck_sim::exact_ratio::ExactRatio as R;
    let q = |n: i64, d: i64| R::from_signed(i128::from(n), i128::from(d));
    let rules = crate::fixtures::shipped();
    let wood = crate::fixtures::good(&rules, "hardwood");
    let mut place = crate::fixtures::place(&rules, 1);
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    let supply = building_class_supply(&rules, &rules.goods[wood], "wood");
    let need = q(1000, i64::try_from(supply).unwrap());
    let key = u32::try_from(wood).unwrap();
    let building = &mut place.buildings[farm];
    building.stock[wood] = 2;
    building.condition.value = 119_999;
    building.condition.repair_reserve.insert(
        RepairSource::Building,
        std::collections::BTreeMap::from([(key, RepairReserveLot::new(300, 0, 1).unwrap())]),
    );
    building.condition.repair_intent = Some(RepairIntent {
        target: 120_000,
        remaining_materials: std::collections::BTreeMap::new(),
        plan: Some(RepairPlan {
            progress: RepairAmount(q(1, 1)),
            work_days: RepairAmount(q(1, 2000)),
            attended: RepairAmount(q(1, 2000)),
            needs: std::collections::BTreeMap::from([(key, RepairAmount(need))]),
            source_order: vec![RepairSource::Building],
        }),
    });
    let world = crate::fixtures::world(vec![place]);
    let mut place = world.places[0].clone();
    let opened = commit_repair_building(&rules, &mut place, &world.contracts, farm).unwrap();
    let building = &place.buildings[farm];
    assert_eq!((opened[wood], building.stock[wood]), (1, 1));
    assert_eq!(building.recipe_state.pantry_milli["hardwood"], 700);
    assert_eq!(building.condition.value, 120_000);
    assert!(building.condition.repair_reserve.is_empty());
}

#[test]
fn ck499_repair_takes_the_same_exact_share_from_each_pool() {
    use ck_sim::exact_ratio::ExactRatio as R;
    let q = |n: i64, d: i64| R::from_signed(i128::from(n), i128::from(d));
    let mut plan = RepairPlan {
        progress: RepairAmount(q(3600, 1)),
        work_days: RepairAmount(q(138, 10)),
        attended: RepairAmount(q(0, 1)),
        needs: std::collections::BTreeMap::new(),
        source_order: vec![],
    };
    let pools = [q(2, 5), q(3, 5)];
    assert_eq!(
        plan.take_day(30, &pools).unwrap(),
        vec![q(23, 125), q(69, 250)]
    );
    assert_eq!(plan.attended.0, q(23, 50));
    assert_eq!(
        plan.take_day(30, &[q(0, 1), q(1, 10)]).unwrap(),
        vec![q(0, 1), q(1, 10)]
    );
    assert_eq!(plan.attended.0, q(14, 25));
    assert_eq!(
        plan.take_day(30, &pools).unwrap(),
        vec![q(23, 125), q(69, 250)]
    );
}

#[test]
fn ck499_repair_commitment_caps_attended_work_by_remaining_backing() {
    use ck_sim::exact_ratio::ExactRatio as R;
    let q = |n: i64, d: i64| RepairAmount(R::from_signed(i128::from(n), i128::from(d)));
    let plan = RepairPlan {
        progress: q(3600, 1),
        work_days: q(12, 1),
        attended: q(4, 1),
        needs: std::collections::BTreeMap::from([(3, q(3, 2)), (7, q(1, 7))]),
        source_order: vec![],
    };
    let held = std::collections::BTreeMap::from([(3, 400), (7, 50)]);
    let committed = plan.commitment(&held).unwrap();
    assert_eq!(committed.progress, R::from(960));
    assert_eq!(
        committed.debit_milli,
        std::collections::BTreeMap::from([(3, 400), (7, 39)])
    );
    assert!(
        plan.commitment(&std::collections::BTreeMap::new())
            .unwrap()
            .debit_milli
            .is_empty()
    );
}

#[test]
fn ck499_repair_books_fraction_until_target_without_overspending() {
    use ck_sim::exact_ratio::ExactRatio as R;
    let mut condition = StructuralCondition {
        value: 119_999,
        ..StructuralCondition::default()
    };
    condition
        .book_repair(120_000, &R::from_signed(1, 3))
        .unwrap();
    assert_eq!(condition.value, 119_999);
    assert_eq!(condition.recovery_carry, R::from_signed(1, 3));
    let before = condition.clone();
    assert!(condition.book_repair(120_000, &R::ONE).is_err());
    assert_eq!(condition, before);
    condition
        .book_repair(120_000, &R::from_signed(2, 3))
        .unwrap();
    assert_eq!(condition.value, 120_000);
    assert_eq!(condition.recovery_carry, R::ZERO);
}

#[test]
fn ck499_daily_repair_work_splits_exactly_and_never_overdraws() {
    use ck_sim::exact_ratio::ExactRatio as R;
    let q = |n: i64, d: i64| R::from_signed(i128::from(n), i128::from(d));
    assert_eq!(
        repair_work_take(&q(46, 100), &[q(3, 5), q(2, 5)]).unwrap(),
        vec![q(276, 1000), q(184, 1000)]
    );
    assert_eq!(
        repair_work_take(&q(46, 100), &[q(1, 10)]).unwrap(),
        vec![q(1, 10)]
    );
    assert_eq!(
        repair_work_take(&q(46, 100), &[q(0, 1)]).unwrap(),
        vec![q(0, 1)]
    );
    assert!(repair_work_take(&q(-1, 1), &[q(1, 1)]).is_err());
}

#[test]
fn ck499_away_day_loses_one_thirtieth_of_repair_attendance() {
    use ck_sim::exact_ratio::ExactRatio as R;
    let mut plan = RepairPlan {
        progress: RepairAmount(R::from(3600)),
        work_days: RepairAmount(R::from_signed(69, 5)),
        attended: RepairAmount(R::ZERO),
        needs: std::collections::BTreeMap::new(),
        source_order: vec![],
    };
    for day in 1..=30 {
        let work = R::from_integer(i64::from(day != 11).into());
        let taken = plan.take_day(30, &[work]).unwrap();
        assert_eq!(
            taken[0],
            if day == 11 {
                R::ZERO
            } else {
                R::from_signed(23, 50)
            }
        );
    }
    assert_eq!(
        plan.commitment(&std::collections::BTreeMap::new())
            .unwrap()
            .progress,
        R::from(3480)
    );
}
