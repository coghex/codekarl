//! Tests for wages.

use super::*;

#[test]
fn movement_compares_each_jobs_committed_offer() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let mut state = shipped_production_fixture(&rules);
    let place = &mut state.places[0];
    place.buildings.truncate(1);
    for pop in &mut place.pops {
        pop.employment.truncate(1);
    }
    place.buildings[0].kind = "demesne".into();
    place.buildings[0].method_levels = vec![1];
    place.buildings[0].method_levels.resize(
        rules
            .buildings
            .iter()
            .find(|building| building.id == "demesne")
            .unwrap()
            .methods
            .len(),
        0,
    );
    place.buildings[0].wage_offers =
        BTreeMap::from([("steward".into(), 1500), ("field_hands".into(), 1000)]);
    place.pops[0].workers = 2;
    place.pops[0].employment[0] = Employment {
        sex_jobs: BTreeMap::new(),
        jobs: BTreeMap::from([("steward".into(), 1), ("field_hands".into(), 1)]),

        workers: 2,
        labour: BTreeMap::new(),
    };
    assert_eq!(pop_wage_per_head(&rules, place, 0).unwrap(), 1250);
    assert!(!source_can_fill(&place.pops[0], "labourer", 1100, 1250));
    assert!(source_can_fill(&place.pops[0], "labourer", 1300, 1250));
}

#[test]
fn higher_offer_quits_then_vacated_job_hires_once() {
    let (mut rules, mut state) = daily_accounting_fixture();
    rules.hire_pm = 100;
    rules.leave_pm = 1000;
    rules
        .buildings
        .iter_mut()
        .find(|b| b.id == "farm")
        .unwrap()
        .methods[0]
        .jobs[0]
        .places = 1;
    let place = &mut state.places[0];
    let mut low = place.buildings[1].clone();
    low.wage_offers.insert("peasant_labour".into(), 5_000);
    low.employment = vec![
        Employment {
            sex_jobs: BTreeMap::new(),
            jobs: BTreeMap::from([("peasant_labour".into(), 1)]),
            workers: 1,
            labour: BTreeMap::new(),
        },
        Employment::default(),
    ];
    let mut high = low.clone();
    high.wage_offers.insert("peasant_labour".into(), 10_000);
    high.employment = vec![Employment::default(); 2];
    place.buildings = vec![low, high];
    for (index, pop) in place.pops.iter_mut().enumerate() {
        pop.workers = 1;
        pop.dependents = 0;
        pop.employment = vec![
            place.buildings[0].employment[index].clone(),
            Employment::default(),
        ];
    }
    let budgets = fill_monthly_hiring(&rules, place).unwrap();
    move_open_positions_with_serial(
        &rules,
        &mut state.places,
        &mut state.next_pop_serial,
        &BTreeMap::new(),
        &[budgets],
        &BTreeMap::new(),
    )
    .unwrap();
    assert_eq!(state.places[0].buildings[1].employment[0].workers, 1);
    assert_eq!(state.places[0].buildings[0].employment[1].workers, 1);
}

#[test]
fn quit_margin_is_strict_and_zero_margin_accepts_any_improvement() {
    let (mut rules, mut state) = daily_accounting_fixture();
    let place = &mut state.places[0];
    let mut low = place.buildings[1].clone();
    low.wage_offers.insert("peasant_labour".into(), 5_000);
    low.employment = vec![
        Employment {
            sex_jobs: BTreeMap::new(),
            jobs: BTreeMap::from([("peasant_labour".into(), 1)]),
            workers: 1,
            labour: BTreeMap::new(),
        },
        Employment::default(),
    ];
    let mut high = low.clone();
    high.employment = vec![Employment::default(); 2];
    place.buildings = vec![low, high];
    place.pops[0].workers = 1;
    place.pops[0].employment = vec![
        place.buildings[0].employment[0].clone(),
        Employment::default(),
    ];
    place.pops[1].workers = 0;
    place.pops[1].dependents = 0;
    place.pops[1].employment = vec![Employment::default(); 2];
    let job = rules
        .buildings
        .iter()
        .find(|b| b.id == "farm")
        .unwrap()
        .methods[0]
        .jobs[0]
        .clone();
    let (open, _) = hire_offer_turn(&rules, place, 1, &job, 6_000, 1, 1, &mut [1, 0]).unwrap();
    assert_eq!(open, 1);
    rules.quit_margin_pm = 0;
    let (open, _) = hire_offer_turn(&rules, place, 1, &job, 5_001, 1, 1, &mut [1, 0]).unwrap();
    assert_eq!(open, 0);
    assert_eq!(place.buildings[1].employment[0].workers, 1);
}

