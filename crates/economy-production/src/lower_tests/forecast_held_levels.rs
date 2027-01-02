//! Levels with a boat or hands that they cannot use.

use crate::daily_production::carry_and_day_yields::TICKS_PER_UNIT;
use crate::daily_production::raw_accrual_and_staffing::{
    accrue_raw_pooled, accrue_raw_pooled_exact,
};
use crate::fixtures::held_camp::{BARGE, HELD, PLAIN, camp, employ};
use crate::fixtures::{good_at, shipped_production_fixture};
use crate::level_validation::validate_level_records;
use ck_economy::fractions::Fraction;
use ck_economy::internal::hiring::staffed_production::definition;
use ck_economy::{FarmlandQuality, PlaceState, building_job_pools};
use ck_sim::Date;
use ck_sim::exact_ratio::ExactRatio;
use std::collections::BTreeMap;

/// What the camp makes in a year of a good with a crew that does so many thousandths of a day's work, alike with the day's
/// factors in thousandths and exact.
fn made(levels: &[(u16, u16)], crew_pm: u64, id: &str) -> u64 {
    let (rules, place, index) = camp(levels);
    let mut building = place.buildings[index].clone();
    let mut exact = building.clone();
    let def = definition(&rules, &building).unwrap().clone();
    let pools = building_job_pools(&def, &building).unwrap();
    let good = good_at(&rules, id);
    let (annual, fixed) = def.methods[0].annual_output.get(id).map_or_else(
        || (def.methods[0].byproducts[id], true),
        |year| (*year, false),
    );
    let quality = FarmlandQuality::uniform(rules.fertility_reference_pm);
    let crew = [crew_pm * 1000];
    let mut sums = [0; 2];
    for month in 1..=12 {
        for day in 1..=ck_sim::days_in_month(769, month).unwrap() {
            let date = Date {
                year: 769,
                month,
                day,
                hour: 0,
            };
            sums[0] += accrue_raw_pooled(
                &rules,
                &def,
                &mut building,
                0,
                good,
                annual,
                fixed,
                &quality,
                date,
                (&pools, &crew, 1000),
                &vec![1000; levels.len()],
                0,
                1,
                None,
            )
            .unwrap();
            sums[1] += accrue_raw_pooled_exact(
                &rules,
                &def,
                &mut exact,
                0,
                good,
                annual,
                fixed,
                &quality,
                date,
                (&pools, &crew, 1000),
                &vec![Fraction::integer(1); levels.len()],
                &ExactRatio::ZERO,
                1,
                None,
            )
            .unwrap();
        }
    }
    // Each day floors less than one tick.
    for (sum, building) in sums.iter_mut().zip([&building, &exact]) {
        let carry = building.production_carries[0][good] + 365;
        *sum += u64::from(carry >= TICKS_PER_UNIT);
    }
    assert_eq!(sums[0], sums[1]);
    sums[0]
}

#[test]
fn a_strong_crew_brings_no_more_by_a_boat_that_is_full() {
    for (levels, crew_pm, hardwood) in [
        (&[HELD][..], 9_000, 4_824),
        (&[HELD], 6_000, 3_216),
        (&[HELD], 9_900, 4_824),
        // Six at 1.10 count as 6.6 of nine: 4,824 x 6.6 / 9.
        (&[HELD], 6_600, 3_537),
        (&[HELD, PLAIN], 20_900, 4_824 + 13_200),
        (&[BARGE], 11_000, 9_055),
    ] {
        assert_eq!(
            made(levels, crew_pm, "hardwood"),
            hardwood,
            "{levels:?} {crew_pm}"
        );
    }
    assert_eq!(made(&[HELD], 9_900, "brushwood"), 1_206);
}

#[test]
fn a_tenth_feller_and_fuel_hands_for_nobody_are_refused_on_loading() {
    let (rules, mut place, index) = camp(&[HELD]);
    let load = |place: &PlaceState| {
        let mut state = shipped_production_fixture(&rules);
        state.places = vec![place.clone()];
        validate_level_records(&rules, &state)
    };
    employ(&mut place, index, 9);
    place.buildings[index].fuel_hands = BTreeMap::from([("fellers".to_owned(), 8)]);
    assert_eq!(load(&place), Ok(()));
    let mut edited = place.clone();
    employ(&mut edited, index, 10);
    assert!(load(&edited).unwrap_err().contains("exceeds its places"));
    for (job, hands, reason) in [
        ("fellers", 0, "fuel hands of 0"),
        ("smiths", 8, "unknown job"),
    ] {
        let mut edited = place.clone();
        edited.buildings[index].fuel_hands = BTreeMap::from([(job.to_owned(), hands)]);
        assert!(load(&edited).unwrap_err().contains(reason), "{reason}");
    }
}
