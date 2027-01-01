//! Household moves, primary selections, and saved membership.

use super::*;

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "The fixture checks group movement, an unaccompanied mover and rollback."
)]
fn selected_worker_and_household_move_with_memberships_and_job() {
    use population::{EmploymentChoice, Population, Sex, Stage};
    let rules = demography_fixture_rules();
    let mut place = place(&rules, 2);
    for pop in &mut place.pops {
        pop.cells = Population::default();
        pop.workers = 0;
        pop.dependents = 0;
    }
    place.pops[0].cells.men.adults = 2;
    place.pops[0].cells.men.children = 2;
    place.pops[0].cells.men.marked_children = 1;
    place.pops[0].workers = 2;
    place.pops[0].dependents = 2;
    let oats = good(&rules, "oats");
    place.pops[0].stock[oats] = 8;
    place.pops[1].clothing_state.balance_tenths = 0;
    place.pops[1].consumption.necessities_centi = 0;
    place.pops[0].clothing_state.balance_tenths = 12;
    place.pops[0].consumption.necessities_centi = 20;
    let adult = deaths::DeathPlans::index(Sex::Man, Stage::Adult);
    let child = deaths::DeathPlans::index(Sex::Man, Stage::Child);
    let mut cells = std::array::from_fn(|_| disease::DiseaseCell::default());
    cells[adult] = disease::DiseaseCell::new(1, 1, 0);
    cells[child] = disease::DiseaseCell::new(2, 0, 0);
    place.pops[0].disease_state.diseases.insert(
        "smallpox".into(),
        disease::DiseaseTrack {
            introduction_ppm: 400_000,
            cells,
        },
    );
    place.pops[0].disease_state.plague[adult] = disease::PlagueCell::new(2, 0, 0, 0);
    place.pops[0].disease_state.plague[child] = disease::PlagueCell::new(2, 0, 0, 0);
    let mut conditions =
        std::array::from_fn(|_| population::Memberships::new(0, vec![vec![0; 4]]).unwrap());
    conditions[adult] = population::Memberships::new(2, vec![vec![2, 0, 0, 0]]).unwrap();
    conditions[child] = population::Memberships::new(2, vec![vec![1, 0, 1, 0]]).unwrap();
    place.pops[0].condition_states =
        Some(conditions::ConditionStates::new(vec!["pku_mark".into()], conditions).unwrap());
    let source = add_building(&rules, &mut place, "farm", 1);
    let target = add_building(&rules, &mut place, "farm", 1);
    place.buildings[source].method_levels = vec![1, 0, 0, 0];
    place.buildings[target].method_levels = vec![1, 0, 0, 0];
    let staff = Employment {
        workers: 1,
        jobs: BTreeMap::from([("peasant_labour".into(), 1)]),
        sex_jobs: BTreeMap::from([("peasant_labour".into(), SexCounts { women: 0, men: 1 })]),
        labour: BTreeMap::new(),
    };
    place.buildings[source].employment[0] = staff.clone();
    place.pops[0].employment[source] = staff;
    let mut alone = place.clone();
    let unemployed = [place_movement::Primary {
        sex: Sex::Man,
        employment: EmploymentChoice::Unemployed,
    }];
    let named = Population::default();
    let single = place_movement::LocalMove {
        source_pop: 0,
        destination_pop: 1,
        destination_building: target,
        destination_job: "peasant_labour",
        named: &named,
        primaries: &unemployed,
        alone: true,
    };
    let mut staged = place.clone();
    let mut staged_ledger =
        place_movement::StagedLedger::snapshot_world(&rules, &state_of(place.clone())).unwrap();
    assert_eq!(
        place_movement::move_local_primary_deferred(
            &rules,
            &mut staged,
            0,
            &single,
            &mut staged_ledger
        )
        .unwrap(),
        1
    );
    assert_eq!(staged.pops[0].cells.men.adults, 1);
    assert_eq!(staged.pops[1].cells.men.adults, 1);
    assert_eq!(staged.pops[0].stock[oats], 8);
    assert_eq!(staged.pops[1].stock[oats], 0);
    assert_eq!(staged.pops[0].clothing_state.balance_tenths, 12);
    assert_eq!(staged.pops[1].clothing_state.balance_tenths, 0);
    let mut ledger = place_movement::StagedLedger::default();
    let mut staged_economy = state_of(place.clone());
    // One of four people takes a fourth of the part of a load, which fills the load of the pop that they join (CK-875).
    let soil = good(&rules, "night_soil");
    for (pop, kcal) in [(0, 150_000), (1, 980_000)] {
        staged_economy.places[0].pops[pop]
            .consumption
            .night_soil_kcal = kcal;
    }
    let parts = |place: &PlaceState| -> Vec<u64> {
        let pops = place.pops.iter();
        pops.map(|pop| pop.consumption.night_soil_kcal).collect()
    };
    ledger
        .begin_source(&rules, &staged_economy, (0, 0))
        .unwrap();
    place_movement::move_local_primary_deferred(
        &rules,
        &mut staged_economy.places[0],
        0,
        &single,
        &mut ledger,
    )
    .unwrap();
    ledger
        .settle(
            &rules,
            &mut staged_economy,
            &[vec![Population::default(); 2]],
        )
        .unwrap();
    assert_eq!(parts(&staged_economy.places[0]), [112_500, 17_500]);
    assert_eq!(staged_economy.places[0].pops[1].stock[soil], 1);
    assert_eq!(staged_economy.places[0].counters.current.produced[soil], 1);
    // The load is new: nobody brought it.
    assert_eq!(ledger.stock_flows()[0].0[soil], 0);
    assert_eq!(ledger.night_soil()[&0][0][soil], 1);
    assert_eq!(staged_economy.places[0].pops[0].stock[oats], 6);
    assert_eq!(staged_economy.places[0].pops[1].stock[oats], 2);
    assert_eq!(
        staged_economy.places[0].pops[0]
            .clothing_state
            .balance_tenths,
        9
    );
    assert_eq!(
        staged_economy.places[0].pops[1]
            .clothing_state
            .balance_tenths,
        3
    );
    let mut grouped = state_of(place.clone());
    let mut group_ledger = place_movement::StagedLedger::default();
    group_ledger.begin_source(&rules, &grouped, (0, 0)).unwrap();
    let group_single = place_movement::LocalMove {
        alone: false,
        ..single
    };
    place_movement::move_local_primary_deferred(
        &rules,
        &mut grouped.places[0],
        0,
        &group_single,
        &mut group_ledger,
    )
    .unwrap();
    let employed = [place_movement::Primary {
        sex: Sex::Man,
        employment: EmploymentChoice::Job {
            building: u32::try_from(source).unwrap(),
            job: "peasant_labour".into(),
        },
    }];
    let employed_request = place_movement::LocalMove {
        primaries: &employed,
        ..group_single
    };
    place_movement::move_local_primary_deferred(
        &rules,
        &mut grouped.places[0],
        0,
        &employed_request,
        &mut group_ledger,
    )
    .unwrap();
    assert_eq!(
        group_ledger
            .settle(&rules, &mut grouped, &[vec![Population::default(); 2]])
            .unwrap(),
        2
    );
    assert_eq!(grouped.places[0].pops[1].cells.men.adults, 2);
    assert_eq!(grouped.places[0].pops[1].cells.men.children, 2);
    assert_eq!(grouped.places[0].pops[1].stock[oats], 8);
    let mut split = state_of(place.clone());
    split.places[0].pops[0].consumption.night_soil_kcal = 50_001;
    let third = ensure_pop(
        &mut split.places[0],
        "labourer",
        "gaelic",
        "christianity",
        &mut split.next_pop_serial,
    )
    .unwrap();
    let mut split_ledger = place_movement::StagedLedger::default();
    split_ledger.begin_source(&rules, &split, (0, 0)).unwrap();
    place_movement::move_local_primary_deferred(
        &rules,
        &mut split.places[0],
        0,
        &group_single,
        &mut split_ledger,
    )
    .unwrap();
    let second_target = place_movement::LocalMove {
        destination_pop: third,
        ..employed_request
    };
    place_movement::move_local_primary_deferred(
        &rules,
        &mut split.places[0],
        0,
        &second_target,
        &mut split_ledger,
    )
    .unwrap();
    assert_eq!(
        split_ledger
            .settle(&rules, &mut split, &[vec![Population::default(); 3]])
            .unwrap(),
        2
    );
    assert_eq!(split.places[0].pops[1].cells.men.children, 1);
    assert_eq!(split.places[0].pops[third].cells.men.children, 1);
    assert_eq!(split.places[0].pops[1].stock[oats], 4);
    assert_eq!(split.places[0].pops[third].stock[oats], 4);
    // Two equal households share it all, and the first has the odd calorie.
    assert_eq!(parts(&split.places[0]), [0, 25_001, 25_000]);
    alone.pops[0].consumption.night_soil_kcal = 150_000;
    assert_eq!(
        place_movement::move_local(&rules, &mut alone, &single).unwrap(),
        1
    );
    assert_eq!(alone.pops[0].cells.men.adults, 1);
    assert_eq!(alone.pops[0].cells.men.children, 2);
    assert_eq!(alone.pops[1].cells.men.adults, 1);
    assert_eq!(alone.pops[1].cells.men.children, 0);
    assert_eq!(parts(&alone), [112_500, 37_500]);
    assert_eq!(alone.buildings[source].employment[0].workers, 1);
    let selected = [place_movement::Primary {
        sex: Sex::Man,
        employment: EmploymentChoice::Job {
            building: u32::try_from(source).unwrap(),
            job: "peasant_labour".into(),
        },
    }];
    let request = place_movement::LocalMove {
        source_pop: 0,
        destination_pop: 1,
        destination_building: target,
        destination_job: "peasant_labour",
        named: &Population::default(),
        primaries: &selected,
        alone: false,
    };
    let mut restricted_rules = rules.clone();
    let farm = restricted_rules
        .buildings
        .iter_mut()
        .find(|b| b.id == "farm")
        .unwrap();
    for method in &mut farm.methods {
        for job in &mut method.jobs {
            if job.id == "peasant_labour" {
                job.sex_max = Some(SexShares {
                    women: 1000,
                    men: 0,
                });
            }
        }
    }
    let unchanged = place.clone();
    assert!(place_movement::move_local(&restricted_rules, &mut place, &request).is_err());
    assert_eq!(place, unchanged);
    assert_eq!(
        place_movement::move_local(&rules, &mut place, &request).unwrap(),
        3
    );
    assert_eq!(place.pops[0].cells.men.adults, 0);
    assert_eq!(place.pops[1].cells.men.adults, 2);
    assert_eq!(place.pops[1].cells.men.children, 1);
    assert_eq!(place.pops[1].cells.men.marked_children, 0);
    assert_eq!(place.pops[0].cells.men.marked_children, 1);
    assert_eq!(place.pops[0].stock[oats], 2);
    assert_eq!(place.pops[1].stock[oats], 6);
    assert_eq!(place.pops[0].clothing_state.balance_tenths, 3);
    assert_eq!(place.pops[1].clothing_state.balance_tenths, 9);
    assert_eq!(place.pops[0].consumption.necessities_centi, 5);
    assert_eq!(place.pops[1].consumption.necessities_centi, 15);
    assert_eq!(
        place.pops[1].disease_state.diseases["smallpox"].cells[adult].infected,
        1
    );
    assert_eq!(
        place.pops[1].disease_state.diseases["smallpox"].introduction_ppm,
        400_000
    );
    assert_eq!(place.buildings[source].employment[0].workers, 0);
    assert_eq!(
        place.buildings[target].employment[1].sex_jobs["peasant_labour"].men,
        1
    );
    let before = place.clone();
    assert!(place_movement::move_local(&rules, &mut place, &request).is_err());
    assert_eq!(place, before);
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "The fixture checks pop creation, household state and rollback."
)]
fn remote_household_creates_destination_pop_and_preserves_memberships() {
    use population::{EmploymentChoice, Population, Sex, Stage};
    let rules = demography_fixture_rules();
    let mut source = place(&rules, 1);
    source.id = "source".into();
    source.pops[0].cells = Population::default();
    source.pops[0].cells.men.adults = 2;
    source.pops[0].cells.men.children = 2;
    source.pops[0].cells.men.marked_children = 1;
    source.pops[0].workers = 2;
    source.pops[0].dependents = 2;
    let oats = good(&rules, "oats");
    source.pops[0].stock[oats] = 8;
    source.pops[0].clothing_state.balance_tenths = 12;
    let adult = deaths::DeathPlans::index(Sex::Man, Stage::Adult);
    let child = deaths::DeathPlans::index(Sex::Man, Stage::Child);
    let mut cells = std::array::from_fn(|_| disease::DiseaseCell::default());
    cells[adult] = disease::DiseaseCell::new(1, 1, 0);
    cells[child] = disease::DiseaseCell::new(2, 0, 0);
    source.pops[0].disease_state.diseases.insert(
        "smallpox".into(),
        disease::DiseaseTrack {
            introduction_ppm: 400_000,
            cells,
        },
    );
    source.pops[0].disease_state.plague[adult] = disease::PlagueCell::new(2, 0, 0, 0);
    source.pops[0].disease_state.plague[child] = disease::PlagueCell::new(2, 0, 0, 0);
    let mut states =
        std::array::from_fn(|_| population::Memberships::new(0, vec![vec![0; 4]]).unwrap());
    states[adult] = population::Memberships::new(2, vec![vec![2, 0, 0, 0]]).unwrap();
    states[child] = population::Memberships::new(2, vec![vec![1, 0, 1, 0]]).unwrap();
    source.pops[0].condition_states =
        Some(conditions::ConditionStates::new(vec!["pku_mark".into()], states).unwrap());
    let old_building = add_building(&rules, &mut source, "farm", 1);
    source.buildings[old_building].method_levels = vec![1, 0, 0, 0];
    let staff = Employment {
        workers: 1,
        jobs: BTreeMap::from([("peasant_labour".into(), 1)]),
        sex_jobs: BTreeMap::from([("peasant_labour".into(), SexCounts { women: 0, men: 1 })]),
        labour: BTreeMap::new(),
    };
    source.buildings[old_building].employment[0] = staff.clone();
    source.pops[0].employment[old_building] = staff;
    let mut destination = place(&rules, 0);
    destination.id = "destination".into();
    let target = add_building(&rules, &mut destination, "farm", 1);
    destination.buildings[target].method_levels = vec![1, 0, 0, 0];
    let mut economy = EconomyState {
        places: vec![source, destination],
        ..EconomyState::default()
    };
    let selected = [place_movement::Primary {
        sex: Sex::Man,
        employment: EmploymentChoice::Job {
            building: u32::try_from(old_building).unwrap(),
            job: "peasant_labour".into(),
        },
    }];
    let named = Population::default();
    let request = place_movement::RemoteMove {
        source_place: 0,
        source_pop: 0,
        destination_place: 1,
        destination_kind: "peasant",
        destination_building: target,
        destination_job: "peasant_labour",
        named: &named,
        primaries: &selected,
        alone: false,
        degree_hours: 0,
    };
    let mut deferred = economy.clone();
    let mut deferred_ledger =
        place_movement::StagedLedger::snapshot_world(&rules, &economy).unwrap();
    assert_eq!(
        place_movement::move_remote_primary_deferred(
            &rules,
            &mut deferred,
            &request,
            &mut deferred_ledger
        )
        .unwrap(),
        (1, 0, true)
    );
    assert_eq!(deferred.places[0].pops[0].cells.men.adults, 1);
    assert_eq!(deferred.places[1].pops[0].cells.men.adults, 1);
    assert_eq!(deferred.places[0].pops[0].clothing_state.balance_tenths, 12);
    assert_eq!(deferred.places[1].pops[0].clothing_state.balance_tenths, 0);
    let mut staged = economy.clone();
    staged.next_pop_serial = 100;
    let source_id = staged.places[0].pops[0].id;
    staged
        .contracts
        .credit
        .insert(source_id, contracts::Credit::new(730).unwrap());
    let mut ledger = place_movement::StagedLedger::default();
    ledger.begin_source(&rules, &staged, (0, 0)).unwrap();
    let alone_request = place_movement::RemoteMove {
        alone: true,
        ..request
    };
    place_movement::move_remote_primary_deferred(&rules, &mut staged, &alone_request, &mut ledger)
        .unwrap();
    ledger
        .settle(
            &rules,
            &mut staged,
            &[vec![Population::default()], vec![Population::default()]],
        )
        .unwrap();
    assert_eq!(ledger.stock_flows()[0].1[oats], 2);
    assert_eq!(ledger.stock_flows()[1].0[oats], 2);
    let destination_id = staged.places[1].pops[0].id;
    assert_eq!(staged.contracts.credit[&source_id].value(), 730);
    assert_eq!(staged.contracts.credit[&destination_id].value(), 730);
    let mut extinct = economy.clone();
    extinct.next_pop_serial = 100;
    let mut creditor = place(&rules, 1);
    creditor.id = "creditor".into();
    creditor.pops[0].id = 999;
    extinct.places.push(creditor);
    let extinct_id = extinct.places[0].pops[0].id;
    extinct
        .contracts
        .credit
        .insert(extinct_id, contracts::Credit::new(730).unwrap());
    extinct
        .contracts
        .credit
        .insert(999, contracts::Credit::new(500).unwrap());
    extinct
        .contracts
        .insert(contracts::Contract {
            kind: "fixture".into(),
            parties: [extinct_id, 999],
            start: 0,
            number: 0,
            schedule: contracts::Schedule::new(at(1, 12), contracts::Period::Monthly, Some(2))
                .unwrap(),
            directions: Vec::new(),
        })
        .unwrap();
    let mut extinct_ledger =
        place_movement::StagedLedger::snapshot_world(&rules, &extinct).unwrap();
    let all_primaries = [
        selected[0].clone(),
        place_movement::Primary {
            sex: Sex::Man,
            employment: EmploymentChoice::Unemployed,
        },
    ];
    let extinct_request = place_movement::RemoteMove {
        primaries: &all_primaries,
        ..request
    };
    place_movement::move_remote_primary_deferred(
        &rules,
        &mut extinct,
        &extinct_request,
        &mut extinct_ledger,
    )
    .unwrap();
    extinct_ledger
        .settle(
            &rules,
            &mut extinct,
            &[
                vec![Population::default()],
                vec![Population::default()],
                vec![Population::default()],
            ],
        )
        .unwrap();
    let successor_id = extinct.places[1].pops[0].id;
    assert!(!extinct.contracts.credit.contains_key(&extinct_id));
    assert_eq!(extinct.contracts.credit[&successor_id].value(), 730);
    assert_eq!(extinct.contracts.records[&1].parties, [successor_id, 999]);
    assert!(extinct.contracts.estates.is_empty());
    assert_eq!(staged.places[1].pops[0].clothing_state.balance_tenths, 3);
    assert_eq!(staged.places[0].pops[0].clothing_state.balance_tenths, 9);
    assert_eq!(
        staged.places[1].pops[0].cold_state.cover_pm,
        fuel::initial_cold_coverage(&rules, &staged.places[1].pops[0], 0).unwrap()
    );
    let mut multi = economy.clone();
    let other = ensure_pop(
        &mut multi.places[0],
        "labourer",
        "gaelic",
        "christianity",
        &mut multi.next_pop_serial,
    )
    .unwrap();
    let other_id = multi.places[0].pops[other].id;
    let mut copied = multi.places[0].pops[0].clone();
    copied.id = other_id;
    copied.kind = "labourer".into();
    let hardwood = good(&rules, "hardwood");
    copied.stock[hardwood] = 4;
    multi.places[0].pops[other] = copied;
    let other_staff = multi.places[0].buildings[old_building].employment[0].clone();
    multi.places[0].buildings[old_building].employment[other] = other_staff;
    let mut multi_ledger = place_movement::StagedLedger::snapshot_world(&rules, &multi).unwrap();
    place_movement::move_remote_primary_deferred(
        &rules,
        &mut multi,
        &alone_request,
        &mut multi_ledger,
    )
    .unwrap();
    let other_request = place_movement::RemoteMove {
        source_pop: other,
        ..alone_request
    };
    place_movement::move_remote_primary_deferred(
        &rules,
        &mut multi,
        &other_request,
        &mut multi_ledger,
    )
    .unwrap();
    multi_ledger
        .settle(
            &rules,
            &mut multi,
            &[vec![Population::default(); 2], vec![Population::default()]],
        )
        .unwrap();
    let target_pop_state = &multi.places[1].pops[0];
    assert!(target_pop_state.stock[hardwood] > 0);
    assert!(target_pop_state.cold_state.cover_pm > 0);
    assert_eq!(
        target_pop_state.cold_state.cover_pm,
        fuel::initial_cold_coverage(&rules, target_pop_state, 0).unwrap()
    );
    let mut existing = economy.clone();
    let culture = existing.places[0].pops[0].culture.clone();
    let religion = existing.places[0].pops[0].religion.clone();
    let slot = ensure_pop(
        &mut existing.places[1],
        "peasant",
        &culture,
        &religion,
        &mut existing.next_pop_serial,
    )
    .unwrap();
    existing.places[1].pops[slot].cold_state.cover_pm = 500;
    existing.places[1].pops[slot].cold_state.cold_day =
        ck_sim::exact_ratio::ExactRatio::from_signed(1, 2);
    place_death_plan::opening_pop(&rules, &mut existing.places[1].pops[slot], 12).unwrap();
    place_movement::move_remote(&rules, &mut existing, &request).unwrap();
    assert_eq!(existing.places[1].pops[slot].cold_state.cover_pm, 500);
    assert_eq!(
        existing.places[1].pops[slot].cold_state.cold_day,
        ck_sim::exact_ratio::ExactRatio::from_signed(1, 2)
    );
    let (moved, target_pop) = place_movement::move_remote(&rules, &mut economy, &request).unwrap();
    assert_eq!((moved, target_pop), (3, 0));
    assert_eq!(economy.places[0].pops[0].cells.men.adults, 0);
    assert_eq!(economy.places[0].pops[0].cells.men.marked_children, 1);
    let arrived = &economy.places[1].pops[target_pop];
    assert_eq!(
        (
            arrived.cells.men.adults,
            arrived.cells.men.children,
            arrived.cells.men.marked_children
        ),
        (2, 1, 0)
    );
    assert_eq!(
        arrived.disease_state.diseases["smallpox"].cells[adult].infected,
        1
    );
    assert_eq!(
        arrived.disease_state.diseases["smallpox"].introduction_ppm,
        400_000
    );
    assert_eq!(arrived.clothing_state.balance_tenths, 9);
    assert_eq!(arrived.cold_state.cover_pm, 0);
    assert_eq!(
        arrived.cold_state.cold_day,
        ck_sim::exact_ratio::ExactRatio::ZERO
    );
    assert!(arrived.death_plans.cells.iter().all(Option::is_none));
    assert_eq!(
        economy.places[1].buildings[target].employment[target_pop].sex_jobs["peasant_labour"].men,
        1
    );
    place_death_plan::plan(
        &rules,
        &mut economy.places[1],
        &[Population::default()],
        &[],
    )
    .unwrap();
    assert!(
        economy.places[1].pops[target_pop]
            .death_plans
            .cells
            .iter()
            .all(Option::is_some)
    );
    let before = economy.clone();
    assert!(place_movement::move_remote(&rules, &mut economy, &request).is_err());
    assert_eq!(economy, before);
}

