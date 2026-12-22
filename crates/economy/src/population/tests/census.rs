//! Population census, life-stage and daily ageing tests.

use super::{
    AgeFlow, Ageing, Canonical, ChildDisability, ExactRatio, Memberships, PersonCell, Population,
    Reader, Sex, Stage, Stages, stage_for_age,
};

#[test]
fn anonymous_ageing_carries_marks_and_disease_without_moving_named_people() {
    use crate::disease::{DiseaseCell, DiseaseStates, DiseaseTrack, PlagueCell};
    let mut free = Population {
        men: Stages {
            infants: 2190,
            marked_infants: 2190,
            children: 3285,
            marked_children: 3285,
            ..Stages::default()
        },
        ..Population::default()
    };
    let mut people = free.clone();
    people.men.infants += 1; // A named, unmarked infant is outside the flow.
    let mut disease = DiseaseStates::default();
    let infant = crate::deaths::DeathPlans::index(Sex::Man, Stage::Infant);
    let child = crate::deaths::DeathPlans::index(Sex::Man, Stage::Child);
    let disabled = crate::deaths::DeathPlans::index(Sex::Man, Stage::Disabled);
    let mut cells = std::array::from_fn(|_| DiseaseCell::default());
    cells[infant] = DiseaseCell::new(0, 2190, 0);
    cells[child] = DiseaseCell::new(0, 0, 3285);
    disease.diseases.insert(
        "smallpox".into(),
        DiseaseTrack {
            introduction_ppm: 0,
            cells,
        },
    );
    disease.plague[infant] = PlagueCell::new(2190, 0, 0, 0);
    disease.plague[child] = PlagueCell::new(3285, 0, 0, 0);
    let mut member_cells = std::array::from_fn(|_| Memberships::new(0, vec![vec![0; 4]]).unwrap());
    member_cells[infant] = Memberships::new(2190, vec![vec![0, 0, 2190, 0]]).unwrap();
    member_cells[child] = Memberships::new(3285, vec![vec![0, 0, 3285, 0]]).unwrap();
    let mut memberships = Some(
        crate::conditions::ConditionStates::new(vec!["pku_mark".into()], member_cells).unwrap(),
    );
    let mut ageing = Ageing::default();
    let moved = ageing
        .advance(&mut people, &mut free, &mut disease, &mut memberships)
        .unwrap();
    assert_eq!(moved.len(), 2);
    assert_eq!((people.men.infants, free.men.infants), (2190, 2189));
    assert_eq!((people.men.marked_children, people.men.disabled), (3285, 1));
    assert_eq!(disease.diseases["smallpox"].cells[child].infected, 1);
    assert_eq!(disease.diseases["smallpox"].cells[disabled].immune, 1);
    // Ageing changes neither the pop's body nor its stores (CK-538 rule 11): it does not take them.
    assert_eq!(
        memberships
            .as_ref()
            .unwrap()
            .cell(child)
            .unwrap()
            .states()
            .next()
            .unwrap(),
        [0, 0, 3285, 0]
    );
    assert_eq!(
        memberships
            .as_ref()
            .unwrap()
            .cell(disabled)
            .unwrap()
            .states()
            .next()
            .unwrap(),
        [0, 0, 0, 1]
    );
    let mut bytes = Vec::new();
    ageing.encode(&mut bytes).unwrap();
    assert_eq!(Ageing::decode(&mut Reader::new(&bytes)).unwrap(), ageing);
}

