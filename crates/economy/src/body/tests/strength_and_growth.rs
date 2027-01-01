//! Body records, growth, strength and production factors.

use super::*;

/// The childhood record, the strength targets and drift, the scale, the characters, the shipped data and the small body rules, kept in one test to stay under the harness table cap.
#[test]
fn the_strength_rules_hold() {
    the_small_body_rules_hold_together();
    the_record_moves_a_ninth_of_a_year_of_the_gap_a_day_and_survives_a_reload();
    a_well_fed_heavy_cell_gains_a_point_a_year_to_two_above_its_baseline_exactly();
    a_thin_cell_falls_three_points_and_an_idle_one_too();
    the_targets_follow_the_heavy_share_protein_and_weight();
    the_scale_stops_a_baseline_of_nineteen_at_twenty_and_leaves_twenty_two_at_most_itself();
    a_characters_target_ignores_employment_and_needs_a_labouring_role_to_rise();
    the_gap_and_light_jobs_hold();
    a_day_with_nobody_in_the_staff_pool_leaves_the_strength_as_it_was();
    a_blend_is_checked_and_refused_when_it_does_not_fit();
}

/// The childhood height, heavy-job, unusable-rule, shipped-data and blended-record checks, kept in one test to stay under the harness table cap.
fn the_small_body_rules_hold_together() {
    a_well_fed_childhood_is_held_at_the_top_and_a_thin_one_loses_three_centimetres();
    heavy_jobs_are_those_at_the_heavy_activity_level();
    unusable_strength_rules_change_nothing();
    shipped_economy_authors_the_body_rules();
    groups_forming_one_pop_blend_their_records_by_people();
}

fn a_well_fed_childhood_is_held_at_the_top_and_a_thin_one_loses_three_centimetres() {
    let rules = BodyRules::default();
    // Food 1000 and protein 150 give 0.03 × 100 + 0.02 × 30 = 3.6 cm, held to +2.
    let full = ChildhoodRecord::seeded(1000, 150);
    assert_eq!(full.height_offset_milli_cm(&rules), Some(2_000));
    // Food 800 and protein 120 give 0.03 × (−100) = −3 cm.
    let thin = ChildhoodRecord::seeded(800, 120);
    assert_eq!(thin.height_offset_milli_cm(&rules), Some(-3_000));
    // Far below, the offset stops at −8 cm.
    assert_eq!(
        ChildhoodRecord::seeded(0, 0).height_offset_milli_cm(&rules),
        Some(-8_000)
    );
}

fn the_record_moves_a_ninth_of_a_year_of_the_gap_a_day_and_survives_a_reload() {
    let rules = BodyRules::default();
    let mut record = ChildhoodRecord::seeded(1000, 120);
    // One day of food part 0 moves the food record 1/3285 of the way from 1000‰: 304.414 millionths rounded.
    assert!(record.day(&rules, 0, 120));
    assert_eq!(record.food_upm(), 1_000_000_000 - 304_414);
    assert_eq!(record.protein_upm(), 120_000_000);
    let mut bytes = Vec::new();
    record.encode(&mut bytes).unwrap();
    assert_eq!(
        ChildhoodRecord::decode(&mut Reader::new(&bytes)).unwrap(),
        record
    );
    // A year of food part 0 leaves 1000 × (1 − 1/3285)^365 ≈ 894.8‰ of it.
    for _ in 1..365 {
        assert!(record.day(&rules, 0, 120));
    }
    assert!((894_000_000..896_000_000).contains(&record.food_upm()));
    let mut rules = rules;
    rules.childhood_years = 0;
    let before = record;
    assert!(!record.day(&rules, 0, 0));
    assert_eq!(record, before);
}

fn man_cell() -> usize {
    crate::deaths::DeathPlans::index(crate::population::Sex::Man, crate::population::Stage::Adult)
}

