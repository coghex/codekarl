//! Tests for level look.

use super::*;

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "The complete fixture pins the score, residual fuel demand and unchanged state together."
)]
fn march_look_uses_the_exact_unpaid_and_slow_start_costs_without_mutating_state() {
    let mut rules = level_rules();
    rules.fertility_reference_pm = 1000;
    rules
        .seasons
        .insert("grain".into(), vec![0, 0, 0, 0, 0, 0, 0, 0, 1000, 0, 0, 0]);
    rules.seasons.insert(
        "hardwood".into(),
        vec![250, 250, 0, 0, 0, 0, 0, 0, 0, 0, 250, 250],
    );
    // Keep this cost-accounting fixture's harvest positions within the corrected look window.
    rules.seasons.get_mut("hardwood").unwrap().rotate_left(1);
    let def = rules.buildings.iter_mut().find(|b| b.id == "farm").unwrap();
    def.herds.clear();
    def.methods.truncate(4);
    def.methods[0].annual_output = BTreeMap::from([("oats".into(), 100)]);
    def.methods[2].grows = true;
    def.methods[2].annual_output = BTreeMap::from([("hardwood".into(), 600)]);
    // Isolate the historical look from tool pricing with a distinct free fixture input.
    let hemp = good_at(&rules, "hemp");
    rules.goods[hemp].tags.push("tools".into());
    rules.goods[hemp].supplies.insert("tools".into(), 1000);
    let mut state = shipped_production_fixture(&rules);
    farm_with(&rules, &mut state, vec![level(0, 0, Some("pasture"), 13)]);
    stock_fixture_upkeep(&rules, &mut state.places[0].buildings[0]);
    let place = &mut state.places[0];
    place.buildings.truncate(1);
    place.buildings[0].herds.fill(0);
    place.buildings[0].level_records[0]
        .unpaid_work
        .insert("oats".into(), bigint::Big::new(50 * 144_000));
    for pop in &mut place.pops {
        pop.workers = 0;
        pop.dependents = 0;
    }
    let land = LandCounts {
        land_cells: BTreeMap::from([("pasture".into(), 10), ("forest".into(), 4)]),
        fertility_pm: BTreeMap::from([("pasture".into(), 10_000)]),
        fertile_cells: 10,
        fertile_cells_by_terrain: BTreeMap::from([("pasture".into(), 10)]),
        sea: 0,
        ..Default::default()
    };
    let mut prices = vec![1; rules.goods.len()];
    prices[hemp] = 0;
    let jobs = BTreeMap::from([("oats".into(), 1000), ("hardwood".into(), 1000)]);
    let before = state.to_bytes().unwrap();
    let first =
        switching::look_with_test_offers(&rules, &state.places[0], &land, 0, 3, &prices, &jobs)
            .unwrap();
    let second =
        switching::look_with_test_offers(&rules, &state.places[0], &land, 0, 3, &prices, &jobs)
            .unwrap();
    assert_eq!(first, second);
    assert_eq!(state.to_bytes().unwrap(), before);
    let item = first.moves.iter().find(|m| m.method == 2).unwrap();
    let fraction = |n| (bigint::Big::new(n), bigint::Big::new(1));
    assert_eq!(
        (
            item.staying.numerator.clone(),
            item.staying.denominator.clone()
        ),
        (bigint::Big::new(100), bigint::Big::new(1))
    );
    assert_eq!(
        (
            item.switching.numerator.clone(),
            item.switching.denominator.clone()
        ),
        fraction(600)
    );
    assert_eq!(
        (
            item.unpaid.numerator.clone(),
            item.unpaid.denominator.clone()
        ),
        fraction(50)
    );
    assert_eq!(
        (
            item.slow_start.numerator.clone(),
            item.slow_start.denominator.clone()
        ),
        fraction(175)
    );
    assert_eq!(
        (
            item.surplus.magnitude.numerator.clone(),
            item.surplus.magnitude.denominator.clone()
        ),
        fraction(255)
    );
    assert!(!item.surplus.negative);
    assert_eq!(first.answer.map(|i| first.moves[i].method), Some(2));
    for (month, wood, account, slow_num, slow_den, loss_num, loss_den) in [
        (8, 400, 13_200_000, 850, 3, 95, 1),
        (10, 400, 1_200_000, 350, 1, 235, 3),
        (8, 600, 13_200_000, 425, 1, 110, 3),
    ] {
        let mut case_rules = rules.clone();
        case_rules
            .buildings
            .iter_mut()
            .find(|b| b.id == "farm")
            .unwrap()
            .methods[2]
            .annual_output
            .insert("hardwood".into(), wood);
        let mut case_state = state.clone();
        case_state.places[0].buildings[0].level_records[0]
            .unpaid_work
            .insert("oats".into(), bigint::Big::new(account));
        let result = switching::look_with_test_offers(
            &case_rules,
            &case_state.places[0],
            &land,
            0,
            month,
            &prices,
            &jobs,
        )
        .unwrap();
        let item = result.moves.iter().find(|m| m.method == 2).unwrap();
        assert_eq!(item.slow_start.numerator.to_u128(), Some(slow_num));
        assert_eq!(item.slow_start.denominator.to_u128(), Some(slow_den));
        assert!(item.surplus.negative);
        assert_eq!(item.surplus.magnitude.numerator.to_u128(), Some(loss_num));
        assert_eq!(item.surplus.magnitude.denominator.to_u128(), Some(loss_den));
    }
    // A herd worth 500 on both sides contributes nothing to this level's margin.
    let mut common_rules = rules.clone();
    common_rules
        .buildings
        .iter_mut()
        .find(|b| b.id == "farm")
        .unwrap()
        .herds
        .insert("cattle".into(), HerdCapacity { maximum: 12 });
    let mut common_state = state.clone();
    let cattle = common_rules
        .herd_species
        .iter()
        .position(|s| s.animal == "cattle")
        .unwrap();
    common_state.places[0].buildings[0].herds[cattle] = 7;
    common_state.places[0].buildings[0].level_records[0]
        .unpaid_work
        .insert("oats".into(), bigint::Big::new(20 * 144_000));
    let common_jobs = BTreeMap::from([
        ("oats".into(), 100),
        ("hardwood".into(), 150),
        ("cow_milk".into(), 500),
    ]);
    let common = switching::look_with_test_offers(
        &common_rules,
        &common_state.places[0],
        &land,
        0,
        3,
        &prices,
        &common_jobs,
    )
    .unwrap();
    let item = common.moves.iter().find(|m| m.method == 2).unwrap();
    assert_eq!(
        (
            item.staying.numerator.to_u128(),
            item.staying.denominator.to_u128()
        ),
        (Some(100), Some(1))
    );
    assert_eq!(
        (
            item.switching.numerator.to_u128(),
            item.switching.denominator.to_u128()
        ),
        (Some(150), Some(1))
    );
    assert_eq!(
        (
            item.surplus.magnitude.numerator.to_u128(),
            item.surplus.magnitude.denominator.to_u128()
        ),
        (Some(10), Some(1))
    );
    assert!(!item.surplus.negative);
    let mut partial_rules = rules.clone();
    partial_rules
        .buildings
        .iter_mut()
        .find(|b| b.id == "farm")
        .unwrap()
        .methods[0]
        .jobs[0]
        .places = 4;
    let mut partial_state = state.clone();
    partial_state.places[0].buildings[0].employment[0] = Employment {
        sex_jobs: BTreeMap::new(),
        jobs: BTreeMap::from([("peasant_labour".into(), 3)]),
        workers: 3,
        labour: BTreeMap::new(),
    };
    partial_state.places[0].pops[0].employment[0] =
        partial_state.places[0].buildings[0].employment[0].clone();
    let partial = switching::look_with_test_offers(
        &partial_rules,
        &partial_state.places[0],
        &land,
        0,
        3,
        &prices,
        &jobs,
    )
    .unwrap();
    let wood = partial.moves.iter().find(|m| m.method == 2).unwrap();
    assert_eq!(wood.staying.numerator.to_u128(), Some(75));
    assert_eq!(wood.staying.denominator.to_u128(), Some(1));
    assert_eq!(wood.switching.numerator.to_u128(), Some(180));
    let mut two_methods = rules.clone();
    two_methods
        .seasons
        .insert("white_fish".into(), two_methods.seasons["hardwood"].clone());
    two_methods
        .buildings
        .iter_mut()
        .find(|b| b.id == "farm")
        .unwrap()
        .methods[1]
        .annual_output = BTreeMap::from([("white_fish".into(), 600)]);
    let mut coastal_land = land.clone();
    coastal_land.sea = 1;
    let mut both_jobs = jobs.clone();
    both_jobs.insert("white_fish".into(), 1000);
    let tied_methods = switching::look_with_test_offers(
        &two_methods,
        &state.places[0],
        &coastal_land,
        0,
        3,
        &prices,
        &both_jobs,
    )
    .unwrap();
    assert_eq!(
        tied_methods.answer.map(|i| tied_methods.moves[i].method),
        Some(1)
    );
    let mut tied_rules = rules.clone();
    tied_rules.method_switch_margin_pm = 0;
    tied_rules
        .buildings
        .iter_mut()
        .find(|b| b.id == "farm")
        .unwrap()
        .methods[2]
        .annual_output
        .insert("hardwood".into(), 240);
    // With CK-499's tool valuation this remains an exact 70-unit tie.
    let mut tied_state = state.clone();
    tied_state.places[0].buildings[0].level_records[0]
        .unpaid_work
        .insert("oats".into(), bigint::Big::new(70 * 144_000));
    let tied = switching::look_with_test_offers(
        &tied_rules,
        &tied_state.places[0],
        &land,
        0,
        3,
        &prices,
        &jobs,
    )
    .unwrap();
    let wood = tied.moves.iter().find(|m| m.method == 2).unwrap();
    assert_eq!(wood.surplus.magnitude.numerator.to_u128(), Some(0));
    assert!(tied.answer.is_none());
    // The source level returns its own field room before another land method is tried.
    let mut field_rules = rules.clone();
    let field = &mut field_rules
        .buildings
        .iter_mut()
        .find(|b| b.id == "farm")
        .unwrap()
        .methods[1];
    field.id = "test_field".into();
    field.size_units = 5;
    field.resource = "usable_land".into();
    field.suitability = "crops".into();
    let mut exactly_one_field = land.clone();
    exactly_one_field.land_cells = BTreeMap::from([("pasture".into(), 2)]);
    exactly_one_field.fertility_pm = BTreeMap::from([("pasture".into(), 2000)]);
    exactly_one_field.fertile_cells = 2;
    exactly_one_field.sea = 0;
    let before_land = exactly_one_field.clone();
    let result = switching::look_with_test_offers(
        &field_rules,
        &state.places[0],
        &exactly_one_field,
        0,
        3,
        &prices,
        &jobs,
    )
    .unwrap();
    assert_eq!(
        result
            .moves
            .iter()
            .find(|m| m.method == 1)
            .unwrap()
            .ground
            .as_deref(),
        Some("pasture")
    );
    assert_eq!(exactly_one_field, before_land);
    let mut one_method = rules.clone();
    one_method
        .buildings
        .iter_mut()
        .find(|b| b.id == "farm")
        .unwrap()
        .methods
        .truncate(1);
    let mut single_method_state = state.clone();
    single_method_state.places[0].buildings[0]
        .method_levels
        .truncate(1);
    let result = switching::look_with_test_offers(
        &one_method,
        &single_method_state.places[0],
        &land,
        0,
        3,
        &prices,
        &jobs,
    )
    .unwrap();
    assert!(result.moves.is_empty() && result.answer.is_none());
    let mut no_forest = land.clone();
    no_forest.land_cells.insert("forest".into(), 0);
    let no_room = switching::look_with_test_offers(
        &rules,
        &state.places[0],
        &no_forest,
        0,
        3,
        &prices,
        &jobs,
    )
    .unwrap();
    assert!(no_room.moves.iter().all(|m| m.method != 2));

    // One job load is counted before any heat, and unused output is capped.
    let limited_jobs = BTreeMap::from([("oats".into(), 1000), ("hardwood".into(), 1)]);
    let limited = switching::look_with_test_offers(
        &rules,
        &state.places[0],
        &land,
        0,
        3,
        &prices,
        &limited_jobs,
    )
    .unwrap();
    let wood = limited.moves.iter().find(|m| m.method == 2).unwrap();
    assert_eq!(
        (
            wood.switching.numerator.clone(),
            wood.switching.denominator.clone()
        ),
        fraction(1)
    );
    assert_eq!(
        (
            wood.slow_start.numerator.clone(),
            wood.slow_start.denominator.clone()
        ),
        fraction(0)
    );
    assert!(limited.answer.is_none());

    let mut heat_rules = rules.clone();
    heat_rules
        .pop_types
        .iter_mut()
        .find(|p| p.id == "peasant")
        .unwrap()
        .fuel_need_milli_day = 1000;
    let mut heat_state = state.clone();
    heat_state.places[0].pops[0].workers = 1;
    let heat = switching::look_with_test_offers(
        &heat_rules,
        &heat_state.places[0],
        &land,
        0,
        3,
        &prices,
        &limited_jobs,
    )
    .unwrap();
    let wood = heat.moves.iter().find(|m| m.method == 2).unwrap();
    assert_eq!(
        (
            wood.switching.numerator.clone(),
            wood.switching.denominator.clone()
        ),
        fraction(366)
    );
    let mut valued = state.clone();
    valued.places[0].buildings[0].level_records[0]
        .unpaid_work
        .insert("oats".into(), bigint::Big::new(30 * 144_000));
    let mut valued_prices = prices.clone();
    valued_prices[good_at(&rules, "oats")] = 1000;
    let result = switching::look_with_test_offers(
        &rules,
        &valued.places[0],
        &land,
        0,
        3,
        &valued_prices,
        &jobs,
    )
    .unwrap();
    let item = result.moves.iter().find(|m| m.method == 2).unwrap();
    assert_eq!(item.unpaid.numerator.to_u128(), Some(30_000));
    assert_eq!(item.unpaid.denominator.to_u128(), Some(1));
    let large = u128::from(u32::MAX) + 123;
    heat_state.places[0].buildings[0].level_records[0]
        .unpaid_work
        .insert("oats".into(), bigint::Big::new(large));
    let result = switching::look_with_test_offers(
        &rules,
        &heat_state.places[0],
        &land,
        0,
        3,
        &prices,
        &jobs,
    )
    .unwrap();
    let item = result.moves.iter().find(|m| m.method == 2).unwrap();
    assert_eq!(
        item.unpaid.numerator.mul(&bigint::Big::new(144_000)),
        item.unpaid.denominator.mul(&bigint::Big::new(large))
    );
}

