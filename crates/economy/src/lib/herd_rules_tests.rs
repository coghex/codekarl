//! The rates and the good, and the rules without either.

use std::collections::BTreeMap;

use crate::fixtures::{good as at, manure_rates::without_manure, shipped};
use crate::{Rules, manure::MANURE};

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
