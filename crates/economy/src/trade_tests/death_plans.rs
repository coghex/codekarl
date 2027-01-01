//! Planned and committed deaths in home cells and disease memberships.

use super::*;

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "The complete event verifies both cause pools and rollback."
)]
fn death_removes_the_fixed_infected_person_and_all_other_memberships() {
    let rules = demography_fixture_rules();
    let mut place = place(&rules, 1);
    place.pops[0].cells = population::Population::default();
    place.pops[0].cells.men.adults = 2;
    place.pops[0].workers = 2;
    place.pops[0].dependents = 0;
    let cell = deaths::DeathPlans::index(population::Sex::Man, population::Stage::Adult);
    let mut cells = std::array::from_fn(|_| disease::DiseaseCell::default());
    cells[cell] = disease::DiseaseCell::new(1, 1, 0);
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
    memberships[cell] = population::Memberships::new(2, vec![vec![2, 0, 0, 0]]).unwrap();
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
    let before = place.clone();
    assert!(
        place_deaths::remove(
            &rules,
            &mut place,
            0,
            &named,
            population::Sex::Man,
            population::Stage::Adult,
            Some(place_deaths::CausePool::Disease("smallpox", 1))
        )
        .is_ok()
    );
    assert_eq!(place.pops[0].workers, 1);
    assert_eq!(place.pops[0].cells.men.adults, 1);
    let mut last = place.clone();
    let mut book = contracts::ContractBook::default();
    let pop_id = last.pops[0].id;
    let whole_before = last.pops[0].stock[good(&rules, "oats")];
    let oats = good(&rules, "oats");
    last.buildings[building].stock[oats] = 4;
    last.buildings[building]
        .condition
        .repair_reserve
        .entry(building_condition::RepairSource::Building)
        .or_default()
        .insert(
            u32::try_from(oats).unwrap(),
            building_condition::RepairReserveLot::new(3400, 0, 4).unwrap(),
        );
    place_deaths::remove_with_estates(
        &rules,
        &mut last,
        0,
        &named,
        population::Sex::Man,
        population::Stage::Adult,
        None,
        &mut book,
    )
    .unwrap();
    assert_eq!(last.pops[0].workers, 0);
    assert_eq!(last.pops[0].stock[oats], whole_before);
    assert!(book.estates.contains_key(&pop_id));
    let mut saved = fixtures::world(vec![last.clone()]);
    saved.contracts = book.clone();
    let loaded = EconomyState::from_bytes(&saved.to_bytes().unwrap()).unwrap();
    assert!(loaded.contracts.estates.contains_key(&pop_id));
    assert!(last.buildings[building].abandoned);
    assert!(
        !last.buildings[building]
            .condition
            .repair_reserve
            .contains_key(&building_condition::RepairSource::Building)
    );
    assert_eq!(last.buildings[building].stock[oats], 4);
    assert_eq!(
        place.buildings[building].employment[0].sex_jobs["peasant_labour"].men,
        1
    );
    assert_eq!(
        place.pops[0].employment[building],
        place.buildings[building].employment[0]
    );
    assert_eq!(
        place.pops[0].disease_state.diseases["smallpox"].cells[cell].infected,
        0
    );
    assert_eq!(place.pops[0].disease_state.plague[cell].susceptible, 1);
    let after = place.clone();
    assert!(
        place_deaths::remove(
            &rules,
            &mut place,
            0,
            &named,
            population::Sex::Man,
            population::Stage::Adult,
            Some(place_deaths::CausePool::Disease("smallpox", 1))
        )
        .is_err()
    );
    assert_eq!(place, after);
    assert_ne!(place, before);
    let mut genetic = before;
    let mut memberships =
        std::array::from_fn(|_| population::Memberships::new(0, vec![vec![0, 0, 0, 0]]).unwrap());
    memberships[cell] = population::Memberships::new(2, vec![vec![1, 0, 0, 1]]).unwrap();
    genetic.pops[0].condition_states =
        Some(conditions::ConditionStates::new(vec!["pku_mark".into()], memberships).unwrap());
    place_deaths::remove(
        &rules,
        &mut genetic,
        0,
        &named,
        population::Sex::Man,
        population::Stage::Adult,
        Some(place_deaths::CausePool::Condition("pku_mark", 3)),
    )
    .unwrap();
    assert_eq!(
        genetic.pops[0]
            .condition_states
            .as_ref()
            .unwrap()
            .cell(cell)
            .unwrap()
            .states()
            .next()
            .unwrap(),
        &[1, 0, 0, 0]
    );
    let mut accident = genetic.clone();
    let jobs = place_ageing::rosters(&rules, &accident, 0).unwrap();
    assert!(accident.pops[0].employment_allocations[0].reconcile(&jobs[0]));
    let allocation = accident.pops[0].employment_allocations[0].clone();
    let job = population::EmploymentChoice::Job {
        building: u32::try_from(building).unwrap(),
        job: "peasant_labour".into(),
    };
    place_deaths::remove_from_job(&rules, &mut accident, 0, &named, population::Sex::Man, &job)
        .unwrap();
    assert_eq!(accident.pops[0].employment_allocations[0], allocation);
    assert_eq!(accident.buildings[building].employment[0].workers, 0);
    let after = accident.clone();
    assert!(
        place_deaths::remove_from_job(&rules, &mut accident, 0, &named, population::Sex::Man, &job)
            .is_err()
    );
    assert_eq!(accident, after);
}