#[test]
fn movement_primary_selection_respects_unemployment_job_order_and_managers() {
    use population::{EmploymentChoice, Population, Sex};
    let mut rules = demography_fixture_rules();
    let farm = rules.buildings.iter_mut().find(|b| b.id == "farm").unwrap();
    let method = &mut farm.methods[0];
    let mut manager = method.jobs[0].clone();
    manager.id = "manager_test".into();
    manager.manager = true;
    let mut other = method.jobs[0].clone();
    other.id = "other_test".into();
    method.jobs.extend([manager, other]);
    let mut place = place(&rules, 1);
    place.pops[0].cells = Population::default();
    place.pops[0].cells.men.adults = 4;
    place.pops[0].cells.women.adults = 1;
    place.pops[0].workers = 5;
    let first = add_building(&rules, &mut place, "farm", 1);
    let second = add_building(&rules, &mut place, "farm", 1);
    for i in [first, second] {
        place.buildings[i].method_levels = vec![1, 0, 0, 0];
    }
    let first_staff = Employment {
        workers: 2,
        jobs: BTreeMap::from([("peasant_labour".into(), 1), ("manager_test".into(), 1)]),
        sex_jobs: BTreeMap::from([
            ("peasant_labour".into(), SexCounts { men: 1, women: 0 }),
            ("manager_test".into(), SexCounts { men: 0, women: 1 }),
        ]),
        labour: BTreeMap::new(),
    };
    let second_staff = Employment {
        workers: 2,
        jobs: BTreeMap::from([("peasant_labour".into(), 1), ("other_test".into(), 1)]),
        sex_jobs: BTreeMap::from([
            ("peasant_labour".into(), SexCounts { men: 1, women: 0 }),
            ("other_test".into(), SexCounts { men: 1, women: 0 }),
        ]),
        labour: BTreeMap::new(),
    };
    for (i, staff) in [(first, first_staff), (second, second_staff)] {
        place.buildings[i].employment[0] = staff.clone();
        place.pops[0].employment[i] = staff;
    }
    place.buildings[second]
        .wage_offers
        .insert("peasant_labour".into(), 20);
    place.buildings[second]
        .wage_offers
        .insert("other_test".into(), 10);
    let named = Population::default();
    assert_eq!(
        place_movement::select_primary(&rules, &place, 0, &named, Sex::Man).unwrap(),
        Some(EmploymentChoice::Unemployed)
    );
    place.pops[0].cells.men.adults -= 1;
    place.pops[0].workers -= 1;
    assert_eq!(
        place_movement::select_primary(&rules, &place, 0, &named, Sex::Man).unwrap(),
        Some(EmploymentChoice::Job {
            building: u32::try_from(second).unwrap(),
            job: "other_test".into()
        })
    );
    assert_eq!(
        place_movement::select_primary(&rules, &place, 0, &named, Sex::Woman).unwrap(),
        None
    );
    for i in [first, second] {
        let e = &mut place.buildings[i].employment[0];
        e.jobs.retain(|job, _| job == "manager_test");
        e.sex_jobs.retain(|job, _| job == "manager_test");
        e.workers = u64::from(i == first);
        place.pops[0].employment[i] = e.clone();
    }
    place.pops[0].cells.men.adults = 0;
    place.pops[0].workers = 1;
    assert_eq!(
        place_movement::select_primary(&rules, &place, 0, &named, Sex::Woman).unwrap(),
        Some(EmploymentChoice::Job {
            building: u32::try_from(first).unwrap(),
            job: "manager_test".into()
        })
    );
}