#[test]
fn the_last_herding_level_leaves_a_roomless_herd_without_automatic_products() {
    let mut rules = level_rules();
    let cattle = rules
        .herd_species
        .iter()
        .position(|item| item.animal == "cattle")
        .unwrap();
    rules.herd_species[cattle].births_pm_year = 0;
    rules.herd_species[cattle].deaths_pm_year = 0;
    let farm = rules
        .buildings
        .iter()
        .find(|item| item.id == "farm")
        .unwrap();
    let method = farm
        .methods
        .iter()
        .position(|item| item.herding.as_deref() == Some("cattle"))
        .unwrap();
    let mut state = shipped_production_fixture(&rules);
    farm_with(
        &rules,
        &mut state,
        vec![level(
            0,
            u32::try_from(method).unwrap(),
            Some("pasture"),
            13,
        )],
    );
    state.places[0].buildings[0].herds.fill(0);
    state.places[0].buildings[0].herds[cattle] = 10;
    assert!(herd_rooms(&rules, &state.places[0].buildings[0]).unwrap()[cattle].unwrap() > 0);
    farm_with(&rules, &mut state, vec![level(0, 1, None, 13)]);
    assert_eq!(
        herd_rooms(&rules, &state.places[0].buildings[0]).unwrap()[cattle],
        Some(0)
    );
    let ledger = run_closing_payday(
        &rules,
        &mut state,
        Date {
            year: 768,
            month: 7,
            day: 1,
            hour: 12,
        },
    )
    .unwrap();
    assert_eq!(state.places[0].buildings[0].herds[cattle], 10);
    assert_eq!(ledger.herd_slaughter[cattle], 0);
    assert_eq!(ledger.produced[good_at(&rules, "cow_milk")], 0);
}

