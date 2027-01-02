//! Keeper wages, debt payment order, rewards, and estate settlement.

use super::*;

#[test]
fn keeper_debt_payday_holds_receipts_until_all_debtors_have_paid() {
    let rules = crate::fixtures::rules();
    let oats = crate::fixtures::good(&rules, "oats");
    let mut place = crate::fixtures::place(&rules, 3);
    for (index, pop) in place.pops.iter_mut().enumerate() {
        pop.id = u64::try_from(index + 1).unwrap();
    }
    place.pops[0].stock[oats] = 10;
    let key = u32::try_from(oats).unwrap();
    place.pops[0].consumption.stock_spoilage.set(key, 900_000);
    place.pops[0].workers = 1;
    place.pops[0].dependents = 0;
    place.month_food_reference = Some(FoodReference {
        price_milli: 20_000,
        kcal: 72_000,
    });
    place.prices_milli[oats] = 1_000;
    let mut state = crate::fixtures::world(vec![place]);
    for pop in [1, 2, 3] {
        state
            .contracts
            .credit
            .insert(pop, Credit::new(500).unwrap());
    }
    state
        .contracts
        .add_keeper_debt(2, 1, date(768, 1, 1), 10_000)
        .unwrap();
    let second = state
        .contracts
        .add_keeper_debt(3, 2, date(768, 1, 1), 10_000)
        .unwrap();
    state.contracts.years.clear();
    let prices = state
        .places
        .iter()
        .map(|place| place.prices_milli.clone())
        .collect::<Vec<_>>();
    let before_out = state.places[0].pops[0]
        .consumption
        .food_out_history
        .expected_kcal();
    let before_in = state.places[0].pops[1]
        .consumption
        .food_history
        .expected_kcal();
    let flows = pay_keeper_debts_traced(&rules, &mut state, date(768, 2, 1), &prices).unwrap();
    assert_eq!(flows[0].0[oats], 10);
    assert_eq!(flows[0].1[oats], 10);
    assert_eq!(
        state.places[0].pops[0]
            .consumption
            .food_out_history
            .expected_kcal()
            - before_out,
        406_000
    );
    assert_eq!(
        state.places[0].pops[1]
            .consumption
            .food_history
            .expected_kcal()
            - before_in,
        406_000
    );
    assert_eq!(state.places[0].pops[0].stock[oats], 0);
    assert_eq!(state.places[0].pops[1].stock[oats], 10);
    assert_eq!(
        state.places[0].pops[0].consumption.stock_spoilage.get(key),
        0
    );
    assert_eq!(
        state.places[0].pops[1].consumption.stock_spoilage.get(key),
        900_000
    );
    assert_eq!(state.places[0].pops[2].stock[oats], 0);
    assert_eq!(
        state.contracts.keeper_debts[&second].principal_milli,
        10_000
    );
    assert_eq!(state.contracts.credit[&1].value(), 510);
    assert!(state.contracts.years[&1].owed && !state.contracts.years[&1].short);
    assert!(state.contracts.years[&2].owed && state.contracts.years[&2].short);
}

