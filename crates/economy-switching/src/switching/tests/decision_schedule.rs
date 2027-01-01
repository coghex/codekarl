//! Looks over the turn of the year.

use super::*;

#[test]
fn a_switch_unlocks_next_month_and_across_december() {
    let (rules, mut state, land) = march();
    let prices = vec![1; rules.goods.len()];
    for (stamp, year, month, eligible) in [
        ((YEAR, 5), YEAR, 5, false),
        ((YEAR, 5), YEAR, 6, true),
        ((YEAR, 12), YEAR + 1, 1, true),
    ] {
        state.places[0].buildings[0].level_records[0].last_switch = Some(stamp);
        let result = look_in_year_with_test_offers(
            &rules,
            &state.places[0],
            &land,
            0,
            month,
            Some(year),
            &prices,
            &BTreeMap::new(),
        )
        .unwrap();
        assert_eq!(
            !result.moves.is_empty(),
            eligible,
            "{stamp:?} at {year}-{month}"
        );
    }
}
