//! What a pop's last person takes along at a marriage, and where the rest goes.

use crate::EconomyState;
use ck_economy::fixtures::last_hand::{MAN, one_farm_hand};
use std::collections::BTreeMap;

/// The load check takes no more than a month of every person that the game can hold in one row of days.
#[test]
fn a_marriage_that_would_make_a_row_of_days_too_long_to_load_is_refused() {
    let (rules, mut state) = one_farm_hand(1_000);
    let most = (31_u64 << 32) * 1_000_000;
    let row = |pop| (0, pop, "peasant_labour".to_owned());
    let marry = |state: &mut EconomyState| {
        let (from, to) = (("fixture", 1), ("fixture", 2));
        state.move_character_head_named_with_rules(from, to, MAN, &rules, &crate::CarriedAssets)
    };
    let days = |state: &mut EconomyState, amount| {
        let worked = &mut state.places[0].trade.worked_days_millionths;
        worked.insert(row(2), amount);
    };
    days(&mut state, most - 30_000_000 + 1);
    let before = state.clone();
    marry(&mut state).unwrap_err();
    assert_eq!(state, before);
    days(&mut state, most - 30_000_000);
    marry(&mut state).unwrap();
    let worked = &state.places[0].trade.worked_days_millionths;
    assert_eq!(*worked, BTreeMap::from([(row(2), most)]));
}
