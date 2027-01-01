//! Structural transitions, repair work, and reconciliation at payday.

use super::*;

#[test]
fn ck499_live_daily_repair_takes_work_before_raw_and_processing() {
    use crate::building_condition::{RepairAmount, RepairIntent, RepairPlan};
    use ck_sim::exact_ratio::ExactRatio as R;
    let (rules, mut repaired) = live_day_fixture();
    let mut baseline = repaired.clone();
    let mut snapshot = repaired.places[0].clone();
    let today = sample_attendance(&mut snapshot, false).unwrap();
    let definition = rules
        .buildings
        .iter()
        .find(|kind| kind.id == "farm")
        .unwrap();
    let pools = crate::level_job_pools(
        definition,
        &crate::working_method_levels(&snapshot.buildings[0]).unwrap(),
    )
    .unwrap();
    let staffed = daily_production::pooled_effective_days(0, &pools, &today).unwrap();
    let work = R::new(staffed.iter().sum::<u64>().into(), 1_000_000.into());
    assert!(work > R::ZERO);
    let taken = &work * R::from_signed(23, 50);
    repaired.places[0].buildings[0].condition.value = 100_000;
    repaired.places[0].buildings[0].condition.repair_intent = Some(RepairIntent {
        target: 120_000,
        remaining_materials: BTreeMap::new(),
        plan: Some(RepairPlan {
            progress: RepairAmount(R::from(3600)),
            work_days: RepairAmount(&taken * R::from(31)),
            attended: RepairAmount(R::ZERO),
            needs: BTreeMap::new(),
            source_order: vec![],
        }),
    });
    let date = ck_sim::Date {
        year: 768,
        month: 3,
        day: 2,
        hour: 12,
    };
    let normal = crate::run_daily_economy(&rules, &mut baseline, date).unwrap();
    let ledger = crate::run_daily_economy(&rules, &mut repaired, date).unwrap();
    let plan = repaired.places[0].buildings[0]
        .condition
        .repair_intent
        .as_ref()
        .unwrap()
        .plan
        .as_ref()
        .unwrap();
    assert_eq!(plan.attended.0, taken);
    let oats = crate::fixtures::good(&rules, "oats");
    assert!(ledger.produced[oats] < normal.produced[oats]);
    assert!(ledger.places[0].daily.as_ref().unwrap().reconciles(false));
}

#[test]
fn ck519_live_first_day_closes_payday_before_raw() {
    let (rules, mut state) = live_day_fixture();
    let ledger = crate::run_daily_economy(
        &rules,
        &mut state,
        ck_sim::Date {
            year: 768,
            month: 3,
            day: 1,
            hour: 12,
        },
    )
    .unwrap();
    let oats = crate::fixtures::good(&rules, "oats");
    assert!(ledger.produced[oats] > 0);
    assert_eq!(
        ledger.supper_consumption.as_ref().unwrap().stock_after,
        crate::total_state_stored_goods(&rules, &state).unwrap()
    );
    assert!(
        ledger.places[0]
            .daily
            .as_ref()
            .expect("daily ledger is recorded")
            .reconciles(true)
    );
}

#[test]
fn ck499_live_payday_commits_repair_before_the_morning() {
    use crate::building_condition::{
        RepairAmount, RepairIntent, RepairPlan, RepairReserveLot, RepairSource,
    };
    use ck_sim::exact_ratio::ExactRatio as R;
    let q = |n: i64, d: i64| RepairAmount(R::from_signed(i128::from(n), i128::from(d)));
    let (rules, mut state) = live_day_fixture();
    let good = crate::fixtures::good(&rules, "hardwood");
    let building = &mut state.places[0].buildings[0];
    building.stock[good] = 3;
    building
        .recipe_state
        .pantry_milli
        .insert("hardwood".into(), 250);
    building.condition.value = 60_000;
    let key = u32::try_from(good).unwrap();
    building
        .condition
        .repair_reserve
        .entry(RepairSource::Building)
        .or_default()
        .insert(key, RepairReserveLot::new(1500, 250, 3).unwrap());
    building.condition.repair_intent = Some(RepairIntent {
        target: 120_000,
        remaining_materials: BTreeMap::new(),
        plan: Some(RepairPlan {
            progress: q(3600, 1),
            work_days: q(12, 1),
            attended: q(4, 1),
            needs: BTreeMap::from([(key, q(3, 2))]),
            source_order: vec![RepairSource::Building],
        }),
    });
    let ledger = crate::run_daily_economy(
        &rules,
        &mut state,
        ck_sim::Date {
            year: 768,
            month: 3,
            day: 1,
            hour: 12,
        },
    )
    .unwrap();
    let daily = ledger.places[0].daily.as_ref().unwrap();
    let payday = daily
        .segments
        .iter()
        .find(|segment| segment.phase == crate::daily_ledger::Phase::Payday)
        .unwrap();
    assert_eq!(payday.left["repair materials and tools"][good], 1);
    // The 1,200 repair is followed by this fixture's partially unmet
    // structural upkeep (r27 §§3.7 and 4.2), which removes 2,366 units.
    assert_eq!(state.places[0].buildings[0].condition.value, 58_834);
    assert!(daily.reconciles(true));
}

