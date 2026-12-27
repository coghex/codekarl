//! Levels whose boat brings less than their cells would give: places, strength, forecasts and what stays after a collapse
//! (CK-740). The level across 6,000 metres by currach weighs 475 and makes 402; the slower one weighs 474 and makes 370.

use super::*;
use crate::population::Sex;

const PLAIN: (u16, u16) = (1000, 1000);
const HELD: (u16, u16) = (475, 402);
const SLOWER: (u16, u16) = (474, 370);
const BARGE: (u16, u16) = (686, 686);

/// A place with a camp of levels of these weights and factors; all but those on the place's own ground have a boat.
fn camp(levels: &[(u16, u16)]) -> (Rules, PlaceState, usize) {
    let (rules, mut place) = fixture(300, "oats");
    place.buildings.truncate(1);
    for pop in &mut place.pops {
        pop.employment.truncate(1);
    }
    place.prices_milli.fill(1000);
    place.pops[0].workers = 50;
    place.pops[0].dependents = 10;
    let count = u32::try_from(levels.len()).unwrap();
    let index = crate::swap_tests::add_building(&rules, &mut place, "lumber_camp", count);
    let camp = &mut place.buildings[index];
    camp.owner_type = Some("peasant".into());
    camp.units = 5 * count;
    camp.method_levels = vec![count];
    camp.level_records = (0..count)
        .zip(levels)
        .map(|(number, &(weight_pm, factor_pm))| {
            let mut record = crate::tests::level(number, 0, Some("forest"), 13);
            record.weight_pm = weight_pm;
            record.ore_factor_pm = factor_pm;
            record.boat = ((weight_pm, factor_pm) != PLAIN).then_some(0);
            record
        })
        .collect();
    let def = definition(&rules, camp).unwrap();
    (camp.method_suitability, camp.herd_grazing_sums) =
        derive_level_sums(&rules, def, &camp.level_records).unwrap();
    (rules, place, index)
}

fn places(rules: &Rules, camp: &BuildingState) -> u64 {
    let def = definition(rules, camp).unwrap();
    building_job_pools(def, camp).unwrap()[0].places
}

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
fn a_level_held_by_its_boat_has_the_places_its_boat_can_use() {
    for (level, expected) in [
        (PLAIN, 10),
        (HELD, 9),
        (SLOWER, 8),
        (BARGE, 10),
        ((568, 527), 10),
    ] {
        let (rules, place, index) = camp(&[level]);
        assert_eq!(
            places(&rules, &place.buildings[index]),
            expected,
            "{level:?}"
        );
        let store = crate::store_capacity_ml(&rules, &place.buildings[index]).unwrap();
        let (_, plain, _) = camp(&[PLAIN]);
        assert_eq!(
            store,
            crate::store_capacity_ml(&rules, &plain.buildings[index]).unwrap()
        );
    }

    let (rules, mut place, index) = camp(&[HELD, SLOWER]);
    let mut both = place.buildings[index].clone();
    let def = definition(&rules, &both).unwrap();
    let pools = building_job_pools(def, &both).unwrap();
    assert_eq!(pools[0].places, 17);
    let staffed = crate::daily_production::level_staffed_micro(def, &both, &pools, &[17_000_000]);
    assert_eq!(staffed.unwrap(), [9_000_000, 8_000_000]);
    both.level_records[0].paused = true;
    assert_eq!(places(&rules, &both), 8);

    // Paused, the first level releases nine of the seventeen.
    employ(&mut place, index, 17);
    test_offers(def, &mut place.buildings[index]);
    place.buildings[index].level_records[0].paused = true;
    trim_and_rank_jobs(
        &rules,
        &place.prices_milli,
        &mut place.pops,
        &mut place.buildings,
        def,
        index,
        10,
        &crate::FarmlandQuality::uniform(1000),
    )
    .unwrap();
    assert_eq!(place.buildings[index].employment[0].workers, 8);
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

/// Employs so many of the place's peasants as fellers.
fn employ(place: &mut PlaceState, camp: usize, people: u64) {
    let entry = &mut place.buildings[camp].employment[0];
    *entry = crate::Employment::default();
    assert!(entry.add_sex_job("fellers", Sex::Man, people));
    place.pops[0].employment[camp] = place.buildings[camp].employment[0].clone();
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
fn a_collapse_leaves_a_held_level_its_boat_weight_and_factor_and_the_camp_its_fuel_hands() {
    let (rules, mut place, index) = camp(&[HELD, HELD]);
    let def = definition(&rules, &place.buildings[index]).unwrap().clone();
    test_offers(&def, &mut place.buildings[index]);
    let hands = BTreeMap::from([("fellers".to_owned(), 14)]);
    place.buildings[index].fuel_hands = hands.clone();
    place.pops[0].cells.men.adults = 50;
    employ(&mut place, index, 18);
    place.buildings[index].condition.value = 0;
    let prices = place.prices_milli.clone();
    let mut ledger =
        crate::PlaceProductionLedger::new(&place.id, rules.goods.len(), rules.herd_species.len());
    let date = Date {
        year: 768,
        month: 4,
        day: 1,
        hour: 12,
    };
    settle_collapse(
        &rules,
        &mut place,
        index,
        date,
        &prices,
        &crate::FarmlandQuality::uniform(rules.fertility_reference_pm),
        &mut ledger,
        42,
        &mut crate::contracts::ContractBook::default(),
    )
    .unwrap();
    let camp = &place.buildings[index];
    let left = &camp.level_records[..];
    assert_eq!(left.len(), 1);
    assert_eq!((left[0].weight_pm, left[0].ore_factor_pm), HELD);
    assert_eq!(left[0].boat, Some(0));
    assert_eq!(places(&rules, camp), 9);
    assert_eq!(camp.employment[0].jobs["fellers"], 9);
    assert_eq!(camp.fuel_hands, hands);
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
