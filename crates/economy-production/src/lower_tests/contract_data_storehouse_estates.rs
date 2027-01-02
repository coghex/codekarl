//! Estate locks, communal balances, and private storehouse accounts.

use ck_economy::contracts::{ContractBook, EstateHold, PlaceEstateLocks};
use ck_economy::internal::production_tests::food_credit;
#[test]
fn payday_uses_only_unlocked_communal_stock_and_keeps_private_accounts() {
    use std::collections::BTreeMap;
    let rules = crate::fixtures::rules();
    let oats = crate::fixtures::good(&rules, "oats");
    let mut place = crate::fixtures::place(&rules, 2);
    place.pops[0].id = 42;
    place.pops[1].id = 99;
    let house = crate::swap_tests::storehouse(&rules, &mut place);
    crate::swap_tests::account(&mut place, house, 1, oats, 15);
    place.buildings[house]
        .storehouse_accounts
        .as_mut()
        .unwrap()
        .communal[oats] = 5;
    place.buildings[house].stock[oats] += 5;
    let hold = EstateHold::capture(&place, 0, &[1000], &BTreeMap::new()).unwrap();
    let mut book = ContractBook::default();
    book.estates.insert(42, hold);
    place.buildings[house]
        .storehouse_accounts
        .as_mut()
        .unwrap()
        .communal[oats] += 7;
    place.buildings[house].stock[oats] += 7;
    let locks = PlaceEstateLocks::snapshot(&place, &book).unwrap();
    let prices = place.prices_milli.clone();
    let mut claims = vec![0, prices[oats] * 100];
    let mut output = vec![0; rules.goods.len()];
    let mut overflow = Vec::new();
    let mut output_lots = food_credit::output_lots(&rules, None, &output, None).unwrap();
    crate::payday_credits::settle_claim_class_with_locks(
        &rules,
        &prices,
        &mut place.pops,
        &mut place.buildings[house],
        &mut output,
        &mut claims,
        true,
        house,
        &mut overflow,
        &locks,
        &[0, 1000],
        &mut output_lots,
    )
    .unwrap();
    let accounts = place.buildings[house].storehouse_accounts.as_ref().unwrap();
    assert_eq!((accounts.communal[oats], accounts.pops[1][oats]), (5, 15));
    assert_eq!(place.buildings[house].stock[oats], 20);
    assert_eq!(place.pops[1].stock[oats], 7);
}
