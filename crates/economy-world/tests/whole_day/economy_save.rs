//! Whole days: economy save.

use super::*;

#[test]
fn daily_output_is_per_farm_and_survives_save() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let oats = good_at(&rules, "oats");
    rules.goods[oats].volume_ml = 1;
    rules.goods[oats].pop_limit_milli = 1_000_000;
    let mut state = shipped_production_fixture(&rules);
    let place = &mut state.places[0];
    place.buildings[1].levels = 0;
    place.buildings[1].method_levels.fill(0);
    place.pops[0].workers = 1000;
    let mut second = place.buildings[0].clone();
    second.employment[0] = Employment {
        sex_jobs: BTreeMap::new(),
        jobs: BTreeMap::from([("peasant_labour".into(), 5)]),
        workers: 5,
        labour: BTreeMap::new(),
    };
    place.buildings.push(second);
    for pop in &mut place.pops {
        pop.employment.push(Employment::default());
    }
    place.pops[0].employment[3] = place.buildings[3].employment[0].clone();
    sync_all_levels(&rules, &mut state);
    for index in [0, 3] {
        let building = &mut state.places[0].buildings[index];
        for record in &mut building.level_records {
            for account in record.unpaid_work.values_mut() {
                *account = bigint::Big::new(12 * 144_000);
            }
        }
    }
    prepare_test_people(&mut state.places[0]);
    rehydrate_market_prices(&rules, &mut state).unwrap();
    let mut first_only = state.clone();
    let mut second_only = state.clone();
    for record in &mut first_only.places[0].buildings[3].level_records {
        record.paused = true;
    }
    for record in &mut second_only.places[0].buildings[0].level_records {
        record.paused = true;
    }
    let date = Date {
        year: 768,
        month: 9,
        day: 15,
        hour: 12,
    };
    let ledger = run_daily_economy(&rules, &mut state, date).unwrap();
    let first_ledger = run_daily_economy(&rules, &mut first_only, date).unwrap();
    let second_ledger = run_daily_economy(&rules, &mut second_only, date).unwrap();
    let first = &state.places[0].buildings[0];
    let second = &state.places[0].buildings[3];
    let first_made = first_ledger.produced[oats];
    let second_made = second_ledger.produced[oats];
    assert!(first_made > 0 && second_made > 0);
    assert_ne!(first_made, second_made);
    assert_eq!(ledger.produced[oats], first_made + second_made);
    let loaded = EconomyState::from_bytes(&state.to_bytes().unwrap()).unwrap();
    assert_eq!(loaded.places[0].buildings[0].stock, first.stock);
    assert_eq!(loaded.places[0].buildings[3].stock, second.stock);
}

#[test]
fn economy_save_preserves_herds_and_recipe_output_carries_through_production() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let mut uninterrupted = shipped_production_fixture(&rules);
    uninterrupted.places[0].buildings[0]
        .recipe_state
        .output_milli
        .insert("cow_milk".into(), 456);
    prepare_test_people(&mut uninterrupted.places[0]);
    rehydrate_market_prices(&rules, &mut uninterrupted).unwrap();
    let bytes = uninterrupted.to_bytes().unwrap();
    let mut loaded = EconomyState::from_bytes(&bytes).unwrap();
    rehydrate_market_prices(&rules, &mut loaded).unwrap();
    assert_eq!(loaded.places[0].buildings[0].herds, [9, 6, 5, 0]);
    assert_eq!(
        loaded.places[0].buildings[0].recipe_state.output_milli["cow_milk"],
        456
    );
    let date = Date {
        year: 768,
        month: 1,
        day: 15,
        hour: 12,
    };
    let left = run_daily_economy(&rules, &mut uninterrupted, date).unwrap();
    let right = run_daily_economy(&rules, &mut loaded, date).unwrap();
    assert_eq!(right, left);
    assert_eq!(loaded, uninterrupted);
}
