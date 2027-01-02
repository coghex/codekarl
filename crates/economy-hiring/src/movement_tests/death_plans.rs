//! The dead of an hour: whose job each leaves, and a household that ends.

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
