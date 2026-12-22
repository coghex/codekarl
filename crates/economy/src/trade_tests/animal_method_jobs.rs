//! Animal-method job rules and monthly hiring after a move or death.

use super::*;

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "Each real animal job and building uses the same hiring fixture."
)]
fn animal_method_jobs_keep_their_sex_rules_after_the_move() {
    let rules = fixtures::shipped();
    for (kind, method, job_id, women_max) in [
        ("demesne", "cattle_herding", "herder", 10),
        ("monastery", "cattle_herding", "herders", 10),
        ("nunnery", "cattle_herding", "herders", 10),
        ("demesne", "butchering", "butcher", 2),
        ("monastery", "butchering", "butcher", 2),
        ("nunnery", "butchering", "butcher", 2),
    ] {
        let mut place = place(&rules, 1);
        place.pops[0].kind = "labourer".into();
        place.pops[0].workers = 20;
        place.pops[0].dependents = 0;
        place.pops[0].cells = population::Population::default();
        place.pops[0].cells.women.adults = 20;
        let building = add_building(&rules, &mut place, kind, 10);
        let def = rules.buildings.iter().find(|def| def.id == kind).unwrap();
        let index = def
            .methods
            .iter()
            .position(|item| item.id == method)
            .unwrap();
        place.buildings[building].method_levels[index] = 10;
        let job = def.methods[index]
            .jobs
            .iter()
            .find(|job| job.id == job_id)
            .unwrap();
        let hired = place_hiring::unemployed_turn(
            &rules,
            &mut place,
            &[population::Population::default()],
            building,
            job,
            20,
            20,
            2,
            &[true],
        )
        .unwrap();
        assert_eq!(hired, women_max, "{kind} {method} {job_id}");
        assert_eq!(
            place.buildings[building].employment[0].sex_jobs[job_id].women,
            women_max
        );
    }
    {
        let mut place = place(&rules, 1);
        place.pops[0].kind = "labourer".into();
        place.pops[0].workers = 10;
        place.pops[0].dependents = 0;
        place.pops[0].cells = population::Population::default();
        place.pops[0].cells.women.adults = 10;
        let building = add_building(&rules, &mut place, "nunnery", 5);
        let def = rules
            .buildings
            .iter()
            .find(|def| def.id == "nunnery")
            .unwrap();
        let index = def
            .methods
            .iter()
            .position(|method| method.id == "butchering")
            .unwrap();
        place.buildings[building].method_levels[index] = 5;
        let job = &def.methods[index].jobs[0];
        let hired = place_hiring::unemployed_turn(
            &rules,
            &mut place,
            &[population::Population::default()],
            building,
            job,
            10,
            10,
            2,
            &[true],
        )
        .unwrap();
        assert_eq!(hired, 1);
        assert_eq!(10 - hired, 9);
    }
    for kind in ["demesne", "monastery", "nunnery"] {
        let mut place = place(&rules, 1);
        place.pops[0].kind = "labourer".into();
        place.pops[0].workers = 4;
        place.pops[0].dependents = 0;
        place.pops[0].cells = population::Population::default();
        place.pops[0].cells.women.adults = 2;
        place.pops[0].cells.men.adults = 2;
        let building = add_building(&rules, &mut place, kind, 1);
        let def = rules.buildings.iter().find(|def| def.id == kind).unwrap();
        let index = def
            .methods
            .iter()
            .position(|item| item.id == "milking")
            .unwrap();
        place.buildings[building].method_levels[index] = 1;
        let job = &def.methods[index].jobs[0];
        assert_eq!(job.id, "milkers");
        let hired = place_hiring::unemployed_turn(
            &rules,
            &mut place,
            &[population::Population::default()],
            building,
            job,
            2,
            2,
            1,
            &[true],
        )
        .unwrap();
        assert_eq!(hired, 2, "{kind} milking");
        assert_eq!(
            place.buildings[building].employment[0].sex_jobs["milkers"],
            SexCounts { women: 2, men: 0 }
        );
    }
}

