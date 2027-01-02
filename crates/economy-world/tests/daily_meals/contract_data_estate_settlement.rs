//! Estate collection, lock ownership, and release.

use ck_economy::contracts::{ContractBook, PlaceEstateLocks};

#[test]
fn held_personal_stock_is_not_shed_when_the_pop_dies() {
    let rules = ck_economy::fixtures::rules();
    let oats = ck_economy::fixtures::good(&rules, "oats");
    let mut place = ck_economy::fixtures::place(&rules, 1);
    place.pops[0].id = 42;
    place.pops[0].stock[oats] = 4;
    let mut book = ContractBook::default();
    book.capture_estate(&place, 0).unwrap();
    place.pops[0].workers = 0;
    place.pops[0].dependents = 0;
    let locks = PlaceEstateLocks::snapshot(&place, &book).unwrap();
    let mut ledger = ck_economy::DailyConsumptionLedger::default();
    ck_economy_world::fixtures::meals::daily_consumption::shed_pop_surplus(
        &rules,
        &mut place,
        0,
        &mut ledger,
        &locks,
    )
    .unwrap();
    assert_eq!(place.pops[0].stock[oats], 4);
}
