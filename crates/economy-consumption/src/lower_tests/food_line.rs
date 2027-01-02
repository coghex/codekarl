//! CK-699: a hired hand is paid in what its household needs first.

use crate::internal::market::food_plan::FOOD_DAYS_KEPT;
use crate::internal::trade::food_plan::short_of_food;
use ck_economy::fixtures::{CLERGY, account, good, place, rules, storehouse};

#[test]
fn ck699_the_line_counts_stores_accounts_and_opened_food() {
    let rules = rules();
    let mut place = place(&rules, 2);
    let oats = good(&rules, "oats");
    let house = storehouse(&rules, &mut place);
    place.pops[CLERGY].stock.fill(0);
    place.pops[CLERGY].stock[oats] = 2;
    account(&mut place, house, CLERGY, oats, 3);
    let burn = crate::food_energy::household_burn(&rules, &place, CLERGY)
        .unwrap()
        .total;
    let line = burn * FOOD_DAYS_KEPT;
    let opened = line - 5 * rules.goods[oats].kcal;
    for (kcal, short) in [(opened, false), (opened - 1, true)] {
        place.pops[CLERGY].consumption.pantry_kcal[oats] = kcal;
        assert_eq!(
            short_of_food(&rules, &place, &place, CLERGY).unwrap(),
            short
        );
    }
}
