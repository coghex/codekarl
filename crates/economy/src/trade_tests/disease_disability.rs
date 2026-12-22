//! Disability, recovery, and distinct survivor and child memberships.

use super::*;

#[test]
fn disability_moves_fixed_disease_membership_and_releases_a_job() {
    let rules = demography_fixture_rules();
    let mut place = place(&rules, 1);
    place.pops[0].cells = population::Population::default();
    place.pops[0].cells.men.adults = 2;
    place.pops[0].workers = 2;
    place.pops[0].dependents = 0;
    let adult = deaths::DeathPlans::index(population::Sex::Man, population::Stage::Adult);
    let disabled = deaths::DeathPlans::index(population::Sex::Man, population::Stage::Disabled);
    place.pops[0].cell_weights.grams = 800;
    let mut cells = std::array::from_fn(|_| disease::DiseaseCell::default());
    cells[adult] = disease::DiseaseCell::new(1, 1, 0);
    place.pops[0].disease_state.diseases.insert(
        "smallpox".into(),
        disease::DiseaseTrack {
            introduction_ppm: 0,
            cells,
        },
    );
    place.pops[0].disease_state.plague[adult] = disease::PlagueCell::new(2, 0, 0, 0);
    let mut memberships =
        std::array::from_fn(|_| population::Memberships::new(0, vec![vec![0, 0, 0, 0]]).unwrap());
    memberships[adult] = population::Memberships::new(2, vec![vec![2, 0, 0, 0]]).unwrap();
    place.pops[0].condition_states =
        Some(conditions::ConditionStates::new(vec!["pku_mark".into()], memberships).unwrap());
    let building = add_building(&rules, &mut place, "farm", 1);
    place.buildings[building].method_levels = vec![1, 0, 0, 0];
    let employment = Employment {
        workers: 2,
        jobs: BTreeMap::from([("peasant_labour".into(), 2)]),
        sex_jobs: BTreeMap::from([("peasant_labour".into(), SexCounts { men: 2, women: 0 })]),
        labour: BTreeMap::new(),
    };
    place.buildings[building].employment[0] = employment.clone();
    place.pops[0].employment[building] = employment;
    let named = population::Population::default();
    place_disability::move_adult(
        &rules,
        &mut place,
        0,
        &named,
        population::Sex::Man,
        Some(place_deaths::CausePool::Disease("smallpox", 1)),
    )
    .unwrap();
    assert_eq!((place.pops[0].workers, place.pops[0].dependents), (1, 1));
    assert_eq!(
        place.pops[0].disease_state.diseases["smallpox"].cells[disabled].infected,
        1
    );
    assert_eq!(place.pops[0].disease_state.plague[disabled].susceptible, 1);
    // A disability changes neither the pop's body nor its stores (CK-538 rule 11).
    assert_eq!(place.pops[0].cell_weights.grams, 800);
    assert_eq!(place.buildings[building].employment[0].workers, 1);
    assert_eq!(
        place.pops[0].employment[building],
        place.buildings[building].employment[0]
    );
    let before = place.clone();
    assert!(
        place_disability::move_adult(
            &rules,
            &mut place,
            0,
            &named,
            population::Sex::Man,
            Some(place_deaths::CausePool::Disease("smallpox", 1))
        )
        .is_err()
    );
    assert_eq!(place, before);
    let jobs = place_ageing::rosters(&rules, &place, 0).unwrap();
    assert!(place.pops[0].employment_allocations[0].reconcile(&jobs[0]));
    let carry = place.pops[0].employment_allocations[0].clone();
    let job = population::EmploymentChoice::Job {
        building: u32::try_from(building).unwrap(),
        job: "peasant_labour".into(),
    };
    place_disability::move_adult_from_job(
        &rules,
        &mut place,
        0,
        &named,
        population::Sex::Man,
        &job,
    )
    .unwrap();
    assert_eq!(place.pops[0].employment_allocations[0], carry);
    assert_eq!((place.pops[0].workers, place.pops[0].dependents), (0, 2));
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "The case checks named, repeated, PKU, and rejected selections."
)]
fn child_disability_marks_only_anonymous_people_and_preserves_memberships() {
    let rules = herd_rules();
    let mut place = place(&rules, 1);
    place.pops[0].cells = population::Population::default();
    place.pops[0].cells.women.children = 2;
    place.pops[0].workers = 0;
    place.pops[0].dependents = 2;
    let cell = deaths::DeathPlans::index(population::Sex::Woman, population::Stage::Child);
    let mut cells = std::array::from_fn(|_| disease::DiseaseCell::default());
    cells[cell] = disease::DiseaseCell::new(0, 0, 1);
    place.pops[0].disease_state.diseases.insert(
        "smallpox".into(),
        disease::DiseaseTrack {
            introduction_ppm: 0,
            cells,
        },
    );
    place.pops[0].disease_state.plague[cell] = disease::PlagueCell::new(1, 0, 0, 0);
    let mut memberships =
        std::array::from_fn(|_| population::Memberships::new(0, vec![vec![0, 0, 0, 0]]).unwrap());
    memberships[cell] = population::Memberships::new(1, vec![vec![1, 0, 0, 0]]).unwrap();
    place.pops[0].condition_states =
        Some(conditions::ConditionStates::new(vec!["pku_mark".into()], memberships).unwrap());
    let mut named = population::Population::default();
    named.women.children = 1;
    place_disability::mark_child(
        &mut place,
        0,
        &named,
        population::Sex::Woman,
        population::Stage::Child,
        Some(place_deaths::CausePool::Disease("smallpox", 2)),
    )
    .unwrap();
    assert_eq!(
        (
            place.pops[0].cells.women.children,
            place.pops[0].cells.women.marked_children
        ),
        (2, 1)
    );
    assert_eq!(
        place.pops[0].disease_state.diseases["smallpox"].cells[cell].immune,
        1
    );
    assert_eq!(
        place.pops[0]
            .condition_states
            .as_ref()
            .unwrap()
            .cell(cell)
            .unwrap()
            .states()
            .next()
            .unwrap(),
        &[0, 1, 0, 0]
    );
    place_disability::mark_child(
        &mut place,
        0,
        &named,
        population::Sex::Woman,
        population::Stage::Child,
        Some(place_deaths::CausePool::Disease("smallpox", 2)),
    )
    .unwrap();
    assert_eq!(place.pops[0].cells.women.marked_children, 1);
    let mut pku_place = place.clone();
    let mut pku_states =
        std::array::from_fn(|_| population::Memberships::new(0, vec![vec![0, 0, 0, 0]]).unwrap());
    pku_states[cell] = population::Memberships::new(1, vec![vec![0, 0, 1, 0]]).unwrap();
    pku_place.pops[0].condition_states =
        Some(conditions::ConditionStates::new(vec!["pku_mark".into()], pku_states).unwrap());
    place_disability::mark_child(
        &mut pku_place,
        0,
        &named,
        population::Sex::Woman,
        population::Stage::Child,
        Some(place_deaths::CausePool::Disease("smallpox", 2)),
    )
    .unwrap();
    assert_eq!(pku_place.pops[0].cells.women.marked_children, 1);
    assert_eq!(
        pku_place.pops[0]
            .condition_states
            .as_ref()
            .unwrap()
            .cell(cell)
            .unwrap()
            .states()
            .next()
            .unwrap(),
        &[0, 0, 1, 0]
    );
    let before = place.clone();
    assert!(
        place_disability::mark_child(
            &mut place,
            0,
            &named,
            population::Sex::Woman,
            population::Stage::Child,
            Some(place_deaths::CausePool::Disease("smallpox", 1))
        )
        .is_err()
    );
    assert_eq!(place, before);
}

