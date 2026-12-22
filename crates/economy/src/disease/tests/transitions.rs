//! Live disease and plague flows, membership moves and saved carry.

use super::*;

#[test]
fn plague_turning_splits_whole_survivors_and_keeps_its_carry() {
    let mut cell = PlagueCell::new(0, 20, 0, 0);
    let survivors = cell.reserve_bubonic_survivors(&q(9, 1)).unwrap();
    assert_eq!(cell.survivor_turnings(survivors, 100), Some(0));
    assert!(cell.recover_bubonic_fixed(survivors));
    let mut bytes = Vec::new();
    cell.encode(&mut bytes).unwrap();
    let mut cell = PlagueCell::decode(&mut Reader::new(&bytes)).unwrap();
    let survivors = cell.reserve_bubonic_survivors(&q(1, 1)).unwrap();
    assert_eq!(cell.survivor_turnings(survivors, 100), Some(1));
    assert!(cell.turn_fixed(1));
    assert_eq!((cell.bubonic, cell.pneumonic, cell.immune), (10, 1, 9));
}

#[test]
fn survivor_split_takes_disabled_people_from_infected_before_recovery() {
    let mut adult = DiseaseCell::new(0, 2, 4);
    let mut disabled = DiseaseCell::new(0, 0, 0);
    let survivors = adult.reserve_recoveries(&q(2, 1)).unwrap();
    let moved = adult
        .survivor_disabilities(survivors, survivors, 500)
        .unwrap();
    assert_eq!((survivors, moved), (2, 1));
    assert_eq!(adult.take_membership(Some(1)), Some(1));
    assert!(disabled.put_membership(1));
    assert!(disabled.recover_fixed(1, true));
    assert!(adult.recover_fixed(survivors - moved, true));
    assert_eq!((adult.infected, adult.immune), (0, 5));
    assert_eq!((disabled.infected, disabled.immune), (0, 1));
    let before = adult.clone();
    assert!(!adult.recover_fixed(1, true));
    assert_eq!(adult, before);
}

#[test]
fn survivor_disability_carry_is_saved_and_respects_the_live_limit() {
    let mut cell = DiseaseCell::new(0, 0, 0);
    assert_eq!(cell.survivor_disabilities(49, 49, 20), Some(0));
    let mut bytes = Vec::new();
    cell.encode(&mut bytes).unwrap();
    let mut restored = DiseaseCell::decode(&mut Reader::new(&bytes)).unwrap();
    assert_eq!(restored.survivor_disabilities(1, 1, 20), Some(1));
    assert_eq!(restored.survivor_disabilities(100, 0, 20), Some(0));
    assert_eq!(restored.survivor_disabilities(1, 1, 20), Some(0));
    let before = restored.clone();
    assert_eq!(restored.survivor_disabilities(1, 1, 1001), None);
    assert_eq!(restored, before);
}

#[test]
fn disability_move_fixes_the_recovered_disease_and_preserves_other_states() {
    let mut states = DiseaseStates::default();
    let mut cells = std::array::from_fn(|_| DiseaseCell::default());
    cells[0] = DiseaseCell::new(1, 1, 0);
    states.diseases.insert(
        "smallpox".into(),
        DiseaseTrack {
            introduction_ppm: 0,
            cells,
        },
    );
    states.plague[0] = PlagueCell::new(0, 0, 0, 2);
    assert!(states.move_person_fixed(0, 2, Some(("smallpox", 1))));
    assert_eq!(states.diseases["smallpox"].cells[0].susceptible, 1);
    assert_eq!(states.diseases["smallpox"].cells[2].infected, 1);
    assert_eq!(states.plague[2].immune, 1);
    let before = states.clone();
    assert!(!states.move_person_fixed(0, 2, Some(("smallpox", 1))));
    assert_eq!(states, before);
}

