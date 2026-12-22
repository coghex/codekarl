//! Integer draws, founder baselines, quantitative inheritance and spread.

use super::*;

// --- arithmetic ------------------------------------------------------------------------------------------------------

#[test]
fn the_normal_draw_matches_pinned_vectors_computed_independently() {
    // Computed outside this program from the stream's frozen definition: twelve uniform draws below 1,000,000, summed
    // and centred, scaled by the spread and rounded to the nearest thousandth.
    let tick = GameTime::from_hours(1000);
    let mut stream = character_stream(42, 7, "value.height", tick);
    assert_eq!(normal_draw(&mut stream, 170_000, 6_000), Ok(174_280));
    let mut stream = character_stream(42, 7, "value.blood", tick);
    assert_eq!(normal_draw(&mut stream, 5_475, 2_000), Ok(7_071));
    let mut stream = character_stream(9, 1, "value.wit", GameTime::from_hours(24_000));
    assert_eq!(normal_draw(&mut stream, 10_000, 2_000), Ok(9_686));
    // A tie in the whole value: 170,000 + 6,000 x (-1,877,750) / 1,000,000 is exactly 158,733.5, which rounds away from
    // zero to 158,734 (rounding the offset alone first would give 158,733).
    let mut stream = character_stream(19, 7, "value.height", tick);
    assert_eq!(normal_draw(&mut stream, 170_000, 6_000), Ok(158_734));
}

#[test]
fn a_chance_succeeds_below_its_threshold_and_fails_at_it() {
    for p in [1, 100_000, 500_000, PPB - 1] {
        assert!(succeeds(u64::from(p) - 1, p), "draw p-1 succeeds at {p}");
        assert!(!succeeds(u64::from(p), p), "draw p fails at {p}");
    }
    assert!(!succeeds(0, 0), "a zero chance never succeeds");
    assert!(
        succeeds(u64::from(PPB) - 1, PPB),
        "a certain chance always does"
    );
}

// --- founders --------------------------------------------------------------------------------------------------------

#[test]
fn a_founder_takes_haplogroups_baseline_and_values_from_its_pop() {
    let genetics = &rules().genetics;
    let state = irish(genetics);
    let ctx = context(genetics, 11);
    let mut store = CharacterStore::default();
    let mut others = 0;
    let mut height = 0_i128;
    let samples = 600;
    for _ in 0..samples {
        let id = founder(&mut store, &ctx, Sex::Male, &state);
        let record = record(&store, id);
        assert!(state.paternal.contains_key(&record.paternal));
        assert!(state.maternal.contains_key(&record.maternal));
        assert_eq!((record.mean, record.sd), (state.mean, state.sd));
        others += usize::from(record.paternal == "other");
        height += i128::from(record.value[0]);
    }
    // Irish paternal shares are R1b 950 and other 50.
    within(
        permille(others, samples),
        50,
        tolerance(50, samples),
        "other lineage",
    );
    let average = height / i128::try_from(samples).expect("fits");
    assert!(
        (average - 170_400_i128 + 400).abs() < 1_000,
        "founder height averages the pop's mean: {average}"
    );
}

#[test]
fn a_woman_shows_the_offset_but_it_never_enters_a_baseline_or_a_genetic_value() {
    let genetics = &rules().genetics;
    let state = irish(genetics);
    let ctx = context(genetics, 12);
    let mut store = CharacterStore::default();
    let samples = 500;
    let (mut male_total, mut female_total) = (0_i128, 0_i128);
    for _ in 0..samples {
        let son = founder(&mut store, &ctx, Sex::Male, &state);
        let daughter = founder(&mut store, &ctx, Sex::Female, &state);
        male_total += i128::from(record(&store, son).value[0]);
        let woman_record = record(&store, daughter);
        female_total += i128::from(woman_record.value[0]);
        assert_eq!(woman_record.mean, state.mean, "no offset in a baseline");
        assert_eq!(
            woman_record.shown(genetics, Sex::Female, 0),
            (woman_record.value[0] - 12_000).max(100_000)
        );
        assert_eq!(
            woman_record.shown(genetics, Sex::Male, 0),
            woman_record.value[0]
        );
        assert_eq!(
            woman_record.shown(genetics, Sex::Female, 1),
            (woman_record.value[1] - 10_000).max(30_000)
        );
        assert_eq!(
            woman_record.shown(genetics, Sex::Female, 2),
            (woman_record.value[2] - 2_000).max(1_000)
        );
    }
    let gap = (male_total - female_total) / i128::from(samples);
    assert!(
        gap.abs() < 1_500,
        "genetic values do not differ by sex: {gap}"
    );
}

