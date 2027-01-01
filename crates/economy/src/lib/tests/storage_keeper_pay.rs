//! Tests for storage keeper pay.

use super::*;

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "The same live payday fixture compares shared, indebted, vacant and self-owned barns."
)]
fn monthly_payday_pays_keeper_shares_from_the_owners_personal_stores() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let mut state = shipped_production_fixture(&rules);
    let place = &mut state.places[0];
    place.pops.truncate(2);
    for (index, (pop, people)) in place.pops.iter_mut().zip([30, 10]).enumerate() {
        pop.id = u64::try_from(index + 1).unwrap();
        pop.kind = "peasant".into();
        pop.workers = people;
        pop.dependents = 0;
        pop.employment = vec![Employment::default()];
        pop.stock.fill(0);
    }
    place.prices_milli = rules
        .goods
        .iter()
        .map(|good| good.base_price * 1_000)
        .collect();
    place.price_drift_carries = vec![0; rules.goods.len()];
    let oats = good_at(&rules, "oats");
    place.prices_milli[oats] = 100_000;
    place.pops[0].stock[oats] = 3;
    let row = StorageStart {
        kind: "barn".into(),
        levels: 2,
        owner_type: "peasant".into(),
        method: "timber_wattle".into(),
    };
    let mut barn = opening_storage(&rules, &place.pops, &row, "fixture", 0).unwrap();
    for (pop, employment) in place.pops.iter_mut().zip(&mut barn.employment) {
        assert!(employment.add_sex_job("keepers", population::Sex::Man, 1));
        pop.employment[0] = employment.clone();
    }
    barn.wage_offers.insert("keepers".into(), 400_000);
    place.buildings = vec![barn];
    seed_test_worked_days(place, 31);
    state
        .contracts
        .credit
        .insert(1, contracts::Credit::new(500).unwrap());
    state
        .contracts
        .credit
        .insert(2, contracts::Credit::new(500).unwrap());
    let mut vacant = state.clone();
    let vacant_place = &mut vacant.places[0];
    for (pop, employment) in vacant_place
        .pops
        .iter_mut()
        .zip(&mut vacant_place.buildings[0].employment)
    {
        *employment = Employment::default();
        pop.employment[0] = Employment::default();
    }
    seed_test_worked_days(vacant_place, 31);
    let mut self_owned = vacant.clone();
    self_owned.places[0].pops[1].kind = "labourer".into();
    assert!(self_owned.places[0].buildings[0].employment[0].add_sex_job(
        "keepers",
        population::Sex::Man,
        1
    ));
    self_owned.places[0].pops[0].employment[0] =
        self_owned.places[0].buildings[0].employment[0].clone();
    seed_test_worked_days(&mut self_owned.places[0], 31);
    let mut with_old_debt = state.clone();
    with_old_debt.places[0].pops[1].stock[oats] = 1;
    let old_debt = with_old_debt
        .contracts
        .add_keeper_debt(
            1,
            2,
            Date {
                year: 768,
                month: 1,
                day: 1,
                hour: 0,
            },
            200_000,
        )
        .unwrap();
    let ledger = run_closing_payday(
        &rules,
        &mut state,
        Date {
            year: 768,
            month: 2,
            day: 1,
            hour: 0,
        },
    )
    .unwrap();
    assert_eq!(state.places[0].pops[0].stock[oats], 1);
    assert_eq!(state.places[0].pops[1].stock[oats], 2);
    assert_eq!(state.places[0].buildings[0].stock[oats], 0);
    assert!(state.contracts.keeper_debts.is_empty());
    assert_eq!(ledger.stock_before[oats], ledger.stock_after[oats]);
    let ledger = run_closing_payday(
        &rules,
        &mut with_old_debt,
        Date {
            year: 768,
            month: 2,
            day: 1,
            hour: 0,
        },
    )
    .unwrap();
    assert_eq!(with_old_debt.places[0].pops[0].stock[oats], 2);
    assert_eq!(with_old_debt.places[0].pops[1].stock[oats], 2);
    assert_eq!(
        with_old_debt.contracts.keeper_debts[&old_debt].principal_milli,
        100_000
    );
    assert_eq!(ledger.stock_before[oats], ledger.stock_after[oats]);
    for fixture in [&mut vacant, &mut self_owned] {
        run_closing_payday(
            &rules,
            fixture,
            Date {
                year: 768,
                month: 2,
                day: 1,
                hour: 0,
            },
        )
        .unwrap();
        assert_eq!(fixture.places[0].pops[0].stock[oats], 3);
        assert_eq!(fixture.places[0].pops[1].stock[oats], 0);
        assert_eq!(fixture.places[0].buildings[0].stock[oats], 0);
        assert!(fixture.contracts.keeper_debts.is_empty());
    }
}

