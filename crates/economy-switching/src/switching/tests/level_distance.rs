//! What a level's distance does on the 1st: the pause decision and the rank of its job read it, the wage offer does not
//! (CK-748).

use crate::fixtures::camp_pause::{HAND, paused};
use ck_economy_production::fixtures::camps::{camp, camp_without_tools, set_prices};

const OWNER: usize = 0;

#[test]
fn a_level_whose_part_of_the_month_does_not_pay_its_fellers_is_paused() {
    for (factor, expected) in [(1000, false), (700, false), (500, true)] {
        let (rules, mut place) = camp(HAND, factor);
        assert_eq!(paused(&rules, &mut place), expected, "{factor}");
    }
}

#[test]
fn a_distant_level_that_just_pays_its_fellers_stays_as_it_was() {
    let (rules, mut place) = camp(HAND, 600);
    assert!(!paused(&rules, &mut place));
    place.buildings[0].level_records[0].paused = true;
    assert!(paused(&rules, &mut place));
    // Three tenths of a thousandth above nothing is a profit: the part of the month is not rounded.
    place.prices_milli[crate::tests::good_at(&rules, "hardwood")] = 1001;
    assert!(!paused(&rules, &mut place));
}

#[test]
fn owners_fell_at_any_distance() {
    let (rules, mut place) = camp(OWNER, 500);
    assert!(!paused(&rules, &mut place));
}

#[test]
fn a_distant_level_works_again_when_its_part_pays() {
    let (rules, mut place) = camp(HAND, 500);
    assert!(paused(&rules, &mut place));
    assert_eq!(place.buildings[0].employment[HAND].workers, 0);
    set_prices(&rules, &mut place, 1400);
    assert!(!paused(&rules, &mut place));
}

#[test]
fn a_camp_without_tools_loses_half_of_what_it_brings_home() {
    for (fellers, offer, factor, expected) in [
        (OWNER, 60, 400, false),
        (HAND, 20, 500, false),
        (HAND, 20, 400, false),
        (HAND, 20, 300, true),
    ] {
        let (rules, mut place) = camp_without_tools(fellers, factor);
        place.buildings[0]
            .wage_offers
            .insert("fellers".into(), offer);
        assert_eq!(paused(&rules, &mut place), expected, "{fellers} {factor}");
    }
}
