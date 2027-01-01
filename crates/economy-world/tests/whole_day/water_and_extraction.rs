//! Whole days: water and extraction.

use super::*;

#[test]
fn bog_ore_and_brushwood_pay_for_the_month_worked() {
    let rules = level_rules();
    let mut state = shipped_production_fixture(&rules);
    state.places[0].buildings.truncate(1);
    for pop in &mut state.places[0].pops {
        pop.employment.truncate(1);
    }
    let farm = rules
        .buildings
        .iter()
        .find(|building| building.id == "farm")
        .unwrap();
    let method = farm
        .methods
        .iter()
        .position(|method| method.id == "bog_ore_digging")
        .unwrap();
    farm_with(
        &rules,
        &mut state,
        vec![level(0, u32::try_from(method).unwrap(), None, 13)],
    );
    let ore = good_at(&rules, "bog_ore");
    let brushwood = good_at(&rules, "brushwood");
    let digging = &farm.methods[method];
    assert_eq!(
        digging.annual_output["bog_ore"] * u64::from(rules.seasons["bog_ore"][4]) / 1000,
        2_190
    );
    assert_eq!(
        digging.annual_output["brushwood"] * u64::from(rules.seasons["bog_ore"][4]) / 1000,
        7
    );
    stock_fixture_upkeep(&rules, &mut state.places[0].buildings[0]);
    prepare_test_people(&mut state.places[0]);
    rehydrate_market_prices(&rules, &mut state).unwrap();
    for month in [4, 5, 10] {
        let mut day_state = state.clone();
        let ledger = run_daily_economy(
            &rules,
            &mut day_state,
            Date {
                year: 768,
                month,
                day: 15,
                hour: 12,
            },
        )
        .unwrap();
        if month == 5 {
            assert!(ledger.produced[ore] > 0);
            assert!(day_state.places[0].buildings[0].production_carries[method][brushwood] > 0);
        } else {
            assert_eq!((ledger.produced[ore], ledger.produced[brushwood]), (0, 0));
        }
    }
}
