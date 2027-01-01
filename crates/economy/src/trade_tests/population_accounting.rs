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
    assert_eq!(trade::take_days_away(&mut place, building), vec![3]);
    assert_eq!(trade::take_days_away(&mut place, building), vec![0]);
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
fn daily_sick_work_combines_conditions_and_reduces_payday_days() {
    let rules = herd_rules();
    let mut place = place(&rules, 1);
    only_workers(&mut place, PEASANT, 10);
    place.pops[PEASANT].cells = population::Population::default();
    place.pops[PEASANT].cells.men.adults = 10;
    let building = farm_workers(&rules, &mut place, PEASANT, 10);
    let adult = deaths::DeathPlans::index(population::Sex::Man, population::Stage::Adult);
    let mut tb = disease::DiseaseTrack {
        introduction_ppm: 1_000_000,
        cells: std::array::from_fn(|_| disease::DiseaseCell::default()),
    };
    tb.cells[adult] = disease::DiseaseCell::new(8, 2, 0);
    place.pops[PEASANT]
        .disease_state
        .diseases
        .insert("tuberculosis".into(), tb);
    place.pops[PEASANT].disease_state.plague[adult] = disease::PlagueCell::new(10, 0, 0, 0);
    let mut cells = std::array::from_fn(|_| {
        population::Memberships::new(0, vec![vec![0, 0], vec![0, 0, 0]]).unwrap()
    });
    cells[adult] = population::Memberships::new(10, vec![vec![9, 1], vec![9, 0, 1]]).unwrap();
    place.pops[PEASANT].condition_states = Some(
        conditions::ConditionStates::new(vec!["cancer".into(), "haemochromatosis".into()], cells)
            .unwrap(),
    );
    let mut live = state_of(place.clone());
    run_daily_economy(&rules, &mut live, at(2, 12)).unwrap();
    assert_eq!(
        live.places[0].pops[PEASANT]
            .consumption
            .sick_share_millionths,
        170_650
    );
    let mut bytes = Vec::new();
    live.encode(&mut bytes).unwrap();
    let loaded = EconomyState::decode(&mut Reader::new(&bytes)).unwrap();
    assert_eq!(
        loaded.places[0].pops[PEASANT]
            .consumption
            .sick_share_millionths,
        170_650
    );
    assert_eq!(
        live.places[0].trade.sick_days_millionths[&(u32::try_from(building).unwrap(), 0)],
        1_706_500
    );
    for _ in 0..2 {
        trade::accumulate_sick_days(&rules, &mut place).unwrap();
    }
    assert_eq!(
        place.trade.sick_days_millionths[&(u32::try_from(building).unwrap(), 0)],
        3_413_000
    );
    assert_eq!(trade::take_days_away(&mut place, building), vec![3]);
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
            count: 1,
            by_building: vec![(id, 1)],
            rows: vec![away::AwayRow {
                building: Some(id),
                job: Some("field_hands".into()),
                sex: population::Sex::Man,
                count: 1,
                flagged: 0,
                disease: BTreeMap::new(),
                conditions: BTreeMap::new(),
                plague: [1, 0, 0, 0],
            }],
            started: 0,
            done: 1,
            paid: vec![],
        }),
        given_up: None,
    });
    trade::count_days_away(&mut place);
    trade::accumulate_sick_days(&rules, &mut place).unwrap();
    assert_eq!(place.trade.sick_days_millionths[&(id, 0)], 1_535_850);
    assert_eq!(trade::take_days_away(&mut place, building), vec![2]);
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "The same saved departure exercises work, sickness and manager pooling across reload."
)]
fn ck519_attendance_keeps_job_days_sickness_and_reload() {
    let rules = herd_rules();
    let mut place = place(&rules, 2);
    let building = farm_workers(&rules, &mut place, 0, 4);
    let definition = rules
        .buildings
        .iter()
        .find(|kind| kind.id == "farm")
        .unwrap();
    let method = definition
        .methods
        .iter()
        .position(|method| method.jobs.iter().any(|job| job.id == "peasant_labour"))
        .unwrap();
    place.buildings[building].levels = 1;
    place.buildings[building].method_levels[method] = 1;
    tests::sync_levels(&rules, &mut place.buildings[building]);
    place.buildings[building].employment[1]
        .jobs
        .insert("manager".into(), 1);
    place.buildings[building].employment[1].workers = 1;
    place.pops[0].consumption.sick_share_millionths = 500_000;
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
            count: 1,
            by_building: vec![(id, 1)],
            rows: vec![away::AwayRow {
                building: Some(id),
                job: Some("peasant_labour".into()),
                sex: population::Sex::Man,
                count: 1,
                flagged: 0,
                disease: BTreeMap::new(),
                conditions: BTreeMap::new(),
                plague: [1, 0, 0, 0],
            }],
            started: 0,
            done: 1,
            paid: vec![],
        }),
        given_up: None,
    });
    let today = daily_production::sample_attendance(&mut place, true).unwrap();
    let labour = (id, 0, "peasant_labour".to_owned());
    let manager = (id, 1, "manager".to_owned());
    assert_eq!(today[&labour], 1_500_000);
    assert_eq!(today[&manager], 1_000_000);
    let definition = rules
        .buildings
        .iter()
        .find(|kind| kind.id == "farm")
        .unwrap();
    let levels = working_method_levels(&place.buildings[building]).unwrap();
    let pools = level_job_pools(definition, &levels).unwrap();
    let staffed = daily_production::pooled_effective_days(id, &pools, &today).unwrap();
    let labour_pool = pools
        .iter()
        .position(|pool| pool.job.id == "peasant_labour")
        .unwrap();
    assert_eq!(staffed[labour_pool], 1_500_000);
    let mut managed_definition = definition.clone();
    for method in &mut managed_definition.methods {
        for job in &mut method.jobs {
            job.manager = job.id == "peasant_labour";
        }
    }
    let managed_pools = level_job_pools(&managed_definition, &levels).unwrap();
    let mut half_sick = today.clone();
    half_sick.insert(labour.clone(), 500_000);
    let managed_days =
        daily_production::pooled_effective_days(id, &managed_pools, &half_sick).unwrap();
    assert_eq!(
        daily_production::effective_manager_factor(
            &managed_definition,
            &place.buildings[building],
            &managed_pools,
            &managed_days,
        ),
        Some(1000 - u64::from(managed_definition.penalty_pm) / 2)
    );
    assert_eq!(place.trade.worked_days_millionths[&labour], 1_500_000);
    assert_eq!(place.trade.worked_days_millionths[&manager], 1_000_000);
    // The sick share belongs to the pop, not the trade ledger: a full world
    // reload must retain the next day's effective attendance as well.
    let world = fixtures::world(vec![place.clone()]);
    let mut restored = EconomyState::from_bytes(&world.to_bytes().unwrap()).unwrap();
    let mut without_reload = place.clone();
    let reloaded_days =
        daily_production::sample_attendance(&mut restored.places[0], false).unwrap();
    let original_days = daily_production::sample_attendance(&mut without_reload, false).unwrap();
    assert_eq!(reloaded_days, original_days);
    assert_eq!(reloaded_days[&labour], 1_500_000);
    let mut bytes = Vec::new();
    place.trade.encode(&mut bytes).unwrap();
    place.trade = PlaceTrade::decode(&mut Reader::new(&bytes)).unwrap();
    daily_production::sample_attendance(&mut place, false).unwrap();
    assert_eq!(place.trade.worked_days_millionths[&labour], 3_000_000);
    assert_eq!(place.trade.worked_days_millionths[&manager], 2_000_000);
    daily_production::sample_attendance(&mut place, true).unwrap();
    assert_eq!(place.trade.worked_days_millionths[&labour], 1_500_000);
    let before = place.trade.worked_days_millionths.clone();
    place.pops[0].consumption.sick_share_millionths = 1_000_001;
    assert!(daily_production::sample_attendance(&mut place, true).is_err());
    assert_eq!(place.trade.worked_days_millionths, before);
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

