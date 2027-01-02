//! Attendance through sickness and a reload.

use crate::daily_production::holds_debits_and_attendance::sample_attendance;
use crate::daily_production::raw_accrual_and_staffing::{
    effective_manager_factor, pooled_effective_days,
};
use crate::fixtures::expeditions::farm_workers;
use crate::fixtures::{herd_rules, place, sync_levels, world};
use ck_economy::away::AwayRow;
use ck_economy::herd_condition::Conditions;
use ck_economy::population::Sex;
use ck_economy::{
    EconomyState, Hands, Job, JobKind, PlaceTrade, level_job_pools, working_method_levels,
};
use ck_sim::{Canonical, Reader};
use std::collections::BTreeMap;

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "The same saved departure exercises work, sickness and manager pooling across reload."
)]
fn ck519_attendance_keeps_job_days_sickness_and_reload() {
    let rules = herd_rules();
    let mut place = place(&rules, 2);
    let building = farm_workers(&rules, &mut place, 0, 4);
    let definition = rules
        .buildings
        .iter()
        .find(|kind| kind.id == "farm")
        .unwrap();
    let method = definition
        .methods
        .iter()
        .position(|method| method.jobs.iter().any(|job| job.id == "peasant_labour"))
        .unwrap();
    place.buildings[building].levels = 1;
    place.buildings[building].method_levels[method] = 1;
    sync_levels(&rules, &mut place.buildings[building]);
    place.buildings[building].employment[1]
        .jobs
        .insert("manager".into(), 1);
    place.buildings[building].employment[1].workers = 1;
    place.pops[0].consumption.sick_share_millionths = 500_000;
    let id = u32::try_from(building).unwrap();
    place.trade.jobs.push(Job {
        number: 1,
        pop: 0,
        kind: JobKind::Build {
            vehicle: 0,
            trip: None,
            parts: Vec::new(),
        },
        made: 0,
        need_goods: vec![],
        need_animals: vec![],
        stock: vec![],
        animals: vec![],
        fleece: BTreeMap::new(),
        conditions: Conditions::default(),
        hands: Some(Hands {
            pop: 0,
            count: 1,
            by_building: vec![(id, 1)],
            rows: vec![AwayRow {
                building: Some(id),
                job: Some("peasant_labour".into()),
                sex: Sex::Man,
                count: 1,
                flagged: 0,
                disease: BTreeMap::new(),
                conditions: BTreeMap::new(),
                plague: [1, 0, 0, 0],
            }],
            started: 0,
            done: 1,
            paid: vec![],
        }),
        given_up: None,
    });
    let today = sample_attendance(&mut place, true).unwrap();
    let labour = (id, 0, "peasant_labour".to_owned());
    let manager = (id, 1, "manager".to_owned());
    assert_eq!(today[&labour], 1_500_000);
    assert_eq!(today[&manager], 1_000_000);
    let definition = rules
        .buildings
        .iter()
        .find(|kind| kind.id == "farm")
        .unwrap();
    let levels = working_method_levels(&place.buildings[building]).unwrap();
    let pools = level_job_pools(definition, &levels).unwrap();
    let staffed = pooled_effective_days(id, &pools, &today).unwrap();
    let labour_pool = pools
        .iter()
        .position(|pool| pool.job.id == "peasant_labour")
        .unwrap();
    assert_eq!(staffed[labour_pool], 1_500_000);
    let mut managed_definition = definition.clone();
    for method in &mut managed_definition.methods {
        for job in &mut method.jobs {
            job.manager = job.id == "peasant_labour";
        }
    }
    let managed_pools = level_job_pools(&managed_definition, &levels).unwrap();
    let mut half_sick = today.clone();
    half_sick.insert(labour.clone(), 500_000);
    let managed_days = pooled_effective_days(id, &managed_pools, &half_sick).unwrap();
    assert_eq!(
        effective_manager_factor(
            &managed_definition,
            &place.buildings[building],
            &managed_pools,
            &managed_days,
        ),
        Some(1000 - u64::from(managed_definition.penalty_pm) / 2)
    );
    assert_eq!(place.trade.worked_days_millionths[&labour], 1_500_000);
    assert_eq!(place.trade.worked_days_millionths[&manager], 1_000_000);
    // The sick share belongs to the pop, not the trade ledger: a full world
    // reload must retain the next day's effective attendance as well.
    let world = world(vec![place.clone()]);
    let mut restored = EconomyState::from_bytes(&world.to_bytes().unwrap()).unwrap();
    let mut without_reload = place.clone();
    let reloaded_days = sample_attendance(&mut restored.places[0], false).unwrap();
    let original_days = sample_attendance(&mut without_reload, false).unwrap();
    assert_eq!(reloaded_days, original_days);
    assert_eq!(reloaded_days[&labour], 1_500_000);
    let mut bytes = Vec::new();
    place.trade.encode(&mut bytes).unwrap();
    place.trade = PlaceTrade::decode(&mut Reader::new(&bytes)).unwrap();
    sample_attendance(&mut place, false).unwrap();
    assert_eq!(place.trade.worked_days_millionths[&labour], 3_000_000);
    assert_eq!(place.trade.worked_days_millionths[&manager], 2_000_000);
    sample_attendance(&mut place, true).unwrap();
    assert_eq!(place.trade.worked_days_millionths[&labour], 1_500_000);
    let before = place.trade.worked_days_millionths.clone();
    place.pops[0].consumption.sick_share_millionths = 1_000_001;
    assert!(sample_attendance(&mut place, true).is_err());
    assert_eq!(place.trade.worked_days_millionths, before);
}
