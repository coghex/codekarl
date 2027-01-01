//! Group movement, arrival memberships, and apportioned assets.

use super::*;

#[test]
fn moving_one_person_transfers_mark_and_all_memberships() {
    use population::{Population, Sex, Stage};
    let rules = herd_rules();
    let place = place(&rules, 2);
    let mut source = place.pops[0].clone();
    let mut destination = place.pops[1].clone();
    source.cells = Population::default();
    source.cells.women.children = 2;
    source.cells.women.marked_children = 1;
    source.workers = 0;
    source.dependents = 2;
    destination.cells = Population::default();
    destination.workers = 0;
    destination.dependents = 0;
    let cell = deaths::DeathPlans::index(Sex::Woman, Stage::Child);
    let mut disease_cells = std::array::from_fn(|_| disease::DiseaseCell::default());
    disease_cells[cell] = disease::DiseaseCell::new(0, 1, 0);
    source.disease_state.diseases.insert(
        "smallpox".into(),
        disease::DiseaseTrack {
            introduction_ppm: 200_000,
            cells: disease_cells,
        },
    );
    source.disease_state.plague[cell] = disease::PlagueCell::new(0, 1, 0, 0);
    destination.disease_state.diseases.insert(
        "smallpox".into(),
        disease::DiseaseTrack {
            introduction_ppm: 800_000,
            cells: std::array::from_fn(|_| disease::DiseaseCell::default()),
        },
    );
    let mut cells = std::array::from_fn(|_| {
        population::Memberships::new(0, vec![vec![0; 4], vec![0; 2]]).unwrap()
    });
    cells[cell] = population::Memberships::new(1, vec![vec![0, 0, 1, 0], vec![0, 1]]).unwrap();
    let ids = vec!["pku_mark".into(), "smoke_lung".into()];
    source.condition_states = Some(conditions::ConditionStates::new(ids.clone(), cells).unwrap());
    let cells = std::array::from_fn(|_| {
        population::Memberships::new(0, vec![vec![0; 4], vec![0; 2]]).unwrap()
    });
    destination.condition_states = Some(conditions::ConditionStates::new(ids, cells).unwrap());
    let mut new_source = source.clone();
    let mut new_destination = destination.clone();
    new_destination.condition_states = None;
    new_destination.disease_state = disease::DiseaseStates::default();
    assert!(population_transfer::move_one(
        &mut new_source,
        &mut new_destination,
        Sex::Woman,
        Stage::Child
    ));
    assert_eq!(
        new_destination.disease_state.diseases["smallpox"].cells[cell].infected,
        1
    );
    assert_eq!(
        new_destination
            .condition_states
            .as_ref()
            .unwrap()
            .cell(cell)
            .unwrap()
            .people(),
        1
    );
    assert!(population_transfer::move_one(
        &mut source,
        &mut destination,
        Sex::Woman,
        Stage::Child
    ));
    assert_eq!(source.cells.women.children, 1);
    assert_eq!(source.cells.women.marked_children, 0);
    assert_eq!(destination.cells.women.children, 1);
    assert_eq!(destination.cells.women.marked_children, 1);
    assert_eq!(
        destination.disease_state.diseases["smallpox"].cells[cell].infected,
        1
    );
    assert_eq!(destination.disease_state.plague[cell].bubonic, 1);
    assert_eq!(
        destination
            .condition_states
            .as_ref()
            .unwrap()
            .cell(cell)
            .unwrap()
            .states()
            .collect::<Vec<_>>(),
        vec![&[0, 0, 1, 0][..], &[0, 1][..]]
    );
    let before = (source.clone(), destination.clone());
    assert!(!population_transfer::move_one(
        &mut source,
        &mut destination,
        Sex::Woman,
        Stage::Child
    ));
    assert_eq!((source, destination), before);
}