/// A pop of two working men on a baseline strength of 10, every cell at its genetic body.
fn strong_pop() -> (crate::Rules, crate::PopState, [u64; 10]) {
    let rules = crate::fixtures::rules();
    let mut place = crate::fixtures::place(&rules, 1);
    let mut pop = place.pops.remove(0);
    pop.genetics.mean[0] = 170_000;
    pop.genetics.mean[1] = 68_000;
    pop.genetics.mean[2] = 10_000;
    pop.cell_weights = crate::weight::CellWeights::at_genetics(&rules, &pop.genetics).unwrap();
    pop.cell_weights.strength_units = 10_000 * crate::weight::STRENGTH_UNITS;
    pop.consumption.protein_pm = 150;
    let mut counts = [0_u64; 10];
    counts[man_cell()] = 2;
    (rules, pop, counts)
}

fn heavy_hands(people: u64) -> Vec<crate::food_energy::StaffedActivity> {
    vec![crate::food_energy::StaffedActivity {
        activity: Activity { sum: 4, places: 1 },
        people: [people, 0],
    }]
}

fn a_well_fed_heavy_cell_gains_a_point_a_year_to_two_above_its_baseline_exactly() {
    let (rules, mut pop, counts) = strong_pop();
    assert_eq!(pop.cell_weights.strength_milli(), 10_000);
    let jobs = heavy_hands(2);
    for day in 1..=730 {
        assert!(strength_day(&rules, &mut pop, &counts, &jobs));
        // 1,000 units of a 365th of a thousandth a day: a point a year, with no carry to lose.
        if day == 365 {
            assert_eq!(pop.cell_weights.strength_units, 11_000 * 365);
        }
    }
    assert_eq!(pop.cell_weights.strength_milli(), 12_000);
    // It holds at the target.
    assert!(strength_day(&rules, &mut pop, &counts, &jobs));
    assert_eq!(pop.cell_weights.strength_milli(), 12_000);
    // A reload in the middle changes nothing.
    let mut bytes = Vec::new();
    pop.cell_weights.encode(&mut bytes).unwrap();
    let reloaded = crate::weight::CellWeights::decode(&mut Reader::new(&bytes)).unwrap();
    assert_eq!(reloaded, pop.cell_weights);
}

fn a_thin_cell_falls_three_points_and_an_idle_one_too() {
    let (rules, mut pop, counts) = strong_pop();
    let cell = man_cell();
    // Weight 800 per-mille of normal: below 850.
    let normal = normal_g(&rules, &pop.genetics, &pop.cell_weights, 4).unwrap();
    pop.cell_weights.grams = normal / 10 * 8;
    let jobs = heavy_hands(2);
    for _ in 0..(3 * 365) {
        assert!(strength_day(&rules, &mut pop, &counts, &jobs));
    }
    assert_eq!(pop.cell_weights.strength_milli(), 7_000);
    // A well-fed cell with fewer than a fifth of its people employed falls the same way.
    let (rules, mut pop, mut counts) = strong_pop();
    counts[cell] = 10;
    let one_hand = heavy_hands(1);
    for _ in 0..(3 * 365) {
        assert!(strength_day(&rules, &mut pop, &counts, &one_hand));
    }
    assert_eq!(pop.cell_weights.strength_milli(), 7_000);
}

fn the_targets_follow_the_heavy_share_protein_and_weight() {
    let rules = BodyRules::default();
    let target = |people, employed, heavy, protein, weight| {
        strength_target_milli(&rules, 10_000, people, employed, heavy, protein, weight)
    };
    // Half heavy, protein above 120, weight at least 900: baseline + 2.
    assert_eq!(target(2, 2, 1, 121, 900_000), 12_000);
    // A short of half, protein at 120, or weight at 899: the baseline.
    assert_eq!(target(2, 2, 0, 121, 1_000_000), 10_000);
    assert_eq!(target(2, 2, 2, 120, 1_000_000), 10_000);
    assert_eq!(target(2, 2, 2, 150, 899_999), 10_000);
    // Weight below 850, or fewer than a fifth employed: baseline - 3.
    assert_eq!(target(2, 2, 2, 150, 849_999), 7_000);
    assert_eq!(target(10, 1, 1, 150, 1_000_000), 7_000);
    assert_eq!(target(10, 2, 1, 150, 1_000_000), 10_000);
    // A hand away is not in the cohort: one of two heavy hands left at home is a whole heavy share of one...
    assert_eq!(target(1, 1, 1, 150, 1_000_000), 12_000);
    // ...and a heavy hand away leaves an idle man at home with no one employed.
    assert_eq!(target(1, 0, 0, 150, 1_000_000), 7_000);
}

