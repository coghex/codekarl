//! Tests for opening land.

use super::*;

#[test]
fn natural_shelter_uses_literal_weighted_counts_across_three_terrains() {
    let mut rules = tiny_rules();
    rules.shelter_pm.insert("forest".to_owned(), 75);
    let land = LandCounts {
        land_cells: BTreeMap::from([
            ("pasture".to_owned(), 18),
            ("forest".to_owned(), 12),
            ("bog".to_owned(), 22),
        ]),
        ..LandCounts::default()
    };

    // (18 × 50 + 12 × 75 + 22 × 10) / 1000 = 2.02, floored to 2.
    assert_eq!(natural_shelter(&rules, &land).unwrap(), 2);
}

#[test]
fn buildable_area_uses_all_land_and_scales_with_checked_development() {
    let rules = tiny_rules();
    let land = LandCounts {
        land_cells: BTreeMap::from([("pasture".to_owned(), 1)]),
        fertility_pm: BTreeMap::new(),
        fertile_cells: 0,
        fertile_cells_by_terrain: BTreeMap::new(),
        sea: 0,
        ..Default::default()
    };
    assert_eq!(max_buildable_m2(&rules, 1000, &land).unwrap(), 20_300);
    assert_eq!(max_buildable_m2(&rules, 500, &land).unwrap(), 10_150);
    assert_eq!(max_buildable_m2(&rules, 2000, &land).unwrap(), 40_600);
    let mixed = LandCounts {
        land_cells: BTreeMap::from([("pasture".to_owned(), 2), ("bog".to_owned(), 3)]),
        ..land.clone()
    };
    assert_eq!(max_buildable_m2(&rules, 1000, &mixed).unwrap(), 21_050);
    let huge = LandCounts {
        land_cells: BTreeMap::from([("pasture".to_owned(), u32::MAX)]),
        ..land
    };
    let mut huge_rules = rules.clone();
    huge_rules
        .buildable_per_cell_m2
        .insert("pasture".to_owned(), u64::MAX);
    assert!(max_buildable_m2(&huge_rules, u32::MAX, &huge).is_err());
}

#[test]
fn farmland_quality_is_the_floored_mean_of_fertile_cells_only() {
    assert_eq!(mean_fertility(&LandCounts::default()).unwrap(), 0);
    assert_eq!(
        mean_fertility(&LandCounts {
            fertility_pm: BTreeMap::from([("pasture".to_owned(), 4)]),
            fertile_cells: 1,
            fertile_cells_by_terrain: BTreeMap::new(),
            ..LandCounts::default()
        })
        .unwrap(),
        4
    );
    assert_eq!(
        mean_fertility(&LandCounts {
            fertility_pm: BTreeMap::from([("pasture".to_owned(), 8), ("forest".to_owned(), 5),]),
            fertile_cells: 3,
            fertile_cells_by_terrain: BTreeMap::new(),
            ..LandCounts::default()
        })
        .unwrap(),
        4
    );
}

#[test]
fn starting_footprints_are_saved_and_construction_obeys_the_smaller_cap() {
    let data = tiny_start_data();
    let location = StartLocation {
        id: "built".to_owned(),
        kind: "ringfort".to_owned(),
        size: 1,
        latitude_e4: 530_000,
        land: LandCounts {
            land_cells: BTreeMap::from([("pasture".to_owned(), 8)]),
            fertility_pm: BTreeMap::from([("pasture".to_owned(), 8000)]),
            fertile_cells: 8,
            fertile_cells_by_terrain: BTreeMap::new(),
            sea: 0,
            ..Default::default()
        },
    };
    let rules = tiny_rules();
    let (state, report) =
        starting_state(&rules, &data, std::slice::from_ref(&location), 10).unwrap();
    assert!(report.is_empty());
    let place = &state.places[0];
    assert_eq!(place.prepared_m2, 22_200);
    assert_eq!(place.development_pm, 1000);
    let footprint = building_footprint(&rules, &place.buildings).unwrap();
    let mut switched = place.buildings.clone();
    switched[0].method_levels = vec![0, 1];
    assert_eq!(building_footprint(&rules, &switched).unwrap(), footprint);
    assert!(can_build(&rules, place, &location.land, 20_000).unwrap());
    assert!(!can_build(&rules, place, &location.land, 20_001).unwrap());

    let mut overbuilt_rules = rules;
    overbuilt_rules
        .footprint_m2_per_unit
        .insert("farm".to_owned(), 6_000);
    let (overbuilt, report) =
        starting_state(&overbuilt_rules, &data, std::slice::from_ref(&location), 10).unwrap();
    assert_eq!(
        report,
        [
            "built starts over building cap: footprint 30200 m², prepared 50200 m², max_buildable 22400 m²"
        ]
    );
    let place = &overbuilt.places[0];
    assert!(!can_build(&overbuilt_rules, place, &location.land, 0).unwrap());
    assert!(!can_build(&overbuilt_rules, place, &location.land, 1).unwrap());
}