/// A peasant pop's barn whose one keeper is the only person of a labourer pop, with 31 worked days and four oats to pay from.
fn sole_keeper_fixture() -> (Rules, EconomyState) {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let mut state = shipped_production_fixture(&rules);
    let place = &mut state.places[0];
    place.pops.truncate(2);
    for (index, pop) in place.pops.iter_mut().enumerate() {
        pop.id = u64::try_from(index + 1).unwrap();
        pop.kind = if index == 0 { "peasant" } else { "labourer" }.into();
        pop.workers = 1;
        pop.dependents = 0;
        pop.employment = vec![Employment::default()];
        pop.stock.fill(0);
    }
    place.prices_milli = rules
        .goods
        .iter()
        .map(|good| good.base_price * 1_000)
        .collect();
    place.price_drift_carries = vec![0; rules.goods.len()];
    let oats = good_at(&rules, "oats");
    place.prices_milli[oats] = 100_000;
    place.market.enter(u32::try_from(oats).unwrap(), 100_000);
    place.counters = CounterBuckets::for_place(rules.goods.len());
    place.pops[0].stock[oats] = 4;
    let row = StorageStart {
        kind: "barn".into(),
        levels: 1,
        owner_type: "peasant".into(),
        method: "timber_wattle".into(),
    };
    let mut barn = opening_storage(&rules, &place.pops, &row, "fixture", 0).unwrap();
    barn.wage_offers.insert("keepers".into(), 400_000);
    assert!(barn.employment[1].add_sex_job("keepers", population::Sex::Man, 1));
    place.pops[1].employment[0] = barn.employment[1].clone();
    place.buildings = vec![barn];
    seed_test_worked_days(place, 31);
    for id in [1, 2] {
        state
            .contracts
            .credit
            .insert(id, contracts::Credit::new(500).unwrap());
    }
    (rules, state)
}

#[test]
fn later_keeper_hire_earns_the_saved_offer_and_a_departure_earns_nothing() {
    let (rules, mut state) = sole_keeper_fixture();
    let oats = good_at(&rules, "oats");
    rehydrate_market_prices(&rules, &mut state).unwrap();
    let mut reloaded = EconomyState::from_bytes(&state.to_bytes().unwrap()).unwrap();
    rehydrate_market_prices(&rules, &mut reloaded).unwrap();
    let mut departed = state.clone();
    departed.places[0].buildings[0].employment[1] = Employment::default();
    departed.places[0].pops[1].employment[0] = Employment::default();
    departed.places[0].trade.worked_days_millionths.clear();
    let payday = Date {
        year: 768,
        month: 4,
        day: 1,
        hour: 0,
    };
    run_closing_payday(&rules, &mut state, payday).unwrap();
    run_closing_payday(&rules, &mut reloaded, payday).unwrap();
    assert_eq!(state, reloaded);
    assert_eq!(state.places[0].pops[1].stock[oats], 4);
    run_closing_payday(&rules, &mut departed, payday).unwrap();
    assert_eq!(departed.places[0].pops[1].stock[oats], 0);
    assert_eq!(departed.places[0].pops[0].stock[oats], 4);
    assert!(departed.contracts.keeper_debts.is_empty());
}