#[test]
fn daily_disease_commit_splits_disabled_survivors_before_recovery() {
    let mut rules = demography_fixture_rules();
    rules.diseases =
        disease_data::Diseases::parse(include_str!("../../../../assets/game/diseases.toml"))
            .unwrap();
    rules.diseases.disease.retain(|row| row.id == "leprosy");
    let row = &mut rules.diseases.disease[0];
    row.duration_days_milli = 1000;
    row.fatal_pm = [0; 4];
    row.disability_pm = 500;
    let mut place = place(&rules, 1);
    place.pops[0].cells = population::Population::default();
    place.pops[0].cells.men.adults = 10;
    place.pops[0].workers = 10;
    place.pops[0].dependents = 0;
    let adult = deaths::DeathPlans::index(population::Sex::Man, population::Stage::Adult);
    let disabled = deaths::DeathPlans::index(population::Sex::Man, population::Stage::Disabled);
    let mut cells = std::array::from_fn(|_| disease::DiseaseCell::default());
    cells[adult] = disease::DiseaseCell::new(0, 10, 0);
    place.pops[0].disease_state.diseases.insert(
        "leprosy".into(),
        disease::DiseaseTrack {
            introduction_ppm: 0,
            cells,
        },
    );
    place.pops[0].disease_state.plague[adult] = disease::PlagueCell::new(10, 0, 0, 0);
    let mut memberships =
        std::array::from_fn(|_| population::Memberships::new(0, vec![vec![0, 0, 0, 0]]).unwrap());
    memberships[adult] = population::Memberships::new(10, vec![vec![10, 0, 0, 0]]).unwrap();
    place.pops[0].condition_states =
        Some(conditions::ConditionStates::new(vec!["pku_mark".into()], memberships).unwrap());
    let building = add_building(&rules, &mut place, "farm", 1);
    place.buildings[building].method_levels = vec![1, 0, 0, 0];
    let employment = Employment {
        workers: 10,
        jobs: BTreeMap::from([("peasant_labour".into(), 10)]),
        sex_jobs: BTreeMap::from([("peasant_labour".into(), SexCounts { men: 10, women: 0 })]),
        labour: BTreeMap::new(),
    };
    place.buildings[building].employment[0] = employment.clone();
    place.pops[0].employment[building] = employment;
    let named = population::Population::default();
    let plans =
        place_disease::apply(&rules, &mut place, &[named], 1, &[1000], &BTreeMap::new()).unwrap();
    assert_eq!(
        plans.iter().find(|plan| plan.cell == adult).unwrap().deaths,
        ck_sim::exact_ratio::ExactRatio::ZERO
    );
    assert_eq!((place.pops[0].workers, place.pops[0].dependents), (5, 5));
    assert_eq!(
        place.pops[0].disease_state.diseases["leprosy"].cells[adult].susceptible,
        5
    );
    assert_eq!(
        place.pops[0].disease_state.diseases["leprosy"].cells[disabled].susceptible,
        5
    );
    assert_eq!(
        place.pops[0].disease_state.diseases["leprosy"].cells[disabled].infected,
        0
    );
    assert_eq!(place.buildings[building].employment[0].workers, 5);
}

