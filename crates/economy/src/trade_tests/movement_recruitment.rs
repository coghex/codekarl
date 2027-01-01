//! Recruitment by movement and settlement at the destination.

use super::*;

#[test]
fn movement_candidates_follow_local_then_nearby_range_and_leave_limits() {
    use population::Population;
    let rules = demography_fixture_rules();
    let mut source = place(&rules, 1);
    source.id = "near".into();
    let mut distant = place(&rules, 1);
    distant.id = "far".into();
    let mut destination = place(&rules, 1);
    destination.id = "destination".into();
    for state in [&mut source, &mut distant, &mut destination] {
        state.pops[0].cells = Population::default();
        state.pops[0].cells.men.adults = 2;
        state.pops[0].cells.women.adults = 1;
        state.pops[0].workers = 3;
        state.pops[0].dependents = 0;
    }
    let building = add_building(&rules, &mut destination, "demesne", 1);
    destination.buildings[building].method_levels = vec![1];
    let economy = EconomyState {
        places: vec![source, distant, destination],
        ..EconomyState::default()
    };
    let ledger = place_movement::StagedLedger::snapshot_world(&rules, &economy).unwrap();
    let definition = rules.buildings.iter().find(|b| b.id == "demesne").unwrap();
    let job = level_job_pools(definition, &[1])
        .unwrap()
        .into_iter()
        .find(|p| p.job.id == "milkers")
        .unwrap()
        .job;
    let named = vec![vec![Population::default()]; 3];
    let leave = vec![vec![1], vec![1], vec![1]];
    let nearby = BTreeMap::from([(
        "destination".into(),
        vec![
            NearbyPlace {
                id: "near".into(),
                distance_m: 30_000,
            },
            NearbyPlace {
                id: "far".into(),
                distance_m: 30_001,
            },
        ],
    )]);
    let input = place_hiring::MovementInputs {
        named: &named,
        leave: &leave,
        nearby: &nearby,
        ledger: &ledger,
        destination_place: 2,
        destination_building: building,
        job: &job,
        offer: 100_000,
    };
    let candidates = place_hiring::movement_candidates(&rules, &economy, &input).unwrap();
    assert_eq!(
        candidates
            .iter()
            .map(|p| p.source_place)
            .collect::<Vec<_>>(),
        vec![2, 0]
    );
    assert_eq!(candidates[0].people, SexCounts { men: 2, women: 1 });
    assert_eq!(candidates[1].people, SexCounts { men: 2, women: 1 });
    let no_local_leave = vec![vec![1], vec![1], vec![0]];
    let restricted = place_hiring::MovementInputs {
        leave: &no_local_leave,
        ..input
    };
    let candidates = place_hiring::movement_candidates(&rules, &economy, &restricted).unwrap();
    assert_eq!(
        candidates
            .iter()
            .map(|p| p.source_place)
            .collect::<Vec<_>>(),
        vec![0]
    );
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "The fixture checks quitter, unemployed hire, shared carry and rollback."
)]
fn chosen_hires_commit_source_leave_and_carry_only_after_success() {
    use population::{Population, Sex};
    let mut rules = demography_fixture_rules();
    swap_tests::hire_kinds(&mut rules, "farm", &["peasant"]);
    let farm = rules.buildings.iter_mut().find(|b| b.id == "farm").unwrap();
    for method in &mut farm.methods {
        for job in &mut method.jobs {
            if job.id == "peasant_labour" {
                job.sex_target = None;
                job.sex_max = None;
            }
        }
    }
    let mut place = place(&rules, 1);
    place.pops[0].cells = Population::default();
    place.pops[0].cells.men.adults = 1;
    place.pops[0].cells.women.adults = 1;
    place.pops[0].workers = 2;
    place.pops[0].dependents = 0;
    let source = add_building(&rules, &mut place, "farm", 1);
    let destination = add_building(&rules, &mut place, "farm", 1);
    for index in [source, destination] {
        place.buildings[index].method_levels = vec![1, 0, 0, 0];
    }
    place.buildings[source]
        .wage_offers
        .insert("peasant_labour".into(), 1);
    let staff = &mut place.buildings[source].employment[0];
    assert!(staff.add_sex_job("peasant_labour", Sex::Man, 1));
    place.pops[0].employment[source] = staff.clone();
    let definition = rules.buildings.iter().find(|b| b.id == "farm").unwrap();
    let pool = level_job_pools(definition, &[1, 0, 0, 0])
        .unwrap()
        .into_iter()
        .find(|p| p.job.id == "peasant_labour")
        .unwrap();
    let mut economy = state_of(place);
    let mut ledger = place_movement::StagedLedger::snapshot_world(&rules, &economy).unwrap();
    let mut named = vec![vec![Population::default()]];
    let mut leave = vec![vec![1]];
    let eligible = [true];
    let movement = [place_hiring::MovementPool {
        source_place: 1,
        source_pop: 0,
        people: SexCounts { men: 0, women: 3 },
        destination_kind: "labourer".into(),
        local: false,
        idle: SexCounts::default(),
    }];
    let carry = population::HireCarry::default();
    let input = place_hiring::NextInputs {
        named: &named[0],
        eligible: &eligible,
        leave: &leave[0],
        movement: &movement,
        building: destination,
        job: &pool.job,
        places: pool.places,
        offer: 100_000,
        pass: 2,
        carry: &carry,
        placed: None,
    };
    let selected = place_hiring::next_hire(&rules, &economy.places[0], &input)
        .unwrap()
        .unwrap();
    let commit = place_hiring::CommitInputs {
        destination_place: 0,
        destination_building: destination,
        job: &pool.job,
        places: pool.places,
        selected: &selected,
        degree_hours: 0,
    };
    place_hiring::commit_hire(
        &rules,
        &mut economy,
        &mut ledger,
        &mut named,
        &mut leave,
        &commit,
    )
    .unwrap();
    assert_eq!(leave[0][0], 0);
    assert_eq!(
        economy.places[0].buildings[destination].employment[0].sex_jobs["peasant_labour"].men,
        1
    );
    let carry = economy.places[0].buildings[destination].hire_carries["peasant_labour"].clone();
    assert_eq!(carry, population::HireCarry::from_permille(800).unwrap());
    let input = place_hiring::NextInputs {
        named: &named[0],
        eligible: &eligible,
        leave: &leave[0],
        movement: &movement,
        building: destination,
        job: &pool.job,
        places: pool.places,
        offer: 100_000,
        pass: 2,
        carry: &carry,
        placed: None,
    };
    let selected = place_hiring::next_hire(&rules, &economy.places[0], &input)
        .unwrap()
        .unwrap();
    assert!(matches!(
        selected.source,
        place_hiring::HireSource::Unemployed(0)
    ));
    let commit = place_hiring::CommitInputs {
        selected: &selected,
        ..commit
    };
    place_hiring::commit_hire(
        &rules,
        &mut economy,
        &mut ledger,
        &mut named,
        &mut leave,
        &commit,
    )
    .unwrap();
    assert_eq!(
        economy.places[0].buildings[destination].employment[0].sex_jobs["peasant_labour"].women,
        1
    );
    assert_eq!(
        economy.places[0].buildings[destination].hire_carries["peasant_labour"],
        carry
    );
    let before = economy.clone();
    assert!(
        place_hiring::commit_hire(
            &rules,
            &mut economy,
            &mut ledger,
            &mut named,
            &mut leave,
            &commit
        )
        .is_err()
    );
    assert_eq!(economy, before);
}

