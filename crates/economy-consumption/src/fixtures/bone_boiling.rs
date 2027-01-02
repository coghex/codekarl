//! A farm that boils bones, its morning and its noon (CK-809).

use crate::daily_stage::morning_planning::{BuildingMorning, plan_place_morning};
use ck_economy::contracts::ContractBook;
use ck_economy::fixtures::bone_boiling::good;
use ck_economy::internal::consumption::total_stored_goods;
use ck_economy::{PlaceState, Rules, level_job_pools};
use ck_economy_production::daily_recipe::recipe_credit_rates;

/// The morning's plan with every job of the farm filled for the day.
pub fn morning(rules: &Rules, place: &PlaceState) -> BuildingMorning {
    let definition = rules.buildings.iter().find(|kind| kind.id == "farm");
    let levels = &place.buildings[0].method_levels;
    let pools = level_job_pools(definition.unwrap(), levels).unwrap();
    let today = pools
        .iter()
        .map(|pool| ((0, 0, pool.job.id.clone()), pool.places * 1_000_000))
        .collect();
    let (book, prices) = (ContractBook::default(), &place.prices_milli);
    let plans = plan_place_morning(rules, place, &book, prices, 6, &today);
    plans.unwrap().remove(0)
}

pub fn noon(rules: &Rules, place: &mut PlaceState, plan: &mut BuildingMorning) {
    let definition = rules.buildings.iter().find(|kind| kind.id == "farm");
    let rates = recipe_credit_rates(rules, definition.unwrap()).unwrap();
    let factors = vec![1000; place.buildings[0].level_records.len()];
    let prices = place.prices_milli.clone();
    plan.process_reserved(rules, place, 0, &prices, 6, &factors, &rates)
        .unwrap();
}

/// A whole noon at the farm: what it made of tallow, for whoever has it now.
pub fn boil(rules: &Rules, place: &mut PlaceState) -> u64 {
    let tallow = good(rules, "tallow");
    let before = total_stored_goods(rules, place).unwrap()[tallow];
    let mut plan = morning(rules, place);
    noon(rules, place, &mut plan);
    total_stored_goods(rules, place).unwrap()[tallow] - before
}

pub fn whole(rules: &Rules, place: &PlaceState, id: &str) -> u64 {
    place.buildings[0].stock[good(rules, id)]
}