#[test]
fn daily_disease_commit_updates_introduction_from_whole_infections_and_rolls_back() {
    let mut rules = herd_rules();
    rules.diseases =
        disease_data::Diseases::parse(include_str!("../../../../assets/game/diseases.toml"))
            .unwrap();
    rules.diseases.disease.retain(|row| row.id == "pneumonia");
    let mut place = place(&rules, 1);
    place.pops[0].cells = population::Population::default();
    place.pops[0].cells.men.adults = 100;
    place.pops[0].workers = 100;
    place.pops[0].dependents = 0;
    let cell = deaths::DeathPlans::index(population::Sex::Man, population::Stage::Adult);
    let mut cells = std::array::from_fn(|_| disease::DiseaseCell::default());
    cells[cell] = disease::DiseaseCell::new(90, 10, 0);
    place.pops[0].disease_state.diseases.insert(
        "pneumonia".into(),
        disease::DiseaseTrack {
            introduction_ppm: 0,
            cells,
        },
    );
    place.pops[0].cold_state.cold_day = ck_sim::exact_ratio::ExactRatio::from_signed(1, 2);
    let named = population::Population::default();
    let before = place.clone();
    assert!(
        place_disease::apply(
            &rules,
            &mut place,
            std::slice::from_ref(&named),
            1,
            &[],
            &BTreeMap::new()
        )
        .is_err()
    );
    assert_eq!(place, before);
    place_disease::apply(&rules, &mut place, &[named], 1, &[1000], &BTreeMap::new()).unwrap();
    let track = &place.pops[0].disease_state.diseases["pneumonia"];
    assert_eq!(
        (track.cells[cell].susceptible, track.cells[cell].infected),
        (89, 11)
    );
    assert_eq!(track.introduction_ppm, 20_000);
    assert_eq!(
        place.pops[0].cold_state.cold_day,
        ck_sim::exact_ratio::ExactRatio::ZERO
    );
}

#[test]
fn daily_plague_commit_splits_whole_bubonic_survivors() {
    let mut rules = herd_rules();
    rules.diseases =
        disease_data::Diseases::parse(include_str!("../../../../assets/game/diseases.toml"))
            .unwrap();
    rules
        .diseases
        .disease
        .retain(|row| row.id.starts_with("plague_"));
    rules.diseases.disease[0].duration_days_milli = 1000;
    rules.diseases.disease[0].fatal_pm = [0; 4];
    let mut place = place(&rules, 1);
    place.pops[0].cells = population::Population::default();
    place.pops[0].cells.men.adults = 10;
    place.pops[0].workers = 10;
    place.pops[0].dependents = 0;
    let cell = deaths::DeathPlans::index(population::Sex::Man, population::Stage::Adult);
    place.pops[0].disease_state.plague[cell] = disease::PlagueCell::new(0, 10, 0, 0);
    place_disease::apply(
        &rules,
        &mut place,
        &[population::Population::default()],
        1,
        &[1000],
        &BTreeMap::new(),
    )
    .unwrap();
    let plague = &place.pops[0].disease_state.plague[cell];
    assert_eq!((plague.bubonic, plague.pneumonic, plague.immune), (0, 1, 9));
}