#[test]
fn another_young_levels_slow_first_year_is_subtracted_before_the_demand_cap() {
    let mut rules = level_rules();
    rules.fertility_reference_pm = 1000;
    rules.seasons.insert(
        "grain".into(),
        vec![83, 83, 83, 83, 84, 84, 84, 84, 83, 83, 83, 83],
    );
    // Keep the fixture's seasonal shares at the same maturities in the corrected window.
    rules.seasons.get_mut("grain").unwrap().rotate_left(1);
    let farm = rules.buildings.iter_mut().find(|b| b.id == "farm").unwrap();
    farm.herds.clear();
    farm.methods.truncate(4);
    farm.methods[0].annual_output = BTreeMap::from([("oats".into(), 240)]);
    let mut state = shipped_production_fixture(&rules);
    farm_with(
        &rules,
        &mut state,
        vec![
            level(0, 0, Some("pasture"), 13),
            level(1, 0, Some("pasture"), 0),
        ],
    );
    stock_fixture_upkeep(&rules, &mut state.places[0].buildings[0]);
    let place = &mut state.places[0];
    place.buildings.truncate(1);
    place.buildings[0].herds.fill(0);
    place.buildings[0].level_records[1].last_switch = Some((768, 12));
    for pop in &mut place.pops {
        pop.workers = 0;
        pop.dependents = 0;
    }
    let land = LandCounts {
        land_cells: BTreeMap::from([("pasture".into(), 10)]),
        fertility_pm: BTreeMap::from([("pasture".into(), 10_000)]),
        fertile_cells: 10,
        fertile_cells_by_terrain: BTreeMap::new(),
        sea: 1,
        ..Default::default()
    };
    let jobs = BTreeMap::from([("oats".into(), 120)]);
    let mut prices = vec![0; rules.goods.len()];
    prices[good_at(&rules, "oats")] = 1;
    let result = switching::look_in_year_with_test_offers(
        &rules,
        &state.places[0],
        &land,
        0,
        12,
        Some(768),
        &prices,
        &jobs,
    )
    .unwrap();
    let entry = result
        .moves
        .iter()
        .find(|m| m.method == 1 && m.level == 0)
        .unwrap();
    assert_eq!(entry.staying.numerator.to_u128(), Some(10));
    assert_eq!(entry.staying.denominator.to_u128(), Some(1));
}

