//! Whole-day fuel balance test (moved from `ck-economy` in CK-924).

use super::*;

#[test]
fn fuel_burn_on_first_closes_the_previous_month_window() {
    let mut rules = shipped_rules();
    for kind in &mut rules.pop_types {
        kind.births_pm_year = 0;
        kind.worker_deaths_pm_year = 0;
        kind.dependent_deaths_pm_year = 0;
    }
    flatten_pasture(&mut rules);
    let mut state = shipped_production_fixture(&rules);
    let place = &mut state.places[0];
    place.pops.truncate(1);
    place.buildings.clear();
    place.pops[0].employment.clear();
    place.pops[0].workers = 0;
    place.pops[0].dependents = 1;
    place.pops[0].consumption.pantry_hunger_centi = vec![0; rules.goods.len()];
    place.pops[0].consumption.ticking_carries = vec![0; rules.goods.len()];
    place.pops[0].consumption.hearth_milli = 20;
    place.pops[0].consumption.fuel_need_month = 20;
    place.pops[0].consumption.fuel_burned_month = 0;
    place.prices_milli = rules.goods.iter().map(|g| g.base_price * 1000).collect();
    place.price_drift_carries = vec![0; rules.goods.len()];
    run_daily_economy(
        &rules,
        &mut state,
        Date {
            year: 768,
            month: 1,
            day: 1,
            hour: 12,
        },
    )
    .unwrap();
    let pop = &state.places[0].pops[0];
    assert_eq!(
        (
            pop.consumption.fuel_need_month,
            pop.consumption.fuel_burned_month
        ),
        (0, 0)
    );
    // Fuel no longer applies a monthly death rate; exposure is handled by
    // the hourly cold plan instead.
    assert_eq!(pop.consumption.fuel_death_carry, 0);
}
