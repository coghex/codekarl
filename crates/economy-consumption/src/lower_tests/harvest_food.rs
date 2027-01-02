//! CK-833: after the day's shopping, a family buys a month's tools for a building of its own that has none left.

use ck_sim::Date;

#[test]
fn ck833_the_food_is_kept_until_the_harvest() {
    let rules = ck_economy::fixtures::shipped();
    let days = |year, month, day| {
        let date = Date {
            year,
            month,
            day,
            hour: 12,
        };
        crate::internal::market::food_energy::days_to_harvest(&rules, date).unwrap()
    };
    assert_eq!(days(768, 10, 9), 357);
    assert_eq!((days(768, 10, 1), days(769, 1, 1)), (365, 273));
    // Never under half a year, and the harvest month itself is one of the twelve.
    assert_eq!((days(768, 9, 1), days(768, 9, 30)), (183, 183));
    assert_eq!((days(768, 4, 1), days(768, 3, 31)), (183, 184));
    // Without a harvest it is the whole year, with its leap day.
    let mut rules = rules.clone();
    rules.seasons.remove("grain");
    let whole = |year, month| {
        let date = Date {
            year,
            month,
            day: 9,
            hour: 12,
        };
        crate::internal::market::food_energy::days_to_harvest(&rules, date).unwrap()
    };
    assert_eq!((whole(767, 3), whole(768, 3)), (366, 365));
    // The year after the last one has a leap day.
    assert_eq!(whole(ck_sim::LAST_YEAR, 12), 366);
}