#[test]
fn staged_plague_flows_report_each_form_and_keep_one_susceptible_pool() {
    let mut cell = PlagueCell::new(2, 1, 1, 0);
    assert_eq!(
        cell.commit(PlagueTransition::BubonicInfection, &q(2, 1)),
        Some(2)
    );
    assert_eq!(
        cell.commit(PlagueTransition::PneumonicInfection, &q(2, 1)),
        Some(0)
    );
    let survivors = cell.reserve_bubonic_survivors(&q(2, 1)).unwrap();
    let turn = cell.survivor_turnings(survivors, 500).unwrap();
    assert_eq!(turn, 1);
    assert!(cell.turn_fixed(turn));
    assert!(cell.recover_bubonic_fixed(survivors - turn));
    assert_eq!(
        (cell.susceptible, cell.bubonic, cell.pneumonic, cell.immune),
        (0, 1, 2, 1)
    );
    let before = cell.clone();
    assert_eq!(cell.commit(PlagueTransition::Waning, &q(-1, 1)), None);
    assert_eq!(cell, before);
}

#[test]
fn r8_food_adjusted_flow_carry_stays_bounded_with_changing_daily_ratios() {
    let mut carry = FlowCarry::default();
    for day in 1..=1000 {
        let raw = ExactRatio::from_signed(i128::from(day * 71), i128::from(day * 73 + 101));
        let rounded = crate::food_energy::saved_millionths(&raw).unwrap();
        carry.take(&rounded, 2).unwrap();
        assert!((carry.0.clone() * BigInt::from(1_000_000)).is_integer());
        assert!(carry.0 >= ExactRatio::ZERO);
        assert!(carry.0 < ExactRatio::ONE);
    }
    let mut bytes = Vec::new();
    carry.encode(&mut bytes).unwrap();
    assert_eq!(FlowCarry::decode(&mut Reader::new(&bytes)).unwrap(), carry);
}

#[test]
fn staged_disease_flows_report_live_counts_and_allow_intervening_moves() {
    let mut cell = DiseaseCell::new(1, 2, 1);
    assert_eq!(cell.commit_infections(&q(9, 4)), Some(1));
    assert_eq!(cell.commit_recoveries(&q(3, 2), true), Some(1));
    assert_eq!((cell.susceptible, cell.infected, cell.immune), (0, 2, 2));
    assert_eq!(cell.take_membership(Some(2)), Some(2));
    assert_eq!(cell.commit_waning(&q(2, 1)), Some(1));
    assert_eq!((cell.susceptible, cell.infected, cell.immune), (1, 2, 0));
    let before = cell.clone();
    assert_eq!(cell.commit_infections(&q(-1, 1)), None);
    assert_eq!(cell, before);
}

#[test]
fn death_fixes_its_infected_pool_and_allocates_other_diseases_atomically() {
    use super::{DiseaseCell, DiseaseStates, DiseaseTrack, PlagueCell};
    let mut states = DiseaseStates::default();
    for (name, counts) in [("smallpox", (1, 1, 0)), ("influenza", (0, 0, 2))] {
        let mut cells = std::array::from_fn(|_| DiseaseCell::default());
        cells[0] = DiseaseCell::new(counts.0, counts.1, counts.2);
        states.diseases.insert(
            name.into(),
            DiseaseTrack {
                introduction_ppm: 0,
                cells,
            },
        );
    }
    states.plague[0] = PlagueCell::new(2, 0, 0, 0);
    assert!(states.remove_person(0, Some(("smallpox", 1))));
    assert_eq!(states.diseases["smallpox"].cells[0].infected, 0);
    assert_eq!(states.diseases["smallpox"].cells[0].susceptible, 1);
    assert_eq!(states.diseases["influenza"].cells[0].immune, 1);
    assert_eq!(states.plague[0].susceptible, 1);
    let before = states.clone();
    assert!(!states.remove_person(0, Some(("smallpox", 1))));
    assert_eq!(states, before);
    assert!(!states.remove_person(0, Some(("unknown", 1))));
    assert_eq!(states, before);
    states.plague[0] = PlagueCell::new(0, 0, 1, 0);
    assert!(states.remove_person(0, Some(("plague", 2))));
    assert_eq!(states.plague[0].pneumonic, 0);
    assert_eq!(states.diseases["smallpox"].cells[0].susceptible, 0);
}

