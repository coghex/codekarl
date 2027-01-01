//! Tests for production receipts.

use super::*;

#[test]
fn ck517_overflow_credits_the_owner_whose_account_takes_it_and_unowned_stock_credits_no_one() {
    let rules = fixtures::rules();
    let oats = fixtures::good(&rules, "oats");
    let mut place = fixtures::place(&rules, 2);
    for (index, pop) in place.pops.iter_mut().enumerate() {
        pop.kind = "peasant".into();
        pop.workers = if index == 0 { 75 } else { 25 };
        pop.dependents = 0;
        pop.stock.fill(0);
        pop.consumption.food_history = food_energy::FoodHistory::default();
        pop.stock[oats] =
            pop_store_accepts(&rules, pop.workers, &pop.stock, oats, u64::MAX).unwrap();
    }
    let farm = swap_tests::add_building(&rules, &mut place, "farm", 100);
    place.buildings[farm].method_levels[0] = 100;
    swap_tests::own(&mut place, farm, 0, 3);
    swap_tests::own(&mut place, farm, 1, 1);
    let cap = building_good_cap(&rules, &place.buildings[farm], oats).unwrap();
    let volume = receipt_capacity_ml(&rules, &place.buildings[farm]).unwrap()
        / u128::from(rules.goods[oats].volume_ml);
    place.buildings[farm].stock[oats] = cap.min(u64::try_from(volume).unwrap());
    let house = swap_tests::storehouse(&rules, &mut place);
    place.buildings[house]
        .storehouse_accounts
        .as_mut()
        .unwrap()
        .communal[oats] = 6;
    place.buildings[house].stock[oats] = 6;
    let mut unowned = place.clone();
    swap_tests::own(&mut unowned, farm, 0, 0);
    swap_tests::own(&mut unowned, farm, 1, 0);
    let deposit = |place: &mut PlaceState| {
        let mut ledger =
            PlaceProductionLedger::new(&place.id, rules.goods.len(), rules.herd_species.len());
        settle_overflow_tracked(
            &rules,
            &food_plan::AlmsDay::default(),
            &mut place.pops,
            &mut place.buildings,
            farm,
            oats,
            &[(None, 1)],
            &mut place.counters,
            &mut ledger,
            true,
        )
        .unwrap();
    };
    deposit(&mut place);
    // The unit is the larger owner's, in its own account (CK-661).
    let accounts = place.buildings[house].storehouse_accounts.as_ref().unwrap();
    assert_eq!(
        (
            accounts.communal[oats],
            accounts.pops[0][oats],
            accounts.pops[1][oats]
        ),
        (6, 1, 0)
    );
    assert_eq!(
        place.pops[0].consumption.food_history.expected_kcal(),
        40_600
    );
    assert_eq!(place.pops[1].consumption.food_history.expected_kcal(), 0);

    deposit(&mut unowned);
    assert_eq!(
        unowned.buildings[house]
            .storehouse_accounts
            .as_ref()
            .unwrap()
            .communal[oats],
        7
    );
    assert!(
        unowned
            .pops
            .iter()
            .all(|pop| pop.consumption.food_history.expected_kcal() == 0)
    );
    let shares = vec![vec![0, 0], vec![0, 0]];
    for index in 0..2 {
        let held = food_energy::held_kcal(&rules, &unowned, index, &shares).unwrap();
        let personal = u128::from(unowned.pops[index].stock[oats] * rules.goods[oats].kcal);
        assert_eq!(held, personal);
    }
}

#[test]
fn ck517_shared_production_receipt_splits_calories() {
    let rules = fixtures::rules();
    let good = fixtures::good(&rules, "oats");
    let mut place = fixtures::place(&rules, 2);
    let farm = swap_tests::add_building(&rules, &mut place, "farm", 100);
    place.buildings[farm].method_levels[0] = 100;
    swap_tests::own(&mut place, farm, 0, 2);
    swap_tests::own(&mut place, farm, 1, 1);
    for pop in &mut place.pops {
        pop.consumption.food_history = food_energy::FoodHistory::default();
    }
    let shares = resolve_owner_shares_for(&place.pops, &mut place.buildings, farm).unwrap();
    assert_eq!(shares, vec![667, 333]);
    let mut ledger =
        PlaceProductionLedger::new(&place.id, rules.goods.len(), place.buildings.len());
    settle_overflow_tracked(
        &rules,
        &food_plan::AlmsDay::default(),
        &mut place.pops,
        &mut place.buildings,
        farm,
        good,
        &[(None, 1)],
        &mut place.counters,
        &mut ledger,
        true,
    )
    .unwrap();
    assert_eq!(place.buildings[farm].stock[good], 1);
    assert_eq!(
        place.pops[0].consumption.food_history.expected_kcal(),
        27_080
    );
    assert_eq!(
        place.pops[1].consumption.food_history.expected_kcal(),
        13_520
    );
}