#[test]
fn ck456_adult_and_disabled_ageing_each_accumulate_one_forty_fifth_per_year() {
    let mut free = Population {
        men: Stages {
            adults: 16_425,
            disabled: 16_425,
            ..Stages::default()
        },
        ..Population::default()
    };
    let mut people = free.clone();
    let mut ageing = Ageing::default();
    let mut disease = crate::disease::DiseaseStates::default();
    let adult = crate::deaths::DeathPlans::index(Sex::Man, Stage::Adult);
    let disabled = crate::deaths::DeathPlans::index(Sex::Man, Stage::Disabled);
    let elder = crate::deaths::DeathPlans::index(Sex::Man, Stage::Elder);
    disease.plague[adult] = crate::disease::PlagueCell::new(16_425, 0, 0, 0);
    disease.plague[disabled] = crate::disease::PlagueCell::new(16_425, 0, 0, 0);
    let mut cells = std::array::from_fn(|_| crate::disease::DiseaseCell::default());
    cells[adult] = crate::disease::DiseaseCell::new(16_425, 0, 0);
    cells[disabled] = crate::disease::DiseaseCell::new(16_425, 0, 0);
    disease.diseases.insert(
        "fixture".into(),
        crate::disease::DiseaseTrack {
            introduction_ppm: 0,
            cells,
        },
    );
    let mut memberships = None;
    let mut totals = [0_u64; 2];
    for _ in 0..365 {
        let moves = ageing
            .advance(&mut people, &mut free, &mut disease, &mut memberships)
            .unwrap();
        for item in moves {
            let index = match item.from.stage {
                Stage::Adult => 0,
                Stage::Disabled => 1,
                _ => panic!("unexpected stage"),
            };
            totals[index] += 1;
            disease.diseases.get_mut("fixture").unwrap().cells[elder].susceptible -= 1;
            disease.diseases.get_mut("fixture").unwrap().cells
                [if index == 0 { adult } else { disabled }]
            .susceptible += 1;
            disease.plague[elder].susceptible -= 1;
            disease.plague[if index == 0 { adult } else { disabled }].susceptible += 1;
            // Replenish the fixed at-home pools, so the exact yearly rate has a fixed denominator.
            for population in [&mut people, &mut free] {
                population.men.elders -= 1;
                if index == 0 {
                    population.men.adults += 1;
                } else {
                    population.men.disabled += 1;
                }
            }
        }
    }
    assert_eq!(totals, [365, 365]);
}

#[test]
fn background_disability_is_in_addition_to_marked_childhood_exits() {
    use crate::disease::{DiseaseCell, DiseaseStates, DiseaseTrack, PlagueCell};
    let mut free = Population {
        men: Stages {
            children: 328_500,
            marked_children: 32_850,
            ..Stages::default()
        },
        ..Population::default()
    };
    let mut people = free.clone();
    let child = crate::deaths::DeathPlans::index(Sex::Man, Stage::Child);
    let mut disease = DiseaseStates::default();
    let mut cells = std::array::from_fn(|_| DiseaseCell::default());
    cells[child] = DiseaseCell::new(328_500, 0, 0);
    disease.diseases.insert(
        "smallpox".into(),
        DiseaseTrack {
            introduction_ppm: 0,
            cells,
        },
    );
    disease.plague[child] = PlagueCell::new(328_500, 0, 0, 0);
    let moved = Ageing::default()
        .advance(&mut people, &mut free, &mut disease, &mut None)
        .unwrap();
    let marked = moved.iter().filter(|item| item.from.childhood_mark).count();
    let disabled = moved
        .iter()
        .filter(|item| item.to.stage == Stage::Disabled)
        .count();
    assert_eq!(moved.len(), 100);
    assert_eq!(marked, 10);
    assert_eq!(disabled, 12); // 10 marked, plus floor(90 × 30‰).
    assert_eq!(people.men.disabled, 12);
}

#[test]
fn named_and_away_subtraction_preserves_mark_subsets() {
    let total = Population {
        women: Stages {
            children: 3,
            marked_children: 2,
            adults: 4,
            ..Stages::default()
        },
        ..Population::default()
    };
    let named = Population {
        women: Stages {
            children: 1,
            marked_children: 1,
            adults: 1,
            ..Stages::default()
        },
        ..Population::default()
    };
    let free = total.without(&named).unwrap();
    assert_eq!(
        (
            free.women.children,
            free.women.marked_children,
            free.women.adults
        ),
        (2, 1, 3)
    );
    let impossible = Population {
        women: Stages {
            children: 2,
            adults: 5,
            ..Stages::default()
        },
        ..Population::default()
    };
    assert!(total.without(&impossible).is_none());
    let inconsistent = Population {
        women: Stages {
            children: 2,
            ..Stages::default()
        },
        ..Population::default()
    };
    assert!(total.without(&inconsistent).is_none());
}

#[test]
fn age_flow_keeps_fraction_between_days() {
    let mut flow = AgeFlow::default();
    assert_eq!(flow.tick(1095, 6), Some(0));
    assert_eq!(flow.tick(1095, 6), Some(1));
}

#[test]
fn age_flow_keeps_a_due_person_when_none_is_available() {
    let mut flow = AgeFlow {
        carry: ExactRatio::from(2),
    };
    assert_eq!(flow.tick(0, 6), Some(0));
    assert_eq!(flow.tick(1, 6), Some(1));
    assert!(flow.carry >= ExactRatio::ONE);
}

#[test]
fn age_flow_fraction_survives_save() {
    let mut flow = AgeFlow::default();
    assert_eq!(flow.tick(1095, 6), Some(0));
    let mut bytes = Vec::new();
    flow.encode(&mut bytes).unwrap();
    let mut input = Reader::new(&bytes);
    let mut loaded = AgeFlow::decode(&mut input).unwrap();
    assert_eq!(loaded.tick(1095, 6), Some(1));
}

