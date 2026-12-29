//! Noon plans, signed credits, save round-trips and monthly counters.

use super::*;

#[test]
fn noon_to_noon_plan_saves_lazy_credits_and_lands_in_the_correct_hour() {
    assert_eq!(
        DeathPlans::index(
            crate::population::Sex::Man,
            crate::population::Stage::Infant
        ),
        0
    );
    assert_eq!(
        DeathPlans::index(
            crate::population::Sex::Woman,
            crate::population::Stage::Elder
        ),
        9
    );
    let table = Causes {
        work_risk: vec![],
        cause: vec![
            Cause {
                id: "age".into(),
                category: "age".into(),
                hours: vec![1; 24],
            },
            Cause {
                id: "cold".into(),
                category: "cold".into(),
                hours: vec![1; 24],
            },
        ],
    };
    let mut plan = DayPlan::new(
        Ledger::new(2),
        vec![ExactRatio::from(1_200_000), ExactRatio::ZERO],
        &table,
    )
    .unwrap();
    let zero = ExactRatio::ZERO;
    for _ in 0..12 {
        assert!(plan.hour(&table, 1, &zero));
        assert_eq!(plan.take(&table, &[true, true]), None);
    }
    let mut bytes = Vec::new();
    let mut plans = DeathPlans::default();
    plans.cells[3] = Some(plan);
    plans.encode(&mut bytes).unwrap();
    let mut restored = DeathPlans::decode(&mut Reader::new(&bytes)).unwrap();
    let mut plan = restored.cells[3].take().unwrap();
    assert!(plan.valid_for(&table));
    let mut changed_table = table.clone();
    changed_table.cause[0].hours[0] = 2;
    assert!(!plan.valid_for(&changed_table));
    for _ in 12..19 {
        assert!(plan.hour(&table, 1, &zero));
        assert_eq!(plan.take(&table, &[true, true]), None);
    }
    assert!(plan.hour(&table, 1, &zero));
    assert_eq!(plan.take(&table, &[true, true]), Some(0));
    for _ in 20..24 {
        assert!(plan.hour(&table, 1, &zero));
    }
    let ledger = plan.finish(&table, &[10, 10]).unwrap();
    assert_eq!(ledger.carry, ExactRatio::from(200_000));
    assert_eq!(ledger.credits[0], ledger.carry);
}

#[test]
fn lazy_full_day_credits_match_each_hour_and_reject_invalid_zero_profiles() {
    let table = Causes::parse(include_str!("../../../../../assets/game/causes.toml")).unwrap();
    let mut expected = vec![ExactRatio::ZERO; table.cause.len()];
    let age = table.cause.iter().position(|c| c.id == "age").unwrap();
    let cold = table.cause.iter().position(|c| c.id == "cold").unwrap();
    expected[age] = ExactRatio::from_signed(2_500_001, 3);
    let mut lazy = DayPlan::new(Ledger::new(expected.len()), expected.clone(), &table).unwrap();
    let mut eager = lazy.clone();
    let pressure = ExactRatio::from_signed(3, 7);
    for _ in 0..24 {
        assert!(lazy.hour(&table, cold, &pressure));
        assert!(eager.hour(&table, cold, &pressure));
        assert!(eager.bring_credits_current(&table));
    }
    let counts = vec![10; expected.len()];
    assert_eq!(lazy.finish(&table, &counts), eager.finish(&table, &counts));
    let mut invalid = table;
    invalid.cause[cold].hours.fill(0);
    assert!(DayPlan::new(Ledger::new(expected.len()), expected, &invalid).is_none());
}

