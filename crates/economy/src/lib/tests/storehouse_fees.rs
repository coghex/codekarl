//! Tests for storehouse fees.

use super::*;

fn daily_storehouse_fee_state() -> (Rules, EconomyState) {
    let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let mut rules = Rules::load(assets.join("game/economy.toml")).unwrap();
    rules.price_k_pm = 0;
    flatten_pasture(&mut rules);
    let mut state = shipped_production_fixture(&rules);
    let place = &mut state.places[0];
    place.prices_milli = rules
        .goods
        .iter()
        .map(|good| good.base_price * 1000)
        .collect();
    place.price_drift_carries = vec![0; rules.goods.len()];
    for pop in &mut place.pops {
        pop.consumption.pantry_hunger_centi = vec![0; rules.goods.len()];
        pop.consumption.ticking_carries = vec![0; rules.goods.len()];
    }
    place.pops[0].workers = 20;
    place.buildings[0].employment[0].workers = 10;
    place.pops[0].employment[0].workers = 10;
    place.buildings[1].employment[1].workers = 0;
    place.pops[1].employment[1].workers = 0;
    place.buildings[1].employment[2].workers = 4;
    place.pops[2].employment[1].workers = 4;
    prepare_test_people(place);
    (rules, state)
}

#[test]
fn ck519_new_year_resets_the_previous_upkeep_schedule_before_daily_work() {
    let (rules, mut carried) = daily_storehouse_fee_state();
    let mut year = upkeep::YearToDate::default();
    year.add_day_micro(365_000_000).unwrap();
    year.schedule(100_000, 1, 365).unwrap();
    carried.places[0].buildings[0].level_records[0]
        .upkeep_year
        .insert("tools".into(), year);
    let mut fresh = carried.clone();
    fresh.places[0].buildings[0].level_records[0]
        .upkeep_year
        .clear();
    let jan = Date {
        year: 772,
        month: 1,
        day: 1,
        hour: 12,
    };
    let carried_ledger = run_daily_economy(&rules, &mut carried, jan).unwrap();
    let fresh_ledger = run_daily_economy(&rules, &mut fresh, jan).unwrap();
    assert_eq!(carried_ledger, fresh_ledger);
    assert_eq!(carried, fresh);
}

#[test]
fn stale_recorded_closing_rejects_a_larger_fee_debit() {
    let mut ledger = PlaceProductionLedger::new("fixture", 1, 0);
    ledger.stock_after[0] = 2;
    let error = record_stock_change(&mut ledger, &[3], &[0], "fee").unwrap_err();
    assert_eq!(error.entry, "ledger.stock");
    assert_eq!(ledger.stock_after, [2]);
}

