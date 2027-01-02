//! Planned and committed deaths in home cells and disease memberships.

use super::*;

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