#[test]
fn values_are_clamped_at_birth_and_baselines_never_are() {
    let genetics = &rules().genetics;
    let mut state = irish(genetics);
    let blood = attribute_index("blood").expect("humour");
    let strength = attribute_index("strength").expect("stat");
    let (height, weight) = (0, 1);
    state.mean[blood] = 10_000;
    state.sd[blood] = 20_000;
    state.mean[strength] = 500; // below the floor of 1: the baseline stays
    state.sd[strength] = 30_000;
    state.mean[height] = 100_000;
    state.sd[height] = 30_000;
    state.mean[weight] = 30_000;
    state.sd[weight] = 20_000;
    let ctx = context(genetics, 13);
    let mut store = CharacterStore::default();
    let mut seen = [(i64::MAX, i64::MIN); 4];
    for _ in 0..800 {
        let id = founder(&mut store, &ctx, Sex::Male, &state);
        let record = record(&store, id);
        assert_eq!(record.mean[strength], 500, "a baseline is not clamped");
        for (slot, attribute) in [blood, strength, height, weight].into_iter().enumerate() {
            let value = record.value[attribute];
            seen[slot] = (seen[slot].0.min(value), seen[slot].1.max(value));
        }
    }
    assert_eq!(seen[0], (0, 10_000), "humours are held at both ends");
    assert_eq!(seen[1].0, 1_000, "a stat is floored at 1");
    assert!(seen[1].1 > 20_000, "and has no cap");
    assert_eq!(seen[2].0, 100_000, "height is floored at 100 cm");
    assert_eq!(seen[3].0, 30_000, "weight is floored at 30 kg");
}

#[test]
fn founders_follow_the_pops_carrier_and_founder_rates() {
    let genetics = &rules().genetics;
    let mut state = irish(genetics);
    let ctx = context(genetics, 14);
    // Prodigious memory's seeded founder rate for an Irish pop is 59,000,000 ppb.
    assert_eq!(state.founder["prodigious_memory"], 59_000_000);
    let mut store = CharacterStore::default();
    let samples = 8000;
    let mut with = 0;
    for _ in 0..samples {
        let id = founder(&mut store, &ctx, Sex::Female, &state);
        with += usize::from(record(&store, id).level["prodigious_memory"] > 0);
    }
    within(
        permille(with, samples),
        59,
        tolerance(59, samples),
        "prodigious memory",
    );
    // A founder's own haplogroup is not read again: the rate is the pop's, so changing it changes the result.
    state.founder.insert("prodigious_memory".into(), 0);
    let id = founder(&mut store, &ctx, Sex::Female, &state);
    assert_eq!(record(&store, id).level["prodigious_memory"], 0);
    // Graded founder levels follow founder_q: with a certain trait each level is 0.45 times the one below.
    state.founder.insert("beauty".into(), PPB);
    let mut counts = [0_usize; 7];
    for _ in 0..4000 {
        let id = founder(&mut store, &ctx, Sex::Female, &state);
        counts[usize::from(record(&store, id).level["beauty"])] += 1;
    }
    assert_eq!(counts[0], 0, "a certain trait always shows a level");
    // Weights 1 : 0.45 : 0.2025 ... sum to 1.80308: level 1 has about 55.5% and level 2 about 25.0%.
    within(
        permille(counts[1], 4000),
        555,
        tolerance(555, 4000),
        "level 1",
    );
    within(
        permille(counts[2], 4000),
        250,
        tolerance(250, 4000),
        "level 2",
    );
}

// --- children --------------------------------------------------------------------------------------------------------