#[test]
fn payday_delivers_all_creditors_before_routing_overflow() {
    let (mut rules, mut state) = daily_accounting_fixture();
    let early = 0;
    let later = rules.goods.iter().position(|g| g.id == "beef").unwrap();
    let filler = rules.goods.iter().position(|g| g.id == "hides").unwrap();
    for good in [early, later, filler] {
        rules.goods[good].volume_ml = 720_000;
        rules.goods[good].pop_limit_milli = 1_000;
    }
    let place = &mut state.places[0];
    for pop in &mut place.pops {
        pop.workers = 1;
        pop.dependents = 0;
        pop.stock.fill(0);
    }
    place.pops[0].stock[filler] = 1;
    let building = &mut place.buildings[1];
    building.employment.fill(Employment::default());
    building.stock.fill(0);
    building.wage_arrears = BTreeMap::from([(0, 1000), (1, 1000)]);
    let mut output = vec![0; rules.goods.len()];
    output[early] = 1;
    output[later] = 1;
    let def = rules.buildings.iter().find(|b| b.id == "farm").unwrap();
    let pending = pay_committed_wages(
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
    assert_eq!(place.pops[1].stock[later], 1);
    assert_eq!(place.pops[1].stock[early], 0);
    assert_eq!(pending.len(), 1);
    assert_eq!((pending[0].0, pending[0].1), (1, early));
    assert_eq!(pending[0].2.len(), 1);
    assert_eq!((pending[0].2[0].0, pending[0].2[0].1.units), (Some(0), 1));
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "The same fixture checks the fee both directly and through the monthly step."
)]
fn fee_payday_settles_each_good_before_paying_the_next() {
    let (mut rules, mut state) = daily_accounting_fixture();
    let early = 0; // Fixture food is not accepted by a storehouse.
    let later = rules.goods.iter().position(|g| g.id == "beef").unwrap();
    let filler = rules.goods.iter().position(|g| g.id == "hides").unwrap();
    for good in [early, later, filler] {
        rules.goods[good].volume_ml = 720_000;
        rules.goods[good].pop_limit_milli = 1_000;
    }
    let place = &mut state.places[0];
    place.buildings.truncate(1);
    for pop in &mut place.pops {
        pop.kind = "peasant".to_owned();
        pop.workers = 1;
        pop.dependents = 0;
        pop.stock.fill(0);
        pop.employment = vec![Employment {
            sex_jobs: BTreeMap::new(),
            jobs: BTreeMap::from([("keepers".into(), 1)]),
            workers: 1,
            labour: BTreeMap::new(),
        }];
    }
    place.pops[0].stock[filler] = 1;
    let building = &mut place.buildings[0];
    building.method_levels = vec![0, 1, 0];
    building.employment = vec![
        Employment {
            sex_jobs: BTreeMap::new(),
            jobs: BTreeMap::from([("keepers".into(), 1)]),
            workers: 1,
            labour: BTreeMap::new(),
        };
        2
    ];
    building.stock.fill(0);
    let accounts = building.storehouse_accounts.as_mut().unwrap();
    for account in &mut accounts.pops {
        account.fill(0);
    }
    accounts.communal.fill(0);
    building.fee_carries = vec![vec![0; rules.goods.len()]; 3];
    building.fee_pending = vec![0; rules.goods.len()];
    building.fee_pending[early] = 1;
    building.fee_pending[later] = 2;
    let mut monthly = EconomyState {
        supper: SupperState::default(),
        contracts: contracts::ContractBook::default(),
        culture_goods: BTreeMap::new(),
        culture_samples: BTreeMap::new(),
        waters: Waters::default(),
        next_pop_serial: 1,
        provisional_opening: false,
        opening_peasant_reservations: OpeningPeasantReservations::default(),
        places: vec![place.clone()],
        trade: TradeCounters::default(),
    };
    let mut monthly_ledger = ProductionLedger::new(rules.goods.len(), rules.herd_species.len());
    monthly_ledger.places.push(PlaceProductionLedger::new(
        &monthly.places[0].id,
        rules.goods.len(),
        rules.herd_species.len(),
    ));
    monthly_ledger.places[0].stock_after = total_stored_goods(&rules, &monthly.places[0]).unwrap();
    monthly_ledger.stock_after = monthly_ledger.places[0].stock_after.clone();
    charge_storehouse_fees(&rules, &mut monthly, 0, 768, &mut monthly_ledger).unwrap();
    assert_eq!(monthly.places[0].pops[1].stock[early], 1);
    assert_eq!(
        monthly.places[0].buildings[0]
            .storehouse_accounts
            .as_ref()
            .unwrap()
            .pops[1][later],
        1
    );
    let mut ledger = PlaceProductionLedger::new("fee", rules.goods.len(), rules.herd_species.len());
    pay_storehouse_fee(
        &rules,
        "fee",
        &place.prices_milli,
        0,
        768,
        &mut place.pops,
        &mut place.buildings,
        0,
        &mut place.counters,
        &mut ledger,
    )
    .unwrap();
    assert_eq!(
        place.pops[1].stock[early], 1,
        "earlier good reaches B as alms"
    );
    assert_eq!(place.pops[1].stock[later], 0);
    let accounts = place.buildings[0].storehouse_accounts.as_ref().unwrap();
    assert_eq!(accounts.pops[0][later], 1);
    assert_eq!(
        accounts.pops[1][later], 1,
        "B's later wage goes to its account"
    );
    assert_eq!(
        place.buildings[0].stock,
        storehouse_physical_stock(&rules, accounts)
    );
    assert_eq!(ledger.lost.iter().sum::<u64>(), 0);
    assert_eq!(place.buildings[0].paid_history[0], 2);
    assert_eq!(
        place.buildings[0].wage_history[0], 0,
        "old carries are not new fee value"
    );
}