#[test]
fn authored_building_levels_are_cut_when_no_resource_method_fits() {
    let rules = tiny_rules();
    let (state, report) = starting_state(
        &rules,
        &tiny_start_data(),
        &[StartLocation {
            id: "island".to_owned(),
            kind: "ringfort".to_owned(),
            size: 1,
            latitude_e4: 530_000,
            land: LandCounts::default(),
        }],
        10,
    )
    .unwrap();
    assert_eq!(
        report,
        [
            "island farm: cut levels 1 -> 0 (no method has enough land or sea)",
            "island: building 1 (storehouse) job keepers: 2 vacancies"
        ]
    );
    assert_eq!(
        state.places[0].buildings[0].levels, 0,
        "the farm was cut to its zero land maximum"
    );
    assert_eq!(state.places[0].buildings[0].units, 0);
    assert_eq!(
        state.places[0].buildings[1].levels, 1,
        "the storehouse's authored level remains"
    );
}

#[test]
fn terrain_score_beats_palette_order_and_ties_keep_palette_order() {
    let mut rules = tiny_rules();
    rules.terrain_order.push("forest".to_owned());
    rules.suitability.insert(
        "pasture".to_owned(),
        BTreeMap::from([("food".to_owned(), 100), ("crops".to_owned(), 100)]),
    );
    rules.suitability.insert(
        "forest".to_owned(),
        BTreeMap::from([("food".to_owned(), 900), ("crops".to_owned(), 900)]),
    );
    let method = &rules.buildings[0].methods[0];
    let land = LandCounts {
        land_cells: BTreeMap::from([("pasture".to_owned(), 2), ("forest".to_owned(), 2)]),
        fertility_pm: BTreeMap::from([("pasture".to_owned(), 2000), ("forest".to_owned(), 2000)]),
        fertile_cells: 4,
        fertile_cells_by_terrain: BTreeMap::new(),
        sea: 0,
        ..Default::default()
    };
    assert_eq!(
        choose_terrain(
            &rules,
            method,
            &land,
            2000,
            &FarmlandQuality::of(&land).unwrap()
        )
        .as_deref(),
        Some("forest")
    );

    rules
        .suitability
        .get_mut("forest")
        .unwrap()
        .insert("food".to_owned(), 100);
    rules
        .suitability
        .get_mut("forest")
        .unwrap()
        .insert("crops".to_owned(), 100);
    assert_eq!(
        choose_terrain(
            &rules,
            method,
            &land,
            2000,
            &FarmlandQuality::of(&land).unwrap()
        )
        .as_deref(),
        Some("pasture")
    );
}

