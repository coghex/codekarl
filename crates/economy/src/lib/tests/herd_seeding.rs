//! Tests for herd seeding.

use super::*;

#[test]
fn starting_crop_levels_do_not_create_herds() {
    let mut rules = tiny_rules();
    install_fixture_herds(&mut rules);
    rules.herd_opening.spread = [1000, 1000];
    rules.herd_opening.keep_pm = 1000;
    let mut data = tiny_start_data();
    let defaults = data
        .defaults
        .get_mut("ringfort")
        .unwrap()
        .get_mut("1")
        .unwrap();
    defaults.farm_levels = 2;
    let location = StartLocation {
        id: "fort".into(),
        kind: "ringfort".into(),
        size: 1,
        latitude_e4: 530_000,
        land: LandCounts {
            land_cells: BTreeMap::from([("pasture".into(), 8)]),
            fertility_pm: BTreeMap::from([("pasture".into(), 8000)]),
            fertile_cells: 8,
            fertile_cells_by_terrain: BTreeMap::new(),
            sea: 0,
            ..Default::default()
        },
    };
    let mut one = data.clone();
    one.defaults
        .get_mut("ringfort")
        .unwrap()
        .get_mut("1")
        .unwrap()
        .farm_levels = 1;
    let (single, _) = starting_state(&rules, &one, std::slice::from_ref(&location), 10).unwrap();
    let single_farm = single.places[0]
        .buildings
        .iter()
        .find(|building| building.kind == "farm")
        .unwrap();
    assert_eq!(single_farm.herds, [0, 0, 0]);
    let (state, _) = starting_state(&rules, &data, std::slice::from_ref(&location), 10).unwrap();
    let farm = state.places[0]
        .buildings
        .iter()
        .find(|building| building.kind == "farm")
        .unwrap();
    assert_eq!(farm.method_levels, [2]);
    assert_eq!(farm.herds, [0, 0, 0]);
    let mut half = rules.clone();
    half.herd_start_share = [1, 2];
    let (state, _) = starting_state(&half, &data, std::slice::from_ref(&location), 10).unwrap();
    let farm = state.places[0]
        .buildings
        .iter()
        .find(|b| b.kind == "farm")
        .unwrap();
    assert_eq!(farm.herds, [0, 0, 0]);
}

#[test]
fn seeded_herds_follow_land_rank_and_stable_keys() {
    let mut rules = shipped_rules();
    rules.herd_opening.spread = [1000, 1000];
    rules.herd_opening.keep_pm = 1000;
    let farm = rules.buildings.iter().find(|b| b.id == "farm").unwrap();
    let demesne = rules.buildings.iter().find(|b| b.id == "demesne").unwrap();
    let pasture = vec![1000, 400, 1000, 1000];
    let forest = vec![300, 400, 300, 300];
    let levels = |b: &BuildingType| {
        let mut v = vec![0; b.methods.len()];
        v[b.methods
            .iter()
            .position(|method| method.herding.as_deref() == Some("cattle"))
            .unwrap()] = 1;
        v
    };
    let one = opening_herds(&rules, &levels(farm), farm, &pasture, 42, "a", 0, false).unwrap();
    assert_eq!(one[0], 16);
    assert_eq!(
        opening_herds(&rules, &levels(farm), farm, &forest, 42, "a", 0, false).unwrap()[0],
        3
    );
    assert_eq!(
        opening_herds(
            &rules,
            &levels(demesne),
            demesne,
            &pasture,
            42,
            "a",
            80,
            true
        )
        .unwrap()[0],
        25
    );
    rules.herd_opening.spread = [1, 1];
    let farm = rules.buildings.iter().find(|b| b.id == "farm").unwrap();
    assert_eq!(
        opening_herds(&rules, &levels(farm), farm, &pasture, 42, "a", 0, false).unwrap()[0],
        1
    );
    rules.herd_opening.spread = [1500, 1500];
    let demesne = rules.buildings.iter().find(|b| b.id == "demesne").unwrap();
    // The rank and spread together would exceed room, so the seed is capped at 25.
    assert_eq!(
        opening_herds(
            &rules,
            &levels(demesne),
            demesne,
            &pasture,
            42,
            "a",
            80,
            true
        )
        .unwrap()[0],
        25
    );
    rules.herd_opening.spread = [800, 1200];
    let farm = rules.buildings.iter().find(|b| b.id == "farm").unwrap();
    let mut ten_levels = levels(farm);
    ten_levels[farm
        .methods
        .iter()
        .position(|method| method.herding.as_deref() == Some("cattle"))
        .unwrap()] = 10;
    let ten_grazing = [10_000, 4_000, 10_000, 10_000];
    let counts: std::collections::BTreeSet<_> = (0..10_000)
        .map(|seed| {
            opening_herds(&rules, &ten_levels, farm, &ten_grazing, seed, "a", 0, false).unwrap()[0]
        })
        .collect();
    assert!(counts.iter().all(|n| (133..=200).contains(n)));
    assert!(counts.contains(&133) && counts.contains(&200));
    assert_ne!(
        herd_draw(42, &["a", "farm", "cattle", "keep"]),
        herd_draw(42, &["a", "farm", "cattle", "spread"])
    );
}

