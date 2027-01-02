//! Body records, growth, strength and production factors.

use ck_economy::body::{
    ChildhoodRecord, floor_g, genetic_baseline_milli_kg, genetic_height_mm, group_grams, height_mm,
    normal_g, record_day, rescale, share_millionths,
};
use ck_economy::internal::production_tests::body::production_factors;
use ck_economy::internal::production_tests::ledger_ops;

/// A farm cutting turf (a heavy job, `peasant_labour` at MET 4) with `men` of pop 0 on it, every pop on a baseline
/// strength of 10, the first pop's men at `strength_points`.
fn turf_farm(
    men: u64,
    strength_points: i64,
) -> (crate::Rules, crate::PlaceState, usize, Vec<crate::JobPool>) {
    let rules = crate::fixtures::shipped();
    let mut place = crate::fixtures::place(&rules, 2);
    for pop in &mut place.pops {
        pop.genetics.mean[0] = 170_000;
        pop.genetics.mean[1] = 68_000;
        pop.genetics.mean[2] = 10_000;
        pop.cell_weights =
            ck_economy::weight::CellWeights::at_genetics(&rules, &pop.genetics).unwrap();
    }
    place.pops[0].cell_weights.strength_units =
        strength_points * 1000 * ck_economy::weight::STRENGTH_UNITS;
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    let definition = rules.buildings.iter().find(|b| b.id == "farm").unwrap();
    let turf = definition
        .methods
        .iter()
        .position(|m| m.id == "turf_cutting")
        .unwrap();
    place.buildings[farm].method_levels = vec![0; definition.methods.len()];
    place.buildings[farm].method_levels[turf] = 1;
    crate::fixtures::sync_levels(&rules, &mut place.buildings[farm]);
    place.buildings[farm].employment[0]
        .sex_jobs
        .insert("peasant_labour".into(), crate::SexCounts { men, women: 0 });
    let levels = crate::working_method_levels(&place.buildings[farm]).unwrap();
    let pools = crate::level_job_pools(definition, &levels).unwrap();
    (rules, place, farm, pools)
}

fn no_crews() -> ledger_ops::PresentCrews {
    ledger_ops::PresentCrews::new()
}

/// The ageing rebase and the crew factor rules, kept in one test to stay under the harness table cap.
#[test]
fn the_crew_factor_and_ageing_rules_hold() {
    the_body_is_one_man_and_the_offsets();
    a_hand_away_is_not_in_the_crew_the_factor_reads_and_the_days_stay_nominal();
    a_heavy_crew_has_a_factor_of_one_plus_five_hundredths_a_strength_point_held_between_85_and_110(
    );
    obesity_takes_a_tenth_off_in_proportion_to_the_workers_from_obese_cells();
}

fn a_hand_away_is_not_in_the_crew_the_factor_reads_and_the_days_stay_nominal() {
    let ratio =
        |n: i64, d: i64| ck_sim::exact_ratio::ExactRatio::from_signed(i128::from(n), i128::from(d));
    // Pop 0's man is at strength 12 on a baseline of 10, pop 1's at 8; one hand from each holds the job.
    let (rules, mut place, farm, pools) = turf_farm(1, 12);
    place.pops[1].cell_weights.strength_units = 8_000 * ck_economy::weight::STRENGTH_UNITS;
    let job = "peasant_labour";
    for pop in 0..2 {
        let employment = &mut place.buildings[farm].employment[pop];
        employment
            .sex_jobs
            .insert(job.into(), crate::SexCounts { men: 1, women: 0 });
        employment.jobs.insert(job.into(), 1);
        employment.workers = 1;
    }
    let id = u32::try_from(farm).unwrap();
    let held = production_factors(&rules, &place, farm, &pools, &no_crews()).unwrap();
    assert_eq!(
        held,
        vec![ratio(1, 1)],
        "held, the +2 and -2 average to nothing"
    );
    // Pop 1's hand is on a trip, still holding its place.
    place.trade.jobs.push(crate::Job {
        number: 1,
        pop: 1,
        kind: crate::JobKind::Build {
            vehicle: 0,
            trip: None,
            parts: Vec::new(),
        },
        made: 0,
        need_goods: vec![],
        need_animals: vec![],
        stock: vec![],
        animals: vec![],
        fleece: std::collections::BTreeMap::new(),
        conditions: ck_economy::herd_condition::Conditions::default(),
        hands: Some(crate::Hands {
            pop: 1,
            count: 1,
            by_building: vec![(id, 1)],
            rows: vec![ck_economy::away::AwayRow {
                building: Some(id),
                job: Some(job.into()),
                sex: ck_economy::population::Sex::Man,
                count: 1,
                flagged: 0,
                disease: std::collections::BTreeMap::new(),
                conditions: std::collections::BTreeMap::new(),
                plague: [1, 0, 0, 0],
            }],
            started: 0,
            done: 1,
            paid: vec![],
        }),
        given_up: None,
    });
    let (today, crews) =
        crate::daily_production::sample_attendance_crews(&mut place, true).unwrap();
    assert_eq!(crews[&(id, 0, job.to_owned())], [1, 0]);
    assert_eq!(crews[&(id, 1, job.to_owned())], [0, 0]);
    let scales = production_factors(&rules, &place, farm, &pools, &crews).unwrap();
    assert_eq!(scales, vec![ratio(11, 10)], "only the +2 hand is present");
    // The nominal pool, which pays wages and upkeep, is one place's worth; the production pool is a tenth more.
    let staffed = crate::daily_production::pooled_effective_days(id, &pools, &today).unwrap();
    assert_eq!(staffed, vec![1_000_000]);
    assert_eq!(
        crate::daily_production::production_days(&pools, &staffed, &scales, 1100),
        Some(vec![1_100_000])
    );
}

