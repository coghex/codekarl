//! Whole days: level paydays.

use super::*;

fn two_year_end_rules() -> Rules {
    let mut rules = level_rules();
    rules.seasons.insert(
        "grain".to_owned(),
        vec![500, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 500],
    );
    rules
}

#[test]
fn two_paydays_in_a_row_pay_by_the_count_and_the_stored_number_follows() {
    let rules = two_year_end_rules();
    let oats = good_at(&rules, "oats");
    let run = |paydays: u8| {
        let mut state = shipped_production_fixture(&rules);
        farm_with(
            &rules,
            &mut state,
            vec![level(0, 0, Some("pasture"), paydays)],
        );
        stock_fixture_upkeep(&rules, &mut state.places[0].buildings[0]);
        prepare_test_people(&mut state.places[0]);
        rehydrate_market_prices(&rules, &mut state).unwrap();
        let mut paid = Vec::new();
        for (year, month) in [(768, 12), (769, 1)] {
            let before = state.clone();
            let ledger = run_daily_economy(
                &rules,
                &mut state,
                Date {
                    year,
                    month,
                    day: 1,
                    hour: 12,
                },
            )
            .unwrap();
            let building = &state.places[0].buildings[0];
            let carry = |s: &EconomyState| s.places[0].buildings[0].production_carries[0][oats];
            let denominator = daily_production::TICKS_PER_UNIT;
            paid.push((
                u128::from(ledger.produced[oats]) * denominator + carry(&state) - carry(&before),
                building.level_records[0].paydays,
            ));
        }
        paid
    };
    // A whole payday of a mature level: twelve twelfths. Everything else is counted against it.
    let whole = run(12)[0].0;
    assert!(whole > 0);
    for (paydays, twelfths, after) in [
        (2, [2, 3], [3, 4]),
        (0, [0, 1], [1, 2]),
        (12, [12, 12], [13, 13]),
        (13, [12, 12], [13, 13]),
    ] {
        let paid = run(paydays);
        assert!(
            (paid[0].0 * 12).abs_diff(whole * twelfths[0]) <= 12,
            "paydays {paydays}, December"
        );
        assert!(
            (paid[1].0 * 12).abs_diff(whole * twelfths[1]) <= 12,
            "paydays {paydays}, January"
        );
        assert_eq!([paid[0].1, paid[1].1], after, "paydays {paydays}");
    }
}

#[test]
fn herd_products_do_not_depend_on_paydays() {
    let rules = two_year_end_rules();
    let run = |paydays: u8| {
        let mut state = shipped_production_fixture(&rules);
        farm_with(
            &rules,
            &mut state,
            vec![level(0, 0, Some("pasture"), paydays)],
        );
        let ledger = run_closing_payday(&rules, &mut state, SEPTEMBER_DAY).unwrap();
        let farm = state.places[0].buildings[0].clone();
        (
            ledger.herd_births,
            ledger.herd_deaths,
            ledger.herd_slaughter,
            farm.herds,
            farm.herd_product_carries,
        )
    };
    assert_eq!(run(0), run(13));
    assert_eq!(run(2), run(13));
}

#[test]
fn a_building_without_levels_has_no_carries_and_the_step_passes_it() {
    let rules = level_rules();
    let mut state = shipped_production_fixture(&rules);
    farm_with(&rules, &mut state, Vec::new());
    let farm = &mut state.places[0].buildings[0];
    farm.production_carries.clear();
    farm.method_suitability.clear();
    farm.herds.clear();
    farm.herd_birth_carries.clear();
    farm.herd_death_carries.clear();
    farm.herd_grazing_sums.clear();
    validate_level_records(&rules, &state).unwrap();
    run_closing_payday(&rules, &mut state, SEPTEMBER_DAY).unwrap();
    assert!(state.places[0].buildings[0].production_carries.is_empty());
    // A fixed-tick carry survives when all places leave the method (CK-519 §5.1).
    let farm = &mut state.places[0].buildings[0];
    farm.production_carries = vec![vec![0; rules.goods.len()]; 4];
    farm.production_carries[0][good_at(&rules, "oats")] = 1;
    validate_level_records(&rules, &state).unwrap();
    let loaded = EconomyState::from_bytes(&state.to_bytes().unwrap()).unwrap();
    assert_eq!(
        loaded.places[0].buildings[0].production_carries[0][good_at(&rules, "oats")],
        1
    );
}
