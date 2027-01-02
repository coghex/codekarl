//! Tests for shipped levels witness.

use super::*;
use crate::fixtures::level_starts::levels_witness_state;

#[test]
fn ck739_manure_changes_no_level_field_herd_or_claim_of_the_start() {
    let rules = without_milling(shipped_rules());
    let mut without = rules.clone();
    assert_eq!(without.goods.pop().unwrap().id, "night_soil");
    assert_eq!(without.goods.pop().unwrap().id, "manure");
    without.meal_output = None;
    without.goods_class.remove("fertilizer");
    for species in &mut without.herd_species {
        species.manure_bundles_year = None;
    }
    for culture in without.culture_goods.values_mut() {
        culture
            .known
            .retain(|id| id != "manure" && id != "night_soil");
    }
    let [with, without] = [&rules, &without].map(levels_witness_state);
    let place = &with.places[0];
    assert!(
        place
            .buildings
            .iter()
            .any(|b| b.herds.iter().any(|&n| n > 0))
    );
    assert_eq!(place.buildings.len(), without.places[0].buildings.len());
    for (a, b) in place.buildings.iter().zip(&without.places[0].buildings) {
        assert_eq!(a.kind, b.kind);
        assert_eq!(a.level_records, b.level_records, "{}", a.kind);
        assert_eq!(a.method_levels, b.method_levels, "{}", a.kind);
        assert_eq!((&a.herds, &a.employment), (&b.herds, &b.employment));
    }
    // The year before play leaves manure drying at the farm.
    let drying = |b: &BuildingState| !b.recipe_state.drying.is_empty();
    assert!(place.buildings.iter().any(drying));
}
