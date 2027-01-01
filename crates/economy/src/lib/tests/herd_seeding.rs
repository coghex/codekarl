//! Tests for herd seeding.

use super::*;

#[test]
fn herd_opening_rejects_invalid_parameters() {
    let base = shipped_rules();
    let mut reversed = base.clone();
    reversed.herd_opening.spread = [1200, 800];
    assert_eq!(
        reversed.validate("fixture").unwrap_err().entry,
        "herd_opening.spread"
    );
    for (field, change) in [
        ("keep_pm", 0),
        ("court_chances", 1),
        ("grazing_divisor", 2),
        ("spread", 3),
        ("demesne_rank_pm", 4),
        ("floor_per_level", 5),
    ] {
        let mut rules = base.clone();
        match change {
            0 => rules.herd_opening.keep_pm = 1001,
            1 => rules.herd_opening.court_chances[0] = 1001,
            2 => rules.herd_opening.grazing_divisor = 0,
            3 => rules.herd_opening.spread[0] = 0,
            4 => rules.herd_opening.demesne_rank_pm = 0,
            _ => rules.herd_opening.floor_per_level = 0,
        }
        assert!(rules.validate("fixture").unwrap_err().entry.contains(field));
    }
}

#[test]
fn shipped_herd_species_values_are_literal() {
    let rules = shipped_rules();
    // CK-518 r27 §4.6 conserves kcal when pork and mutton become fresh.
    assert_eq!(
        rules.herd_species,
        vec![
            HerdSpecies {
                head_per_herder: 40,
                carcass_units: 6,
                shearing_months: Vec::new(),
                animal: "cattle".into(),
                manure_bundles_year: Some(9),
                births_pm_year: 500,
                deaths_pm_year: 80,
                emergency_order: 2,
                yields: vec![
                    HerdYield {
                        good: "beef".into(),
                        units: 220
                    },
                    HerdYield {
                        good: "hides".into(),
                        units: 1
                    },
                    HerdYield {
                        good: "tallow".into(),
                        units: 12
                    },
                    HerdYield {
                        good: "bone".into(),
                        units: 100
                    }
                ],
                products: Vec::new()
            },
            HerdSpecies {
                head_per_herder: 60,
                carcass_units: 3,
                shearing_months: Vec::new(),
                animal: "pigs".into(),
                manure_bundles_year: Some(2),
                births_pm_year: 1500,
                deaths_pm_year: 100,
                emergency_order: 0,
                yields: vec![
                    HerdYield {
                        good: "pork".into(),
                        units: 117
                    },
                    HerdYield {
                        good: "bone".into(),
                        units: 15
                    }
                ],
                products: Vec::new()
            },
            HerdSpecies {
                head_per_herder: 150,
                carcass_units: 2,
                shearing_months: vec![6],
                animal: "sheep".into(),
                manure_bundles_year: Some(1),
                births_pm_year: 800,
                deaths_pm_year: 80,
                emergency_order: 1,
                yields: vec![
                    HerdYield {
                        good: "mutton".into(),
                        units: 34
                    },
                    HerdYield {
                        good: "tallow".into(),
                        units: 2
                    },
                    HerdYield {
                        good: "bone".into(),
                        units: 12
                    },
                    HerdYield {
                        good: "sheepskins".into(),
                        units: 1
                    }
                ],
                products: Vec::new()
            },
            HerdSpecies {
                head_per_herder: 10,
                carcass_units: 6,
                shearing_months: Vec::new(),
                animal: "horses".into(),
                manure_bundles_year: Some(13),
                births_pm_year: 300,
                deaths_pm_year: 60,
                emergency_order: 3,
                yields: vec![HerdYield {
                    good: "hides".into(),
                    units: 1
                }],
                products: Vec::new(),
            },
        ]
    );
}

#[test]
fn shipped_horses_start_only_at_the_demesne() {
    let rules = shipped_rules();
    let horse = rules.goods.iter().find(|g| g.id == "horses").unwrap();
    assert_eq!(
        (
            horse.unit.as_str(),
            horse.weight_g,
            horse.volume_ml,
            horse.base_price
        ),
        ("head", 400_000, 0, 6_000)
    );
    assert_eq!(
        (
            horse.hunger_centi,
            horse.necessities_centi,
            horse.niceties_centi,
            horse.luxuries_centi
        ),
        (0, 0, 0, 0)
    );
    for (terrain, expected) in [
        ("pasture", 1000),
        ("marsh", 500),
        ("forest", 300),
        ("bog", 300),
        ("mountain", 300),
    ] {
        assert_eq!(rules.grazing[terrain]["horses"], expected);
    }
    for name in ["farm", "monastery", "demesne"] {
        let building = rules.buildings.iter().find(|b| b.id == name).unwrap();
        if name == "demesne" {
            assert_eq!(building.herds["horses"].maximum, 20);
            assert!(
                building
                    .methods
                    .iter()
                    .any(|method| method.herding.as_deref() == Some("horses"))
            );
        } else {
            assert!(!building.herds.contains_key("horses"));
        }
    }
}