#[test]
fn arriving_group_blends_introduction_clothing_and_population_traits_once() {
    let rules = herd_rules();
    let place = place(&rules, 2);
    let mut source = place.pops[0].clone();
    let mut destination = place.pops[1].clone();
    source.genetics = rules.genetics.seed_pop("ulaid").unwrap();
    destination.genetics = source.genetics.clone();
    source.genetics.mean[0] = 200;
    destination.genetics.mean[0] = 100;
    source.literacy_pm = 200;
    destination.literacy_pm = 1000;
    source.consumption.necessities_pm = 200;
    destination.consumption.necessities_pm = 1000;
    source.consumption.sick_share_millionths = 750_001;
    destination.consumption.sick_share_millionths = 250_000;
    source.consumption.satisfaction = -40;
    destination.consumption.satisfaction = 40;
    source.clothing_state.condition_pm = 200;
    destination.clothing_state.condition_pm = 1000;
    let tracks = || std::array::from_fn(|_| disease::DiseaseCell::default());
    source.disease_state.diseases.insert(
        "smallpox".into(),
        disease::DiseaseTrack {
            introduction_ppm: 200_000,
            cells: tracks(),
        },
    );
    destination.disease_state.diseases.insert(
        "smallpox".into(),
        disease::DiseaseTrack {
            introduction_ppm: 800_000,
            cells: tracks(),
        },
    );
    source.disease_state.plague_introduction_ppm = [100_000, 200_000];
    destination.disease_state.plague_introduction_ppm = [900_000, 800_000];
    source.cold_state.cover_pm = 0;
    destination.cold_state.cover_pm = 1000;
    let old_source = source.clone();
    let mut home = [0_u64; 10];
    home[4] = 3;
    let mut arriving = [0_u64; 10];
    arriving[4] = 1;
    let join = population_transfer::Join {
        home,
        arrivals: arriving,
    };
    assert!(population_transfer::blend_arrival(
        &rules,
        &source,
        &mut destination,
        3,
        1,
        &join
    ));
    assert_eq!(source, old_source);
    assert_eq!(destination.genetics.mean[0], 125);
    assert_eq!(destination.literacy_pm, 800);
    assert_eq!(destination.consumption.necessities_pm, 800);
    assert_eq!(destination.consumption.sick_share_millionths, 375_000);
    assert_eq!(destination.consumption.satisfaction, 20);
    assert_eq!(destination.clothing_state.condition_pm, 800);
    assert_eq!(
        destination.disease_state.diseases["smallpox"].introduction_ppm,
        650_000
    );
    assert_eq!(
        destination.disease_state.plague_introduction_ppm,
        [700_000, 650_000]
    );
    assert_eq!(destination.cold_state.cover_pm, 1000);
    let before = destination.clone();
    let mut invalid = source;
    invalid.disease_state.diseases.clear();
    assert!(!population_transfer::blend_arrival(
        &rules,
        &invalid,
        &mut destination,
        3,
        1,
        &join
    ));
    assert_eq!(destination, before);
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "The fixture compares staged and immediate group transfers and rollback."
)]
fn moving_group_blends_once_and_rolls_back_when_a_person_is_unavailable() {
    use population::{Population, Sex, Stage};
    let rules = herd_rules();
    let place = place(&rules, 2);
    let mut source = place.pops[0].clone();
    let mut destination = place.pops[1].clone();
    source.cells = Population::default();
    source.cells.men.adults = 2;
    source.workers = 2;
    source.dependents = 0;
    destination.cells = Population::default();
    destination.cells.men.adults = 1;
    destination.workers = 1;
    destination.dependents = 0;
    let cell = deaths::DeathPlans::index(Sex::Man, Stage::Adult);
    let mut from_cells = std::array::from_fn(|_| disease::DiseaseCell::default());
    from_cells[cell] = disease::DiseaseCell::new(0, 2, 0);
    source.disease_state.diseases.insert(
        "smallpox".into(),
        disease::DiseaseTrack {
            introduction_ppm: 0,
            cells: from_cells,
        },
    );
    source.disease_state.plague[cell] = disease::PlagueCell::new(2, 0, 0, 0);
    let mut to_cells = std::array::from_fn(|_| disease::DiseaseCell::default());
    to_cells[cell] = disease::DiseaseCell::new(1, 0, 0);
    destination.disease_state.diseases.insert(
        "smallpox".into(),
        disease::DiseaseTrack {
            introduction_ppm: 1,
            cells: to_cells,
        },
    );
    destination.disease_state.plague[cell] = disease::PlagueCell::new(1, 0, 0, 0);
    let mut from =
        std::array::from_fn(|_| population::Memberships::new(0, vec![vec![0; 4]]).unwrap());
    from[cell] = population::Memberships::new(2, vec![vec![2, 0, 0, 0]]).unwrap();
    source.condition_states =
        Some(conditions::ConditionStates::new(vec!["pku_mark".into()], from).unwrap());
    let mut to =
        std::array::from_fn(|_| population::Memberships::new(0, vec![vec![0; 4]]).unwrap());
    to[cell] = population::Memberships::new(1, vec![vec![1, 0, 0, 0]]).unwrap();
    destination.condition_states =
        Some(conditions::ConditionStates::new(vec!["pku_mark".into()], to).unwrap());
    // Both pops are at their normal weight of 31,212 g (default genetics and record), but the receiving man is heavier.
    destination.cell_weights.grams = 34_212;
    let (mut original, mut receiving) = (source.clone(), destination.clone());
    let mut incoming = population_transfer::MembershipStage::new(&receiving);
    assert!(incoming.move_person(&mut original, &mut receiving, Sex::Man, Stage::Adult));
    assert_eq!(receiving.cells.men.adults, 2);
    assert_eq!(
        receiving.disease_state.diseases["smallpox"].cells[cell].infected,
        0
    );
    let mut elsewhere = destination.clone();
    elsewhere.cells = Population::default();
    elsewhere.workers = 0;
    elsewhere.disease_state = disease::DiseaseStates::default();
    elsewhere.condition_states = None;
    let mut outgoing = population_transfer::MembershipStage::new(&elsewhere);
    assert!(outgoing.move_person(&mut receiving, &mut elsewhere, Sex::Man, Stage::Adult));
    assert!(incoming.merge(&mut receiving));
    assert!(outgoing.merge(&mut elsewhere));
    assert_eq!(
        receiving.disease_state.diseases["smallpox"].cells[cell].infected,
        1
    );
    assert_eq!(
        elsewhere.disease_state.diseases["smallpox"].cells[cell].infected,
        0
    );
    assert_eq!(
        elsewhere.disease_state.diseases["smallpox"].cells[cell].susceptible,
        1
    );
    let (mut staged_source, mut staged_destination) = (source.clone(), destination.clone());
    assert!(population_transfer::move_one_unblended(
        &mut staged_source,
        &mut staged_destination,
        Sex::Man,
        Stage::Adult,
    ));
    assert_eq!(staged_destination.cells.men.adults, 2);
    assert_eq!(staged_destination.cell_weights.grams, 34_212);
    assert_eq!(
        staged_destination.disease_state.diseases["smallpox"].cells[cell].infected,
        1
    );
    assert_eq!(
        staged_destination.disease_state.diseases["smallpox"].introduction_ppm,
        1
    );
    assert!(population_transfer::move_one_unblended(
        &mut staged_source,
        &mut staged_destination,
        Sex::Man,
        Stage::Adult,
    ));
    let mut residents = [0; 10];
    let mut arrivals = [0; 10];
    residents[cell] = 1;
    arrivals[cell] = 2;
    assert!(population_transfer::blend_pair(
        &rules,
        &source,
        &mut staged_destination,
        residents,
        arrivals,
        [0; 10]
    ));
    // One at 34,212 g and two at 31,212 g average, by head count, to 32,212 g.
    assert_eq!(staged_destination.cell_weights.grams, 32_212);
    assert_eq!(
        staged_destination.disease_state.diseases["smallpox"].introduction_ppm,
        0
    );
    let mut counts = [0; 10];
    counts[cell] = 3;
    let before = (source.clone(), destination.clone());
    assert!(!population_transfer::move_group(
        &rules,
        &mut source,
        &mut destination,
        counts,
        [0; 10]
    ));
    assert_eq!((source.clone(), destination.clone()), before);
    counts[cell] = 2;
    assert!(population_transfer::move_group(
        &rules,
        &mut source,
        &mut destination,
        counts,
        [0; 10]
    ));
    assert_eq!(source.cells.men.adults, 0);
    assert_eq!(destination.cells.men.adults, 3);
    assert_eq!(destination.cell_weights.grams, 32_212);
    assert_eq!(
        destination.disease_state.diseases["smallpox"].cells[cell].infected,
        2
    );
    assert_eq!(
        destination.disease_state.diseases["smallpox"].introduction_ppm,
        0
    );
}

