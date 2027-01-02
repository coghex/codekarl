//! Home population, sickness attendance, and household readouts.

use super::*;

#[test]
fn home_census_excludes_named_people_and_each_away_sex_including_flagged() {
    use crate::population::{Population, Sex};
    let mut cells = Population::default();
    cells.men.adults = 10;
    cells.women.adults = 8;
    cells.women.children = 3;
    let mut named = Population::default();
    named.men.adults = 2;
    named.women.children = 1;
    let row = |sex, count, flagged| away::AwayRow {
        building: None,
        job: None,
        sex,
        count,
        flagged,
        disease: BTreeMap::new(),
        conditions: BTreeMap::new(),
        plague: [count, 0, 0, 0],
    };
    let mut trade = PlaceTrade::default();
    trade.jobs.push(Job {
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
            count: 5,
            by_building: vec![],
            rows: vec![row(Sex::Man, 3, 1), row(Sex::Woman, 2, 0)],
            started: 0,
            done: 1,
            paid: vec![],
        }),
        given_up: None,
    });
    let home = trade.anonymous_at_home(0, &cells, &named).unwrap();
    assert_eq!(
        (home.men.adults, home.women.adults, home.women.children),
        (5, 6, 2)
    );
    assert_eq!(
        trade
            .anonymous_at_home(1, &cells, &named)
            .unwrap()
            .men
            .adults,
        8
    );
    trade.jobs[0].hands.as_mut().unwrap().count = 6;
    assert!(trade.anonymous_at_home(0, &cells, &named).is_none());
}

#[test]
fn sick_person_days_survive_save_and_floor_once_at_payday() {
    let rules = herd_rules();
    let mut place = place(&rules, 1);
    let building = add_building(&rules, &mut place, "farm", 1);
    for _ in 0..6 {
        assert!(place.trade.accrue_sick_days(building, 0, 250_000));
    }
    place
        .trade
        .days_away
        .insert((u32::try_from(building).unwrap(), 0), 2);
    let mut bytes = Vec::new();
    place.trade.encode(&mut bytes).unwrap();
    place.trade = PlaceTrade::decode(&mut Reader::new(&bytes)).unwrap();
    assert_eq!(
        trade::attendance::take_days_away(&mut place, building),
        vec![3]
    );
    assert_eq!(
        trade::attendance::take_days_away(&mut place, building),
        vec![0]
    );
}

/// CK-538 review 3: the anaemia work penalty is read from the whole iron store with one rounding, at the work consumer.
#[test]
fn the_anaemia_work_penalty_is_not_rounded_through_its_shortage() {
    let mut rules = herd_rules();
    // A threshold of 300 per mille, a maximum penalty of 3 per mille and an iron store of 50,000 millionths: the
    // shortage is exactly 5/6 and the penalty 2.5 per mille, which the consumer rounds to 3 (a shortage rounded to
    // 833,333 first gives 2.499999 and so 2).
    rules.food_energy.anaemia_threshold_pm = 300;
    rules.food_energy.anaemia_work_pm = 3;
    let mut place = place(&rules, 1);
    only_workers(&mut place, PEASANT, 10);
    place.pops[PEASANT].cells = population::Population::default();
    place.pops[PEASANT].cells.men.adults = 10;
    farm_workers(&rules, &mut place, PEASANT, 10);
    let adult = deaths::DeathPlans::index(population::Sex::Man, population::Stage::Adult);
    let mut tb = disease::DiseaseTrack {
        introduction_ppm: 0,
        cells: std::array::from_fn(|_| disease::DiseaseCell::default()),
    };
    tb.cells[adult] = disease::DiseaseCell::new(10, 0, 0);
    place.pops[PEASANT]
        .disease_state
        .diseases
        .insert("tuberculosis".into(), tb);
    place.pops[PEASANT].disease_state.plague[adult] = disease::PlagueCell::new(10, 0, 0, 0);
    place.pops[PEASANT].consumption.nutrients.units[2] = 50_000;
    trade::accumulate_sick_days(&rules, &mut place).unwrap();
    assert_eq!(place.pops[PEASANT].consumption.sick_share_millionths, 3_000);
}