fn a_heavy_crew_has_a_factor_of_one_plus_five_hundredths_a_strength_point_held_between_85_and_110()
{
    let ratio =
        |n: i64, d: i64| ck_sim::exact_ratio::ExactRatio::from_signed(i128::from(n), i128::from(d));
    for (points, expected) in [
        (12, ratio(11, 10)),
        (14, ratio(11, 10)),
        (10, ratio(1, 1)),
        (7, ratio(17, 20)),
        (1, ratio(17, 20)),
    ] {
        let (rules, place, farm, pools) = turf_farm(2, points);
        assert_eq!(
            production_factors(&rules, &place, farm, &pools, &no_crews()),
            Some(vec![expected]),
            "strength {points} on a baseline of 10"
        );
    }
    // A fractional gap: a gap of 0.8 points is a factor of 26/25.
    let (rules, mut place, farm, pools) = turf_farm(2, 10);
    place.pops[0].cell_weights.strength_units = 10_800 * ck_economy::weight::STRENGTH_UNITS;
    assert_eq!(
        production_factors(&rules, &place, farm, &pools, &no_crews()),
        Some(vec![ratio(26, 25)])
    );
}

fn obesity_takes_a_tenth_off_in_proportion_to_the_workers_from_obese_cells() {
    let ratio =
        |n: i64, d: i64| ck_sim::exact_ratio::ExactRatio::from_signed(i128::from(n), i128::from(d));
    let (rules, mut place, farm, pools) = turf_farm(1, 10);
    place.buildings[farm].employment[1].sex_jobs.insert(
        "peasant_labour".into(),
        crate::SexCounts { men: 1, women: 0 },
    );
    assert_eq!(
        production_factors(&rules, &place, farm, &pools, &no_crews()),
        Some(vec![ratio(1, 1)])
    );
    // The second pop's man at 1250 per-mille of his baseline is obese: half the crew, a twentieth off.
    let normal = normal_g(
        &rules,
        &place.pops[1].genetics,
        &place.pops[1].cell_weights,
        4,
    )
    .unwrap();
    place.pops[1].cell_weights.grams = (normal * 5 + 3) / 4;
    assert_eq!(
        production_factors(&rules, &place, farm, &pools, &no_crews()),
        Some(vec![ratio(19, 20)])
    );
    // 1249 per-mille is not.
    place.pops[1].cell_weights.grams = normal / 1000 * 1249;
    assert_eq!(
        production_factors(&rules, &place, farm, &pools, &no_crews()),
        Some(vec![ratio(1, 1)])
    );
}

