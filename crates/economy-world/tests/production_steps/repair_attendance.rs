//! Work that repairs leave to a producer (CK-499).

use ck_economy::internal::production_tests::state_records::{
    RepairAmount, RepairIntent, RepairPlan,
};
use ck_economy::{level_job_pools, working_method_levels};
use ck_economy_herds_upkeep::internal::production_tests::building_condition::take_daily_repair_work;
use ck_economy_production::daily_production::remaining_raw_work_share;
use ck_economy_production::fixtures::{add_building, place, shipped, sync_levels};

#[test]
fn ck499_daily_repair_leaves_exact_work_in_real_producer_pool() {
    use ck_sim::exact_ratio::ExactRatio as R;
    let q = |n: i64, d: i64| RepairAmount(R::from_signed(i128::from(n), i128::from(d)));
    let rules = shipped();
    let mut place = place(&rules, 1);
    let farm = add_building(&rules, &mut place, "farm", 5);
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
    sync_levels(&rules, &mut place.buildings[farm]);
    let building = &mut place.buildings[farm];
    let active = working_method_levels(building).unwrap();
    let pools = level_job_pools(definition, &active).unwrap();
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
        remaining_raw_work_share(&definition.methods[method], "oats", &pools, &staffed, &left)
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
