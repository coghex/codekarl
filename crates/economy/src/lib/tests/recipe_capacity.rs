//! Tests for recipe capacity.

use super::*;

#[test]
#[expect(clippy::too_many_lines, reason = "Test scenario stays together")]
fn milking_shares_monthly_work_by_output_value_and_keeps_the_herd() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let mut state = shipped_production_fixture(&rules);
    rules.seasons.insert(
        "ewe_fixture".into(),
        vec![0, 0, 0, 250, 300, 300, 150, 0, 0, 0, 0, 0],
    );
    let farm_index = rules.buildings.iter().position(|b| b.id == "farm").unwrap();
    let farm = &mut rules.buildings[farm_index];
    let mut milking = farm.methods[0].clone();
    milking.id = "milking".into();
    milking.grows = false;
    milking.annual_output.clear();
    milking.score_share_pm.clear();
    milking.jobs[0].places = 2;
    milking.producer = Some("peasant_labour".into());
    milking.recipes = vec![
        Recipe {
            input_units: 1,
            input_denominator: 1,
            extra_inputs: Vec::new(),
            physical_byproducts: Vec::new(),
            input: RecipeInput::Milk("cattle".into()),
            work_milli: 2400,
            outputs_milli: BTreeMap::from([("cow_milk".into(), 120_000)]),
            season: Some("cow_milk".into()),
        },
        Recipe {
            input_units: 1,
            input_denominator: 1,
            extra_inputs: Vec::new(),
            physical_byproducts: Vec::new(),
            input: RecipeInput::Milk("sheep".into()),
            work_milli: 750,
            outputs_milli: BTreeMap::from([("wool".into(), 12_000)]),
            season: Some("ewe_fixture".into()),
        },
    ];
    let method_index = farm.methods.len();
    farm.methods.push(milking);
    let farm = &rules.buildings[farm_index];
    let building = &mut state.places[0].buildings[0];
    building.level_records[0].method = u32::try_from(method_index).unwrap();
    building.method_levels = vec![0; farm.methods.len()];
    building.method_levels[method_index] = 1;
    building.employment[0]
        .jobs
        .insert("peasant_labour".into(), 2);
    building.recipe_state.culture = Some("connachta".into());
    let cattle = rules
        .herd_species
        .iter()
        .position(|s| s.animal == "cattle")
        .unwrap();
    let sheep = rules
        .herd_species
        .iter()
        .position(|s| s.animal == "sheep")
        .unwrap();
    building.herds[cattle] = 20;
    building.herds[sheep] = 20;
    let pools = building_job_pools(farm, &building.method_levels).unwrap();
    let staffed = pool_staffing(&pools, &building.employment, &[0, 0, 0], 1).unwrap();
    let mut prices = vec![0; rules.goods.len()];
    let cow_milk = rules.goods.iter().position(|g| g.id == "cow_milk").unwrap();
    let wool = rules.goods.iter().position(|g| g.id == "wool").unwrap();
    prices[cow_milk] = 60;
    prices[wool] = 100;
    assert_eq!(
        recipe::monthly_milk_values(&rules, farm, building, 5, 31, &prices).unwrap()[0],
        ck_sim::exact_ratio::ExactRatio::from(25_530)
    );
    assert!(recipe::projected_milk_food(&rules, building, 768, 5).unwrap() > 0);
    let mut forecast = building.clone();
    let mut second = forecast.level_records[0].clone();
    second.number = 1;
    forecast.level_records[0].paused = true;
    forecast.level_records.push(second);
    forecast.herds[cattle] = 5;
    forecast.herds[sheep] = 0;
    let values = recipe::monthly_milk_values(&rules, farm, &forecast, 5, 31, &prices).unwrap();
    assert_eq!(
        values,
        vec![
            ck_sim::exact_ratio::ExactRatio::ZERO,
            ck_sim::exact_ratio::ExactRatio::from(4680)
        ]
    );
    let mut output = vec![0; rules.goods.len()];
    recipe::settle_milk(
        &rules,
        farm,
        building,
        &pools,
        &staffed,
        1,
        31,
        1000,
        5,
        &prices,
        &mut output,
    )
    .unwrap();
    assert_eq!((output[cow_milk], output[wool]), (305, 72));
    assert_eq!(building.recipe_state.output_milli["cow_milk"], 500);
    assert_eq!((building.herds[cattle], building.herds[sheep]), (20, 20));
    let place = &state.places[0];
    let mut no_culture = place.buildings[0].clone();
    no_culture.recipe_state.culture = None;
    let date = Date {
        year: 768,
        month: 5,
        day: 1,
        hour: 12,
    };
    let with_milk = switching::business_value_at(
        &rules,
        place,
        &place.buildings[0],
        0,
        &FarmlandQuality::uniform(1000),
        date,
    )
    .unwrap();
    let without_milk = switching::business_value_at(
        &rules,
        place,
        &no_culture,
        0,
        &FarmlandQuality::uniform(1000),
        date,
    )
    .unwrap();
    assert!(with_milk > without_milk);
}

