use super::*;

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
