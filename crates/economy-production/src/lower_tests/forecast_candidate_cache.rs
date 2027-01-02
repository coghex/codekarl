//! Raw goods of a building for its own recipes.

use crate::fixtures::{good, two_producers as fixture};
use crate::forecast::joint_projection::{LookUpkeep, joint_projection_with_upkeep};
use crate::forecast::monthly_forecasts::prime_forecast_raw;
use crate::recipe::monthly_projection::monthly_recipe_projection;
use ck_economy::bigint::Big;
use ck_economy::{FarmlandQuality, Recipe, RecipeInput, level_job_pools};
use ck_sim::exact_ratio::ExactRatio;
use std::collections::BTreeMap;

#[test]
fn ck519_forecast_makes_own_raw_input_available_to_its_recipe() {
    let (mut rules, mut place) = fixture(100, "oats");
    rules.seasons.insert("grain".into(), vec![1000; 12]);
    let farm = rules
        .buildings
        .iter_mut()
        .find(|kind| kind.id == "farm")
        .unwrap();
    farm.methods[0].annual_output = BTreeMap::from([("oats".into(), 1000)]);
    farm.methods[0].producer = Some(farm.methods[0].jobs[0].id.clone());
    farm.methods[0].recipes = vec![Recipe {
        input: RecipeInput::Good("oats".into()),
        input_units: 1,
        input_denominator: 1,
        extra_inputs: vec![],
        physical_byproducts: vec![],
        work_milli: 1000,
        outputs_milli: BTreeMap::from([("mead".into(), 1000)]),
        season: None,
    }];
    let definition = rules
        .buildings
        .iter()
        .find(|kind| kind.id == "farm")
        .unwrap();
    let oats = good(&rules, "oats");
    place.buildings[0].stock.fill(0);
    let mut source = place.buildings[0].clone();
    prime_forecast_raw(
        &rules,
        &place,
        definition,
        &mut source,
        1,
        &FarmlandQuality::uniform(1000),
        None,
    )
    .unwrap();
    assert!(source.stock[oats] > 0);
    assert_eq!(place.buildings[0].stock[oats], 0);
    let projected = monthly_recipe_projection(
        &rules,
        definition,
        &source,
        1,
        31,
        &place.prices_milli,
        None,
    )
    .unwrap();
    assert!(
        projected.nominal[0]
            .get("mead")
            .is_some_and(|amount| amount > &ExactRatio::ZERO)
    );
    let building = &place.buildings[0];
    let pools = level_job_pools(definition, &building.method_levels).unwrap();
    let staffed = pools
        .iter()
        .map(|pool| ExactRatio::from(pool.places))
        .collect::<Vec<_>>();
    let reserved = vec![0; rules.goods.len()];
    let look = LookUpkeep {
        place: &place,
        quality: &FarmlandQuality::uniform(1000),
        reserved: &reserved,
        spare: &[],
        salting: None,
    };
    let annual = joint_projection_with_upkeep(
        &rules,
        building,
        definition,
        &pools,
        &staffed,
        1000,
        768,
        1,
        &place.prices_milli,
        Some(&look),
        None,
    )
    .unwrap();
    let mead = good(&rules, "mead");
    assert!(annual.output[mead].numerator != Big::new(0));
}