#[test]
fn keeper_debt_payday_holds_cross_place_receipts_before_other_debts() {
    let rules = crate::fixtures::rules();
    let oats = crate::fixtures::good(&rules, "oats");
    let mut first = crate::fixtures::place(&rules, 1);
    first.id = "first".into();
    first.pops[0].id = 1;
    first.pops[0].stock[oats] = 10;
    first.month_food_reference = Some(FoodReference {
        price_milli: 20_000,
        kcal: 72_000,
    });
    first.prices_milli[oats] = 1_000;
    let mut second = crate::fixtures::place(&rules, 2);
    second.id = "second".into();
    second.pops[0].id = 2;
    second.pops[1].id = 3;
    second.prices_milli[oats] = 1_000;
    let mut state = crate::fixtures::world(vec![first, second]);
    for pop in [1, 2, 3] {
        state
            .contracts
            .credit
            .insert(pop, Credit::new(500).unwrap());
    }
    state
        .contracts
        .add_keeper_debt(2, 1, date(768, 1, 1), 10_000)
        .unwrap();
    let second_debt = state
        .contracts
        .add_keeper_debt(3, 2, date(768, 1, 1), 10_000)
        .unwrap();
    let prices = state
        .places
        .iter()
        .map(|place| place.prices_milli.clone())
        .collect::<Vec<_>>();
    let mut reversed = state.clone();
    reversed.places.reverse();
    let mut reversed_prices = prices.clone();
    reversed_prices.reverse();
    let flows = pay_keeper_debts_traced(&rules, &mut state, date(768, 2, 1), &prices).unwrap();
    assert_eq!((flows[0].0[oats], flows[0].1[oats]), (10, 0));
    assert_eq!((flows[1].0[oats], flows[1].1[oats]), (0, 10));
    pay_keeper_debts(&rules, &mut reversed, date(768, 2, 1), &reversed_prices).unwrap();
    assert_eq!(state.places[1].pops[0].stock[oats], 10);
    assert_eq!(state.places[1].pops[1].stock[oats], 0);
    assert_eq!(
        state.contracts.keeper_debts[&second_debt].principal_milli,
        10_000
    );
    reversed.places.reverse();
    assert_eq!(
        state, reversed,
        "place order cannot change held debt receipts"
    );
}

#[test]
fn keeper_wages_use_personal_stock_and_charge_one_pair_once() {
    let rules = crate::fixtures::rules();
    let oats = crate::fixtures::good(&rules, "oats");
    let mut place = crate::fixtures::place(&rules, 2);
    place.pops[0].id = 1;
    place.pops[1].id = 2;
    place.pops[0].stock[oats] = 10;
    place.prices_milli[oats] = 1_000;
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    crate::swap_tests::own(&mut place, farm, 0, 1);
    place.buildings[farm].stock[oats] = 10;
    let mut state = crate::fixtures::world(vec![place]);
    state.contracts.credit.insert(1, Credit::new(500).unwrap());
    state.contracts.credit.insert(2, Credit::new(500).unwrap());
    let prices = state
        .places
        .iter()
        .map(|place| place.prices_milli.clone())
        .collect::<Vec<_>>();
    state.places[0].prices_milli[oats] = 2_000;
    let before_out = state.places[0].pops[0]
        .consumption
        .food_out_history
        .expected_kcal();
    let before_in = state.places[0].pops[1]
        .consumption
        .food_history
        .expected_kcal();
    let flows = pay_keeper_wages_traced(
        &rules,
        &mut state,
        date(768, 1, 1),
        &[(1, 2, 10_000), (1, 2, 10_000)],
        &prices,
    )
    .unwrap();
    assert_eq!(flows[0].0[oats], 10);
    assert_eq!(flows[0].1[oats], 10);
    assert_eq!(
        state.places[0].pops[0]
            .consumption
            .food_out_history
            .expected_kcal()
            - before_out,
        406_000
    );
    assert_eq!(
        state.places[0].pops[1]
            .consumption
            .food_history
            .expected_kcal()
            - before_in,
        406_000
    );
    assert_eq!(state.places[0].pops[0].stock[oats], 0);
    assert_eq!(state.places[0].pops[1].stock[oats], 10);
    assert_eq!(state.places[0].buildings[farm].stock[oats], 10);
    assert_eq!(state.contracts.credit[&1].value(), 475);
    assert_eq!(
        state
            .contracts
            .keeper_debts
            .values()
            .next()
            .unwrap()
            .principal_milli,
        10_000
    );
}

