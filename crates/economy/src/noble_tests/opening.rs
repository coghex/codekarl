//! Noble houses, demesne land, horses and opening validation.

use std::collections::BTreeMap;

use super::*;

// ---------------------------------------------------------------- the start

#[test]
fn a_noble_house_starts_with_its_pop_a_demesne_and_labourers_on_the_demesne_levels() {
    let rules = rules();
    let data = start_data(Some(house("dal_riatan", 40, 2)), 0, 0, 0);
    let (state, report) = start(&rules, &data, pasture(40, 600)).unwrap();
    assert_eq!(
        report,
        [
            "fort demesne: sheep without shearers: no unit left",
            "fort: building 0 (demesne) job butcher: 2 vacancies"
        ]
    );
    let place = &state.places[0];

    let nobles = &place.pops[kind_index(place, "noble")];
    assert_eq!(
        (nobles.culture.as_str(), nobles.religion.as_str()),
        ("dal_riatan", "christianity")
    );
    assert_eq!(
        (nobles.workers, nobles.dependents),
        (24, 16),
        "40 heads at 400‰ dependents"
    );
    assert_eq!(
        nobles.stock[good(&rules, "oats")],
        120,
        "the start stock of 40 people"
    );

    // The placed methods determine the ordinary workers and the smallest household that supplies them.
    let labourers = &place.pops[kind_index(place, "labourer")];
    assert_eq!(
        (labourers.culture.as_str(), labourers.religion.as_str()),
        ("ulaid", "christianity")
    );
    let demesne_index = building_index(place, "demesne");
    let demesne = &place.buildings[demesne_index];
    let workers = ordinary_positions(&rules, demesne);
    let heads = labourer_household_heads(&rules, workers).unwrap();
    assert_eq!(labourers.workers + labourers.dependents, heads);
    assert_eq!(labourers.workers, workers);
    assert_eq!(
        labourers.stock[good(&rules, "oats")],
        heads * 3,
        "the start stock follows household heads"
    );
    assert_eq!(labourers.stock[good(&rules, "cow_milk")], heads);

    assert_eq!(demesne.units, 10);
    assert_eq!(
        demesne.stock[good(&rules, "oats")],
        2,
        "the building's start stock"
    );
    // Nobles fill the manager places; labourers fill the ordinary jobs.
    assert_eq!(
        demesne.employment[kind_index(place, "noble")],
        Employment {
            sex_jobs: BTreeMap::from([("steward".into(), SexCounts { women: 0, men: 1 })]),
            jobs: BTreeMap::from([("steward".into(), u64::from(demesne.method_levels[0]))]),
            workers: u64::from(demesne.method_levels[0]),
            labour: std::collections::BTreeMap::new(),
        }
    );
    assert_eq!(
        demesne.employment[kind_index(place, "labourer")].workers + 2,
        workers
    );
    assert_eq!(
        manager_factor(
            building(&rules, "demesne"),
            demesne,
            &vec![0; place.pops.len()],
            1
        ),
        Ok(1000)
    );
}

#[test]
fn the_demesne_takes_land_before_the_monastery_and_the_farm() {
    let mut rules = rules();
    // Isolate the land budget: enclosure methods need no field or water access.
    for building in &mut rules.buildings {
        building.methods.retain(|method| method.resource != "none");
    }
    // A building left with no method is a place of work this case does not use.
    rules
        .buildings
        .retain(|building| !building.methods.is_empty() || building.id == "storehouse");
    for table in [
        &mut rules.housing_milli_per_unit,
        &mut rules.housing_per_level,
    ] {
        for kind in [
            "wright",
            "barn",
            "granary",
            "masons_yard",
            "lime_kiln",
            "charcoal_pile",
            "bloomery",
            "smithy",
        ] {
            table.remove(kind);
        }
    }
    for kind in [
        "wright",
        "barn",
        "granary",
        "masons_yard",
        "lime_kiln",
        "charcoal_pile",
        "bloomery",
        "smithy",
    ] {
        rules.housing_class.remove(kind);
        rules.footprint_m2_per_unit.remove(kind);
        rules.footprint_m2.remove(kind);
    }
    // Three crop levels fit: the demesne takes two, then the monastery takes one.
    let data = start_data(Some(house("ulaid", 40, 2)), 10, 1, 4);
    let (state, report) = start(&rules, &data, pasture(12, 500)).unwrap();
    let place = &state.places[0];
    let levels = |kind: &str| {
        place
            .buildings
            .iter()
            .find(|item| item.kind == kind)
            .map(|item| item.levels)
    };
    assert_eq!(levels("monastery"), Some(1));
    assert_eq!(levels("demesne"), Some(2));
    assert_eq!(levels("farm"), Some(0));
    assert_eq!(
        report,
        [
            "fort demesne: cut units 10 -> 6 (no method has enough land or sea)",
            "fort monastery: brewing companion not placed: no unit left",
            "fort farm: cut units 20 -> 0 (no method has enough land or sea)",
            "fort: building 0 (monastery) job prior: 1 vacancies",
            "fort: building 0 (monastery) job field_hands: 5 vacancies",
        ]
    );
    assert_eq!(
        place
            .buildings
            .iter()
            .map(|item| item.kind.as_str())
            .collect::<Vec<_>>(),
        ["monastery", "demesne", "farm"]
    );
}