#[test]
fn children_regress_towards_the_mean_by_one_minus_heritability() {
    let genetics = &rules().genetics;
    let state = irish(genetics);
    let ctx = context(genetics, 21);
    let mut store = CharacterStore::default();
    let none = archive("regress");
    let mut best = [(i64::MIN, 0_u64), (i64::MIN, 0_u64)];
    for _ in 0..300 {
        for (slot, sex) in [Sex::Male, Sex::Female].into_iter().enumerate() {
            let id = founder(&mut store, &ctx, sex, &state);
            let value = record(&store, id).value[0];
            if value > best[slot].0 {
                best[slot] = (value, id);
            }
        }
    }
    let (father, mother) = (best[0].1, best[1].1);
    let samples = 1500_i128;
    let mut totals = [0_i128; 9];
    for index in 0..samples {
        let sex = if index % 2 == 0 {
            Sex::Male
        } else {
            Sex::Female
        };
        let id = child(&mut store, &ctx, sex, (father, mother), &state, &none).expect("child");
        for (attribute, total) in totals.iter_mut().enumerate() {
            *total += i128::from(record(&store, id).value[attribute]);
        }
    }
    for (attribute, name) in ATTRIBUTES.iter().enumerate().take(9) {
        let (f, m) = (record(&store, father), record(&store, mother));
        let mean_b = i128::from(state.mean[attribute]);
        let middle = i128::from(f.value[attribute] + m.value[attribute]);
        let h = i128::from(genetics.heritability(attribute));
        let expected = mean_b + h * (middle - 2 * mean_b) / 2000;
        let measured = totals[attribute] / samples;
        let spread =
            i128::from(state.sd[attribute]) * i128::from(genetics.spread(attribute)) / 1000;
        // Five standard errors of the mean of 1500 draws.
        let tolerance = 5 * spread * 1000 / 38_730;
        assert!(
            (measured - expected).abs() <= tolerance + 5,
            "{name}: children average {measured}, expected {expected} +- {tolerance}"
        );
    }
    // The pull towards the mean for height (h = 0.8): the children keep about 80% of the parents' deviation.
    let middle = i128::from(record(&store, father).value[0] + record(&store, mother).value[0]);
    let deviation = middle / 2 - i128::from(state.mean[0]);
    assert!(
        deviation > 6_000,
        "the chosen parents are well above the mean: {deviation}"
    );
    let kept = (totals[0] / samples - i128::from(state.mean[0])) * 1000 / deviation;
    assert!(
        (720..=880).contains(&kept),
        "height keeps {kept} per mille of the deviation"
    );
}

#[test]
fn a_closed_population_keeps_each_stats_spread_over_ten_generations() {
    let genetics = &rules().genetics;
    let state = irish(genetics);
    let ctx = context(genetics, 22);
    let mut store = CharacterStore::default();
    let none = archive("spread");
    let mut people: Vec<(u64, Sex)> = Vec::new();
    for _ in 0..200 {
        people.push((founder(&mut store, &ctx, Sex::Male, &state), Sex::Male));
        people.push((founder(&mut store, &ctx, Sex::Female, &state), Sex::Female));
    }
    let mut pick = Lcg(5);
    for _ in 0..10 {
        let men: Vec<u64> = people
            .iter()
            .filter(|p| p.1 == Sex::Male)
            .map(|p| p.0)
            .collect();
        let women: Vec<u64> = people
            .iter()
            .filter(|p| p.1 == Sex::Female)
            .map(|p| p.0)
            .collect();
        let mut next = Vec::new();
        for index in 0..400 {
            let sex = if index % 2 == 0 {
                Sex::Male
            } else {
                Sex::Female
            };
            let parents = (men[pick.next(men.len())], women[pick.next(women.len())]);
            let id = child(&mut store, &ctx, sex, parents, &state, &none).expect("child");
            next.push((id, sex));
        }
        people = next;
    }
    // Every stat and every humour (the humours are held to 0..10, which trims their tails a little).
    for (attribute, name) in ATTRIBUTES.iter().enumerate() {
        let values: Vec<i128> = people
            .iter()
            .map(|p| i128::from(record(&store, p.0).value[attribute]))
            .collect();
        let count = i128::try_from(values.len()).expect("fits");
        let mean = values.iter().sum::<i128>() / count;
        let variance = values.iter().map(|v| (v - mean) * (v - mean)).sum::<i128>() / count;
        let sd = i128::from(state.sd[attribute]);
        // The variance ratio to the stat's sd squared: height near 6 cm (not near 1.5), within 25% (sd within about 12%).
        let ratio = variance * 100 / (sd * sd);
        assert!(
            (78..=125).contains(&ratio),
            "{name}: spread variance ratio {ratio}% after ten generations"
        );
    }
}

#[test]
fn a_childs_baseline_is_the_parents_average() {
    let genetics = &rules().genetics;
    let ctx = context(genetics, 23);
    let mut store = CharacterStore::default();
    let none = archive("baseline");
    let mut a = irish(genetics);
    a.mean[3] = 11_001;
    a.sd[3] = 2_001;
    let mut b = irish(genetics);
    b.mean[3] = 12_000;
    b.sd[3] = 2_000;
    let father = founder(&mut store, &ctx, Sex::Male, &a);
    let mother = founder(&mut store, &ctx, Sex::Female, &b);
    let id = child(&mut store, &ctx, Sex::Female, (father, mother), &a, &none).expect("child");
    // 11,001 and 12,000 average to 11,500.5, which rounds away from zero; 2,001 and 2,000 likewise.
    assert_eq!(record(&store, id).mean[3], 11_501);
    assert_eq!(record(&store, id).sd[3], 2_001);
}
