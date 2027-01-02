//! Rent that comes into a full store.

use ck_economy::internal::consumption::total_stored_goods;
use ck_economy_consumption::fixtures::nobles::pay_rent;
use ck_economy_production::internal::market::building_good_cap;
use ck_economy_world::fixtures::nobles::{Tenant, good, paid_and_short, place_of, rent_rules};

#[test]
fn a_full_demesne_store_with_two_tenants_debits_both_before_the_receipt_goes_on_by_the_overflow_route()
 {
    let rules = rent_rules();
    let prices = [("oats", 1000), ("ale", 5000)];
    // Four people each, V = 28 on a 28-day month: ⌊4 × 28 / 20⌋ = 5 value units owed by each.
    let first = Tenant::new("labourer", "a", 4).job(0, 0, 4);
    let second = Tenant::new("labourer", "b", 4)
        .with_stock(&[("ale", 1)])
        .job(0, 0, 4);
    let mut place = place_of(&rules, &[("demesne", 1)], vec![first, second], &prices);
    let ale = good(&rules, "ale");
    let cap = building_good_cap(&rules, &place.buildings[0], ale).unwrap();
    place.buildings[0].stock[ale] = cap;
    let before = total_stored_goods(&rules, &place).unwrap();

    let ledger = pay_rent(&rules, &mut place, 0, 28);
    // The first has nothing: short, flagged, pays nothing. The second's one unit is worth exactly 5: paid whole.
    assert_eq!(paid_and_short(&place.pops[0]), (0, 5000));
    assert!(place.pops[0].short_on_rent);
    assert_eq!(paid_and_short(&place.pops[1]), (5000, 0));
    assert!(
        !place.pops[1].short_on_rent,
        "a store worth exactly the due is not short"
    );
    // The store was full, so the unit went on by the overflow route (alms: labourers first, in pop
    // order) after both debits: the first, short tenant received it, and it did not fund its own rent.
    assert_eq!(place.buildings[0].stock[ale], cap);
    assert_eq!(place.pops[1].stock[ale], 0);
    assert_eq!(place.pops[0].stock[ale], 1);
    // Conservation per good: the debits equal the building's gain plus what the overhead path forwarded.
    assert_eq!(total_stored_goods(&rules, &place).unwrap(), before);
    assert_eq!(ledger.lost, vec![0; rules.goods.len()]);
}