#[test]
// Replaces the removed monthly pending-death/floor witness: the named cell is
// excluded from each real removal and a second removal rolls back.
fn death_leaves_the_named_cell_and_removes_the_selected_childhood_mark() {
    let rules = herd_rules();
    let mut place = place(&rules, 1);
    place.pops[0].cells = population::Population::default();
    place.pops[0].cells.men.infants = 2;
    place.pops[0].cells.men.marked_infants = 1;
    place.pops[0].workers = 0;
    place.pops[0].dependents = 2;
    let cell = deaths::DeathPlans::index(population::Sex::Man, population::Stage::Infant);
    let mut cells = std::array::from_fn(|_| disease::DiseaseCell::default());
    cells[cell] = disease::DiseaseCell::new(1, 0, 0);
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
    memberships[cell] = population::Memberships::new(1, vec![vec![0, 1, 0, 0]]).unwrap();
    place.pops[0].condition_states =
        Some(conditions::ConditionStates::new(vec!["pku_mark".into()], memberships).unwrap());
    let mut named = population::Population::default();
    named.men.infants = 1;
    place_deaths::remove(
        &rules,
        &mut place,
        0,
        &named,
        population::Sex::Man,
        population::Stage::Infant,
        None,
    )
    .unwrap();
    assert_eq!(place.pops[0].cells, named);
    assert_eq!(place.pops[0].dependents, 1);
    let before = place.clone();
    assert!(
        place_deaths::remove(
            &rules,
            &mut place,
            0,
            &named,
            population::Sex::Man,
            population::Stage::Infant,
            None
        )
        .is_err()
    );
    assert_eq!(place, before);
}

