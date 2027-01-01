//! Brushwood, driftwood and shore gathering tests.

use super::*;

/// The three goods, their classes and their categories (CK-495 section 1): brushwood is of the raw-wood class and the fuel class and
/// in the fuel category, and supplies fuel only; hardwood stays in `wood` and is also in `roundwood`, which brushwood is not; straw and
/// hewn timber are in the new `building materials` category; every culture knows all three.
#[test]
fn the_new_goods_have_their_classes_and_categories() {
    let rules = shipped();
    let good = |id: &str| &rules.goods[good_at(&rules, id)];
    let (brushwood, hardwood, straw, timber) = (
        good("brushwood"),
        good("hardwood"),
        good("straw"),
        good("hewn_timber_hard"),
    );
    assert_eq!(brushwood.tags, ["wood", "fuel"]);
    assert_eq!(brushwood.category, "fuel");
    assert_eq!(
        brushwood.category_supplied("fuel", 4),
        1000,
        "four faggots are a load's worth of a quarter each"
    );
    assert_eq!(
        brushwood.category_supplied("wood", 100),
        0,
        "brushwood is raw wood but supplies none of the wood a vehicle's inputs read"
    );
    assert_eq!(
        hardwood.tags,
        ["wood", "fuel", "roundwood", "container", "handle"]
    );
    assert_eq!(hardwood.category, "fuel");
    assert_eq!(hardwood.category_supplied("wood", 1), 1000);
    assert!(!brushwood.tags.iter().any(|tag| tag == "roundwood"));
    assert_eq!(
        (straw.category.as_str(), &straw.tags[..]),
        (
            "building_materials",
            &["straw", "animal_feed"].map(str::to_owned)[..]
        )
    );
    assert_eq!(
        (timber.category.as_str(), &timber.tags[..]),
        ("building_materials", &["timber".to_owned()][..])
    );
    assert!(
        rules
            .categories
            .iter()
            .any(|category| category.id == "building_materials" && category.parent.is_none())
    );
    for (id, unit, weight, volume, price, cap) in [
        ("straw", "truss", 25_000, 250_000, 3, 4_000),
        ("brushwood", "faggot", 15_000, 100_000, 2, 20_000),
        ("hewn_timber_hard", "beam", 70_000, 100_000, 40, 2_000),
    ] {
        let item = good(id);
        assert_eq!(
            (
                item.unit.as_str(),
                item.weight_g,
                item.volume_ml,
                item.base_price,
                item.pop_limit_milli
            ),
            (unit, weight, volume, price, cap),
            "{id}"
        );
        assert!(item.stacked_outside, "{id} is stacked outside");
    }
    assert_eq!(
        rules.seasons["brushwood"], rules.seasons["hardwood"],
        "brushwood follows the hardwood season"
    );
    // Every culture knows all three at the start (CK-462).
    assert!(!rules.culture_goods.is_empty());
    for (culture, defaults) in &rules.culture_goods {
        for id in ["straw", "brushwood", "hewn_timber_hard"] {
            assert!(
                defaults.known.iter().any(|known| known == id),
                "the culture {culture} knows {id}"
            );
        }
    }
}

/// Brushwood is a fixed by-product of the methods that work land or shore (CK-495 section 3): 3,000 faggots a year a level from
/// woodcutting, 270 from the farming methods, 70 of driftwood from shore gathering, 35 from turf cutting, and none from herding, the
/// fisheries or the processors. CK-496's five material methods also make 35 faggots in their own season.
#[test]
fn brushwood_is_made_by_the_methods_of_land_and_shore_and_by_no_other() {
    let rules = shipped();
    for building in &rules.buildings {
        for method in &building.methods {
            let pit = [
                "clay_digging",
                "stone_gathering",
                "quarrying",
                "limestone_quarrying",
                "bog_ore_digging",
            ]
            .contains(&method.id.as_str());
            assert_eq!(
                method.annual_output.get("brushwood").copied(),
                pit.then_some(35),
                "{}.{}",
                building.id,
                method.id
            );
            let expected = match method.id.as_str() {
                "woodcutting" => Some(3000),
                "mixed_farming" | "monastic_farming" | "nunnery_farming" | "demesne_farming" => {
                    Some(270)
                }
                "shore_gathering" => Some(70),
                "turf_cutting" => Some(35),
                _ => None,
            };
            assert_eq!(
                method.byproducts.get("brushwood").copied(),
                expected,
                "{}.{}",
                building.id,
                method.id
            );
            // A method that names who makes each of its goods names who makes its faggots too, and never a manager.
            if expected.is_some() && !method.made_by.is_empty() {
                let job = method.made_by.get("brushwood").unwrap_or_else(|| {
                    panic!("{}.{} names no brushwood job", building.id, method.id)
                });
                assert!(
                    method
                        .jobs
                        .iter()
                        .any(|item| item.id == *job && !item.manager),
                    "{}.{}",
                    building.id,
                    method.id
                );
            }
            if method.herding.is_some() || !method.recipes.is_empty() && building.id != "wright" {
                assert!(
                    method.byproducts.is_empty(),
                    "{} makes no by-product",
                    method.id
                );
            }
        }
    }
}

