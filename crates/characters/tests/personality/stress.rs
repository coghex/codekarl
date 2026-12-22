//! Stress threshold, recovery, intake, performance and relief.

use super::*;

// --- Threshold, intake, recovery, performance, events -----------------------------------------------------------

#[test]
fn the_threshold_is_exact_floored_at_zero_and_has_no_cap() {
    let store = store_of(vec![
        calm(1, BALANCED),
        calm(2, [5000, 5000, 0, 10_000]), // phlegmatic
        calm(3, [5000, 5000, 10_000, 0]), // melancholic
        calm(4, [10_000, 0, 0, 10_000]),  // 50 + 80 + 30 = 160
    ]);
    assert_eq!(store.threshold(1), Ok(50_000));
    assert_eq!(store.threshold(2), Ok(130_000));
    assert_eq!(store.threshold(3), Ok(0));
    assert_eq!(store.threshold(4), Ok(160_000), "above 100: no upper cap");
    assert_eq!(threshold(store.get(2).unwrap()), 130_000);
    assert_eq!(store.threshold(9), Err(Error::MissingCharacter));
}

#[test]
fn monthly_recovery_matches_the_worked_case_and_never_goes_below_zero() {
    let rules = shipped();
    let mut worked = person(
        1,
        date(750, 1, 1),
        [8000, 5000, 7000, 5000],
        PersonalityRecord {
            stress: 50_000,
            melancholy: 2,
            ..mind()
        },
    );
    let balanced = PersonalityRecord {
        stress: 50_000,
        ..mind()
    };
    worked.pop = locator("a");
    let mut store = store_of(vec![
        worked,
        person(2, date(750, 1, 1), BALANCED, balanced),
        person(3, date(750, 1, 1), BALANCED, mind()),
        person(
            4,
            date(750, 1, 1),
            BALANCED,
            PersonalityRecord {
                stress: 10,
                ..mind()
            },
        ),
    ]);
    store.monthly_recovery(rules).expect("pass");
    assert_eq!(
        mind_of(&store, 1).stress,
        47_671,
        "deduction 2.3296 rounded down"
    );
    assert_eq!(mind_of(&store, 2).stress, 47_200, "50 x 0.056 = 2.8");
    assert_eq!(mind_of(&store, 3).stress, 0, "never below 0");
    assert_eq!(
        mind_of(&store, 4).stress,
        10,
        "a deduction under a thousandth rounds down to nothing"
    );
}

#[test]
fn recovery_with_huge_factors_is_held_to_its_bounds_and_a_zero_factor_still_gives_zero() {
    // Accepted factors of 9223372036854775.807: the uncapped product does not fit, but the result is bounded to 0..=100.
    let wild = fixture(|data| {
        data.stress.recovery_per_blood = i64::MAX;
        data.stress.recovery_per_black = i64::MAX;
        data.stress.recovery_per_melancholy_grade = i64::MAX;
    });
    let stressed = PersonalityRecord {
        stress: 100_000,
        melancholy: 6,
        ..mind()
    };
    let mut store = store_of(vec![person(1, date(750, 1, 1), [10_000; 4], stressed)]);
    store
        .monthly_recovery(&wild)
        .expect("a valid case never fails");
    assert_eq!(
        mind_of(&store, 1).stress,
        0,
        "stress 100 with every factor huge recovers to zero"
    );
    // a zero factor (a hugely negative weight, held at zero) makes the product zero whatever the others are.
    let zeroed = fixture(|data| {
        data.stress.recovery_per_blood = i64::MIN;
        data.stress.recovery_per_black = i64::MAX;
        data.stress.recovery_per_melancholy_grade = i64::MAX;
    });
    let mut store = store_of(vec![person(1, date(750, 1, 1), [10_000; 4], stressed)]);
    store.monthly_recovery(&zeroed).expect("pass");
    assert_eq!(
        mind_of(&store, 1).stress,
        100_000,
        "a zero factor recovers nothing"
    );
}

#[test]
fn intake_with_huge_factors_saturates_at_100_and_a_zero_factor_still_gives_zero() {
    let wild = fixture(|data| {
        data.stress.intake_per_phlegm = i64::MAX;
        data.stress.insult_per_yellow = i64::MAX;
        data.stress.intake_per_temperance = i64::MAX;
    });
    let temperate = PersonalityRecord {
        vice: [0, 0, 0, 0, 7000, 0, 0],
        ..mind()
    };
    let mut store = store_of(vec![person(
        1,
        date(750, 1, 1),
        [5000, 10_000, 5000, 10_000],
        temperate,
    )]);
    assert_eq!(
        store.add_stress(&wild, 1, 1000, StressKind::Insult),
        Ok(100_000)
    );
    let zeroed = fixture(|data| {
        data.stress.intake_per_phlegm = i64::MIN;
        data.stress.insult_per_yellow = i64::MAX;
        data.stress.intake_per_temperance = i64::MAX;
    });
    let mut store = store_of(vec![person(
        1,
        date(750, 1, 1),
        [5000, 10_000, 5000, 10_000],
        temperate,
    )]);
    assert_eq!(
        store.add_stress(&zeroed, 1, 1000, StressKind::Insult),
        Ok(0)
    );
    assert_eq!(
        store.add_stress(&zeroed, 1, i64::MAX, StressKind::Insult),
        Ok(0)
    );
}