#[test]
fn opening_draw_is_stable_and_chance_floors_negative_grazing() {
    let opening = HerdOpening::default();
    assert_eq!(horse_keep_chance(&opening, 20, 1100 / 3), 216);
    let rules = shipped_rules();
    let demesne = rules.buildings.iter().find(|b| b.id == "demesne").unwrap();
    let mut levels = vec![0; demesne.methods.len()];
    let horses = demesne
        .methods
        .iter()
        .position(|method| method.herding.as_deref() == Some("horses"))
        .unwrap();
    levels[horses] = 3;
    let grazing = [3000, 1200, 3000, 1100];
    for (seed, draw, kept) in [(1531, 215, true), (1212, 216, false)] {
        assert_eq!(
            herd_draw(seed, &["a", "demesne", "horses", "keep"]) % 1000,
            draw
        );
        assert_eq!(draw < horse_keep_chance(&opening, 20, 1100 / 3), kept);
        let herds = opening_herds(&rules, &levels, demesne, &grazing, seed, "a", 20, kept).unwrap();
        assert_eq!(herds[3] > 0, kept, "draw {draw}");
    }
    assert_eq!(u64::midpoint(1000, 367), 683);
    assert_eq!(
        herd_draw(42, &["a", "farm", "cattle", "keep"]),
        11_894_029_966_652_781_520
    );
    assert_ne!(herd_draw(42, &["ab", "c"]), herd_draw(42, &["a", "bc"]));
}

#[test]
fn opening_draws_are_independent_of_species_order() {
    let rules = shipped_rules();
    let farm = rules.buildings.iter().find(|b| b.id == "farm").unwrap();
    let mut levels = vec![0; farm.methods.len()];
    for (index, method) in farm.methods.iter().enumerate() {
        if method.herding.is_some() {
            levels[index] = 1;
        }
    }
    let grazing = vec![1000, 400, 1000, 1000];
    let before = opening_herds(&rules, &levels, farm, &grazing, 42, "a", 0, false).unwrap();
    let mut reversed = rules.clone();
    reversed.herd_species.reverse();
    let mut reverse_grazing = grazing;
    reverse_grazing.reverse();
    let farm = reversed.buildings.iter().find(|b| b.id == "farm").unwrap();
    let mut after = opening_herds(
        &reversed,
        &levels,
        farm,
        &reverse_grazing,
        42,
        "a",
        0,
        false,
    )
    .unwrap();
    after.reverse();
    assert_eq!(before, after);
}

