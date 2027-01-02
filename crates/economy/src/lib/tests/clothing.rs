//! Tests for clothing.

use super::*;

#[test]
fn fabric_categories_choose_a_whole_affordable_substitute() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/game/economy.toml");
    let rules = Rules::load(path).unwrap();
    let hide = rules.goods.iter().find(|g| g.id == "hides").unwrap();
    assert_eq!(hide.units_for_category("fabric", 10), Some(2));
    assert_eq!(hide.units_for_category("food", 10), None);
    assert_eq!(hide.units_for_category("clothing", 10), None);
    let hemp = rules.goods.iter().find(|g| g.id == "hemp").unwrap();
    assert_eq!(hemp.units_for_category("fabric", 10), Some(10));
    let herbs = rules.goods.iter().find(|g| g.id == "herbs").unwrap();
    assert_eq!(herbs.units_for_category("fabric", 10), None);
    let prices = BTreeMap::from([
        ("linen".to_owned(), 120),
        ("hemp".to_owned(), 30),
        ("hides".to_owned(), 200),
    ]);
    assert_eq!(
        rules
            .choose_category("fabric", 10, &prices, None)
            .unwrap()
            .0
            .id,
        "hemp"
    );
    let mut prices = prices;
    prices.insert("hemp".to_owned(), 40);
    assert_eq!(
        rules
            .choose_category("fabric", 10, &prices, None)
            .unwrap()
            .0
            .id,
        "hides"
    );
    let stock = BTreeMap::from([("hemp".to_owned(), 4), ("hides".to_owned(), 2)]);
    assert_eq!(
        rules
            .choose_category("fabric", 10, &prices, Some(&stock))
            .unwrap()
            .0
            .id,
        "hides"
    );
    let stock = BTreeMap::from([("hemp".to_owned(), 4), ("hides".to_owned(), 1)]);
    assert!(
        rules
            .choose_category("fabric", 10, &prices, Some(&stock))
            .is_none()
    );
}