/// One body (CK-538 rules 4 to 8): the height follows the record, the normal weight and the share follow the height,
/// the women are the man's by the authored offsets, and the share is kept when the normal weight moves.
fn the_body_is_one_man_and_the_offsets() {
    let rules = crate::fixtures::shipped();
    let mut place = crate::fixtures::place(&rules, 1);
    let pop = &mut place.pops[0];
    pop.genetics.mean[0] = 170_000;
    pop.genetics.mean[1] = 68_000;
    pop.genetics.mean[2] = 10_000;
    let genetics = pop.genetics.clone();
    let mut body = ck_economy::weight::CellWeights::at_genetics(&rules, &genetics).unwrap();
    // At the record's reference the man is 1,700 mm and his normal weight is the inherited 68,000 g.
    body.childhood = ChildhoodRecord::seeded(900, 120);
    assert_eq!(
        height_mm(&rules, &genetics, &body.childhood, false),
        Some(1700)
    );
    assert_eq!(normal_g(&rules, &genetics, &body, 4), Some(68_000));
    // The women's height and normal weight are the inherited ones of their sex, by the authored offsets.
    assert_eq!(
        height_mm(&rules, &genetics, &body.childhood, true),
        Some(genetic_height_mm(&rules, &genetics, true))
    );
    let woman = i128::from(genetic_baseline_milli_kg(&rules, &genetics, true));
    assert_eq!(
        normal_g(&rules, &genetics, &body, 5),
        Some(i64::try_from(woman).unwrap())
    );
    // A child's and an infant's normal weight are the authored kilograms.
    assert_eq!(normal_g(&rules, &genetics, &body, 0), Some(12_000));
    assert_eq!(normal_g(&rules, &genetics, &body, 3), Some(30_000));
    // A man of 60,000 g is at a share of 882,352 millionths, and everyone weighs their normal weight times it.
    body.grams = 60_000;
    assert_eq!(share_millionths(&rules, &genetics, &body), Some(882_352));
    assert_eq!(group_grams(&rules, &genetics, &body, 4), Some(60_000));
    assert_eq!(group_grams(&rules, &genetics, &body, 2), Some(26_471));
    // The one floor is the man's least weight at the authored index for his height, rounded up.
    assert_eq!(floor_g(&rules, &genetics, &body), Some(34_680));
    // CK-538 rule 8's example: at 1,701 mm the normal is 68,080 g and the weight becomes 60,071 g.
    body.childhood = ChildhoodRecord::seeded(903, 120);
    assert_eq!(
        height_mm(&rules, &genetics, &body.childhood, false),
        Some(1701)
    );
    assert_eq!(normal_g(&rules, &genetics, &body, 4), Some(68_080));
    assert!(rescale(&rules, &genetics, &mut body, 68_000).is_some());
    assert_eq!(body.grams, 60_071);
    // The record's limits hold the height: +2 cm at the top, -8 cm at the bottom.
    let mut limits = body.clone();
    limits.childhood = ChildhoodRecord::default();
    assert_eq!(
        height_mm(&rules, &genetics, &limits.childhood, false),
        Some(1720)
    );
    limits.childhood = ChildhoodRecord::seeded(0, 0);
    assert_eq!(
        height_mm(&rules, &genetics, &limits.childhood, false),
        Some(1620)
    );
    // A pop that is well fed drifts taller as a whole and keeps its share.
    let mut fed = ck_economy::weight::CellWeights::at_genetics(&rules, &genetics).unwrap();
    fed.childhood = ChildhoodRecord::seeded(900, 120);
    fed.grams = 60_000;
    let share = share_millionths(&rules, &genetics, &fed).unwrap();
    for _ in 0..1000 {
        assert!(record_day(&rules, &genetics, &mut fed, 1000, 120));
    }
    assert!(height_mm(&rules, &genetics, &fed.childhood, false).unwrap() > 1705);
    assert!(fed.grams > 60_000);
    assert!((share_millionths(&rules, &genetics, &fed).unwrap() - share).abs() < 100);
    // A badly fed one drifts shorter.
    let mut thin = ck_economy::weight::CellWeights::at_genetics(&rules, &genetics).unwrap();
    thin.childhood = ChildhoodRecord::seeded(900, 120);
    for _ in 0..1000 {
        assert!(record_day(&rules, &genetics, &mut thin, 600, 120));
    }
    assert!(height_mm(&rules, &genetics, &thin.childhood, false).unwrap() < 1695);
}