/// The last person of the keeper pop dies anonymously, as an ordinary death does.
fn keeper_pop_dies_out(rules: &Rules, state: &mut EconomyState) {
    prepare_test_people(&mut state.places[0]);
    place_deaths::remove_with_estates(
        rules,
        &mut state.places[0],
        1,
        &population::Population::default(),
        population::Sex::Man,
        population::Stage::Adult,
        None,
        &mut state.contracts,
    )
    .unwrap();
    let keeper = &state.places[0].pops[1];
    assert_eq!((keeper.workers, keeper.dependents), (0, 0));
    assert!(state.contracts.estates.contains_key(&keeper.id));
}

#[test]
fn extinct_pop_of_keepers_with_a_held_estate_does_not_stop_payday() {
    let (rules, mut state) = sole_keeper_fixture();
    let oats = good_at(&rules, "oats");
    // Thirty mornings are seeded; the last one is the real attendance pass, and the keeper dies after it.
    seed_test_worked_days(&mut state.places[0], 30);
    daily_production::sample_attendance(&mut state.places[0], false).unwrap();
    assert_eq!(
        state.places[0].trade.worked_days_millionths[&(0, 1, "keepers".to_owned())],
        31_000_000
    );
    keeper_pop_dies_out(&rules, &mut state);
    let ledger = run_closing_payday(
        &rules,
        &mut state,
        Date {
            year: 768,
            month: 4,
            day: 1,
            hour: 0,
        },
    )
    .unwrap();
    assert_eq!(ledger.places[0].payday_keeper_paid[oats], 0);
    assert_eq!(state.places[0].pops[0].stock[oats], 4);
    assert_eq!(state.places[0].pops[1].stock[oats], 0);
    assert!(state.places[0].buildings[0].wage_arrears.is_empty());
    assert!(state.places[0].buildings[0].wage_current.is_empty());
    assert!(state.contracts.keeper_debts.is_empty());
}

#[test]
fn extinct_pop_of_keepers_with_a_released_estate_is_paid_nothing() {
    let (rules, mut state) = sole_keeper_fixture();
    let oats = good_at(&rules, "oats");
    // One unit cannot cover the wage, so a surviving claim would leave both a payment and a debt.
    state.places[0].pops[0].stock[oats] = 1;
    seed_test_worked_days(&mut state.places[0], 20);
    keeper_pop_dies_out(&rules, &mut state);
    let mut book = state.contracts.clone();
    contracts::release_settled_estates(&rules, &mut state, &mut book).unwrap();
    state.contracts = book;
    assert!(state.contracts.estates.is_empty());
    // A later morning of the month writes no new row for a pop with no workers.
    daily_production::sample_attendance(&mut state.places[0], false).unwrap();
    let ledger = run_closing_payday(
        &rules,
        &mut state,
        Date {
            year: 768,
            month: 4,
            day: 1,
            hour: 0,
        },
    )
    .unwrap();
    assert_eq!(
        (
            ledger.places[0].payday_keeper_paid[oats],
            state.contracts.keeper_debts.len(),
        ),
        (0, 0),
        "oats paid to the dead keepers, debts owed to them"
    );
    assert_eq!(state.places[0].pops[0].stock[oats], 1);
    assert_eq!(state.places[0].pops[1].stock[oats], 0);
}

