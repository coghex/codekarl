//! A building keeps the inputs of its next thirty days at payday (CK-795).

use ck_economy::fixtures::good_at;
use ck_economy::fixtures::payday_month::month;

#[test]
fn a_cutter_keeps_the_hides_of_the_boat_after_all_other_needs() {
    let mut camp = crate::fixtures::boat_camp::Camp::new("currach", 1, false);
    let hides = good_at(&camp.rules, "hides");
    for held in [0, 1, 5] {
        camp.state.places[0].buildings[0].stock[hides] = held;
        let building = &camp.state.places[0].buildings[0];
        // 511/648 of a hide in the year: one whole hide for a month's part of it, if there is one.
        assert_eq!(month(&camp.rules, building, 768)[hides], held.min(1));
    }
    camp.state.places[0].buildings[0].level_records[0].boat = None;
    assert_eq!(
        month(&camp.rules, &camp.state.places[0].buildings[0], 768)[hides],
        0
    );
}
