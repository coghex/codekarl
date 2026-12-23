//! Tests for water and extraction.

use super::*;

#[test]
fn shipped_water_methods_have_the_expected_footprints_and_crews() {
    let rules = shipped_rules();
    for building in rules
        .buildings
        .iter()
        .filter(|b| ["farm", "monastery", "demesne"].contains(&b.id.as_str()))
    {
        for (id, units, crew) in [
            ("sea_fishing", 2, 6),
            ("river_fishing", 1, 2),
            ("pond_fishing", 1, 2),
            ("shore_gathering", 1, 2),
            ("seabird_fowling", 1, 2),
        ] {
            let method = building.methods.iter().find(|m| m.id == id).unwrap();
            assert_eq!(method.size_units, units, "{} {id}", building.id);
            assert_eq!(method.jobs[0].places, crew, "{} {id}", building.id);
            assert!(!method.grows);
        }
        assert!(
            building
                .methods
                .iter()
                .all(|m| m.id != "coastal_subsistence" && m.id != "monastic_fishing")
        );
    }
}

#[test]
fn material_goods_and_extraction_methods_match_the_authored_contract() {
    let rules = shipped_rules();
    for (id, tags) in [
        ("clay", &["clay"][..]),
        ("stone", &["stone"][..]),
        ("quarry_stone", &["stone", "freestone"][..]),
        ("limestone", &["stone", "freestone", "lime_source"][..]),
        ("bog_ore", &["iron_ore"][..]),
        ("shells", &["lime_source"][..]),
    ] {
        let good = rules.goods.iter().find(|good| good.id == id).unwrap();
        assert_eq!(good.category, "building_materials");
        assert_eq!(
            good.tags.iter().map(String::as_str).collect::<Vec<_>>(),
            tags
        );
        assert!(
            rules.culture_goods["isles"]
                .known
                .iter()
                .any(|known| known == id)
        );
    }
    let farm = rules
        .buildings
        .iter()
        .find(|building| building.id == "farm")
        .unwrap();
    for (id, resource, cells, product, yearly) in [
        ("clay_digging", "clay", 2, "clay", 36_500),
        ("stone_gathering", "fieldstone", 4, "stone", 36_500),
        ("quarrying", "quality_stone", 2, "quarry_stone", 18_250),
        ("limestone_quarrying", "limestone", 2, "limestone", 29_200),
        ("bog_ore_digging", "iron_ore", 4, "bog_ore", 10_950),
    ] {
        let method = farm.methods.iter().find(|method| method.id == id).unwrap();
        assert_eq!(
            (
                method.resource.as_str(),
                method.cells_per_level,
                method.serves.as_str()
            ),
            (resource, Some(cells), "materials")
        );
        assert_eq!(method.annual_output[product], yearly);
        assert_eq!(method.annual_output["brushwood"], 35);
        assert_eq!(method.made_by[product], "peasant_labour");
        assert_eq!(method.made_by["brushwood"], "peasant_labour");
        assert_eq!(
            method.score_share_pm,
            BTreeMap::from([(product.to_owned(), 1000)])
        );
        assert_eq!((method.jobs[0].activity, method.jobs[0].places), (4, 10));
        assert!(!method.grows);
    }
    for building in rules
        .buildings
        .iter()
        .filter(|building| ["farm", "monastery", "demesne"].contains(&building.id.as_str()))
    {
        let method = building
            .methods
            .iter()
            .find(|method| method.id == "shore_gathering")
            .unwrap();
        assert_eq!(method.annual_output["shells"], 108);
        assert_eq!(method.made_by["shells"], method.made_by["shellfish"]);
        assert!(!method.score_share_pm.contains_key("shells"));
    }
}

#[test]
fn material_goods_have_their_authored_units_weights_and_prices() {
    let rules = shipped_rules();
    for (id, unit, weight, volume, price, limit) in [
        ("clay", "load", 100_000, 70_000, 3, 2000),
        ("stone", "load", 100_000, 50_000, 3, 2000),
        ("quarry_stone", "block", 100_000, 40_000, 6, 1000),
        ("limestone", "load", 100_000, 40_000, 4, 1000),
        ("bog_ore", "load", 50_000, 30_000, 11, 500),
        ("shells", "basket", 20_000, 25_000, 1, 500),
    ] {
        let good = rules.goods.iter().find(|good| good.id == id).unwrap();
        assert_eq!(
            (good.unit.as_str(), good.weight_g, good.volume_ml),
            (unit, weight, volume)
        );
        assert_eq!((good.base_price, good.pop_limit_milli), (price, limit));
        assert!(good.stacked_outside);
        assert_eq!(
            (
                good.kcal,
                good.necessities_centi,
                good.niceties_centi,
                good.luxuries_centi
            ),
            (0, 0, 0, 0)
        );
    }
}