#[test]
fn a_pop_of_keepers_whose_last_person_joins_the_owners_is_paid_nothing() {
    let (rules, mut state) = sole_keeper_fixture();
    let oats = good_at(&rules, "oats");
    prepare_test_people(&mut state.places[0]);
    let id = state.places[0].id.clone();
    let man = population::PersonCell {
        sex: population::Sex::Man,
        stage: population::Stage::Adult,
        childhood_mark: false,
    };
    state
        .move_character_head_named((&id, 1), (&id, 0), man)
        .unwrap();
    let first = Date {
        year: 768,
        month: 4,
        day: 1,
        hour: 0,
    };
    let ledger = run_closing_payday(&rules, &mut state, first).unwrap();
    assert_eq!(ledger.places[0].payday_keeper_paid[oats], 0);
    assert_eq!(state.places[0].pops[0].stock[oats], 4);
    assert!(state.contracts.keeper_debts.is_empty());
}

#[test]
fn keeper_claims_prorate_each_pop_then_split_and_omit_self_payment() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let state = shipped_production_fixture(&rules);
    let pops = &state.places[0].pops[..2];
    let row = StorageStart {
        kind: "barn".into(),
        levels: 2,
        owner_type: "peasant".into(),
        method: "timber_wattle".into(),
    };
    let mut barn = opening_storage(&rules, pops, &row, "fixture", 0).unwrap();
    assert!(barn.employment[0].add_sex_job("keepers", population::Sex::Man, 1));
    assert!(barn.employment[1].add_sex_job("keepers", population::Sex::Man, 1));
    barn.wage_offers.insert("keepers".into(), 40_000);
    assert_eq!(
        storage_keeper_claims(&rules, &barn, &[750, 250], &[0, 0], 30).unwrap(),
        [vec![0, 30_000], vec![10_000, 0]]
    );
    assert_eq!(
        storage_keeper_claims(&rules, &barn, &[750, 250], &[0, 15], 30).unwrap(),
        [vec![0, 15_000], vec![10_000, 0]]
    );
    let worked = BTreeMap::from([
        ((9, 0, "keepers".to_owned()), 30_000_000),
        ((9, 1, "keepers".to_owned()), 15_000_000),
    ]);
    assert_eq!(
        storage_keeper_claims_with_days(&rules, &barn, &[750, 250], &[], 30, Some((9, &worked)))
            .unwrap(),
        [vec![0, 15_000], vec![10_000, 0]]
    );
    assert!(storage_keeper_claims(&rules, &barn, &[750, 251], &[], 30).is_err());
}

#[test]
fn shipped_keeper_debt_is_forced_open_ended_and_not_tradable() {
    let rules = shipped_rules();
    let debt = rules
        .contract_kinds
        .iter()
        .find(|kind| kind.id == "debt")
        .unwrap();
    assert_eq!(debt.sides, ["creditor", "debtor"]);
    assert_eq!(debt.seeking_rule, "never");
    assert!(debt.active_limits.is_empty() && debt.new_limits.is_empty());
    assert_eq!(debt.range_m, None);
    assert_eq!(debt.breakable_sides, [false, false]);
    assert_eq!(debt.tradable_sides, [false, false]);
    assert_eq!(debt.duration_periods, None);
    assert!(debt.allow_open_ended);
    assert_eq!(debt.rate_pm, 0);
}

