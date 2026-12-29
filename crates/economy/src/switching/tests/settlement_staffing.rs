//! Settlement staffing.

use super::*;

#[test]
fn look_forecasts_changed_job_capacity_and_new_jobs() {
    let (rules, mut place) = fixture(100, "oats");
    let def = rules
        .buildings
        .iter()
        .find(|kind| kind.id == "monastery")
        .unwrap();
    let building = &mut place.buildings[0];
    building.method_levels = vec![1, 1];
    building.method_levels.resize(def.methods.len(), 0);
    building.employment[0].jobs = BTreeMap::from([
        ("prior".into(), 2),
        ("monks".into(), 5),
        ("field_hands".into(), 5),
    ]);
    let mut target = vec![0; def.methods.len()];
    target[0] = 2;
    assert_eq!(
        forecast_staffing(def, building, &def.methods[0], "oats", &target).unwrap(),
        (5, 10)
    );
    assert_eq!(
        forecast_staffing(def, building, &def.methods[0], "honey", &target).unwrap(),
        (5, 10)
    );
}

#[test]
fn forecast_adds_hiring_only_after_exact_transfers() {
    let (mut rules, mut place) = fixture(100, "oats");
    let holding = rules
        .buildings
        .iter_mut()
        .find(|b| b.id == "monastery")
        .unwrap();
    holding.methods.truncate(2);
    holding.herds.clear();
    let def = rules
        .buildings
        .iter()
        .find(|b| b.id == "monastery")
        .unwrap();
    place.pops[0].kind = "labourer".into();
    place.pops[1].kind = "clergy".into();
    let count = place.buildings.len();
    for pop in &mut place.pops {
        pop.employment.resize(count, crate::Employment::default());
    }
    let building = &mut place.buildings[0];
    building.kind = "monastery".into();
    building.levels = 1;
    building.method_levels = vec![0, 1];
    building.level_records = vec![crate::tests::level(0, 1, None, 13)].into();
    building.production_carries = vec![vec![0; rules.goods.len()]; 2];
    building.herds.clear();
    for entry in &mut building.employment {
        entry.jobs.clear();
        entry.workers = 0;
    }
    building.employment[0].jobs.insert("fishers".into(), 2);
    building.employment[0].workers = 2;
    building.employment[1].jobs.insert("monks".into(), 4);
    building.employment[1].workers = 4;
    let (pools, forecast, factor) =
        projected_staffing(&rules, &place, &place.buildings[0], def, &[1, 0]).unwrap();
    let field = pools
        .iter()
        .position(|p| p.job.id == "field_hands")
        .unwrap();
    assert_eq!(forecast[field], Fraction::integer(3));
    assert_eq!(factor, Fraction::integer(1000));
    let land = LandCounts {
        land_cells: BTreeMap::from([("pasture".into(), 10)]),
        fertility_pm: BTreeMap::from([("pasture".into(), 10_000)]),
        fertile_cells: 10,
        fertile_cells_by_terrain: BTreeMap::from([("pasture".into(), 10)]),
        sea: 10,
        ..Default::default()
    };
    let looked = test_look_in_year(
        &rules,
        &place,
        &land,
        0,
        5,
        Some(768),
        &vec![1000; rules.goods.len()],
        &BTreeMap::from([("oats".into(), 1_000_000)]),
    )
    .unwrap();
    let candidate = looked.moves.iter().find(|item| item.method == 0).unwrap();
    // Three forecast field hands with the transferred prior at full manager coverage.
    assert_eq!(candidate.switching, Fraction::integer(540_000));
    let mut exact = place.buildings[0].clone();
    exact.method_levels = vec![1, 0];
    trim_jobs(
        &rules,
        &place.prices_milli,
        &mut place.pops,
        &mut exact,
        def,
        0,
    )
    .unwrap();
    assert_eq!(exact.employment[0].jobs.get("field_hands"), Some(&2));
}