/// The camp and farm keep their annual brushwood rates and the farm produces only in the cutting season.
#[test]
fn a_woodcutting_level_makes_3000_faggots_in_the_cutting_months_and_a_farm_level_270() {
    let rules = shipped();
    let camp = rules
        .buildings
        .iter()
        .find(|b| b.id == "lumber_camp")
        .unwrap();
    let farm = rules.buildings.iter().find(|b| b.id == "farm").unwrap();
    let cutting = camp.methods.iter().find(|m| m.id == "woodcutting").unwrap();
    assert_eq!(cutting.byproducts["brushwood"], 3000);
    assert_eq!(farm.methods[0].byproducts["brushwood"], 270);
    assert_eq!(
        rules.seasons["brushwood"],
        vec![250, 250, 0, 0, 0, 0, 0, 0, 0, 0, 250, 250]
    );
    let mut state = production_fixture(&rules);
    state.places[0].buildings.truncate(1);
    for pop in &mut state.places[0].pops {
        pop.employment.truncate(1);
    }
    tests::prepare_test_people(&mut state.places[0]);
    rehydrate_market_prices(&rules, &mut state).unwrap();
    let brushwood = good_at(&rules, "brushwood");
    for (month, expected) in [(12, 2), (6, 0)] {
        let mut fixture = state.clone();
        let day = run_daily_economy(
            &rules,
            &mut fixture,
            Date {
                year: 768,
                month,
                day: 15,
                hour: 12,
            },
        )
        .unwrap();
        assert_eq!(day.produced[brushwood], expected, "month {month}");
    }
}

/// Brushwood is a fuel like the others (CK-495 section 1.2): the cheapest per unit of fuel at base prices (8 for a thousand units, against
/// peat's 8.57, hardwood's and manure's 10 and tallow's 1,364), counted and spared by the accepted fuel rules, and no part of the `wood` category a vehicle's inputs
/// read. A pop whose fuel is held in hardwood alone may hold no brushwood: nothing asks it to.
#[test]
fn brushwood_is_burnt_and_spared_with_the_other_fuels_and_builds_no_cart() {
    let rules = shipped();
    let prices: Vec<u64> = rules
        .goods
        .iter()
        .map(|good| good.base_price * 1000)
        .collect();
    let (brushwood, peat, hardwood, manure, tallow) = (
        good_at(&rules, "brushwood"),
        good_at(&rules, "peat"),
        good_at(&rules, "hardwood"),
        good_at(&rules, "manure"),
        good_at(&rules, "tallow"),
    );
    assert_eq!(
        fuel::fuel_ranking(&rules, &prices, false).unwrap(),
        [brushwood, peat, hardwood, manure, tallow],
        "the cheapest fuel per unit of heat first"
    );
    let mut stock = vec![0; rules.goods.len()];
    stock[hardwood] = 2;
    stock[brushwood] = 8;
    assert_eq!(
        fuel::fuel_holding(&rules, &stock, 0).unwrap(),
        2 * 1000 + 8 * 250,
        "a faggot is a quarter of a load of fuel"
    );
    // Held above a target of 3,000, the dearest is spared first: the hardwood load that lifts the holding clear of the target, and no
    // faggot while the holding stands at the target.
    let spare = fuel::fuel_spare(&rules, &stock, 0, 3000, &prices).unwrap();
    assert_eq!((spare[hardwood], spare[peat], spare[brushwood]), (1, 0, 0));
    // The pop that holds hardwood alone and enough of it has no want of brushwood.
    let mut hardwood_only = vec![0; rules.goods.len()];
    hardwood_only[hardwood] = 5;
    assert!(fuel::fuel_holding(&rules, &hardwood_only, 0).unwrap() >= 3000);
    let spare = fuel::fuel_spare(&rules, &hardwood_only, 0, 3000, &prices).unwrap();
    assert_eq!((spare[hardwood], spare[brushwood]), (2, 0));
    // Carts are never built of brushwood: hardwood alone supplies the `wood` category.
    let suppliers: Vec<&str> = rules
        .goods
        .iter()
        .filter(|good| good.category_supplied("wood", 1) > 0)
        .map(|good| good.id.as_str())
        .collect();
    assert_eq!(suppliers, ["hardwood"]);
}