#[test]
fn steady_death_expectations_use_anonymous_cells_and_cause_order() {
    let mut rules = herd_rules();
    rules.causes =
        deaths::Causes::parse(include_str!("../../../../assets/game/causes.toml")).unwrap();
    let mut place = place(&rules, 1);
    place.pops[0].cells = population::Population::default();
    place.pops[0].cells.men.elders = 11;
    place.pops[0].cells.women.children = 4;
    place.pops[0].workers = 0;
    place.pops[0].dependents = 15;
    place.pops[0].consumption.necessities_pm = 1000;
    place.pops[0].consumption.satisfaction = 0;
    let mut named = population::Population::default();
    named.men.elders = 1;
    named.women.children = 1;
    let plan = place_steady::expectations(&rules, &place, &[named.clone()]).unwrap();
    let age = rules
        .causes
        .cause
        .iter()
        .position(|c| c.id == "age")
        .unwrap();
    let accident = rules
        .causes
        .cause
        .iter()
        .position(|c| c.id == "accident")
        .unwrap();
    let cold = rules
        .causes
        .cause
        .iter()
        .position(|c| c.id == "cold")
        .unwrap();
    let elder = deaths::DeathPlans::index(population::Sex::Man, population::Stage::Elder);
    let child = deaths::DeathPlans::index(population::Sex::Woman, population::Stage::Child);
    assert_eq!(
        plan[0][elder][age],
        ck_sim::exact_ratio::ExactRatio::from_signed(30_000, 73)
    );
    assert_eq!(
        plan[0][child][accident],
        ck_sim::exact_ratio::ExactRatio::from_signed(360, 73)
    );
    assert_eq!(plan[0][elder][cold], ck_sim::exact_ratio::ExactRatio::ZERO);
    assert!(place_steady::expectations(&rules, &place, &[]).is_err());
    place.pops[0].cells.men.adults = 2;
    place.pops[0].workers = 2;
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
        conditions: herd_condition::Conditions::default(),
        hands: Some(Hands {
            pop: 0,
            count: 1,
            by_building: vec![],
            rows: vec![away::AwayRow {
                building: None,
                job: None,
                sex: population::Sex::Man,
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
    let plan = place_steady::expectations(&rules, &place, &[named]).unwrap();
    let adult = deaths::DeathPlans::index(population::Sex::Man, population::Stage::Adult);
    assert_eq!(
        plan[0][adult][accident],
        ck_sim::exact_ratio::ExactRatio::from_signed(60, 73)
    );
}

#[test]
fn condition_death_expectations_use_affected_cells_and_elder_rates() {
    let mut rules = herd_rules();
    rules.causes =
        deaths::Causes::parse(include_str!("../../../../assets/game/causes.toml")).unwrap();
    rules.diseases =
        disease_data::Diseases::parse(include_str!("../../../../assets/game/diseases.toml"))
            .unwrap();
    let mut place = place(&rules, 1);
    place.pops[0].cells = population::Population::default();
    place.pops[0].cells.men.elders = 10;
    place.pops[0].workers = 0;
    place.pops[0].dependents = 10;
    let elder = deaths::DeathPlans::index(population::Sex::Man, population::Stage::Elder);
    let mut memberships = std::array::from_fn(|_| {
        population::Memberships::new(0, vec![vec![0, 0], vec![0, 0], vec![0, 0], vec![0, 0, 0]])
            .unwrap()
    });
    memberships[elder] =
        population::Memberships::new(10, vec![vec![8, 2], vec![7, 3], vec![9, 1], vec![9, 0, 1]])
            .unwrap();
    place.pops[0].condition_states = Some(
        conditions::ConditionStates::new(
            vec![
                "bleeder".into(),
                "cancer".into(),
                "cystic_fibrosis".into(),
                "haemochromatosis".into(),
            ],
            memberships,
        )
        .unwrap(),
    );
    let result =
        place_steady::expectations(&rules, &place, &[population::Population::default()]).unwrap();
    for (id, expected) in [
        ("haemophilia", 16_000),
        ("cancer", 300_000),
        ("cystic_fibrosis", 60_000),
        ("haemochromatosis", 20_000),
    ] {
        let cause = rules.causes.cause.iter().position(|c| c.id == id).unwrap();
        assert_eq!(
            result[0][elder][cause],
            ck_sim::exact_ratio::ExactRatio::from_signed(i128::from(expected), 73)
        );
    }
    place.pops[0].cells.men.elders = 9;
    assert!(
        place_steady::expectations(&rules, &place, &[population::Population::default()]).is_err()
    );
}

#[test]
fn noon_death_plans_use_live_home_pools_and_snapshot_disease_deaths() {
    use ck_sim::exact_ratio::ExactRatio;
    use population::{Population, Sex, Stage};
    let mut rules = herd_rules();
    rules.causes =
        deaths::Causes::parse(include_str!("../../../../assets/game/causes.toml")).unwrap();
    let mut place = place(&rules, 1);
    place.pops[0].cells = Population::default();
    place.pops[0].cells.men.elders = 10;
    place.pops[0].workers = 0;
    place.pops[0].dependents = 10;
    let cell = deaths::DeathPlans::index(Sex::Man, Stage::Elder);
    let mut named = Population::default();
    named.men.elders = 1;
    let mut cells = std::array::from_fn(|_| disease::DiseaseCell::default());
    cells[cell] = disease::DiseaseCell::new(6, 3, 0);
    place.pops[0].disease_state.diseases.insert(
        "pneumonia".into(),
        disease::DiseaseTrack {
            introduction_ppm: 0,
            cells,
        },
    );
    place.pops[0].disease_state.plague[cell] = disease::PlagueCell::new(8, 1, 0, 0);
    let mut memberships =
        std::array::from_fn(|_| population::Memberships::new(0, vec![vec![0, 0, 0, 0]]).unwrap());
    memberships[cell] = population::Memberships::new(9, vec![vec![7, 0, 0, 2]]).unwrap();
    place.pops[0].condition_states =
        Some(conditions::ConditionStates::new(vec!["pku_mark".into()], memberships).unwrap());
    let index = |id: &str| rules.causes.cause.iter().position(|c| c.id == id).unwrap();
    let eligible =
        place_death_plan::eligible_counts(&rules, &place, 0, &named, Sex::Man, Stage::Elder)
            .unwrap();
    assert_eq!(eligible[index("age")], 9);
    assert_eq!(eligible[index("pneumonia")], 3);
    assert_eq!(eligible[index("plague_bubonic")], 1);
    assert_eq!(eligible[index("phenylketonuria")], 2);
    let zero = ExactRatio::ZERO;
    let disease = place_disease::CellPlan {
        pop: 0,
        cell,
        disease: "pneumonia".into(),
        flows: disease::DailyFlows {
            infections: zero.clone(),
            recoveries: zero.clone(),
            waning: zero.clone(),
            immunity: false,
        },
        deaths: ExactRatio::from(2),
    };
    place_death_plan::plan(&rules, &mut place, &[named.clone()], &[disease]).unwrap();
    let before = place.clone();
    assert!(place_death_plan::plan(&rules, &mut place, &[named.clone()], &[]).is_err());
    assert_eq!(place, before);
    for plan in place.pops[0].death_plans.cells.iter_mut().flatten() {
        for _ in 0..24 {
            assert!(plan.hour(&rules.causes, index("cold"), &zero));
        }
    }
    let plan = place.pops[0].death_plans.cells[cell].as_mut().unwrap();
    let allowed: Vec<_> = eligible.iter().map(|n| *n > 0).collect();
    assert_eq!(plan.take(&rules.causes, &allowed), Some(index("pneumonia")));
    place_death_plan::plan(&rules, &mut place, &[named], &[]).unwrap();
}

#[test]
fn plan_rolls_back_first_pop_when_second_pop_has_unfinished_plan() {
    use ck_sim::exact_ratio::ExactRatio;
    use population::{Population, Sex, Stage};
    let mut rules = herd_rules();
    rules.causes =
        deaths::Causes::parse(include_str!("../../../../assets/game/causes.toml")).unwrap();
    let index = |id: &str| rules.causes.cause.iter().position(|c| c.id == id).unwrap();
    let mut place = place(&rules, 2);
    let cell = deaths::DeathPlans::index(Sex::Man, Stage::Elder);
    for pop in &mut place.pops {
        pop.cells = Population::default();
        pop.cells.men.elders = 5;
        pop.workers = 0;
        pop.dependents = 5;
        pop.condition_states = None;
        pop.disease_state = disease::DiseaseStates::default();
        pop.disease_state.plague[cell] = disease::PlagueCell::new(5, 0, 0, 0);
    }
    let named = vec![Population::default(), Population::default()];
    let zero = ExactRatio::ZERO;
    place_death_plan::plan(&rules, &mut place, &named, &[]).unwrap();
    // Finish pop 0's prior plan completely, leaving pop 1's prior plan unfinished.
    assert!(place.pops[0].death_plans.cells[cell].is_some());
    assert!(place.pops[1].death_plans.cells[cell].is_some());
    for plan in place.pops[0].death_plans.cells.iter_mut().flatten() {
        for _ in 0..24 {
            assert!(plan.hour(&rules.causes, index("cold"), &zero));
        }
    }
    let before = place.clone();
    assert!(place_death_plan::plan(&rules, &mut place, &named, &[]).is_err());
    assert_eq!(place, before);
}

#[test]
fn hourly_deaths_take_the_live_infected_pool_and_count_once() {
    use ck_sim::exact_ratio::ExactRatio;
    use population::{Population, Sex, Stage};
    let mut rules = herd_rules();
    rules.causes =
        deaths::Causes::parse(include_str!("../../../../assets/game/causes.toml")).unwrap();
    let mut place = place(&rules, 1);
    place.pops[0].cells = Population::default();
    place.pops[0].cells.men.adults = 2;
    place.pops[0].workers = 2;
    place.pops[0].dependents = 0;
    let cell = deaths::DeathPlans::index(Sex::Man, Stage::Adult);
    let mut cells = std::array::from_fn(|_| disease::DiseaseCell::default());
    cells[cell] = disease::DiseaseCell::new(1, 1, 0);
    place.pops[0].disease_state.diseases.insert(
        "smallpox".into(),
        disease::DiseaseTrack {
            introduction_ppm: 0,
            cells,
        },
    );
    place.pops[0].disease_state.plague[cell] = disease::PlagueCell::new(2, 0, 0, 0);
    let mut members =
        std::array::from_fn(|_| population::Memberships::new(0, vec![vec![0, 0, 0, 0]]).unwrap());
    members[cell] = population::Memberships::new(2, vec![vec![2, 0, 0, 0]]).unwrap();
    place.pops[0].condition_states =
        Some(conditions::ConditionStates::new(vec!["pku_mark".into()], members).unwrap());
    let named = Population::default();
    let zero = ExactRatio::ZERO;
    let disease = place_disease::CellPlan {
        pop: 0,
        cell,
        disease: "smallpox".into(),
        flows: disease::DailyFlows {
            infections: zero.clone(),
            recoveries: zero.clone(),
            waning: zero.clone(),
            immunity: true,
        },
        deaths: ExactRatio::ONE,
    };
    place_death_plan::plan(&rules, &mut place, std::slice::from_ref(&named), &[disease]).unwrap();
    let cold = [std::array::from_fn(|_| zero.clone())];
    for _ in 0..24 {
        place_death_plan::hour(&rules, &mut place, std::slice::from_ref(&named), &cold).unwrap();
    }
    assert_eq!(place.pops[0].cells.men.adults, 1);
    assert_eq!(
        place.pops[0].disease_state.diseases["smallpox"].cells[cell].infected,
        0
    );
    assert_eq!(place.pops[0].demography.current.deaths["smallpox"].men, 1);
    assert_eq!(place.pops[0].counters.current.deaths, 1);
    assert_eq!(place.counters.current.deaths, 1);
    let before = place.clone();
    assert!(place_death_plan::hour(&rules, &mut place, &[named], &cold).is_err());
    assert_eq!(place, before);
}