#[test]
fn the_look_chooses_the_poorer_ground_then_the_lower_level_number_on_a_tie() {
    let mut rules = level_rules();
    rules.fertility_reference_pm = 1000;
    let def = rules.buildings.iter_mut().find(|b| b.id == "farm").unwrap();
    def.herds.clear();
    def.methods.truncate(4);
    def.methods[0].annual_output = BTreeMap::from([("oats".into(), 100)]);
    def.methods[3].annual_output = BTreeMap::from([("peat".into(), 600)]);
    rules
        .suitability
        .get_mut("bog")
        .unwrap()
        .insert("oats".into(), 250);
    let mut state = shipped_production_fixture(&rules);
    farm_with(
        &rules,
        &mut state,
        vec![
            level(0, 0, Some("pasture"), 13),
            level(1, 0, Some("bog"), 13),
        ],
    );
    let place = &mut state.places[0];
    place.buildings.truncate(1);
    place.buildings[0].herds.fill(0);
    for pop in &mut place.pops {
        pop.workers = 0;
        pop.dependents = 0;
    }
    let land = LandCounts {
        land_cells: BTreeMap::from([("pasture".into(), 10), ("bog".into(), 20)]),
        fertility_pm: BTreeMap::from([("pasture".into(), 10_000), ("bog".into(), 20_000)]),
        fertile_cells: 30,
        fertile_cells_by_terrain: BTreeMap::new(),
        sea: 0,
        ..Default::default()
    };
    let prices = vec![1; rules.goods.len()];
    let jobs = BTreeMap::from([("oats".into(), 1000), ("peat".into(), 1000)]);
    let result =
        switching::look_with_test_offers(&rules, &state.places[0], &land, 0, 3, &prices, &jobs)
            .unwrap();
    let answer = &result.moves[result.answer.unwrap()];
    assert_eq!((answer.method, answer.level), (3, 1));
    rules
        .suitability
        .get_mut("bog")
        .unwrap()
        .insert("oats".into(), 1000);
    rules.invalidate_derived_caches();
    let result =
        switching::look_with_test_offers(&rules, &state.places[0], &land, 0, 3, &prices, &jobs)
            .unwrap();
    let answer = &result.moves[result.answer.unwrap()];
    assert_eq!((answer.method, answer.level), (3, 0));
}