#[test]
fn each_estate_forecast_seeds_the_food_history_of_its_own_buildings_owner() {
    let rules = rules();
    let land = pasture(80, 600);
    let mut data = start_data(Some(house("ulaid", 40, 3)), 0, 1, 4);
    data.places.get_mut("fort").unwrap().clergy = Some(20);
    let start = Date {
        year: 1,
        month: 9,
        day: 1,
        hour: 0,
    };
    let locations = [StartLocation {
        id: "fort".into(),
        kind: "ringfort".into(),
        size: 1,
        latitude_e4: 530_000,
        land: land.clone(),
    }];
    let (state, _) =
        build_structural_state(&rules, &data, &locations, start, 0, &BTreeMap::new()).unwrap();
    let place = &state.places[0];

    // The records a building keeps give its forecast again, whatever its position in any list.
    let forecast = |kind: &str| {
        let state = &place.buildings[building_index(place, kind)];
        opening_output_for_records(
            &rules,
            building(&rules, kind),
            &state.level_records,
            Some("ulaid"),
            // The payday of 1 September settles August.
            (1, 8),
            mean_fertility(&land).unwrap(),
        )
        .unwrap()
        .iter()
        .map(|(id, units)| units * rules.goods[good(&rules, id)].kcal)
        .sum::<u64>()
    };
    let owners = [
        ("demesne", "noble"),
        ("monastery", "clergy"),
        ("farm", "peasant"),
    ];
    // One pop owns each building whole, so its history is its building's forecast undivided.
    for (kind, owner) in owners {
        let (shares, _) = owner_shares_readonly(place, building_index(place, kind)).unwrap();
        assert_eq!(
            shares[kind_index(place, owner)],
            1000,
            "{owner} owns {kind}"
        );
    }
    assert_ne!(forecast("demesne"), forecast("monastery"));
    assert_eq!(
        owners.map(|(_, owner)| {
            let pop = &place.pops[kind_index(place, owner)];
            (owner, pop.consumption.food_history.clone())
        }),
        owners.map(|(kind, owner)| (owner, food_energy::FoodHistory::seeded(forecast(kind)))),
    );
}