#[test]
fn chosen_movement_creates_a_local_destination_and_settles_it() {
    use population::{Population, Sex, Stage};
    let rules = herd_rules();
    let mut place = place(&rules, 1);
    place.pops[0].cells = Population::default();
    place.pops[0].cells.men.adults = 1;
    place.pops[0].workers = 1;
    place.pops[0].dependents = 0;
    let adult = deaths::DeathPlans::index(Sex::Man, Stage::Adult);
    let mut cells = std::array::from_fn(|_| disease::DiseaseCell::default());
    cells[adult] = disease::DiseaseCell::new(0, 1, 0);
    place.pops[0].disease_state.diseases.insert(
        "smallpox".into(),
        disease::DiseaseTrack {
            introduction_ppm: 0,
            cells,
        },
    );
    place.pops[0].disease_state.plague[adult] = disease::PlagueCell::new(1, 0, 0, 0);
    let mut memberships =
        std::array::from_fn(|_| population::Memberships::new(0, vec![vec![0; 4]]).unwrap());
    memberships[adult] = population::Memberships::new(1, vec![vec![1, 0, 0, 0]]).unwrap();
    place.pops[0].condition_states =
        Some(conditions::ConditionStates::new(vec!["pku_mark".into()], memberships).unwrap());
    let destination = add_building(&rules, &mut place, "demesne", 1);
    place.buildings[destination].method_levels = vec![
        0;
        rules
            .buildings
            .iter()
            .find(|item| item.id == "demesne")
            .unwrap()
            .methods
            .len()
    ];
    place.buildings[destination].method_levels[0] = 1;
    let definition = rules.buildings.iter().find(|b| b.id == "demesne").unwrap();
    let pool = level_job_pools(definition, &place.buildings[destination].method_levels)
        .unwrap()
        .into_iter()
        .find(|p| p.job.id == "field_hands")
        .unwrap();
    let mut economy = state_of(place);
    let mut ledger = place_movement::StagedLedger::snapshot_world(&rules, &economy).unwrap();
    let mut named = vec![vec![Population::default()]];
    let mut leave = vec![vec![1]];
    let selected = place_hiring::NextHire {
        choice: place_hiring::Choice {
            sex: Sex::Man,
            source: 2,
            women_share: 0,
        },
        source: place_hiring::HireSource::Movement {
            source_place: 0,
            source_pop: 0,
            destination_kind: "labourer".into(),
        },
    };
    let input = place_hiring::CommitInputs {
        destination_place: 0,
        destination_building: destination,
        job: &pool.job,
        places: pool.places,
        selected: &selected,
        degree_hours: 0,
    };
    assert_eq!(
        place_hiring::commit_hire(
            &rules,
            &mut economy,
            &mut ledger,
            &mut named,
            &mut leave,
            &input
        )
        .unwrap(),
        Some(1)
    );
    assert_eq!(named[0].len(), 2);
    assert_eq!(leave[0], vec![0, 0]);
    ledger.settle(&rules, &mut economy, &named).unwrap();
    assert_eq!(economy.places[0].pops[1].kind, "labourer");
    assert_eq!(
        economy.places[0].pops[1].disease_state.diseases["smallpox"].cells[adult].infected,
        1
    );
    assert_eq!(
        economy.places[0].pops[1].cold_state.cover_pm,
        fuel::initial_cold_coverage(&rules, &economy.places[0].pops[1], 0).unwrap()
    );
}

