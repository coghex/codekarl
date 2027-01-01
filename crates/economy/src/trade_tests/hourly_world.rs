//! Hourly world transactions for cold, deaths, and work accidents.

use super::*;

#[test]
fn opening_cold_hour_preserves_first_morning_and_cover() {
    use population::Population;
    let mut rules = herd_rules();
    rules.causes =
        deaths::Causes::parse(include_str!("../../../../assets/game/causes.toml")).unwrap();
    let mut cold = place(&rules, 1);
    cold.pops[0].cells = Population::default();
    cold.pops[0].cells.men.elders = 1;
    cold.pops[0].workers = 0;
    cold.pops[0].dependents = 1;
    cold.pops[0].disease_state.plague[8] = disease::PlagueCell::new(1, 0, 0, 0);
    let mut warm = cold.clone();
    warm.pops[0].cold_state.cover_pm = 1000;
    place_death_plan::opening(&rules, &mut cold, 0).unwrap();
    place_death_plan::opening(&rules, &mut warm, 0).unwrap();
    let named = [Population::default()];
    for _ in 0..12 {
        place_death_plan::hour_at_temperature(&rules, &mut cold, &named, -100).unwrap();
        place_death_plan::hour_at_temperature(&rules, &mut warm, &named, -100).unwrap();
    }
    assert!(cold.pops[0].cold_state.cold_day > warm.pops[0].cold_state.cold_day);
    assert!(warm.pops[0].cold_state.cold_day > ck_sim::exact_ratio::ExactRatio::ZERO);
    place_death_plan::plan(&rules, &mut cold, &named, &[]).unwrap();
    place_death_plan::plan(&rules, &mut warm, &named, &[]).unwrap();
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "The roster fixture checks both outcomes and away workers."
)]
fn hourly_work_accidents_select_distinct_rostered_workers() {
    use population::{Population, Sex, Stage};
    let mut rules = demography_fixture_rules();
    rules.causes =
        deaths::Causes::parse(include_str!("../../../../assets/game/causes.toml")).unwrap();
    for row in &mut rules.causes.work_risk {
        if row.job == "peasant_labour" {
            row.death_ppm_year = [u32::MAX; 2];
            row.injury_ppm_year = [0; 2];
        }
    }
    let mut place = place(&rules, 1);
    place.pops[0].cells = Population::default();
    place.pops[0].cells.men.adults = 2;
    place.pops[0].workers = 2;
    place.pops[0].dependents = 0;
    let cell = deaths::DeathPlans::index(Sex::Man, Stage::Adult);
    let mut cells = std::array::from_fn(|_| disease::DiseaseCell::default());
    cells[cell] = disease::DiseaseCell::new(2, 0, 0);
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
    let named = [Population::default()];
    let at = |hour| {
        GameTime::from_date(Date {
            year: 768,
            month: 1,
            day: 1,
            hour,
        })
        .unwrap()
    };
    let mut night = place.clone();
    place_accidents::hour(&rules, &mut night, &named, 42, at(5)).unwrap();
    assert_eq!(night, place);
    let mut away = place.clone();
    away.pops[0]
        .disease_state
        .diseases
        .get_mut("smallpox")
        .unwrap()
        .cells[cell] = disease::DiseaseCell::new(1, 0, 0);
    away.pops[0].disease_state.plague[cell] = disease::PlagueCell::new(1, 0, 0, 0);
    let mut home =
        std::array::from_fn(|_| population::Memberships::new(0, vec![vec![0, 0, 0, 0]]).unwrap());
    home[cell] = population::Memberships::new(1, vec![vec![1, 0, 0, 0]]).unwrap();
    away.pops[0].condition_states =
        Some(conditions::ConditionStates::new(vec!["pku_mark".into()], home).unwrap());
    away.trade.jobs.push(Job {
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
                building: Some(u32::try_from(building).unwrap()),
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
    place_accidents::hour(&rules, &mut away, &named, 42, at(6)).unwrap();
    assert_eq!(away.pops[0].cells.men.adults, 1);
    assert_eq!(away.trade.jobs[0].hands.as_ref().unwrap().count, 1);
    assert_eq!(away.buildings[building].employment[0].workers, 1);
    let mut repeat = place.clone();
    place_accidents::hour(&rules, &mut repeat, &named, 42, at(6)).unwrap();
    let mut killed = place.clone();
    place_accidents::hour(&rules, &mut killed, &named, 42, at(6)).unwrap();
    assert_eq!(killed, repeat);
    let deaths = 2 - killed.pops[0].cells.men.adults;
    assert!((1..=2).contains(&deaths));
    assert_eq!(killed.pops[0].demography.current.deaths["work"].men, deaths);
    assert_eq!(killed.pops[0].counters.current.deaths, deaths);
    assert_eq!(killed.buildings[building].employment[0].workers, 2 - deaths);
    let mut keeper = place.clone();
    keeper.buildings[building].employment[0] = Employment::default();
    keeper.pops[0].employment[building] = Employment::default();
    let storehouse = add_building(&rules, &mut keeper, "storehouse", 1);
    let keepers = Employment {
        workers: 2,
        jobs: BTreeMap::from([("keepers".into(), 2)]),
        sex_jobs: BTreeMap::from([("keepers".into(), SexCounts { men: 2, women: 0 })]),
        labour: BTreeMap::new(),
    };
    keeper.buildings[storehouse].employment[0] = keepers.clone();
    keeper.pops[0].employment[storehouse] = keepers;
    for row in &mut rules.causes.work_risk {
        if row.job == "keepers" {
            row.death_ppm_year = [u32::MAX; 2];
            row.injury_ppm_year = [0; 2];
        }
    }
    place_accidents::hour(&rules, &mut keeper, &named, 42, at(6)).unwrap();
    assert!(keeper.pops[0].cells.men.adults < 2);
    assert_eq!(
        keeper.buildings[storehouse].employment[0].workers,
        keeper.pops[0].cells.men.adults
    );
    for row in &mut rules.causes.work_risk {
        if row.job == "peasant_labour" {
            row.injury_ppm_year = [u32::MAX; 2];
            row.death_ppm_year = [0; 2];
        }
    }
    place_accidents::hour(&rules, &mut place, &named, 42, at(6)).unwrap();
    assert_eq!(place.pops[0].cells.men.disabled, deaths);
    assert_eq!(place.pops[0].cells.men.adults, 2 - deaths);
    assert_eq!(place.buildings[building].employment[0].workers, 2 - deaths);
}

#[test]
fn hourly_world_transaction_matches_atomic_place_phases_and_rolls_back() {
    let mut rules = herd_rules();
    rules.causes =
        deaths::Causes::parse(include_str!("../../../../assets/game/causes.toml")).unwrap();
    let mut initial = place(&rules, 1);
    initial.pops[0].cells = population::Population::default();
    initial.pops[0].cells.men.elders = 1;
    initial.pops[0].workers = 0;
    initial.pops[0].dependents = 1;
    initial.pops[0].disease_state.plague[8] = disease::PlagueCell::new(1, 0, 0, 0);
    place_death_plan::opening(&rules, &mut initial, 0).unwrap();
    let named = vec![population::Population::default()];
    let when = GameTime::from_date(at(1, 0)).unwrap();
    let mut expected = initial.clone();
    expected.now = when;
    expected.security.violence.prepare_month(768, 3);
    expected.pops[0].demography.prepare_month(768, 3);
    place_accidents::hour(&rules, &mut expected, &named, 42, when).unwrap();
    place_deliveries::hour(&rules, &mut expected, &named).unwrap();
    place_death_plan::hour_at_temperature(&rules, &mut expected, &named, -100).unwrap();
    let mut world = state_of(initial.clone());
    let census_by_place = BTreeMap::from([(initial.id.clone(), named)]);
    let temperatures = BTreeMap::from([(initial.id.clone(), -100)]);
    let inputs = place_hour::Inputs {
        quality: &BTreeMap::new(),
        named: &census_by_place,
        temperature: &temperatures,
        seed: 42,
        when,
    };
    place_hour::apply(&rules, &mut world, &inputs).unwrap();
    assert_eq!(world.places[0], expected);

    let mut second = initial.clone();
    second.id = "missing".into();
    let mut world = state_of(initial);
    world.places.push(second);
    let before = world.clone();
    assert!(place_hour::apply(&rules, &mut world, &inputs).is_err());
    assert_eq!(world, before);
}

#[test]
fn hourly_world_preserves_cold_state_for_empty_and_populated_pops() {
    let mut rules = herd_rules();
    rules.causes =
        deaths::Causes::parse(include_str!("../../../../assets/game/causes.toml")).unwrap();
    let mut initial = place(&rules, 2);
    for pop in &mut initial.pops {
        pop.cells = population::Population::default();
        pop.workers = 0;
        pop.dependents = 0;
    }
    initial.pops[0].cells.men.elders = 1;
    initial.pops[0].dependents = 1;
    initial.pops[0].cold_state.cover_pm = 1000;
    initial.pops[0].disease_state.plague[8] = disease::PlagueCell::new(1, 0, 0, 0);
    place_death_plan::opening(&rules, &mut initial, 0).unwrap();
    let named = vec![population::Population::default(); 2];
    let when = GameTime::from_date(at(1, 0)).unwrap();
    let mut expected = initial.clone();
    expected.now = when;
    expected.security.violence.prepare_month(768, 3);
    for pop in &mut expected.pops {
        pop.demography.prepare_month(768, 3);
    }
    place_accidents::hour(&rules, &mut expected, &named, 42, when).unwrap();
    place_deliveries::hour(&rules, &mut expected, &named).unwrap();
    place_death_plan::hour_at_temperature(&rules, &mut expected, &named, -100).unwrap();
    let mut world = state_of(initial.clone());
    let census = BTreeMap::from([(initial.id.clone(), named)]);
    let temperatures = BTreeMap::from([(initial.id.clone(), -100)]);
    place_hour::apply(
        &rules,
        &mut world,
        &place_hour::Inputs {
            quality: &BTreeMap::new(),
            named: &census,
            temperature: &temperatures,
            seed: 42,
            when,
        },
    )
    .unwrap();
    assert_eq!(world.places[0], expected);
    assert!(world.places[0].pops[1].cold_state.cold_day > ck_sim::exact_ratio::ExactRatio::ZERO);
}

#[test]
fn hourly_world_transaction_matches_place_phases_when_a_death_is_due() {
    let mut rules = herd_rules();
    rules.causes =
        deaths::Causes::parse(include_str!("../../../../assets/game/causes.toml")).unwrap();
    let mut initial = place(&rules, 1);
    initial.pops[0].cells = population::Population::default();
    initial.pops[0].cells.men.elders = 1;
    initial.pops[0].workers = 0;
    initial.pops[0].dependents = 1;
    initial.pops[0].disease_state.plague[8] = disease::PlagueCell::new(1, 0, 0, 0);
    let mut disease_cells = std::array::from_fn(|_| disease::DiseaseCell::default());
    disease_cells[8] = disease::DiseaseCell::new(1, 0, 0);
    initial.pops[0].disease_state.diseases.insert(
        "smallpox".into(),
        disease::DiseaseTrack {
            introduction_ppm: 0,
            cells: disease_cells,
        },
    );
    let mut memberships =
        std::array::from_fn(|_| population::Memberships::new(0, vec![vec![0, 0, 0, 0]]).unwrap());
    memberships[8] = population::Memberships::new(1, vec![vec![1, 0, 0, 0]]).unwrap();
    initial.pops[0].condition_states =
        Some(conditions::ConditionStates::new(vec!["pku_mark".into()], memberships).unwrap());
    place_death_plan::opening(&rules, &mut initial, 12).unwrap();
    let mut expected_deaths = vec![ck_sim::exact_ratio::ExactRatio::ZERO; rules.causes.cause.len()];
    expected_deaths[0] = ck_sim::exact_ratio::ExactRatio::from(30_000_000);
    initial.pops[0].death_plans.cells[8] = Some(
        deaths::DayPlan::new(
            deaths::Ledger::new(rules.causes.cause.len()),
            expected_deaths,
            &rules.causes,
        )
        .unwrap(),
    );
    let named = vec![population::Population::default()];
    let when = GameTime::from_date(at(1, 12)).unwrap();
    let mut expected = initial.clone();
    expected.now = when;
    expected.security.violence.prepare_month(768, 3);
    expected.pops[0].demography.prepare_month(768, 3);
    place_accidents::hour(&rules, &mut expected, &named, 42, when).unwrap();
    place_deliveries::hour(&rules, &mut expected, &named).unwrap();
    place_death_plan::hour_at_temperature(&rules, &mut expected, &named, 140).unwrap();
    assert_eq!(expected.pops[0].dependents, 0);
    let census = BTreeMap::from([(initial.id.clone(), named)]);
    let temperatures = BTreeMap::from([(initial.id.clone(), 140)]);
    let mut world = state_of(initial);
    place_hour::apply(
        &rules,
        &mut world,
        &place_hour::Inputs {
            quality: &BTreeMap::new(),
            named: &census,
            temperature: &temperatures,
            seed: 42,
            when,
        },
    )
    .unwrap();
    assert_eq!(world.places[0], expected);
}

#[test]
fn ck457_a_three_am_death_on_the_first_belongs_to_the_new_month_after_reload() {
    let mut rules = herd_rules();
    rules.causes =
        deaths::Causes::parse(include_str!("../../../../assets/game/causes.toml")).unwrap();
    rules.causes.cause[0].hours = vec![0; 24];
    rules.causes.cause[0].hours[3] = 1;
    let mut initial = place(&rules, 1);
    let pop = &mut initial.pops[0];
    pop.cells = population::Population::default();
    pop.cells.men.elders = 1;
    pop.workers = 0;
    pop.dependents = 1;
    pop.disease_state.plague[8] = disease::PlagueCell::new(1, 0, 0, 0);
    let mut disease_cells = std::array::from_fn(|_| disease::DiseaseCell::default());
    disease_cells[8] = disease::DiseaseCell::new(1, 0, 0);
    pop.disease_state.diseases.insert(
        "smallpox".into(),
        disease::DiseaseTrack {
            introduction_ppm: 0,
            cells: disease_cells,
        },
    );
    let mut memberships =
        std::array::from_fn(|_| population::Memberships::new(0, vec![vec![0, 0, 0, 0]]).unwrap());
    memberships[8] = population::Memberships::new(1, vec![vec![1, 0, 0, 0]]).unwrap();
    pop.condition_states =
        Some(conditions::ConditionStates::new(vec!["pku_mark".into()], memberships).unwrap());
    pop.demography.prepare_month(768, 2);
    assert!(pop.demography.death("age", population::Sex::Man));
    pop.counters.current.deaths = 1;
    initial.counters.current.deaths = 1;
    initial.counters.current.produced[0] = 3;
    place_death_plan::opening(&rules, &mut initial, 0).unwrap();
    let mut expected = vec![ck_sim::exact_ratio::ExactRatio::ZERO; rules.causes.cause.len()];
    expected[0] = ck_sim::exact_ratio::ExactRatio::from(1_000_000);
    let mut plan = deaths::DayPlan::new(
        deaths::Ledger::new(rules.causes.cause.len()),
        expected,
        &rules.causes,
    )
    .unwrap();
    let cold = rules
        .causes
        .cause
        .iter()
        .position(|cause| cause.id == "cold")
        .unwrap();
    let zero = ck_sim::exact_ratio::ExactRatio::ZERO;
    for _ in 0..12 {
        assert!(plan.hour(&rules.causes, cold, &zero));
    }
    initial.pops[0].death_plans.cells[8] = Some(plan);
    let id = initial.id.clone();
    let mut world = state_of(initial);
    let named = BTreeMap::from([(id.clone(), vec![population::Population::default()])]);
    let temperatures = BTreeMap::from([(id, 140)]);
    for hour in 0..=3 {
        let when = GameTime::from_date(at(1, hour)).unwrap();
        place_hour::apply(
            &rules,
            &mut world,
            &place_hour::Inputs {
                quality: &BTreeMap::new(),
                named: &named,
                temperature: &temperatures,
                seed: 42,
                when,
            },
        )
        .unwrap();
    }
    let mut restored = EconomyState::from_bytes(&world.to_bytes().unwrap()).unwrap();
    rehydrate_market_prices(&rules, &mut restored).unwrap();
    assert_eq!(restored.places[0].pops[0].counters.last.deaths, 1);
    assert_eq!(restored.places[0].pops[0].counters.current.deaths, 1);
    assert_eq!(restored.places[0].counters.last.deaths, 1);
    assert_eq!(restored.places[0].counters.current.deaths, 1);
    assert_eq!(restored.places[0].counters.current.produced[0], 3);
    assert_eq!(restored.places[0].counters.last.produced[0], 0);
    let counters = &mut restored.places[0].pops[0].demography;
    assert_eq!(counters.months[0].deaths["age"].men, 1);
    assert_eq!(counters.current.deaths["age"].men, 1);
    counters.prepare_month(768, 3);
    assert_eq!(
        counters.current.deaths["age"].men, 1,
        "noon must not roll a second time"
    );
    assert_eq!(counters.months.len(), 1);
    run_closing_payday(&rules, &mut restored, at(1, 12)).unwrap();
    assert_eq!(restored.places[0].pops[0].counters.last.deaths, 1);
    assert_eq!(restored.places[0].pops[0].counters.current.deaths, 1);
    assert_eq!(restored.places[0].counters.last.deaths, 1);
    assert_eq!(restored.places[0].counters.current.deaths, 1);
    assert_eq!(restored.places[0].counters.last.produced[0], 3);
    assert_eq!(restored.places[0].counters.current.produced[0], 0);
}