#[test]
fn empty_building_forecast_shares_unemployed_workers_between_jobs() {
    let (rules, mut place) = fixture(100, "oats");
    let mut def = rules
        .buildings
        .iter()
        .find(|item| item.id == "farm")
        .unwrap()
        .clone();
    let job = |id: &str, manager| crate::ProductionJob {
        activity: 2,
        sex_max: None,
        sex_target: None,
        id: id.into(),
        places: 1,
        pop_types: vec!["peasant".into()],
        wage_weight_pm: 1000,
        manager,
    };
    def.methods[0].jobs = vec![job("maker", false), job("steward", true)];
    place.buildings.truncate(1);
    for pop in &mut place.pops {
        pop.kind = "peasant".into();
        pop.workers = 0;
        pop.employment = vec![crate::Employment::default()];
    }
    place.pops[0].workers = 1;
    let building = &mut place.buildings[0];
    building.levels = 0;
    building.level_records.clear();
    building.method_levels.fill(0);
    building.employment = vec![crate::Employment::default(); place.pops.len()];
    let mut levels = vec![0; def.methods.len()];
    levels[0] = 1;
    let (pools, forecast, _) =
        projected_staffing(&rules, &place, &place.buildings[0], &def, &levels).unwrap();
    assert_eq!(pools[0].job.id, "steward");
    assert_eq!(forecast, vec![Fraction::integer(1), Fraction::integer(0)]);
    place.pops[0].workers = 2;
    let (_, forecast, _) =
        projected_staffing(&rules, &place, &place.buildings[0], &def, &levels).unwrap();
    assert_eq!(forecast, vec![Fraction::integer(1), Fraction::integer(1)]);
    assert!(
        place.buildings[0]
            .employment
            .iter()
            .all(|entry| entry.workers == 0)
    );
}

#[test]
fn replacing_multiple_levels_rebuilds_one_final_pool_and_renumbers() {
    let (rules, mut place) = fixture(100, "oats");
    let def = rules
        .buildings
        .iter()
        .find(|item| item.id == "farm")
        .unwrap();
    let mut record = place.buildings[0].level_records[0].clone();
    record.number = 1;
    place.buildings[0].level_records.push(record);
    place.buildings[0].levels = 2;
    place.buildings[0].units = 10;
    place.buildings[0].method_levels[0] = 2;
    test_offers(def, &mut place.buildings[0]);
    replace_levels(
        &rules,
        &mut place.pops,
        &mut place.buildings,
        def,
        0,
        &[0, 1],
        &[level_group(1, &[None])],
        768,
        5,
        &place.prices_milli,
        &crate::FarmlandQuality::uniform(1000),
        None,
        &place.waters,
        None,
    )
    .unwrap();
    let building = &place.buildings[0];
    assert_eq!(building.levels, 1);
    assert_eq!(building.units, 10);
    assert_eq!(building.method_levels[1], 1);
    assert_eq!(building.method_levels.iter().sum::<u32>(), 1);
    assert_eq!(building.level_records[0].number, 0);
    assert_eq!(building.level_records[0].last_switch, Some((768, 5)));
    assert_eq!(building.level_records[0].paydays, 13);
}

#[test]
fn forecast_manager_penalty_uses_the_same_floor_as_payday() {
    let (rules, mut place) = fixture(100, "oats");
    let mut def = rules
        .buildings
        .iter()
        .find(|b| b.id == "monastery")
        .unwrap()
        .clone();
    let mut ordinary = def.methods[0]
        .jobs
        .iter()
        .find(|j| j.id == "field_hands")
        .unwrap()
        .clone();
    ordinary.places = 3;
    let manager = def.methods[0]
        .jobs
        .iter()
        .find(|j| j.id == "prior")
        .unwrap()
        .clone();
    def.methods[0].jobs = vec![ordinary.clone()];
    def.methods[1].jobs = vec![ordinary, manager];
    place.pops[0].kind = "labourer".into();
    for pop in &mut place.pops {
        pop.employment.resize(2, crate::Employment::default());
    }
    let building = &mut place.buildings[0];
    building.levels = 1;
    building.method_levels = vec![1, 0];
    for entry in &mut building.employment {
        entry.jobs.clear();
        entry.workers = 0;
    }
    building.employment[0].jobs.insert("field_hands".into(), 1);
    building.employment[0].workers = 1;
    let (_, _, factor) =
        projected_staffing(&rules, &place, &place.buildings[0], &def, &[0, 1]).unwrap();
    assert_eq!(factor, Fraction::integer(667));
}

