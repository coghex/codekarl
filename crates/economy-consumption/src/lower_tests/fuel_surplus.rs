//! CK-757: a building's surplus fuel covers what the homes need until the fuel is made again.

use crate::{PlaceState, Rules};
use ck_economy::fixtures::fuel_surplus::ledger;
use ck_economy::fixtures::home_fuel::flat_rules;
use ck_economy::fixtures::{good, noon as date};
use ck_economy_production::fixtures::home_fuel::four_homes;
use ck_sim::Date;

fn holdings(place: &PlaceState, good: usize) -> Vec<u64> {
    place.pops.iter().map(|pop| pop.stock[good]).collect()
}

/// The day's own output of `units` of a good, by the live route.
fn make(
    rules: &Rules,
    place: &mut PlaceState,
    source: usize,
    (good, units): (usize, u64),
    date: Date,
) {
    let mut ledger = ledger(rules, place);
    let mut output = vec![0; rules.goods.len()];
    output[good] = units;
    crate::route_daily_raw(rules, place, source, &output, date, &mut ledger).unwrap();
}

#[test]
fn owners_come_first_and_then_the_home_with_the_least() {
    let rules = flat_rules();
    let wood = good(&rules, "hardwood");
    for (units, expected) in [
        // Every home is covered to 30 September. The owners divide the last 29 loads for October.
        (600, [574, 64, 61, 61]),
        // Every home is covered to 31 October. The 56 that are left are the owners' (CK-661).
        (700, [603 + 50, 67 + 6, 67, 67]),
    ] {
        let (mut place, camp) = four_homes(&rules, "lumber_camp", "woodcutting");
        make(&rules, &mut place, camp, (wood, units), date(769, 12, 1));
        assert_eq!(holdings(&place, wood), expected, "{units} loads");
    }
}

#[test]
fn a_camp_without_owners_serves_every_home_the_least_first() {
    let rules = flat_rules();
    let wood = good(&rules, "hardwood");
    let (mut place, camp) = four_homes(&rules, "lumber_camp", "woodcutting");
    place.buildings[camp].abandoned = true;
    make(&rules, &mut place, camp, (wood, 600), date(769, 12, 1));
    // To 30 September they need 548, 61, 61 and 61. Of the 603 and 67 to 31 October the 90 then hold the smallest part.
    assert_eq!(holdings(&place, wood), [548 + 29, 61, 61, 61]);
}

#[test]
fn every_home_has_a_fire_on_the_first_day_of_a_season() {
    let rules = flat_rules();
    let wood = good(&rules, "hardwood");
    let (mut place, camp) = four_homes(&rules, "lumber_camp", "woodcutting");
    for pop in &mut place.pops {
        pop.stock[wood] = 0;
    }
    make(&rules, &mut place, camp, (wood, 10), date(769, 11, 1));
    // Today they need 2, 1, 1 and 1. The owners divide the other 5 nine to one, and the lower home has the odd one.
    assert_eq!(holdings(&place, wood), [7, 1, 1, 1]);
}