#[test]
fn a_legacy_herd_product_does_not_add_automatic_look_output() {
    let mut rules = level_rules();
    let farm = rules
        .buildings
        .iter_mut()
        .find(|item| item.id == "farm")
        .unwrap();
    farm.herds.retain(|animal, _| animal == "cattle");
    farm.methods.truncate(4);
    let cattle = rules
        .herd_species
        .iter()
        .position(|item| item.animal == "cattle")
        .unwrap();
    rules.herd_species[cattle].products = vec![HerdProduct {
        good: "oats".into(),
        amount_milli: Some(10_000),
        season: Some("grain".into()),
        month: None,
    }];
    let mut state = shipped_production_fixture(&rules);
    farm_with(&rules, &mut state, vec![level(0, 0, Some("pasture"), 13)]);
    state.places[0].buildings.truncate(1);
    state.places[0].buildings[0].herds.fill(0);
    state.places[0].buildings[0].herds[cattle] = 1;
    let land = LandCounts {
        land_cells: BTreeMap::from([("pasture".into(), 10)]),
        fertility_pm: BTreeMap::from([("pasture".into(), 10_000)]),
        fertile_cells: 10,
        fertile_cells_by_terrain: BTreeMap::new(),
        sea: 1,
        ..Default::default()
    };
    let prices = vec![1; rules.goods.len()];
    let jobs = BTreeMap::from([("oats".into(), 10), ("white_fish".into(), 15)]);
    let first =
        switching::look_with_test_offers(&rules, &state.places[0], &land, 0, 3, &prices, &jobs)
            .unwrap();
    rules.herd_species[cattle].products[0].amount_milli = Some(100_000);
    rules.invalidate_derived_caches();
    let second =
        switching::look_with_test_offers(&rules, &state.places[0], &land, 0, 3, &prices, &jobs)
            .unwrap();
    assert_eq!(first, second);
}