fn the_scale_stops_a_baseline_of_nineteen_at_twenty_and_leaves_twenty_two_at_most_itself() {
    let rules = BodyRules::default();
    assert_eq!(
        strength_target_milli(&rules, 19_000, 2, 2, 2, 150, 1_000_000),
        20_000
    );
    assert_eq!(
        strength_target_milli(&rules, 22_000, 2, 2, 2, 150, 1_000_000),
        22_000
    );
    // The low end is 1, so a baseline of 2 falls only to 1.
    assert_eq!(
        strength_target_milli(&rules, 2_000, 2, 0, 0, 150, 1_000_000),
        1_000
    );
    // Genetic strength 1 with the women's offset of -2 starts at 1 (b = 1).
    let rules_all = crate::fixtures::rules();
    let mut genetics = crate::PopGenetics::default();
    genetics.mean[2] = 1_000;
    assert_eq!(genetic_strength_milli(&rules_all, &genetics, true), 1_000);
    assert_eq!(genetic_strength_milli(&rules_all, &genetics, false), 1_000);
}

fn a_characters_target_ignores_employment_and_needs_a_labouring_role_to_rise() {
    let rules = BodyRules::default();
    let target = |labouring, protein, weight| {
        character_strength_target_milli(&rules, 10_000, labouring, protein, weight)
    };
    // Fed, or at the edge: the baseline; thin: three below; a labouring role with protein and weight: two above.
    assert_eq!(target(false, 150, 1_000_000), 10_000);
    assert_eq!(target(false, 150, 850_000), 10_000);
    assert_eq!(target(false, 150, 849_999), 7_000);
    assert_eq!(target(true, 150, 900_000), 12_000);
    assert_eq!(target(true, 120, 900_000), 10_000);
    assert_eq!(target(true, 150, 899_999), 10_000);
    assert_eq!(target(true, 150, 800_000), 7_000);
    // The scale holds: a baseline of 20 stops at 20.
    assert_eq!(
        character_strength_target_milli(&rules, 20_000, true, 150, 1_000_000),
        20_000
    );
    // A day moves a point a year, whole units, and stops on the target.
    assert_eq!(
        strength_step_units(&rules, 10_000 * 365, 9_000),
        10_000 * 365 - 1000
    );
    assert_eq!(
        strength_step_units(&rules, 9_000 * 365 + 400, 9_000),
        9_000 * 365
    );
    assert_eq!(
        strength_step_units(&rules, 9_000 * 365, 11_000),
        9_000 * 365 + 1000
    );
}

fn heavy_jobs_are_those_at_the_heavy_activity_level() {
    let rules = BodyRules::default();
    let met = |sum: u64, places: u64| Activity { sum, places };
    assert!(is_heavy(&rules, met(4, 1)));
    assert!(is_heavy(&rules, met(10, 2)));
    assert!(is_heavy(&rules, met(5, 1)));
    assert!(!is_heavy(&rules, met(3, 1)));
    assert!(!is_heavy(&rules, met(7, 2)));
}

