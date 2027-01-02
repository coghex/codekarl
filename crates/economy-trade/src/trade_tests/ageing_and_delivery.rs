//! Home-cell ageing and delivery plans for the live population.

use super::*;

#[test]
fn daily_ageing_uses_home_anonymous_cells_and_releases_its_selected_job() {
    let rules = demography_fixture_rules();
    let mut place = place(&rules, 1);
    let pop = &mut place.pops[0];
    pop.cells = population::Population::default();
    pop.cells.men.adults = 16_428;
    pop.workers = 16_428;
    pop.dependents = 0;
    let male = deaths::DeathPlans::index(population::Sex::Man, population::Stage::Adult);
    let mut track = disease::DiseaseTrack {
        introduction_ppm: 0,
        cells: std::array::from_fn(|_| disease::DiseaseCell::default()),
    };
    track.cells[male] = disease::DiseaseCell::new(16_425, 0, 0);
    pop.disease_state
        .diseases
        .insert("tuberculosis".into(), track);
    pop.disease_state.plague[male] = disease::PlagueCell::new(16_425, 0, 0, 0);
    let building = add_building(&rules, &mut place, "farm", 1643);
    place.buildings[building].method_levels = vec![1643, 0, 0, 0];
    let employment = Employment {
        workers: 16_427,
        jobs: BTreeMap::from([("peasant_labour".into(), 16_427)]),
        sex_jobs: BTreeMap::from([(
            "peasant_labour".into(),
            SexCounts {
                men: 16_427,
                women: 0,
            },
        )]),
        labour: BTreeMap::new(),
    };
    place.buildings[building].employment[0] = employment.clone();
    place.pops[0].employment[building] = employment;
    let id = u32::try_from(building).unwrap();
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
            count: 2,
            by_building: vec![(id, 2)],
            rows: vec![away::AwayRow {
                building: Some(id),
                job: Some("peasant_labour".into()),
                sex: population::Sex::Man,
                count: 2,
                flagged: 0,
                disease: BTreeMap::new(),
                conditions: BTreeMap::new(),
                plague: [2, 0, 0, 0],
            }],
            started: 0,
            done: 1,
            paid: vec![],
        }),
        given_up: None,
    });
    let mut named = population::Population::default();
    named.men.adults = 1;
    let before = place.clone();
    let mut invalid = named.clone();
    invalid.men.adults = u64::MAX;
    assert!(place_ageing::advance(&rules, &mut place, &[invalid]).is_err());
    assert_eq!(place, before);
    place_ageing::advance(&rules, &mut place, &[named]).unwrap();
    let men = &place.pops[0].cells.men;
    assert_eq!((men.adults, men.elders), (16_427, 1));
    assert_eq!(
        (place.pops[0].workers, place.pops[0].dependents),
        (16_427, 1)
    );
    assert_eq!(
        place.buildings[building].employment[0].sex_jobs["peasant_labour"].men,
        16_426
    );
    assert_eq!(
        place.pops[0].employment[building],
        place.buildings[building].employment[0]
    );
    assert_eq!(place.trade.jobs[0].hands.as_ref().unwrap().count, 2);
    assert_eq!(
        place.pops[0].disease_state.diseases["tuberculosis"].cells[male].susceptible,
        16_424
    );
}

#[test]
fn delivery_plans_use_home_women_named_partners_and_food_held() {
    let mut rules = herd_rules();
    for id in [
        "births_food",
        "births_crowding",
        "births_satisfaction",
        "births_literacy",
    ] {
        rules
            .curves
            .insert(id.into(), vec![[0, 1000], [2000, 1000]]);
    }
    let mut place = place(&rules, 1);
    place.pops[0].cells = population::Population::default();
    place.pops[0].cells.men.adults = 10;
    place.pops[0].cells.women.adults = 10;
    place.pops[0].cells.women.disabled = 2;
    place.pops[0].workers = 20;
    place.pops[0].dependents = 2;
    place.pops[0].stock.fill(0);
    let oats = good(&rules, "oats");
    place.pops[0].consumption.sustainability = Some(2_000_000);
    let mut named = population::Population::default();
    named.men.adults = 1;
    named.women.adults = 1;
    place_births::plan(&rules, &mut place, &[named], 0, false).unwrap();
    assert_eq!(place.pops[0].delivery_plan.daily_millionths, 4008);
    place.pops[0].stock[oats] = 0;
    place.pops[0].consumption.sustainability = Some(0);
    place_births::plan(
        &rules,
        &mut place,
        &[population::Population::default()],
        0,
        false,
    )
    .unwrap();
    assert_eq!(place.pops[0].delivery_plan.daily_millionths, 3607);
}

#[test]
fn delivery_uses_sustainability_and_rejects_invalid_census() {
    let mut rules = herd_rules();
    for id in [
        "births_food",
        "births_crowding",
        "births_satisfaction",
        "births_literacy",
    ] {
        rules
            .curves
            .insert(id.into(), vec![[0, 1000], [2000, 1000]]);
    }
    let mut place = place(&rules, 1);
    place.pops[0].cells = population::Population::default();
    place.pops[0].cells.men.adults = 10;
    place.pops[0].cells.women.adults = 10;
    place.pops[0].workers = 20;
    place.pops[0].dependents = 0;
    place.pops[0].stock.fill(0);
    let oats = good(&rules, "oats");
    let house = add_building(&rules, &mut place, "farm", 1);
    let mut accounts = empty_storehouse_accounts(&rules, 1);
    accounts.pops[0][oats] = 1;
    place.buildings[house].storehouse_accounts = Some(accounts);
    place.pops[0].consumption.sustainability = Some(1_000_000);
    place_births::plan(
        &rules,
        &mut place,
        &[population::Population::default()],
        0,
        false,
    )
    .unwrap();
    let with_account = place.pops[0].delivery_plan.daily_millionths;
    let account = place.buildings[house].storehouse_accounts.take().unwrap();
    place.pops[0].stock[oats] = account.pops[0][oats];
    place_births::plan(
        &rules,
        &mut place,
        &[population::Population::default()],
        0,
        false,
    )
    .unwrap();
    assert_eq!(place.pops[0].delivery_plan.daily_millionths, with_account);
    place.pops[0].consumption.sustainability = Some(0);
    place_births::plan(
        &rules,
        &mut place,
        &[population::Population::default()],
        0,
        false,
    )
    .unwrap();
    assert!(place.pops[0].delivery_plan.daily_millionths < with_account);
    let before = place.clone();
    assert!(place_births::plan(&rules, &mut place, &[], 0, false).is_err());
    assert_eq!(place, before);
}