#[test]
fn field_room_refuses_1999_and_consumes_exactly_2000_fertility() {
    let rules = tiny_rules();
    let building = &rules.buildings[0];
    let mut remaining_sea = 0;
    let mut just_short = LandCounts {
        land_cells: BTreeMap::from([("pasture".to_owned(), 2)]),
        fertility_pm: BTreeMap::from([("pasture".to_owned(), 1999)]),
        fertile_cells: 2,
        fertile_cells_by_terrain: BTreeMap::new(),
        sea: 0,
        ..Default::default()
    };
    let refused = assign_building_levels(
        &rules,
        building,
        1,
        &mut just_short,
        &mut remaining_sea,
        &mut StartDemand::new(&rules, &[]).unwrap(),
        &FarmlandQuality::uniform(550),
    )
    .unwrap();
    assert_eq!(refused.method_levels, [0]);
    assert_eq!(just_short.fertility_pm["pasture"], 1999);

    let mut exact_room = LandCounts {
        land_cells: BTreeMap::from([("pasture".to_owned(), 2)]),
        fertility_pm: BTreeMap::from([("pasture".to_owned(), 2000)]),
        fertile_cells: 2,
        fertile_cells_by_terrain: BTreeMap::new(),
        sea: 0,
        ..Default::default()
    };
    let accepted = assign_building_levels(
        &rules,
        building,
        1,
        &mut exact_room,
        &mut remaining_sea,
        &mut StartDemand::new(&rules, &[]).unwrap(),
        &FarmlandQuality::uniform(550),
    )
    .unwrap();
    assert_eq!(accepted.method_levels, [1]);
    assert_eq!(exact_room.fertility_pm["pasture"], 0);
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "The witness compares the relevant coastal and inland fixtures together."
)]
fn coastal_methods_need_nearby_sea_but_one_sea_cell_allows_many_levels() {
    let mut rules = tiny_rules();
    rules.seasons.insert(
        "white_fish".to_owned(),
        vec![0, 0, 0, 0, 0, 0, 0, 0, 1000, 0, 0, 0],
    );
    rules.goods.push(Good {
        unmilled_kcal: 0,
        spoil_ppm: 0,
        category: "grain".to_owned(),
        learn_pm: 50,
        kcal: 0,
        protein_g: 0,
        vitamin_c_mg: 0,
        vitamin_a_ug: 0,
        iron_mg: 0,
        iodine_ug: 0,
        vitamin_d_ug: 0,
        calcium_mg: 0,

        id: "white_fish".to_owned(),
        tags: Vec::new(),
        supplies: BTreeMap::new(),
        unit: "pound".to_owned(),
        weight_g: 1,
        volume_ml: 1,
        stacked_outside: false,
        stack_spoil_ppm: None,
        clothing_person_days: 0,
        hunger_centi: 100,
        necessities_centi: 100,
        niceties_centi: 0,
        luxuries_centi: 0,
        base_price: 100,
        pop_limit_milli: 1000,
    });
    rules
        .diet_profiles
        .get_mut("peasant")
        .unwrap()
        .insert("food".to_owned(), 1000);
    let jobs = rules.buildings[0].methods[0].jobs.clone();
    rules.buildings[0].methods.push(Method {
        grows: false,
        jobs,
        made_by: BTreeMap::new(),
        producer: None,
        herding: None,
        herding_terrain: Vec::new(),
        herding_land_size: None,
        recipes: Vec::new(),
        input_quality_pm: BTreeMap::new(),
        gear_annual_milli: BTreeMap::new(),
        dug_by_the_day: None,
        fuel_after_homes: false,
        worker_tools_milli: 100,
        made_to_order: None,
        containers_per_output: BTreeMap::new(),
        id: "coastal".to_owned(),
        size_units: 5,
        resource: "sea".to_owned(),
        cells_per_level: None,
        annual_output: BTreeMap::from([("white_fish".to_owned(), 1000)]),
        suitability: "sea".to_owned(),
        score_share_pm: BTreeMap::from([("white_fish".to_owned(), 1000)]),
        serves: "food".to_owned(),
        byproducts: BTreeMap::new(),
        weight_byproducts: Vec::new(),
        apart: None,
    });
    let mut data = tiny_start_data();
    let defaults = data
        .defaults
        .get_mut("ringfort")
        .unwrap()
        .get_mut("1")
        .unwrap();
    // Enough people for three levels (CK-815).
    (defaults.farm_levels, defaults.peasants) = (3, 100);
    let (no_sea, _) = starting_state(
        &rules,
        &data,
        &[StartLocation {
            id: "inland".to_owned(),
            kind: "ringfort".to_owned(),
            size: 1,
            latitude_e4: 530_000,
            land: LandCounts {
                land_cells: BTreeMap::from([("pasture".to_owned(), 2)]),
                fertility_pm: BTreeMap::from([("pasture".to_owned(), 2000)]),
                fertile_cells: 2,
                fertile_cells_by_terrain: BTreeMap::new(),
                sea: 0,
                ..Default::default()
            },
        }],
        10,
    )
    .unwrap();
    assert_eq!(no_sea.places[0].buildings[0].method_levels[1], 0);
    let (state, report) = starting_state(
        &rules,
        &data,
        &[StartLocation {
            id: "coast".to_owned(),
            kind: "ringfort".to_owned(),
            size: 1,
            latitude_e4: 530_000,
            land: LandCounts {
                land_cells: BTreeMap::from([("pasture".to_owned(), 2)]),
                fertility_pm: BTreeMap::from([("pasture".to_owned(), 2000)]),
                fertile_cells: 2,
                fertile_cells_by_terrain: BTreeMap::new(),
                sea: 1,
                ..Default::default()
            },
        }],
        10,
    )
    .unwrap();
    assert!(
        report.is_empty(),
        "one sea cell must not cap coastal levels: {report:?}"
    );
    let farm = &state.places[0].buildings[0];
    // Field room is one level, farming first by method order; the fish and the crops both
    // feed the unmet food need, so the first level farms and the two after it fish.
    assert_eq!(
        farm.method_levels,
        [1, 2],
        "fishing levels are not capped by sea/4"
    );
    assert_eq!(farm.levels, 3);
}

