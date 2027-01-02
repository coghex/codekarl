//! Light for services (CK-801): the lamps, the light opened for them, and the month of it that a church keeps.

use super::*;
use crate::fixtures::church_light::{choir, even_rules};

#[test]
fn a_church_that_nobody_owns_any_more_has_no_opened_light() {
    let rules = even_rules();
    let mut state = choir(&rules, 25, &["monastery"]);
    let place = &mut state.places[0];
    place.buildings[0].recipe_state.church_light = 500;
    place.buildings[0].heir = None;
    place.pops[0].workers = 0;
    resolve_owner_shares(place, 0).unwrap();
    assert!(place.buildings[0].abandoned);
    assert_eq!(place.buildings[0].recipe_state.church_light, 0);
}
