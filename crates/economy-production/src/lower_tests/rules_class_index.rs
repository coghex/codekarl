//! Tests of `rules_class_index`.

use crate::supply::target_cap_bounded;
use ck_economy::internal::production_tests::rules_data;
use ck_economy::internal::production_tests::state_records::{Input, Purpose};
use ck_sim::exact_ratio::ExactRatio;
use std::collections::BTreeMap;

fn collect_category(rules: &crate::Rules, class: &str) -> Vec<(usize, u128)> {
    let mut out = Vec::new();
    let _ = rules.for_each_category_member::<()>(class, |i, s| {
        out.push((i, s));
        Ok(())
    });
    out
}

#[test]
fn cheapest_and_target_cap_bounded_validate_quality_and_prices() {
    let rules = crate::fixtures::rules();
    let fuel_members = collect_category(&rules, "fuel");
    assert!(fuel_members.len() >= 2);
    let (first_idx, _) = fuel_members[0];
    let (second_idx, _) = fuel_members[1];
    let first_id = rules.goods[first_idx].id.clone();
    let second_id = rules.goods[second_idx].id.clone();

    let mut prices: Vec<u64> = rules.goods.iter().map(|g| g.base_price).collect();
    prices[first_idx] = 100_000;
    prices[second_idx] = 1;

    for bad_id in [first_id, second_id] {
        let bad_quality = BTreeMap::from([(bad_id, 0_u64)]);
        assert_eq!(
            rules_data::cheapest_class_member(&rules, &prices, "fuel", &bad_quality),
            Err(rules_data::missing_data(
                "class.quality".to_owned(),
                "quality must be positive",
            ))
        );
        let mut place = crate::swap_tests::place(&rules, 1);
        let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
        let purpose = Purpose {
            input: Input::Class {
                id: "fuel".into(),
                quality: bad_quality,
            },
            target: ExactRatio::from(10_u64),
            daily_use: None,
            backed: BTreeMap::new(),
            makes: Vec::new(),
        };
        assert_eq!(
            target_cap_bounded(
                &rules,
                &place.buildings[farm],
                &prices,
                second_idx,
                std::slice::from_ref(&purpose),
            ),
            Err(rules_data::missing_data(
                "class.quality".to_owned(),
                "quality must be positive",
            ))
        );
    }

    // Also test a later non-winning zero-quality member after a valid cheaper first member.
    prices[first_idx] = 1;
    prices[second_idx] = 100_000;
    let later_bad = BTreeMap::from([(rules.goods[second_idx].id.clone(), 0_u64)]);
    assert_eq!(
        rules_data::cheapest_class_member(&rules, &prices, "fuel", &later_bad),
        Err(rules_data::missing_data(
            "class.quality".to_owned(),
            "quality must be positive",
        ))
    );

    let mut place = crate::swap_tests::place(&rules, 1);
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    let short_prices = &prices[..prices.len() - 1];
    assert_eq!(
        rules_data::cheapest_class_member(&rules, short_prices, "fuel", &BTreeMap::new()),
        Err(rules_data::missing_data(
            "class.prices".to_owned(),
            "price dimensions do not match goods",
        ))
    );
    assert_eq!(
        target_cap_bounded(
            &rules,
            &place.buildings[farm],
            short_prices,
            second_idx,
            &[Purpose {
                input: Input::Class {
                    id: "fuel".into(),
                    quality: BTreeMap::new(),
                },
                target: ExactRatio::from(10_u64),
                daily_use: None,
                backed: BTreeMap::new(),
                makes: Vec::new(),
            }],
        ),
        Err(rules_data::missing_data(
            "class.prices".to_owned(),
            "price dimensions do not match goods",
        ))
    );
}

