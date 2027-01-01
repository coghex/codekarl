//! A payday after a hire (CK-915).

use std::collections::BTreeMap;

use ck_economy_world::fixtures::{return_to_an_abandoned_camp, world};
use ck_economy_world::{run_closing_payday, validate_level_records, validate_wage_state};
use ck_sim::Date;

#[test]
fn a_worker_who_returns_to_an_abandoned_building_takes_it_up_again() {
    let (rules, _, place) = return_to_an_abandoned_camp(0);
    let camp = &place.buildings[0];
    assert_eq!(camp.employment[0].sex_jobs["fellers"].men, 1);
    assert_eq!(camp.employment[0], place.pops[0].employment[0]);
    assert!(!camp.abandoned, "the worker's pop takes the camp up");
    assert_eq!(camp.heir, Some(0));
    // The new owner's own claims lapse, as a hire's do; the labourer is still owed.
    assert_eq!(camp.wage_arrears, BTreeMap::from([(2, 300)]));
    assert!(camp.wage_current.is_empty());
    let mut state = world(vec![place]);
    validate_wage_state(&rules, &state).unwrap();
    validate_level_records(&rules, &state).unwrap();
    run_closing_payday(
        &rules,
        &mut state,
        Date {
            year: 768,
            month: 2,
            day: 1,
            hour: 12,
        },
    )
    .unwrap();
    assert_eq!(
        state.places[0].buildings[0].level_records[0].paydays, 1,
        "payday counts the camp"
    );
}
