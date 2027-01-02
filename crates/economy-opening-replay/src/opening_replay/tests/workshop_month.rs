//! CK-684: in the year before the start a craft workshop is filled to a month of work and a year of its other needs.
use super::*;
use crate::fixtures::camp_side::SHOP;
use crate::fixtures::camp_side::beside_a_camp;

const PILE: usize = 2;

#[test]
fn workshops_hold_a_month_of_wood_and_make_as_much_while_homes_get_the_rest() {
    let rules = shipped();
    let (wood, beams, charcoal) = (
        good(&rules, "hardwood"),
        good(&rules, "hewn_timber_hard"),
        good(&rules, "charcoal"),
    );
    let place = beside_a_camp(&rules, &["wright", "charcoal_pile"]);
    let land = LandCounts {
        land_cells: BTreeMap::from([("forest".into(), 100)]),
        fertility_pm: BTreeMap::from([("forest".into(), 100_000)]),
        fertile_cells: 100,
        ..LandCounts::default()
    };
    // The year that ends in each month of 769. Wood is felled from November to February, 200 loads a day.
    for month in 1..=12 {
        let mut place = place.clone();
        let ledger =
            replay_place(&rules, &mut place, &land, 530_000, date(769, month, 9, 0)).unwrap();
        assert!(place.buildings[SHOP].stock[wood] <= 751, "month {month}");
        assert!(place.buildings[PILE].stock[wood] <= 640, "month {month}");
        // The same as when they were filled to a year of wood. Their own stores have the shipped size, about 60 days of make, and
        // are full before the felling ends, so a month of wood stops neither.
        assert!((611..=615).contains(&ledger.gross_produced[beams]));
        assert_eq!(ledger.gross_produced[charcoal], 976);
        // Of 24,000 loads felled the two would hold about 17,000.
        assert!(place.pops[0].stock[wood] > 13_000, "month {month}");
    }
}