#[test]
fn a_demesne_cut_to_the_land_adds_fewer_labourers_and_reports_the_cut() {
    let mut rules = rules();
    // Isolate the land budget: enclosure methods need no field or water access.
    for building in &mut rules.buildings {
        building.methods.retain(|method| method.resource != "none");
    }
    // A building left with no method is a place of work this case does not use.
    rules
        .buildings
        .retain(|building| !building.methods.is_empty() || building.id == "storehouse");
    for table in [
        &mut rules.housing_milli_per_unit,
        &mut rules.housing_per_level,
    ] {
        for kind in [
            "wright",
            "barn",
            "granary",
            "masons_yard",
            "lime_kiln",
            "charcoal_pile",
            "bloomery",
            "smithy",
        ] {
            table.remove(kind);
        }
    }
    for kind in [
        "wright",
        "barn",
        "granary",
        "masons_yard",
        "lime_kiln",
        "charcoal_pile",
        "bloomery",
        "smithy",
    ] {
        rules.housing_class.remove(kind);
        rules.footprint_m2_per_unit.remove(kind);
        rules.footprint_m2.remove(kind);
    }
    let data = start_data(Some(house("ulaid", 60, 3)), 0, 0, 0);
    // 4500 of fertility is two levels' worth at 2000 each, so the third authored level is cut.
    let (state, report) = start(&rules, &data, pasture(9, 500)).unwrap();
    assert_eq!(
        report,
        [
            "fort demesne: cut units 15 -> 6 (no method has enough land or sea)",
            "fort: building 0 (demesne) job field_hands: 1 vacancies",
            "fort: building 0 (demesne) job herder: 1 vacancies"
        ]
    );
    let place = &state.places[0];
    let demesne = &place.buildings[building_index(place, "demesne")];
    assert_eq!(demesne.units, 6);
    let workers = ordinary_positions(&rules, demesne);
    let labourers = &place.pops[kind_index(place, "labourer")];
    assert_eq!(
        labourers.workers + labourers.dependents,
        labourer_household_heads(&rules, workers).unwrap(),
        "the household follows the levels that fit"
    );
    assert_eq!(
        place.buildings[building_index(place, "demesne")].employment[kind_index(place, "labourer")]
            .workers
            + 2,
        workers
    );
    assert_eq!(
        place.pops[kind_index(place, "noble")].workers
            + place.pops[kind_index(place, "noble")].dependents,
        60
    );

    // A level cut away entirely adds no labourer pop at all.
    let (state, report) = start(&rules, &data, pasture(1, 500)).unwrap();
    assert_eq!(
        report,
        ["fort demesne: cut units 15 -> 0 (no method has enough land or sea)"]
    );
    assert!(
        state.places[0]
            .pops
            .iter()
            .all(|pop| pop.kind != "labourer")
    );
}

#[test]
fn guaranteed_seat_requires_a_noble_and_room_for_horses() {
    let rules = rules();
    let mut no_noble = start_data(None, 0, 0, 0);
    no_noble.horses_always.push("fort".into());
    assert!(
        start(&rules, &no_noble, pasture(40, 600))
            .unwrap_err()
            .entry
            .contains("fort")
    );
    let mut cut = start_data(Some(house("ulaid", 60, 3)), 0, 0, 0);
    cut.horses_always.push("fort".into());
    assert!(
        start(&rules, &cut, pasture(1, 500))
            .unwrap_err()
            .entry
            .contains("fort")
    );
}

#[test]
fn guaranteed_horses_reserve_a_pasture_level_and_its_workers() {
    let rules = rules();
    let mut data = start_data(Some(house("ulaid", 40, 2)), 0, 0, 0);
    data.horses_always.push("fort".into());
    let (state, _) = start(&rules, &data, pasture(8, 1000)).unwrap();
    let place = &state.places[0];
    let demesne = &place.buildings[building_index(place, "demesne")];
    let def = building(&rules, "demesne");
    let horse_method = def
        .methods
        .iter()
        .position(|method| method.herding.as_deref() == Some("horses"))
        .unwrap();
    assert_eq!(demesne.level_records[0].method as usize, horse_method);
    assert!(demesne.units <= 10);
    assert!(
        demesne
            .level_records
            .iter()
            .any(|record| record.method as usize == horse_method
                && record.ground.as_deref() == Some("pasture"))
    );
    let horse = rules
        .herd_species
        .iter()
        .position(|species| species.animal == "horses")
        .unwrap();
    assert!(demesne.herds[horse] > 0);
    let jobs: u64 = def
        .methods
        .iter()
        .zip(&demesne.method_levels)
        .map(|(method, levels)| {
            u64::from(*levels)
                * method
                    .jobs
                    .iter()
                    .filter(|job| !job.manager)
                    .map(|job| u64::from(job.places))
                    .sum::<u64>()
        })
        .sum();
    let household = &place.pops[kind_index(place, "labourer")];
    assert_eq!(
        household.workers + household.dependents,
        labourer_household_heads(&rules, jobs).unwrap()
    );
}