fn unusable_strength_rules_change_nothing() {
    let (mut rules, mut pop, counts) = strong_pop();
    rules.body.strength_scale_milli = 0;
    let before = pop.cell_weights.clone();
    assert!(!strength_day(&rules, &mut pop, &counts, &heavy_hands(2)));
    assert_eq!(pop.cell_weights, before);
}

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
        pop.cell_weights = crate::weight::CellWeights::at_genetics(&rules, &pop.genetics).unwrap();
    }
    place.pops[0].cell_weights.strength_units =
        strength_points * 1000 * crate::weight::STRENGTH_UNITS;
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    let definition = rules.buildings.iter().find(|b| b.id == "farm").unwrap();
    let turf = definition
        .methods
        .iter()
        .position(|m| m.id == "turf_cutting")
        .unwrap();
    place.buildings[farm].method_levels = vec![0; definition.methods.len()];
    place.buildings[farm].method_levels[turf] = 1;
    crate::tests::sync_levels(&rules, &mut place.buildings[farm]);
    place.buildings[farm].employment[0]
        .sex_jobs
        .insert("peasant_labour".into(), crate::SexCounts { men, women: 0 });
    let levels = crate::working_method_levels(&place.buildings[farm]).unwrap();
    let pools = crate::level_job_pools(definition, &levels).unwrap();
    (rules, place, farm, pools)
}