#[test]
fn ck499_live_month_collapses_one_level_and_keeps_the_day_ledger_balanced() {
    let (rules, mut state) = live_day_fixture();
    state.places[0].buildings[0].units = 10;
    state.places[0].buildings[0].condition.value = 0;
    let ledger = crate::run_daily_economy(
        &rules,
        &mut state,
        ck_sim::Date {
            year: 768,
            month: 3,
            day: 1,
            hour: 12,
        },
    )
    .unwrap();
    let building = &state.places[0].buildings[0];
    assert_eq!(building.units, 5);
    assert_eq!(building.level_records.len(), 1);
    assert_eq!(building.condition.ruins.len(), 1);
    assert!(ledger.places[0].daily.as_ref().unwrap().reconciles(true));
}

/// CK-459 review 6: the raw reader of a heavy job pool on a repair day accrues on the strength-scaled, floored pool times the
/// exact repair remainder. Through the live daily driver, with a raw crop level and a processing level sharing one
/// `peasant_labour` pool, the day's raw output and fractional carry are proportional to the scaled pool: 11/10 for a strength
/// of 12 on a baseline of 10, on a repair day (a regression to nominal attendance would lose the strength effect) and on a day
/// without repair, and the repair lowers them.
#[test]
fn ck459_a_strong_crew_on_a_repair_day_accrues_raw_output_on_the_same_post_repair_pool() {
    use crate::building_condition::{RepairAmount, RepairIntent, RepairPlan};
    use ck_sim::exact_ratio::ExactRatio as R;
    let run = |points: i64, repair: bool| -> u128 {
        let (mut rules, mut state) = live_day_fixture();
        let kind = rules
            .buildings
            .iter()
            .position(|item| item.id == "farm")
            .unwrap();
        let method = rules.buildings[kind]
            .methods
            .iter()
            .position(|item| item.id == "mixed_farming")
            .unwrap();
        // One heavy pool for the raw crop level and the processing level.
        for data in &mut rules.buildings[kind].methods {
            for job in &mut data.jobs {
                if job.id == "peasant_labour" {
                    job.activity = 4;
                }
            }
        }
        let place = &mut state.places[0];
        place.pops[0].genetics.mean[0] = 170_000;
        place.pops[0].genetics.mean[1] = 68_000;
        place.pops[0].genetics.mean[2] = 10_000;
        place.pops[0].cell_weights =
            crate::weight::CellWeights::at_genetics(&rules, &place.pops[0].genetics).unwrap();
        place.pops[0].cell_weights.strength_units = points * 1000 * crate::weight::STRENGTH_UNITS;
        let workers = place.buildings[0].employment[0].workers;
        let held = crate::SexCounts {
            men: workers,
            women: 0,
        };
        place.buildings[0].employment[0]
            .sex_jobs
            .insert("peasant_labour".into(), held.clone());
        place.pops[0].employment[0]
            .sex_jobs
            .insert("peasant_labour".into(), held);
        place.buildings[0].condition.value = 100_000;
        if repair {
            let mut snapshot = place.clone();
            let today = sample_attendance(&mut snapshot, false).unwrap();
            let definition = &rules.buildings[kind];
            let pools = crate::level_job_pools(
                definition,
                &crate::working_method_levels(&snapshot.buildings[0]).unwrap(),
            )
            .unwrap();
            let staffed = daily_production::pooled_effective_days(0, &pools, &today).unwrap();
            let work = R::new(staffed.iter().sum::<u64>().into(), 1_000_000.into());
            // One day's repair takes a twentieth of the pool.
            let taken = &work / R::from(20);
            place.buildings[0].condition.repair_intent = Some(RepairIntent {
                target: 120_000,
                remaining_materials: BTreeMap::new(),
                plan: Some(RepairPlan {
                    progress: RepairAmount(R::from(3600)),
                    work_days: RepairAmount(&taken * R::from(31)),
                    attended: RepairAmount(R::ZERO),
                    needs: BTreeMap::new(),
                    source_order: vec![],
                }),
            });
        }
        let date = ck_sim::Date {
            year: 768,
            month: 3,
            day: 2,
            hour: 12,
        };
        let ledger = crate::run_daily_economy(&rules, &mut state, date).unwrap();
        let oats = crate::fixtures::good(&rules, "oats");
        let carry = state.places[0].buildings[0].production_carries[method][oats];
        u128::from(ledger.produced[oats]) * daily_production::TICKS_PER_UNIT + carry
    };
    let (strong_repair, neutral_repair) = (run(12, true), run(10, true));
    let (strong_plain, neutral_plain) = (run(12, false), run(10, false));
    assert!(
        neutral_repair > 0 && neutral_plain > 0,
        "the raw level makes output"
    );
    // The raw accrual reads the scaled pool: eleven tenths of the neutral crew's, to a tick or two of flooring.
    let near = |left: u128, right: u128| left.abs_diff(right) <= 64;
    assert!(
        near(10 * strong_repair, 11 * neutral_repair),
        "on a repair day the raw output follows the strength-scaled pool"
    );
    assert!(
        near(10 * strong_plain, 11 * neutral_plain),
        "without repair the raw output follows the strength-scaled pool"
    );
    // The repair takes its share of the same pool.
    assert!(strong_repair < strong_plain && neutral_repair < neutral_plain);
}
