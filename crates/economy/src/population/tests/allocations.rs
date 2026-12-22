//! Employment, hiring and exclusive condition allocation tests.

use super::{
    Allocation, Canonical, Condition, EmploymentAllocation, EmploymentChoice, EmploymentJob,
    ExactRatio, HireCarry, Memberships, Reader, Sex, sex_capacity,
};

#[test]
fn ck499_removed_building_returns_only_its_carry_and_reindexes_the_rest() {
    let r = |n: i64, d: i64| ExactRatio::from_signed(i128::from(n), i128::from(d));
    let mut allocation = EmploymentAllocation {
        unemployed: r(1, 10),
        jobs: vec![
            (0, "a".into(), r(1, 5)),
            (1, "b".into(), r(-1, 4)),
            (2, "c".into(), r(1, 7)),
        ],
    };
    allocation.remove_building_slot(1);
    assert_eq!(allocation.unemployed, r(-3, 20));
    assert_eq!(
        allocation.jobs,
        [(0, "a".into(), r(1, 5)), (1, "c".into(), r(1, 7))]
    );
}

#[test]
fn employment_carries_freeze_empty_jobs_and_transfer_removed_jobs_to_unemployment() {
    let job = |building, name: &str, count| EmploymentJob {
        building,
        job: name.into(),
        count,
    };
    let mut fixed = EmploymentAllocation::default();
    let chosen = EmploymentChoice::Job {
        building: 0,
        job: "field".into(),
    };
    assert!(fixed.take_fixed(1, &[job(0, "field", 1)], &chosen));
    assert_eq!(
        fixed.take(1, &[job(0, "field", 1)]),
        Some(EmploymentChoice::Unemployed)
    );
    let mut tie = EmploymentAllocation::default();
    assert_eq!(
        tie.take(0, &[job(0, "field", 1), job(1, "brew", 1)]),
        Some(EmploymentChoice::Job {
            building: 0,
            job: "field".into()
        })
    );
    let mut allocation = EmploymentAllocation::default();
    let both = [job(0, "field", 1), job(1, "brew", 0)];
    assert_eq!(
        allocation.take(1, &both),
        Some(EmploymentChoice::Unemployed)
    );
    let field = [job(0, "field", 1), job(1, "brew", 0)];
    assert_eq!(
        allocation.take(0, &field),
        Some(EmploymentChoice::Job {
            building: 0,
            job: "field".into()
        })
    );
    let brew = [job(0, "field", 0), job(1, "brew", 1)];
    assert_eq!(
        allocation.take(0, &brew),
        Some(EmploymentChoice::Job {
            building: 1,
            job: "brew".into()
        })
    );
    let mut bytes = Vec::new();
    allocation.encode(&mut bytes).unwrap();
    let mut loaded = EmploymentAllocation::decode(&mut Reader::new(&bytes)).unwrap();
    let removed = [job(1, "brew", 1)];
    assert_eq!(loaded.take(1, &removed), Some(EmploymentChoice::Unemployed));
    let before = loaded.clone();
    assert_eq!(
        loaded.take(1, &[job(1, "brew", 1), job(1, "brew", 0)]),
        None
    );
    assert_eq!(loaded, before);
}

#[test]
fn allocation_takes_one_exclusive_state_and_never_an_empty_state() {
    let mut carries = Allocation::new(3);
    let mut counts = [1, 1, 0];
    let first = carries.take(&mut counts).unwrap();
    assert_eq!(first, 0);
    let second = carries.take(&mut counts).unwrap();
    assert_eq!(second, 1);
    assert_eq!(counts, [0, 0, 0]);
    assert_eq!(carries.take(&mut counts), None);
}

#[test]
fn fixed_membership_does_not_change_the_allocation_carries() {
    let mut condition = Condition::new(vec![1, 1]);
    let before = condition.allocation.clone();
    assert_eq!(condition.take(Some(1)), Some(1));
    assert_eq!(condition.allocation, before);
    assert_eq!(condition.counts, [1, 0]);
    assert_eq!(condition.take(Some(1)), None);
    assert_eq!(condition.take(None), Some(0));
}

