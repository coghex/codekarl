//! Tests for level paydays.

use super::*;

#[test]
fn paused_growing_level_freezes_through_payday_then_reopens_at_first_payday() {
    let rules = level_rules();
    let mut state = shipped_production_fixture(&rules);
    let mut paused = level(1, 0, Some("pasture"), 4);
    paused.paused = true;
    paused.paydays_at_pause = Some(4);
    paused.paused_month = Some((767, 12));
    farm_with(
        &rules,
        &mut state,
        vec![level(0, 0, Some("pasture"), 13), paused],
    );
    state.places[0].prices_milli.fill(0);
    state.places[0].pops[0].workers = state.places[0].buildings[0].employment[0].workers;
    prepare_test_people(&mut state.places[0]);
    rehydrate_market_prices(&rules, &mut state).unwrap();
    let january = Date {
        month: 1,
        day: 15,
        ..SEPTEMBER_DAY
    };
    let offers: Vec<_> = state.places[0]
        .buildings
        .iter()
        .map(|b| b.wage_offers.clone())
        .collect();
    run_daily_economy(&rules, &mut state, january).unwrap();
    let record = &state.places[0].buildings[0].level_records[1];
    assert!(record.paused);
    assert_eq!(record.paydays, 4);
    assert!(
        record
            .unpaid_work
            .values()
            .all(|account| *account == bigint::Big::default())
    );
    assert!(
        state.places[0].buildings[0].level_records[0]
            .unpaid_work
            .values()
            .any(|account| *account != bigint::Big::default())
    );
    state.places[0].prices_milli.fill(1000);
    for (building, offers) in state.places[0].buildings.iter_mut().zip(offers) {
        building.wage_offers = offers;
        let definition = rules
            .buildings
            .iter()
            .find(|def| def.id == building.kind)
            .unwrap();
        for job in definition.methods.iter().flat_map(|method| &method.jobs) {
            building.wage_offers.entry(job.id.clone()).or_insert(0);
        }
    }
    state.places[0].buildings[0]
        .wage_offers
        .values_mut()
        .for_each(|offer| *offer = 0);
    switching::monthly_pause_seeded(
        &rules,
        &mut state.places[0],
        january,
        &FarmlandQuality::uniform(1000),
        0,
        None,
        None,
    )
    .unwrap();
    assert!(!state.places[0].buildings[0].level_records[1].paused);
    assert_eq!(state.places[0].buildings[0].level_records[1].paydays, 4);
    run_closing_payday(
        &rules,
        &mut state,
        Date {
            month: 2,
            day: 1,
            ..january
        },
    )
    .unwrap();
    assert_eq!(state.places[0].buildings[0].level_records[1].paydays, 5);
}

/// Whole and fractional oats made on a first-of-month daily step at reference quality.
fn oats_numerator(rules: &Rules, records: Vec<LevelRecord>, date: Date) -> (u128, EconomyState) {
    let mut state = shipped_production_fixture(rules);
    farm_with(rules, &mut state, records);
    stock_fixture_upkeep(rules, &mut state.places[0].buildings[0]);
    let oats = good_at(rules, "oats");
    state.places[0].pops[0].workers = state.places[0].buildings[0].employment[0].workers;
    prepare_test_people(&mut state.places[0]);
    rehydrate_market_prices(rules, &mut state).unwrap();
    let ledger = run_daily_economy(rules, &mut state, date).unwrap();
    let numerator = u128::from(ledger.produced[oats]) * daily_production::TICKS_PER_UNIT
        + state.places[0].buildings[0].production_carries[0][oats];
    (numerator, state)
}

#[test]
fn a_level_with_two_paydays_makes_fourteen_twenty_fourths_of_two_mature_levels() {
    let rules = level_rules();
    let mature = |n, p| level(n, 0, Some("pasture"), p);
    let (both, _) = oats_numerator(&rules, vec![mature(0, 13), mature(1, 13)], SEPTEMBER_DAY);
    let (young, state) = oats_numerator(&rules, vec![mature(0, 13), mature(1, 2)], SEPTEMBER_DAY);
    assert!(both > 0);
    assert!(
        (young * 24).abs_diff(both * 14) <= 24,
        "to daily tick rounding"
    );
    let building = &state.places[0].buildings[0];
    assert_eq!(
        building
            .level_records
            .iter()
            .map(|r| r.paydays)
            .collect::<Vec<_>>(),
        [13, 3]
    );
}

#[test]
fn each_levels_suitability_is_weighted_by_its_own_share_not_averaged() {
    let rules = level_rules();
    let (base, _) = oats_numerator(
        &rules,
        vec![
            level(0, 0, Some("pasture"), 13),
            level(1, 0, Some("pasture"), 13),
        ],
        SEPTEMBER_DAY,
    );
    // Oats are 1,000 on pasture (the fixture's flat ground) and 200 on marsh: the weighted sums are literals.
    assert_eq!(rules.suitability["marsh"]["crops"], 200);
    let (good_then_poor, _) = oats_numerator(
        &rules,
        vec![
            level(0, 0, Some("pasture"), 13),
            level(1, 0, Some("marsh"), 2),
        ],
        SEPTEMBER_DAY,
    );
    let (poor_then_good, _) = oats_numerator(
        &rules,
        vec![
            level(0, 0, Some("marsh"), 13),
            level(1, 0, Some("pasture"), 2),
        ],
        SEPTEMBER_DAY,
    );
    // Two mature levels on pasture weigh 2 × 12 × 1,000 = 24,000.
    assert!((good_then_poor * 24_000).abs_diff(base * 12_400) <= 24_000);
    assert!((poor_then_good * 24_000).abs_diff(base * 4_400) <= 24_000);
    // The product of the two averages (600 per level, 7 twelfths per level, two levels) would be 8,400 for both.
    assert_ne!(good_then_poor, poor_then_good);
}
