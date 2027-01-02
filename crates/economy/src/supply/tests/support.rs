//! Shared supply test fixtures and exact-ratio helpers.

#[cfg(test)]
use super::*;
#[cfg(test)]
use crate::fixtures::supply_support::rules;

#[cfg(test)]
pub(super) fn q(n: i64, d: i64) -> ExactRatio {
    ExactRatio::from_signed(i128::from(n), i128::from(d))
}

#[cfg(test)]
pub(super) fn class(id: &str, target: ExactRatio) -> Purpose {
    Purpose {
        input: Input::Class {
            id: id.into(),
            quality: BTreeMap::new(),
        },
        target,
        daily_use: None,
        backed: BTreeMap::new(),
        makes: Vec::new(),
    }
}

// These generic assignment tests deliberately use one good in two classes.
#[cfg(test)]
pub(super) fn generic_test_wood_tool(rules: &mut Rules) {
    let good = rules
        .goods
        .iter_mut()
        .find(|good| good.id == "hardwood")
        .unwrap();
    good.tags.push("tools".into());
    good.supplies.insert("tools".into(), 1000);
}

#[cfg(test)]
pub(super) fn cheese_plan_fixture() -> (Rules, crate::PlaceState, usize, Vec<u64>) {
    use crate::fixtures::{add_building, good, place};
    let mut rules = rules();
    // These CK-523 allocation fixtures isolate alternative work from spoilage;
    // the CK-518 cases set their rates explicitly.
    for item in &mut rules.goods {
        if matches!(item.id.as_str(), "cow_milk" | "sheep_milk") {
            item.spoil_ppm = 0;
        }
    }
    let mut place = place(&rules, 1);
    place.supply_year = 769;
    let farm = add_building(&rules, &mut place, "farm", 1);
    let def = rules.buildings.iter().find(|def| def.id == "farm").unwrap();
    let cheese = def
        .methods
        .iter()
        .position(|method| method.id == "cheese_making")
        .unwrap();
    place.buildings[farm].method_levels[cheese] = 1;
    place.buildings[farm]
        .level_records
        .push(crate::fixtures::level(
            0,
            u32::try_from(cheese).unwrap(),
            None,
            13,
        ));
    let mut prices = place.prices_milli.clone();
    prices[good(&rules, "cow_milk")] = 1;
    prices[good(&rules, "sheep_milk")] = 2;
    prices[good(&rules, "sea_salt")] = 1;
    // The price of the milk alone decides which cheese it buys for.
    prices[good(&rules, "sheep_cheese")] = prices[good(&rules, "cow_cheese")];
    (rules, place, farm, prices)
}