#[test]
fn monthly_fill_recruits_a_nearby_adult_and_settles_the_new_pop() {
    use population::{Population, Sex, Stage};
    let mut rules = herd_rules();
    rules.hire_pm = 1000;
    rules.leave_pm = 1000;
    let mut source = place(&rules, 1);
    source.id = "source".into();
    source.pops[0].cells = Population::default();
    source.pops[0].cells.men.adults = 1;
    source.pops[0].workers = 1;
    source.pops[0].dependents = 0;
    let adult = deaths::DeathPlans::index(Sex::Man, Stage::Adult);
    let mut cells = std::array::from_fn(|_| disease::DiseaseCell::default());
    cells[adult] = disease::DiseaseCell::new(0, 1, 0);
    source.pops[0].disease_state.diseases.insert(
        "smallpox".into(),
        disease::DiseaseTrack {
            introduction_ppm: 0,
            cells,
        },
    );
    source.pops[0].disease_state.plague[adult] = disease::PlagueCell::new(1, 0, 0, 0);
    let mut memberships =
        std::array::from_fn(|_| population::Memberships::new(0, vec![vec![0; 4]]).unwrap());
    memberships[adult] = population::Memberships::new(1, vec![vec![1, 0, 0, 0]]).unwrap();
    source.pops[0].condition_states =
        Some(conditions::ConditionStates::new(vec!["pku_mark".into()], memberships).unwrap());
    let oats = good(&rules, "oats");
    source.pops[0].stock[oats] = 4;
    let mut destination = place(&rules, 0);
    destination.id = "destination".into();
    let building = add_building(&rules, &mut destination, "demesne", 1);
    destination.buildings[building].method_levels = vec![
        0;
        rules
            .buildings
            .iter()
            .find(|item| item.id == "demesne")
            .unwrap()
            .methods
            .len()
    ];
    destination.buildings[building].method_levels[0] = 1;
    destination.buildings[building]
        .wage_offers
        .insert("field_hands".into(), 100_000);
    let mut economy = EconomyState {
        places: vec![source, destination],
        ..EconomyState::default()
    };
    let named = BTreeMap::from([
        ("source".into(), vec![Population::default()]),
        ("destination".into(), Vec::new()),
    ]);
    let nearby = BTreeMap::from([(
        "destination".into(),
        vec![NearbyPlace {
            id: "source".into(),
            distance_m: 30_000,
        }],
    )]);
    let degree_hours = BTreeMap::new();
    let input = place_hiring::FillInputs {
        named: &named,
        nearby: &nearby,
        degree_hours: &degree_hours,
        placement: None,
    };
    let movement = place_hiring::fill_places(&rules, &mut economy, &input).unwrap();
    assert_eq!(movement, vec![vec![0], vec![1]]);
    let arrived = &economy.places[1].pops[0];
    assert_eq!(arrived.kind, "labourer");
    assert_eq!(arrived.cells.men.adults, 1);
    assert_eq!(
        arrived.disease_state.diseases["smallpox"].cells[adult].infected,
        1
    );
    assert_eq!(arrived.stock[oats], 4);
    assert_eq!(
        economy.places[1].buildings[building].employment[0].sex_jobs["field_hands"].men,
        1
    );
}

