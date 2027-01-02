//! Farms with ripe and growing levels.

use crate::forecast::joint_projection::{
    JointProjection, LookUpkeep, joint_projection_with_upkeep,
};
use ck_economy::fixtures::{farm_with, level, two_producers as fixture};
use ck_economy::fractions::Fraction;
use ck_economy::internal::hiring::staffed_production::definition;
use ck_economy::{
    DataError, EconomyState, FarmlandQuality, PlaceState, Rules, level_job_pools,
    working_method_levels,
};
use ck_sim::exact_ratio::ExactRatio;
use num_bigint::BigInt;

pub fn dense_gross(row: &[Fraction], prices: &[u64]) -> ExactRatio {
    row.iter()
        .zip(prices)
        .fold(ExactRatio::ZERO, |sum, (amount, &price)| {
            sum + amount.to_exact_ratio() * BigInt::from(price)
        })
}

pub fn mixed_fixture() -> (Rules, PlaceState) {
    let (mut rules, place) = fixture(1200, "oats");
    rules
        .seasons
        .insert("grain".into(), vec![0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1000]);
    let mut economy = EconomyState {
        places: vec![place],
        ..Default::default()
    };
    farm_with(
        &rules,
        &mut economy,
        vec![
            level(0, 0, Some("pasture"), 13),
            level(1, 0, Some("pasture"), 2),
        ],
    );
    let mut place = economy.places.remove(0);
    place.buildings[0].stock.fill(0);
    place.buildings[0].recipe_state.pantry_milli.clear();
    (rules, place)
}

pub fn projected(rules: &Rules, place: &PlaceState) -> Result<JointProjection, DataError> {
    let building = &place.buildings[0];
    let def = definition(rules, building)?;
    let pools = level_job_pools(def, &working_method_levels(building)?)?;
    let staffed = pools
        .iter()
        .map(|pool| ExactRatio::from(pool.places))
        .collect::<Vec<_>>();
    let reserved = vec![0; rules.goods.len()];
    let context = LookUpkeep {
        place,
        quality: &FarmlandQuality::uniform(1000),
        reserved: &reserved,
        spare: &[],
        salting: None,
    };
    joint_projection_with_upkeep(
        rules,
        building,
        def,
        &pools,
        &staffed,
        1000,
        768,
        12,
        &place.prices_milli,
        Some(&context),
        None,
    )
}
