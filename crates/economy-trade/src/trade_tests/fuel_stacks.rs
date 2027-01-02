//! CK-686: a saved game takes turf that stays stacked at its maker.

use ck_sim::{Canonical as _, Reader};

use crate::fixtures;
use crate::fixtures::fuel_stacks::{made, stack_rules, turf_farm};
use crate::fixtures::good;
use crate::{EconomyState, validate_trade_state};
use ck_economy_consumption::fixtures::fuel_stacks::make;

#[test]
fn turf_nobody_has_room_for_stays_at_the_farm_outside_the_months_make() {
    let rules = stack_rules();
    let peat = good(&rules, "peat");
    let (mut place, farm) = turf_farm(&rules, 1);
    // The farm takes its 50 loads as make of the month. The other 250 stand beside it.
    assert_eq!(make(&rules, &mut place, farm, peat, 300), 0);
    assert_eq!(
        (place.buildings[farm].stock[peat], made(&place, farm, peat)),
        (300, 50)
    );
    assert_eq!(make(&rules, &mut place, farm, peat, 100), 0);
    assert_eq!(
        (place.buildings[farm].stock[peat], made(&place, farm, peat)),
        (400, 50)
    );

    // A saved game takes it as it is.
    let state = fixtures::world(vec![place]);
    let mut bytes = Vec::new();
    state.encode(&mut bytes).unwrap();
    let mut input = Reader::new(&bytes);
    let loaded = EconomyState::decode(&mut input).unwrap();
    let mut again = Vec::new();
    loaded.encode(&mut again).unwrap();
    assert_eq!(again, bytes);
    assert_eq!(loaded.places[0].buildings[farm].stock[peat], 400);
    validate_trade_state(&rules, &loaded).unwrap();
}
