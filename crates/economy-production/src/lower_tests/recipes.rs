//! Tests for recipes.

use crate::fixtures::{flatten_pasture, good_at, shipped_production_fixture, shipped_rules};
use crate::{level_job_pools, recipe};
use ck_economy::internal::production_tests::staffed_production::pool_staffing;

#[test]
fn mead_batch_consumes_three_honey_and_makes_one_gallon_exactly() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let mut state = shipped_production_fixture(&rules);
    let farm = rules.buildings.iter().find(|b| b.id == "farm").unwrap();
    let index = farm
        .methods
        .iter()
        .position(|m| m.id == "mead_making")
        .unwrap();
    let honey = good_at(&rules, "honey");
    let mead = good_at(&rules, "mead");
    let building = &mut state.places[0].buildings[0];
    building.level_records.truncate(1);
    building.level_records[0].method = u32::try_from(index).unwrap();
    building.level_records[0].ground = None;
    building.method_levels = vec![0; farm.methods.len()];
    building.method_levels[index] = 1;
    building.stock.fill(0);
    building.stock[honey] = 3;
    building.employment[0]
        .jobs
        .insert("peasant_labour".into(), 1);
    let pools = level_job_pools(farm, &building.method_levels).unwrap();
    let staffed = pool_staffing(&pools, &building.employment, &[0, 0, 0], 1).unwrap();
    let staffed = staffed
        .iter()
        .map(|n| ck_sim::exact_ratio::ExactRatio::from(*n))
        .collect::<Vec<_>>();
    let mut prices = vec![0; rules.goods.len()];
    prices[honey] = 120;
    prices[mead] = 450;
    let values = recipe::monthly_recipe_values(&rules, farm, building, 1, 1, &prices).unwrap();
    assert_eq!(values[0], ck_sim::exact_ratio::ExactRatio::from(90));
    let mut output = vec![0; rules.goods.len()];
    let mut opened = output.clone();
    let mut slaughter = vec![0; rules.herd_species.len()];
    let mut heads = vec![ck_sim::exact_ratio::ExactRatio::ZERO; rules.herd_species.len()];
    recipe::settle_all_exact(
        &rules,
        farm,
        building,
        &pools,
        &staffed,
        1,
        1,
        1000,
        1,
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
        (opened[honey], building.stock[honey], output[mead]),
        (3, 0, 1)
    );
}

#[test]
fn brewing_draws_barley_and_makes_eight_ale() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let mut state = shipped_production_fixture(&rules);
    let farm = rules.buildings.iter().find(|b| b.id == "farm").unwrap();
    let index = farm.methods.iter().position(|m| m.id == "brewing").unwrap();
    let barley = good_at(&rules, "barley");
    let ale = good_at(&rules, "ale");
    let building = &mut state.places[0].buildings[0];
    building.level_records.truncate(1);
    building.level_records[0].method = u32::try_from(index).unwrap();
    building.level_records[0].ground = None;
    building.method_levels = vec![0; farm.methods.len()];
    building.method_levels[index] = 1;
    building.stock.fill(0);
    building.stock[barley] = 1;
    building.employment[0]
        .jobs
        .insert("peasant_labour".into(), 1);
    let pools = level_job_pools(farm, &building.method_levels).unwrap();
    let staffed = pool_staffing(&pools, &building.employment, &[0, 0, 0], 1).unwrap();
    let staffed = staffed
        .iter()
        .map(|n| ck_sim::exact_ratio::ExactRatio::from(*n))
        .collect::<Vec<_>>();
    let mut prices = vec![0; rules.goods.len()];
    prices[barley] = 120;
    prices[ale] = 60;
    let values = recipe::monthly_recipe_values(&rules, farm, building, 1, 1, &prices).unwrap();
    assert_eq!(values[0], ck_sim::exact_ratio::ExactRatio::from(360));
    let mut output = vec![0; rules.goods.len()];
    let mut opened = output.clone();
    let mut slaughter = vec![0; rules.herd_species.len()];
    let mut heads = vec![ck_sim::exact_ratio::ExactRatio::ZERO; rules.herd_species.len()];
    recipe::settle_all_exact(
        &rules,
        farm,
        building,
        &pools,
        &staffed,
        1,
        1,
        1000,
        1,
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
        (opened[barley], building.stock[barley], output[ale]),
        (1, 0, 8)
    );
}
