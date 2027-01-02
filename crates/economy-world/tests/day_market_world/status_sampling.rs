//! Whole-day status sampling tests (moved from `ck-economy` in CK-924).

use super::*;

#[test]
fn daily_path_samples_at_the_first_and_keeps_the_snapshot_mid_month() {
    let rules = shipped();
    let mut place = place(&rules, 1);
    place.pops[0].kind = "noble".into();
    place.pops[0].culture = "ulaid".into();
    prepare_test_people(&mut place);
    let mut expected = place.clone();
    ck_economy_herds_upkeep::internal::status::sample_place(
        &rules,
        &mut expected,
        &contracts::ContractBook::default(),
    )
    .unwrap();
    let sample = expected.pops[0].consumption.status.clone();
    let mut state = world(vec![place]);
    let date = |day| Date {
        year: 768,
        month: 3,
        day,
        hour: 12,
    };
    run_daily_economy(&rules, &mut state, date(1)).unwrap();
    assert_eq!(state.places[0].pops[0].consumption.status, sample);
    state.places[0].pops[0].consumption.luxuries_pm = 1000;
    run_daily_economy(&rules, &mut state, date(2)).unwrap();
    assert_eq!(state.places[0].pops[0].consumption.status, sample);
}
