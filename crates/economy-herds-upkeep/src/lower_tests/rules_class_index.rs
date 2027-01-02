//! The index of classes against a direct scan, for the goods that burn or serve and for those that keep a building.

use std::collections::{BTreeMap, BTreeSet};

use crate::building_condition;

/// The rankings of the goods by what they give.
mod fuel {
    pub(super) use ck_economy::fuel::class_ranking;
    pub(super) use ck_economy::internal::production::rules_data::cheapest_class_member;
}

fn collect_category(rules: &crate::Rules, class: &str) -> Vec<(usize, u128)> {
    let mut out = Vec::new();
    let _ = rules.for_each_category_member::<()>(class, |i, s| {
        out.push((i, s));
        Ok(())
    });
    out
}

fn collect_building_class(rules: &crate::Rules, class: &str) -> Vec<(usize, u128)> {
    let mut out = Vec::new();
    let _ = rules.for_each_building_class_member::<()>(class, |i, s| {
        out.push((i, s));
        Ok(())
    });
    out
}

#[test]
fn class_index_matches_direct_scan_for_all_categories_and_building_classes() {
    let rules = crate::fixtures::rules();
    let prices: Vec<u64> = rules.goods.iter().map(|g| g.base_price).collect();
    let mut classes = BTreeSet::from([
        "fuel".to_owned(),
        "tools".to_owned(),
        "wood".to_owned(),
        "stone".to_owned(),
        "cordage".to_owned(),
        "container".to_owned(),
        "nonexistent_class".to_owned(),
    ]);
    for class in rules.building_class_values.keys() {
        classes.insert(class.clone());
    }
    for class in &classes {
        let expected_cat: Vec<(usize, u128)> = rules
            .goods
            .iter()
            .enumerate()
            .filter_map(|(i, g)| {
                let s = g.category_supplied(class, 1);
                (s != 0).then_some((i, s))
            })
            .collect();
        assert_eq!(collect_category(&rules, class), expected_cat);

        let expected_bldg: Vec<(usize, u128)> = rules
            .goods
            .iter()
            .enumerate()
            .filter_map(|(i, g)| {
                let s = building_condition::building_class_supply(&rules, g, class);
                (s != 0).then_some((i, s))
            })
            .collect();
        assert_eq!(collect_building_class(&rules, class), expected_bldg);

        let ranked = fuel::class_ranking(&rules, &prices, class, &BTreeMap::new(), false).unwrap();
        let cheapest =
            fuel::cheapest_class_member(&rules, &prices, class, &BTreeMap::new()).unwrap();
        assert_eq!(cheapest.map(|(i, _)| i), ranked.first().copied());

        let bldg_ranked =
            building_condition::building_class_ranking(&rules, &prices, class).unwrap();
        let bldg_cheapest =
            building_condition::cheapest_building_class_member(&rules, &prices, class).unwrap();
        assert_eq!(bldg_cheapest.map(|(i, _)| i), bldg_ranked.first().copied());
    }
}