#[test]
fn court_horse_draw_uses_all_owned_land_and_is_not_rechecked() {
    let rules = rules();
    let data = start_data(Some(house("ulaid", 20, 1)), 0, 0, 0);
    let mut land = pasture(4, 1000);
    land.land_cells.insert("forest".into(), 8);
    land.fertility_pm.insert("forest".into(), 8000);
    land.fertile_cells += 8;
    land.fertile_cells_by_terrain.insert("forest".into(), 8);
    assert_eq!(owned_horse_grazing(&rules, &land), Some(533));
    assert_eq!(horse_keep_chance(&rules.herd_opening, 20, 533), 258);
    for (min, max, expected) in [(0, 199, true), (258, 374, false)] {
        let seed = (0..100_000)
            .find(|seed| {
                let draw = herd_draw(*seed, &["fort", "demesne", "horses", "keep"]) % 1000;
                (min..=max).contains(&draw)
            })
            .unwrap();
        let (state, _) = starting_state_at_seed(
            &rules,
            &data,
            &[StartLocation {
                id: "fort".into(),
                kind: "ringfort".into(),
                size: 1,
                latitude_e4: 530_000,
                land: land.clone(),
            }],
            Date {
                year: 768,
                month: 9,
                day: 1,
                hour: 0,
            },
            seed,
        )
        .unwrap();
        let place = &state.places[0];
        let demesne = &place.buildings[building_index(place, "demesne")];
        let horse = rules
            .herd_species
            .iter()
            .position(|species| species.animal == "horses")
            .unwrap();
        assert_eq!(demesne.herds[horse] > 0, expected, "seed {seed}");
    }
    assert_eq!(owned_horse_grazing(&rules, &pasture(0, 1000)), None);
    assert!(start(&rules, &data, pasture(0, 1000)).is_ok());
}

#[test]
fn failed_opening_keep_draw_never_places_that_species() {
    let rules = rules();
    let data = start_data(Some(house("ulaid", 40, 2)), 20, 1, 4);
    let mut land = pasture(40, 1000);
    land.land_cells.insert("forest".into(), 40);
    land.fertility_pm.insert("forest".into(), 40_000);
    land.fertile_cells += 40;
    land.fertile_cells_by_terrain.insert("forest".into(), 40);
    let mut failed_draws = 0;
    for seed in 0..8 {
        let (state, _) = starting_state_at_seed(
            &rules,
            &data,
            &[StartLocation {
                id: "fort".into(),
                kind: "ringfort".into(),
                size: 1,
                latitude_e4: 530_000,
                land: land.clone(),
            }],
            Date {
                year: 768,
                month: 1,
                day: 1,
                hour: 0,
            },
            seed,
        )
        .unwrap();
        for state in &state.places[0].buildings {
            let Some(definition) = rules.buildings.iter().find(|item| item.id == state.kind) else {
                continue;
            };
            for species in ["pigs", "sheep"] {
                let draw = herd_draw(seed, &["fort", &state.kind, species, "keep"]) % 1000;
                if draw >= u64::from(rules.herd_opening.keep_pm) {
                    failed_draws += 1;
                    assert!(!state.level_records.iter().any(|record| {
                        definition.methods[record.method as usize]
                            .herding
                            .as_deref()
                            == Some(species)
                    }));
                    let index = rules
                        .herd_species
                        .iter()
                        .position(|item| item.animal == species)
                        .unwrap();
                    assert_eq!(state.herds.get(index).copied().unwrap_or(0), 0);
                }
            }
        }
    }
    assert!(failed_draws > 0);
}

#[test]
fn the_household_is_the_smallest_whose_workers_reach_the_target() {
    let rules = rules();
    for (target, heads) in [(0, 0), (10, 16), (12, 19), (20, 32), (30, 49), (40, 66)] {
        assert_eq!(
            labourer_household_heads(&rules, target),
            Ok(heads),
            "{target} workers"
        );
        if heads > 0 {
            assert!(heads - heads * 400 / 1000 >= target);
            assert!(
                heads - 1 - (heads - 1) * 400 / 1000 < target,
                "one head fewer falls short"
            );
        }
    }
}