#[test]
fn ck517_stock_wage_debits_each_owner_and_credits_the_worker() {
    let rules = fixtures::rules();
    let oats = fixtures::good(&rules, "oats");
    let mut place = fixtures::place(&rules, 3);
    for pop in &mut place.pops {
        pop.workers = 100;
        pop.dependents = 0;
        pop.stock.fill(0);
        pop.consumption.food_history = food_energy::FoodHistory::default();
        pop.consumption.food_out_history = food_energy::FoodHistory::default();
    }
    let farm = swap_tests::add_building(&rules, &mut place, "farm", 1);
    place.buildings[farm].stock[oats] = 5;
    let key = u32::try_from(oats).unwrap();
    place.buildings[farm]
        .recipe_state
        .stock_spoilage
        .set(key, 600_000);
    let mut output = vec![0; rules.goods.len()];
    let mut claims = vec![0, 0, 5_000];
    let mut overflow = Vec::new();
    let mut prices = place.prices_milli.clone();
    prices[oats] = 1_000;
    let mut output_lots = food_credit::output_lots(&rules, None, &output, None).unwrap();
    settle_claim_class_with_locks(
        &rules,
        &prices,
        &mut place.pops,
        &mut place.buildings[farm],
        &mut output,
        &mut claims,
        true,
        farm,
        &mut overflow,
        &contracts::PlaceEstateLocks::default(),
        &[750, 250, 0],
        &mut output_lots,
    )
    .unwrap();
    assert_eq!(place.buildings[farm].stock[oats], 0);
    assert_eq!(
        place.buildings[farm].recipe_state.stock_spoilage.get(key),
        0
    );
    assert_eq!(place.pops[2].consumption.stock_spoilage.get(key), 600_000);
    assert!(overflow.is_empty());
    assert_eq!(
        place.pops[0].consumption.food_out_history.expected_kcal(),
        152_250
    );
    assert_eq!(
        place.pops[1].consumption.food_out_history.expected_kcal(),
        50_750
    );
    assert_eq!(
        place.pops[2].consumption.food_history.expected_kcal(),
        203_000
    );
}

