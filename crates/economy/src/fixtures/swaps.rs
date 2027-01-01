//! The rules and the reading that the swap tests share with those that run whole days.

use std::collections::BTreeMap;

use super::{good, rules};
use crate::{PlaceState, Rules, swap::pop_position};

/// The profiles of the hunger cases: every pop eats fish alone, and wants herbs and beeswax for comfort, so a pop's days of food are
/// its pounds of fish over ten (six people need 600 centi a day, a pound of fish gives 60).
pub fn hunger_rules() -> Rules {
    let mut rules = rules();
    rules.food_energy.basal_pm = 1000;
    rules.food_energy.basal[1][0] = [0, 999];
    rules.food_energy.nonjob_activity_half_met[1] = 2;
    let fish = good(&rules, "white_fish");
    rules.goods[fish].kcal = 600;
    // Hunger-threshold cases use fish as a stable unit of food; separate
    // CK-518 witnesses exercise fresh fish and its spoilage.
    rules.goods[fish].spoil_ppm = 0;
    for kind in ["peasant", "clergy", "labourer", "noble"] {
        rules.diet_profiles.insert(
            kind.to_owned(),
            BTreeMap::from([("white_fish".to_owned(), 1000)]),
        );
        rules.comfort_profiles.insert(
            kind.to_owned(),
            BTreeMap::from([
                (
                    "niceties".to_owned(),
                    BTreeMap::from([("herbs".to_owned(), 500), ("beeswax".to_owned(), 500)]),
                ),
                ("luxuries".to_owned(), BTreeMap::new()),
            ]),
        );
    }
    rules.validate("fixture").unwrap();
    rules
}

/// What a home can part with of a good, and what it wants of it.
pub fn position(rules: &Rules, place: &PlaceState, pop: usize, id: &str) -> (u128, u128) {
    let found = pop_position(rules, place, pop, good(rules, id)).unwrap();
    (found.spare, found.want)
}
