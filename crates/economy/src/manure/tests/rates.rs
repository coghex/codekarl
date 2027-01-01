//! The rates and the good, and the rules without either.

use super::*;

fn refused(change: impl FnOnce(&mut Rules)) -> String {
    let mut rules = shipped();
    change(&mut rules);
    rules.validate("fixture").unwrap_err().to_string()
}

fn rate<'a>(rules: &'a mut Rules, animal: &str) -> &'a mut Option<u64> {
    &mut rules
        .herd_species
        .iter_mut()
        .find(|species| species.animal == animal)
        .unwrap()
        .manure_bundles_year
}

/// The shipped rules as they were before the good and its rates.
pub(super) fn without_manure() -> Rules {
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

#[test]
fn four_species_have_rates_and_faulty_ones_are_refused() {
    let rules = shipped();
    let rates = rules
        .herd_species
        .iter()
        .map(|species| (species.animal.as_str(), species.manure_bundles_year))
        .collect::<BTreeMap<_, _>>();
    let expected = [("cattle", 9), ("sheep", 1), ("pigs", 2), ("horses", 13)];
    assert_eq!(
        rates,
        expected.map(|(animal, rate)| (animal, Some(rate))).into()
    );
    without_manure().validate("fixture").unwrap();
    assert!(refused(|rules| *rate(rules, "pigs") = None).contains("herd_species.pigs"));
    assert!(refused(|rules| *rate(rules, "pigs") = Some(0)).contains("herd_species.pigs"));
    assert!(
        refused(|rules| {
            let manure = at(rules, MANURE);
            rules.goods[manure].supplies.insert("fuel".into(), 0);
        })
        .contains(MANURE)
    );
    assert!(
        refused(|rules| {
            *rules = without_manure();
            *rate(rules, "sheep") = Some(1);
        })
        .contains("herd_species.sheep")
    );
    assert!(
        refused(|rules| {
            let farm = rules.buildings.iter_mut().find(|b| b.id == "farm").unwrap();
            farm.methods[0].byproducts.insert(MANURE.into(), 1);
        })
        .contains("second source")
    );
}

#[test]
fn a_year_of_days_gives_the_whole_yearly_rate_in_either_year() {
    // A hundred cattle at full care.
    for days in [365, 366] {
        let mut drying = Drying::default();
        let mut bundles = 0;
        for day in 0..days + 14 {
            let parts = if day < days {
                day_parts(900_000, days).unwrap()
            } else {
                0
            };
            bundles += drying.advance(parts).unwrap();
        }
        assert_eq!(bundles, 900);
        assert!(drying.is_empty(), "nothing is left over");
    }
    assert!(day_parts(900_000, 360).is_err());
}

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
            crate::tests::sync_levels(&rules, &mut building);
            let limit = |rules: &Rules, building: &BuildingState, good: usize| {
                crate::building_good_cap(rules, building, good).unwrap()
            };
            let mut older = building.clone();
            older.stock.truncate(without.goods.len());
            crate::tests::sync_levels(&without, &mut older);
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