fn tiny_storehouse_payday_state() -> (Rules, EconomyState) {
    tiny_storehouse_payday_state_with_maintenance(false)
}

fn tiny_storehouse_payday_state_with_maintenance(maintenance: bool) -> (Rules, EconomyState) {
    let mut rules = tiny_rules();
    if maintenance {
        add_fixture_maintenance_goods(&mut rules);
    }
    rules.seasons.insert(
        "food".to_owned(),
        [0, 1000, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0].into(),
    );
    rules.seasons.insert(
        "herd_births".to_owned(),
        [0, 1000, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0].into(),
    );
    let data = tiny_start_data();
    let location = StartLocation {
        id: "fort".to_owned(),
        kind: "ringfort".to_owned(),
        size: 1,
        latitude_e4: 530_000,
        land: LandCounts {
            land_cells: BTreeMap::from([("pasture".to_owned(), 8)]),
            fertility_pm: BTreeMap::from([("pasture".to_owned(), 8000)]),
            fertile_cells: 8,
            fertile_cells_by_terrain: BTreeMap::new(),
            sea: 0,
            ..Default::default()
        },
    };
    let (mut state, _) = starting_state(&rules, &data, &[location], 10).unwrap();
    state.places[0]
        .buildings
        .iter_mut()
        .find(|building| building.kind == "farm")
        .unwrap()
        .stock[0] = 11;
    (rules, state)
}

#[test]
fn storehouse_fee_records_only_new_fee_value_per_paid_head_even_with_old_carry_and_overflow() {
    let (mut rules, mut state) = tiny_storehouse_payday_state();
    let place = &mut state.places[0];
    let farm_index = place
        .buildings
        .iter()
        .position(|building| building.kind == "farm")
        .unwrap();
    let storehouse_index = place
        .buildings
        .iter()
        .position(|building| building.kind == "storehouse")
        .unwrap();
    rules.goods[0].pop_limit_milli = 0;
    place.prices_milli[0] = 3001;
    for employment in &mut place.buildings[farm_index].employment {
        employment.workers = 0;
    }
    place.pops[0].employment[farm_index].workers = 0;
    let storehouse = &mut place.buildings[storehouse_index];
    storehouse.employment[0].workers = 2;
    place.pops[0].employment[storehouse_index].workers = 2;
    storehouse.fee_pending[0] = 5;
    storehouse.stock[0] = 100;
    storehouse.storehouse_accounts.as_mut().unwrap().pops[0][0] = 100;
    let opening_pop_food = place.pops[0].stock[0];

    let mut ledger = ProductionLedger {
        lost: vec![0; rules.goods.len()],
        unpaid_wages: vec![0; rules.goods.len()],
        places: vec![PlaceProductionLedger::new("fort", rules.goods.len(), 3)],
        ..ProductionLedger::default()
    };
    ledger.places[0].stock_after = total_stored_goods(&rules, &state.places[0]).unwrap();
    ledger.stock_after = ledger.places[0].stock_after.clone();
    charge_storehouse_fees(&rules, &mut state, 0, 768, &mut ledger).unwrap();
    let place = &state.places[0];
    let storehouse = &place.buildings[storehouse_index];
    assert_eq!(storehouse.wage_history[0], 1500);
    assert_eq!(storehouse.paid_history[0], 2);
    assert_eq!(storehouse.paid_years[0], 768);
    assert_eq!(
        storehouse.fee_pending[0], 0,
        "the five old carried units were released with this month's one fee unit"
    );
    assert_eq!(
        place.pops[0].stock[0], opening_pop_food,
        "the recipient's zero cap overflows all six units"
    );
    assert_eq!(
        ledger.lost[0], 6,
        "all five released carry units and this month's one fee unit overflow"
    );
    assert_eq!(ledger.places[0].lost[0], 6);
    assert_eq!(ledger.unpaid_wages[0], 0);
    assert_eq!(place.counters.current.losses, 6);
    assert_eq!(place.counters.last.losses, 0);
}