fn staged_share_fixture() -> (Rules, EconomyState, staged_assets::Snapshot, usize) {
    let rules = herd_rules();
    let mut place = place(&rules, 3);
    let oats = good(&rules, "oats");
    let oats_id = u32::try_from(oats).unwrap();
    place.pops[0].workers = 4;
    place.pops[0].dependents = 0;
    place.pops[0].stock[oats] = 5;
    place.pops[0]
        .consumption
        .stock_spoilage
        .set(oats_id, 500_000);
    place.pops[0].consumption.pantry_kcal = vec![0; rules.goods.len()];
    place.pops[0].consumption.pantry_kcal[oats] = 7;
    place.pops[0]
        .consumption
        .pantry_spoilage
        .set(oats_id, 700_000);
    place.pops[0].consumption.salt_pantry_milli = 975;
    place.pops[0].consumption.food_niceties_centi = 5;
    place.pops[0].clothing_state.balance_tenths = 5;
    place.pops[1].clothing_state.balance_tenths = 0;
    place.pops[2].clothing_state.balance_tenths = 0;
    let fish = good(&rules, "white_fish");
    let fish_id = u32::try_from(fish).unwrap();
    let house = add_building(&rules, &mut place, "storehouse", 1);
    let mut accounts = empty_storehouse_accounts(&rules, 3);
    accounts.pops[0][fish] = 5;
    place.buildings[house].stock[fish] = 5;
    place.buildings[house].storehouse_accounts = Some(accounts);
    let mut fish_age = spoilage::Ages::default();
    fish_age.set(fish_id, 500_000);
    place.buildings[house]
        .recipe_state
        .account_spoilage
        .insert(0, fish_age);
    place.buildings[house].wage_arrears.insert(0, 5);
    let snapshot = staged_assets::Snapshot::capture(&place, 0).unwrap();
    (rules, state_of(place), snapshot, house)
}

