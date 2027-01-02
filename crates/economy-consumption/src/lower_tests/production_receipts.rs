//! Tests for production receipts.

use crate::{PlaceProductionLedger, PlaceState, pop_store_accepts};
use ck_economy::internal::testing::settle_overflow_tracked;
use ck_economy::{fixtures, fixtures as swap_tests, food_plan, receipt_capacity_ml};
use ck_economy_production::internal::market::building_good_cap;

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
        pop.consumption.food_history = ck_economy::food_energy::FoodHistory::default();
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
            &crate::LiveCaps,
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
        let held = crate::food_energy::draws_intake_and_targets::held_kcal(
            &rules, &unowned, index, &shares,
        )
        .unwrap();
        let personal = u128::from(unowned.pops[index].stock[oats] * rules.goods[oats].kcal);
        assert_eq!(held, personal);
    }
}
