//! Whole-day supply cache test (moved from `ck-economy` in CK-924).

use ck_economy::internal::testing::disable_supply_cache;
use ck_economy_consumption::fixtures::supply_support::survival_draw_fixture;

use super::*;

#[test]
fn daily_price_and_owner_draw_paths_match_with_cache_disabled() {
    let (rules, place, _, _) = survival_draw_fixture();
    let mut cached = EconomyState {
        places: vec![place],
        ..Default::default()
    };
    let mut cold = cached.clone();
    disable_supply_cache(&mut cold.places[0].supply_cache);
    for day in [2, 3] {
        let date = Date {
            year: 768,
            month: 1,
            day,
            hour: 12,
        };
        let actual = run_daily_economy(&rules, &mut cached, date).unwrap();
        let expected = run_daily_economy(&rules, &mut cold, date).unwrap();
        assert_eq!(actual, expected);
        assert_eq!(cached, cold);
    }
}