#[test]
fn background_disability_carries_only_unmarked_exits() {
    let mut flow = ChildDisability::default();
    assert_eq!(flow.take(33), 0);
    assert_eq!(flow.take(1), 1);
    assert_eq!(flow.fraction, 20_000);
}

#[test]
fn named_age_boundaries_use_disabled_only_for_working_age() {
    assert_eq!(stage_for_age(5, false), Stage::Infant);
    assert_eq!(stage_for_age(6, false), Stage::Child);
    assert_eq!(stage_for_age(15, true), Stage::Disabled);
    assert_eq!(stage_for_age(59, false), Stage::Adult);
    assert_eq!(stage_for_age(60, true), Stage::Elder);
}

#[test]
fn named_mark_follows_child_cell_and_is_not_a_second_person() {
    let mut p = Population::default();
    let person = PersonCell {
        sex: Sex::Woman,
        stage: Stage::Child,
        childhood_mark: true,
    };
    assert!(p.add_person(person));
    assert_eq!(p.women.children, 1);
    assert_eq!(p.women.marked_children, 1);
    assert_eq!(p.dependents(), 1);
    assert!(p.remove_person(person));
    assert_eq!(p, Population::default());
    assert!(!p.remove_person(person));
}

#[test]
fn named_crossing_moves_mark_to_disabled_and_is_atomic() {
    let mut p = Population::default();
    let child = PersonCell {
        sex: Sex::Woman,
        stage: Stage::Child,
        childhood_mark: true,
    };
    let adult = PersonCell {
        sex: Sex::Woman,
        stage: Stage::Disabled,
        childhood_mark: false,
    };
    assert!(!p.move_person(child, adult));
    assert_eq!(p, Population::default());
    assert!(p.add_person(child));
    assert!(p.move_person(child, adult));
    assert_eq!(p.women.children, 0);
    assert_eq!(p.women.marked_children, 0);
    assert_eq!(p.women.disabled, 1);
}

#[test]
fn population_cells_round_trip() {
    let value = Population::opening(60, 40, false);
    let mut bytes = Vec::new();
    value.encode(&mut bytes).unwrap();
    let mut input = Reader::new(&bytes);
    assert_eq!(Population::decode(&mut input).unwrap(), value);
}

#[test]
fn opening_preserves_authored_totals_and_uses_largest_remainders() {
    let p = Population::opening(60, 40, false);
    assert_eq!(p.workers(), 60);
    assert_eq!(p.dependents(), 40);
    assert_eq!(p.women.infants + p.men.infants, 14);
    assert_eq!(p.women.children + p.men.children, 18);
    assert_eq!(p.women.elders + p.men.elders, 6);
    assert_eq!(p.women.disabled + p.men.disabled, 2);
}

#[test]
fn opening_splits_only_the_anonymous_remainder() {
    let named = Population {
        women: Stages {
            adults: 1,
            ..Stages::default()
        },
        men: Stages {
            elders: 1,
            ..Stages::default()
        },
    };
    let p = Population::opening_with_named(1, 1, false, &named).unwrap();
    assert_eq!(p, named);
    let raised = Population::opening_with_named(0, 0, false, &named).unwrap();
    assert_eq!(raised, named);
    let all_named = Population {
        women: Stages {
            adults: 60,
            ..Stages::default()
        },
        ..Population::default()
    };
    let split = Population::opening_with_named(60, 0, false, &all_named).unwrap();
    assert_eq!(split, all_named);
}

#[test]
fn religious_opening_has_only_men_and_no_children() {
    let p = Population::opening(5, 3, true);
    assert_eq!(p.women, Stages::default());
    assert_eq!(p.men.adults, 5);
    assert_eq!(p.men.disabled, 1);
    assert_eq!(p.men.elders, 2);
}

#[test]
fn totals_include_disability_marks_only_once() {
    let women = Stages {
        infants: 3,
        children: 5,
        adults: 7,
        disabled: 2,
        elders: 4,
        marked_infants: 1,
        marked_children: 2,
    };
    let men = Stages {
        infants: 2,
        children: 4,
        adults: 6,
        disabled: 1,
        elders: 3,
        marked_infants: 2,
        marked_children: 4,
    };
    let cells = Population { women, men };
    assert!(cells.valid());
    assert_eq!(cells.workers(), 13);
    assert_eq!(cells.dependents(), 24);
}

#[test]
fn marks_must_fit_their_own_cell() {
    let cells = Population {
        women: Stages {
            infants: 1,
            marked_infants: 2,
            ..Stages::default()
        },
        ..Population::default()
    };
    assert!(!cells.valid());
}