#[test]
fn contested_intake_takes_first_quitter_before_unemployed() {
    let (rules, mut state) = daily_accounting_fixture();
    let place = &mut state.places[0];
    let mut third = place.pops[0].clone();
    third.workers = 1;
    third.dependents = 0;
    place.pops.push(third);
    let mut low = place.buildings[1].clone();
    low.wage_offers.insert("peasant_labour".into(), 5_000);
    let employed = Employment {
        sex_jobs: BTreeMap::new(),
        jobs: BTreeMap::from([("peasant_labour".into(), 1)]),
        workers: 1,
        labour: BTreeMap::new(),
    };
    low.employment = vec![employed.clone(), employed.clone(), Employment::default()];
    let mut high = low.clone();
    high.wage_offers.insert("peasant_labour".into(), 10_000);
    high.employment = vec![Employment::default(); 3];
    place.buildings = vec![low, high];
    for (index, pop) in place.pops.iter_mut().enumerate() {
        pop.workers = 1;
        pop.dependents = 0;
        pop.employment = vec![
            place.buildings[0].employment[index].clone(),
            Employment::default(),
        ];
    }
    let job = rules
        .buildings
        .iter()
        .find(|b| b.id == "farm")
        .unwrap()
        .methods[0]
        .jobs[0]
        .clone();
    let (_, budget) =
        hire_offer_turn(&rules, place, 1, &job, 10_000, 2, 1, &mut [1, 1, 1]).unwrap();
    assert_eq!(budget, 0);
    assert_eq!(place.buildings[1].employment[0].workers, 1);
    assert_eq!(place.buildings[0].employment[1].workers, 1);
    assert_eq!(unemployed_workers(place, 2).unwrap(), 1);
}

#[test]
fn workers_quit_below_minimum_without_a_leave_allowance() {
    let (mut rules, mut state) = daily_accounting_fixture();
    rules.leave_pm = 0;
    rules.pop_types[0].min_wage_pm = 1000;
    let place = &mut state.places[0];
    place.pops[1].consumption.necessities_pm = 1000;
    place.pops[1].consumption.food_part_pm = 1000;
    place.buildings[1]
        .wage_offers
        .insert("peasant_labour".into(), 0);
    let count = place.buildings[1].employment[1].jobs["peasant_labour"];
    place.buildings[1].employment[1].sex_jobs.insert(
        "peasant_labour".into(),
        SexCounts {
            men: count,
            women: 0,
        },
    );
    place.pops[1].employment[1] = place.buildings[1].employment[1].clone();
    // The first household owns the farm: an owner's workers would stay (CK-700).
    place.buildings[1].heir = Some(0);
    fill_monthly_hiring(&rules, place).unwrap();
    assert_eq!(place.buildings[1].employment[1].workers, 0);
    assert_eq!(place.pops[1].employment[1].workers, 0);
    assert!(place.buildings[1].employment[1].sex_jobs.is_empty());
}

