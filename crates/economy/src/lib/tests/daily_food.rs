//! Tests for daily food.

use super::*;

#[test]
fn shipped_monk_meat_profile_uses_the_meat_class() {
    let rules =
        Rules::load(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/game/economy.toml"))
            .unwrap();
    let monk = &rules.diet_profiles["clergy"];
    // CK-518 r27 §4.4 combines the three entries in the meat class.
    assert_eq!(monk["meat"], 50);
    assert!(
        ["beef", "pork", "mutton"]
            .iter()
            .all(|id| !monk.contains_key(*id))
    );
}

#[test]
fn kcal_food_does_not_require_legacy_necessities_value() {
    let mut rules = tiny_rules();
    for good in &mut rules.goods {
        good.necessities_centi = 0;
    }
    assert!(rules.validate("fixture").is_ok());
}