#[test]
fn full_milkers_budget_stays_zero_when_a_fallback_man_quits_in_pass_two() {
    use population::{Population, Sex};
    let mut rules = fixtures::shipped();
    rules.leave_pm = 1000;
    let brewer = rules
        .buildings
        .iter_mut()
        .find(|item| item.id == "demesne")
        .unwrap()
        .methods
        .iter_mut()
        .find(|method| method.id == "brewing")
        .unwrap()
        .jobs
        .iter_mut()
        .find(|job| job.id == "brewer")
        .unwrap();
    brewer.sex_max = Some(SexShares {
        women: 0,
        men: 1000,
    });
    let mut place = place(&rules, 1);
    place.pops[0].kind = "labourer".into();
    place.pops[0].workers = 3;
    place.pops[0].dependents = 0;
    place.pops[0].cells = Population::default();
    place.pops[0].cells.men.adults = 1;
    place.pops[0].cells.women.adults = 2;
    let building = add_building(&rules, &mut place, "demesne", 1);
    let brewery = add_building(&rules, &mut place, "demesne", 1);
    let def = rules
        .buildings
        .iter()
        .find(|item| item.id == "demesne")
        .unwrap();
    for method in ["brewing", "milking"] {
        let index = def
            .methods
            .iter()
            .position(|item| item.id == method)
            .unwrap();
        place.buildings[if method == "milking" {
            building
        } else {
            brewery
        }]
        .method_levels[index] = 1;
    }
    let entry = &mut place.buildings[building].employment[0];
    assert!(entry.add_sex_job("milkers", Sex::Man, 1));
    assert!(entry.add_sex_job("milkers", Sex::Woman, 1));
    place.pops[0].employment[building] = entry.clone();
    place.buildings[building]
        .wage_offers
        .insert("milkers".into(), 100_000);
    place.buildings[brewery]
        .wage_offers
        .insert("brewer".into(), 200_000);
    place.buildings[brewery]
        .wage_offers
        .insert("field_hands".into(), 0);
    place.buildings[brewery]
        .wage_offers
        .insert("steward".into(), 0);
    place.buildings[brewery]
        .wage_offers
        .insert("beekeeper".into(), 0);
    let mut economy = state_of(place);
    let named = BTreeMap::from([("fixture".into(), vec![Population::default()])]);
    let nearby = BTreeMap::new();
    let degree_hours = BTreeMap::new();
    place_hiring::fill_places(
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
    let e = &economy.places[0].buildings[building].employment[0];
    assert_eq!(
        economy.places[0].buildings[brewery].employment[0].sex_jobs["brewer"],
        SexCounts { men: 1, women: 0 }
    );
    assert_eq!(e.sex_jobs["milkers"], SexCounts { men: 0, women: 1 });
    assert_eq!(economy.places[0].pops[0].cells.women.adults, 2);
}

#[test]
fn nunnery_offices_refuse_men_but_animal_jobs_can_use_fallback_hires() {
    let rules = fixtures::shipped();
    let def = rules
        .buildings
        .iter()
        .find(|item| item.id == "nunnery")
        .unwrap();
    let mut monastery = place(&rules, 1);
    monastery.pops[0].kind = "clergy".into();
    monastery.pops[0].workers = 10;
    monastery.pops[0].dependents = 0;
    monastery.pops[0].cells = population::Population::default();
    monastery.pops[0].cells.men.adults = 10;
    let building = add_building(&rules, &mut monastery, "nunnery", 1);
    monastery.buildings[building].method_levels[0] = 1;
    for job in def.methods[0]
        .jobs
        .iter()
        .filter(|job| ["abbess", "nuns"].contains(&job.id.as_str()))
    {
        for pass in [1, 2] {
            assert_eq!(
                place_hiring::unemployed_turn(
                    &rules,
                    &mut monastery,
                    &[population::Population::default()],
                    building,
                    job,
                    u64::from(job.places),
                    10,
                    pass,
                    &[true]
                )
                .unwrap(),
                0
            );
        }
    }
    let mut dairy = place(&rules, 1);
    dairy.pops[0].kind = "labourer".into();
    dairy.pops[0].workers = 2;
    dairy.pops[0].dependents = 0;
    dairy.pops[0].cells = population::Population::default();
    dairy.pops[0].cells.men.adults = 2;
    let building = add_building(&rules, &mut dairy, "nunnery", 1);
    let index = def
        .methods
        .iter()
        .position(|method| method.id == "milking")
        .unwrap();
    dairy.buildings[building].method_levels[index] = 1;
    let job = &def.methods[index].jobs[0];
    assert_eq!(
        place_hiring::unemployed_turn(
            &rules,
            &mut dairy,
            &[population::Population::default()],
            building,
            job,
            2,
            2,
            1,
            &[true]
        )
        .unwrap(),
        0
    );
    assert_eq!(
        place_hiring::unemployed_turn(
            &rules,
            &mut dairy,
            &[population::Population::default()],
            building,
            job,
            2,
            2,
            2,
            &[true]
        )
        .unwrap(),
        2
    );
    assert_eq!(
        dairy.buildings[building].employment[0].sex_jobs["milkers"],
        SexCounts { men: 2, women: 0 }
    );
}

#[test]
fn a_milker_death_after_the_last_turn_waits_until_next_month() {
    use population::{EmploymentChoice, Population, Sex, Stage};
    let mut rules = fixtures::shipped();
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
    tests::sync_levels(&rules, &mut place.buildings[building]);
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