#[test]
fn comfort_set_aside_stays_within_the_holding_when_a_keeper_wage_takes_the_fuel() {
    let rules = crate::fixtures::rules();
    let peat = crate::fixtures::good(&rules, "peat");
    let mut place = crate::fixtures::place(&rules, 2);
    place.pops[0].id = 1;
    place.pops[0].workers = 2;
    place.pops[0].dependents = 0;
    place.pops[0].stock[peat] = 130;
    place.pops[1].id = 2;
    place.prices_milli[peat] = 1_000;
    place.dh_months = vec![60_000; 12];
    ck_economy::internal::fuel::assign_comfort_with_locks(
        &rules,
        &mut place,
        &PlaceEstateLocks::default(),
    )
    .unwrap();
    // The ten loads the wage leaves hold less heat than the set-aside.
    assert!(place.pops[0].consumption.comfort_milli > 7_000);
    let mut state = crate::fixtures::world(vec![place]);
    state.contracts.credit.insert(1, Credit::new(500).unwrap());
    state.contracts.credit.insert(2, Credit::new(500).unwrap());
    let prices = vec![state.places[0].prices_milli.clone()];
    crate::validate_fuel_state(&rules, &state).unwrap();

    let flows = pay_keeper_wages_traced(
        &rules,
        &mut state,
        date(768, 1, 1),
        &[(1, 2, 120_000)],
        &prices,
    )
    .unwrap();

    assert_eq!((flows[0].0[peat], flows[0].1[peat]), (120, 120));
    assert_eq!(state.places[0].pops[0].stock[peat], 10);
    assert_eq!(state.places[0].pops[1].stock[peat], 120);
    assert!(state.contracts.keeper_debts.is_empty());
    assert_eq!(state.contracts.credit[&1].value(), 500);
    crate::validate_fuel_state(&rules, &state).unwrap();
    let pop = &state.places[0].pops[0];
    let holding =
        ck_economy::fuel::fuel_holding(&rules, &pop.stock, pop.consumption.hearth_milli).unwrap();
    assert!(u128::from(pop.consumption.comfort_milli) <= holding);
}

#[test]
fn held_keeper_debt_deliveries_use_creation_order_and_receiver_overflow() {
    let mut rules = crate::fixtures::rules();
    let oats = crate::fixtures::good(&rules, "oats");
    let barley = crate::fixtures::good(&rules, "barley");
    for good in [oats, barley] {
        rules.goods[good].volume_ml = 720_000;
        rules.goods[good].pop_limit_milli = 1_000;
        rules.goods[good].stacked_outside = false;
    }
    let mut places = (0..3)
        .map(|index| {
            let mut place = crate::fixtures::place(&rules, 1);
            place.id = format!("place-{index}");
            place.pops[0].id = u64::try_from(index + 1).unwrap();
            place.pops[0].workers = 1;
            place.pops[0].dependents = 0;
            place.pops[0].stock.fill(0);
            place.prices_milli[oats] = 1_000;
            place.prices_milli[barley] = 1_000;
            place.month_food_reference = Some(FoodReference {
                price_milli: 20_000,
                kcal: 72_000,
            });
            place
        })
        .collect::<Vec<_>>();
    places[0].pops[0].stock[oats] = 1;
    places[1].pops[0].stock[barley] = 1;
    let mut state = crate::fixtures::world(places);
    for id in [1, 2, 3] {
        state.contracts.credit.insert(id, Credit::new(500).unwrap());
    }
    state
        .contracts
        .add_keeper_debt(3, 1, date(768, 1, 1), 1_000)
        .unwrap();
    state
        .contracts
        .add_keeper_debt(3, 2, date(768, 1, 1), 1_000)
        .unwrap();
    let prices = state
        .places
        .iter()
        .map(|place| place.prices_milli.clone())
        .collect::<Vec<_>>();
    let debtor_out = state.places[1].pops[0]
        .consumption
        .food_out_history
        .expected_kcal();
    let recipient_in = state.places[2].pops[0]
        .consumption
        .food_history
        .expected_kcal();
    let mut reversed = state.clone();
    reversed.places.reverse();
    let mut reversed_prices = prices.clone();
    reversed_prices.reverse();
    pay_keeper_debts(&rules, &mut state, date(768, 2, 1), &prices).unwrap();
    pay_keeper_debts(&rules, &mut reversed, date(768, 2, 1), &reversed_prices).unwrap();
    assert_eq!(state.places[2].pops[0].stock[oats], 1);
    assert_eq!(state.places[2].pops[0].stock[barley], 0);
    assert_eq!(state.places[2].counters.current.lost[barley], 1);
    assert_eq!(
        state.places[1].pops[0]
            .consumption
            .food_out_history
            .expected_kcal()
            - debtor_out,
        67_600
    );
    assert_eq!(
        state.places[2].pops[0]
            .consumption
            .food_history
            .expected_kcal()
            - recipient_in,
        40_600
    );
    assert!(state.contracts.keeper_debts.is_empty());
    reversed.places.reverse();
    assert_eq!(state, reversed);
}

