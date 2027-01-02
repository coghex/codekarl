//! Tests for stock capacity.

use crate::food_draw::draw_pop;
use crate::total_state_stored_goods;
use ck_economy::fixtures::daily_accounting_fixture;

#[test]
fn drawing_respects_per_good_cap_without_changing_the_goods_total() {
    let (rules, mut state) = daily_accounting_fixture();
    let food = rules
        .goods
        .iter()
        .position(|good| good.id == "food")
        .unwrap();
    state.places[0].pops[0].stock[food] = 1;
    state.places[0].buildings[0].stock[food] = 2;
    state.places[0].buildings[0]
        .storehouse_accounts
        .as_mut()
        .unwrap()
        .pops[0][food] = 2;
    let before = total_state_stored_goods(&rules, &state).unwrap();
    draw_pop(&rules, &mut state.places[0], 0).unwrap();
    let after = total_state_stored_goods(&rules, &state).unwrap();
    assert_eq!(
        before, after,
        "drawing transfers rather than consumes units"
    );
    assert_eq!(state.places[0].pops[0].stock[food], 1);
    assert_eq!(
        state.places[0].buildings[0]
            .storehouse_accounts
            .as_ref()
            .unwrap()
            .pops[0][food],
        2,
        "the full per-good cap leaves the refused source units in the account"
    );
}
