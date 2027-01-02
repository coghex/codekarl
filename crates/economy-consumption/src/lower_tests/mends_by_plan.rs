//! CK-799: a home short of a nutrient orders and pays for the food that has it before the rest.

use crate::fixtures::mends::{Home, VITAMIN_C};

#[test]
fn only_food_that_is_known_and_present_mends() {
    let vegetables = Home::with_oats_for(40).good("vegetables");
    let mends = |home: &Home| {
        let mends = home.food().mends;
        mends.iter().any(|mend| mend.good == vegetables)
    };
    let mut unknown = Home::with_oats_for(40).short_of(VITAMIN_C);
    assert!(mends(&unknown));
    unknown.known[vegetables].known = false;
    assert!(!mends(&unknown));
    let mut absent = Home::with_oats_for(40).short_of(VITAMIN_C);
    absent.present[vegetables] = false;
    assert!(!mends(&absent));
}

#[test]
fn a_mend_leaves_the_calories_of_the_plan_as_they_are() {
    let home = Home::with_oats_for(40).eating_oats().short_of(VITAMIN_C);
    let today = home.as_before().planned();
    let food = home.food();
    // Whole units round up: one of oats today, and one now.
    let oats = u128::from(home.rules.goods[home.good("oats")].kcal);
    assert!(home.planned().abs_diff(today) <= oats);
    let first = food.mends.iter().map(|mend| {
        let kcal = home.rules.goods[mend.good].kcal;
        mend.units * u128::from(kcal)
    });
    assert!(first.sum::<u128>() > oats);
}
