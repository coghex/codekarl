//! CK-757: surplus fuel covers the homes' need in the replayed year too.

use super::*;
use crate::fixtures::home_fuel::flat_rules;
use ck_economy_production::fixtures::home_fuel::four_homes;

fn home_day(rules: &Rules, place: &PlaceState, day: Date) -> HomeDay {
    HomeDay::new(rules, place, &land(1000), day, date(770, 10, 9, 12)).unwrap()
}

#[test]
fn a_days_second_lot_counts_what_the_first_has_promised() {
    let rules = flat_rules();
    let wood = good(&rules, "hardwood");
    let (mut place, camp) = four_homes(&rules, "lumber_camp", "woodcutting");
    let before = place.clone();
    let homes = home_day(&rules, &place, date(769, 12, 1, 0));
    let mut receipts = Receipts::new(&rules, &place).covering_homes(homes);
    let waiting = |receipts: &Receipts| {
        let rows = receipts.pop_other.iter();
        rows.map(|row| row[wood]).collect::<Vec<_>>()
    };
    let route = |receipts: &mut Receipts, units| {
        receipts.route_alone(&rules, &place, camp, Origin::Raw, (wood, units))
    };
    assert_eq!(route(&mut receipts, 600).unwrap(), 0);
    assert_eq!(waiting(&receipts), [474, 64, 11, 51]);
    // Every home is covered to 30 September. In the last round they lack 29, 3, 6 and 6, and the 56 that are left are the
    // owners' (CK-661).
    assert_eq!(route(&mut receipts, 100).unwrap(), 0);
    assert_eq!(waiting(&receipts), [503 + 50, 67 + 6, 17, 57]);
    assert!(place == before);
    let mut make = MonthMake::new(&rules, &place).unwrap();
    receipts.commit(&rules, &mut place, &mut make).unwrap();
    let held = place.pops.iter().map(|pop| pop.stock[wood]);
    assert_eq!(held.collect::<Vec<_>>(), [653, 73, 67, 67]);
}

#[test]
fn every_home_is_promised_a_fire_on_the_first_day_of_a_season() {
    let rules = flat_rules();
    let wood = good(&rules, "hardwood");
    let (mut place, camp) = four_homes(&rules, "lumber_camp", "woodcutting");
    for pop in &mut place.pops {
        pop.stock[wood] = 0;
    }
    let homes = home_day(&rules, &place, date(769, 11, 1, 0));
    let mut receipts = Receipts::new(&rules, &place).covering_homes(homes);
    let unplaced = receipts.route_alone(&rules, &place, camp, Origin::Raw, (wood, 10));
    assert_eq!(unplaced.unwrap(), 0);
    let waiting = receipts.pop_other.iter().map(|row| row[wood]);
    assert_eq!(waiting.collect::<Vec<_>>(), [7, 1, 1, 1]);
}