#[test]
fn day_plan_clone_shares_backing_and_clones_on_write() {
    let table = Causes {
        work_risk: vec![],
        cause: vec![Cause {
            id: "cold".into(),
            category: "cold".into(),
            hours: vec![1; 24],
        }],
    };
    let mut plan = DayPlan::new(Ledger::new(1), vec![ExactRatio::ZERO], &table).unwrap();
    let snapshot = plan.clone();
    assert!(std::sync::Arc::ptr_eq(&plan.0, &snapshot.0));
    // Rejected hour call must leave shared backing untouched.
    assert!(!plan.hour(&table, 1, &ExactRatio::ZERO));
    assert!(std::sync::Arc::ptr_eq(&plan.0, &snapshot.0));
    // Valid mutation forks on write and leaves snapshot unchanged.
    assert!(plan.hour(&table, 0, &ExactRatio::from(5_u64)));
    assert!(!std::sync::Arc::ptr_eq(&plan.0, &snapshot.0));
    assert_ne!(plan, snapshot);

    // DayPlan::take rejecting a mismatched or invalid-profile cause table must not detach shared Arc.
    assert!(plan.hour(&table, 0, &ExactRatio::from(1_000_000_u64)));
    let due_snap = plan.clone();
    let bad_len = Causes {
        work_risk: vec![],
        cause: vec![],
    };
    assert!(plan.take(&bad_len, &[true]).is_none());
    assert!(std::sync::Arc::ptr_eq(&plan.0, &due_snap.0));
    let bad_hours = Causes {
        work_risk: vec![],
        cause: vec![Cause {
            id: "cold".into(),
            category: "cold".into(),
            hours: vec![0; 24],
        }],
    };
    assert!(plan.take(&bad_hours, &[true]).is_none());
    assert!(std::sync::Arc::ptr_eq(&plan.0, &due_snap.0));

    // Repeated ineligible take when credits are already current must not detach shared Arc.
    assert!(plan.take(&table, &[false]).is_none());
    let current_snap = plan.clone();
    assert!(plan.take(&table, &[false]).is_none());
    assert!(std::sync::Arc::ptr_eq(&plan.0, &current_snap.0));

    // Completed shared plan with mismatched eligible_counts length rejects without mutating/panicking.
    for _ in 2..24 {
        assert!(plan.hour(&table, 0, &ExactRatio::ZERO));
    }
    let finished_snap = plan.clone();
    assert!(plan.finish(&table, &[1, 1]).is_none());
    assert!(finished_snap.finish(&table, &[1]).is_some());
}

#[test]
fn hourly_cold_accrues_immediately_and_ineligible_cause_keeps_a_due_death() {
    let table = Causes {
        work_risk: vec![],
        cause: vec![Cause {
            id: "cold".into(),
            category: "cold".into(),
            hours: vec![1; 24],
        }],
    };
    let mut plan = DayPlan::new(Ledger::new(1), vec![ExactRatio::ZERO], &table).unwrap();
    let before = plan.clone();
    assert!(!plan.hour(&table, 1, &ExactRatio::ZERO));
    assert_eq!(plan, before);
    assert!(plan.hour(&table, 0, &ExactRatio::from(1_000_000)));
    assert_eq!(plan.take(&table, &[false]), None);
    assert_eq!(plan.take(&table, &[true]), Some(0));
}

#[test]
fn combined_credit_causes_a_death_to_the_largest_eligible_cause() {
    let mut ledger = Ledger::new(2);
    ledger.accrue(&[600_000, 600_000].map(ExactRatio::from));
    assert_eq!(ledger.take(&[true, true]), Some(0));
    assert_eq!(ledger.take(&[true, true]), None);
}

#[test]
fn no_eligible_positive_credit_keeps_the_death_due() {
    let mut ledger = Ledger::new(2);
    ledger.accrue(&[1_000_000, 0].map(ExactRatio::from));
    assert_eq!(ledger.take(&[false, true]), None);
    assert_eq!(ledger.take(&[true, true]), Some(0));
}

#[test]
fn noon_caps_positive_credit_to_the_live_pool() {
    let mut ledger = Ledger::new(1);
    ledger.accrue(&[ExactRatio::from(1_000_000)]);
    assert!(ledger.cap_at_noon(&[0]));
    assert_eq!(ledger.take(&[true]), None);
}

#[test]
fn ck457_signed_rollover_selects_the_other_cause_across_noon_and_reload() {
    let table = Causes {
        work_risk: vec![],
        cause: ["a", "b", "cold"]
            .into_iter()
            .map(|id| Cause {
                id: id.into(),
                category: id.into(),
                hours: vec![1; 24],
            })
            .collect(),
    };
    let amounts = [700_000, 300_000, 0].map(ExactRatio::from);
    let zero = ExactRatio::ZERO;
    let mut ledger = Ledger::new(3);
    for day in 0..2 {
        let mut plan = DayPlan::new(ledger, amounts.to_vec(), &table).unwrap();
        let mut selected = Vec::new();
        for _ in 0..24 {
            assert!(plan.hour(&table, 2, &zero));
            if let Some(cause) = plan.take(&table, &[true, true, true]) {
                selected.push(cause);
            }
        }
        assert_eq!(selected, vec![day]);
        ledger = plan.finish(&table, &[10, 10, 10]).unwrap();
        ledger = Ledger::decode(&mut Reader::new(&ledger.to_bytes().unwrap())).unwrap();
    }
}