#[test]
fn daily_disease_commit_marks_distinct_child_survivors_and_keeps_named_child() {
    let mut rules = herd_rules();
    rules.diseases =
        disease_data::Diseases::parse(include_str!("../../../../assets/game/diseases.toml"))
            .unwrap();
    rules.diseases.disease.retain(|row| row.id == "smallpox");
    let row = &mut rules.diseases.disease[0];
    row.duration_days_milli = 1000;
    row.fatal_pm = [0; 4];
    row.disability_pm = 1000;
    let mut place = place(&rules, 1);
    place.pops[0].cells = population::Population::default();
    place.pops[0].cells.women.children = 3;
    place.pops[0].cells.women.marked_children = 1;
    place.pops[0].workers = 0;
    place.pops[0].dependents = 3;
    let cell = deaths::DeathPlans::index(population::Sex::Woman, population::Stage::Child);
    let mut cells = std::array::from_fn(|_| disease::DiseaseCell::default());
    cells[cell] = disease::DiseaseCell::new(0, 2, 0);
    place.pops[0].disease_state.diseases.insert(
        "smallpox".into(),
        disease::DiseaseTrack {
            introduction_ppm: 0,
            cells,
        },
    );
    place.pops[0].disease_state.plague[cell] = disease::PlagueCell::new(2, 0, 0, 0);
    let mut memberships =
        std::array::from_fn(|_| population::Memberships::new(0, vec![vec![0, 0, 0, 0]]).unwrap());
    memberships[cell] = population::Memberships::new(2, vec![vec![1, 1, 0, 0]]).unwrap();
    place.pops[0].condition_states =
        Some(conditions::ConditionStates::new(vec!["pku_mark".into()], memberships).unwrap());
    let mut named = population::Population::default();
    named.women.children = 1;
    place_disease::apply(&rules, &mut place, &[named], 1, &[1000], &BTreeMap::new()).unwrap();
    assert_eq!(
        (
            place.pops[0].cells.women.children,
            place.pops[0].cells.women.marked_children
        ),
        (3, 2)
    );
    let disease = &place.pops[0].disease_state.diseases["smallpox"].cells[cell];
    assert_eq!((disease.infected, disease.immune), (0, 2));
}

#[test]
fn two_diseases_cannot_disable_the_same_person_twice() {
    let mut rules = herd_rules();
    rules.diseases =
        disease_data::Diseases::parse(include_str!("../../../../assets/game/diseases.toml"))
            .unwrap();
    rules
        .diseases
        .disease
        .retain(|row| row.id == "smallpox" || row.id == "measles");
    for row in &mut rules.diseases.disease {
        row.duration_days_milli = 1000;
        row.fatal_pm = [0; 4];
        row.disability_pm = 1000;
    }
    let mut place = place(&rules, 1);
    place.pops[0].cells = population::Population::default();
    place.pops[0].cells.men.adults = 1;
    place.pops[0].workers = 1;
    place.pops[0].dependents = 0;
    let adult = deaths::DeathPlans::index(population::Sex::Man, population::Stage::Adult);
    let disabled = deaths::DeathPlans::index(population::Sex::Man, population::Stage::Disabled);
    for id in ["smallpox", "measles"] {
        let mut cells = std::array::from_fn(|_| disease::DiseaseCell::default());
        cells[adult] = disease::DiseaseCell::new(0, 1, 0);
        place.pops[0].disease_state.diseases.insert(
            id.into(),
            disease::DiseaseTrack {
                introduction_ppm: 0,
                cells,
            },
        );
    }
    place.pops[0].disease_state.plague[adult] = disease::PlagueCell::new(1, 0, 0, 0);
    let mut memberships =
        std::array::from_fn(|_| population::Memberships::new(0, vec![vec![0, 0, 0, 0]]).unwrap());
    memberships[adult] = population::Memberships::new(1, vec![vec![1, 0, 0, 0]]).unwrap();
    place.pops[0].condition_states =
        Some(conditions::ConditionStates::new(vec!["pku_mark".into()], memberships).unwrap());
    place_disease::apply(
        &rules,
        &mut place,
        &[population::Population::default()],
        1,
        &[1000],
        &BTreeMap::new(),
    )
    .unwrap();
    assert_eq!((place.pops[0].workers, place.pops[0].dependents), (0, 1));
    let first = &place.pops[0].disease_state.diseases["smallpox"].cells[disabled];
    let second = &place.pops[0].disease_state.diseases["measles"].cells[disabled];
    assert_eq!((first.infected, first.immune), (0, 1));
    assert_eq!((second.infected, second.immune), (1, 0));
}