#[test]
fn ck519_aggregate_employed_hands_without_job_rows_are_refused() {
    let rules = herd_rules();
    let mut place = place(&rules, 1);
    only_workers(&mut place, 0, 1);
    let building = farm_workers(&rules, &mut place, 0, 1);
    let held = [(u32::try_from(building).unwrap(), 1)];
    assert!(!away::valid_rows(
        &place.pops[0].disease_state,
        None,
        &[],
        1,
        &held
    ));
    assert!(trade::reserve_hands(&rules, &mut place, 0, 1).is_err());
    assert!(away::valid_rows(
        &place.pops[0].disease_state,
        None,
        &[],
        1,
        &[]
    ));
}

#[test]
fn heavy_work_uses_pooled_sex_rates_and_excludes_held_hands() {
    let mut rules = demography_fixture_rules();
    let fowling = fixtures::shipped()
        .buildings
        .iter()
        .find(|b| b.id == "farm")
        .unwrap()
        .methods
        .iter()
        .find(|m| m.id == "seabird_fowling")
        .unwrap()
        .clone();
    rules
        .buildings
        .iter_mut()
        .find(|b| b.id == "farm")
        .unwrap()
        .methods[1] = fowling;
    let mut place = place(&rules, 1);
    let building = add_building(&rules, &mut place, "farm", 4);
    place.buildings[building].method_levels = vec![1, 3, 0, 0];
    place.buildings[building].employment[0].workers = 20;
    place.buildings[building].employment[0]
        .sex_jobs
        .insert("peasant_labour".into(), SexCounts { men: 10, women: 10 });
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
                flagged: 1,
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
    let heavy = condition_start::heavy_work_at_home(&rules, &place, 0).unwrap();
    assert_eq!((heavy.men, heavy.women), (9, 10));
    place.buildings[building].method_levels = vec![1, 0, 0, 0];
    let heavy = condition_start::heavy_work_at_home(&rules, &place, 0).unwrap();
    assert_eq!((heavy.men, heavy.women), (9, 0));
}

#[test]
fn displayed_workforce_excludes_named_and_away_people_by_sex() {
    use population::Sex;
    let rules = herd_rules();
    let mut place = place(&rules, 1);
    place.pops[0].cells.men.adults = 5;
    place.pops[0].cells.women.adults = 4;
    place.pops[0].workers = 9;
    let building = add_building(&rules, &mut place, "farm", 1);
    place.buildings[building].method_levels[0] = 1;
    let entry = &mut place.buildings[building].employment[0];
    assert!(entry.add_sex_job("peasant_labour", Sex::Man, 2));
    assert!(entry.add_sex_job("peasant_labour", Sex::Woman, 2));
    place.pops[0].employment[building] = entry.clone();
    let row = |sex, flagged| away::AwayRow {
        building: Some(u32::try_from(building).unwrap()),
        job: Some("peasant_labour".into()),
        sex,
        count: 1,
        flagged,
        disease: BTreeMap::new(),
        conditions: BTreeMap::new(),
        plague: [1, 0, 0, 0],
    };
    place.trade.jobs.push(Job {
        number: 1,
        pop: 0,
        kind: JobKind::Held { origin: vec![] },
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
            by_building: vec![(u32::try_from(building).unwrap(), 2)],
            rows: vec![row(Sex::Man, 1), row(Sex::Woman, 0)],
            started: 0,
            done: 100,
            paid: vec![],
        }),
        given_up: None,
    });
    let mut named = population::Population::default();
    named.men.adults = 1;
    let (employed, free) = place_ageing::home_workforce(&rules, &place, 0, &named).unwrap();
    assert_eq!(employed, SexCounts { men: 2, women: 1 });
    assert_eq!(free, SexCounts { men: 1, women: 2 });
}