#[test]
fn the_start_household_joins_the_places_existing_labourer_pop_as_one_cohort() {
    let rules = rules();
    // 20 labourers already live here: 12 workers and 8 dependents. They are not the demesne's.
    let data = start_data(Some(house("ulaid", 40, 2)), 20, 1, 0);
    let (state, report) = start(&rules, &data, pasture(40, 600)).unwrap();
    assert_eq!(
        report,
        [
            "fort demesne: sheep without shearers: no unit left",
            "fort monastery: brewing companion not placed: no unit left",
            "fort: building 0 (monastery) job prior: 1 vacancies",
            "fort: building 0 (monastery) job field_hands: 4 vacancies"
        ]
    );
    let place = &state.places[0];
    let cohorts = place
        .pops
        .iter()
        .filter(|pop| pop.kind == "labourer")
        .count();
    assert_eq!(
        cohorts, 1,
        "one labourer pop for the place's culture and religion"
    );
    let labourers = &place.pops[kind_index(place, "labourer")];
    let demesne = &place.buildings[building_index(place, "demesne")];
    let workers = ordinary_positions(&rules, demesne);
    let added_heads = labourer_household_heads(&rules, workers).unwrap();
    assert_eq!(labourers.workers, 12 + workers);
    assert_eq!(labourers.workers + labourers.dependents, 20 + added_heads);
    assert_eq!(
        labourers.stock[good(&rules, "oats")],
        (20 + added_heads) * 3,
        "both households' starting stock"
    );

    // The demesne's placed positions are reserved before the monastery' five.
    let monastery = &place.buildings[building_index(place, "monastery")];
    let index = kind_index(place, "labourer");
    assert_eq!(
        demesne.employment[index].workers, workers,
        "exactly the demesne's positions"
    );
    assert_eq!(
        monastery.employment[index].workers, 1,
        "the monastery' eligible labourer positions"
    );
}

#[test]
fn a_noble_house_needs_a_known_culture_a_known_religion_and_positions_that_match_its_levels() {
    let rules = rules();
    let land = pasture(40, 600);
    let mut data = start_data(Some(house("atlantis", 20, 1)), 0, 0, 0);
    let error = start(&rules, &data, land.clone()).unwrap_err();
    assert_eq!(
        (error.entry.as_str(), error.problem.as_str()),
        ("nobles.fort.culture", "unknown key `atlantis`")
    );
    let error = data
        .validate_cultures(&rules.peoples, "fixture/economy.toml")
        .unwrap_err();
    assert_eq!(
        (error.entry.as_str(), error.problem.as_str()),
        ("nobles.fort.culture", "unknown culture `atlantis`")
    );

    let mut noble = house("ulaid", 20, 1);
    noble.religion = "sun_worship".to_owned();
    data = start_data(Some(noble), 0, 0, 0);
    let error = start(&rules, &data, land.clone()).unwrap_err();
    assert_eq!(
        (error.entry.as_str(), error.problem.as_str()),
        ("nobles.fort.religion", "unknown key `sun_worship`")
    );
}

// ---------------------------------------------------------------- the restored culture checks (CK-356 N1)

#[test]
fn the_starting_state_refuses_an_unknown_place_monk_or_peasant_culture() {
    let rules = rules();
    let land = pasture(40, 600);
    for (field, entry, problem) in [
        ("culture", "places.fort.culture", "unknown key `atlantis`"),
        (
            "clergy_culture",
            "places.fort.clergy_culture",
            "unknown key `atlantis`",
        ),
        (
            "peasant_share",
            "places.fort.peasant_cultures_pm.atlantis",
            "unknown culture",
        ),
    ] {
        let mut data = start_data(None, 0, 0, 0);
        let place = data.places.get_mut("fort").unwrap();
        match field {
            "culture" => place.culture = Some("atlantis".to_owned()),
            "clergy_culture" => place.clergy_culture = Some("atlantis".to_owned()),
            _ => {
                place.peasant_cultures_pm = Some(BTreeMap::from([("atlantis".to_owned(), 1000)]));
            }
        }
        let error = start(&rules, &data, land.clone()).unwrap_err();
        assert_eq!(
            (error.entry.as_str(), error.problem.as_str()),
            (entry, problem),
            "{field}"
        );
    }
}