#[test]
fn monthly_payday_deducts_trade_days_away_from_the_committed_offer() {
    let (mut rules, mut state) = daily_accounting_fixture();
    rules.seasons.insert(
        "herd_births".into(),
        vec![1000, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
    );
    let place = &mut state.places[0];
    for pop in &mut place.pops {
        pop.workers = 100;
        pop.stock.fill(0);
    }
    place.buildings[0].fee_pending = vec![0; rules.goods.len()];
    place.buildings[0].fee_carries = vec![vec![0; rules.goods.len()]; 3];
    let farm = &mut place.buildings[1];
    farm.heir = Some(0);
    farm.fee_pending = vec![0; rules.goods.len()];
    farm.herds.clear();
    farm.herd_birth_carries.clear();
    farm.herd_death_carries.clear();
    farm.herd_grazing_sums.clear();
    farm.stock.fill(0);
    farm.stock[0] = 100;
    farm.wage_offers.insert("peasant_labour".into(), 6_000);
    farm.wage_arrears.clear();
    let date = Date {
        year: 768,
        month: 10,
        day: 1,
        hour: 12,
    };
    let run = |away| {
        let mut copy = state.clone();
        if away != 0 {
            copy.places[0].trade.days_away.insert((1, 1), away);
        }
        copy.places[0]
            .trade
            .worked_days_millionths
            .insert((1, 1, "peasant_labour".to_owned()), (30 - away) * 1_000_000);
        run_closing_payday(&rules, &mut copy, date).unwrap();
        copy.places[0].pops[1].stock.iter().sum::<u64>()
    };
    // September has 30 days: the worker earns 6 units in full, or 4 for 20 staffed days.
    assert_eq!(run(0), 6);
    assert_eq!(run(10), 4);
}

#[test]
fn extinct_pop_loses_its_wage_claims_and_worked_days_at_once() {
    let (mut rules, mut state) = daily_accounting_fixture();
    rules.seasons.insert(
        "herd_births".into(),
        vec![1000, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
    );
    let place = &mut state.places[0];
    for (pop, workers) in place.pops.iter_mut().zip([100, 2]) {
        pop.workers = workers;
        pop.dependents = 0;
        pop.stock.fill(0);
    }
    place.buildings[0].fee_pending = vec![0; rules.goods.len()];
    place.buildings[0].fee_carries = vec![vec![0; rules.goods.len()]; 3];
    let farm = &mut place.buildings[1];
    farm.heir = Some(0);
    farm.fee_pending = vec![0; rules.goods.len()];
    farm.herds.clear();
    farm.herd_birth_carries.clear();
    farm.herd_death_carries.clear();
    farm.herd_grazing_sums.clear();
    farm.stock.fill(0);
    farm.stock[0] = 100;
    farm.wage_offers.insert("peasant_labour".into(), 6_000);
    farm.wage_arrears = BTreeMap::from([(1, 4_000)]);
    farm.wage_current = BTreeMap::from([(1, 3_000)]);
    farm.employment = vec![Employment::default(); 2];
    assert!(farm.employment[1].add_sex_job("peasant_labour", population::Sex::Man, 1));
    place.pops[0].employment[1] = Employment::default();
    place.pops[1].employment[1] = place.buildings[1].employment[1].clone();
    prepare_test_people(place);
    let owner_days = ((1, 0, "peasant_labour".to_owned()), 5_000_000);
    place.trade.worked_days_millionths = BTreeMap::from([
        owner_days.clone(),
        ((1, 1, "peasant_labour".to_owned()), 30_000_000),
    ]);
    validate_wage_state(&rules, &state).unwrap();
    let die = |state: &mut EconomyState| {
        place_deaths::remove_with_estates(
            &rules,
            &mut state.places[0],
            1,
            &population::Population::default(),
            population::Sex::Man,
            population::Stage::Adult,
            None,
            &mut state.contracts,
        )
        .unwrap();
    };
    // A pop that still has people keeps what it is owed.
    die(&mut state);
    assert_eq!(state.places[0].pops[1].workers, 1);
    assert_eq!(state.places[0].buildings[1].wage_arrears[&1], 4_000);
    assert_eq!(state.places[0].buildings[1].wage_current[&1], 3_000);
    assert_eq!(state.places[0].trade.worked_days_millionths.len(), 2);
    die(&mut state);
    assert_eq!(state.places[0].pops[1].workers, 0);
    validate_wage_state(&rules, &state).unwrap();
    assert!(state.places[0].buildings[1].wage_arrears.is_empty());
    assert!(state.places[0].buildings[1].wage_current.is_empty());
    assert_eq!(
        state.places[0].trade.worked_days_millionths,
        BTreeMap::from([owner_days])
    );
    let ledger = run_closing_payday(
        &rules,
        &mut state,
        Date {
            year: 768,
            month: 10,
            day: 1,
            hour: 12,
        },
    )
    .unwrap();
    assert_eq!(ledger.places[0].payday_wages.iter().sum::<u64>(), 0);
    assert_eq!(state.places[0].pops[1].stock.iter().sum::<u64>(), 0);
    assert_eq!(state.places[0].buildings[1].stock[0], 100);
    assert!(state.places[0].buildings[1].wage_arrears.is_empty());
    assert!(state.places[0].buildings[1].wage_current.is_empty());
    validate_wage_state(&rules, &state).unwrap();
}

#[test]
fn payday_pays_creditor_before_owner_and_owner_shortfall_expires() {
    let (rules, mut state) = daily_accounting_fixture();
    let place = &mut state.places[0];
    for pop in &mut place.pops {
        pop.workers = 100;
        pop.stock.fill(0);
    }
    let building = &mut place.buildings[1];
    for entry in &mut building.employment {
        entry.jobs = BTreeMap::from([("peasant_labour".into(), 1)]);
        entry.workers = 1;
    }
    building.stock.fill(0);
    building.wage_offers.insert("peasant_labour".into(), 8_000);
    let mut output = vec![0; rules.goods.len()];
    output[0] = 8;
    let def = rules.buildings.iter().find(|b| b.id == "farm").unwrap();
    let overflow = pay_committed_wages(
        &rules,
        &place.prices_milli,
        &mut place.pops,
        building,
        def,
        1,
        &output,
        &[],
        30,
        &[1000, 0],
    )
    .unwrap();
    assert!(overflow.is_empty());
    assert_eq!(place.pops[0].stock[0], 0);
    assert_eq!(place.pops[1].stock[0], 8);
    assert!(building.wage_arrears.is_empty());
}

#[test]
fn payday_settles_arrears_from_output_then_stock_before_current_wages() {
    let (rules, mut state) = daily_accounting_fixture();
    let place = &mut state.places[0];
    for pop in &mut place.pops {
        pop.workers = 100;
        pop.stock.fill(0);
    }
    let building = &mut place.buildings[1];
    for entry in &mut building.employment {
        entry.jobs = BTreeMap::from([("peasant_labour".into(), 1)]);
        entry.workers = 1;
    }
    building.stock.fill(0);
    building.stock[0] = 5;
    building.wage_offers.insert("peasant_labour".into(), 8_000);
    building.wage_arrears = BTreeMap::from([(0, 4_000), (1, 4_000)]);
    let mut output = vec![0; rules.goods.len()];
    output[0] = 3;
    let def = rules.buildings.iter().find(|b| b.id == "farm").unwrap();
    let overflow = pay_committed_wages(
        &rules,
        &place.prices_milli,
        &mut place.pops,
        building,
        def,
        1,
        &output,
        &[],
        30,
        &[0, 0],
    )
    .unwrap();
    assert!(overflow.is_empty());
    assert_eq!((place.pops[0].stock[0], place.pops[1].stock[0]), (4, 4));
    assert_eq!(building.stock[0], 0);
    assert_eq!(
        building.wage_arrears,
        BTreeMap::from([(0, 8_000), (1, 8_000)])
    );
}

#[test]
fn trade_hand_prices_the_most_held_ordinary_job_and_breaks_ties_by_pool_order() {
    let (mut rules, mut state) = daily_accounting_fixture();
    let def = rules
        .buildings
        .iter_mut()
        .find(|building| building.id == "farm")
        .unwrap();
    let mut second = def.methods[0].jobs[0].clone();
    second.id = "second_job".into();
    def.methods[0].jobs.push(second);
    let building = &mut state.places[0].buildings[1];
    building.wage_offers.insert("peasant_labour".into(), 10);
    building.wage_offers.insert("second_job".into(), 25);
    building.employment[0].jobs =
        BTreeMap::from([("peasant_labour".into(), 1), ("second_job".into(), 2)]);
    assert_eq!(trade_data::pop_wage(&rules, &state.places[0], 0), 25);
    state.places[0].buildings[1].employment[0]
        .jobs
        .insert("peasant_labour".into(), 2);
    assert_eq!(trade_data::pop_wage(&rules, &state.places[0], 0), 10);
}

#[test]
fn wage_offers_share_one_building_profit_across_levels() {
    let (mut rules, mut state) = daily_accounting_fixture();
    stock_daily_fixture_upkeep(&mut rules, &mut state);
    let def = rules.buildings.iter_mut().find(|b| b.id == "farm").unwrap();
    def.herds.clear();
    let method = &mut def.methods[0];
    method.grows = true;
    method.annual_output = BTreeMap::from([("food".to_owned(), 1200)]);
    method.jobs[0].places = 2;
    method.jobs[0].pop_types = vec!["absent".into()];
    let mut second = method.clone();
    second.id = "other".into();
    second.annual_output.insert("food".into(), 0);
    second.jobs[0].places = 1;
    def.methods.push(second);
    let building = &mut state.places[0].buildings[1];
    building.method_levels = vec![1, 1];
    building.levels = 2;
    let mut record = building.level_records[0].clone();
    record.number = 1;
    record.method = 1;
    building.level_records.push(record);
    let quality = rules.fertility_reference_pm;
    wage_offers::commit_wage_offers(
        &rules,
        &mut state.places[0],
        None,
        1,
        &FarmlandQuality::uniform(quality),
    )
    .unwrap();
    assert_eq!(
        state.places[0].buildings[1].wage_offers["peasant_labour"],
        13_333
    );
    state.places[0].buildings[1].level_records[1].paused = true;
    wage_offers::commit_wage_offers(
        &rules,
        &mut state.places[0],
        None,
        1,
        &FarmlandQuality::uniform(quality),
    )
    .unwrap();
    assert_eq!(
        state.places[0].buildings[1].wage_offers["peasant_labour"],
        20_000
    );
}

#[test]
fn committed_offers_use_last_rival_and_cap_at_profit() {
    let (mut rules, mut state) = daily_accounting_fixture();
    stock_daily_fixture_upkeep(&mut rules, &mut state);
    let def = rules.buildings.iter_mut().find(|b| b.id == "farm").unwrap();
    def.herds.clear();
    def.methods[0].grows = true;
    def.methods[0].annual_output = BTreeMap::from([("food".into(), 1200)]);
    let place = &mut state.places[0];
    let mut rival = place.buildings[1].clone();
    rival.wage_offers.insert("peasant_labour".into(), 8_000);
    place.buildings.push(rival);
    for pop in &mut place.pops {
        pop.employment.push(Employment::default());
    }
    wage_offers::commit_wage_offers(
        &rules,
        place,
        None,
        1,
        &FarmlandQuality::uniform(rules.fertility_reference_pm),
    )
    .unwrap();
    assert_eq!(place.buildings[1].wage_offers["peasant_labour"], 8_000);
    place.buildings[2]
        .wage_offers
        .insert("peasant_labour".into(), 12_000);
    wage_offers::commit_wage_offers(
        &rules,
        place,
        None,
        1,
        &FarmlandQuality::uniform(rules.fertility_reference_pm),
    )
    .unwrap();
    assert_eq!(place.buildings[1].wage_offers["peasant_labour"], 10_000);
}

#[test]
fn committed_offer_uses_household_minimum_as_a_floor() {
    let (mut rules, mut state) = daily_accounting_fixture();
    stock_daily_fixture_upkeep(&mut rules, &mut state);
    let def = rules.buildings.iter_mut().find(|b| b.id == "farm").unwrap();
    def.herds.clear();
    def.methods[0].grows = true;
    def.methods[0].annual_output = BTreeMap::from([("food".into(), 1200)]);
    let place = &mut state.places[0];
    place.pops[0].consumption.necessities_pm = 1000;
    place.pops[0].consumption.food_part_pm = 1000;
    place.pops[1].consumption.necessities_pm = 1000;
    place.pops[1].consumption.food_part_pm = 1000;
    wage_offers::commit_wage_offers(
        &rules,
        place,
        None,
        1,
        &FarmlandQuality::uniform(rules.fertility_reference_pm),
    )
    .unwrap();
    assert_eq!(place.buildings[1].wage_offers["peasant_labour"], 4_000);
    rules.pop_types[0].min_wage_pm = 250;
    wage_offers::commit_wage_offers(
        &rules,
        place,
        None,
        1,
        &FarmlandQuality::uniform(rules.fertility_reference_pm),
    )
    .unwrap();
    // The kcal reference basket makes this household's minimum 6,000.
    assert_eq!(place.buildings[1].wage_offers["peasant_labour"], 6_000);
}

/// Monks ask no wage, and what their own work pays draws nobody from a job they share with labourers (CK-818).
#[test]
fn ck818_a_job_shared_with_monks_offers_what_its_paid_kinds_need() {
    let (mut rules, mut state) = daily_accounting_fixture();
    stock_daily_fixture_upkeep(&mut rules, &mut state);
    let mut clergy = rules.pop_types[0].clone();
    clergy.id = "clergy".into();
    rules.pop_types[0].min_wage_pm = 250;
    rules.pop_types.push(clergy);
    let def = rules.buildings.iter_mut().find(|b| b.id == "farm").unwrap();
    def.herds.clear();
    def.methods[0].grows = true;
    def.methods[0].annual_output = BTreeMap::from([("food".into(), 1200)]);
    let mut house = def.clone();
    house.id = "house".into();
    house.methods[0].jobs[0].pop_types = vec!["clergy".into()];
    def.methods[0].jobs[0].pop_types = vec!["peasant".into(), "clergy".into()];
    rules.buildings.push(house);
    let place = &mut state.places[0];
    let mut house = place.buildings[1].clone();
    house.kind = "house".into();
    house.wage_offers.insert("peasant_labour".into(), 9_000);
    place.buildings.push(house);
    for pop in &mut place.pops {
        pop.employment.push(Employment::default());
        pop.consumption.necessities_pm = 1000;
        pop.consumption.food_part_pm = 1000;
    }
    place.pops[1].kind = "clergy".into();
    let offer = |place: &mut PlaceState| {
        let quality = FarmlandQuality::uniform(rules.fertility_reference_pm);
        // The other building's offer stays as it is.
        let house = place.buildings[2].clone();
        wage_offers::commit_wage_offers(&rules, place, None, 1, &quality).unwrap();
        place.buildings[2] = house;
        place.buildings[1].wage_offers["peasant_labour"]
    };
    assert_eq!(offer(place), 6_000);
    // A household that starves asks for nothing, as before.
    place.pops[0].consumption.food_part_pm = 0;
    assert_eq!(offer(place), 4_000);
    // Beside monks alone the job offers its share.
    place.pops[0].consumption.food_part_pm = 1000;
    (place.pops[0].workers, place.pops[0].dependents) = (0, 0);
    assert_eq!(offer(place), 4_000);
}

#[test]
fn no_working_level_prices_the_best_available_method() {
    let (mut rules, mut state) = daily_accounting_fixture();
    let def = rules.buildings.iter_mut().find(|b| b.id == "farm").unwrap();
    def.herds.clear();
    let method = &mut def.methods[0];
    method.grows = true;
    method.resource = "none".into();
    method.annual_output = BTreeMap::from([("food".into(), 1200)]);
    method.jobs[0].pop_types = vec!["absent".into()];
    let mut better = method.clone();
    better.id = "better".into();
    better.annual_output.insert("food".into(), 2400);
    def.methods.push(better);
    let farm = &mut state.places[0].buildings[1];
    farm.levels = 0;
    farm.method_levels = vec![0, 0];
    farm.level_records.clear();
    farm.herds.fill(0);
    wage_offers::commit_wage_offers(
        &rules,
        &mut state.places[0],
        Some(&LandCounts::default()),
        1,
        &FarmlandQuality::uniform(rules.fertility_reference_pm),
    )
    .unwrap();
    assert_eq!(
        state.places[0].buildings[1].wage_offers["peasant_labour"],
        8_000
    );
}

#[test]
fn zero_ground_building_commits_zero_for_every_job() {
    let (rules, mut state) = daily_accounting_fixture();
    let place = &mut state.places[0];
    let farm = &mut place.buildings[1];
    farm.units = 0;
    farm.levels = 0;
    farm.method_levels.fill(0);
    farm.level_records.clear();
    farm.herds.fill(0);
    wage_offers::commit_wage_offers(
        &rules,
        place,
        Some(&LandCounts::default()),
        1,
        &FarmlandQuality::uniform(0),
    )
    .unwrap();
    assert_eq!(
        place.buildings[1].wage_offers,
        BTreeMap::from([("peasant_labour".into(), 0)])
    );
}

#[test]
fn wage_offers_and_claims_round_trip() {
    let (_, mut state) = daily_accounting_fixture();
    let building = &mut state.places[0].buildings[1];
    building.wage_offers.insert("field_hands".into(), 12_000);
    building.wage_arrears.insert(0, 17_000);
    building.wage_current.insert(0, 4_000);
    for pop in &mut state.places[0].pops {
        pop.consumption.pantry_hunger_centi.clear();
    }
    let restored = EconomyState::from_bytes(&state.to_bytes().unwrap()).unwrap();
    assert_eq!(restored.to_bytes().unwrap(), state.to_bytes().unwrap());
    assert_eq!(
        restored.places[0].buildings[1].wage_offers,
        state.places[0].buildings[1].wage_offers
    );
    assert_eq!(
        restored.places[0].buildings[1].wage_arrears,
        state.places[0].buildings[1].wage_arrears
    );
    assert_eq!(
        restored.places[0].buildings[1].wage_current,
        state.places[0].buildings[1].wage_current
    );
}

#[test]
fn saved_claims_must_name_live_non_owner_creditors() {
    let (rules, mut state) = daily_accounting_fixture();
    state.places[0].buildings[1]
        .wage_offers
        .insert("peasant_labour".into(), 1000);
    state.places[0].buildings[1].wage_arrears.insert(0, 42);
    assert!(validate_wage_state(&rules, &state).is_ok());
    state.places[0].buildings[1].wage_arrears.insert(1, 5);
    assert!(validate_wage_state(&rules, &state).is_err());
    state.places[0].buildings[1].wage_arrears.remove(&1);
    state.places[0].buildings[1].wage_arrears.insert(0, 0);
    assert!(validate_wage_state(&rules, &state).is_err());
    state.places[0].buildings[1].wage_arrears.insert(0, 42);
    state.places[0].pops[0].workers = 0;
    state.places[0].pops[0].dependents = 0;
    assert!(validate_wage_state(&rules, &state).is_err());
}

#[test]
fn gaining_ownership_writes_off_the_creditors_claims() {
    let (_, mut state) = daily_accounting_fixture();
    let place = &mut state.places[0];
    place.buildings[1].wage_arrears.insert(0, 42);
    place.buildings[1].wage_current.insert(0, 7);
    assign_job(place, 1, 0, "peasant_labour", 1).unwrap();
    assert!(place.buildings[1].wage_arrears.is_empty());
    assert!(place.buildings[1].wage_current.is_empty());
}

#[test]
fn claims_follow_partial_and_last_people_within_a_place() {
    let (rules, mut state) = daily_accounting_fixture();
    state.places[0].pops[0].workers = 10;
    state.places[0].buildings[1].wage_arrears.insert(0, 101);
    state.places[0].buildings[1].wage_current.insert(0, 41);
    let destination = transfer_pop(
        &rules,
        &mut state.places,
        &mut state.next_pop_serial,
        0,
        0,
        0,
        "labourer",
        0,
        5,
        0,
        5,
        0,
    )
    .unwrap();
    let building = &state.places[0].buildings[1];
    assert_eq!(building.wage_arrears.get(&0), Some(&51));
    assert_eq!(
        building
            .wage_arrears
            .get(&(u32::try_from(destination).unwrap())),
        Some(&50)
    );
    assert_eq!(
        building
            .wage_current
            .get(&(u32::try_from(destination).unwrap())),
        Some(&20)
    );
    transfer_pop(
        &rules,
        &mut state.places,
        &mut state.next_pop_serial,
        0,
        0,
        0,
        "labourer",
        0,
        5,
        0,
        5,
        0,
    )
    .unwrap();
    let building = &state.places[0].buildings[1];
    assert!(!building.wage_arrears.contains_key(&0));
    assert_eq!(
        building
            .wage_arrears
            .get(&(u32::try_from(destination).unwrap())),
        Some(&101)
    );
    assert_eq!(
        building
            .wage_current
            .get(&(u32::try_from(destination).unwrap())),
        Some(&41)
    );
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "This witness compares several wage and source order cases together."
)]
fn wage_comparison_excludes_equal_sources_and_orders_below_posted_by_wage_per_head() {
    let rules = tiny_rules();
    let pop = |workers, job| PopState {
        delivery_plan: births::DeliveryPlan::default(),
        leave_carry: 0,
        ageing: population::Ageing::default(),
        employment_allocations: Default::default(),
        condition_states: None,
        cell_weights: weight::CellWeights::default(),
        cold_state: cold::ColdState::default(),
        clothing_state: clothing::ClothingState::default(),
        disease_state: disease::DiseaseStates::default(),
        death_plans: deaths::DeathPlans::default(),
        demography: deaths::DemographyCounters::default(),
        cells: population::Population::default(),
        id: 0,
        kind: "peasant".to_owned(),
        culture: "connachta".to_owned(),
        religion: "christianity".to_owned(),
        literacy_pm: 0,
        workers,
        dependents: 0,
        employment: vec![job],
        stock: vec![0],
        consumption: PopConsumption::default(),
        counters: CounterBuckets::default(),
        short_on_rent: false,
        housed_last: false,
        genetics: PopGenetics::default(),
        pending_births: 0,
        pending_deaths: 0,
    };
    let building = BuildingState {
        form: BuildingForm::WattleClay,
        condition: building_condition::StructuralCondition::default(),
        monthly_make: BTreeMap::new(),
        workers_part: WorkersPart::default(),
        digging: Digging::default(),
        storage: None,
        hire_carries: BTreeMap::new(),
        fuel_hands: BTreeMap::new(),
        records_version: 0,
        planned_move: None,
        paused_owners: BTreeMap::new(),
        resumed: false,
        local_tools: LocalTools::default(),
        heir: None,
        opening_owner: None,
        owner_type: None,
        abandoned: false,
        kind: "farm".to_owned(),
        levels: 1,
        units: 5,
        method_levels: vec![1],
        level_records: vec![LevelRecord {
            ore_claim: None,
            ore_factor_pm: 1000,
            weight_pm: 1000,
            boat: None,
            boat_wear: boat_wear::BoatWear::default(),
            paused: false,
            number: 0,
            method: 0,
            ground: Some("pasture".to_owned()),
            paydays: MATURE_PAYDAYS,
            unpaid_work: BTreeMap::new(),
            upkeep_year: BTreeMap::new(),
            unpaid_month: BTreeMap::new(),
            shear_month: upkeep::ShearMonth::default(),
            last_switch: None,
            byproduct_carries: BTreeMap::new(),
            paydays_at_pause: None,
            paused_month: None,
        }]
        .into(),
        herds: Vec::new(),
        employment: vec![Employment::default(); 3],
        stock: vec![0],
        storehouse_accounts: None,
        production_carries: vec![vec![0]],
        method_suitability: vec![vec![1000]],
        herd_birth_carries: Vec::new(),
        herd_death_carries: Vec::new(),
        recipe_state: RecipeState::default(),
        herd_product_carries: Vec::new(),
        herd_grazing_sums: Vec::new(),
        wage_offers: BTreeMap::from([("peasant_labour".into(), 100)]),
        wage_arrears: BTreeMap::new(),
        wage_current: BTreeMap::new(),

        fee_pending: vec![0],
        last_made: Vec::new(),
        current_made: Vec::new(),
        fee_carries: Vec::new(),
        wage_history: vec![100; 12],
        paid_history: vec![0; WAGE_HISTORY_MONTHS],
        paid_years: vec![0; WAGE_HISTORY_MONTHS],
        labour_days: BTreeMap::new(),
        earnings: workshop_earnings::WorkshopEarnings::default(),
    };
    let place = PlaceState {
        month_food_reference: None,
        market: good_market::Market::default(),
        month_opening_prices_milli: Vec::new(),
        supply_cache: supply::Cache::default(),
        supply_year: 768,
        now: ck_sim::GameTime::from_hours(24),
        id: "wage-fixture".to_owned(),
        pops: vec![
            pop(
                10,
                Employment {
                    sex_jobs: BTreeMap::new(),
                    jobs: BTreeMap::from([("peasant_labour".into(), 10)]),

                    workers: 10,
                    labour: BTreeMap::new(),
                },
            ),
            pop(
                10,
                Employment {
                    sex_jobs: BTreeMap::new(),
                    jobs: BTreeMap::from([("peasant_labour".into(), 9)]),

                    workers: 9,
                    labour: BTreeMap::new(),
                },
            ),
            pop(
                10,
                Employment {
                    sex_jobs: BTreeMap::new(),
                    jobs: BTreeMap::from([("peasant_labour".into(), 4)]),

                    workers: 4,
                    labour: BTreeMap::new(),
                },
            ),
        ],
        buildings: vec![building],
        prices_milli: vec![1000],
        prepared_m2: 0,
        development_pm: 1000,
        price_drift_carries: Vec::new(),
        dh_months: vec![0; 12],
        dh_month_days: vec![31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31],
        dh_month_now: 0,
        dh_days_now: 0,
        waters: PlaceWaters::default(),
        last_market_orders: None,
        counters: CounterBuckets::default(),
        trade: PlaceTrade::default(),
        security: security::PlaceRecord::default(),
        dug_ground: Vec::new(),
        opening_food: Vec::new(),
        food_day: food_plan::FoodDay::default(),
        salted_meat_orders: 0,
    };
    assert_eq!(pop_wage_per_head(&rules, &place, 0).unwrap(), 100);
    assert_eq!(pop_wage_per_head(&rules, &place, 1).unwrap(), 90);
    assert_eq!(pop_wage_per_head(&rules, &place, 2).unwrap(), 40);
    assert!(!source_can_fill(&place.pops[0], "labourer", 100, 100));
    assert!(source_can_fill(&place.pops[1], "labourer", 100, 90));
    let order = source_order(&rules, &place, "labourer", 100, &[10, 10, 10]).unwrap();
    assert_eq!(order, [2, 1]);
}

#[test]
fn owners_stay_in_their_building_and_hired_workers_leave_for_low_pay() {
    use crate::swap_tests::{PEASANT, add_building};
    const NOBLE: usize = 1;
    const LABOURER: usize = 2;
    let rules = fixtures::shipped();
    let mut place = fixtures::place(&rules, 3);
    place.pops[NOBLE].kind = "noble".into();
    let mut staff = |kind: &str, levels: u32, job: &str, pop: usize, workers: u64| {
        let slot = add_building(&rules, &mut place, kind, levels);
        let building = &mut place.buildings[slot];
        building.method_levels[0] = levels;
        sync_levels(&rules, building);
        assert!(building.employment[pop].add_sex_job(job, population::Sex::Man, workers));
        place.pops[pop].employment[slot] = building.employment[pop].clone();
        slot
    };
    let smithy = staff("smithy", 2, "smiths", PEASANT, 4);
    let inherited = staff("farm", 1, "peasant_labour", PEASANT, 3);
    let demesne = staff("demesne", 1, "field_hands", LABOURER, 2);
    place.buildings[inherited].heir = Some(u32::try_from(LABOURER).unwrap());
    // No building offers anything, and the peasants have hundreds of people without work.
    fill_local_hiring(&rules, &mut place).unwrap();
    let working = [smithy, inherited, demesne].map(|slot| {
        place.buildings[slot]
            .employment
            .iter()
            .map(|entry| entry.workers)
            .collect::<Vec<_>>()
    });
    assert_eq!(working, [vec![4, 0, 0], vec![0, 0, 0], vec![0, 0, 0]]);
}