#[test]
fn ck457_noon_profiles_use_clock_hours_across_midnight_and_reload() {
    let mut a = vec![0; 24];
    a[13] = 1;
    let mut b = vec![0; 24];
    b[18] = 1;
    let mut noon = vec![0; 24];
    noon[12] = 1;
    let mut after_midnight = vec![0; 24];
    after_midnight[1] = 1;
    let table = Causes {
        work_risk: vec![],
        cause: vec![
            Cause {
                id: "a".into(),
                category: "age".into(),
                hours: a,
            },
            Cause {
                id: "b".into(),
                category: "age".into(),
                hours: b,
            },
            Cause {
                id: "cold".into(),
                category: "cold".into(),
                hours: vec![1; 24],
            },
            Cause {
                id: "noon".into(),
                category: "age".into(),
                hours: noon,
            },
            Cause {
                id: "night".into(),
                category: "age".into(),
                hours: after_midnight,
            },
        ],
    };
    let zero = ExactRatio::ZERO;
    let mut plan = DayPlan::new(
        Ledger::new(5),
        [1_000_000, 2_000_000, 0, 1_000_000, 1_000_000]
            .map(ExactRatio::from)
            .to_vec(),
        &table,
    )
    .unwrap();
    for k in 0..24 {
        if k == 0 || k == 12 {
            plan = DayPlan::decode(&mut Reader::new(&plan.to_bytes().unwrap())).unwrap();
        }
        assert!(plan.hour(&table, 2, &zero));
        let mut selected = Vec::new();
        while let Some(cause) = plan.take(&table, &[true; 5]) {
            selected.push(cause);
        }
        assert_eq!(
            selected,
            match k {
                0 => vec![3],
                1 => vec![0],
                6 => vec![1, 1],
                13 => vec![4],
                _ => vec![],
            },
            "plan hour {k}"
        );
    }
    assert!(plan.finish(&table, &[10; 5]).is_some());
}

#[test]
fn ck457_noon_discards_carry_for_an_emptied_cold_pool() {
    let mut ledger = Ledger::new(2);
    assert!(ledger.accrue(&[ExactRatio::ZERO, ExactRatio::from(1_000_000)]));
    assert!(ledger.cap_at_noon(&[10, 0]));
    assert!(ledger.accrue(&[ExactRatio::from(500_000), ExactRatio::ZERO]));
    assert_eq!(ledger.take(&[true, true]), None);
}

#[test]
fn signed_credit_survives_save_and_reload() {
    use ck_sim::{Canonical, Reader};
    let mut ledger = Ledger::new(2);
    ledger.accrue(&[600_000, 600_000].map(ExactRatio::from));
    assert_eq!(ledger.take(&[true, true]), Some(0));
    let mut bytes = Vec::new();
    ledger.encode(&mut bytes).unwrap();
    let mut input = Reader::new(&bytes);
    assert_eq!(Ledger::decode(&mut input).unwrap(), ledger);
}

#[test]
fn repeated_accrual_distributes_deaths_to_each_cause() {
    let mut ledger = Ledger::new(2);
    let mut deaths = [0; 2];
    let amounts = [200_000, 300_000].map(ExactRatio::from);
    for _ in 0..1000 {
        assert!(ledger.accrue(&amounts));
        while let Some(cause) = ledger.take(&[true, true]) {
            deaths[cause] += 1;
        }
    }
    assert_eq!(deaths, [200, 300]);
}

#[test]
fn monthly_demography_keeps_twelve_closed_months_and_sexes() {
    let mut counters = DemographyCounters::default();
    assert!(counters.death("age", crate::population::Sex::Woman));
    counters.roll();
    assert_eq!(counters.months[0].deaths["age"].women, 1);
    let mut bytes = Vec::new();
    counters.encode(&mut bytes).unwrap();
    let mut input = Reader::new(&bytes);
    assert_eq!(DemographyCounters::decode(&mut input).unwrap(), counters);
    for _ in 0..12 {
        counters.roll();
    }
    assert_eq!(counters.months.len(), 12);
    assert!(counters.months.iter().all(|month| month.deaths.is_empty()));
}

#[test]
fn first_day_events_stay_in_the_new_month_even_if_prepared_twice() {
    let mut counters = DemographyCounters::default();
    counters.prepare_month(768, 1);
    assert!(counters.death("age", crate::population::Sex::Woman));
    counters.prepare_month(768, 2);
    assert!(counters.death("age", crate::population::Sex::Man));
    counters.prepare_month(768, 2);
    assert_eq!(counters.months.len(), 1);
    assert_eq!(counters.months[0].deaths["age"].women, 1);
    assert_eq!(counters.current.deaths["age"].men, 1);
    let mut bytes = Vec::new();
    counters.encode(&mut bytes).unwrap();
    let mut restored = DemographyCounters::decode(&mut Reader::new(&bytes)).unwrap();
    restored.prepare_month(768, 2);
    assert_eq!(restored, counters);
}