#[test]
fn monthly_storage_hiring_fills_all_keeper_places_without_intake_cap() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    rules.hire_pm = 1;
    assert!(hiring_cap(3, rules.hire_pm).unwrap() < 3);
    let mut state = shipped_production_fixture(&rules);
    let place = &mut state.places[0];
    place.pops.truncate(1);
    let pop = &mut place.pops[0];
    pop.workers = 3;
    pop.dependents = 0;
    pop.cells = population::Population::default();
    pop.cells.men.adults = 3;
    pop.employment = vec![Employment::default()];
    let row = StorageStart {
        kind: "barn".into(),
        levels: 3,
        owner_type: "peasant".into(),
        method: "timber_wattle".into(),
    };
    place.buildings = vec![opening_storage(&rules, &place.pops, &row, "fixture", 0).unwrap()];
    let named = BTreeMap::from([("fixture".into(), vec![population::Population::default()])]);
    let empty = BTreeMap::new();
    place_hiring::fill_places(
        &rules,
        &mut state,
        &place_hiring::FillInputs {
            named: &named,
            nearby: &empty,
            degree_hours: &BTreeMap::new(),
            placement: None,
        },
    )
    .unwrap();
    assert_eq!(
        state.places[0].buildings[0].employment[0]
            .jobs
            .get("keepers"),
        Some(&3)
    );
    rules
        .pop_types
        .iter_mut()
        .find(|kind| kind.id == "peasant")
        .unwrap()
        .min_wage_pm = 1_000;
    let place = &mut state.places[0];
    place.prices_milli.fill(10_000);
    place.pops[0].consumption.necessities_pm = 1_000;
    place.pops[0].consumption.food_part_pm = 1_000;
    assert!(
        wages::pop_minimum_wage(&rules, &place.prices_milli, &place.pops[0], "peasant").unwrap()
            > 0
    );
    place.buildings[0].wage_offers.insert("keepers".into(), 0);
    let mut rival = place.buildings[0].clone();
    rival.employment = vec![Employment::default()];
    place.buildings.push(rival);
    place.pops[0].employment.push(Employment::default());
    fill_monthly_hiring(&rules, place).unwrap();
    assert_eq!(
        place.buildings[0].employment[0].jobs.get("keepers"),
        Some(&3)
    );
    let eligible = [true];
    let leave = [3];
    let named = [population::Population::default()];
    let quitters = place_hiring::quitters(
        &rules,
        place,
        &place_hiring::QuitterInputs {
            named: &named,
            destination_building: 1,
            destination_job: "keepers",
            offer: 50_000,
            leave: &leave,
            eligible: &eligible,
            pass: 1,
            pop_types: &[],
            placed: None,
        },
    )
    .unwrap();
    assert!(
        quitters.is_empty(),
        "keepers do not leave for a better offer"
    );
}

#[test]
fn storage_keeper_offer_uses_highest_eligible_household_minimum() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let mut state = shipped_production_fixture(&rules);
    let place = &mut state.places[0];
    place.pops.truncate(2);
    place.prices_milli = rules
        .goods
        .iter()
        .map(|good| good.base_price * 1_000)
        .collect();
    for (pop, food_part) in place.pops.iter_mut().zip([1_000, 500]) {
        pop.kind = "peasant".into();
        pop.consumption.food_part_pm = food_part;
    }
    let minima = place
        .pops
        .iter()
        .map(|pop| wages::pop_minimum_wage(&rules, &place.prices_milli, pop, &pop.kind).unwrap())
        .collect::<Vec<_>>();
    assert!(minima[0] > minima[1]);
    let expected = minima[0];
    let row = StorageStart {
        kind: "barn".into(),
        levels: 1,
        owner_type: "peasant".into(),
        method: "timber_wattle".into(),
    };
    place.buildings = vec![opening_storage(&rules, &place.pops, &row, "test", 0).unwrap()];
    wage_offers::commit_wage_offers(
        &rules,
        place,
        None,
        1,
        &FarmlandQuality::uniform(rules.fertility_reference_pm),
    )
    .unwrap();
    assert_eq!(
        place.buildings[0].wage_offers.get("keepers"),
        Some(&expected)
    );
    place.buildings[0].abandoned = true;
    for pop in &mut place.pops {
        pop.workers = 0;
        pop.dependents = 0;
    }
    wage_offers::commit_wage_offers(
        &rules,
        place,
        None,
        1,
        &FarmlandQuality::uniform(rules.fertility_reference_pm),
    )
    .unwrap();
    assert_eq!(place.buildings[0].wage_offers.get("keepers"), Some(&0));
    let mut restored = EconomyState::from_bytes(&state.to_bytes().unwrap()).unwrap();
    validate_wage_state(&rules, &restored).unwrap();
    restored.places[0].buildings[0].wage_offers.clear();
    assert!(validate_wage_state(&rules, &restored).is_err());
}