#[test]
fn first_of_month_storehouse_fee_uses_staff_hired_that_day() {
    let (mut rules, mut state) = daily_storehouse_fee_state();
    let oats = rules
        .goods
        .iter()
        .position(|good| good.id == "oats")
        .unwrap();
    rules.goods[oats].hunger_centi = 0;
    rules.goods[oats].spoil_ppm = 0;
    // This witness isolates storehouse fees from food draws, of people and of animals.
    rules.goods[oats].kcal = 0;
    rules.animal_feed = stored_feed::AnimalFeed::default();
    // The isolated non-food fixture must not retain oats as a diet entry.
    for profile in rules.diet_profiles.values_mut() {
        if let Some(share) = profile.remove("oats") {
            *profile.values_mut().next().unwrap() += share;
        }
    }
    let place = &mut state.places[0];
    let storehouse_index = place
        .buildings
        .iter()
        .position(|building| building.kind == "storehouse")
        .unwrap();
    let storehouse = &mut place.buildings[storehouse_index];
    storehouse.employment[0].workers = 0;
    storehouse.stock[oats] = 1_000;
    storehouse
        .recipe_state
        .communal_spoilage
        .set(u32::try_from(oats).unwrap(), 500_000);
    let accounts = storehouse.storehouse_accounts.as_mut().unwrap();
    for account in &mut accounts.pops {
        account[oats] = 0;
    }
    accounts.communal[oats] = 1_000;
    place.pops[0].employment[storehouse_index].workers = 0;

    let ledger = run_daily_economy(
        &rules,
        &mut state,
        Date {
            year: 768,
            month: 1,
            day: 1,
            hour: 12,
        },
    )
    .unwrap();
    let place = &state.places[0];
    let storehouse = &place.buildings[storehouse_index];
    assert_eq!(storehouse.employment[0].workers, 1);
    assert_eq!(
        storehouse.storehouse_accounts.as_ref().unwrap().communal[oats],
        990
    );
    assert_eq!(
        storehouse
            .recipe_state
            .communal_spoilage
            .get(u32::try_from(oats).unwrap()),
        495_000
    );
    assert_eq!(
        storehouse
            .recipe_state
            .fee_spoilage
            .get(u32::try_from(oats).unwrap()),
        0
    );
    assert_eq!(
        place.pops[0]
            .consumption
            .stock_spoilage
            .get(u32::try_from(oats).unwrap()),
        5_000
    );
    assert_eq!(storehouse.wage_history[0], 1_000_000);
    assert_eq!(storehouse.paid_history[0], 1);
    assert_eq!(storehouse.paid_years[0], 768);
    assert_eq!(ledger.lost[oats], 0);
    let monthly = ledger.places[0]
        .daily
        .as_ref()
        .unwrap()
        .segments
        .iter()
        .find(|segment| segment.phase == daily_ledger::Phase::Monthly)
        .unwrap();
    assert_eq!(monthly.left["fees paid"][oats], 10);
    assert_eq!(monthly.entered["fees received"][oats], 10);
    assert!(monthly.reconciles());
}