#[test]
fn staged_assets_floor_each_share_and_last_originals_take_only_the_remainder() {
    let (rules, mut economy, mut snapshot, house) = staged_share_fixture();
    let oats = good(&rules, "oats");
    let oats_id = u32::try_from(oats).unwrap();
    let fish = good(&rules, "white_fish");
    let fish_id = u32::try_from(fish).unwrap();
    let before = economy.clone();
    assert!(
        staged_assets::transfer(&rules, &mut economy, (0, 0), (0, 1), &mut snapshot, 5).is_err()
    );
    assert_eq!(economy, before);
    staged_assets::transfer(&rules, &mut economy, (0, 0), (0, 1), &mut snapshot, 2).unwrap();
    assert_eq!(economy.places[0].pops[0].stock[oats], 3);
    assert_eq!(economy.places[0].pops[1].stock[oats], 2);
    assert_eq!(
        economy.places[0].pops[1]
            .consumption
            .stock_spoilage
            .get(oats_id),
        200_000
    );
    assert_eq!(economy.places[0].pops[1].consumption.pantry_kcal[oats], 3);
    assert_eq!(
        economy.places[0].pops[1]
            .consumption
            .pantry_spoilage
            .get(oats_id),
        300_000
    );
    assert_eq!(economy.places[0].pops[1].consumption.salt_pantry_milli, 487);
    assert_eq!(economy.places[0].pops[1].consumption.food_niceties_centi, 2);
    assert_eq!(economy.places[0].pops[1].clothing_state.balance_tenths, 2);
    assert_eq!(economy.places[0].pops[1].stock[fish], 2);
    assert_eq!(
        economy.places[0].pops[1]
            .consumption
            .stock_spoilage
            .get(fish_id),
        200_000
    );
    assert_eq!(
        economy.places[0].buildings[house].wage_arrears.get(&0),
        Some(&3)
    );
    economy.places[0].pops[0].stock[oats] += 4;
    staged_assets::transfer(&rules, &mut economy, (0, 0), (0, 2), &mut snapshot, 2).unwrap();
    assert_eq!(economy.places[0].pops[0].stock[oats], 4);
    assert_eq!(economy.places[0].pops[2].stock[oats], 3);
    assert_eq!(economy.places[0].pops[2].consumption.pantry_kcal[oats], 4);
    assert_eq!(economy.places[0].pops[2].consumption.salt_pantry_milli, 488);
    assert_eq!(economy.places[0].pops[0].consumption.salt_pantry_milli, 0);
    assert_eq!(economy.places[0].pops[2].consumption.food_niceties_centi, 3);
    assert_eq!(economy.places[0].pops[2].stock[fish], 3);
    assert!(
        !economy.places[0].buildings[house]
            .wage_arrears
            .contains_key(&0)
    );
    assert_eq!(economy.places[0].pops[0].clothing_state.balance_tenths, 0);
}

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

