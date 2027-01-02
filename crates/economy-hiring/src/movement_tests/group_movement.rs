//! A quitter and a primary who move with their group.

use super::*;

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "The fixture follows an arrival and an original resident through two moves."
)]
fn monthly_arrival_memberships_cannot_be_selected_as_outgoing_people() {
    use population::{EmploymentChoice, Population, Sex, Stage};
    let rules = demography_fixture_rules();
    let mut place = place(&rules, 3);
    // Monks never leave for better pay (CK-818).
    place.pops[1].kind = "labourer".into();
    for pop in &mut place.pops {
        pop.cells = Population::default();
        pop.workers = 0;
        pop.dependents = 0;
    }
    let adult = deaths::DeathPlans::index(Sex::Man, Stage::Adult);
    let child = deaths::DeathPlans::index(Sex::Man, Stage::Child);
    for i in 0..2 {
        place.pops[i].cells.men.adults = 1;
        place.pops[i].cells.men.children = 1;
        place.pops[i].workers = 1;
        place.pops[i].dependents = 1;
        let mut cells = std::array::from_fn(|_| disease::DiseaseCell::default());
        cells[adult] = if i == 0 {
            disease::DiseaseCell::new(0, 1, 0)
        } else {
            disease::DiseaseCell::new(1, 0, 0)
        };
        cells[child] = cells[adult].clone();
        place.pops[i].disease_state.diseases.insert(
            "smallpox".into(),
            disease::DiseaseTrack {
                introduction_ppm: 0,
                cells,
            },
        );
        place.pops[i].disease_state.plague[adult] = disease::PlagueCell::new(1, 0, 0, 0);
        place.pops[i].disease_state.plague[child] = disease::PlagueCell::new(1, 0, 0, 0);
        let mut memberships =
            std::array::from_fn(|_| population::Memberships::new(0, vec![vec![0; 4]]).unwrap());
        memberships[adult] = population::Memberships::new(1, vec![vec![1, 0, 0, 0]]).unwrap();
        memberships[child] = population::Memberships::new(1, vec![vec![1, 0, 0, 0]]).unwrap();
        place.pops[i].condition_states =
            Some(conditions::ConditionStates::new(vec!["pku_mark".into()], memberships).unwrap());
    }
    let first = add_building(&rules, &mut place, "farm", 1);
    let second = add_building(&rules, &mut place, "farm", 1);
    for i in [first, second] {
        place.buildings[i].method_levels = vec![1, 0, 0, 0];
    }
    let mut economy = state_of(place);
    let mut ledger = place_movement::StagedLedger::snapshot_world(&rules, &economy).unwrap();
    let primary = [place_movement::Primary {
        sex: Sex::Man,
        employment: EmploymentChoice::Unemployed,
    }];
    let named = Population::default();
    let first_move = place_movement::LocalMove {
        source_pop: 0,
        destination_pop: 1,
        destination_building: first,
        destination_job: "peasant_labour",
        named: &named,
        primaries: &primary,
        alone: false,
    };
    place_movement::move_local_primary_deferred(
        &rules,
        &mut economy.places[0],
        0,
        &first_move,
        &mut ledger,
    )
    .unwrap();
    let mut local = economy.clone();
    let mut local_ledger = ledger.clone();
    let staff = &mut local.places[0].buildings[first].employment[1];
    assert!(staff.add_sex_job("peasant_labour", Sex::Man, 1));
    let staff = staff.clone();
    local.places[0].pops[1].employment[first] = staff;
    local.places[0].buildings[first]
        .wage_offers
        .insert("peasant_labour".into(), 1);
    let named_all = vec![Population::default(); 3];
    let leave_all = [0, 2, 0];
    let eligibility = [false, true, false];
    let kinds = [local.places[0].pops[1].kind.clone()];
    let input = place_hiring::QuitterInputs {
        named: &named_all,
        destination_building: second,
        destination_job: "peasant_labour",
        offer: 100_000,
        leave: &leave_all,
        eligible: &eligibility,
        pass: 1,
        pop_types: &kinds,
        placed: Some((0, &local_ledger)),
    };
    let quitter = place_hiring::quitters(&rules, &local.places[0], &input)
        .unwrap()
        .into_iter()
        .find(|q| q.pop == 1 && q.building == first && q.sex == Sex::Man)
        .unwrap();
    let mut leave = 2;
    local_ledger
        .move_local_quitter(
            &rules,
            &mut local.places[0],
            0,
            &named,
            &quitter,
            second,
            "peasant_labour",
            &mut leave,
        )
        .unwrap();
    assert_eq!(
        place_movement::select_primary_for_month(
            &rules,
            &local.places[0],
            0,
            1,
            &named,
            Sex::Man,
            &local_ledger
        )
        .unwrap(),
        None,
        "the arrival and the one who quit both took their places this month"
    );
    let (kept, kept_ledger) = (local.clone(), format!("{local_ledger:?}"));
    assert!(
        local_ledger
            .move_local_quitter(
                &rules,
                &mut local.places[0],
                0,
                &named,
                &quitter,
                second,
                "peasant_labour",
                &mut leave,
            )
            .is_err(),
        "only the arrival is left at the first farm"
    );
    assert_eq!(leave, 1);
    assert_eq!(local, kept);
    assert_eq!(format!("{local_ledger:?}"), kept_ledger);
    let both = vec![
        place_movement::Primary {
            sex: Sex::Man,
            employment: EmploymentChoice::Job {
                building: u32::try_from(second).unwrap(),
                job: "peasant_labour".into()
            }
        };
        2
    ];
    let too_many = place_movement::LocalMove {
        source_pop: 1,
        destination_pop: 2,
        destination_building: first,
        primaries: &both,
        ..first_move
    };
    assert!(
        place_movement::move_local_primary_deferred(
            &rules,
            &mut local.places[0],
            0,
            &too_many,
            &mut local_ledger
        )
        .is_err()
    );
    let forbidden = [place_movement::Primary {
        sex: Sex::Man,
        employment: EmploymentChoice::Job {
            building: u32::try_from(first).unwrap(),
            job: "peasant_labour".into(),
        },
    }];
    let forbidden_move = place_movement::LocalMove {
        source_pop: 1,
        destination_pop: 2,
        destination_building: second,
        primaries: &forbidden,
        ..first_move
    };
    let before = economy.clone();
    assert!(
        place_movement::move_local_primary_deferred(
            &rules,
            &mut economy.places[0],
            0,
            &forbidden_move,
            &mut ledger
        )
        .is_err()
    );
    assert_eq!(economy, before);
    assert_eq!(
        place_movement::select_primary_for_month(
            &rules,
            &economy.places[0],
            0,
            1,
            &named,
            Sex::Man,
            &ledger
        )
        .unwrap(),
        Some(EmploymentChoice::Unemployed)
    );
    assert_eq!(
        place_movement::movement_pool(&rules, &economy.places[0], 0, 1, &named, &ledger, false)
            .unwrap(),
        SexCounts { men: 1, women: 0 }
    );
    let second_move = place_movement::LocalMove {
        source_pop: 1,
        destination_pop: 2,
        destination_building: second,
        ..first_move
    };
    place_movement::move_local_primary_deferred(
        &rules,
        &mut economy.places[0],
        0,
        &second_move,
        &mut ledger,
    )
    .unwrap();
    assert_eq!(
        place_movement::select_primary_for_month(
            &rules,
            &economy.places[0],
            0,
            1,
            &named,
            Sex::Man,
            &ledger
        )
        .unwrap(),
        None
    );
    assert_eq!(
        place_movement::movement_pool(&rules, &economy.places[0], 0, 1, &named, &ledger, false)
            .unwrap(),
        SexCounts::default()
    );
    ledger
        .settle(&rules, &mut economy, &[vec![Population::default(); 3]])
        .unwrap();
    assert_eq!(economy.places[0].pops[1].cells.men.children, 1);
    assert_eq!(economy.places[0].pops[2].cells.men.children, 1);
    assert_eq!(
        economy.places[0].pops[1].disease_state.diseases["smallpox"].cells[child].infected,
        1
    );
    assert_eq!(
        economy.places[0].pops[2].disease_state.diseases["smallpox"].cells[child].susceptible,
        1
    );
    assert_eq!(
        economy.places[0].pops[1].disease_state.diseases["smallpox"].cells[adult].infected,
        1
    );
    assert_eq!(
        economy.places[0].pops[2].disease_state.diseases["smallpox"].cells[adult].susceptible,
        1
    );
    assert_eq!(
        economy.places[0].pops[2].disease_state.diseases["smallpox"].cells[adult].infected,
        0
    );
}
