//! Levels whose boat brings less than their cells would give: places, strength, forecasts and what stays after a collapse
//! (CK-740). The level across 6,000 metres by currach weighs 475 and makes 402; the slower one weighs 474 and makes 370.

use super::*;
use crate::fixtures::held_camp::{BARGE, HELD, PLAIN, camp, employ};

/// What the camp makes in a year of a good with a crew that does so many thousandths of a day's work, alike with the day's
/// factors in thousandths and exact.
fn made(levels: &[(u16, u16)], crew_pm: u64, id: &str) -> u64 {
    let (rules, place, index) = camp(levels);
    let mut building = place.buildings[index].clone();
    let mut exact = building.clone();
    let def = definition(&rules, &building).unwrap().clone();
    let pools = building_job_pools(&def, &building).unwrap();
    let good = crate::tests::good_at(&rules, id);
    let (annual, fixed) = def.methods[0].annual_output.get(id).map_or_else(
        || (def.methods[0].byproducts[id], true),
        |year| (*year, false),
    );
    let quality = crate::FarmlandQuality::uniform(rules.fertility_reference_pm);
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
            sums[0] += crate::daily_production::accrue_raw_pooled(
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
            sums[1] += crate::daily_production::accrue_raw_pooled_exact(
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
        *sum += u64::from(carry >= crate::daily_production::TICKS_PER_UNIT);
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
fn a_look_and_the_1st_forecast_what_the_boat_brings() {
    let (rules, mut place, index) = camp(&[HELD]);
    place.pops[0].genetics.mean = crate::fixtures::place(&rules, 1).pops[0].genetics.mean;
    place.pops[0].genetics.mean[0] = 170_000;
    place.pops[0].genetics.mean[1] = 68_000;
    place.pops[0].genetics.mean[2] = 10_000;
    place.pops[0].cell_weights =
        crate::weight::CellWeights::at_genetics(&rules, &place.pops[0].genetics).unwrap();
    let def = definition(&rules, &place.buildings[index]).unwrap().clone();
    test_offers(&def, &mut place.buildings[index]);
    place.buildings[index]
        .wage_offers
        .insert("fellers".into(), 70);
    let good = |id| crate::tests::good_at(&rules, id);
    // A quarter of the year's wood is cut in the month.
    let month = (1..=12)
        .find(|month| {
            rules.seasons[crate::production_season(&def.methods[0], "hardwood")][*month - 1] == 250
        })
        .map(|month| u8::try_from(month).unwrap())
        .unwrap();
    let quality = crate::FarmlandQuality::uniform(1000);
    for (people, strength, share_of_nine) in [(9, 10, 9), (6, 10, 6), (9, 12, 9)] {
        place.pops[0].cell_weights.strength_units = strength * 1000 * crate::weight::STRENGTH_UNITS;
        employ(&mut place, index, people);
        let camp = &place.buildings[index];
        let record = &camp.level_records[0];
        let pools = building_job_pools(&def, camp).unwrap();
        let staffed = [ExactRatio::from_signed(
            i128::from(people) * if strength == 12 { 11 } else { 10 },
            10,
        )];
        let look = look_month_output(
            &rules, &place, &def, record, &pools, &staffed, 1000, month, &quality, 13,
        )
        .unwrap();
        let share = |whole: u128| Fraction::ratio(whole * share_of_nine, 9);
        assert_eq!(look[good("hardwood")], share(1206));
        assert_eq!(
            look[good("brushwood")],
            share(603).mul(&Fraction::ratio(1, 2))
        );

        // The level's own year, by the standing crew.
        let year = output(
            &rules,
            &place,
            camp,
            &def,
            &def.methods[0],
            Some("forest"),
            13,
            1,
            &quality,
            true,
            None,
            Some(record),
        )
        .unwrap();
        assert_eq!(year[good("hardwood")], share(4824));

        // On the 1st an open place counts as one, the level is worth what its boat brings home (CK-748), and nine are paid.
        let profit = monthly_level_profit(
            &rules,
            &place.pops,
            &place.prices_milli,
            camp,
            &def,
            record,
            &[0],
            month,
            &quality,
            &place.waters,
        )
        .unwrap();
        let gross = Fraction::integer((3000 + 750) * u128::from(HELD.1));
        assert_eq!(
            profit,
            SignedFraction::difference(&gross, &Fraction::integer(9 * 70))
        );
    }

    // The offer is the camp's forecast profit over nine weighted places.
    let offer = |levels| {
        let (rules, mut place, index) = camp(levels);
        commit_wage_offers(&rules, &mut place, None, month, &quality).unwrap();
        place.buildings[index].wage_offers["fellers"]
    };
    let (held, plain) = (offer(&[HELD]), offer(&[PLAIN]));
    assert!(
        plain > 0 && (held * 9).abs_diff(plain * 10) < 10,
        "{held} {plain}"
    );
}

#[test]
fn a_tenth_feller_and_fuel_hands_for_nobody_are_refused_on_loading() {
    let (rules, mut place, index) = camp(&[HELD]);
    let load = |place: &PlaceState| {
        let mut state = crate::tests::shipped_production_fixture(&rules);
        state.places = vec![place.clone()];
        crate::validate_level_records(&rules, &state)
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