#[test]
fn displayed_fuel_days_walk_seasonal_need_and_include_the_pop_account() {
    let mut rules = herd_rules();
    let mut place = place(&rules, 1);
    place.pops[0].workers = 1;
    place.pops[0].dependents = 0;
    place.pops[0].stock.fill(0);
    place.pops[0].consumption.hearth_milli = 2_500;
    place.pops[0].consumption.comfort_milli = 1_000;
    let kind = rules
        .pop_types
        .iter_mut()
        .find(|kind| kind.id == place.pops[0].kind)
        .unwrap();
    kind.fuel_need_milli_day = 100;
    kind.fuel_heat_micro_per_degree_day = 2_400_000;
    place.dh_month_days = vec![30; 12];
    place.dh_months = vec![0; 12];
    place.dh_months[1] = 300;
    let storehouse = add_building(&rules, &mut place, "storehouse", 1);
    let mut stock = vec![0; rules.goods.len()];
    stock[good(&rules, "hardwood")] = 4;
    place.buildings[storehouse].storehouse_accounts = Some(StorehouseAccounts {
        pops: vec![stock],
        communal: vec![0; rules.goods.len()],
    });
    // 5,500 survival heat pays 3,000 for the first month, then 2,500/6,000 of 30 days.
    assert_eq!(fuel::holding_days(&rules, &place, 0), Some(42));
    place.pops[0].consumption.comfort_milli = 0;
    assert_eq!(fuel::holding_days(&rules, &place, 0), Some(47));
}

#[test]
fn displayed_clothing_holding_includes_the_pop_account() {
    let rules = herd_rules();
    let mut place = place(&rules, 1);
    place.pops[0].stock.fill(0);
    place.pops[0].clothing_state.balance_tenths = 15;
    let (index, garment) = rules
        .goods
        .iter()
        .enumerate()
        .find(|(_, good)| good.clothing_person_days > 0)
        .unwrap();
    let storehouse = add_building(&rules, &mut place, "storehouse", 1);
    let mut stock = vec![0; rules.goods.len()];
    stock[index] = 2;
    place.buildings[storehouse].storehouse_accounts = Some(StorehouseAccounts {
        pops: vec![stock],
        communal: vec![0; rules.goods.len()],
    });
    assert_eq!(
        clothing::holding_with_accounts(&rules, &place, 0).unwrap(),
        15 + u128::from(garment.clothing_person_days) * 20
    );
}
