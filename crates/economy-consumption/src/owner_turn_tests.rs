//! What two households take at noon and at supper from a farm they own together (CK-744): A nine tenths of it and B one tenth.

use super::*;

#[test]
fn ck744_only_a_pass_at_a_shared_building_is_limited() {
    let pool = TurnPool::Free(0);
    let mut turn = OwnerTurn::of(0, &[]);
    assert_eq!(turn.most(&[500, 500], 0, pool, 1), 1, "a half goes up");
    turn.took(0, pool, 1);
    assert_eq!(turn.most(&[500, 500], 0, pool, 1), 0);
    assert_eq!(turn.most(&[500, 500], 1, pool, 10), 5, "another building");
    assert_eq!(turn.most(&[1000, 0], 0, pool, 10), 10, "one owner");
    assert_eq!(OwnerTurn::outside().most(&[1, 999], 0, pool, 10), 10);
}
