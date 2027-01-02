//! Dairy inputs, spoilage, butter production and milk accounting tests.

use crate::fixtures::{flatten_pasture, good_at, shipped_production_fixture, shipped_rules};
use crate::{level_job_pools, recipe};
use std::collections::BTreeMap;

#[test]
fn butter_uses_pooled_production_path_for_milk_salt_and_byproduct() {
    use ck_sim::exact_ratio::ExactRatio;
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let mut state = shipped_production_fixture(&rules);
    let farm = rules
        .buildings
        .iter()
        .find(|building| building.id == "farm")
        .unwrap();
    let method = farm
        .methods
        .iter()
        .position(|method| method.id == "butter_making")
        .unwrap();
    let cow = good_at(&rules, "cow_milk");
    let salt = good_at(&rules, "sea_salt");
    let butter = good_at(&rules, "butter");
    let buttermilk = good_at(&rules, "buttermilk");
    let building = &mut state.places[0].buildings[0];
    building.level_records.truncate(1);
    building.level_records[0].method = u32::try_from(method).unwrap();
    building.level_records[0].ground = None;
    building.method_levels = vec![0; farm.methods.len()];
    building.method_levels[method] = 1;
    building.stock.fill(0);
    building.stock[cow] = 300;
    building.stock[salt] = 8;
    building.employment[0]
        .jobs
        .insert("peasant_labour".into(), 1);
    let pools = level_job_pools(farm, &building.method_levels).unwrap();
    let staffed = vec![ExactRatio::ONE];
    let prices: Vec<_> = rules.goods.iter().map(|good| good.base_price).collect();
    let mut output = vec![0; rules.goods.len()];
    let mut opened = output.clone();
    let mut slaughter = vec![0; rules.herd_species.len()];
    let mut heads = vec![ExactRatio::ZERO; rules.herd_species.len()];
    let mut nominal = vec![BTreeMap::new(); building.level_records.len()];
    recipe::settle_all_exact_with_nominal(
        &rules,
        farm,
        building,
        &pools,
        &staffed,
        1,
        30,
        1000,
        6,
        &prices,
        &mut output,
        &mut opened,
        &mut slaughter,
        &mut heads,
        &vec![Some(0); rules.herd_species.len()],
        None,
        None,
        None,
        Some(&mut nominal),
        None,
        None,
    )
    .unwrap();
    assert_eq!((output[butter], output[buttermilk]), (0, 0));
    assert_eq!(nominal[0]["butter"], ExactRatio::from(120));
    assert_eq!(nominal[0]["buttermilk"], ExactRatio::from(240));
    let reduced =
        ck_economy_herds_upkeep::upkeep::reduce_outputs(&nominal, &[ExactRatio::ONE]).unwrap();
    for (id, milli) in reduced {
        recipe::credit_output(&rules, building, &mut output, &id, milli).unwrap();
    }
    assert_eq!((output[butter], output[buttermilk]), (120, 240));
    assert_eq!((opened[cow], opened[salt]), (300, 8));
    assert_eq!(building.recipe_state.pantry_milli["sea_salt"], 500);
}

#[test]
fn constrained_butter_pool_fills_levels_in_record_order() {
    use ck_sim::exact_ratio::ExactRatio;
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let mut state = shipped_production_fixture(&rules);
    let farm = rules
        .buildings
        .iter()
        .find(|building| building.id == "farm")
        .unwrap();
    let method = farm
        .methods
        .iter()
        .position(|method| method.id == "butter_making")
        .unwrap();
    let cow = good_at(&rules, "cow_milk");
    let salt = good_at(&rules, "sea_salt");
    let building = &mut state.places[0].buildings[0];
    building.level_records.truncate(1);
    building.level_records[0].method = u32::try_from(method).unwrap();
    building.level_records[0].ground = None;
    let mut second = building.level_records[0].clone();
    second.number = 1;
    building.level_records.push(second);
    building.method_levels = vec![0; farm.methods.len()];
    building.method_levels[method] = 2;
    building.stock.fill(0);
    building.stock[cow] = 50;
    building.stock[salt] = 2;
    let pools = level_job_pools(farm, &building.method_levels).unwrap();
    let staffed = vec![ExactRatio::from(2)];
    let prices = rules
        .goods
        .iter()
        .map(|good| good.base_price)
        .collect::<Vec<_>>();
    let mut output = vec![0; rules.goods.len()];
    let mut opened = output.clone();
    let mut slaughter = vec![0; rules.herd_species.len()];
    let mut heads = vec![ExactRatio::ZERO; rules.herd_species.len()];
    let mut nominal = vec![BTreeMap::new(); 2];
    recipe::settle_all_exact_with_nominal(
        &rules,
        farm,
        building,
        &pools,
        &staffed,
        1,
        1,
        1000,
        6,
        &prices,
        &mut output,
        &mut opened,
        &mut slaughter,
        &mut heads,
        &vec![Some(0); rules.herd_species.len()],
        None,
        None,
        None,
        Some(&mut nominal),
        None,
        None,
    )
    .unwrap();
    assert_eq!(nominal[0]["butter"], ExactRatio::from_signed(25, 2));
    assert_eq!(nominal[1]["butter"], ExactRatio::from_signed(15, 2));
    assert_eq!(nominal[0]["buttermilk"], ExactRatio::from(25));
    assert_eq!(nominal[1]["buttermilk"], ExactRatio::from(15));
}
