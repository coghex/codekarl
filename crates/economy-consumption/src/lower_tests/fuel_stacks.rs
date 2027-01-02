//! CK-686: wood and turf that nobody has room for stay stacked at their maker.

use crate::fixtures::fuel_stacks::make;
use ck_economy::fixtures::fuel_stacks::{ledger, made, stack_rules, turf_farm};
use ck_economy::fixtures::good;
use ck_economy::food_plan;
use ck_economy::internal::settle_overflow;

#[test]
fn only_a_makers_own_wood_and_turf_stay_and_only_when_no_one_has_room() {
    let rules = stack_rules();
    let (peat, brushwood) = (good(&rules, "peat"), good(&rules, "brushwood"));
    // The household has room for 200, so it ends the day as before.
    let (mut place, farm) = turf_farm(&rules, 1);
    place.pops[0].stock[peat] -= 200;
    let home = place.pops[0].stock[peat];
    assert_eq!(make(&rules, &mut place, farm, peat, 250), 0);
    assert_eq!(place.buildings[farm].stock[peat], 50);
    assert_eq!(place.pops[0].stock[peat], home + 200);
    // Turf the farm receives and has no room for is thrown away, and so is its own brushwood.
    let mut received = ledger(&rules, &place);
    settle_overflow(
        &rules,
        &food_plan::AlmsDay::default(),
        &crate::LiveCaps,
        &mut place.pops,
        &mut place.buildings,
        farm,
        peat,
        &[(None, 70)],
        &mut place.counters,
        &mut received,
    )
    .unwrap();
    assert_eq!(
        (received.lost[peat], place.buildings[farm].stock[peat]),
        (70, 50)
    );
    place.counters.current.losses = 0;
    let room = make(&rules, &mut place.clone(), farm, brushwood, 0);
    assert_eq!(room, 0);
    assert!(make(&rules, &mut place, farm, brushwood, 100_000) > 0);
    assert_eq!(
        place.buildings[farm].stock[brushwood],
        made(&place, farm, brushwood)
    );
}