fn no_crews() -> crate::daily_production::PresentCrews {
    crate::daily_production::PresentCrews::new()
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
    place.pops[1].cell_weights.strength_units = 8_000 * crate::weight::STRENGTH_UNITS;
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
    place.trade.jobs.push(crate::trade_data::Job {
        number: 1,
        pop: 1,
        kind: crate::trade_data::JobKind::Build {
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
        conditions: crate::herd_condition::Conditions::default(),
        hands: Some(crate::trade_data::Hands {
            pop: 1,
            count: 1,
            by_building: vec![(id, 1)],
            rows: vec![crate::away::AwayRow {
                building: Some(id),
                job: Some(job.into()),
                sex: crate::population::Sex::Man,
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
    place.pops[0].cell_weights.strength_units = 10_800 * crate::weight::STRENGTH_UNITS;
    assert_eq!(
        production_factors(&rules, &place, farm, &pools, &no_crews()),
        Some(vec![ratio(26, 25)])
    );
}

/// The crew gap mean and the light-job days, kept in one test to stay under the harness table cap.
fn the_gap_and_light_jobs_hold() {
    the_gap_is_the_mean_over_the_cells_the_workers_come_from_weighted_by_people();
    a_light_job_keeps_its_days_whatever_the_cells_say();
}

fn the_gap_is_the_mean_over_the_cells_the_workers_come_from_weighted_by_people() {
    let (rules, mut place, farm, pools) = turf_farm(3, 12);
    // One more man from the second pop, at strength 8 on a baseline of 10: (3 × 2 + 1 × -2) / 4 = +1.
    place.pops[1].cell_weights.strength_units = 8_000 * crate::weight::STRENGTH_UNITS;
    place.buildings[farm].employment[1].sex_jobs.insert(
        "peasant_labour".into(),
        crate::SexCounts { men: 1, women: 0 },
    );
    assert_eq!(
        production_factors(&rules, &place, farm, &pools, &no_crews()),
        Some(vec![ck_sim::exact_ratio::ExactRatio::from_signed(21, 20)])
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

fn a_light_job_keeps_its_days_whatever_the_cells_say() {
    let (rules, mut place, farm, _) = turf_farm(2, 14);
    let definition = rules.buildings.iter().find(|b| b.id == "farm").unwrap();
    let milking = definition
        .methods
        .iter()
        .position(|m| m.jobs.iter().all(|job| job.activity < rules.body.heavy_met));
    let milking = milking.expect("the farm has a method with no heavy job");
    place.buildings[farm].method_levels = vec![0; definition.methods.len()];
    place.buildings[farm].method_levels[milking] = 1;
    crate::tests::sync_levels(&rules, &mut place.buildings[farm]);
    let levels = crate::working_method_levels(&place.buildings[farm]).unwrap();
    let pools = crate::level_job_pools(definition, &levels).unwrap();
    assert!(
        production_factors(&rules, &place, farm, &pools, &no_crews())
            .unwrap()
            .iter()
            .all(|factor| *factor == ck_sim::exact_ratio::ExactRatio::ONE)
    );
}

fn shipped_economy_authors_the_body_rules() {
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/game/economy.toml");
    let rules = crate::Rules::load(path).unwrap();
    assert_eq!(rules.body, BodyRules::default());
    assert!(rules.body.valid());
}

fn groups_forming_one_pop_blend_their_records_by_people() {
    let a = ChildhoodRecord::seeded(1000, 100);
    let b = ChildhoodRecord::seeded(800, 160);
    let mixed = a.blend(3, &b, 1).unwrap();
    assert_eq!(mixed.food_upm(), 950_000_000);
    assert_eq!(mixed.protein_upm(), 115_000_000);
    assert_eq!(a.blend(0, &b, 5), Some(b));
}

/// CK-538 review 1: the head-count blend is exact where its answer fits and refused where it cannot.
fn a_blend_is_checked_and_refused_when_it_does_not_fit() {
    // The ordinary case: 90 at 70,000 g and 90 at 60,000 g, all of normal weight 70,000 g, set on 70,000 g.
    assert_eq!(
        joined_grams(70_000, (90, 70_000, 70_000), (90, 60_000, 70_000)),
        Some(65_000)
    );
    // Two different normal weights: a share of 1.0 and one of 0.5 average to 0.75 of the new 40,000 g.
    assert_eq!(
        joined_grams(40_000, (1, 20_000, 20_000), (1, 15_000, 30_000)),
        Some(30_000)
    );
    // 2^40 people at the largest saved weight and one arriving: the intermediate needs 133 bits if written out, the
    // answer fits an i64 and is the exact rounded mean.
    let home = 1_u64 << 40;
    let got = joined_grams(31_212, (home, i64::MAX, 31_212), (1, 31_212, 31_212)).unwrap();
    let exact = {
        use num_bigint::BigInt;
        let numerator = BigInt::from(home) * BigInt::from(i64::MAX) + BigInt::from(31_212);
        let denominator = BigInt::from(home) + 1;
        let rounded: BigInt = (numerator * 2 + &denominator) / (&denominator * 2);
        i64::try_from(rounded).unwrap()
    };
    assert_eq!(got, exact);
    // A product that cannot be held is refused, not wrapped.
    assert_eq!(
        joined_grams(
            31_212,
            (u64::MAX, i64::MAX, 31_212),
            (u64::MAX, i64::MAX, 31_212)
        ),
        None
    );
    assert_eq!(joined_grams(0, (1, 1, 1), (1, 1, 1)), None);
}

/// A day with nobody in the staff pool (only the disabled or elders at home, or only children) has no target.
fn a_day_with_nobody_in_the_staff_pool_leaves_the_strength_as_it_was() {
    let (rules, mut pop, _) = strong_pop();
    let mut counts = [0_u64; 10];
    counts[crate::deaths::DeathPlans::index(
        crate::population::Sex::Man,
        crate::population::Stage::Elder,
    )] = 3;
    counts[crate::deaths::DeathPlans::index(
        crate::population::Sex::Woman,
        crate::population::Stage::Child,
    )] = 2;
    pop.cell_weights.strength_units = 6_000 * crate::weight::STRENGTH_UNITS;
    let before = pop.cell_weights.clone();
    assert!(strength_day(&rules, &mut pop, &counts, &heavy_hands(0)));
    assert_eq!(pop.cell_weights, before);
    // With one man in the pool the same pop steps toward its target of the baseline (10) by a point a year.
    counts[man_cell()] = 1;
    assert!(strength_day(&rules, &mut pop, &counts, &[]));
    assert_eq!(
        pop.cell_weights.strength_units,
        6_000 * crate::weight::STRENGTH_UNITS + 1000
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
    let mut body = crate::weight::CellWeights::at_genetics(&rules, &genetics).unwrap();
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
    let mut fed = crate::weight::CellWeights::at_genetics(&rules, &genetics).unwrap();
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
    let mut thin = crate::weight::CellWeights::at_genetics(&rules, &genetics).unwrap();
    thin.childhood = ChildhoodRecord::seeded(900, 120);
    for _ in 0..1000 {
        assert!(record_day(&rules, &genetics, &mut thin, 600, 120));
    }
    assert!(height_mm(&rules, &genetics, &thin.childhood, false).unwrap() < 1695);
}
