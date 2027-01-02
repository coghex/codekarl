//! Tests for degree-hour rollover and fuel-state validation (moved from `ck-economy` in CK-924).

use std::collections::BTreeMap;

use ck_sim::{Canonical, Reader};

use crate::fixtures::{daily_accounting_fixture, world};
use crate::step::daily_requests::record_degree_hours;
use crate::{EconomyState, validate_fuel_state};

#[test]
fn degree_hours_roll_months_and_reject_invalid_or_overflowing_records() {
    let (rules, mut state) = daily_accounting_fixture();
    let place = &mut state.places[0];
    place.dh_months = (1..=12).collect();
    let original = place.dh_months.clone();
    record_degree_hours(place, true, 0).unwrap();
    assert_eq!(
        place.dh_months, original,
        "the first step of a January start must retain the normal year"
    );
    place.dh_month_now = 99;
    record_degree_hours(place, false, 4).unwrap();
    assert_eq!(place.dh_month_now, 103);
    record_degree_hours(place, true, 7).unwrap();
    assert_eq!(
        place.dh_months,
        vec![2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 103]
    );
    assert_eq!(place.dh_month_now, 7);
    // Food pantries are saved in kcal; the legacy test-only buffer is not saved.
    for pop in &mut state.places[0].pops {
        pop.consumption.pantry_hunger_centi.clear();
    }
    let mut bytes = Vec::new();
    state.encode(&mut bytes).unwrap();
    let mut input = Reader::new(&bytes);
    let loaded = EconomyState::decode(&mut input).unwrap();
    input.finish().unwrap();
    assert_eq!(loaded.to_bytes().unwrap(), bytes);
    assert_eq!(loaded.places[0].dh_months, state.places[0].dh_months);
    assert_eq!(loaded.places[0].dh_month_now, state.places[0].dh_month_now);
    let place = &mut state.places[0];
    place.dh_month_now = u64::MAX;
    assert!(record_degree_hours(place, false, 1).is_err());
    place.dh_months.pop();
    assert!(record_degree_hours(place, true, 0).is_err());
    let error = validate_fuel_state(&rules, &state).unwrap_err().to_string();
    assert!(error.contains(&state.places[0].id) && error.contains("dh_months"));
    let _ = (BTreeMap::<String, u64>::new(), world(Vec::new()));
}

#[test]
fn mid_month_opening_replaces_that_calendar_month_on_the_first_roll() {
    for start in [1_usize, 10] {
        let (_, mut state) = daily_accounting_fixture();
        let place = &mut state.places[0];
        let mut normal: Vec<u64> = (1..=12).collect();
        normal.rotate_left(start - 1);
        place.dh_months = normal.clone();
        place.dh_month_now = 100 + start as u64;
        place.dh_days_now = 31;
        record_degree_hours(place, true, 7).unwrap();
        normal.rotate_left(1);
        normal[11] = 100 + start as u64;
        assert_eq!(place.dh_months, normal, "start month {start}");
        assert_eq!(place.dh_month_now, 7);
        assert_eq!(place.dh_days_now, 1);
    }
}
