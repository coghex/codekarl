//! Brushwood, driftwood and shore gathering tests.

use ck_economy::fixtures::building_materials::{good_at, shipped};

/// Brushwood is a fuel like the others (CK-495 section 1.2): the cheapest per unit of fuel at base prices (8 for a thousand units, against
/// peat's 8.57, hardwood's and manure's 10 and tallow's 1,364), counted and spared by the accepted fuel rules, and no part of the `wood` category a vehicle's inputs
/// read. A pop whose fuel is held in hardwood alone may hold no brushwood: nothing asks it to.
#[test]
fn brushwood_is_burnt_and_spared_with_the_other_fuels_and_builds_no_cart() {
    let rules = shipped();
    let prices: Vec<u64> = rules
        .goods
        .iter()
        .map(|good| good.base_price * 1000)
        .collect();
    let (brushwood, peat, hardwood, manure, tallow) = (
        good_at(&rules, "brushwood"),
        good_at(&rules, "peat"),
        good_at(&rules, "hardwood"),
        good_at(&rules, "manure"),
        good_at(&rules, "tallow"),
    );
    assert_eq!(
        crate::fuel::fuel_ranking(&rules, &prices, false).unwrap(),
        [brushwood, peat, hardwood, manure, tallow],
        "the cheapest fuel per unit of heat first"
    );
    let mut stock = vec![0; rules.goods.len()];
    stock[hardwood] = 2;
    stock[brushwood] = 8;
    assert_eq!(
        ck_economy::fuel::fuel_holding(&rules, &stock, 0).unwrap(),
        2 * 1000 + 8 * 250,
        "a faggot is a quarter of a load of fuel"
    );
    // Held above a target of 3,000, the dearest is spared first: the hardwood load that lifts the holding clear of the target, and no
    // faggot while the holding stands at the target.
    let spare = crate::fuel::fuel_spare(&rules, &stock, 0, 3000, &prices).unwrap();
    assert_eq!((spare[hardwood], spare[peat], spare[brushwood]), (1, 0, 0));
    // The pop that holds hardwood alone and enough of it has no want of brushwood.
    let mut hardwood_only = vec![0; rules.goods.len()];
    hardwood_only[hardwood] = 5;
    assert!(ck_economy::fuel::fuel_holding(&rules, &hardwood_only, 0).unwrap() >= 3000);
    let spare = crate::fuel::fuel_spare(&rules, &hardwood_only, 0, 3000, &prices).unwrap();
    assert_eq!((spare[hardwood], spare[brushwood]), (2, 0));
    // Carts are never built of brushwood: hardwood alone supplies the `wood` category.
    let suppliers: Vec<&str> = rules
        .goods
        .iter()
        .filter(|good| good.category_supplied("wood", 1) > 0)
        .map(|good| good.id.as_str())
        .collect();
    assert_eq!(suppliers, ["hardwood"]);
}