#[test]
fn close_startup_methods_share_the_levels_by_need() {
    let mut rules = shipped_rules();
    let farm = rules.buildings.iter_mut().find(|b| b.id == "farm").unwrap();
    let mut second = farm.methods[0].clone();
    farm.methods[0].annual_output = BTreeMap::from([("cow_milk".to_owned(), 860)]);
    farm.methods[0].score_share_pm = BTreeMap::from([("cow_milk".to_owned(), 1000)]);
    second.id = "oat_alternative".to_owned();
    second.annual_output = BTreeMap::from([("oats".to_owned(), 369)]);
    second.score_share_pm = BTreeMap::from([("oats".to_owned(), 1000)]);
    farm.methods = vec![farm.methods[0].clone(), second];
    let pop = inland_pop(&rules, "peasant", 100, &[]);
    let mut land = LandCounts {
        land_cells: BTreeMap::from([("pasture".to_owned(), 12)]),
        fertility_pm: BTreeMap::from([("pasture".to_owned(), 12000)]),
        fertile_cells: 12,
        fertile_cells_by_terrain: BTreeMap::new(),
        sea: 0,
        ..Default::default()
    };
    let mut demand = StartDemand::new(&rules, &[pop]).unwrap();
    let result = assign_building_levels(
        &rules,
        &rules.buildings[0],
        6,
        &mut land,
        &mut 0,
        &mut demand,
        &FarmlandQuality::uniform(550),
    )
    .unwrap();
    // Both methods serve food with the same hands, and a level of oats gives the more of it (CK-660): it has all six levels.
    assert_eq!(result.method_levels, [0, 6]);
    assert_eq!(
        result.output,
        BTreeMap::from([("oats".to_owned(), 1548), ("straw".to_owned(), 3 * 448)])
    );
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "The fixture builds the monk and labourer rules the shared-land start needs."
)]
fn monastery_takes_shared_farming_land_before_the_farm() {
    let mut rules = tiny_rules();
    let farm_method = rules.buildings[0].methods[0].clone();
    rules.buildings.insert(
        1,
        BuildingType {
            spoil_pm: SpoilageModifiers::default(),
            build_methods: Vec::new(),
            look: LookCadence::Quarterly,
            jobs: Vec::new(),
            id: "monastery".to_owned(),
            church: false,
            herds: BTreeMap::new(),

            land_per_level: 2,

            penalty_pm: 500,

            labour_share_pm: 400,
            recruit_range_m: Some(100_000),
            market_capacity_ml_per_unit: 0,
            market_capacity_g_per_unit: 0,
            digs: false,
            methods: vec![farm_method],
        },
    );
    rules
        .footprint_m2_per_unit
        .insert("monastery".to_owned(), 800);
    rules
        .housing_milli_per_unit
        .insert("monastery".to_owned(), 2800);
    rules
        .housing_class
        .insert("monastery".to_owned(), "basic".to_owned());
    rules.pop_types.push(PopType {
        opening_credit_pm: Some([0, 1000]),
        id: "clergy".to_owned(),
        dependent_pm: 100,
        min_wage_pm: 0,
        births_pm_year: 0,
        worker_deaths_pm_year: 20,
        dependent_deaths_pm_year: 60,
        necessities_expectation_pm: 1000,
        niceties_expectation_pm: 0,
        luxuries_expectation_pm: 0,
        fuel_need_milli_day: 0,
        fuel_heat_micro_per_degree_day: 0,
        fuel_comfort_niceties_pm: 0,
        security_retinue_pm: 0,
    });
    add_empty_comfort_profile(&mut rules, "clergy");
    rules
        .starting_needs_pm
        .insert("clergy".to_owned(), [1000, 0, 0]);
    rules.diet_profiles.insert(
        "clergy".to_owned(),
        BTreeMap::from([("food".to_owned(), 1000)]),
    );
    rules.pop_types.push(PopType {
        opening_credit_pm: Some([0, 1000]),
        id: "labourer".to_owned(),
        dependent_pm: 400,
        min_wage_pm: 0,
        births_pm_year: 67,
        worker_deaths_pm_year: 20,
        dependent_deaths_pm_year: 60,
        necessities_expectation_pm: 1000,
        niceties_expectation_pm: 0,
        luxuries_expectation_pm: 0,
        fuel_need_milli_day: 0,
        fuel_heat_micro_per_degree_day: 0,
        fuel_comfort_niceties_pm: 0,
        security_retinue_pm: 0,
    });
    add_empty_comfort_profile(&mut rules, "labourer");
    rules
        .starting_needs_pm
        .insert("labourer".to_owned(), [1000, 0, 0]);
    rules.diet_profiles.insert(
        "labourer".to_owned(),
        BTreeMap::from([("food".to_owned(), 1000)]),
    );
    rules.peoples.cultures.push(fixture_culture("english"));
    let mut data = tiny_start_data();
    let defaults = data
        .defaults
        .get_mut("ringfort")
        .unwrap()
        .get_mut("1")
        .unwrap();
    defaults.monastery_levels = 1;
    defaults.farm_levels = 1;
    defaults.clergy = 10;
    let (state, report) = starting_state(
        &rules,
        &data,
        &[StartLocation {
            id: "fort".to_owned(),
            kind: "ringfort".to_owned(),
            size: 1,
            latitude_e4: 530_000,
            land: LandCounts {
                land_cells: BTreeMap::from([("pasture".to_owned(), 2)]),
                fertility_pm: BTreeMap::from([("pasture".to_owned(), 2000)]),
                fertile_cells: 2,
                fertile_cells_by_terrain: BTreeMap::new(),
                sea: 0,
                ..Default::default()
            },
        }],
        10,
    )
    .unwrap();
    assert_eq!(
        report,
        ["fort farm: cut levels 1 -> 0 (no method has enough land or sea)"]
    );
    assert_eq!(
        state.places[0]
            .buildings
            .iter()
            .map(|building| (building.kind.as_str(), building.levels))
            .collect::<Vec<_>>(),
        [("monastery", 1), ("farm", 0), ("storehouse", 1)]
    );
}

