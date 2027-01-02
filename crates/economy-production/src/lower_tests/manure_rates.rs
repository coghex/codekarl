//! The rates and the good, and the rules without either.

use crate::fixtures::manure_rates::without_manure;
use crate::fixtures::shipped;
use crate::{BuildingState, Rules};

#[test]
fn no_works_keeps_more_or_less_of_an_older_good_beside_manure() {
    let rules = crate::fixtures::without_milling(shipped());
    let without = without_manure();
    for definition in &rules.buildings {
        for method in 0..definition.methods.len() {
            let mut building = crate::swap_tests::building_state(&rules, &definition.id, 1, 1);
            if building.method_levels.len() != definition.methods.len() {
                continue;
            }
            building.method_levels.fill(0);
            building.method_levels[method] = 1;
            crate::fixtures::sync_levels(&rules, &mut building);
            let limit = |rules: &Rules, building: &BuildingState, good: usize| {
                crate::live_caps::building_good_cap(rules, building, good).unwrap()
            };
            let mut older = building.clone();
            older.stock.truncate(without.goods.len());
            crate::fixtures::sync_levels(&without, &mut older);
            for good in 0..without.goods.len() {
                assert_eq!(
                    limit(&rules, &building, good),
                    limit(&without, &older, good),
                    "{} {} at {}",
                    without.goods[good].id,
                    definition.methods[method].id,
                    definition.id
                );
            }
        }
    }
}