fn transfer_digest(
    economy: &EconomyState,
    snapshot: &staged_assets::Snapshot,
    goods: &[u64],
) -> u64 {
    ck_sim::fnv1a(format!("{economy:?}\n{snapshot:?}\n{goods:?}").as_bytes())
}

#[test]
fn ck619_shared_source_live_cap_and_remainder_match_accepted() {
    let (rules, mut economy, mut snapshot, _) = staged_share_fixture();
    let oats = good(&rules, "oats");
    let fish = good(&rules, "white_fish");
    let oats_id = u32::try_from(oats).unwrap();
    // The opening share is two oats, but only one is still held.
    economy.places[0].pops[0].stock[oats] = 1;
    economy.places[0].pops[0]
        .consumption
        .stock_spoilage
        .set(oats_id, 100_000);
    let first =
        staged_assets::transfer(&rules, &mut economy, (0, 0), (0, 1), &mut snapshot, 2).unwrap();
    assert_eq!(first[oats], 1);
    assert_eq!(first[fish], 2);
    // CK-724 adds a good, tallow, to every list kept by good.
    // CK-802 adds two more, bone and sheepskins.
    // CK-812 adds three, flax, woollen cloth and leather.
    // CK-786 keeps each month's first day apart in the two food records and gives a place its hour. Nothing else moves.
    // CK-796 adds what each building holds of its workers' food, and nothing here has any. Nothing else moves.
    // CK-820 adds a good, soap.
    // CK-877 adds three, oatmeal, barley flour and husks.
    assert_eq!(
        transfer_digest(&economy, &snapshot, &first),
        // CK-778 adds `local_tools` to each building's state. Nothing else moves.
        // CK-835 adds `salted_meat_orders` to each place's state. Nothing else moves.
        // CK-875 adds a good, night soil, and each pop's part of a load of it. Nothing else moves.
        0x4979_bda0_2528_0ea8
    );

    // The final pair can take only the four remaining opening oats, even
    // though five arrive after the original snapshot.
    economy.places[0].pops[0].stock[oats] = 5;
    economy.places[0].pops[0]
        .consumption
        .stock_spoilage
        .set(oats_id, 500_000);
    let second =
        staged_assets::transfer(&rules, &mut economy, (0, 0), (0, 2), &mut snapshot, 2).unwrap();
    assert_eq!(second[oats], 4);
    assert_eq!(second[fish], 3);
    assert_eq!(economy.places[0].pops[0].stock[oats], 1);
    // CK-786 keeps each month's first day apart in the two food records and gives a place its hour. Nothing else moves.
    // CK-796 adds what each building holds of its workers' food, and nothing here has any. Nothing else moves.
    assert_eq!(
        transfer_digest(&economy, &snapshot, &second),
        // CK-835 adds `salted_meat_orders` to each place's state. Nothing else moves.
        // CK-875 adds a good, night soil, and each pop's part of a load of it. Nothing else moves.
        0x4305_6e5b_1df6_3a54
    );
}