#[test]
fn bog_ore_and_brushwood_pay_for_the_month_worked() {
    let rules = level_rules();
    let mut state = shipped_production_fixture(&rules);
    state.places[0].buildings.truncate(1);
    for pop in &mut state.places[0].pops {
        pop.employment.truncate(1);
    }
    let farm = rules
        .buildings
        .iter()
        .find(|building| building.id == "farm")
        .unwrap();
    let method = farm
        .methods
        .iter()
        .position(|method| method.id == "bog_ore_digging")
        .unwrap();
    farm_with(
        &rules,
        &mut state,
        vec![level(0, u32::try_from(method).unwrap(), None, 13)],
    );
    let ore = good_at(&rules, "bog_ore");
    let brushwood = good_at(&rules, "brushwood");
    let digging = &farm.methods[method];
    assert_eq!(
        digging.annual_output["bog_ore"] * u64::from(rules.seasons["bog_ore"][4]) / 1000,
        2_190
    );
    assert_eq!(
        digging.annual_output["brushwood"] * u64::from(rules.seasons["bog_ore"][4]) / 1000,
        7
    );
    stock_fixture_upkeep(&rules, &mut state.places[0].buildings[0]);
    prepare_test_people(&mut state.places[0]);
    rehydrate_market_prices(&rules, &mut state).unwrap();
    for month in [4, 5, 10] {
        let mut day_state = state.clone();
        let ledger = run_daily_economy(
            &rules,
            &mut day_state,
            Date {
                year: 768,
                month,
                day: 15,
                hour: 12,
            },
        )
        .unwrap();
        if month == 5 {
            assert!(ledger.produced[ore] > 0);
            assert!(day_state.places[0].buildings[0].production_carries[method][brushwood] > 0);
        } else {
            assert_eq!((ledger.produced[ore], ledger.produced[brushwood]), (0, 0));
        }
    }
}

#[test]
fn carried_bog_ore_scales_every_output_with_fractional_carry() {
    let rules = level_rules();
    let mut state = shipped_production_fixture(&rules);
    state.places[0].buildings.truncate(1);
    for pop in &mut state.places[0].pops {
        pop.employment.truncate(1);
    }
    let def = rules
        .buildings
        .iter()
        .find(|item| item.id == "farm")
        .unwrap();
    let method = def
        .methods
        .iter()
        .position(|item| item.id == "bog_ore_digging")
        .unwrap();
    farm_with(
        &rules,
        &mut state,
        vec![level(0, u32::try_from(method).unwrap(), None, 13)],
    );
    let ore = good_at(&rules, "bog_ore");
    let brushwood = good_at(&rules, "brushwood");
    stock_fixture_upkeep(&rules, &mut state.places[0].buildings[0]);
    prepare_test_people(&mut state.places[0]);
    rehydrate_market_prices(&rules, &mut state).unwrap();
    let run = |factor: u16| {
        let mut day = state.clone();
        day.places[0].buildings[0].level_records[0].ore_factor_pm = factor;
        let ledger = run_daily_economy(
            &rules,
            &mut day,
            Date {
                year: 768,
                month: 5,
                day: 15,
                hour: 12,
            },
        )
        .unwrap();
        let building = &day.places[0].buildings[0];
        check_production_carries(&rules, def, building, 1000, "fixture").unwrap();
        [ore, brushwood].map(|good| {
            u128::from(ledger.produced[good]) * daily_production::TICKS_PER_UNIT
                + building.production_carries[method][good]
        })
    };
    let full = run(1000);
    let scaled = run(766);
    for index in 0..2 {
        assert!(scaled[index] > 0);
        assert!(
            (scaled[index] * 1000).abs_diff(full[index] * 766) <= 1000,
            "daily tick floor"
        );
    }
}

#[test]
fn shore_gatherers_settle_the_expected_year_of_shells_and_food() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let state = shipped_production_fixture(&rules);
    for (kind, job) in [
        ("farm", "peasant_labour"),
        ("monastery", "gatherers"),
        ("demesne", "gatherers"),
    ] {
        assert_shore_year(&rules, &state, kind, job);
    }
    for def in &rules.buildings {
        for method in &def.methods {
            if method.id != "shore_gathering" {
                assert!(!method.annual_output.contains_key("shells"));
                assert!(!method.byproducts.contains_key("shells"));
                assert!(
                    method
                        .weight_byproducts
                        .iter()
                        .all(|byproduct| byproduct.good != "shells")
                );
                assert!(method.recipes.iter().all(|recipe| {
                    !recipe.outputs_milli.contains_key("shells")
                        && recipe
                            .physical_byproducts
                            .iter()
                            .all(|byproduct| byproduct.output_good != "shells")
                }));
            }
        }
    }
}