#[test]
fn target_cap_bounded_preserves_ranked_spoilage_error_precedence() {
    let mut rules = crate::fixtures::rules();
    let fuel_members = collect_category(&rules, "fuel");
    assert!(fuel_members.len() >= 2);
    let (first_idx, _) = fuel_members[0];
    let (second_idx, _) = fuel_members[1];
    let first_id = rules.goods[first_idx].id.clone();
    let second_id = rules.goods[second_idx].id.clone();

    let mut prices: Vec<u64> = rules.goods.iter().map(|g| g.base_price).collect();
    prices[first_idx] = 100_000;
    prices[second_idx] = 1;

    let mut place = crate::swap_tests::place(&rules, 1);
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    let farm_def = rules.buildings.iter_mut().find(|b| b.id == "farm").unwrap();
    rules.goods[first_idx].tags.push("test_conflict_a".into());
    rules.goods[first_idx].tags.push("test_conflict_b".into());
    rules.goods[second_idx].tags.push("test_conflict_a".into());
    rules.goods[second_idx].tags.push("test_conflict_b".into());
    farm_def
        .spoil_pm
        .classes
        .insert("test_conflict_a".into(), 900);
    farm_def
        .spoil_pm
        .classes
        .insert("test_conflict_b".into(), 1100);
    rules.invalidate_derived_caches();

    // Quality validation must still precede spoilage validation.
    let bad_quality_purpose = Purpose {
        input: Input::Class {
            id: "fuel".into(),
            quality: BTreeMap::from([(first_id.clone(), 0_u64)]),
        },
        target: ExactRatio::from(10_u64),
        daily_use: None,
        backed: BTreeMap::new(),
        makes: Vec::new(),
    };
    assert_eq!(
        target_cap_bounded(
            &rules,
            &place.buildings[farm],
            &prices,
            second_idx,
            &[bad_quality_purpose],
        ),
        Err(rules_data::missing_data(
            "class.quality".to_owned(),
            "quality must be positive",
        ))
    );

    // With valid quality, ranked order checks cheaper second_idx before first_idx.
    let valid_purpose = Purpose {
        input: Input::Class {
            id: "fuel".into(),
            quality: BTreeMap::new(),
        },
        target: ExactRatio::from(10_u64),
        daily_use: None,
        backed: BTreeMap::new(),
        makes: Vec::new(),
    };
    let err = target_cap_bounded(
        &rules,
        &place.buildings[farm],
        &prices,
        second_idx,
        &[valid_purpose],
    )
    .unwrap_err();
    assert!(
        err.problem.contains(&second_id),
        "expected cheaper member {second_id} error first, got: {err}"
    );
    assert!(!err.problem.contains(&first_id));
}

#[test]
fn target_cap_bounded_building_class_preserves_ranked_and_tie_error_precedence_with_live_override()
{
    let mut rules = crate::fixtures::rules();
    let fuel_members = collect_category(&rules, "fuel");
    assert!(fuel_members.len() >= 2);
    let (first_idx, _) = fuel_members[0];
    let (second_idx, _) = fuel_members[1];
    let first_id = rules.goods[first_idx].id.clone();
    let second_id = rules.goods[second_idx].id.clone();

    // Warm index first, then add an untagged live override member into a synthetic building class.
    let _ = rules.fuel_supply(first_idx);
    let class_name = "synthetic_bldg_err";
    let overrides = rules
        .building_class_values
        .entry(class_name.into())
        .or_default();
    overrides.insert(first_id.clone(), 1000);
    overrides.insert(second_id.clone(), 1000);

    let mut place = crate::swap_tests::place(&rules, 1);
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    let farm_def = rules.buildings.iter_mut().find(|b| b.id == "farm").unwrap();
    rules.goods[first_idx].tags.push("bldg_conflict_a".into());
    rules.goods[first_idx].tags.push("bldg_conflict_b".into());
    rules.goods[second_idx].tags.push("bldg_conflict_a".into());
    rules.goods[second_idx].tags.push("bldg_conflict_b".into());
    farm_def
        .spoil_pm
        .classes
        .insert("bldg_conflict_a".into(), 900);
    farm_def
        .spoil_pm
        .classes
        .insert("bldg_conflict_b".into(), 1100);

    let purpose = Purpose {
        input: Input::BuildingClass(class_name.into()),
        target: ExactRatio::from(10_u64),
        daily_use: None,
        backed: BTreeMap::new(),
        makes: Vec::new(),
    };

    // Reversed effective-price order: cheaper second_idx reports first.
    let mut prices: Vec<u64> = rules.goods.iter().map(|g| g.base_price).collect();
    prices[first_idx] = 500;
    prices[second_idx] = 100;
    let err = target_cap_bounded(
        &rules,
        &place.buildings[farm],
        &prices,
        second_idx,
        std::slice::from_ref(&purpose),
    )
    .unwrap_err();
    assert!(
        err.problem.contains(&second_id),
        "expected cheaper override {second_id} error first, got: {err}"
    );

    // Equal effective-price tie: earlier canonical index first_idx reports first.
    prices[first_idx] = 200;
    prices[second_idx] = 200;
    let tie_err = target_cap_bounded(
        &rules,
        &place.buildings[farm],
        &prices,
        second_idx,
        &[purpose],
    )
    .unwrap_err();
    assert!(
        tie_err.problem.contains(&first_id),
        "expected canonical tie winner {first_id} error first, got: {tie_err}"
    );
}