/// Brushwood is made by the work of the method that yields it (review 1 of CK-495): a monastery's farming level makes its faggots with
/// its field hands whatever the fishermen of its fishery do, and a fishery nobody works makes none; a fully staffed fishery makes its own.
#[test]
fn a_methods_brushwood_is_staffed_by_the_methods_own_job_and_an_unstaffed_method_makes_none() {
    let (mut rules, mut state) = two_method_staffing_fixture(1000);
    let monastery = rules
        .buildings
        .iter_mut()
        .find(|building| building.id == "monastery")
        .unwrap();
    // The shipped data names each method's producing job for its brushwood, as the fixture has done for its grain and its fish.
    monastery.methods[0]
        .made_by
        .insert("brushwood".into(), "field_hands".into());
    monastery.methods[1]
        .made_by
        .insert("brushwood".into(), "fishermen".into());
    assert_eq!(monastery.methods[0].byproducts["brushwood"], 270);
    // The fixture's second method is a plain fishery with the job of its own; it makes 70 faggots a year for the case.
    monastery.methods[1].byproducts = BTreeMap::from([("brushwood".to_owned(), 70)]);
    let brushwood = good_at(&rules, "brushwood");
    let run = |mut day: EconomyState| {
        tests::prepare_test_people(&mut day.places[0]);
        rehydrate_market_prices(&rules, &mut day).unwrap();
        let ledger = run_daily_economy(
            &rules,
            &mut day,
            Date {
                year: 768,
                month: 1,
                day: 15,
                hour: 12,
            },
        )
        .unwrap();
        let carry = &day.places[0].buildings[1].production_carries;
        (
            ledger.produced[brushwood],
            carry[0][brushwood],
            carry[1][brushwood],
        )
    };
    let field_only = run(state.clone());
    set_monastery_staffing(&mut state, 0, 7, 0, 10);
    let both = run(state);
    assert!(field_only.0 > 0);
    assert_eq!(
        field_only.1, both.1,
        "fishing staff do not change farming's carry"
    );
    assert_eq!(field_only.2, 0, "unstaffed fishery makes none");
    assert!(
        both.2 > 0,
        "staffed fishery accrues its own fractional faggots"
    );
}

/// Driftwood (spec r7): a shore-gathering level makes 70 faggots a year at the farm, the monastery and the demesne alike, in the
/// brushwood season only, and as a water method its catch follows brushwood's own draw. With the water spreads at zero a level makes
/// exactly 70 over its year, in the four catch months of the season (paid the month after), 17 and 18 in turn; no sea fishing level
/// makes any.
#[test]
fn a_shore_gathering_level_makes_70_faggots_of_driftwood_a_year_and_a_fishery_none() {
    let rules = shipped();
    for (building, job) in [
        ("farm", "peasant_labour"),
        ("monastery", "gatherers"),
        ("demesne", "gatherers"),
    ] {
        let definition = rules.buildings.iter().find(|b| b.id == building).unwrap();
        let shore = definition
            .methods
            .iter()
            .find(|method| method.id == "shore_gathering")
            .unwrap();
        assert_eq!(shore.byproducts["brushwood"], 70, "{building}");
        assert_eq!(shore.made_by["brushwood"], job, "{building}");
        let sea = definition
            .methods
            .iter()
            .find(|method| method.id == "sea_fishing")
            .unwrap();
        assert!(
            sea.byproducts.is_empty(),
            "{building}: no driftwood from fishing"
        );
    }
    let farm = rules.buildings.iter().find(|b| b.id == "farm").unwrap();
    let shore = farm
        .methods
        .iter()
        .position(|method| method.id == "shore_gathering")
        .unwrap();
    let mut state = production_fixture(&rules);
    let records = vec![level(
        0,
        u32::try_from(shore).unwrap(),
        None,
        MATURE_PAYDAYS,
    )];
    farm_with(&rules, &mut state, records);
    let building = &mut state.places[0].buildings[0];
    let (hardwood, hemp, brushwood) = (
        good_at(&rules, "hardwood"),
        good_at(&rules, "hemp"),
        good_at(&rules, "brushwood"),
    );
    building.stock[hardwood] = 10_000;
    building.stock[hemp] = 10_000;
    state.places[0].buildings.truncate(1);
    for pop in &mut state.places[0].pops {
        pop.employment.truncate(1);
    }
    tests::prepare_test_people(&mut state.places[0]);
    rehydrate_market_prices(&rules, &mut state).unwrap();
    assert_eq!(
        rules.seasons["brushwood"]
            .iter()
            .map(|&value| u64::from(value))
            .sum::<u64>(),
        1000
    );
    for (month, in_season) in [(12, true), (6, false)] {
        let mut fixture = state.clone();
        let ledger = run_daily_economy(
            &rules,
            &mut fixture,
            Date {
                year: 768,
                month,
                day: 15,
                hour: 12,
            },
        )
        .unwrap();
        let ticks = u128::from(ledger.produced[brushwood]) * daily_production::TICKS_PER_UNIT
            + fixture.places[0].buildings[0].production_carries[shore][brushwood];
        assert_eq!(ticks > 0, in_season, "month {month}");
    }
}

