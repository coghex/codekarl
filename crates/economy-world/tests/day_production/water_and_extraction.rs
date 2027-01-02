//! Whole-day water and extraction test (moved from `ck-economy` in CK-924).

use ck_economy_production::internal::testing::check_production_carries;

use super::*;

#[test]
fn carried_bog_ore_scales_every_output_with_fractional_carry() {
    let rules = level_rules();
    let mut state = shipped_production_fixture(&rules);
    state.places[0].buildings.truncate(1);
    for pop in &mut state.places[0].pops {
        pop.employment.truncate(1);
    }
    let def = rules
        .buildings
        .iter()
        .find(|item| item.id == "farm")
        .unwrap();
    let method = def
        .methods
        .iter()
        .position(|item| item.id == "bog_ore_digging")
        .unwrap();
    farm_with(
        &rules,
        &mut state,
        vec![level(0, u32::try_from(method).unwrap(), None, 13)],
    );
    let ore = good_at(&rules, "bog_ore");
    let brushwood = good_at(&rules, "brushwood");
    stock_fixture_upkeep(&rules, &mut state.places[0].buildings[0]);
    prepare_test_people(&mut state.places[0]);
    rehydrate_market_prices(&rules, &mut state).unwrap();
    let run = |factor: u16| {
        let mut day = state.clone();
        day.places[0].buildings[0].level_records[0].ore_factor_pm = factor;
        let ledger = run_daily_economy(
            &rules,
            &mut day,
            Date {
                year: 768,
                month: 5,
                day: 15,
                hour: 12,
            },
        )
        .unwrap();
        let building = &day.places[0].buildings[0];
        check_production_carries(&rules, def, building, "fixture").unwrap();
        [ore, brushwood].map(|good| {
            u128::from(ledger.produced[good]) * daily_production::TICKS_PER_UNIT
                + building.production_carries[method][good]
        })
    };
    let full = run(1000);
    let scaled = run(766);
    for index in 0..2 {
        assert!(scaled[index] > 0);
        assert!(
            (scaled[index] * 1000).abs_diff(full[index] * 766) <= 1000,
            "daily tick floor"
        );
    }
}