#[test]
fn live_newborn_enters_each_infectious_condition_as_susceptible_atomically() {
    use super::{DiseaseCell, DiseaseStates, DiseaseTrack, PlagueCell};
    use crate::population::{Sex, Stage};
    let boy = crate::deaths::DeathPlans::index(Sex::Man, Stage::Infant);
    let girl = crate::deaths::DeathPlans::index(Sex::Woman, Stage::Infant);
    let mut states = DiseaseStates::default();
    for id in ["smallpox", "measles"] {
        states.diseases.insert(
            id.into(),
            DiseaseTrack {
                introduction_ppm: 0,
                cells: std::array::from_fn(|_| DiseaseCell::default()),
            },
        );
    }
    assert!(states.add_newborn(Sex::Woman));
    for track in states.diseases.values() {
        assert_eq!(track.cells[girl].susceptible, 1);
        assert_eq!(track.cells[boy].susceptible, 0);
    }
    assert_eq!(states.plague[girl].susceptible, 1);
    states.plague[girl] = PlagueCell::new(u64::MAX, 0, 0, 0);
    let before = states.clone();
    assert!(!states.add_newborn(Sex::Woman));
    assert_eq!(states, before);
}

#[test]
fn movement_transfers_disease_memberships_and_keeps_carries_at_the_source() {
    let mut source = DiseaseStates::default();
    let mut cells = std::array::from_fn(|_| DiseaseCell::default());
    cells[4] = DiseaseCell::new(0, 1, 0);
    source.diseases.insert(
        "smallpox".into(),
        DiseaseTrack {
            introduction_ppm: 200_000,
            cells,
        },
    );
    source.plague[4] = PlagueCell::new(0, 1, 0, 0);
    let mut destination = DiseaseStates::default();
    destination.diseases.insert(
        "smallpox".into(),
        DiseaseTrack {
            introduction_ppm: 800_000,
            cells: std::array::from_fn(|_| DiseaseCell::default()),
        },
    );
    assert!(source.transfer_person_to(&mut destination, 4));
    assert_eq!(source.diseases["smallpox"].cells[4].infected, 0);
    assert_eq!(destination.diseases["smallpox"].cells[4].infected, 1);
    assert_eq!(destination.plague[4].bubonic, 1);
    assert_eq!(source.diseases["smallpox"].introduction_ppm, 200_000);
    assert_eq!(destination.diseases["smallpox"].introduction_ppm, 800_000);
    let (before_source, before_destination) = (source.clone(), destination.clone());
    assert!(!source.transfer_person_to(&mut destination, 4));
    assert_eq!((source, destination), (before_source, before_destination));
    let mut mixed = DiseaseStates::default();
    let mut cells = std::array::from_fn(|_| DiseaseCell::default());
    cells[4] = DiseaseCell::new(1, 1, 0);
    mixed.diseases.insert(
        "smallpox".into(),
        DiseaseTrack {
            introduction_ppm: 0,
            cells,
        },
    );
    mixed.plague[4] = PlagueCell::new(2, 0, 0, 0);
    let mut empty = DiseaseStates::default();
    empty.diseases.insert(
        "smallpox".into(),
        DiseaseTrack {
            introduction_ppm: 0,
            cells: std::array::from_fn(|_| DiseaseCell::default()),
        },
    );
    assert!(mixed.transfer_person_to(&mut empty, 4));
    assert_ne!(
        mixed.diseases["smallpox"].cells[4].allocation,
        DiseaseCell::default().allocation
    );
    assert_eq!(
        empty.diseases["smallpox"].cells[4].allocation,
        DiseaseCell::default().allocation
    );
}

#[test]
fn ageing_moves_every_disease_membership_and_rolls_back_a_failed_move() {
    use super::{DiseaseCell, DiseaseStates, DiseaseTrack, PlagueCell};
    let mut states = DiseaseStates::default();
    let mut cells = std::array::from_fn(|_| DiseaseCell::default());
    cells[0] = DiseaseCell::new(0, 1, 0);
    states.diseases.insert(
        "smallpox".into(),
        DiseaseTrack {
            introduction_ppm: 0,
            cells,
        },
    );
    states.plague[0] = PlagueCell::new(0, 0, 0, 1);
    assert!(states.move_person(0, 2));
    assert_eq!(states.diseases["smallpox"].cells[2].infected, 1);
    assert_eq!(states.plague[2].immune, 1);
    let after = states.clone();
    assert!(!states.move_person(0, 2));
    assert_eq!(states, after);
    let mut bytes = Vec::new();
    Canonical::encode(&states, &mut bytes).unwrap();
    assert_eq!(
        <DiseaseStates as Canonical>::decode(&mut Reader::new(&bytes)).unwrap(),
        states
    );
}