/// Driftwood draws with its own good key (review 5 of CK-495): with the shipped spreads a shore level's faggots follow `brushwood`'s
/// daily factors, not shellfish's. The two goods share an annual of 70 million and the same season, so a day's catches follow the
/// ratio of their draws. The selected seed makes the two keys differ by at least a tenth.
#[test]
fn driftwood_follows_brushwoods_own_water_draw_not_shellfishs() {
    let mut rules = shipped();
    let season = rules.seasons["brushwood"].clone();
    rules.seasons.insert("shellfish".to_owned(), season);
    let farm = rules.buildings.iter_mut().find(|b| b.id == "farm").unwrap();
    let shore = farm
        .methods
        .iter()
        .position(|method| method.id == "shore_gathering")
        .unwrap();
    farm.methods[shore].byproducts = BTreeMap::from([("brushwood".to_owned(), 70_000_000)]);
    farm.methods[shore].annual_output = BTreeMap::from([("shellfish".to_owned(), 70_000_000)]);
    farm.methods[shore].score_share_pm = BTreeMap::from([("shellfish".to_owned(), 1000)]);
    farm.methods[shore].made_by = BTreeMap::from([
        ("shellfish".to_owned(), "peasant_labour".to_owned()),
        ("brushwood".to_owned(), "peasant_labour".to_owned()),
    ]);
    let (hardwood, hemp, brushwood, shellfish) = (
        good_at(&rules, "hardwood"),
        good_at(&rules, "hemp"),
        good_at(&rules, "brushwood"),
        good_at(&rules, "shellfish"),
    );
    let (sigma, good_sigma) = water::spreads("shore_gathering").unwrap();
    let date = Date {
        year: 768,
        month: 12,
        day: 15,
        hour: 12,
    };
    let sums = |seed: u64| {
        let draw = |good: &str| {
            daily_production::catch_factor(seed, "fixture", 0, 0, date, good, sigma, good_sigma, 0)
        };
        (draw("brushwood"), draw("shellfish"))
    };
    let seed = (1..200_u64)
        .find(|seed| {
            let (b, s) = sums(*seed);
            b.abs_diff(s) * 10 > b.max(s)
        })
        .expect("a seed whose two keys differ by a tenth");
    let (b, s) = sums(seed);
    let mut state = production_fixture(&rules);
    state.waters.seed = seed;
    farm_with(
        &rules,
        &mut state,
        vec![level(
            0,
            u32::try_from(shore).unwrap(),
            None,
            MATURE_PAYDAYS,
        )],
    );
    state.places[0].buildings[0].stock[hardwood] = 10_000;
    state.places[0].buildings[0].stock[hemp] = 10_000;
    state.places[0].buildings.truncate(1);
    for pop in &mut state.places[0].pops {
        pop.employment.truncate(1);
    }
    tests::prepare_test_people(&mut state.places[0]);
    rehydrate_market_prices(&rules, &mut state).unwrap();
    let day = run_daily_economy(&rules, &mut state, date).unwrap();
    let (made_b, made_s) = (day.produced[brushwood], day.produced[shellfish]);
    assert!(made_b > 100_000 && made_s > 100_000, "{made_b} {made_s}");
    // made_b / made_s = b / s to within the whole-unit rounding of two numbers over one hundred thousand.
    let left = u128::from(made_b) * s;
    let right = u128::from(made_s) * b;
    assert!(
        left.abs_diff(right) * 100_000 < left.max(right),
        "brushwood {made_b} shellfish {made_s} against sums {b} {s}"
    );
    assert_ne!(made_b, made_s, "the keys draw differently for seed {seed}");
}

