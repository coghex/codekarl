//! Estate locks, communal balances, and private storehouse accounts.

use ck_economy::contracts::{ContractBook, EstateHold, PlaceEstateLocks};

#[test]
fn storehouse_fee_cannot_debit_held_accounts_or_communal_stock() {
    use std::collections::BTreeMap;
    let rules = ck_economy::fixtures::rules();
    let oats = ck_economy::fixtures::good(&rules, "oats");
    let mut place = ck_economy::fixtures::place(&rules, 2);
    place.pops[0].id = 42;
    place.pops[1].id = 99;
    let house = ck_economy::fixtures::storehouse(&rules, &mut place);
    ck_economy::fixtures::account(&mut place, house, 0, oats, 50);
    ck_economy::fixtures::account(&mut place, house, 1, oats, 100);
    place.buildings[house]
        .storehouse_accounts
        .as_mut()
        .unwrap()
        .communal[oats] = 100;
    place.buildings[house].stock[oats] += 100;
    place.buildings[house].fee_carries = vec![vec![0; rules.goods.len()]; 3];
    place.buildings[house].fee_carries[0][oats] = 600;
    let hold = EstateHold::capture(&place, 0, &[1000], &BTreeMap::new()).unwrap();
    let mut book = ContractBook::default();
    book.estates.insert(42, hold);
    place.buildings[house]
        .storehouse_accounts
        .as_mut()
        .unwrap()
        .communal[oats] += 200;
    place.buildings[house].stock[oats] += 200;
    let locks = PlaceEstateLocks::snapshot(&place, &book).unwrap();
    let mut ledger =
        crate::PlaceProductionLedger::new(&place.id, rules.goods.len(), rules.herd_species.len());
    crate::storehouse_payments::pay_storehouse_fee_with_locks(
        &rules,
        &place.id,
        &place.prices_milli,
        0,
        768,
        &mut place.pops,
        &mut place.buildings,
        house,
        &mut place.counters,
        &mut ledger,
        &locks,
    )
    .unwrap();
    let accounts = place.buildings[house].storehouse_accounts.as_ref().unwrap();
    assert_eq!(
        (
            accounts.pops[0][oats],
            accounts.pops[1][oats],
            accounts.communal[oats]
        ),
        (50, 99, 298)
    );
    assert_eq!(place.buildings[house].stock[oats], 447);
    assert_eq!(place.buildings[house].fee_carries[0][oats], 600);
    assert_eq!(place.buildings[house].fee_carries[2][oats], 0);
    assert_eq!(PlaceEstateLocks::snapshot(&place, &book).unwrap(), locks);
}