#[test]
fn starving_demesne_never_butchers_horses_even_when_floor_is_waived() {
    let mut rules = shipped_rules();
    for (necessities, expected_herds, expected_slaughter) in [
        (400, [0, 0, 0, 6], [24, 16, 14, 0]),
        (200, [0, 0, 0, 6], [24, 16, 14, 0]),
    ] {
        flatten_pasture(&mut rules);
        let mut state = shipped_production_fixture(&rules);
        let place = &mut state.places[0];
        let building = &mut place.buildings[0];
        building.kind = "demesne".into();
        building.levels = 2;
        building.method_levels = vec![2];
        building.herds = vec![24, 16, 14, 6];
        place.pops[0].workers = 100_000;
        place.pops[0].consumption.necessities_pm = necessities;
        place.pops[0].consumption.pantry_hunger_centi = vec![0; rules.goods.len()];
        let mut ledger = DailyConsumptionLedger {
            butchered: vec![0; rules.goods.len()],
            lost: vec![0; rules.goods.len()],
            herd_slaughter: vec![0; rules.herd_species.len()],
            ..DailyConsumptionLedger::default()
        };
        let threshold = u128::MAX;
        butcher_emergency(&rules, place, 0, threshold, &mut ledger).unwrap();
        assert!(held_hunger(&rules, &place.pops[0]).unwrap() < threshold);
        assert_eq!(place.buildings[0].herds, expected_herds);
        assert_eq!(ledger.herd_slaughter, expected_slaughter);
    }
}

#[test]
fn herd_rules_validate_species_products_capacities_and_grazing() {
    let rules = shipped_rules();
    assert_eq!(
        rules
            .herd_species
            .iter()
            .map(|s| s.animal.as_str())
            .collect::<Vec<_>>(),
        ["cattle", "pigs", "sheep", "horses"]
    );
    for name in ["farm", "monastery", "demesne"] {
        let b = rules.buildings.iter().find(|b| b.id == name).unwrap();
        assert_eq!(b.herds["cattle"], HerdCapacity { maximum: 25 });
        assert_eq!(b.herds["pigs"], HerdCapacity { maximum: 60 });
        assert_eq!(b.herds["sheep"], HerdCapacity { maximum: 150 });
    }
    let mut cases: Vec<(&str, Rules)> = Vec::new();
    let mut bad = rules.clone();
    bad.herd_species[0].animal = "unknown".into();
    cases.push(("peoples.milked_species", bad));
    let mut bad = rules.clone();
    bad.herd_species.push(bad.herd_species[0].clone());
    cases.push(("herd_species", bad));
    let mut bad = rules.clone();
    bad.buildings[0]
        .herds
        .insert("unknown".into(), HerdCapacity { maximum: 1 });
    cases.push(("buildings.farm.herds.unknown", bad));
    let mut bad = rules.clone();
    bad.herd_start_share = [4, 3];
    cases.push(("herd_start_share", bad));
    let mut bad = rules.clone();
    bad.herd_start_share = [0, 0];
    cases.push(("herd_start_share", bad));
    let mut bad = rules.clone();
    bad.herd_start_share = [0, 3];
    cases.push(("herd_start_share", bad));
    let mut bad = rules.clone();
    bad.herd_standard_pm = 0;
    cases.push(("herd_standard_pm", bad));
    let mut bad = rules.clone();
    bad.herd_standard_pm = 1001;
    cases.push(("herd_standard_pm", bad));
    let mut bad = rules.clone();
    bad.herd_species[0].yields[0].good = "unknown".into();
    cases.push(("herd_species.cattle.yields.unknown", bad));
    let mut bad = rules.clone();
    bad.herd_species[0].products.push(HerdProduct {
        good: "unknown".into(),
        amount_milli: Some(1000),
        season: Some("cow_milk".into()),
        month: None,
    });
    cases.push(("herd_species.cattle.products.unknown", bad));
    let mut bad = rules.clone();
    bad.herd_species[0].products.push(HerdProduct {
        good: "cow_milk".into(),
        amount_milli: Some(1000),
        season: Some("unknown".into()),
        month: None,
    });
    cases.push(("herd_species.cattle.products.cow_milk", bad));
    let mut bad = rules.clone();
    bad.herd_species[2].products.push(HerdProduct {
        good: "wool".into(),
        amount_milli: Some(1000),
        season: None,
        month: Some(13),
    });
    cases.push(("herd_species.sheep.products.wool", bad));
    let mut bad = rules.clone();
    bad.herd_species[1].emergency_order = bad.herd_species[0].emergency_order;
    cases.push(("herd_species.pigs.emergency_order", bad));
    let mut bad = rules.clone();
    bad.grazing.get_mut("pasture").unwrap().remove("pigs");
    cases.push(("grazing.pasture.pigs", bad));
    for (entry, rules) in cases {
        assert_eq!(rules.validate("fixture").unwrap_err().entry, entry);
    }
    let mut bad = rules.clone();
    bad.herd_species[0].products.push(HerdProduct {
        good: "cow_milk".into(),
        amount_milli: None,
        season: Some("cow_milk".into()),
        month: None,
    });
    assert_eq!(
        bad.validate("fixture").unwrap_err().entry,
        "herd_species.cattle.products.cow_milk.amount_milli"
    );
}
