//! Tests for food receipts.

use crate::fixtures::daily_accounting_fixture;
use crate::live_caps::LiveCaps;
use crate::payday_credits::{settle_claim_class, settle_claim_class_with_locks};
use crate::{PlaceProductionLedger, fixtures, fixtures as swap_tests};
use ck_economy::internal::production_tests::food_credit;
use ck_economy::internal::production_tests::overflow_settlement::settle_overflow_credited;
use ck_economy::internal::production_tests::stock_receipts::pop_store_accepts;

#[test]
fn ck519_creditors_take_make_first_and_owners_only_make() {
    let (mut rules, mut state) = daily_accounting_fixture();
    let food = rules.goods.iter().position(|g| g.id == "food").unwrap();
    rules.goods[food].kcal = 1;
    let place = &mut state.places[0];
    place.prices_milli.fill(0);
    place.prices_milli[food] = 1;
    place.buildings[1].stock.fill(0);
    place.buildings[1].stock[food] = 70;
    place.buildings[1]
        .monthly_make
        .insert(u32::try_from(food).unwrap(), 30);
    let mut output = vec![0; rules.goods.len()];
    let mut deferred = Vec::new();
    let mut claims = vec![35, 0];
    settle_claim_class(
        &rules,
        &place.prices_milli,
        &mut place.pops,
        &mut place.buildings[1],
        &mut output,
        &mut claims,
        true,
        1,
        &mut deferred,
    )
    .unwrap();
    assert_eq!(place.buildings[1].stock[food], 35);
    assert!(place.buildings[1].monthly_make.is_empty());
    let mut owners = vec![0, 10];
    settle_claim_class(
        &rules,
        &place.prices_milli,
        &mut place.pops,
        &mut place.buildings[1],
        &mut output,
        &mut owners,
        false,
        1,
        &mut deferred,
    )
    .unwrap();
    assert_eq!(owners[1], 10);
    assert_eq!(place.buildings[1].stock[food], 35);

    place.buildings[1].stock[food] = 70;
    place.buildings[1]
        .monthly_make
        .insert(u32::try_from(food).unwrap(), 30);
    let mut claims = vec![20, 0];
    settle_claim_class(
        &rules,
        &place.prices_milli,
        &mut place.pops,
        &mut place.buildings[1],
        &mut output,
        &mut claims,
        true,
        1,
        &mut deferred,
    )
    .unwrap();
    let mut owners = vec![0, 10];
    let owner_food_before = place.pops[1].consumption.food_history.expected_kcal();
    settle_claim_class(
        &rules,
        &place.prices_milli,
        &mut place.pops,
        &mut place.buildings[1],
        &mut output,
        &mut owners,
        false,
        1,
        &mut deferred,
    )
    .unwrap();
    assert_eq!(owners[1], 0);
    assert_eq!(
        place.pops[1].consumption.food_history.expected_kcal(),
        owner_food_before
    );
    assert_eq!(place.buildings[1].stock[food], 40);
    assert!(place.buildings[1].monthly_make.is_empty());
}

#[test]
fn ck519_owner_make_in_own_storehouse_account_is_not_a_food_receipt() {
    let rules = fixtures::rules();
    let oats = fixtures::good(&rules, "oats");
    let mut place = fixtures::place(&rules, 2);
    place.pops[0].workers = 100;
    place.pops[0].dependents = 0;
    place.pops[0].stock.fill(0);
    place.pops[0].stock[oats] =
        pop_store_accepts(&rules, 100, &place.pops[0].stock, oats, u64::MAX).unwrap();
    let farm = swap_tests::add_building(&rules, &mut place, "farm", 1);
    swap_tests::own(&mut place, farm, 0, 1);
    let house = swap_tests::storehouse(&rules, &mut place);
    place.buildings[farm].stock[oats] = 5;
    place.buildings[farm]
        .monthly_make
        .insert(u32::try_from(oats).unwrap(), 5);
    let mut prices = vec![0; rules.goods.len()];
    prices[oats] = 1;
    let mut output = vec![0; rules.goods.len()];
    let mut lots = food_credit::output_lots(&rules, None, &output, None).unwrap();
    let mut pending = Vec::new();
    let mut claims = vec![5, 0];
    settle_claim_class_with_locks(
        &rules,
        &prices,
        &mut place.pops,
        &mut place.buildings[farm],
        &mut output,
        &mut claims,
        false,
        farm,
        &mut pending,
        &ck_economy::contracts::PlaceEstateLocks::default(),
        &[1000, 0],
        &mut lots,
    )
    .unwrap();
    let mut ledger =
        PlaceProductionLedger::new(&place.id, rules.goods.len(), rules.herd_species.len());
    for (building, good, contributions) in pending {
        settle_overflow_credited(
            &rules,
            &ck_economy::food_plan::AlmsDay::default(),
            &LiveCaps,
            &mut place.pops,
            &mut place.buildings,
            building,
            good,
            &contributions,
            &mut place.counters,
            &mut ledger,
            true,
        )
        .unwrap();
    }
    assert_eq!(
        place.buildings[house]
            .storehouse_accounts
            .as_ref()
            .unwrap()
            .pops[0][oats],
        5
    );
    assert_eq!(place.pops[0].consumption.food_history.expected_kcal(), 0);
    assert_eq!(
        place.pops[0].consumption.food_out_history.expected_kcal(),
        0
    );
}