#[test]
fn removal_keeps_one_state_per_condition_and_rejects_impossible_fixed_state_atomically() {
    let mut members = Memberships::new(2, vec![vec![1, 1], vec![1, 1]]).unwrap();
    let before = members.clone();
    assert_eq!(members.remove(&[Some(0), Some(2)]), None);
    assert_eq!(members, before);
    let selected = members.remove(&[Some(0), None]).unwrap();
    assert_eq!(selected, [0, 0]);
    assert_eq!(members.people, 1);
    assert_eq!(members.conditions[0].counts, [0, 1]);
    assert_eq!(members.conditions[1].counts, [0, 1]);
    assert!(members.add(&selected));
    assert_eq!(members.people, 2);
    assert_eq!(members.conditions[0].counts, [1, 1]);
    assert_eq!(members.conditions[1].counts, [1, 1]);
}

#[test]
fn memberships_resume_allocation_after_save() {
    let mut original = Memberships::new(3, vec![vec![2, 1], vec![1, 2]]).unwrap();
    original.remove(&[None, None]).unwrap();
    let mut bytes = Vec::new();
    original.encode(&mut bytes).unwrap();
    let mut input = Reader::new(&bytes);
    let mut restored = Memberships::decode(&mut input).unwrap();
    assert_eq!(
        restored.remove(&[None, None]),
        original.remove(&[None, None])
    );
    assert_eq!(restored, original);
}

#[test]
fn condition_transition_cannot_create_or_repeat_a_person() {
    let mut condition = Condition::new(vec![0, 1, 0]);
    assert!(condition.transition(1, 2, 1));
    assert!(!condition.transition(1, 2, 1));
    assert_eq!(condition.counts, [0, 0, 1]);
}

#[test]
fn target_hiring_only_advances_on_the_called_sex() {
    let mut carry = HireCarry::default();
    assert_eq!(carry.called(500), Some(Sex::Man));
    assert!(!carry.hired(500, Sex::Woman));
    assert_eq!(carry.called(500), Some(Sex::Man));
    assert!(carry.hired(500, Sex::Man));
    assert_eq!(carry.called(500), Some(Sex::Woman));
    assert!(!carry.hired(500, Sex::Man));
    assert_eq!(carry.called(500), Some(Sex::Woman));
    assert!(carry.hired(500, Sex::Woman));
    assert_eq!(carry.called(500), Some(Sex::Man));
}

#[test]
fn proportional_carry_calls_three_women_in_five_at_six_hundred() {
    let mut carry = HireCarry::default();
    let mut result = Vec::new();
    for _ in 0..5 {
        let called = carry.called(600).unwrap();
        result.push(called);
        assert!(carry.hired(600, called));
    }
    assert_eq!(
        result,
        [Sex::Man, Sex::Woman, Sex::Man, Sex::Woman, Sex::Woman]
    );
}

#[test]
fn sex_cap_rounds_down_whole_people() {
    assert_eq!(sex_capacity(9, 100), Some(0));
    assert_eq!(sex_capacity(10, 100), Some(1));
    assert_eq!(sex_capacity(10, 1001), None);
}

#[test]
fn allocation_carries_survive_a_round_trip() {
    use ck_sim::{Canonical, Reader};
    let mut original = Allocation::new(2);
    let mut counts = [2, 1];
    assert_eq!(original.take(&mut counts), Some(0));
    let mut bytes = Vec::new();
    original.encode(&mut bytes).unwrap();
    let mut reader = Reader::new(&bytes);
    let mut restored = Allocation::decode(&mut reader).unwrap();
    assert_eq!(restored, original);
    let mut restored_counts = counts;
    assert_eq!(
        restored.take(&mut restored_counts),
        original.take(&mut counts)
    );
    assert_eq!(restored_counts, counts);
}