#[test]
fn ck518_seeded_fee_ages_before_keeper_payday() {
    let (mut rules, mut state) = daily_storehouse_fee_state();
    let oats = rules
        .goods
        .iter()
        .position(|good| good.id == "oats")
        .unwrap();
    rules.goods[oats].hunger_centi = 0;
    rules.goods[oats].kcal = 0;
    rules.goods[oats].spoil_ppm = 105;
    rules
        .buildings
        .iter_mut()
        .find(|building| building.id == "storehouse")
        .unwrap()
        .spoil_pm = SpoilageModifiers::default();
    for profile in rules.diet_profiles.values_mut() {
        if let Some(share) = profile.remove("oats") {
            *profile.values_mut().next().unwrap() += share;
        }
    }
    let place = &mut state.places[0];
    for pop in &mut place.pops {
        pop.stock[oats] = 0;
    }
    for building in &mut place.buildings {
        building.stock[oats] = 0;
        if let Some(accounts) = &mut building.storehouse_accounts {
            accounts.communal[oats] = 0;
            for account in &mut accounts.pops {
                account[oats] = 0;
            }
        }
    }
    let slot = place
        .buildings
        .iter()
        .position(|building| building.kind == "storehouse")
        .unwrap();
    place.buildings[slot].employment[0].workers = 0;
    place.pops[0].employment[slot].workers = 0;
    place.buildings[slot].fee_pending[oats] = 2;
    place.buildings[slot]
        .recipe_state
        .fee_spoilage
        .set(u32::try_from(oats).unwrap(), 500_000);
    let ledger = run_daily_economy(
        &rules,
        &mut state,
        Date {
            year: 768,
            month: 1,
            day: 1,
            hour: 12,
        },
    )
    .unwrap();
    let place = &state.places[0];
    assert_eq!(place.buildings[slot].fee_pending[oats], 0);
    assert_eq!(
        place.buildings[slot]
            .recipe_state
            .fee_spoilage
            .get(u32::try_from(oats).unwrap()),
        0
    );
    assert_eq!(place.pops[0].stock[oats], 2);
    assert_eq!(
        place.pops[0]
            .consumption
            .stock_spoilage
            .get(u32::try_from(oats).unwrap()),
        500_210
    );
    assert_eq!(ledger.unpaid_wages[oats], 0);
}

#[test]
fn first_of_month_fee_with_no_staff_keeps_the_fee_and_wage_slot() {
    let (mut rules, mut state) = daily_storehouse_fee_state();
    let oats = rules
        .goods
        .iter()
        .position(|good| good.id == "oats")
        .unwrap();
    rules.goods[oats].hunger_centi = 0;
    rules.goods[oats].spoil_ppm = 0;
    // This witness isolates storehouse fees from food draws, of people and of animals.
    rules.goods[oats].kcal = 0;
    rules.animal_feed = stored_feed::AnimalFeed::default();
    // The isolated non-food fixture must not retain oats as a diet entry.
    for profile in rules.diet_profiles.values_mut() {
        if let Some(share) = profile.remove("oats") {
            *profile.values_mut().next().unwrap() += share;
        }
    }
    let place = &mut state.places[0];
    let storehouse_index = 2;
    let storehouse = &mut place.buildings[storehouse_index];
    storehouse.levels = 0;
    storehouse.employment.fill(Employment::default());
    storehouse.wage_history[0] = 777;
    storehouse.paid_history[0] = 9;
    storehouse.paid_years[0] = 767;
    storehouse.stock[oats] = 100;
    storehouse
        .recipe_state
        .communal_spoilage
        .set(u32::try_from(oats).unwrap(), 500_000);
    storehouse.storehouse_accounts.as_mut().unwrap().communal[oats] = 100;
    for employment in &mut place.pops {
        employment.employment[storehouse_index] = Employment::default();
    }

    let ledger = run_daily_economy(
        &rules,
        &mut state,
        Date {
            year: 768,
            month: 1,
            day: 1,
            hour: 12,
        },
    )
    .unwrap();
    let storehouse = &state.places[0].buildings[storehouse_index];
    assert_eq!(storehouse.wage_history[0], 777);
    assert_eq!(storehouse.paid_history[0], 9);
    assert_eq!(storehouse.paid_years[0], 767);
    assert_eq!(storehouse.fee_pending[oats], 1);
    assert_eq!(
        storehouse
            .recipe_state
            .fee_spoilage
            .get(u32::try_from(oats).unwrap()),
        5_000
    );
    assert_eq!(
        storehouse
            .recipe_state
            .communal_spoilage
            .get(u32::try_from(oats).unwrap()),
        495_000
    );
    assert_eq!(
        storehouse.storehouse_accounts.as_ref().unwrap().communal[oats],
        99
    );
    assert_eq!(ledger.unpaid_wages[oats], 1);
    assert_eq!(ledger.places[0].unpaid_wages[oats], 1);
}