#[test]
fn intake_scales_with_phlegm_temperance_and_for_insults_yellow_bile_and_never_passes_100() {
    let rules = shipped();
    let temperate = PersonalityRecord {
        vice: [0, 0, 0, 0, 4000, 0, 0],
        ..mind()
    };
    let mut store = store_of(vec![
        calm(1, BALANCED),
        calm(2, [5000, 5000, 5000, 9000]),
        person(3, date(750, 1, 1), [5000, 9000, 5000, 9000], temperate),
        calm(4, [5000, 5000, 5000, 9000]),
    ]);
    // ordinary: nothing changes at balance; phlegm 9 lessens it by 0.05 x 4.
    assert_eq!(
        store.add_stress(rules, 1, 10_000, StressKind::Other),
        Ok(10_000)
    );
    assert_eq!(
        store.add_stress(rules, 2, 10_000, StressKind::Other),
        Ok(8000)
    );
    // temperance 4 lessens it by 0.03 x 4: 10 x 0.8 x 0.88 = 7.04; an insult adds yellow bile 9: x 1.4 = 9.856.
    assert_eq!(
        store.add_stress(rules, 3, 10_000, StressKind::Other),
        Ok(7040)
    );
    store
        .add_stress(rules, 3, 10_000, StressKind::Insult)
        .expect("insult");
    assert_eq!(mind_of(&store, 3).stress, 7040 + 9856);
    // a defeat scales like an insult, and an amount rounds down to the thousandth (3 x 0.8 = 2.4).
    assert_eq!(store.add_stress(rules, 4, 3, StressKind::Defeat), Ok(2));
    // never above 100
    store
        .add_stress(rules, 1, 95_000, StressKind::Other)
        .expect("large");
    assert_eq!(mind_of(&store, 1).stress, 100_000);
    assert_eq!(
        store.add_stress(rules, 1, 5000, StressKind::Other),
        Ok(100_000)
    );
    assert_eq!(
        store.add_stress(rules, 1, -1, StressKind::Other),
        Err(Error::Amount)
    );
    assert_eq!(
        store.add_stress(rules, 99, 1, StressKind::Other),
        Err(Error::MissingCharacter)
    );
}

#[test]
fn performance_is_full_up_to_the_threshold_then_falls_to_a_floor() {
    let rules = shipped();
    let at = |stress: i64| PersonalityRecord { stress, ..mind() };
    let store = store_of(vec![
        person(1, date(750, 1, 1), BALANCED, at(50_000)), // at the threshold of 50
        person(2, date(750, 1, 1), BALANCED, at(49_000)),
        person(3, date(750, 1, 1), BALANCED, at(60_000)), // 10 over
        person(4, date(750, 1, 1), BALANCED, at(53_333)), // 3.333 over: 966.67 rounds down
        person(5, date(750, 1, 1), BALANCED, at(100_000)), // 50 over: 0.5 is the floor
        person(6, date(750, 1, 1), [5000, 5000, 10_000, 0], at(100_000)), // threshold 0: 100 over
    ]);
    let performance = |id| store.performance(rules, id).expect("performance");
    assert_eq!(performance(1), 1000);
    assert_eq!(performance(2), 1000);
    assert_eq!(performance(3), 900);
    assert_eq!(performance(4), 966);
    assert_eq!(performance(5), 500);
    assert_eq!(performance(6), 500, "never below half");
}

#[test]
fn the_event_multiplier_raises_causing_events_and_lowers_lifting_ones() {
    let rules = shipped();
    let at = |stress: i64| PersonalityRecord { stress, ..mind() };
    let melancholic = [5000, 5000, 10_000, 0]; // threshold 0
    let store = store_of(vec![
        person(1, date(750, 1, 1), melancholic, at(0)),
        person(2, date(750, 1, 1), melancholic, at(100_000)),
        person(3, date(750, 1, 1), BALANCED, at(30_000)), // under the threshold: no excess
    ]);
    let multiplier = |id, kind| store.event_multiplier(rules, id, kind).expect("multiplier");
    assert_eq!(multiplier(1, EventKind::Causing), 1000);
    assert_eq!(multiplier(1, EventKind::Lifting), 1000);
    assert_eq!(multiplier(2, EventKind::Causing), 6000);
    assert_eq!(multiplier(2, EventKind::Lifting), 166, "1/6 rounded down");
    assert_eq!(multiplier(3, EventKind::Causing), 1000);
    assert_eq!(multiplier(3, EventKind::Lifting), 1000);
}