#[test]
#[expect(clippy::too_many_lines, reason = "Test scenario stays together")]
fn mixed_input_recipes_share_one_method_capacity_in_value_order() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let mut state = shipped_production_fixture(&rules);
    let farm_index = rules
        .buildings
        .iter()
        .position(|building| building.id == "farm")
        .unwrap();
    let farm = &mut rules.buildings[farm_index];
    let mut method = farm.methods[0].clone();
    method.id = "mixed_recipe_fixture".into();
    method.resource = "none".into();
    method.size_units = 1;
    method.grows = false;
    method.annual_output.clear();
    method.score_share_pm.clear();
    method.made_by.clear();
    method.jobs[0].places = 1;
    method.producer = Some("peasant_labour".into());
    method.recipes = vec![
        Recipe {
            input_units: 1,
            input_denominator: 1,
            extra_inputs: Vec::new(),
            physical_byproducts: Vec::new(),
            input: RecipeInput::Good("oats".into()),
            work_milli: 31_000,
            outputs_milli: BTreeMap::from([("beef".into(), 1000)]),
            season: None,
        },
        Recipe {
            input_units: 1,
            input_denominator: 1,
            extra_inputs: Vec::new(),
            physical_byproducts: Vec::new(),
            input: RecipeInput::Milk("cattle".into()),
            work_milli: 31_000,
            outputs_milli: BTreeMap::from([("cow_milk".into(), 1000)]),
            season: None,
        },
    ];
    let method_index = farm.methods.len();
    farm.methods.push(method);
    let farm = &rules.buildings[farm_index];
    let cattle = rules
        .herd_species
        .iter()
        .position(|species| species.animal == "cattle")
        .unwrap();
    let oats = rules
        .goods
        .iter()
        .position(|good| good.id == "oats")
        .unwrap();
    let beef = rules
        .goods
        .iter()
        .position(|good| good.id == "beef")
        .unwrap();
    let milk = rules
        .goods
        .iter()
        .position(|good| good.id == "cow_milk")
        .unwrap();
    let place = &mut state.places[0];
    let building = &mut place.buildings[0];
    building.level_records[0].method = u32::try_from(method_index).unwrap();
    building.level_records[0].ground = None;
    building.level_records[0].unpaid_work.clear();
    building.units = 1;
    building.method_levels = vec![0; farm.methods.len()];
    building.method_levels[method_index] = 1;
    building.production_carries = vec![vec![0; rules.goods.len()]; farm.methods.len()];
    let (suitability, grazing) = derive_level_sums(&rules, farm, &building.level_records).unwrap();
    building.method_suitability = suitability;
    building.herd_grazing_sums = grazing;
    building.herds.fill(0);
    building.herds[cattle] = 1;
    building.stock.fill(0);
    stock_fixture_upkeep(&rules, building);
    building.stock[oats] = 1;
    building.recipe_state.culture = Some("connachta".into());
    building.employment[0].workers = 1;
    building.employment[0].jobs = BTreeMap::from([("peasant_labour".into(), 1)]);
    place.prices_milli[beef] = 100_000;
    place.prices_milli[milk] = 1000;
    place.prices_milli[oats] = 0;
    let values =
        recipe::monthly_recipe_values(&rules, farm, building, 1, 31, &place.prices_milli).unwrap();
    assert_eq!(values[0], ck_sim::exact_ratio::ExactRatio::from(100_000));
    let mut reversed = state.clone();
    reversed.places[0].prices_milli[beef] = 1000;
    reversed.places[0].prices_milli[milk] = 100_000;
    let values = recipe::monthly_recipe_values(
        &rules,
        farm,
        &reversed.places[0].buildings[0],
        1,
        31,
        &reversed.places[0].prices_milli,
    )
    .unwrap();
    assert_eq!(values[0], ck_sim::exact_ratio::ExactRatio::from(100_000));
    // Scale one batch to one worker-day so the ranked choice is visible in one daily step.
    for recipe in &mut rules.buildings[farm_index].methods[method_index].recipes {
        recipe.work_milli = 1000;
    }
    let farm = &rules.buildings[farm_index];
    let herding = farm
        .methods
        .iter()
        .position(|m| m.id == "cattle_herding")
        .unwrap();
    for fixture in [&mut state, &mut reversed] {
        let building = &mut fixture.places[0].buildings[0];
        building.level_records.push(level(
            1,
            u32::try_from(herding).unwrap(),
            Some("pasture"),
            13,
        ));
        building.levels = 2;
        building.units = 2;
        building.method_levels[herding] = 1;
        (building.method_suitability, building.herd_grazing_sums) =
            derive_level_sums(&rules, farm, &building.level_records).unwrap();
        building.employment[0].workers = 3;
        building.employment[0]
            .jobs
            .insert("peasant_labour".into(), 3);
        prepare_test_people(&mut fixture.places[0]);
        let prices: Vec<_> = fixture.places[0]
            .prices_milli
            .iter()
            .zip(&rules.goods)
            .map(|(&price, good)| price.clamp(1, good.base_price * 5000))
            .collect();
        rehydrate_market_prices(&rules, fixture).unwrap();
        fixture.places[0].prices_milli = prices;
        fixtures::save_fixture_prices(fixture);
        rehydrate_market_prices(&rules, fixture).unwrap();
    }
    let ledger = run_daily_economy(
        &rules,
        &mut state,
        Date {
            year: 768,
            month: 2,
            day: 15,
            hour: 12,
        },
    )
    .unwrap();
    assert_eq!(ledger.places[0].produced[beef], 1);
    assert_eq!(ledger.places[0].produced[milk], 0);
    let ledger = run_daily_economy(
        &rules,
        &mut reversed,
        Date {
            year: 768,
            month: 2,
            day: 15,
            hour: 12,
        },
    )
    .unwrap();
    assert_eq!(ledger.places[0].produced[beef], 0);
    // One head supplies 1/29 of a February batch; the remaining 28/29 of the
    // worker-day is available to the stock recipe in the same ranked allocation.
    assert_eq!(ledger.places[0].produced[milk], 0);
    assert!(reversed.places[0].buildings[0].production_carries[method_index][milk] > 0);
    assert_eq!(
        reversed.places[0].buildings[0].recipe_state.output_milli["beef"],
        965
    );
}

