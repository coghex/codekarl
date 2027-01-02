//! Nothing leaves a stock with several owners that one of them would miss when it is divided again (CK-895).

use super::*;

/// Leaves a home of one grown man who is away, so that nobody eats there.
pub(crate) fn nobody_home(case: &mut Case, pop: usize) {
    let mut cells = crate::population::Population::default();
    cells.men.adults = 1;
    case.place.pops[pop].cells = cells;
    let row = crate::away::AwayRow {
        building: None,
        job: None,
        sex: crate::population::Sex::Man,
        count: 1,
        flagged: 0,
        disease: BTreeMap::new(),
        conditions: BTreeMap::new(),
        plague: [1, 0, 0, 0],
    };
    case.place
        .trade
        .staged_away
        .push(crate::trade_data::expedition::Group {
            pop: u32::try_from(pop).unwrap(),
            count: 1,
            by_building: Vec::new(),
            rows: vec![row],
            paid: Vec::new(),
        });
    let burn = crate::food_energy::household_burn(&case.rules, &case.place, pop);
    assert_eq!(burn.unwrap().total, 0);
}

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