#[test]
fn ck517_stock_wage_overflow_credits_its_actual_building_owners() {
    let rules = fixtures::rules();
    let oats = fixtures::good(&rules, "oats");
    let mut place = fixtures::place(&rules, 3);
    for pop in &mut place.pops {
        pop.workers = 100;
        pop.dependents = 0;
        pop.stock.fill(0);
        pop.consumption.food_history = food_energy::FoodHistory::default();
        pop.consumption.food_out_history = food_energy::FoodHistory::default();
    }
    place.pops[0].kind = "peasant".into();
    place.pops[1].kind = "labourer".into();
    place.pops[2].kind = "clergy".into();
    place.pops[1].stock[oats] =
        pop_store_accepts(&rules, 100, &place.pops[1].stock, oats, u64::MAX).unwrap();
    let farm = swap_tests::add_building(&rules, &mut place, "farm", 1);
    swap_tests::own(&mut place, farm, 0, 1);
    place.buildings[farm].stock[oats] = 2;
    let key = u32::try_from(oats).unwrap();
    place.buildings[farm]
        .recipe_state
        .stock_spoilage
        .set(key, 800_000);
    let church = swap_tests::add_building(&rules, &mut place, "monastery", 100);
    place.buildings[church].method_levels[0] = 100;
    swap_tests::own(&mut place, church, 2, 1);
    let mut prices = place.prices_milli.clone();
    prices[oats] = 1000;
    let mut output = vec![0; rules.goods.len()];
    let mut lots = food_credit::output_lots(&rules, None, &output, None).unwrap();
    let mut claims = vec![0, 2000, 0];
    let mut pending = Vec::new();
    settle_claim_class_with_locks(
        &rules,
        &prices,
        &mut place.pops,
        &mut place.buildings[farm],
        &mut output,
        &mut claims,
        true,
        farm,
        &mut pending,
        &contracts::PlaceEstateLocks::default(),
        &[1000, 0, 0],
        &mut lots,
    )
    .unwrap();
    let mut ledger =
        PlaceProductionLedger::new(&place.id, rules.goods.len(), rules.herd_species.len());
    for (source, good, contributions) in pending {
        settle_overflow_credited(
            &rules,
            &food_plan::AlmsDay::default(),
            &mut place.pops,
            &mut place.buildings,
            source,
            good,
            &contributions,
            &mut place.counters,
            &mut ledger,
            true,
        )
        .unwrap();
    }
    assert_eq!(place.buildings[farm].stock[oats], 0);
    assert_eq!(place.buildings[church].stock[oats], 2);
    assert_eq!(
        place.buildings[farm].recipe_state.stock_spoilage.get(key),
        0
    );
    assert_eq!(
        place.buildings[church].recipe_state.stock_spoilage.get(key),
        800_000
    );
    assert_eq!(
        place.pops[0].consumption.food_out_history.expected_kcal(),
        81_200
    );
    assert_eq!(place.pops[1].consumption.food_history.expected_kcal(), 0);
    assert_eq!(
        place.pops[2].consumption.food_history.expected_kcal(),
        81_200
    );
}

#[test]
fn ck517_harvest_and_stock_wages_count_every_calorie_once() {
    let rules = fixtures::rules();
    let oats = fixtures::good(&rules, "oats");
    let mut place = fixtures::place(&rules, 2);
    for pop in &mut place.pops {
        pop.workers = 100;
        pop.dependents = 0;
        pop.stock.fill(0);
        pop.consumption.food_history = food_energy::FoodHistory::default();
        pop.consumption.food_out_history = food_energy::FoodHistory::default();
    }
    let farm = swap_tests::add_building(&rules, &mut place, "farm", 100);
    place.buildings[farm].method_levels[0] = 100;
    swap_tests::own(&mut place, farm, 0, 1);
    let mut ledger =
        PlaceProductionLedger::new(&place.id, rules.goods.len(), rules.herd_species.len());
    let harvest = food_credit::CreditLot::new(100, 4_060_000).unwrap();
    settle_overflow_credited(
        &rules,
        &food_plan::AlmsDay::default(),
        &mut place.pops,
        &mut place.buildings,
        farm,
        oats,
        &[(None, harvest)],
        &mut place.counters,
        &mut ledger,
        true,
    )
    .unwrap();
    assert_eq!(place.buildings[farm].stock[oats], 100);
    let mut prices = place.prices_milli.clone();
    prices[oats] = 1000;
    let mut output = vec![0; rules.goods.len()];
    let mut lots = food_credit::output_lots(&rules, None, &output, None).unwrap();
    let mut claims = vec![0, 5000];
    let mut pending = Vec::new();
    settle_claim_class_with_locks(
        &rules,
        &prices,
        &mut place.pops,
        &mut place.buildings[farm],
        &mut output,
        &mut claims,
        true,
        farm,
        &mut pending,
        &contracts::PlaceEstateLocks::default(),
        &[1000, 0],
        &mut lots,
    )
    .unwrap();
    assert!(pending.is_empty());
    assert_eq!(
        place.pops[0].consumption.food_history.expected_kcal(),
        4_060_000
    );
    assert_eq!(
        place.pops[0].consumption.food_out_history.expected_kcal(),
        203_000
    );
    assert_eq!(
        place.pops[1].consumption.food_history.expected_kcal(),
        203_000
    );
    let net: i128 = place
        .pops
        .iter()
        .map(|pop| {
            let year = |food: &food_energy::FoodHistory| i128::try_from(food.expected_kcal());
            let consumption = &pop.consumption;
            year(&consumption.food_history).unwrap() - year(&consumption.food_out_history).unwrap()
        })
        .sum();
    assert_eq!(net, 4_060_000);
}