#[test]
fn manager_first_transfer_fills_manager_before_herder() {
    let (mut rules, mut place) = fixture(100, "oats");
    let index = rules
        .buildings
        .iter()
        .position(|building| building.id == "demesne")
        .unwrap();
    let herder = rules.buildings[index]
        .methods
        .iter()
        .find(|method| method.herding.as_deref() == Some("cattle"))
        .unwrap()
        .jobs[0]
        .clone();
    let mut target = rules.buildings[index].methods[0].clone();
    target.id = "target".into();
    target.jobs.retain(|job| job.id == "steward");
    target.jobs.push(herder);
    target.annual_output = BTreeMap::from([("oats".into(), 100)]);
    target.made_by = BTreeMap::from([("oats".into(), "herder".into())]);
    let mut source = target.clone();
    source.id = "source".into();
    source.jobs.retain(|job| job.id == "steward");
    let mut old = source.jobs[0].clone();
    old.id = "old".into();
    old.manager = false;
    old.places = 2;
    source.jobs.push(old);
    rules.buildings[index].methods = vec![source, target];
    let def = &rules.buildings[index];
    place.pops[0].kind = "labourer".into();
    for pop in &mut place.pops {
        pop.employment.resize(2, crate::Employment::default());
    }
    let building = &mut place.buildings[0];
    building.kind = "demesne".into();
    building.levels = 1;
    building.method_levels = vec![1, 0];
    building.level_records = vec![crate::tests::level(0, 0, Some("pasture"), 13)].into();
    for entry in &mut building.employment {
        entry.jobs.clear();
        entry.workers = 0;
    }
    building.employment[0].jobs.insert("old".into(), 2);
    building.employment[0].workers = 2;
    let original = building.clone();
    let mut exact = original.clone();
    exact.method_levels = vec![0, 1];
    trim_jobs(
        &rules,
        &place.prices_milli,
        &mut place.pops,
        &mut exact,
        def,
        0,
    )
    .unwrap();
    assert_eq!(exact.employment[0].jobs.get("steward"), Some(&1));
    assert_eq!(exact.employment[0].jobs.get("herder"), Some(&1));
    let (_, _, factor) = projected_staffing(&rules, &place, &original, def, &[0, 1]).unwrap();
    assert_eq!(factor, Fraction::integer(1000));
}

#[test]
fn monastery_switches_transfer_staff_and_start_by_growth_flag() {
    let (rules, mut place) = fixture(100, "oats");
    let def = rules
        .buildings
        .iter()
        .find(|b| b.id == "monastery")
        .unwrap();
    assert!(def.methods[0].grows);
    assert!(!def.methods[1].grows);
    place.pops[0].kind = "labourer".into();
    let count = place.buildings.len();
    for pop in &mut place.pops {
        pop.employment.resize(count, crate::Employment::default());
    }
    let building = &mut place.buildings[0];
    building.kind = "monastery".into();
    building.levels = 1;
    building.method_levels = vec![0, 1];
    building.method_levels.resize(def.methods.len(), 0);
    building.production_carries = vec![vec![0; rules.goods.len()]; def.methods.len()];
    building.level_records = vec![crate::tests::level(0, 1, None, 13)].into();
    building.level_records[0].unpaid_work = seasonal_accounts(&rules, def, &def.methods[1]);
    assert!(building.level_records[0].unpaid_work.is_empty());
    building.herds.fill(0);
    for entry in &mut building.employment {
        entry.jobs.clear();
        entry.workers = 0;
    }
    building.employment[0].jobs.insert("fishers".into(), 5);
    building.employment[0].workers = 5;
    let z = Fraction::integer(0);
    let mut entry = MoveLook {
        level: 0,
        method: 0,
        ground: Some("pasture".into()),
        plan: None,
        staying: z.clone(),
        switching: z.clone(),
        unpaid: z.clone(),
        slow_start: z.clone(),
        herd_cost: z.clone(),
        surplus: SignedFraction::difference(&z, &z),
        makes_more: true,
        keeps_food: true,
    };
    let mut ledger =
        crate::PlaceProductionLedger::new(&place.id, rules.goods.len(), rules.herd_species.len());
    test_make_move(&rules, &mut place, 0, &entry, 768, 5, 1000, &mut ledger).unwrap();
    let building = &place.buildings[0];
    assert_eq!(building.employment[0].jobs.get("field_hands"), Some(&5));
    assert_eq!(building.employment[0].workers, 5);
    assert_eq!(building.level_records[0].paydays, 0);
    assert!(
        !building.level_records[0]
            .unpaid_work
            .contains_key("white_fish")
    );
    entry.method = 1;
    entry.ground = None;
    test_make_move(&rules, &mut place, 0, &entry, 768, 6, 1000, &mut ledger).unwrap();
    let building = &place.buildings[0];
    assert_eq!(building.employment[0].jobs.get("fishers"), Some(&5));
    assert_eq!(building.employment[0].workers, 5);
    assert_eq!(building.level_records[0].paydays, 13);
    assert!(building.level_records[0].unpaid_work.is_empty());
}

