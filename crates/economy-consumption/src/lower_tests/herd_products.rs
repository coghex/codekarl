//! Tests for herd products.

use crate::DailyConsumptionLedger;
use crate::food_draw::butcher_emergency;
use ck_economy::fixtures::{
    flatten_pasture, good_at, shipped_production_fixture, shipped_rules, without_horses,
};
use ck_economy::{HerdCapacity, HerdSpecies, HerdYield};

#[test]
fn emergency_priority_skips_hide_only_species_before_pigs_and_cattle() {
    let mut rules = without_horses(shipped_rules());
    let mut goat = rules
        .goods
        .iter()
        .find(|g| g.id == "cattle")
        .unwrap()
        .clone();
    goat.id = "goats".into();
    rules.goods.push(goat);
    for species in &mut rules.herd_species {
        species.emergency_order += 1;
    }
    rules.herd_species.push(HerdSpecies {
        head_per_herder: 40,
        carcass_units: 6,
        shearing_months: Vec::new(),
        animal: "goats".into(),
        manure_bundles_year: None,
        births_pm_year: 0,
        deaths_pm_year: 0,
        emergency_order: 0,
        yields: vec![HerdYield {
            good: "hides".into(),
            units: 1,
        }],
        products: Vec::new(),
    });
    for terrain in &rules.terrain_order {
        rules
            .grazing
            .get_mut(terrain)
            .unwrap()
            .insert("goats".into(), 1000);
    }
    rules
        .buildings
        .iter_mut()
        .find(|b| b.id == "farm")
        .unwrap()
        .herds
        .insert("goats".into(), HerdCapacity { maximum: 10 });
    flatten_pasture(&mut rules);
    let mut state = shipped_production_fixture(&rules);
    let place = &mut state.places[0];
    place.buildings[0].herds = vec![1, 1, 0, 1];
    place.pops[0].consumption.necessities_pm = 200;
    place.pops[0].consumption.pantry_hunger_centi = vec![0; rules.goods.len()];
    let mut ledger = DailyConsumptionLedger {
        butchered: vec![0; rules.goods.len()],
        lost: vec![0; rules.goods.len()],
        herd_slaughter: vec![0; 4],
        ..DailyConsumptionLedger::default()
    };
    butcher_emergency(&rules, place, 0, 1, &mut ledger).unwrap();
    assert_eq!(place.buildings[0].herds, [1, 0, 0, 1]);
    assert_eq!(ledger.herd_slaughter, [0, 1, 0, 0]);
    // CK-518 r27 §4.6 yields 117 units of fresh pork per pig.
    assert_eq!(ledger.butchered[good_at(&rules, "pork")], 117);
}