#[test]
fn emergency_supper_receipt_does_not_fund_the_earlier_noon_fee() {
    let (mut rules, mut state) = daily_storehouse_fee_state();
    let beef = rules
        .goods
        .iter()
        .position(|good| good.id == "beef")
        .unwrap();
    rules.hire_pm = 0;
    rules.goods[beef].pop_limit_milli = 2_000;
    let place = &mut state.places[0];
    place.pops[0].consumption.necessities_pm = 0;
    place.buildings[0].herds.fill(0);
    place.buildings[0].herds[0] = 1;
    place.buildings[2].levels = 0;
    place.buildings[2].employment.fill(Employment::default());
    for pop in &mut place.pops {
        pop.employment[2] = Employment::default();
    }
    let ledger = run_daily_economy(
        &rules,
        &mut state,
        Date {
            year: 768,
            month: 1,
            day: 1,
            hour: 12,
        },
    )
    .unwrap();
    let entry = &ledger.places[0];
    assert_eq!(entry.production_stock_after[beef], 0);
    assert!(ledger.supper_consumption.as_ref().unwrap().butchered[beef] > 0);
    assert_eq!(entry.intervening_stock_change[beef], 0);
    assert_eq!(entry.settlement_stock_change[beef], 0);
    let supper = ledger
        .supper_segments
        .iter()
        .find(|segment| segment.phase == daily_ledger::Phase::Supper)
        .unwrap();
    assert!(supper.reconciles());
    assert_eq!(supper.opening[beef], entry.stock_after[beef]);
    // The hungry then eat what of the meat would spoil overnight (CK-832).
    let helpings = ledger
        .supper_segments
        .iter()
        .find(|segment| segment.phase == daily_ledger::Phase::Helpings)
        .unwrap();
    assert!(helpings.reconciles());
    assert_eq!(
        supper.closing[beef] - helpings.left["eaten before spoilage"][beef],
        total_stored_goods(&rules, &state.places[0]).unwrap()[beef]
    );
    assert_eq!(
        i128::from(entry.production_stock_after[beef])
            + entry.intervening_stock_change[beef]
            + entry.settlement_stock_change[beef],
        i128::from(entry.stock_after[beef])
    );
    assert_eq!(ledger.stock_after, entry.stock_after);
}