#[test]
fn seed_spreads_herds_and_named_seats_always_keep_horses() {
    let rules = shipped_rules();
    let farm = rules.buildings.iter().find(|b| b.id == "farm").unwrap();
    let demesne = rules.buildings.iter().find(|b| b.id == "demesne").unwrap();
    let levels = |b: &BuildingType| {
        let mut v = vec![0; b.methods.len()];
        for (index, method) in b.methods.iter().enumerate() {
            if method.herding.is_some() {
                v[index] = 1;
            }
        }
        v
    };
    let grazing = [300, 400, 300, 300];
    let mut horse_presence = std::collections::BTreeSet::new();
    let mut pig_presence = std::collections::BTreeSet::new();
    let mut starts = std::collections::BTreeSet::new();
    for seed in 0..100 {
        let a = opening_herds(&rules, &levels(farm), farm, &grazing, seed, "a", 0, false).unwrap();
        let b = opening_herds(&rules, &levels(farm), farm, &grazing, seed, "b", 0, false).unwrap();
        assert!(a[0] > 0 && b[0] > 0);
        assert_eq!(
            b,
            opening_herds(&rules, &levels(farm), farm, &grazing, seed, "b", 0, false).unwrap()
        );
        starts.insert(a.clone());
        pig_presence.insert(a[1] > 0);
        let royal = opening_herds(
            &rules,
            &levels(demesne),
            demesne,
            &grazing,
            seed,
            "a",
            20,
            true,
        )
        .unwrap();
        let keeps_horses = herd_draw(seed, &["a", "demesne", "horses", "keep"]) % 1000
            < horse_keep_chance(&rules.herd_opening, 20, 300);
        let ordinary = opening_herds(
            &rules,
            &levels(demesne),
            demesne,
            &grazing,
            seed,
            "a",
            20,
            keeps_horses,
        )
        .unwrap();
        assert!(royal[3] > 0);
        horse_presence.insert(ordinary[3] > 0);
    }
    assert!(starts.len() > 1);
    assert_eq!(pig_presence.len(), 2);
    assert_eq!(horse_presence.len(), 2);
}

#[test]
fn an_absent_pig_herd_has_no_births() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let mut state = shipped_production_fixture(&rules);
    let pig = rules
        .herd_species
        .iter()
        .position(|s| s.animal == "pigs")
        .unwrap();
    state.places[0].buildings[0].herds[pig] = 0;
    let ledger = run_closing_payday(
        &rules,
        &mut state,
        Date {
            year: 768,
            month: 1,
            day: 1,
            hour: 12,
        },
    )
    .unwrap();
    assert_eq!(ledger.herd_births[pig], 0);
    assert_eq!(state.places[0].buildings[0].herds[pig], 0);
}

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
fn starting_herd_count_overflow_is_refused() {
    let mut rules = shipped_rules();
    let farm = &mut rules.buildings[0];
    farm.herds.get_mut("cattle").unwrap().maximum = u64::MAX;
    let error = herd_counts(&rules, &[2, 0], &rules.buildings[0]).unwrap_err();
    assert_eq!(error.entry, "buildings.farm.herds.cattle");
    assert!(error.problem.contains("overflow"));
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
fn horses_breed_and_die_without_automatic_hides() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let def = rules
        .buildings
        .iter()
        .find(|item| item.id == "demesne")
        .unwrap();
    let method = def
        .methods
        .iter()
        .position(|item| item.herding.as_deref() == Some("horses"))
        .unwrap();
    let mut state = shipped_production_fixture(&rules);
    let place = &mut state.places[0];
    place.pops[0].kind = "noble".into();
    let building = &mut place.buildings[0];
    building.kind = "demesne".into();
    building.levels = 1;
    building.units = 1;
    building.method_levels = vec![0; def.methods.len()];
    building.method_levels[method] = 1;
    building.herds = vec![0, 0, 0, 4];
    building.employment.fill(Employment::default());
    building.employment[0] = Employment {
        sex_jobs: BTreeMap::new(),
        jobs: BTreeMap::from([("herder".into(), 2)]),
        workers: 2,
        labour: BTreeMap::new(),
    };
    place.pops[0].employment[0] = building.employment[0].clone();
    sync_levels(&rules, building);
    let mut births = 0;
    let mut deaths = 0;
    for year in 768..788 {
        for month in 1..=12 {
            let before = state.places[0].buildings[0].herds[3];
            let ledger = run_closing_payday(
                &rules,
                &mut state,
                Date {
                    year,
                    month,
                    day: 1,
                    hour: 12,
                },
            )
            .unwrap();
            births += ledger.herd_births[3];
            deaths += ledger.herd_deaths[3];
            assert_eq!(ledger.herd_slaughter[3], 0);
            assert_eq!(ledger.produced[good_at(&rules, "hides")], 0);
            assert_eq!(
                before + ledger.herd_births[3],
                state.places[0].buildings[0].herds[3] + ledger.herd_deaths[3]
            );
        }
    }
    assert!(births > 0 && deaths > 0);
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