#[test]
fn indulging_and_confessing_relieve_stress_and_move_the_pairs() {
    let rules = shipped();
    let mut store = store_of(vec![
        person(
            1,
            date(750, 1, 1),
            BALANCED,
            PersonalityRecord {
                stress: 5000,
                ..mind()
            },
        ),
        person(
            2,
            date(750, 1, 1),
            BALANCED,
            PersonalityRecord {
                stress: 40_000,
                vice: [-7000, 0, 0, 0, 0, 0, 0],
                ..mind()
            },
        ),
        person(
            3,
            date(750, 1, 1),
            BALANCED,
            PersonalityRecord {
                stress: 5000,
                vice: [3000, -2000, -2000, 0, 500, 1000, 7000],
                ..mind()
            },
        ),
        person(
            4,
            date(750, 1, 1),
            BALANCED,
            PersonalityRecord {
                stress: 30_000,
                vice: [7000; 7],
                ..mind()
            },
        ),
    ]);
    // stress 5 floors at 0; the pair moves one toward its sin.
    store
        .state_indulge(rules, 1, "greed_charity")
        .expect("indulge");
    assert_eq!(mind_of(&store, 1).stress, 0);
    assert_eq!(mind_of(&store, 1).vice[1], -1000);
    // a pair at its bound stays there; stress still falls by 15.
    store
        .state_indulge(rules, 2, "pride_humility")
        .expect("indulge");
    assert_eq!(mind_of(&store, 2).stress, 25_000);
    assert_eq!(mind_of(&store, 2).vice[0], -7000);
    // confess: the most sinful pair (lowest; the tie of greed and lust goes to data order) moves half toward its virtue.
    store.state_confess(rules, 3).expect("confess");
    assert_eq!(mind_of(&store, 3).stress, 0);
    assert_eq!(
        mind_of(&store, 3).vice,
        [3000, -1500, -2000, 0, 500, 1000, 7000]
    );
    store.state_confess(rules, 3).expect("confess");
    assert_eq!(
        mind_of(&store, 3).vice[1..3],
        [-1500, -1500],
        "lust, now the lowest, moves next"
    );
    // a pair at its upper bound stays there.
    store.state_confess(rules, 4).expect("confess");
    assert_eq!(mind_of(&store, 4).stress, 20_000);
    assert_eq!(mind_of(&store, 4).vice, [7000; 7]);
}

#[test]
fn indulging_a_manner_pair_or_an_unknown_name_is_refused_and_changes_nothing() {
    let rules = shipped();
    let mut store = store_of(vec![person(
        1,
        date(750, 1, 1),
        BALANCED,
        PersonalityRecord {
            stress: 40_000,
            ..mind()
        },
    )]);
    let before = bytes(&store);
    for name in MANNER_PAIRS.iter().copied().chain(["piety", ""]) {
        assert_eq!(
            store.state_indulge(rules, 1, name),
            Err(Error::NotAVicePair),
            "{name}"
        );
        assert_eq!(bytes(&store), before);
    }
    for name in VICE_PAIRS {
        store.state_indulge(rules, 1, name).expect("a vice pair");
    }
    assert_eq!(
        store.state_indulge(rules, 7, "pride_humility"),
        Err(Error::MissingCharacter)
    );
}

#[test]
fn event_multipliers_that_cannot_be_represented_are_named_errors() {
    // The loader refuses a negative `events_per_point`, but rules built by hand must not divide by zero.
    let negative = fixture(|data| data.stress.events_per_point = -1_000_000);
    let huge = fixture(|data| data.stress.events_per_point = i64::MAX);
    let melancholic = [5000, 5000, 10_000, 0];
    let stressed = PersonalityRecord {
        stress: 100_000,
        ..mind()
    };
    let store = store_of(vec![person(1, date(750, 1, 1), melancholic, stressed)]);
    for kind in [EventKind::Causing, EventKind::Lifting] {
        assert_eq!(
            store.event_multiplier(&negative, 1, kind),
            Err(Error::Arithmetic)
        );
    }
    // a causing multiplier past 64 bits is a named error; the lifting one shrinks to zero.
    assert_eq!(
        store.event_multiplier(&huge, 1, EventKind::Causing),
        Err(Error::Arithmetic)
    );
    assert_eq!(store.event_multiplier(&huge, 1, EventKind::Lifting), Ok(0));
}