#[test]
fn ck456_monastery_hires_a_man_when_a_christian_source_has_leave() {
    use population::{Population, Sex, Stage};
    let rules = herd_rules();
    assert_eq!(rules.leave_pm, 50);
    assert_eq!(leave_allowance(20, 0, rules.leave_pm).unwrap(), 1);
    let mut source = place(&rules, 1);
    source.id = "source".into();
    source.pops[0].workers = 20;
    source.pops[0].dependents = 0;
    source.pops[0].cells = Population::default();
    source.pops[0].cells.men.adults = 10;
    source.pops[0].cells.women.adults = 10;
    let mut disease_cells = std::array::from_fn(|_| disease::DiseaseCell::default());
    let mut memberships =
        std::array::from_fn(|_| population::Memberships::new(0, vec![vec![0; 4]]).unwrap());
    for sex in [Sex::Man, Sex::Woman] {
        let cell = deaths::DeathPlans::index(sex, Stage::Adult);
        disease_cells[cell] = disease::DiseaseCell::new(10, 0, 0);
        source.pops[0].disease_state.plague[cell] = disease::PlagueCell::new(10, 0, 0, 0);
        memberships[cell] = population::Memberships::new(10, vec![vec![10, 0, 0, 0]]).unwrap();
    }
    source.pops[0].disease_state.diseases.insert(
        "smallpox".into(),
        disease::DiseaseTrack {
            introduction_ppm: 0,
            cells: disease_cells,
        },
    );
    source.pops[0].condition_states =
        Some(conditions::ConditionStates::new(vec!["pku_mark".into()], memberships).unwrap());
    let mut destination = place(&rules, 0);
    destination.id = "monastery".into();
    let building = add_building(&rules, &mut destination, "monastery", 1);
    destination.buildings[building].method_levels = vec![
        0;
        rules
            .buildings
            .iter()
            .find(|item| item.id == "monastery")
            .unwrap()
            .methods
            .len()
    ];
    destination.buildings[building].method_levels[0] = 1;
    for job in ["prior", "monks"] {
        destination.buildings[building]
            .wage_offers
            .insert(job.into(), 100_000);
    }
    let mut economy = EconomyState {
        places: vec![source, destination],
        ..EconomyState::default()
    };
    let named = BTreeMap::from([
        ("source".into(), vec![Population::default()]),
        ("monastery".into(), Vec::new()),
    ]);
    let nearby = BTreeMap::from([(
        "monastery".into(),
        vec![NearbyPlace {
            id: "source".into(),
            distance_m: 100_000,
        }],
    )]);
    let degree_hours = BTreeMap::new();
    let movement = place_hiring::fill_places(
        &rules,
        &mut economy,
        &place_hiring::FillInputs {
            named: &named,
            nearby: &nearby,
            degree_hours: &degree_hours,
            placement: None,
        },
    )
    .unwrap();
    assert_eq!(movement, vec![vec![0], vec![1]]);
    let arrived = &economy.places[1].pops[0];
    assert_eq!(arrived.kind, "clergy");
    assert_eq!(
        (arrived.cells.men.adults, arrived.cells.women.adults),
        (1, 0)
    );
    let source = &economy.places[0].pops[0];
    assert_eq!(
        (source.cells.men.adults, source.cells.women.adults),
        (9, 10)
    );
    assert_eq!(
        economy.places[1].buildings[building].employment[0].sex_jobs["prior"].men,
        1
    );
}