#[test]
fn keeper_debt_size_rewards_and_january_flags_use_the_correct_year() {
    let rules = crate::fixtures::rules();
    let oats = crate::fixtures::good(&rules, "oats");
    let mut place = crate::fixtures::place(&rules, 3);
    for (index, pop) in place.pops.iter_mut().enumerate() {
        pop.id = u64::try_from(index + 1).unwrap();
        pop.workers = if index == 2 { 100 } else { 30 };
        pop.dependents = 0;
        pop.stock.fill(0);
    }
    place.pops[0].stock[oats] = 11;
    place.pops[1].stock[oats] = 91;
    place.prices_milli[oats] = 1_000;
    place.month_food_reference = Some(FoodReference {
        price_milli: 6_000,
        kcal: 72_000,
    });
    let mut state = crate::fixtures::world(vec![place]);
    for id in [1, 2, 3] {
        state.contracts.credit.insert(id, Credit::new(500).unwrap());
    }
    state.contracts.begin_year(768).unwrap();
    state
        .contracts
        .add_keeper_debt(3, 1, date(769, 1, 1), 10_000)
        .unwrap();
    state
        .contracts
        .add_keeper_debt(3, 2, date(769, 1, 1), 90_000)
        .unwrap();
    state.contracts.begin_year(769).unwrap();
    assert_eq!(state.contracts.credit[&1].value(), 500);
    assert_eq!(state.contracts.credit[&2].value(), 500);
    let prices = vec![state.places[0].prices_milli.clone()];
    pay_keeper_debts(&rules, &mut state, date(769, 2, 1), &prices).unwrap();
    assert_eq!(state.contracts.credit[&1].value(), 501);
    assert_eq!(state.contracts.credit[&2].value(), 510);
    assert!(state.contracts.years[&1].owed && !state.contracts.years[&1].short);
    assert!(state.contracts.years[&2].owed && !state.contracts.years[&2].short);
    pay_keeper_wages(
        &rules,
        &mut state,
        date(770, 1, 1),
        &[(1, 3, 1_000), (2, 3, 1_000)],
        &prices,
    )
    .unwrap();
    state.contracts.begin_year(770).unwrap();
    assert_eq!(state.contracts.credit[&1].value(), 506);
    assert_eq!(state.contracts.credit[&2].value(), 515);
}

#[test]
fn merged_keeper_debt_reward_includes_both_saved_payment_histories() {
    let rules = crate::fixtures::rules();
    let oats = crate::fixtures::good(&rules, "oats");
    let mut place = crate::fixtures::place(&rules, 2);
    place.pops[0].id = 2;
    place.pops[0].workers = 1;
    place.pops[0].dependents = 0;
    place.pops[0].stock.fill(0);
    place.pops[0].stock[oats] = 7;
    place.pops[1].id = 3;
    place.prices_milli[oats] = 1_000;
    place.month_food_reference = Some(FoodReference {
        price_milli: 20_000,
        kcal: 72_000,
    });
    let mut state = crate::fixtures::world(vec![place]);
    for id in [1, 2, 3] {
        state.contracts.credit.insert(id, Credit::new(500).unwrap());
    }
    let old = state
        .contracts
        .add_keeper_debt(3, 1, date(768, 1, 1), 6_000)
        .unwrap();
    let other = state
        .contracts
        .add_keeper_debt(3, 2, date(768, 1, 1), 4_000)
        .unwrap();
    state
        .contracts
        .keeper_debts
        .get_mut(&old)
        .unwrap()
        .repay(2_000)
        .unwrap();
    state
        .contracts
        .keeper_debts
        .get_mut(&other)
        .unwrap()
        .repay(1_000)
        .unwrap();
    state.contracts.merge_full(1, 2, 1, 1).unwrap();
    assert_eq!(state.contracts.keeper_debts[&old].principal_milli, 7_000);
    assert_eq!(
        state.contracts.keeper_debts[&old].given_value,
        3_000_000_000
    );
    let mut bytes = Vec::new();
    state.contracts.encode(&mut bytes).unwrap();
    state.contracts = ContractBook::decode(&mut Reader::new(&bytes)).unwrap();
    let prices = vec![state.places[0].prices_milli.clone()];
    pay_keeper_debts(&rules, &mut state, date(768, 2, 1), &prices).unwrap();
    assert!(state.contracts.keeper_debts.is_empty());
    assert_eq!(state.contracts.credit[&2].value(), 510);
}

