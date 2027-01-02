//! Felling camps near and far, and their prices.

use crate::daily_production::carry_and_day_yields::TICKS_PER_UNIT;
use crate::daily_production::raw_accrual_and_staffing::accrue_raw_good;
use crate::fixtures::{add_building, good_at, level, place, shipped};
use ck_economy::internal::hiring::staffed_production::definition;
use ck_economy::ore_claims::SavedOreClaim;
use ck_economy::population::Sex;
use ck_economy::{BuildingState, FarmlandQuality, PlaceState, Rules, level_job_pools};
use ck_sim::Date;
use std::collections::BTreeMap;

pub fn claim(own: u64, cells: &[u32]) -> SavedOreClaim {
    SavedOreClaim {
        local_pm: own,
        cells: cells.to_vec(),
    }
}

/// What a level makes of a good in a whole year at full staffing, from the day's production.
pub fn made_in_a_year(rules: &Rules, building: &BuildingState, method: usize, id: &str) -> u64 {
    let def = definition(rules, building).unwrap();
    let good = good_at(rules, id);
    let (annual, fixed) = def.methods[method].annual_output.get(id).map_or_else(
        || (def.methods[method].byproducts[id], true),
        |annual| (*annual, false),
    );
    let days = level_job_pools(def, &building.method_levels)
        .unwrap()
        .iter()
        .map(|pool| ((0, 0, pool.job.id.clone()), pool.places * 1_000_000))
        .collect();
    let mut building = building.clone();
    let full = vec![1000; building.level_records.len()];
    let mut made = 0;
    let mut dates = 0_u128;
    for month in 1..=12 {
        for day in 1..=ck_sim::days_in_month(769, month).unwrap() {
            dates += 1;
            made += accrue_raw_good(
                rules,
                def,
                &mut building,
                0,
                method,
                good,
                annual,
                fixed,
                &FarmlandQuality::uniform(rules.fertility_reference_pm),
                Date {
                    year: 769,
                    month,
                    day,
                    hour: 0,
                },
                &days,
                &full,
                0,
            )
            .unwrap();
        }
    }
    // Each day floors less than one tick.
    let carry = building.production_carries[method][good] + dates;
    made + u64::from(carry >= TICKS_PER_UNIT)
}

pub const OWNER: usize = 0;

/// A camp of the peasants with one level whose November is worth 1,000 at the place itself, half of it a by-product, and
/// ten fellers from the household `fellers`, at an offer of 60 each. Tools cost nothing and none are missing.
pub fn camp(fellers: usize, factor_pm: u16) -> (Rules, PlaceState) {
    let mut rules = shipped();
    let method = &mut rules
        .buildings
        .iter_mut()
        .find(|def| def.id == "lumber_camp")
        .unwrap()
        .methods[0];
    method.annual_output = BTreeMap::from([("hardwood".into(), 2)]);
    method.byproducts = BTreeMap::from([("brushwood".into(), 2)]);
    let mut place = place(&rules, 3);
    let index = add_building(&rules, &mut place, "lumber_camp", 1);
    assert_eq!(index, 0);
    place.prices_milli.fill(0);
    set_prices(&rules, &mut place, 1000);
    let building = &mut place.buildings[0];
    building.units = 5;
    building.method_levels = vec![1];
    let mut record = level(0, 0, Some("forest"), 13);
    record.ore_factor_pm = factor_pm;
    building.level_records = vec![record].into();
    building.heir = Some(u32::try_from(OWNER).unwrap());
    building.wage_offers = BTreeMap::from([("fellers".into(), 60)]);
    building
        .recipe_state
        .pantry_milli
        .insert("iron_tools".into(), 1000);
    assert!(building.employment[fellers].add_sex_job("fellers", Sex::Man, 10));
    place.pops[fellers].employment[0] = building.employment[fellers].clone();
    (rules, place)
}

/// The price of what the camp makes: its level's month at the place itself.
pub fn set_prices(rules: &Rules, place: &mut PlaceState, price: u64) {
    for good in ["hardwood", "brushwood"] {
        place.prices_milli[good_at(rules, good)] = price;
    }
}

/// The camp with no tools at all, which makes half, and nothing to pay for them.
pub fn camp_without_tools(fellers: usize, factor_pm: u16) -> (Rules, PlaceState) {
    let (rules, mut place) = camp(fellers, factor_pm);
    place.buildings[0].recipe_state.pantry_milli.clear();
    (rules, place)
}