#[test]
fn first_of_month_movement_reads_the_old_storehouse_wage_before_fee_posting() {
    let (mut rules, mut state) = daily_storehouse_fee_state();
    rules
        .pop_types
        .iter_mut()
        .find(|kind| kind.id == "labourer")
        .unwrap()
        .min_wage_pm = 0;
    rules.pop_types[0].births_pm_year = 0;
    rules.pop_types[0].worker_deaths_pm_year = 0;
    rules.pop_types[0].dependent_deaths_pm_year = 0;
    let oats = rules
        .goods
        .iter()
        .position(|good| good.id == "oats")
        .unwrap();
    rules.goods[oats].pop_limit_milli = 1_000_000_000;
    rules.goods[oats].volume_ml = 1;
    let place = &mut state.places[0];
    place.pops.truncate(1);
    place.pops[0].workers = 20;
    place.pops[0].dependents = 0;
    place.pops[0].employment = vec![Employment::default(); place.buildings.len()];
    place.pops[0].stock[oats] = 10_000;
    place.buildings[0].employment.truncate(1);
    place.buildings[0].employment[0] = Employment {
        sex_jobs: BTreeMap::new(),
        jobs: BTreeMap::from([("peasant_labour".into(), 1)]),
        workers: 1,
        labour: BTreeMap::new(),
    };
    place.pops[0].employment[0] = place.buildings[0].employment[0].clone();
    place.buildings[0].wage_history.fill(0);
    place.buildings[1].employment.truncate(1);
    place.buildings[1].wage_offers.insert("fishers".into(), 11);
    place.buildings[2].employment.truncate(1);
    place.buildings[2].employment[0] = Employment {
        sex_jobs: BTreeMap::new(),
        jobs: BTreeMap::from([("keepers".into(), 2)]),
        workers: 2,
        labour: BTreeMap::new(),
    };
    place.pops[0].employment[2] = place.buildings[2].employment[0].clone();
    place.buildings[2].wage_history.fill(0);
    place.buildings[2].wage_history[0] = 1_200;
    let storehouse = &mut place.buildings[2];
    storehouse
        .storehouse_accounts
        .as_mut()
        .unwrap()
        .pops
        .truncate(1);
    storehouse.storehouse_accounts.as_mut().unwrap().pops[0][oats] = 0;
    storehouse.storehouse_accounts.as_mut().unwrap().communal[oats] = 100;
    storehouse.fee_carries.truncate(2);
    storehouse.stock[oats] = 100;
    prepare_test_people(place);
    assert_eq!(place.buildings[1].wage_offers["fishers"], 11);
    assert_eq!(pop_wage_per_head(&rules, place, 0).unwrap(), 10);
    assert!(source_can_fill(&place.pops[0], "labourer", 11, 10));
    let mut local_place = place.clone();
    let allowance = fill_monthly_hiring(&rules, &mut local_place).unwrap();
    assert!(allowance[1].iter().any(|budget| budget.remaining > 0));
    let local_movement = move_open_positions_with_floors(
        &rules,
        std::slice::from_mut(&mut local_place),
        &BTreeMap::new(),
        &[allowance],
        &BTreeMap::new(),
    )
    .unwrap();
    assert_eq!(local_movement[0].iter().sum::<u64>(), 1);

    let ledger = run_daily_economy(
        &rules,
        &mut state,
        Date {
            year: 768,
            month: 1,
            day: 1,
            hour: 12,
        },
    )
    .unwrap();
    let place = &state.places[0];
    // The primary and its proportional household move while hiring still reads the previous wage.
    assert_eq!(ledger.movement_by_pop[0].iter().sum::<u64>(), 2);
    assert_eq!(place.buildings[2].wage_history[0], 50_000);
    assert_eq!(
        place.buildings[2]
            .storehouse_accounts
            .as_ref()
            .unwrap()
            .communal[oats],
        99,
        "the communal 100-oat account is unchanged by movement and pays a one-oat fee"
    );
}

#[test]
fn storehouse_fee_uses_the_account_balance_after_a_mover_withdraws_their_share() {
    let (mut rules, mut state) = daily_storehouse_fee_state();
    let oats = rules
        .goods
        .iter()
        .position(|good| good.id == "oats")
        .unwrap();
    rules.goods[oats].pop_limit_milli = 1_000_000_000;
    rules.goods[oats].volume_ml = 1;
    let source = &mut state.places[0];
    source.pops.truncate(1);
    source.pops[0].workers = 10;
    source.pops[0].dependents = 0;
    source.pops[0].employment = vec![Employment::default(); source.buildings.len()];
    source.buildings[0].employment.truncate(1);
    source.buildings[0].employment[0].workers = 0;
    source.buildings[1].employment.truncate(1);
    source.buildings[2].employment.truncate(1);
    source.buildings[2].employment[0].workers = 1;
    source.pops[0].employment[2].workers = 1;
    let storehouse = &mut source.buildings[2];
    storehouse
        .storehouse_accounts
        .as_mut()
        .unwrap()
        .pops
        .truncate(1);
    storehouse.storehouse_accounts.as_mut().unwrap().pops[0][oats] = 1_000;
    storehouse.storehouse_accounts.as_mut().unwrap().communal[oats] = 0;
    storehouse.fee_carries.truncate(2);
    storehouse.stock[oats] = 1_000;
    assert_eq!((source.pops[0].workers, source.pops[0].dependents), (10, 0));

    let mut destination = state.places[0].clone();
    destination.id = "destination".to_owned();
    destination.pops.clear();
    for building in &mut destination.buildings {
        building.employment.clear();
        building.wage_arrears.clear();
        building.wage_current.clear();
        if let Some(accounts) = &mut building.storehouse_accounts {
            accounts.pops.clear();
        }
    }
    let mut places = vec![state.places.remove(0), destination];
    let (moved, _) = move_recruits(
        &rules,
        &mut places,
        0,
        0,
        1,
        1,
        "labourer",
        "field_hands",
        1,
    )
    .unwrap();
    assert_eq!(moved, 1);
    let source = &mut places[0];
    assert_eq!(
        source.buildings[2]
            .storehouse_accounts
            .as_ref()
            .unwrap()
            .pops[0][oats],
        900
    );
    let mut ledger = PlaceProductionLedger::new(&source.id, rules.goods.len(), 3);
    pay_storehouse_fee(
        &rules,
        &source.id,
        &source.prices_milli,
        0,
        768,
        &mut source.pops,
        &mut source.buildings,
        2,
        &mut source.counters,
        &mut ledger,
    )
    .unwrap();
    assert_eq!(
        source.buildings[2]
            .storehouse_accounts
            .as_ref()
            .unwrap()
            .pops[0][oats],
        891
    );
}