#[test]
fn deferred_household_uses_the_monthly_earner_snapshot_and_excludes_named_people() {
    use population::{Population, Sex, Stage};
    let rules = demography_fixture_rules();
    let mut place = place(&rules, 2);
    for pop in &mut place.pops {
        pop.cells = Population::default();
        pop.workers = 0;
        pop.dependents = 0;
    }
    place.pops[0].cells.men.adults = 5;
    place.pops[0].cells.men.children = 4;
    place.pops[0].workers = 5;
    place.pops[0].dependents = 4;
    let adult = deaths::DeathPlans::index(Sex::Man, Stage::Adult);
    let child = deaths::DeathPlans::index(Sex::Man, Stage::Child);
    let mut disease_cells = std::array::from_fn(|_| disease::DiseaseCell::default());
    disease_cells[adult] = disease::DiseaseCell::new(5, 0, 0);
    disease_cells[child] = disease::DiseaseCell::new(3, 0, 0);
    place.pops[0].disease_state.diseases.insert(
        "smallpox".into(),
        disease::DiseaseTrack {
            introduction_ppm: 0,
            cells: disease_cells,
        },
    );
    place.pops[0].disease_state.plague[adult] = disease::PlagueCell::new(5, 0, 0, 0);
    place.pops[0].disease_state.plague[child] = disease::PlagueCell::new(3, 0, 0, 0);
    let mut cells =
        std::array::from_fn(|_| population::Memberships::new(0, vec![vec![0; 4]]).unwrap());
    cells[adult] = population::Memberships::new(5, vec![vec![5, 0, 0, 0]]).unwrap();
    cells[child] = population::Memberships::new(3, vec![vec![3, 0, 0, 0]]).unwrap();
    place.pops[0].condition_states =
        Some(conditions::ConditionStates::new(vec!["pku_mark".into()], cells).unwrap());
    let farm = add_building(&rules, &mut place, "farm", 1);
    place.buildings[farm].method_levels = vec![1, 0, 0, 0];
    let staff = Employment {
        workers: 5,
        jobs: BTreeMap::from([("peasant_labour".into(), 5)]),
        sex_jobs: BTreeMap::from([("peasant_labour".into(), SexCounts { men: 5, women: 0 })]),
        labour: BTreeMap::new(),
    };
    place.buildings[farm].employment[0] = staff.clone();
    place.pops[0].employment[farm] = staff;
    let mut named = Population::default();
    named.men.children = 1;
    let mut economy = state_of(place);
    let request = place_movement::HouseholdMove {
        source_place: 0,
        source_pop: 0,
        destination_place: 0,
        destination_pop: 1,
        named: &named,
        primaries: 5,
        earners: 10,
    };
    assert_eq!(
        place_movement::move_household(&rules, &mut economy, &request).unwrap(),
        2
    );
    assert_eq!(economy.places[0].pops[0].cells.men.children, 2);
    assert_eq!(economy.places[0].pops[1].cells.men.children, 2);
    assert_eq!(economy.places[0].buildings[farm].employment[0].workers, 5);
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "Multi-pop household share fixture exceeds 100 lines with explicit struct fields."
)]
fn ck456_r9_household_share_uses_all_anonymous_able_adults_at_home() {
    use population::{EmploymentChoice, Population, Sex};
    let rules = demography_fixture_rules();
    for (adults, employed, dependents, named_adults, hires, expected_household) in [
        (1_000, 0, 400, 0, 1, 1),
        (10, 8, 4, 0, 2, 1),
        (3, 0, 4, 0, 3, 4),
        (5, 0, 4, 2, 1, 2),
    ] {
        let mut place = place(&rules, 2);
        for pop in &mut place.pops {
            pop.cells = Population::default();
            pop.workers = 0;
            pop.dependents = 0;
        }
        place.pops[0].cells.men.adults = adults;
        place.pops[0].cells.men.children = dependents;
        place.pops[0].workers = adults;
        place.pops[0].dependents = dependents;
        let adult = deaths::DeathPlans::index(Sex::Man, population::Stage::Adult);
        let child = deaths::DeathPlans::index(Sex::Man, population::Stage::Child);
        let mut cells =
            std::array::from_fn(|_| population::Memberships::new(0, vec![vec![0; 4]]).unwrap());
        cells[adult] = population::Memberships::new(
            adults - named_adults,
            vec![vec![adults - named_adults, 0, 0, 0]],
        )
        .unwrap();
        cells[child] =
            population::Memberships::new(dependents, vec![vec![dependents, 0, 0, 0]]).unwrap();
        place.pops[0].condition_states =
            Some(conditions::ConditionStates::new(vec!["pku_mark".into()], cells).unwrap());
        let mut disease_cells = std::array::from_fn(|_| disease::DiseaseCell::default());
        disease_cells[adult] = disease::DiseaseCell::new(adults - named_adults, 0, 0);
        disease_cells[child] = disease::DiseaseCell::new(dependents, 0, 0);
        place.pops[0].disease_state.diseases.insert(
            "smallpox".into(),
            disease::DiseaseTrack {
                introduction_ppm: 0,
                cells: disease_cells,
            },
        );
        place.pops[0].disease_state.plague[adult] =
            disease::PlagueCell::new(adults - named_adults, 0, 0, 0);
        place.pops[0].disease_state.plague[child] = disease::PlagueCell::new(dependents, 0, 0, 0);
        let source = add_building(&rules, &mut place, "farm", 1);
        let target = add_building(&rules, &mut place, "farm", 1);
        place.buildings[source].method_levels = vec![1, 0, 0, 0];
        place.buildings[target].method_levels = vec![1, 0, 0, 0];
        if employed > 0 {
            let staff = Employment {
                workers: employed,
                jobs: BTreeMap::from([("peasant_labour".into(), employed)]),
                sex_jobs: BTreeMap::from([(
                    "peasant_labour".into(),
                    SexCounts {
                        men: employed,
                        women: 0,
                    },
                )]),
                labour: BTreeMap::new(),
            };
            place.buildings[source].employment[0] = staff.clone();
            place.pops[0].employment[source] = staff;
        }
        let mut state = state_of(place);
        let mut named = Population::default();
        named.men.adults = named_adults;
        let census = vec![vec![named.clone(), Population::default()]];
        let mut ledger =
            place_movement::StagedLedger::snapshot_world_with_named(&rules, &state, &census)
                .unwrap();
        let primaries = (0..hires)
            .map(|_| place_movement::Primary {
                sex: Sex::Man,
                employment: EmploymentChoice::Unemployed,
            })
            .collect::<Vec<_>>();
        place_movement::move_local_primary_deferred(
            &rules,
            &mut state.places[0],
            0,
            &place_movement::LocalMove {
                source_pop: 0,
                destination_pop: 1,
                destination_building: target,
                destination_job: "peasant_labour",
                named: &named,
                primaries: &primaries,
                alone: false,
            },
            &mut ledger,
        )
        .unwrap_or_else(|error| {
            panic!("{adults} adults, {employed} employed, {hires} hires: {error:?}")
        });
        let moved = ledger.settle(&rules, &mut state, &census).unwrap();
        assert_eq!(
            moved, expected_household,
            "{adults} adults, {employed} employed, {hires} hires"
        );
    }
}