#[test]
fn plague_forms_share_one_susceptible_pool_and_turn_within_it() {
    let mut cell = PlagueCell {
        susceptible: 1,
        bubonic: 1,
        ..PlagueCell::default()
    };
    assert_eq!(
        cell.commit(PlagueTransition::BubonicInfection, &q(1, 1)),
        Some(1)
    );
    assert_eq!(
        cell.commit(PlagueTransition::PneumonicInfection, &q(1, 1)),
        Some(0)
    );
    let survivors = cell.reserve_bubonic_survivors(&q(1, 1)).unwrap();
    let turn = cell.survivor_turnings(survivors, 1000).unwrap();
    assert!(cell.turn_fixed(turn));
    assert!(cell.recover_bubonic_fixed(survivors - turn));
    assert_eq!(
        (cell.susceptible, cell.bubonic, cell.pneumonic, cell.immune),
        (0, 1, 1, 0)
    );
    let mut bytes = Vec::new();
    cell.encode(&mut bytes).unwrap();
    assert_eq!(PlagueCell::decode(&mut Reader::new(&bytes)).unwrap(), cell);
}

#[test]
fn fixed_membership_does_not_advance_allocation_and_restores_exact_state() {
    let mut cell = DiseaseCell {
        susceptible: 1,
        infected: 1,
        ..DiseaseCell::default()
    };
    let original = cell.clone();
    assert_eq!(cell.take_membership(Some(1)), Some(1));
    assert!(cell.put_membership(1));
    assert_eq!(cell, original);
    assert_eq!(cell.take_membership(None), Some(0));
    let mut bytes = Vec::new();
    cell.encode(&mut bytes).unwrap();
    let mut restored = DiseaseCell::decode(&mut Reader::new(&bytes)).unwrap();
    assert_eq!(restored.take_membership(Some(1)), Some(1));
    assert!(restored.put_membership(1));
    assert_eq!(restored, cell);
    let mut plague = PlagueCell {
        pneumonic: 1,
        immune: 1,
        ..PlagueCell::default()
    };
    assert_eq!(plague.take_membership(Some(2)), Some(2));
    assert!(plague.put_membership(2));
    assert_eq!(plague.take_membership(None), Some(2));
}

#[test]
fn flows_use_live_limits_and_drop_blocked_whole_people() {
    let mut cell = DiseaseCell {
        susceptible: 1,
        infected: 0,
        immune: 0,
        ..DiseaseCell::default()
    };
    let flows = DailyFlows {
        infections: q(5, 2),
        recoveries: q(1, 1),
        waning: q(0, 1),
        immunity: true,
    };
    assert!(cell.apply(&flows));
    assert_eq!((cell.susceptible, cell.infected, cell.immune), (0, 0, 1));
    assert_eq!(cell.infection.0, q(1, 2));
    let before = cell.clone();
    let bad = DailyFlows {
        infections: q(-1, 1),
        ..flows
    };
    assert!(!cell.apply(&bad));
    assert_eq!(cell, before);
}

#[test]
fn fractional_recovery_survives_save_and_does_not_reserve_the_infected() {
    let mut cell = DiseaseCell {
        infected: 2,
        ..DiseaseCell::default()
    };
    let flows = DailyFlows {
        infections: q(0, 1),
        recoveries: q(1, 2),
        waning: q(0, 1),
        immunity: true,
    };
    assert!(cell.apply(&flows));
    assert_eq!(cell.infected, 2);
    let mut bytes = Vec::new();
    cell.encode(&mut bytes).unwrap();
    let mut loaded = DiseaseCell::decode(&mut Reader::new(&bytes)).unwrap();
    assert!(loaded.apply(&flows));
    assert_eq!((loaded.infected, loaded.immune), (1, 1));
}