#[test]
fn each_shore_house_keeps_annual_rates_and_produces_a_daily_catch() {
    let rules = shipped();
    let date = Date {
        year: 768,
        month: 7,
        day: 15,
        hour: 12,
    };
    for (kind, job) in [
        ("farm", "peasant_labour"),
        ("monastery", "gatherers"),
        ("demesne", "gatherers"),
    ] {
        let mut state = shore_house_fixture(&rules, kind, job);
        let definition = rules.buildings.iter().find(|b| b.id == kind).unwrap();
        let method = definition
            .methods
            .iter()
            .position(|m| m.id == "shore_gathering")
            .unwrap();
        let shore = &definition.methods[method];
        let goods = [("shellfish", 2400_u64), ("seaweed", 3000), ("shells", 108)];
        for (good, annual) in goods {
            assert_eq!(shore.annual_output[good], annual);
            assert_eq!(
                rules.seasons[good]
                    .iter()
                    .map(|&share| u64::from(share))
                    .sum::<u64>(),
                1000
            );
        }
        tests::prepare_test_people(&mut state.places[0]);
        rehydrate_market_prices(&rules, &mut state).unwrap();
        let seed = state.waters.seed;
        let ledger = run_daily_economy(&rules, &mut state, date).unwrap();
        for (good, annual) in goods {
            let index = good_at(&rules, good);
            let factor =
                daily_production::catch_factor(seed, "fixture", 0, 0, date, good, 300, 200, 0);
            let ticks = u128::from(annual)
                * u128::from(rules.seasons[good][6])
                * factor
                * daily_production::TICKS_PER_UNIT
                / (1000 * 31 * 1_000_000_000);
            assert_eq!(
                u128::from(ledger.produced[index]) * daily_production::TICKS_PER_UNIT
                    + state.places[0].buildings[0].production_carries[method][index],
                ticks,
                "{kind} {good}"
            );
        }
    }
}

fn shore_house_fixture(rules: &Rules, kind: &str, job: &str) -> EconomyState {
    let mut state = shipped_production_fixture(rules);
    let def = rules.buildings.iter().find(|item| item.id == kind).unwrap();
    let method = def
        .methods
        .iter()
        .position(|item| item.id == "shore_gathering")
        .unwrap();
    let place = &mut state.places[0];
    place.buildings.truncate(1);
    for pop in &mut place.pops {
        pop.employment.truncate(1);
        pop.employment[0] = Employment::default();
    }
    let building = &mut place.buildings[0];
    building.kind = kind.to_owned();
    building.levels = 1;
    building.units = def.methods[method].size_units;
    building.level_records = vec![level(
        0,
        u32::try_from(method).unwrap(),
        None,
        MATURE_PAYDAYS,
    )]
    .into();
    building.method_levels = vec![0; def.methods.len()];
    building.method_levels[method] = 1;
    building.production_carries = vec![vec![0; rules.goods.len()]; def.methods.len()];
    (building.method_suitability, building.herd_grazing_sums) =
        derive_level_sums(rules, def, &building.level_records).unwrap();
    building.employment.fill(Employment::default());
    let workers = u64::from(
        def.methods[method]
            .jobs
            .iter()
            .find(|entry| entry.id == job)
            .unwrap()
            .places,
    );
    let pop = if kind == "farm" { 0 } else { 2 };
    building.employment[pop] = Employment {
        sex_jobs: BTreeMap::new(),
        jobs: BTreeMap::from([(job.to_owned(), workers)]),
        workers,
        labour: BTreeMap::new(),
    };
    place.pops[pop].employment[0] = building.employment[pop].clone();
    stock_fixture_upkeep(rules, building);
    state
}