#[test]
fn old_keeper_debt_is_visited_once_before_new_wage_shortfalls() {
    let rules = crate::fixtures::rules();
    let oats = crate::fixtures::good(&rules, "oats");
    let mut place = crate::fixtures::place(&rules, 3);
    for (index, pop) in place.pops.iter_mut().enumerate() {
        pop.id = u64::try_from(index + 1).unwrap();
        pop.stock.fill(0);
    }
    place.pops[0].stock[oats] = 10;
    place.prices_milli[oats] = 1_000;
    let mut state = crate::fixtures::world(vec![place]);
    for id in [1, 2, 3] {
        state.contracts.credit.insert(id, Credit::new(500).unwrap());
    }
    let old = state
        .contracts
        .add_keeper_debt(2, 1, date(768, 1, 1), 20_000)
        .unwrap();
    state.contracts.years.clear();
    let prices = vec![state.places[0].prices_milli.clone()];
    pay_keeper_debts(&rules, &mut state, date(768, 2, 1), &prices).unwrap();
    assert_eq!(state.contracts.keeper_debts[&old].principal_milli, 10_000);
    pay_keeper_wages(
        &rules,
        &mut state,
        date(768, 2, 1),
        &[(1, 2, 10_000), (1, 3, 10_000)],
        &prices,
    )
    .unwrap();
    assert_eq!(state.contracts.keeper_debts[&old].principal_milli, 20_000);
    assert_eq!(state.contracts.keeper_debts.len(), 2);
    assert_eq!(
        state
            .contracts
            .keeper_debts
            .values()
            .map(|debt| debt.principal_milli)
            .sum::<u128>(),
        30_000
    );
    assert_eq!(state.contracts.credit[&1].value(), 400);
    assert!(state.contracts.years[&1].owed && state.contracts.years[&1].short);
}

#[test]
fn keeper_wages_follow_building_order_and_book_the_later_shortfall() {
    let rules = crate::fixtures::rules();
    let oats = crate::fixtures::good(&rules, "oats");
    let mut place = crate::fixtures::place(&rules, 3);
    for (index, pop) in place.pops.iter_mut().enumerate() {
        pop.id = u64::try_from(index + 1).unwrap();
        pop.stock.fill(0);
    }
    place.pops[0].stock[oats] = 1;
    place.prices_milli[oats] = 1_000;
    let mut state = crate::fixtures::world(vec![place]);
    for id in [1, 2, 3] {
        state.contracts.credit.insert(id, Credit::new(500).unwrap());
    }
    let prices = vec![state.places[0].prices_milli.clone()];
    pay_keeper_wages(
        &rules,
        &mut state,
        date(768, 4, 1),
        &[(1, 2, 1_000), (1, 3, 1_000)],
        &prices,
    )
    .unwrap();
    assert_eq!(state.places[0].pops[0].stock[oats], 0);
    assert_eq!(state.places[0].pops[1].stock[oats], 1);
    assert_eq!(state.places[0].pops[2].stock[oats], 0);
    assert_eq!(state.contracts.credit[&1].value(), 450);
    let (&number, debt) = state.contracts.keeper_debts.iter().next().unwrap();
    assert_eq!(state.contracts.keeper_debts.len(), 1);
    assert_eq!(state.contracts.records[&number].parties, [3, 1]);
    assert_eq!(debt.principal_milli, 1_000);
}