#[test]
fn ck486_small_source_refills_monastery_after_reload() {
    use population::{Population, Sex, Stage};
    let rules = herd_rules();
    let mut source = place(&rules, 1);
    source.id = "source".into();
    source.pops[0].workers = 10;
    source.pops[0].dependents = 0;
    source.pops[0].cells = Population::default();
    source.pops[0].cells.men.adults = 10;
    let adult = deaths::DeathPlans::index(Sex::Man, Stage::Adult);
    let mut disease_cells = std::array::from_fn(|_| disease::DiseaseCell::default());
    disease_cells[adult] = disease::DiseaseCell::new(10, 0, 0);
    source.pops[0].disease_state.diseases.insert(
        "smallpox".into(),
        disease::DiseaseTrack {
            introduction_ppm: 0,
            cells: disease_cells,
        },
    );
    source.pops[0].disease_state.plague[adult] = disease::PlagueCell::new(10, 0, 0, 0);
    let mut memberships =
        std::array::from_fn(|_| population::Memberships::new(0, vec![vec![0; 4]]).unwrap());
    memberships[adult] = population::Memberships::new(10, vec![vec![10, 0, 0, 0]]).unwrap();
    source.pops[0].condition_states =
        Some(conditions::ConditionStates::new(vec!["pku_mark".into()], memberships).unwrap());
    let mut destination = place(&rules, 0);
    destination.id = "monastery".into();
    let building = add_building(&rules, &mut destination, "monastery", 1);
    let methods = &rules
        .buildings
        .iter()
        .find(|item| item.id == "monastery")
        .unwrap()
        .methods;
    destination.buildings[building].method_levels = vec![0; methods.len()];
    destination.buildings[building].method_levels[methods
        .iter()
        .position(|method| method.id == "monastic_farming")
        .unwrap()] = 1;
    for job in ["prior", "monks"] {
        destination.buildings[building]
            .wage_offers
            .insert(job.into(), 100_000);
    }
    let mut economy = EconomyState {
        places: vec![source, destination],
        ..EconomyState::default()
    };
    let named = BTreeMap::from([
        ("source".into(), vec![Population::default()]),
        ("monastery".into(), Vec::new()),
    ]);
    let nearby = BTreeMap::from([(
        "monastery".into(),
        vec![NearbyPlace {
            id: "source".into(),
            distance_m: 100_000,
        }],
    )]);
    let degree_hours = BTreeMap::new();
    let input = place_hiring::FillInputs {
        named: &named,
        nearby: &nearby,
        degree_hours: &degree_hours,
        placement: None,
    };
    assert_eq!(
        place_hiring::fill_places(&rules, &mut economy, &input).unwrap(),
        vec![vec![0], vec![]]
    );
    assert_eq!(economy.places[0].pops[0].leave_carry, 500);
    let mut restored = EconomyState::from_bytes(&economy.to_bytes().unwrap()).unwrap();
    rehydrate_market_prices(&rules, &mut restored).unwrap();
    assert_eq!(
        place_hiring::fill_places(&rules, &mut restored, &input).unwrap(),
        vec![vec![0], vec![1]]
    );
    assert_eq!(restored.places[0].pops[0].leave_carry, 0);
    assert_eq!(restored.places[1].pops[0].kind, "clergy");
}

