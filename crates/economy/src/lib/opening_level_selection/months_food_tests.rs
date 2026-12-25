//! CK-715: fresh food counts in the month it comes, and food that keeps as far as people may hold it.

use super::*;
use crate::fixtures::shipped;

const NEED: u128 = 10 * YEAR_KCAL;

/// The food of ten people, in hundredths of their need, from goods whose kcal are such parts of it.
fn eaten(rules: &Rules, food: &[(&str, u128)]) -> u128 {
    let mut made = vec![0; rules.goods.len()];
    for (id, part) in food {
        let good = rules.goods.iter().position(|good| good.id == *id).unwrap();
        made[good] = NEED * part / 100 / u128::from(rules.goods[good].kcal);
    }
    let division = Division::of(rules, &made, NEED).unwrap();
    // A unit of grain is some thousandths of the need: count to the hundredth.
    (division.food * 100 + NEED / 2) / NEED
}

#[test]
fn food_that_keeps_counts_as_far_as_people_may_hold_it() {
    let rules = shipped();
    // Ten units of seaweed a person, 1,000 kcal each, are about four days of a year.
    assert_eq!(eaten(&rules, &[("seaweed", 40)]), 1);
    assert_eq!(eaten(&rules, &[("oats", 40)]), 40);
    assert_eq!(eaten(&rules, &[("oats", 40), ("seaweed", 40)]), 41);
}

#[test]
fn fresh_food_counts_no_further_than_its_months_need() {
    let mut rules = shipped();
    let mut june = [0; 12];
    june[5] = 1000;
    rules.seasons.insert("cow_milk".to_owned(), june.into());
    rules.seasons.insert("white_fish".to_owned(), june.into());
    // June is 30 of 365 days.
    assert_eq!(eaten(&rules, &[("cow_milk", 6)]), 6);
    assert_eq!(eaten(&rules, &[("cow_milk", 90)]), 8);
    // Two fresh foods share the month.
    assert_eq!(eaten(&rules, &[("cow_milk", 6), ("white_fish", 6)]), 8);
    assert_eq!(eaten(&rules, &[("cow_milk", 90), ("oats", 90)]), 98);
}

#[test]
fn a_division_follows_when_the_place_makes_its_need_or_is_short_by_less() {
    let years = |food, need| Division { food, need };
    assert!(!years(102, 104).follows(years(101, 100)));
    assert!(!years(92, 104).follows(years(90, 100)));
    assert!(years(97, 104).follows(years(90, 100)));
    // As short as before is not short by less, and a place that makes its need may follow any other.
    assert!(!years(94, 104).follows(years(90, 100)));
    assert!(years(104, 104).follows(years(90, 100)));
}