fn assert_shore_year(rules: &Rules, _state: &EconomyState, kind: &str, job: &str) {
    let def = rules.buildings.iter().find(|b| b.id == kind).unwrap();
    let shore = def
        .methods
        .iter()
        .find(|m| m.id == "shore_gathering")
        .unwrap();
    assert!(!shore.score_share_pm.contains_key("shells"));
    assert_eq!(
        shore
            .score_share_pm
            .values()
            .map(|v| u64::from(*v))
            .sum::<u64>(),
        1000
    );
    for (good, annual) in [("shellfish", 2400_u64), ("seaweed", 3000), ("shells", 108)] {
        assert_eq!(shore.annual_output[good], annual);
        assert_eq!(shore.made_by[good], job);
        let mut fractional = 0_u64;
        let mut whole = 0_u64;
        for (month, share) in rules.seasons[good].iter().copied().enumerate() {
            fractional += annual * u64::from(share);
            whole += fractional / 1000;
            fractional %= 1000;
            if good == "shells" && month == 11 {
                assert_eq!(annual * u64::from(share), 12_960);
            }
            if good == "shells" && month == 5 {
                assert_eq!(annual * u64::from(share), 4320);
            }
        }
        assert_eq!((whole, fractional), (annual, 0), "{kind} {good}");
    }
}

#[test]
fn every_seeded_shell_level_keeps_its_fish_draw_after_reload() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let mut state = shipped_production_fixture(&rules);
    let method = rules
        .buildings
        .iter()
        .find(|def| def.id == "farm")
        .unwrap()
        .methods
        .iter()
        .position(|item| item.id == "shore_gathering")
        .unwrap();
    let method = u32::try_from(method).unwrap();
    farm_with(
        &rules,
        &mut state,
        (0..3).map(|n| level(n, method, None, 13)).collect(),
    );
    let replay = EconomyState::from_bytes(&state.to_bytes().unwrap()).unwrap();
    for record in &replay.places[0].buildings[0].level_records {
        for month in 1..=12 {
            let days = u64::from(days_in_month(768, month).unwrap());
            let fish = fixtures::daily_water_factor_sum(
                1,
                "test",
                0,
                record.number,
                768,
                month,
                days,
                "shellfish",
                300,
                200,
                0,
            );
            let shells = fixtures::daily_water_factor_sum(
                1,
                "test",
                0,
                record.number,
                768,
                month,
                days,
                "shells",
                300,
                200,
                0,
            );
            assert_eq!(
                shells, fish,
                "level {}, month {month} after reload",
                record.number
            );
        }
    }
}

#[test]
fn water_conditions_round_trip_and_invalid_roughness_and_ponds_are_refused() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let mut state = shipped_production_fixture(&rules);
    state.waters.seed = 921;
    state.places[0].waters.oily_share_pm = 420;
    state.places[0].waters.abundance_pm = 1450;
    let bytes = state.to_bytes().unwrap();
    let loaded = EconomyState::from_bytes(&bytes).unwrap();
    assert_eq!(loaded.to_bytes().unwrap(), bytes);
    assert_eq!(loaded.waters, state.waters);
    assert_eq!(loaded.places[0].waters, state.places[0].waters);
    let lands = BTreeMap::from([(
        "fixture".into(),
        LandCounts {
            sea: 1,
            ..LandCounts::default()
        },
    )]);
    state.places[0].waters.rough_pm[0] = 901;
    assert!(
        validate_water_access(&rules, &lands, &state)
            .unwrap_err()
            .contains("water conditions")
    );
    state.places[0].waters.rough_pm[0] = 900;
    let farm = rules.buildings.iter().find(|b| b.id == "farm").unwrap();
    let pond = farm
        .methods
        .iter()
        .position(|m| m.id == "pond_fishing")
        .unwrap();
    state.places[0].buildings[0].level_records[0].method = u32::try_from(pond).unwrap();
    assert!(
        validate_water_access(&rules, &lands, &state)
            .unwrap_err()
            .contains("pond_fishing")
    );
}

#[test]
fn water_access_is_an_unallocated_gate_for_each_method() {
    let lake = LandCounts {
        lake: 1,
        ..LandCounts::default()
    };
    assert!(water_access(&lake, "river_fishing"));
    assert!(!water_access(&lake, "sea_fishing"));
    assert!(!water_access(&lake, "seabird_fowling"));
    let coast = LandCounts {
        sea: 1,
        shore: 1,
        ..LandCounts::default()
    };
    assert!(water_access(&coast, "sea_fishing"));
    assert!(water_access(&coast, "shore_gathering"));
    assert!(!water_access(&coast, "seabird_fowling"));
    assert!(!water_access(&coast, "pond_fishing"));
    let island = LandCounts {
        marine_island: true,
        ..coast
    };
    assert!(water_access(&island, "seabird_fowling"));
    assert!(water_access(
        &LandCounts {
            river: true,
            ..LandCounts::default()
        },
        "river_fishing"
    ));
}

