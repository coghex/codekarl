use super::*;

#[test]
fn a_milker_death_after_the_last_turn_waits_until_next_month() {
    use population::{EmploymentChoice, Population, Sex, Stage};
    let mut rules = shipped();
    rules.hire_pm = 1000;
    let mut place = place(&rules, 1);
    place.pops[0].kind = "labourer".into();
    place.pops[0].workers = 3;
    place.pops[0].dependents = 0;
    place.pops[0].cells = Population::default();
    place.pops[0].cells.women.adults = 3;
    let cell = deaths::DeathPlans::index(Sex::Woman, Stage::Adult);
    place.pops[0].disease_state.plague[cell] = disease::PlagueCell::new(3, 0, 0, 0);
    let mut disease_cells = std::array::from_fn(|_| disease::DiseaseCell::default());
    disease_cells[cell] = disease::DiseaseCell::new(3, 0, 0);
    place.pops[0].disease_state.diseases.insert(
        "smallpox".into(),
        disease::DiseaseTrack {
            introduction_ppm: 0,
            cells: disease_cells,
        },
    );
    let mut memberships =
        std::array::from_fn(|_| population::Memberships::new(0, vec![vec![0, 0, 0, 0]]).unwrap());
    memberships[cell] = population::Memberships::new(3, vec![vec![3, 0, 0, 0]]).unwrap();
    place.pops[0].condition_states =
        Some(conditions::ConditionStates::new(vec!["pku_mark".into()], memberships).unwrap());
    let building = add_building(&rules, &mut place, "nunnery", 1);
    let def = rules
        .buildings
        .iter()
        .find(|item| item.id == "nunnery")
        .unwrap();
    let index = def
        .methods
        .iter()
        .position(|method| method.id == "milking")
        .unwrap();
    place.buildings[building].method_levels[index] = 1;
    sync_levels(&rules, &mut place.buildings[building]);
    place.buildings[building]
        .wage_offers
        .insert("milkers".into(), 100_000);
    let mut economy = state_of(place);
    let named = BTreeMap::from([("fixture".into(), vec![Population::default()])]);
    let nearby = BTreeMap::new();
    let degree_hours = BTreeMap::new();
    let input = place_hiring::FillInputs {
        named: &named,
        nearby: &nearby,
        degree_hours: &degree_hours,
        placement: None,
    };
    place_hiring::fill_places(&rules, &mut economy, &input).unwrap();
    assert_eq!(
        economy.places[0].buildings[building].employment[0].workers,
        2
    );
    let job = EmploymentChoice::Job {
        building: u32::try_from(building).unwrap(),
        job: "milkers".into(),
    };
    place_deaths::remove_from_job(
        &rules,
        &mut economy.places[0],
        0,
        &Population::default(),
        Sex::Woman,
        &job,
    )
    .unwrap();
    assert_eq!(
        economy.places[0].buildings[building].employment[0].workers,
        1
    );
    run_daily_economy(&rules, &mut economy, at(2, 12)).unwrap();
    assert_eq!(
        economy.places[0].buildings[building].employment[0].workers,
        1
    );
    place_hiring::fill_places(&rules, &mut economy, &input).unwrap();
    assert_eq!(
        economy.places[0].buildings[building].employment[0].workers,
        2
    );
}
