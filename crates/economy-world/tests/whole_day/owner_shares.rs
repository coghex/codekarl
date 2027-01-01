//! Whole days: owner shares.

use super::*;

#[test]
fn typed_jobs_inheritance_abandonment_and_surplus_herds_replay_after_save() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let mut uninterrupted = shipped_production_fixture(&rules);
    let place = &mut uninterrupted.places[0];
    place.buildings[0].herds[0] = 20;
    place.buildings[1].heir = Some(0);
    place.buildings[1].wage_history.fill(480);
    place.buildings[2].abandoned = true;
    validate_level_records(&rules, &uninterrupted).unwrap();
    rehydrate_market_prices(&rules, &mut uninterrupted).unwrap();
    let mut restored = EconomyState::from_bytes(&uninterrupted.to_bytes().unwrap()).unwrap();
    rehydrate_market_prices(&rules, &mut restored).unwrap();
    assert_eq!(restored, uninterrupted);
    for month in 1..=3 {
        let date = Date {
            year: 768,
            month,
            day: 1,
            hour: 12,
        };
        assert_eq!(
            run_closing_payday(&rules, &mut restored, date).unwrap(),
            run_closing_payday(&rules, &mut uninterrupted, date).unwrap()
        );
        assert_eq!(restored, uninterrupted);
    }
}
