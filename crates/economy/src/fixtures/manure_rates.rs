//! Places and rules that the tests of more than one crate share (from `rates.rs`).

use crate::Rules;
use crate::fixtures::hearths::MANURE;
use crate::fixtures::{good as at, shipped};

/// The shipped rules as they were before the good and its rates.
pub fn without_manure() -> Rules {
    let mut rules = crate::fixtures::without_milling(shipped());
    let manure = at(&rules, MANURE);
    assert_eq!(
        manure,
        rules.goods.len() - 2,
        "older goods keep their index"
    );
    // Night soil came after it, and nothing else feeds a field (CK-875).
    assert_eq!(rules.goods.pop().unwrap().id, "night_soil");
    rules.goods.pop();
    rules.meal_output = None;
    rules.goods_class.remove("fertilizer");
    for species in &mut rules.herd_species {
        species.manure_bundles_year = None;
    }
    for culture in rules.culture_goods.values_mut() {
        culture
            .known
            .retain(|id| id != MANURE && id != "night_soil");
    }
    rules
}
