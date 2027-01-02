//! Begun units through paydays.

use crate::daily_production::carry_and_day_yields::TICKS_PER_UNIT;
use crate::fixtures::{good_at, two_producers as fixture};
use crate::production_validation::check_production_carries;
use crate::recipe::pooled_settlement::settle_all_exact;
use ck_economy::{Recipe, RecipeInput, RecipeState, level_job_pools};
use ck_sim::Canonical;
use ck_sim::exact_ratio::ExactRatio;
use std::collections::BTreeMap;

#[test]
fn fractional_good_inputs_survive_across_paydays() {
    let (mut rules, mut place) = fixture(100, "oats");
    let input = rules
        .goods
        .iter()
        .position(|item| item.id == "oats")
        .unwrap();
    let output_good = rules
        .goods
        .iter()
        .position(|item| item.id == "beef")
        .unwrap();
    let index = rules
        .buildings
        .iter()
        .position(|item| item.id == "farm")
        .unwrap();
    let mut method = rules.buildings[index].methods[0].clone();
    method.id = "fractional_goods".into();
    method.resource = "none".into();
    method.annual_output.clear();
    method.score_share_pm.clear();
    method.producer = Some("peasant_labour".into());
    method.recipes = vec![Recipe {
        input_units: 1,
        input_denominator: 1,
        extra_inputs: Vec::new(),
        physical_byproducts: Vec::new(),
        input: RecipeInput::Good("oats".into()),
        work_milli: 1000,
        outputs_milli: BTreeMap::from([("beef".into(), 1000)]),
        season: None,
    }];
    let method_index = rules.buildings[index].methods.len();
    rules.buildings[index].methods.push(method);
    let def = &rules.buildings[index];
    let building = &mut place.buildings[0];
    building.level_records[0].method = u32::try_from(method_index).unwrap();
    building.level_records[0].ground = None;
    building.method_levels = vec![0; def.methods.len()];
    building.method_levels[method_index] = 1;
    building.stock.fill(0);
    building.stock[input] = 1;
    let pools = level_job_pools(def, &building.method_levels).unwrap();
    let staff = vec![ExactRatio::from_signed(1, 3)];
    let mut prices = vec![0; rules.goods.len()];
    prices[output_good] = 1000;
    let mut output = vec![0; rules.goods.len()];
    let mut opened = output.clone();
    let mut slaughter = vec![0; rules.herd_species.len()];
    let mut head_months = vec![ExactRatio::ZERO; rules.herd_species.len()];
    let soft = vec![Some(0); rules.herd_species.len()];
    for month in 0..3 {
        settle_all_exact(
            &rules,
            def,
            building,
            &pools,
            &staff,
            1,
            1,
            1000,
            1,
            &prices,
            &mut output,
            &mut opened,
            &mut slaughter,
            &mut head_months,
            &soft,
            None,
            None,
            None,
        )
        .unwrap();
        if month == 1 {
            let mut bytes = Vec::new();
            building.recipe_state.encode(&mut bytes).unwrap();
            building.recipe_state = RecipeState::decode(&mut ck_sim::Reader::new(&bytes)).unwrap();
        }
    }
    assert_eq!(
        (opened[input], building.stock[input], output[output_good]),
        (1, 0, 1)
    );
}

#[test]
fn fractional_butcher_days_survive_across_paydays() {
    let (mut rules, mut place) = fixture(100, "oats");
    let cattle = rules
        .herd_species
        .iter()
        .position(|item| item.animal == "cattle")
        .unwrap();
    let beef = rules
        .goods
        .iter()
        .position(|item| item.id == "beef")
        .unwrap();
    let index = rules
        .buildings
        .iter()
        .position(|item| item.id == "farm")
        .unwrap();
    let method = rules.buildings[index]
        .methods
        .iter()
        .position(|item| item.id == "butchering")
        .unwrap();
    let recipes = &mut rules.buildings[index].methods[method].recipes;
    recipes
        .retain(|item| matches!(&item.input, RecipeInput::Butcher(species) if species == "cattle"));
    let def = &rules.buildings[index];
    let building = &mut place.buildings[0];
    building.level_records[0].method = u32::try_from(method).unwrap();
    building.level_records[0].ground = None;
    building.method_levels.fill(0);
    building.method_levels[method] = 1;
    building.herds.fill(0);
    building.herds[cattle] = 1;
    building.recipe_state.culture = Some("connachta".into());
    let pools = level_job_pools(def, &building.method_levels).unwrap();
    let staff = vec![ExactRatio::from_signed(1, 3)];
    let mut prices = vec![0; rules.goods.len()];
    prices[beef] = 1000;
    let mut output = vec![0; rules.goods.len()];
    let mut opened = output.clone();
    let mut slaughter = vec![0; rules.herd_species.len()];
    let mut head_months = vec![ExactRatio::ZERO; rules.herd_species.len()];
    let soft = vec![Some(0); rules.herd_species.len()];
    for month in 0..6 {
        settle_all_exact(
            &rules,
            def,
            building,
            &pools,
            &staff,
            1,
            1,
            1000,
            1,
            &prices,
            &mut output,
            &mut opened,
            &mut slaughter,
            &mut head_months,
            &soft,
            None,
            None,
            None,
        )
        .unwrap();
        if month == 1 {
            let mut bytes = Vec::new();
            building.recipe_state.encode(&mut bytes).unwrap();
            building.recipe_state = RecipeState::decode(&mut ck_sim::Reader::new(&bytes)).unwrap();
        }
    }
    assert_eq!(output[beef], 220);
    assert!(building.recipe_state.work_in_hand.is_empty());
}

#[test]
fn ck519_fixed_carry_is_valid_even_with_no_working_places() {
    let (rules, mut place) = fixture(100, "oats");
    let definition = rules
        .buildings
        .iter()
        .find(|kind| kind.id == "farm")
        .unwrap();
    let oats = good_at(&rules, "oats");
    let building = &mut place.buildings[0];
    for record in &mut building.level_records {
        record.paused = true;
    }
    building.production_carries[0][oats] = TICKS_PER_UNIT - 1;
    check_production_carries(&rules, definition, building, "fixture").unwrap();
    building.production_carries[0][oats] += 1;
    assert!(check_production_carries(&rules, definition, building, "fixture").is_err());
}
