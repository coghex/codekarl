//! Levels whose boat brings less than their cells would give: places, strength, forecasts and what stays after a collapse
//! (CK-740). The level across 6,000 metres by currach weighs 475 and makes 402; the slower one weighs 474 and makes 370.

use super::*;
use crate::fixtures::held_camp::{HELD, PLAIN, camp, employ};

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
