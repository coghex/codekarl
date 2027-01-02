//! The workers' part of the food in play (CK-796).

use super::*;

#[test]
fn a_part_that_does_not_fit_its_building_is_refused() {
    let part = |units, counts, carry, pop, worth| WorkersPart {
        foods: BTreeMap::from([(
            1,
            FoodPart {
                units,
                counts,
                carry,
            },
        )]),
        drawn: BTreeMap::from([(pop, worth)]),
        month_days: 30,
    };
    let store = [0, 5];
    assert!(part(5, 4, UNIT - 1, 1, 1).valid_for(&store, 2));
    for bad in [
        part(6, 4, 0, 1, 1),
        part(4, 5, 0, 1, 1),
        part(5, 4, UNIT, 1, 1),
        part(5, 4, 0, 2, 1),
        part(5, 4, 0, 1, 0),
    ] {
        assert!(!bad.valid_for(&store, 2), "{bad:?}");
    }
    assert!(!part(5, 4, 0, 1, 1).valid_for(&store[..1], 2));
    let mut no_month = part(5, 4, 0, 1, 1);
    no_month.month_days = 0;
    assert!(!no_month.valid_for(&store, 2));
    no_month.drawn.clear();
    assert!(no_month.valid_for(&store, 2));
    no_month.month_days = 27;
    assert!(!no_month.valid_for(&store, 2));
}
