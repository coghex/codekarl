//! Tests for night soil: its rule, a day's settlement, full stores and people who move (CK-875).

use super::*;
use crate::fixtures::night_soil::LOAD;
use crate::fixtures::{good as at, place as fixture_place, shipped};
use crate::place_deaths::LapsedWork;

fn refused(change: impl FnOnce(&mut Rules)) -> String {
    let mut rules = shipped();
    change(&mut rules);
    rules.validate("fixture").unwrap_err().to_string()
}

#[test]
fn the_shipped_goods_feed_fields_and_faulty_rules_are_refused() {
    let rules = shipped();
    let (soil, per_unit) = output(&rules).unwrap();
    assert_eq!((soil, per_unit), (at(&rules, "night_soil"), LOAD));
    // Manure is a fuel first; night soil gives no heat, so a cold home finds none in it.
    let manure = &rules.goods[at(&rules, "manure")];
    assert_eq!(manure.tags, ["fuel", FERTILIZER]);
    let worth = |good: &crate::Good| [FERTILIZER, "fuel"].map(|id| good.category_supplied(id, 1));
    assert_eq!(worth(manure), [1000, 100]);
    assert_eq!(worth(&rules.goods[soil]), [1000, 0]);
    assert_eq!(rules.goods[soil].tags, [FERTILIZER]);
    assert!(!rules.goods_class[FERTILIZER].alternatives);

    let made = |rules: &mut Rules, good: &str| {
        rules.meal_output.as_mut().unwrap().good = good.into();
    };
    for wrong in ["nothing", "oats", "manure", "wool"] {
        assert!(refused(|rules| made(rules, wrong)).contains("meal_output.good"));
    }
    let none = refused(|rules| rules.meal_output.as_mut().unwrap().kcal_per_unit = 0);
    assert!(none.contains("meal_output.kcal_per_unit"));
    let worthless = refused(|rules| {
        rules.goods[soil].supplies.insert(FERTILIZER.into(), 0);
    });
    assert!(worthless.contains("goods.night_soil.supplies"));
    let twice = refused(|rules| {
        let farm = rules.buildings.iter_mut().find(|b| b.id == "farm").unwrap();
        farm.methods[0].byproducts.insert("night_soil".into(), 1);
    });
    assert!(twice.contains("second source"));
}

#[test]
fn a_cold_home_burns_none_of_it() {
    let rules = shipped();
    let mut place = fixture_place(&rules, 1);
    let mut warmth = |good: &str, units: u64| {
        let mut home = place.pops[0].clone();
        home.stock[at(&rules, good)] = units;
        place.pops[0].stock.fill(0);
        crate::fixtures::survival_fuel_at_noon(&rules, &place, &home)
    };
    let nothing = warmth("night_soil", 0);
    assert_eq!(warmth("night_soil", 4_000), nothing);
    assert_ne!(warmth("manure", 4_000), nothing);
}

#[test]
fn a_pop_that_dies_out_leaves_no_remainder_unless_the_death_is_undone() {
    let rules = shipped();
    let mut place = fixture_place(&rules, 1);
    place.pops[0].consumption.night_soil_kcal = 70;
    let before = place.clone();
    let lapsed = LapsedWork::clear(&mut place, 0);
    assert_eq!(place.pops[0].consumption.night_soil_kcal, 0);
    lapsed.restore(&mut place, 0);
    assert!(place == before);
}