#[test]
fn ck619_standalone_salt_overflow_preserves_first_pair_and_retries() {
    let (rules, mut economy, mut snapshot, _) = staged_share_fixture();
    let first =
        staged_assets::transfer(&rules, &mut economy, (0, 0), (0, 1), &mut snapshot, 2).unwrap();
    // CK-724 adds a good, tallow, to every list kept by good.
    // CK-802 adds two more, bone and sheepskins.
    // CK-812 adds three, flax, woollen cloth and leather.
    // CK-786 keeps each month's first day apart in the two food records and gives a place its hour. Nothing else moves.
    // CK-796 adds what each building holds of its workers' food, and nothing here has any. Nothing else moves.
    // CK-820 adds a good, soap.
    // CK-877 adds three, oatmeal, barley flour and husks.
    assert_eq!(
        transfer_digest(&economy, &snapshot, &first),
        // CK-778 adds `local_tools` to each building's state. Nothing else moves.
        // CK-835 adds `salted_meat_orders` to each place's state. Nothing else moves.
        // CK-875 adds a good, night soil, and each pop's part of a load of it. Nothing else moves.
        0xba36_b9ec_7341_4d20
    );

    let mut clean = economy.clone();
    let mut clean_snapshot = snapshot.clone();
    let expected_goods =
        staged_assets::transfer(&rules, &mut clean, (0, 0), (0, 2), &mut clean_snapshot, 2)
            .unwrap();
    assert_eq!(clean.places[0].pops[2].consumption.salt_pantry_milli, 488);
    // CK-786 keeps each month's first day apart in the two food records and gives a place its hour. Nothing else moves.
    // CK-796 adds what each building holds of its workers' food, and nothing here has any. Nothing else moves.
    assert_eq!(
        transfer_digest(&clean, &clean_snapshot, &expected_goods),
        // CK-835 adds `salted_meat_orders` to each place's state. Nothing else moves.
        // CK-875 adds a good, night soil, and each pop's part of a load of it. Nothing else moves.
        0xdaa6_1bbf_e39e_95ed
    );

    let saved_salt = economy.places[0].pops[2].consumption.salt_pantry_milli;
    economy.places[0].pops[2].consumption.salt_pantry_milli = u64::MAX;
    let before = format!("{economy:?}\n{snapshot:?}");
    assert_eq!(
        staged_assets::transfer(&rules, &mut economy, (0, 0), (0, 2), &mut snapshot, 2)
            .unwrap_err(),
        missing_data(
            "movement.assets".into(),
            "invalid snapshot, transfer, or arithmetic"
        )
    );
    assert_eq!(format!("{economy:?}\n{snapshot:?}"), before);
    economy.places[0].pops[2].consumption.salt_pantry_milli = saved_salt;
    let goods =
        staged_assets::transfer(&rules, &mut economy, (0, 0), (0, 2), &mut snapshot, 2).unwrap();
    assert_eq!(goods, expected_goods);
    assert_eq!(
        format!("{economy:?}\n{snapshot:?}"),
        format!("{clean:?}\n{clean_snapshot:?}")
    );
}