#[test]
#[expect(clippy::too_many_lines, reason = "Test scenario stays together")]
fn contested_stock_goes_to_the_higher_value_recipe_once() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let mut state = shipped_production_fixture(&rules);
    let farm_index = rules.buildings.iter().position(|b| b.id == "farm").unwrap();
    let farm = &mut rules.buildings[farm_index];
    let mut method = farm.methods[0].clone();
    method.id = "processing".into();
    method.grows = false;
    method.annual_output.clear();
    method.score_share_pm.clear();
    method.jobs[0].places = 2;
    method.producer = Some("peasant_labour".into());
    method.recipes = ["cow_milk", "sheep_milk"]
        .into_iter()
        .map(|output| Recipe {
            input_units: 1,
            input_denominator: 1,
            extra_inputs: Vec::new(),
            physical_byproducts: Vec::new(),
            input: RecipeInput::Good("oats".into()),
            work_milli: 1000,
            outputs_milli: BTreeMap::from([(output.into(), 1000)]),
            season: None,
        })
        .collect();
    let index = farm.methods.len();
    farm.methods.push(method);
    let farm = &rules.buildings[farm_index];
    let building = &mut state.places[0].buildings[0];
    building.level_records[0].method = u32::try_from(index).unwrap();
    building.method_levels = vec![0; farm.methods.len()];
    building.method_levels[index] = 1;
    building.employment[0]
        .jobs
        .insert("peasant_labour".into(), 2);
    let oats = rules.goods.iter().position(|g| g.id == "oats").unwrap();
    let cow = rules.goods.iter().position(|g| g.id == "cow_milk").unwrap();
    let sheep = rules
        .goods
        .iter()
        .position(|g| g.id == "sheep_milk")
        .unwrap();
    building.stock[oats] = 1;
    let pools = building_job_pools(farm, &building.method_levels).unwrap();
    let staffed = pool_staffing(&pools, &building.employment, &[0, 0, 0], 1).unwrap();
    let mut prices = vec![0; rules.goods.len()];
    prices[cow] = 60;
    prices[sheep] = 100;
    let mut forecast_def = farm.clone();
    let mut first = forecast_def.methods[index].clone();
    first.id = "first_good_recipe".into();
    first.jobs[0].places = 1;
    first.recipes.truncate(1);
    first.recipes[0].work_milli = 2000;
    let mut second = first.clone();
    second.id = "second_good_recipe".into();
    second.jobs[0].places = 2;
    second.recipes[0].work_milli = 4000;
    let first_index = forecast_def.methods.len();
    forecast_def.methods.extend([first, second]);
    let mut forecast = building.clone();
    forecast.level_records[0].method = u32::try_from(first_index).unwrap();
    let mut second_record = forecast.level_records[0].clone();
    second_record.number = 1;
    second_record.method += 1;
    forecast.level_records.push(second_record);
    forecast.method_levels = vec![0; forecast_def.methods.len()];
    forecast.method_levels[first_index] = 1;
    forecast.method_levels[first_index + 1] = 1;
    let mut forecast_rules = rules.clone();
    forecast_rules.buildings[farm_index] = forecast_def.clone();
    let mut input_prices = vec![0; rules.goods.len()];
    input_prices[oats] = 90;
    input_prices[sheep] = 100;
    assert_eq!(
        recipe::yearly_goods_value(&rules, farm, building, 768, 1, &input_prices).unwrap(),
        ck_sim::exact_ratio::ExactRatio::from(10)
    );
    assert_eq!(
        recipe::yearly_recipe_value(&rules, farm, building, 768, 1, &input_prices).unwrap(),
        ck_sim::exact_ratio::ExactRatio::from(10)
    );
    input_prices[sheep] = 0;
    let attributed =
        recipe::monthly_goods_values(&rules, &forecast_def, &forecast, 1, 1, &input_prices)
            .unwrap();
    assert_eq!(
        attributed,
        vec![
            ck_sim::exact_ratio::ExactRatio::from(-45),
            ck_sim::exact_ratio::ExactRatio::from(-45)
        ]
    );
    assert_eq!(
        recipe::monthly_recipe_values(
            &forecast_rules,
            &forecast_def,
            &forecast,
            1,
            1,
            &input_prices
        )
        .unwrap(),
        attributed
    );
    forecast.level_records.pop();
    forecast.method_levels[first_index + 1] = 0;
    let partial =
        recipe::monthly_goods_values(&rules, &forecast_def, &forecast, 1, 1, &input_prices)
            .unwrap();
    assert_eq!(partial, vec![ck_sim::exact_ratio::ExactRatio::from(-90)]);
    assert_eq!(
        recipe::monthly_recipe_values(
            &forecast_rules,
            &forecast_def,
            &forecast,
            1,
            1,
            &input_prices
        )
        .unwrap(),
        partial
    );
    let mut output = vec![0; rules.goods.len()];
    let staffed = staffed
        .iter()
        .map(|n| ck_sim::exact_ratio::ExactRatio::from(*n))
        .collect::<Vec<_>>();
    let mut opened = vec![0; rules.goods.len()];
    let mut slaughter = vec![0; rules.herd_species.len()];
    let mut heads = vec![ck_sim::exact_ratio::ExactRatio::ZERO; rules.herd_species.len()];
    recipe::settle_all_exact(
        &rules,
        farm,
        building,
        &pools,
        &staffed,
        1,
        30,
        1000,
        5,
        &prices,
        &mut output,
        &mut opened,
        &mut slaughter,
        &mut heads,
        &vec![Some(0); rules.herd_species.len()],
        None,
        None,
        None,
    )
    .unwrap();
    assert_eq!(
        (
            opened[oats],
            building.stock[oats],
            output[cow],
            output[sheep]
        ),
        (1, 0, 0, 1)
    );
    // An opened low-value input is finished before opening the more valuable fish.
    let fish = good_at(&rules, "white_fish");
    let mut mixed_farm = farm.clone();
    mixed_farm.methods[index].recipes[1].input = RecipeInput::Good("white_fish".into());
    let mut mixed = building.clone();
    mixed.recipe_state = RecipeState::default();
    mixed.recipe_state.pantry_milli.insert("oats".into(), 500);
    mixed.stock.fill(0);
    mixed.stock[fish] = 1;
    let mut mixed_output = vec![0; rules.goods.len()];
    let mut mixed_opened = vec![0; rules.goods.len()];
    let mut mixed_slaughter = vec![0; rules.herd_species.len()];
    let mut mixed_heads = vec![ck_sim::exact_ratio::ExactRatio::ZERO; rules.herd_species.len()];
    let one_worker = vec![ck_sim::exact_ratio::ExactRatio::ONE; pools.len()];
    recipe::settle_all_exact(
        &rules,
        &mixed_farm,
        &mut mixed,
        &pools,
        &one_worker,
        1,
        1,
        1000,
        5,
        &prices,
        &mut mixed_output,
        &mut mixed_opened,
        &mut mixed_slaughter,
        &mut mixed_heads,
        &vec![Some(0); rules.herd_species.len()],
        None,
        None,
        None,
    )
    .unwrap();
    assert_eq!(
        mixed
            .recipe_state
            .pantry_milli
            .get("oats")
            .copied()
            .unwrap_or(0),
        0
    );
    assert_eq!(mixed.recipe_state.output_milli["cow_milk"], 500);
    assert_eq!(mixed_opened[fish], 1);
    assert_eq!(mixed.recipe_state.output_milli["sheep_milk"], 500);
    building
        .recipe_state
        .pantry_milli
        .insert("oats".into(), 250);
    building.level_records[0].paused = true;
    recipe::settle_all_exact(
        &rules,
        farm,
        building,
        &pools,
        &staffed,
        1,
        30,
        1000,
        5,
        &prices,
        &mut output,
        &mut opened,
        &mut slaughter,
        &mut heads,
        &vec![Some(0); rules.herd_species.len()],
        None,
        None,
        None,
    )
    .unwrap();
    assert!(!building.recipe_state.pantry_milli.contains_key("oats"));
    assert_eq!(building.recipe_state.spoiled_milli["oats"], 250);
}