#[test]
fn shipped_water_goods_match_the_approved_units_and_values() {
    let rules = shipped_rules();
    // CK-518 r27 §4.1 changes the five preserved fish entries to fresh.
    let expected = [
        (
            "white_fish",
            "pound fresh",
            450,
            1000,
            370,
            80,
            20,
            8,
            30_000,
        ),
        (
            "oily_fish",
            "pound fresh",
            450,
            800,
            720,
            63,
            20,
            18,
            30_000,
        ),
        ("salmon", "pound fresh", 450, 800, 640, 66, 40, 39, 20_000),
        ("eels", "pound fresh", 450, 800, 830, 46, 30, 19, 20_000),
        (
            "freshwater_fish",
            "pound fresh",
            450,
            1000,
            450,
            89,
            20,
            8,
            20_000,
        ),
        (
            "shellfish",
            "pound shelled",
            450,
            600,
            390,
            54,
            10,
            10,
            10_000,
        ),
        ("seaweed", "pound dried", 450, 2000, 1000, 90, 10, 5, 10_000),
        ("bird_game", "bird", 1000, 3000, 1000, 120, 20, 20, 5_000),
        ("seabird_eggs", "egg", 80, 120, 125, 10, 2, 2, 50_000),
        ("feathers", "pound", 450, 10_000, 0, 0, 50, 40, 5_000),
    ];
    for (id, unit, weight, volume, kcal, protein, niceties, price, limit) in expected {
        let good = rules
            .goods
            .iter()
            .find(|good| good.id == id)
            .unwrap_or_else(|| panic!("missing {id}"));
        assert_eq!(
            (
                &*good.unit,
                good.weight_g,
                good.volume_ml,
                good.kcal,
                good.protein_g,
                good.niceties_centi,
                good.base_price,
                good.pop_limit_milli
            ),
            (unit, weight, volume, kcal, protein, niceties, price, limit),
            "{id}"
        );
        assert_eq!(
            good.tags.iter().any(|tag| tag == "food"),
            id != "feathers",
            "{id}"
        );
    }
    assert!(
        rules
            .goods
            .iter()
            .all(|good| good.id != "fish" && good.id != "seabirds")
    );
    assert_eq!(
        rules
            .goods
            .iter()
            .find(|good| good.id == "mead")
            .unwrap()
            .base_price,
        450
    );
}

#[test]
fn new_water_foods_supply_ck458_nutrients() {
    let rules = shipped_rules();
    // CK-518 r27 §4.1 scales nutrients with the new fresh-food kcal.
    for (id, vitamin_a, iron, iodine, vitamin_d, calcium) in [
        ("white_fish", 8, 3, 378, 4, 205),
        ("oily_fish", 105, 4, 98, 53, 247),
        ("salmon", 140, 2, 105, 39, 47),
        ("eels", 2490, 1, 33, 58, 50),
        ("freshwater_fish", 17, 3, 8, 8, 1489),
        ("shellfish", 230, 30, 630, 0, 140),
        ("seaweed", 1360, 150, 32000, 0, 1130),
        ("bird_game", 250, 25, 100, 2, 50),
        ("seabird_eggs", 130, 2, 40, 2, 45),
    ] {
        let good = rules.goods.iter().find(|good| good.id == id).unwrap();
        assert_eq!(
            (
                good.vitamin_a_ug,
                good.iron_mg,
                good.iodine_ug,
                good.vitamin_d_ug,
                good.calcium_mg
            ),
            (vitamin_a, iron, iodine, vitamin_d, calcium),
            "{id}"
        );
    }
}

#[test]
fn fishing_methods_carry_their_annual_crew_gear() {
    let rules = shipped_rules();
    for building in rules
        .buildings
        .iter()
        .filter(|building| ["farm", "demesne", "monastery"].contains(&building.id.as_str()))
    {
        for (id, tools, cordage) in [("sea_fishing", 3000, 20_000), ("river_fishing", 2000, 5000)] {
            let method = building
                .methods
                .iter()
                .find(|method| method.id == id)
                .unwrap();
            assert_eq!(
                method.gear_annual_milli,
                BTreeMap::from([("tools".into(), tools), ("cordage".into(), cordage)])
            );
        }
        for id in ["shore_gathering", "seabird_fowling"] {
            let method = building
                .methods
                .iter()
                .find(|method| method.id == id)
                .unwrap();
            assert!(method.gear_annual_milli.is_empty());
        }
    }
}
