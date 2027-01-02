//! Tests for comfort orders.

use crate::Rules;
use crate::food_targets::tier_target_units;
use std::path::Path;

#[test]
fn comfort_order_targets_apply_keep_days_to_owner_signed_vectors() {
    let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let rules = Rules::load(assets.join("game/economy.toml")).unwrap();
    rules.validate("economy rules").unwrap();
    let index = |id: &str| rules.goods.iter().position(|good| good.id == id).unwrap();
    // CK-518 r27 §5.1 caps the owner's ordinary targets by keep days.
    let expectations = [("ale", 9), ("apples", 7), ("mead", 22), ("herbs", 11)];
    for (good, target) in expectations {
        assert_eq!(
            tier_target_units(&rules, "clergy", 10, index(good), 1)
                .unwrap()
                .max(tier_target_units(&rules, "clergy", 10, index(good), 2).unwrap()),
            target,
            "clergy {good}"
        );
    }
    for (good, target) in [("ale", 8), ("honey", 18)] {
        assert_eq!(
            tier_target_units(&rules, "labourer", 10, index(good), 1).unwrap(),
            target,
            "labourer {good}"
        );
    }
    assert_eq!(
        tier_target_units(&rules, "peasant", 10, index("ale"), 1),
        Ok(0)
    );

    let mut invalid = rules.clone();
    invalid
        .comfort_profiles
        .get_mut("clergy")
        .unwrap()
        .get_mut("niceties")
        .unwrap()
        .insert("ale".to_owned(), 951);
    assert_eq!(
        invalid.validate("economy rules").unwrap_err().entry,
        "comfort_profiles.clergy.niceties"
    );
    let mut zero_value = rules;
    zero_value
        .comfort_profiles
        .get_mut("clergy")
        .unwrap()
        .get_mut("niceties")
        .unwrap()
        .insert("ale".to_owned(), 676);
    zero_value
        .comfort_profiles
        .get_mut("clergy")
        .unwrap()
        .get_mut("niceties")
        .unwrap()
        .insert("oats".to_owned(), 1);
    assert_eq!(
        zero_value.validate("economy rules").unwrap_err().entry,
        "comfort_profiles.clergy.niceties.oats"
    );
    zero_value.comfort_profiles.remove("peasant");
    assert_eq!(
        zero_value.validate("economy rules").unwrap_err().entry,
        "comfort_profiles.peasant"
    );
}
