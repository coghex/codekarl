//! Whole-day recipe capacity test (moved from `ck-economy` in CK-924).

use std::collections::BTreeMap;

use super::*;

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
    let mut reversed = state.clone();
    reversed.places[0].prices_milli[beef] = 1000;
    reversed.places[0].prices_milli[milk] = 100_000;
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
        save_fixture_prices(fixture);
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