#[test]
fn storehouse_kinds_follow_remaining_production_volume_and_tie_order() {
    let mut rules = tiny_rules();
    for (id, volume_ml) in [("oats", 1000), ("ale", 500), ("cow_milk", 200)] {
        rules.goods.push(Good {
            unmilled_kcal: 0,
            spoil_ppm: 0,
            category: "grain".to_owned(),
            learn_pm: 50,
            kcal: 0,
            protein_g: 0,
            vitamin_c_mg: 0,
            vitamin_a_ug: 0,
            iron_mg: 0,
            iodine_ug: 0,
            vitamin_d_ug: 0,
            calcium_mg: 0,

            id: id.to_owned(),
            tags: Vec::new(),
            supplies: BTreeMap::new(),
            unit: "unit".to_owned(),
            weight_g: 1,
            volume_ml,
            stacked_outside: false,
            stack_spoil_ppm: None,
            clothing_person_days: 0,
            hunger_centi: 0,
            necessities_centi: 0,
            niceties_centi: 0,
            luxuries_centi: 0,
            base_price: 1,
            pop_limit_milli: 0,
        });
    }
    let production = BTreeMap::from([
        ("oats".to_owned(), 2),
        ("ale".to_owned(), 3),
        ("cow_milk".to_owned(), 1),
    ]);
    assert_eq!(storehouse_kinds(&rules, &production, 2), [1, 0, 1]);
    assert_eq!(storehouse_kinds(&rules, &BTreeMap::new(), 2), [2, 0, 0]);
}
