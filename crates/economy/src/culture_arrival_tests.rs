//! CK-463: the arrival of a culture's goods, the saved learning sample and the last January comparison.

use crate::fixtures::shipped;

/// An arrival year is a whole number above 0 for a good the level knows at the start; anything else is refused at load, naming it.
#[test]
fn an_arrival_year_of_zero_or_for_a_good_not_known_is_refused_at_load() {
    let rules = shipped();
    rules.validate("economy.toml").unwrap();
    let mut zero = rules.clone();
    zero.culture_goods
        .get_mut("isles")
        .unwrap()
        .arrival
        .insert("wine".to_owned(), 0);
    let error = zero.validate("economy.toml").unwrap_err();
    assert!(error.entry.contains("arrival.wine"), "{error:?}");
    // A year for a good the culture does not know at the start is refused too.
    let mut unknown_good = rules.clone();
    let isles = unknown_good.culture_goods.get_mut("isles").unwrap();
    isles.known.retain(|id| id != "wine");
    let error = unknown_good.validate("economy.toml").unwrap_err();
    assert!(error.entry.contains("arrival.wine"), "{error:?}");
}