#[test]
fn transfer_fills_existing_job_and_leaves_ineligible_workers_unemployed() {
    let (rules, mut place) = fixture(100, "oats");
    let def = rules
        .buildings
        .iter()
        .find(|b| b.id == "monastery")
        .unwrap();
    place.pops[0].kind = "labourer".into();
    place.pops[1].kind = "noble".into();
    let count = place.buildings.len();
    for pop in &mut place.pops {
        pop.employment.resize(count, crate::Employment::default());
    }
    let building = &mut place.buildings[0];
    building.method_levels = vec![2, 0];
    building.method_levels.resize(def.methods.len(), 0);
    for entry in &mut building.employment {
        entry.jobs.clear();
        entry.workers = 0;
    }
    building.employment[0].jobs =
        BTreeMap::from([("field_hands".into(), 5), ("fishermen".into(), 5)]);
    building.employment[0].workers = 10;
    building.employment[1].jobs.insert("fishermen".into(), 1);
    building.employment[1].workers = 1;
    trim_jobs(
        &rules,
        &place.prices_milli,
        &mut place.pops,
        building,
        def,
        0,
    )
    .unwrap();
    assert_eq!(building.employment[0].jobs.get("field_hands"), Some(&10));
    assert_eq!(building.employment[1].workers, 0);
    assert_eq!(place.pops[1].employment[0].workers, 0);
}

#[test]
fn released_workers_skip_a_job_below_their_minimum() {
    let (mut rules, mut place) = fixture(100, "oats");
    rules
        .pop_types
        .iter_mut()
        .find(|pop| pop.id == "labourer")
        .unwrap()
        .min_wage_pm = 1000;
    place.pops[0].kind = "labourer".into();
    place.pops[0].workers = 10;
    place.pops[0].consumption.necessities_pm = 1000;
    place.pops[0].consumption.food_part_pm = 1000;
    place.prices_milli = rules
        .goods
        .iter()
        .map(|good| good.base_price * 1000)
        .collect();
    assert!(
        crate::wages::pop_minimum_wage(&rules, &place.prices_milli, &place.pops[0], "labourer")
            .unwrap()
            > 0
    );
    let def = rules
        .buildings
        .iter()
        .find(|b| b.id == "monastery")
        .unwrap();
    let building = &mut place.buildings[0];
    building.method_levels = vec![2, 0];
    building.method_levels.resize(def.methods.len(), 0);
    for entry in &mut building.employment {
        entry.jobs.clear();
        entry.workers = 0;
    }
    building.employment[0].jobs =
        BTreeMap::from([("field_hands".into(), 5), ("fishermen".into(), 5)]);
    building.employment[0].workers = 10;
    building.wage_offers.insert("field_hands".into(), 0);
    // Another household owns it: an owner's workers would take the job (CK-700).
    building.heir = Some(1);
    place.pops[1].dependents = 1;
    trim_jobs(
        &rules,
        &place.prices_milli,
        &mut place.pops,
        building,
        def,
        0,
    )
    .unwrap();
    assert_eq!(building.employment[0].jobs.get("field_hands"), Some(&5));
    assert_eq!(building.employment[0].workers, 5);
}

#[test]
fn released_fishermen_fill_new_field_hand_places() {
    let (rules, mut place) = fixture(100, "oats");
    let def = rules
        .buildings
        .iter()
        .find(|b| b.id == "monastery")
        .unwrap();
    place.pops[0].kind = "labourer".into();
    let count = place.buildings.len();
    for pop in &mut place.pops {
        pop.employment.resize(count, crate::Employment::default());
    }
    let building = &mut place.buildings[0];
    building.method_levels = vec![1, 0];
    building.method_levels.resize(def.methods.len(), 0);
    building.employment[0].jobs.clear();
    building.employment[0].jobs.insert("fishermen".into(), 5);
    building.employment[0].workers = 5;
    trim_jobs(
        &rules,
        &place.prices_milli,
        &mut place.pops,
        building,
        def,
        0,
    )
    .unwrap();
    assert_eq!(building.employment[0].jobs.get("field_hands"), Some(&5));
    assert_eq!(building.employment[0].workers, 5);
}

#[test]
fn a_switch_releases_excess_job_workers_in_pop_order() {
    let (rules, mut place) = fixture(100, "oats");
    let definition = rules
        .buildings
        .iter()
        .find(|kind| kind.id == "monastery")
        .unwrap();
    let count = place.buildings.len();
    let building = &mut place.buildings[0];
    building.method_levels = vec![1, 0];
    building.method_levels.resize(definition.methods.len(), 0);
    for index in 0..2 {
        building.employment[index]
            .jobs
            .insert("field_hands".into(), 4);
        building.employment[index].workers = 4;
        place.pops[index]
            .employment
            .resize(count, crate::Employment::default());
    }
    trim_jobs(
        &rules,
        &place.prices_milli,
        &mut place.pops,
        &mut place.buildings[0],
        definition,
        0,
    )
    .unwrap();
    assert_eq!(place.buildings[0].employment[0].jobs["field_hands"], 2);
    assert_eq!(place.buildings[0].employment[1].jobs["field_hands"], 3);
    assert_eq!(place.pops[1].employment[0].jobs["field_hands"], 3);
}
