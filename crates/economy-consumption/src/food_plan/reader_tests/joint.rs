//! Nothing leaves a stock with several owners that one of them would miss when it is divided again (CK-895).

use crate::fixtures::food_homes::Case;
use crate::fixtures::food_homes::farm_of;
use crate::fixtures::food_homes::nobody_home;
use crate::food_plan::home::kept_at;
use ck_economy::contracts::PlaceEstateLocks;
use ck_economy::fixtures::food_homes::STORE;
use ck_economy::food_plan::GrainPlace;

#[test]
fn ck895_a_sole_owner_and_its_own_store_know_no_such_bound() {
    let (mut case, farm) = farm_of([1, 0], 12);
    case.place.pops[0].stock[case.oats] = 9;
    let locks = PlaceEstateLocks::default();
    let kept = kept_at(&case.rules, &case.place, 0, &locks).unwrap();
    assert_eq!(kept.of(case.oats, false), 0);
    let (mut case, farm_of_two) = farm_of([1, 1], 12);
    assert_eq!(farm, farm_of_two);
    case.place.pops[0].stock[case.oats] = 9;
    let kept = kept_at(&case.rules, &case.place, 0, &locks).unwrap();
    assert_eq!(kept.at(GrainPlace::Share(farm), case.oats), 6);
    assert_eq!(kept.at(STORE, case.oats), 0);
}

#[test]
fn ck895_flour_that_is_promised_keeps_its_grain_while_nobody_is_at_home() {
    let (mut case, farm) = farm_of([1, 1], 12);
    case.feed(1, 400);
    let mut bags = case.bags(3, &[(GrainPlace::Share(farm), 20)]);
    bags.pop = 1;
    bags.grain[0].source.pop = 1;
    assert_eq!(case.accept(&[bags], &[]).unwrap()[0].bags, 20);
    let locks = PlaceEstateLocks::default();
    let may = |case: &Case, pop| {
        let kept = kept_at(&case.rules, &case.place, pop, &locks).unwrap();
        6 - kept.at(GrainPlace::Share(farm), case.oats)
    };
    // Four bushels are for the mill, so eight have to stay, and each owner keeps half of them.
    assert_eq!([may(&case, 0), may(&case, 1)], [2, 2]);
    // All the grown people leave, and the home has no one else.
    nobody_home(&mut case, 1);
    assert_eq!([may(&case, 0), may(&case, 1)], [2, 2]);
}
