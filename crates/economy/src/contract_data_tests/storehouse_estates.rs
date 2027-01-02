//! Estate locks, communal balances, and private storehouse accounts.

use super::*;

#[test]
fn estate_capture_preserves_private_balances_and_caps_locks_by_physical_remainder() {
    use std::collections::BTreeMap;
    let rules = crate::fixtures::rules();
    let oats = crate::fixtures::good(&rules, "oats");
    let mut place = crate::fixtures::place(&rules, 2);
    place.pops[0].id = 42;
    place.pops[0].stock[oats] = 2;
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    place.buildings[farm].stock[oats] = 12;
    let house = crate::swap_tests::storehouse(&rules, &mut place);
    crate::swap_tests::account(&mut place, house, 0, oats, 4);
    crate::swap_tests::account(&mut place, house, 1, oats, 9);
    let good = u32::try_from(oats).unwrap();
    let farm_slot = u32::try_from(farm).unwrap();
    let existing = BTreeMap::from([((farm_slot, Resource::Good(good)), 8)]);
    let mut shares = vec![0; place.buildings.len()];
    shares[farm] = 500;
    let hold = EstateHold::capture(&place, 0, &shares, &existing).unwrap();
    assert_eq!(hold.pop, 42);
    assert_eq!(hold.owner_shares[&farm_slot], 500);
    assert_eq!(hold.personal[&good], 2);
    assert_eq!(hold.buildings[&farm_slot][&Resource::Good(good)], 4);
    assert_eq!(hold.accounts[&u32::try_from(house).unwrap()][&good], 4);
    assert_eq!(place.buildings[farm].stock[oats], 12);
    assert_eq!(
        EstateHold::from_bytes(&hold.to_bytes().unwrap()).unwrap(),
        hold
    );
    assert_eq!(
        EstateHold::living_shares(&[600, 400], &[300]),
        Some(vec![420, 280])
    );
    assert_eq!(EstateHold::living_shares(&[1000], &[500]), Some(vec![500]));
    assert_eq!(EstateHold::living_shares(&[1000], &[700, 400]), None);
}

#[test]
fn storehouse_fee_cannot_debit_held_accounts_or_communal_stock() {
    use std::collections::BTreeMap;
    let rules = crate::fixtures::rules();
    let oats = crate::fixtures::good(&rules, "oats");
    let mut place = crate::fixtures::place(&rules, 2);
    place.pops[0].id = 42;
    place.pops[1].id = 99;
    let house = crate::swap_tests::storehouse(&rules, &mut place);
    crate::swap_tests::account(&mut place, house, 0, oats, 50);
    crate::swap_tests::account(&mut place, house, 1, oats, 100);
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
    crate::pay_storehouse_fee_with_locks(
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
    let mut output_lots = crate::food_credit::output_lots(&rules, None, &output, None).unwrap();
    crate::settle_claim_class_with_locks(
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