#[test]
fn a_storehouse_without_paid_heads_keeps_its_posted_wage_entry() {
    let (rules, mut state) = tiny_storehouse_payday_state();
    let place = &mut state.places[0];
    let storehouse_index = place
        .buildings
        .iter()
        .position(|building| building.kind == "storehouse")
        .unwrap();
    let storehouse = &mut place.buildings[storehouse_index];
    storehouse.wage_history[0] = 777;
    storehouse.stock[0] = 100;
    storehouse.storehouse_accounts.as_mut().unwrap().pops[0][0] = 100;
    storehouse.levels = 0;
    storehouse.employment[0].workers = 0;
    place.pops[0].employment[storehouse_index].workers = 0;

    let place = &mut state.places[0];
    let mut ledger =
        PlaceProductionLedger::new(&place.id, rules.goods.len(), rules.herd_species.len());
    pay_storehouse_fee(
        &rules,
        &place.id,
        &place.prices_milli,
        0,
        768,
        &mut place.pops,
        &mut place.buildings,
        storehouse_index,
        &mut place.counters,
        &mut ledger,
    )
    .unwrap();
    let storehouse = &place.buildings[storehouse_index];
    assert_eq!(storehouse.wage_history[0], 777);
    assert_eq!(storehouse.fee_pending[0], 1);
}

#[test]
fn a_storehouse_fee_wage_overflow_refuses_and_rolls_back_its_history() {
    let (rules, mut state) = tiny_storehouse_payday_state_with_maintenance(true);
    let place = &mut state.places[0];
    let farm_index = place
        .buildings
        .iter()
        .position(|building| building.kind == "farm")
        .unwrap();
    let storehouse_index = place
        .buildings
        .iter()
        .position(|building| building.kind == "storehouse")
        .unwrap();
    for employment in &mut place.buildings[farm_index].employment {
        employment.workers = 0;
    }
    place.pops[0].employment[farm_index].workers = 0;
    place.prices_milli[0] = 500_000;
    let opening_total = total_stored_goods(&rules, place).unwrap()[0];
    let opening_storehouse = place.buildings[storehouse_index].stock[0];
    let account_amount = u64::MAX - (opening_total - opening_storehouse);
    let storehouse = &mut place.buildings[storehouse_index];
    storehouse.wage_history[0] = 1234;
    storehouse.employment[0].workers = 1;
    storehouse.employment[0].jobs = BTreeMap::from([("keepers".into(), 1)]);
    place.pops[0].employment[storehouse_index].workers = 1;
    storehouse.stock[0] = account_amount;
    storehouse.storehouse_accounts.as_mut().unwrap().pops[0][0] = account_amount;
    prepare_test_people(place);
    let before = state.clone();

    let error = run_daily_economy(
        &rules,
        &mut state,
        Date {
            year: 768,
            month: 1,
            day: 1,
            hour: 12,
        },
    )
    .unwrap_err();
    assert_eq!(error.entry, "places.fort.buildings.storehouse.wage_history");
    assert!(error.problem.contains("exceeds u64"));
    assert_eq!(
        state, before,
        "the refused fee payday commits no history or payment"
    );
}
