//! What a keeping recipe makes first.

use crate::daily_recipe::keeping::keeping_main_good;
use crate::fixtures::payday_levels::method;
use crate::fixtures::{good, shipped};

#[test]
fn a_by_product_is_never_the_main_good() {
    let rules = shipped();
    let farm = rules
        .buildings
        .iter()
        .find(|kind| kind.id == "farm")
        .unwrap();
    for (id, kept) in [
        ("butter_making", "butter"),
        ("cheese_making", "cow_cheese"),
        ("fish_curing", "cured_fish"),
        ("meat_salting", "salted_meat"),
    ] {
        let recipe = &farm.methods[method(&rules, id)].recipes[0];
        assert_eq!(
            keeping_main_good(&rules, recipe),
            Some((good(&rules, kept), 1000))
        );
    }
}
