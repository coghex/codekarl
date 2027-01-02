//! A monastery that boils soap and bones, its morning and its noon (CK-820).

use crate::daily_stage::morning_planning::{BuildingMorning, plan_place_morning};
use ck_economy::contracts::ContractBook;
use ck_economy::fixtures::{add_building, good_at, own, place, prepare_test_people, sync_levels};
use ck_economy::fuel::fuel_year_target;
use ck_economy::internal::consumption::total_stored_goods;
use ck_economy::{PlaceState, Rules, level_job_pools};
use ck_economy_production::daily_recipe::recipe_credit_rates;

pub fn monastery_with_boiler(
    rules: &Rules,
    clergy_people: u64,
    stock: &[(&str, u64)],
) -> PlaceState {
    let mut place = place(rules, 1);
    place.pops.truncate(1);
    place.pops[0].kind = "clergy".into();
    place.pops[0].workers = clergy_people;
    place.pops[0].dependents = 0;
    place.pops[0].employment.clear();
    place.pops[0].stock.fill(0);
    place.pops[0].consumption.comfort_milli = 0;
    let m = add_building(rules, &mut place, "monastery", 1);
    own(&mut place, m, 0, 1);
    let kind = rules
        .buildings
        .iter()
        .find(|k| k.id == "monastery")
        .unwrap();
    let boiler = kind
        .methods
        .iter()
        .position(|method| method.id == "bone_boiling")
        .unwrap();
    let building = &mut place.buildings[m];
    building.method_levels.fill(0);
    building.method_levels[boiler] = 1;
    sync_levels(rules, building);
    building.stock.fill(0);
    for &(id, units) in stock {
        building.stock[good_at(rules, id)] = units;
    }
    // The lamps have light opened for more than a month, so that no store is kept for them (CK-801).
    building.recipe_state.church_light = 1_000_000_000;
    prepare_test_people(&mut place);
    let heat = fuel_year_target(rules, &place, &place.pops[0]).unwrap();
    place.pops[0].consumption.hearth_milli =
        u64::try_from(heat * u128::from(rules.fuel_near_pm) / 1000).unwrap();
    place
}

pub fn boil_day_morning(rules: &Rules, place: &PlaceState) -> BuildingMorning {
    let definition = rules
        .buildings
        .iter()
        .find(|k| k.id == place.buildings[0].kind)
        .unwrap();
    let pools = level_job_pools(definition, &place.buildings[0].method_levels).unwrap();
    let today = pools
        .iter()
        .map(|pool| ((0, 0, pool.job.id.clone()), pool.places * 1_000_000))
        .collect();
    let book = ContractBook::default();
    plan_place_morning(rules, place, &book, &place.prices_milli, 6, &today)
        .unwrap()
        .remove(0)
}

pub fn boil_day_noon(
    rules: &Rules,
    place: &mut PlaceState,
    plan: &mut BuildingMorning,
) -> Vec<u64> {
    let definition = rules
        .buildings
        .iter()
        .find(|k| k.id == place.buildings[0].kind)
        .unwrap();
    let rates = recipe_credit_rates(rules, definition).unwrap();
    let factors = vec![1000; place.buildings[0].level_records.len()];
    let prices = place.prices_milli.clone();
    plan.process_reserved(rules, place, 0, &prices, 6, &factors, &rates)
        .unwrap();
    total_stored_goods(rules, place).unwrap()
}
