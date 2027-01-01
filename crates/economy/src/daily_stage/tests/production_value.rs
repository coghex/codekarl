//! Frozen chooser valuations and the daily production value ring.

use super::*;

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "The witness advances a month's raw output and reloads its saved ring."
)]
fn ck499_daily_value_ring_records_full_condition_at_each_opening_price() {
    use ck_sim::Canonical;
    use ck_sim::exact_ratio::ExactRatio;
    let mut rules = crate::fixtures::shipped();
    let farm_kind = rules
        .buildings
        .iter()
        .position(|kind| kind.id == "farm")
        .unwrap();
    let method = rules.buildings[farm_kind]
        .methods
        .iter()
        .position(|m| m.id == "mixed_farming")
        .unwrap();
    let oats = crate::fixtures::good(&rules, "oats");
    let farm_method = &mut rules.buildings[farm_kind].methods[method];
    farm_method.resource = "none".into();
    farm_method.annual_output = BTreeMap::from([("oats".into(), 248)]);
    farm_method.made_by.clear();
    farm_method.byproducts.clear();
    farm_method.weight_byproducts.clear();
    rules.seasons.insert("grain".into(), vec![1000; 12]);
    let definition = &rules.buildings[farm_kind];
    let mut place = crate::fixtures::place(&rules, 1);
    let index = crate::swap_tests::add_building(&rules, &mut place, "farm", 5);
    place.buildings[index].method_levels[method] = 1;
    crate::tests::sync_levels(&rules, &mut place.buildings[index]);
    let mut building = place.buildings[index].clone();
    building.condition.value = 30_000;
    let pools = crate::level_job_pools(definition, &building.method_levels).unwrap();
    let today = pools
        .iter()
        .map(|pool| {
            (
                (u32::try_from(index).unwrap(), 0, pool.job.id.clone()),
                pool.places * 1_000_000,
            )
        })
        .collect();
    let zeros = vec![0; rules.goods.len()];
    let locks = vec![daily_production::HoldSplit::default(); rules.goods.len()];
    let waters = crate::PlaceWaters::default();
    let mut prices = rules
        .goods
        .iter()
        .map(|good| good.base_price)
        .collect::<Vec<_>>();
    let one = ExactRatio::ONE;
    let tools = crate::building_condition::allocate_production_tools(
        &one,
        &one,
        false,
        crate::building_condition::PreferredTool::Iron,
    )
    .unwrap();
    let mut value = 0_u64;
    for day in 1..=31 {
        let date = ck_sim::Date {
            year: 768,
            month: 3,
            day,
            hour: 0,
        };
        building.condition.production_value.begin_day(date).unwrap();
        prices[oats] = 1000 + u64::from(day);
        value += 8 * prices[oats];
        let stage = RawBuildingDay {
            scales: &[],
            rules: &rules,
            definition,
            waters: &waters,
            seed: 42,
            place: "fixture",
            building_index: index,
            date,
            quality_pm: &crate::FarmlandQuality::uniform(rules.fertility_reference_pm),
            prices: &prices,
            today: &today,
            reserved_stock: &zeros,
            reserved_pantry_milli: &zeros,
            locks: &locks,
        };
        let produced = stage
            .settle_with_tools(&mut building, None, Some(std::slice::from_ref(&tools)))
            .unwrap();
        assert_eq!(produced.output[oats], 4, "day {day}");
        if day == 20 {
            place.buildings[index] = building;
            let snapshot = crate::fixtures::world(vec![place.clone()]);
            let loaded = crate::EconomyState::from_bytes(&snapshot.to_bytes().unwrap()).unwrap();
            building = loaded.places[0].buildings[index].clone();
        }
    }
    assert_eq!(
        building.condition.production_value.current_milli,
        ExactRatio::from(value)
    );
    building
        .condition
        .production_value
        .begin_day(ck_sim::Date {
            year: 768,
            month: 4,
            day: 1,
            hour: 0,
        })
        .unwrap();
    assert_eq!(
        building.condition.production_value.months.last(),
        Some(&(value / 1000))
    );
    assert_eq!(
        building.condition.production_value.current_milli,
        ExactRatio::ZERO
    );
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "The witness compares both levels, a later receipt and the condition factor together."
)]
fn ck499_chooser_values_frozen_raw_and_recipe_output_before_noon() {
    use ck_sim::exact_ratio::ExactRatio as R;
    let (mut rules, mut world_state) = live_day_fixture();
    let definition = rules
        .buildings
        .iter_mut()
        .find(|item| item.id == "farm")
        .unwrap();
    let processor = definition
        .methods
        .iter_mut()
        .find(|item| item.id == "test_oat_processor")
        .unwrap();
    processor.recipes[0].work_milli = 250;
    rules.invalidate_derived_caches();
    let oats = crate::fixtures::good(&rules, "oats");
    let place = &mut world_state.places[0];
    place.buildings[0].stock[oats] = 10;
    let today = daily_production::sample_attendance(place, false).unwrap();
    let date = ck_sim::Date {
        year: 768,
        month: 3,
        day: 2,
        hour: 12,
    };
    let book = crate::contracts::ContractBook::default();
    let prices = place.prices_milli.clone();
    let mut plans = plan_place_morning_at(
        &rules,
        place,
        &book,
        &prices,
        date,
        &today,
        &daily_production::PresentCrews::new(),
    )
    .unwrap();
    let definition = rules
        .buildings
        .iter()
        .find(|item| item.id == "farm")
        .unwrap();
    let estate = vec![daily_production::HoldSplit::default(); rules.goods.len()];
    let reserved = plans[0].recipes.reservation.stock.clone();
    let pantry = plans[0].recipes.reservation.pantry_milli.clone();
    let stage = RawBuildingDay {
        scales: &[],
        rules: &rules,
        definition,
        waters: &place.waters,
        seed: 0,
        place: &place.id,
        building_index: 0,
        date,
        quality_pm: &crate::FarmlandQuality::uniform(rules.fertility_reference_pm),
        prices: &prices,
        today: &today,
        reserved_stock: &reserved,
        reserved_pantry_milli: &pantry,
        locks: &estate,
    };
    let mut building = place.buildings[0].clone();
    let prepared = stage.prepare_daily_inputs(&mut building, None).unwrap();
    let total = stage
        .chooser_output_value(&building, None, &prepared.other_factors_pm, &plans[0])
        .unwrap();
    let stock_output = std::mem::take(&mut plans[0].stock_nominal);
    assert!(!stock_output.is_empty());
    let raw = stage
        .chooser_output_value(&building, None, &prepared.other_factors_pm, &plans[0])
        .unwrap();
    assert!(raw > R::default());
    assert!(total > raw);
    plans[0].stock_nominal = stock_output;
    let mut later = building.clone();
    later.stock[oats] += 20;
    assert_eq!(
        stage
            .chooser_output_value(&later, None, &prepared.other_factors_pm, &plans[0])
            .unwrap(),
        total
    );
    later.condition.value = 48_000;
    assert_eq!(
        stage
            .chooser_output_value(&later, None, &prepared.other_factors_pm, &plans[0])
            .unwrap(),
        total * R::from_signed(4, 5)
    );

    // The r29 two-level witness: raw 30, reserved recipe 10, and iron tools
    // that cost 14 for the building's whole need. Local tools cost nothing.
    let need: u64 = prepared.tool_needs_milli.iter().sum();
    assert!(need > 0);
    assert_eq!(prepared.tool_needs_milli.len(), 2);
    assert_eq!(prepared.tool_needs_milli[0], prepared.tool_needs_milli[1]);
    let mead = crate::fixtures::good(&rules, "mead");
    let iron = crate::fixtures::good(&rules, "iron_tools");
    let stone = crate::fixtures::good(&rules, "stone");
    let wood = crate::fixtures::good(&rules, "hardwood");
    let mut witness_prices = vec![100_000_000; rules.goods.len()];
    witness_prices[oats] = 3000 * need;
    witness_prices[mead] = 1000 * need;
    witness_prices[iron] = 14_000_000;
    witness_prices[stone] = 1_500_000;
    witness_prices[wood] = 1_500_000;
    let mut witness_place = place.clone();
    witness_place.buildings[0].stock[iron] = 1;
    witness_place.buildings[0].stock[stone] = 1;
    witness_place.buildings[0].stock[wood] = 1;
    witness_place.buildings[0].local_tools = crate::fixtures::BOTH;
    let mut witness_plans = plan_place_morning_at(
        &rules,
        &witness_place,
        &book,
        &witness_prices,
        date,
        &today,
        &daily_production::PresentCrews::new(),
    )
    .unwrap();
    let witness_stock = witness_plans[0].recipes.reservation.stock.clone();
    let witness_pantry = witness_plans[0].recipes.reservation.pantry_milli.clone();
    let witness_stage = RawBuildingDay {
        scales: &[],
        rules: &rules,
        definition,
        waters: &witness_place.waters,
        seed: 0,
        place: &witness_place.id,
        building_index: 0,
        date,
        quality_pm: &crate::FarmlandQuality::uniform(rules.fertility_reference_pm),
        prices: &witness_prices,
        today: &today,
        reserved_stock: &witness_stock,
        reserved_pantry_milli: &witness_pantry,
        locks: &estate,
    };
    let mut witness_building = witness_place.buildings[0].clone();
    let witness_inputs = witness_stage
        .prepare_daily_inputs(&mut witness_building, None)
        .unwrap();
    assert_eq!(witness_inputs.tool_needs_milli, prepared.tool_needs_milli);
    let witness_value = witness_stage
        .chooser_output_value(
            &witness_building,
            None,
            &witness_inputs.other_factors_pm,
            &witness_plans[0],
        )
        .unwrap();
    let reserved_output = std::mem::take(&mut witness_plans[0].stock_nominal);
    let witness_raw = witness_stage
        .chooser_output_value(
            &witness_building,
            None,
            &witness_inputs.other_factors_pm,
            &witness_plans[0],
        )
        .unwrap();
    assert_eq!(witness_raw, R::from(30_000 * need));
    assert_eq!(&witness_value - witness_raw, R::from(10_000 * need));
    witness_plans[0].stock_nominal = reserved_output;
    let choose = |building: &mut BuildingState, value: &R| {
        upkeep::allocate_building_production_tools(
            &rules,
            building,
            &upkeep::ProductionToolRequest {
                prices: &witness_prices,
                reserved: &witness_stock,
                reserved_pantry: &witness_pantry,
                locks: &estate,
                needs_milli: &witness_inputs.tool_needs_milli,
                output_value_milli: value,
                working: &[],
                iron_first: false,
            },
        )
        .unwrap()
    };
    let chosen = choose(&mut witness_building.clone(), &witness_value);
    assert!(
        chosen
            .levels
            .iter()
            .all(|level| level.factor == R::from_signed(3, 4))
    );
    let mut after_noon = witness_building.clone();
    after_noon.stock[oats] += 20;
    let frozen = witness_stage
        .chooser_output_value(
            &after_noon,
            None,
            &witness_inputs.other_factors_pm,
            &witness_plans[0],
        )
        .unwrap();
    assert_eq!(frozen, witness_value);
    let chosen_after = choose(&mut after_noon, &frozen);
    assert!(
        chosen_after
            .levels
            .iter()
            .all(|level| level.factor == R::from_signed(3, 4))
    );
    let hypothetical = &witness_value + R::from(20_000 * need);
    let wrong = choose(&mut witness_building.clone(), &hypothetical);
    assert!(wrong.levels.iter().all(|level| level.factor == R::ONE));
    let mut thin = witness_building.clone();
    thin.condition.value = 48_000;
    let thin_value = witness_stage
        .chooser_output_value(
            &thin,
            None,
            &witness_inputs.other_factors_pm,
            &witness_plans[0],
        )
        .unwrap();
    assert_eq!(thin_value, R::from(32_000 * need));
    let thin_choice = choose(&mut thin, &thin_value);
    assert!(
        thin_choice
            .levels
            .iter()
            .all(|level| level.factor == R::from_signed(3, 4))
    );
    let mut live_place = witness_place.clone();
    live_place.prices_milli.clone_from(&witness_prices);
    let mut live = crate::fixtures::world(vec![live_place]);
    let mut live_rules = rules.clone();
    for (good, &price) in live_rules.goods.iter_mut().zip(&witness_prices) {
        good.base_price = good.base_price.max(price.div_ceil(5000));
    }
    let ground = crate::fixtures::stony_wood();
    let ledger = crate::fixtures::run_day_on(&live_rules, &mut live, date, &ground).unwrap();
    let day = ledger.places[0].daily.as_ref().unwrap();
    let raw = day
        .segments
        .iter()
        .find(|segment| segment.phase == crate::daily_ledger::Phase::Raw)
        .unwrap();
    assert_eq!(raw.left["inputs opened"][iron], 0);
    assert_eq!(
        (
            raw.left["inputs opened"][stone],
            raw.left["inputs opened"][wood]
        ),
        (0, 0)
    );
    assert!(day.reconciles(false));

    // Exercise the same frozen draw when the noon market can sell more
    // recipe input to the building. The extra stock cannot enter the
    // morning valuation.
    let market_farm = live_rules
        .buildings
        .iter_mut()
        .find(|kind| kind.id == "farm")
        .unwrap();
    market_farm.market_capacity_ml_per_unit = 1_000_000_000;
    market_farm.market_capacity_g_per_unit = 1_000_000_000;
    live_rules.invalidate_derived_caches();
    let mut market_place = crate::fixtures::place(&live_rules, 2);
    let mut market_building = witness_place.buildings[0].clone();
    market_building
        .employment
        .push(crate::Employment::default());
    market_place.pops[0]
        .employment
        .push(market_building.employment[0].clone());
    market_place.pops[1]
        .employment
        .push(crate::Employment::default());
    market_place.buildings.push(market_building);
    market_place.prices_milli.clone_from(&witness_prices);
    crate::tests::prepare_test_people(&mut market_place);
    crate::fixtures::settle_the_rest(&live_rules, &mut market_place, &["oats", "barley"]);
    crate::fixtures::spare(&live_rules, &mut market_place, 0, "oats", 0);
    crate::fixtures::spare(&live_rules, &mut market_place, 0, "barley", 10_000);
    crate::fixtures::spare(&live_rules, &mut market_place, 1, "oats", 10_000);
    let barley = crate::fixtures::good(&live_rules, "barley");
    market_place.prices_milli[barley] = market_place.prices_milli[oats];
    market_place.pops[1].stock[barley] = 0;
    let locks = crate::contracts::PlaceEstateLocks::default();
    let snapshot =
        crate::swap::PlaceMarketSnapshot::new(&live_rules, &market_place, None, &locks).unwrap();
    let funded_oats: u128 = snapshot.funded_orders()[0].iter().filter(|row| matches!(row.destination, crate::budget::Destination::BuildingInput { building: 0, good } if good == oats)).map(|row| row.funded).sum();
    assert!(funded_oats >= 20);
    let mut exchange = crate::fixtures::world(vec![market_place.clone()]);
    let standalone = crate::market::run_noon_market_traced(
        &live_rules,
        &mut exchange,
        std::slice::from_ref(&market_place.prices_milli),
        &BTreeMap::new(),
        0,
        None,
    )
    .unwrap();
    assert!(standalone.trace.iter().any(|fill| {
        fill.payment
            .iter()
            .any(|&(good, units)| good == oats && units >= 20)
    }));
    let mut market_world = crate::fixtures::world(vec![market_place]);
    let market_ledger =
        crate::fixtures::run_day_on(&live_rules, &mut market_world, date, &ground).unwrap();
    let market_day = market_ledger.places[0].daily.as_ref().unwrap();
    let market_raw = market_day
        .segments
        .iter()
        .find(|segment| segment.phase == crate::daily_ledger::Phase::Raw)
        .unwrap();
    assert_eq!(
        (
            market_raw.left["inputs opened"][iron],
            market_raw.left["inputs opened"][stone],
            market_raw.left["inputs opened"][wood]
        ),
        (0, 0, 0)
    );
    // Those extra inputs were bought after the morning choice and worked
    // in processing, rather than included in the chooser's valuation.
    assert!(market_ledger.recipe_inputs_opened[oats] >= ledger.recipe_inputs_opened[oats] + 20);
    assert!(market_day.reconciles(false));
}