#[test]
fn keeper_debt_is_cancelled_when_its_creditor_dies() {
    let rules = crate::fixtures::rules();
    let oats = crate::fixtures::good(&rules, "oats");
    let mut place = crate::fixtures::place(&rules, 2);
    place.pops[0].id = 1;
    place.pops[1].id = 2;
    place.pops[1].stock[oats] = 10;
    let mut book = ContractBook::default();
    book.add_keeper_debt(1, 2, date(768, 1, 1), 10_000).unwrap();
    book.capture_estate(&place, 0).unwrap();
    place.pops[0].workers = 0;
    place.pops[0].dependents = 0;
    let mut state = crate::fixtures::world(vec![place]);
    settle_held_contracts(&rules, &mut state, &mut book, 0).unwrap();
    assert!(book.records.is_empty() && book.keeper_debts.is_empty());
    assert_eq!(state.places[0].pops[1].stock[oats], 10);
}

#[test]
fn keeper_debt_dissolves_when_both_estates_are_held() {
    let rules = crate::fixtures::rules();
    let oats = crate::fixtures::good(&rules, "oats");
    let mut place = crate::fixtures::place(&rules, 2);
    place.pops[0].id = 1;
    place.pops[1].id = 2;
    place.pops[1].stock[oats] = 10;
    let mut book = ContractBook::default();
    book.add_keeper_debt(1, 2, date(768, 1, 1), 10_000).unwrap();
    book.capture_estate(&place, 0).unwrap();
    book.capture_estate(&place, 1).unwrap();
    for pop in &mut place.pops {
        pop.workers = 0;
        pop.dependents = 0;
    }
    let mut state = crate::fixtures::world(vec![place]);
    settle_held_contracts(&rules, &mut state, &mut book, 0).unwrap();
    assert!(book.records.is_empty() && book.keeper_debts.is_empty());
    assert_eq!(state.places[0].pops[1].stock[oats], 10);
}

#[test]
fn keeper_debt_estate_does_not_overpay_with_a_cow() {
    let rules = crate::fixtures::rules();
    let oats = crate::fixtures::good(&rules, "oats");
    let cattle = rules
        .herd_species
        .iter()
        .position(|species| species.animal == "cattle")
        .unwrap();
    let cattle_good = crate::fixtures::good(&rules, "cattle");
    let mut place = crate::fixtures::place(&rules, 2);
    place.pops[0].id = 1;
    place.pops[1].id = 2;
    for pop in &mut place.pops {
        pop.stock.fill(0);
    }
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    crate::swap_tests::own(&mut place, farm, 0, 1);
    place.buildings[farm].stock.fill(0);
    place.buildings[farm].stock[oats] = 2;
    place.buildings[farm].herds = vec![0; rules.herd_species.len()];
    place.buildings[farm].herds[cattle] = 1;
    place.market.enter(u32::try_from(oats).unwrap(), 3_000);
    place
        .market
        .enter(u32::try_from(cattle_good).unwrap(), 12_000);
    let mut book = ContractBook::default();
    book.add_keeper_debt(2, 1, date(768, 1, 1), 7_000).unwrap();
    book.capture_estate(&place, 0).unwrap();
    place.pops[0].workers = 0;
    place.pops[0].dependents = 0;
    let mut state = crate::fixtures::world(vec![place]);
    settle_held_contracts(&rules, &mut state, &mut book, 0).unwrap();
    assert_eq!(state.places[0].buildings[farm].herds[cattle], 1);
    assert_eq!(state.places[0].buildings[farm].stock[oats], 0);
    assert_eq!(state.places[0].pops[1].stock[oats], 2);
    assert!(book.keeper_debts.is_empty());
}