#[test]
fn ck486_one_primary_budget_is_shared_and_does_not_charge_the_child() {
    use population::{Population, Sex, Stage};
    let mut rules = herd_rules();
    rules.hire_pm = 1000;
    let mut source = place(&rules, 1);
    source.id = "source".into();
    source.pops[0].workers = 1;
    source.pops[0].dependents = 1;
    source.pops[0].leave_carry = 950;
    source.pops[0].cells = Population::default();
    source.pops[0].cells.men.adults = 1;
    source.pops[0].cells.men.children = 1;
    let adult = deaths::DeathPlans::index(Sex::Man, Stage::Adult);
    let child = deaths::DeathPlans::index(Sex::Man, Stage::Child);
    let mut disease_cells = std::array::from_fn(|_| disease::DiseaseCell::default());
    for cell in [adult, child] {
        disease_cells[cell] = disease::DiseaseCell::new(1, 0, 0);
        source.pops[0].disease_state.plague[cell] = disease::PlagueCell::new(1, 0, 0, 0);
    }
    source.pops[0].disease_state.diseases.insert(
        "smallpox".into(),
        disease::DiseaseTrack {
            introduction_ppm: 0,
            cells: disease_cells,
        },
    );
    let mut memberships =
        std::array::from_fn(|_| population::Memberships::new(0, vec![vec![0; 4]]).unwrap());
    for cell in [adult, child] {
        memberships[cell] = population::Memberships::new(1, vec![vec![1, 0, 0, 0]]).unwrap();
    }
    source.pops[0].condition_states =
        Some(conditions::ConditionStates::new(vec!["pku_mark".into()], memberships).unwrap());
    let destination = |name: &str| {
        let mut place = place(&rules, 0);
        place.id = name.into();
        let building = add_building(&rules, &mut place, "demesne", 1);
        let methods = &rules
            .buildings
            .iter()
            .find(|item| item.id == "demesne")
            .unwrap()
            .methods;
        place.buildings[building].method_levels = vec![0; methods.len()];
        place.buildings[building].method_levels[methods
            .iter()
            .position(|method| method.id == "demesne_farming")
            .unwrap()] = 1;
        place.buildings[building]
            .wage_offers
            .insert("field_hands".into(), 100_000);
        place
    };
    let mut economy = EconomyState {
        places: vec![source, destination("first"), destination("second")],
        ..EconomyState::default()
    };
    let named = BTreeMap::from([
        ("source".into(), vec![Population::default()]),
        ("first".into(), vec![]),
        ("second".into(), vec![]),
    ]);
    let nearby = BTreeMap::from([
        (
            "first".into(),
            vec![NearbyPlace {
                id: "source".into(),
                distance_m: 1_000,
            }],
        ),
        (
            "second".into(),
            vec![NearbyPlace {
                id: "source".into(),
                distance_m: 1_000,
            }],
        ),
    ]);
    let degree_hours = BTreeMap::new();
    let movement = place_hiring::fill_places(
        &rules,
        &mut economy,
        &place_hiring::FillInputs {
            named: &named,
            nearby: &nearby,
            degree_hours: &degree_hours,
            placement: None,
        },
    )
    .unwrap();
    assert_eq!(movement, vec![vec![0], vec![2], vec![]]);
    assert_eq!(economy.places[0].pops[0].leave_carry, 0);
    assert_eq!(
        (
            economy.places[1].pops[0].workers,
            economy.places[1].pops[0].dependents
        ),
        (1, 1)
    );
    assert_eq!(economy.places[1].pops[0].cells.men.children, 1);
}

#[test]
fn ck486_allowance_excludes_named_workers_and_does_not_bank_unused_wholes() {
    use population::Population;
    let rules = herd_rules();
    let mut source = place(&rules, 1);
    source.pops[0].workers = 20;
    source.pops[0].dependents = 0;
    source.pops[0].cells = Population::default();
    source.pops[0].cells.men.adults = 20;
    let mut named = Population::default();
    named.men.adults = 10;
    let named = BTreeMap::from([("fixture".into(), vec![named])]);
    let nearby = BTreeMap::new();
    let degree_hours = BTreeMap::new();
    let input = place_hiring::FillInputs {
        named: &named,
        nearby: &nearby,
        degree_hours: &degree_hours,
        placement: None,
    };
    let mut economy = state_of(source);
    for expected in [500, 0, 500] {
        place_hiring::fill_places(&rules, &mut economy, &input).unwrap();
        assert_eq!(economy.places[0].pops[0].leave_carry, expected);
    }
}
