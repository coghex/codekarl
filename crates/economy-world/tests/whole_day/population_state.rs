//! Whole days: population state.

use super::*;
use ck_economy_consumption::fixtures::home_place;

#[test]
fn ck456_non_joint_daily_path_keeps_population_totals_equal_to_cells() {
    let rules = rules();
    let mut state = EconomyState {
        places: vec![home_place(&rules, "home", 40, 40)],
        ..EconomyState::default()
    };
    for month in 1..=12 {
        run_daily_economy(
            &rules,
            &mut state,
            Date {
                year: 768,
                month,
                day: 1,
                hour: 12,
            },
        )
        .unwrap();
        for place in &state.places {
            for pop in &place.pops {
                assert_eq!(
                    (pop.workers, pop.dependents),
                    (pop.cells.workers(), pop.cells.dependents()),
                    "month {month}, {}",
                    pop.kind
                );
            }
        }
    }
}