#[test]
fn keeper_debt_estate_exhausts_personal_goods_before_more_valuable_building_goods() {
    let rules = crate::fixtures::rules();
    let oats = crate::fixtures::good(&rules, "oats");
    let barley = crate::fixtures::good(&rules, "barley");
    let mut place = crate::fixtures::place(&rules, 2);
    place.pops[0].id = 1;
    place.pops[1].id = 2;
    place.pops[0].stock[oats] = 1;
    place.market.enter(u32::try_from(oats).unwrap(), 1_000);
    place.market.enter(u32::try_from(barley).unwrap(), 10_000);
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    crate::swap_tests::own(&mut place, farm, 0, 1);
    place.buildings[farm].stock[oats] = 9;
    place.buildings[farm].stock[barley] = 1;
    let mut book = ContractBook::default();
    book.add_keeper_debt(2, 1, date(768, 1, 1), 10_000).unwrap();
    book.capture_estate(&place, 0).unwrap();
    place.pops[0].workers = 0;
    place.pops[0].dependents = 0;
    let mut state = crate::fixtures::world(vec![place]);
    state.contracts = book.clone();
    let prices = vec![state.places[0].prices_milli.clone()];
    pay_keeper_debts(&rules, &mut state, date(768, 2, 1), &prices).unwrap();
    assert_eq!(
        state.places[0].pops[0].stock[oats], 1,
        "payday must not draw the held estate"
    );
    assert_eq!(state.places[0].buildings[farm].stock[oats], 9);
    assert_eq!(state.contracts.keeper_debts.len(), 1);
    book = state.contracts.clone();
    settle_held_contracts(&rules, &mut state, &mut book, 0).unwrap();
    assert!(book.records.is_empty() && book.keeper_debts.is_empty());
    assert_eq!(state.places[0].pops[0].stock[oats], 0);
    assert_eq!(state.places[0].buildings[farm].stock[oats], 0);
    assert_eq!(state.places[0].buildings[farm].stock[barley], 1);
    assert_eq!(state.places[0].pops[1].stock[oats], 10);
}

#[test]
fn keeper_debt_estate_payment_takes_this_months_make_out_of_the_hold() {
    let rules = crate::fixtures::rules();
    let oats = crate::fixtures::good(&rules, "oats");
    let good = u32::try_from(oats).unwrap();
    let mut place = crate::fixtures::place(&rules, 2);
    place.pops[0].id = 1;
    place.pops[1].id = 2;
    place.market.enter(good, 1_000);
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    crate::swap_tests::own(&mut place, farm, 0, 1);
    place.buildings[farm].stock[oats] = 10;
    place.buildings[farm].monthly_make.insert(good, 6);
    let building = u32::try_from(farm).unwrap();
    let mut book = ContractBook::default();
    book.add_keeper_debt(2, 1, date(768, 1, 1), 8_000).unwrap();
    book.capture_estate(&place, 0).unwrap();
    assert_eq!(book.estates[&1].building_made[&building][&good], 6);
    place.pops[0].workers = 0;
    place.pops[0].dependents = 0;
    let mut state = crate::fixtures::world(vec![place]);
    state.contracts = book.clone();
    let mut world = WorldAssets::new(&rules, &state, &book, 0).unwrap();

    run_noon_stage(
        &rules,
        &mut state,
        date(768, 2, 1),
        &std::collections::BTreeMap::new(),
        0,
    )
    .unwrap();
    assert!(state.contracts.keeper_debts.is_empty() && state.contracts.estates.is_empty());
    assert_eq!(state.places[0].pops[1].stock[oats], 8);
    assert_eq!(state.places[0].buildings[farm].stock[oats], 2);
    assert!(state.places[0].buildings[farm].monthly_make.is_empty());

    settle_held_contracts_in_world(&mut world, &mut book).unwrap();
    assert_eq!(book.estates[&1].building_made[&building][&good], 2);
    assert_eq!(world.made_locks[0][&(building, good)], 2);
}
