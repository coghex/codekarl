//! Childhood nutrition, growth, height bounds and persistence.

use super::*;

// ======================================================================================================================
// Height
// ======================================================================================================================

#[test]
fn born_at_800_then_1000_has_two_samples_a_mean_of_900_and_no_offset() {
    let (pops, mut store) = (Pops::new(), CharacterStore::default());
    pops.feed("a", 800);
    let id = founder(
        &mut store,
        &pops,
        Sex::Male,
        "a",
        date(780, 3, 5),
        date(780, 3, 5),
    );
    let c = get(&store, id);
    assert_eq!(
        (c.life.food_count, c.life.food_sum, c.life.height_offset),
        (1, 800, 0)
    );
    pops.feed("a", 1000);
    birthdays(&mut store, &pops, "two", 780, 0, 1);
    let c = get(&store, id);
    assert_eq!((c.life.food_count, c.life.food_sum), (2, 1800));
    // The mean is 900, the reference: no offset now, and none at adulthood if nothing else is sampled.
    assert_eq!(c.life.height_offset, 0);
    assert_eq!(
        height_offset(&rules().lifecycle.nutrition, 2, 1800, 18, None),
        Ok(0)
    );
}

#[test]
fn the_offset_of_age_7_with_eight_samples_of_7201_is_one_thousandth_not_two() {
    // Mean 900.125: the adult offset is 0.03 x 0.125 cm = 3.75 thousandths; x 7/18 is 1.458, which rounds once to 1 (rounding the
    // adult offset first, to 4, would give 1.56, which is 2).
    let nutrition = &rules().lifecycle.nutrition;
    assert_eq!(height_offset(nutrition, 8, 7201, 7, None), Ok(1));
    assert_eq!(expected_offset(7201, 8, 7), 1);
    // And through a character: birth at 901 and seven birthdays at 900 give 8 samples summing 7201 at age 7.
    let (pops, mut store) = (Pops::new(), CharacterStore::default());
    pops.feed("a", 901);
    let id = founder(
        &mut store,
        &pops,
        Sex::Male,
        "a",
        date(780, 3, 5),
        date(780, 3, 5),
    );
    pops.feed("a", 900);
    birthdays(&mut store, &pops, "seven", 780, 0, 7);
    let c = get(&store, id);
    assert_eq!((c.life.food_count, c.life.food_sum), (8, 7201));
    assert_eq!(c.life.height_offset, 1);
}

#[test]
fn a_varying_childhood_with_a_pop_move_gives_the_mean_based_offset() {
    // 700 in pop a to the 9th birthday, then a move to pop b at 1000: samples at ages 0..=9 are 700 (10 of them), at 10..=18 are 1000.
    let (pops, mut store) = (Pops::new(), CharacterStore::default());
    pops.feed("a", 700);
    pops.feed("b", 1000);
    let id = founder(
        &mut store,
        &pops,
        Sex::Male,
        "a",
        date(780, 3, 5),
        date(780, 3, 5),
    );
    birthdays(&mut store, &pops, "move-a", 780, 0, 9);
    assert_eq!(get(&store, id).life.food_count, 10);
    let mut env = Env::new("move");
    store
        .move_to_with_events(
            &mut world(quiet(), &rules().lifecycle, &mut env, &pops),
            id,
            locator("b"),
            date(789, 4, 1),
        )
        .expect("moved");
    birthdays(&mut store, &pops, "move-b", 780, 9, 18);
    let c = get(&store, id);
    assert_eq!((c.life.food_count, c.life.food_sum), (19, 7000 + 9000));
    // 0.03 x (16000 / 19 - 900) = -1.7368 cm: -1737 thousandths.
    assert_eq!(c.life.height_offset, -1737);
    assert_eq!(c.life.height_offset, expected_offset(16_000, 19, 18));
}

#[test]
fn the_offset_is_capped_at_plus_2_and_minus_8_centimetres() {
    for (food, adult, half) in [
        (1000_u16, 2000_i64, 1000_i64),
        (0, -8000, -4000),
        (1400, 2000, 1000),
    ] {
        let (pops, mut store) = (Pops::new(), CharacterStore::default());
        pops.feed("a", food);
        let id = founder(
            &mut store,
            &pops,
            Sex::Male,
            "a",
            date(780, 3, 5),
            date(780, 3, 5),
        );
        birthdays(&mut store, &pops, "cap-9", 780, 0, 9);
        assert_eq!(get(&store, id).life.height_offset, half, "food {food} at 9");
        birthdays(&mut store, &pops, "cap-18", 780, 9, 18);
        assert_eq!(
            get(&store, id).life.height_offset,
            adult,
            "food {food} at 18"
        );
    }
}

#[test]
fn the_18th_birthdays_sample_is_the_last_and_the_offset_is_fixed_after() {
    let (pops, mut store) = (Pops::new(), CharacterStore::default());
    pops.feed("a", 500);
    let id = founder(
        &mut store,
        &pops,
        Sex::Male,
        "a",
        date(780, 3, 5),
        date(780, 3, 5),
    );
    birthdays(&mut store, &pops, "last-17", 780, 0, 17);
    let before = get(&store, id).life.clone();
    assert_eq!(before.food_count, 18);
    // The 18th birthday adds its sample (up to 19 in all) and fixes the offset; later birthdays, even at a different food, change nothing.
    pops.feed("a", 1000);
    birthdays(&mut store, &pops, "last-18", 780, 17, 18);
    let fixed = get(&store, id).life.clone();
    assert_eq!((fixed.food_count, fixed.food_sum), (19, 18 * 500 + 1000));
    assert_eq!(fixed.height_offset, expected_offset(10_000, 19, 18));
    pops.feed("a", 0);
    birthdays(&mut store, &pops, "last-30", 780, 18, 30);
    let later = get(&store, id).life.clone();
    assert_eq!(
        (later.food_count, later.food_sum, later.height_offset),
        (fixed.food_count, fixed.food_sum, fixed.height_offset)
    );
}

#[test]
fn a_founder_created_at_10_and_one_created_at_20() {
    let (pops, mut store) = (Pops::new(), CharacterStore::default());
    pops.feed("a", 600);
    let at_10 = founder(
        &mut store,
        &pops,
        Sex::Male,
        "a",
        date(780, 3, 5),
        date(790, 3, 5),
    );
    let at_20 = founder(
        &mut store,
        &pops,
        Sex::Male,
        "a",
        date(770, 3, 5),
        date(790, 3, 5),
    );
    // One sample at creation. At 10 the offset is the adult one x 10/18; at 20 it is the adult one at once.
    let (young, old) = (
        get(&store, at_10).life.clone(),
        get(&store, at_20).life.clone(),
    );
    assert_eq!((young.food_count, young.food_sum), (1, 600));
    assert_eq!((old.food_count, old.food_sum), (1, 600));
    assert_eq!(young.height_offset, expected_offset(600, 1, 10));
    assert_eq!(old.height_offset, expected_offset(600, 1, 18));
    assert_eq!(old.height_offset, -8000, "0.03 x -300 = -9, capped at -8");
    // The one created at 10 goes on sampling to 18; the one created at 20 never does.
    pops.feed("a", 1000);
    birthdays(&mut store, &pops, "created-10", 780, 10, 18);
    birthdays(&mut store, &pops, "created-20", 770, 20, 25);
    let (young, old) = (
        get(&store, at_10).life.clone(),
        get(&store, at_20).life.clone(),
    );
    assert_eq!((young.food_count, young.food_sum), (9, 600 + 8 * 1000));
    assert_eq!(young.height_offset, expected_offset(8600, 9, 18));
    assert_eq!((old.food_count, old.height_offset), (1, -8000));
}

#[test]
fn a_woman_with_neutral_food_reads_her_base_height_across_adulthood_save_load_and_archive() {
    let (pops, mut store) = (Pops::new(), CharacterStore::default());
    pops.feed("a", 900);
    let id = founder(
        &mut store,
        &pops,
        Sex::Female,
        "a",
        date(780, 3, 5),
        date(780, 3, 5),
    );
    let genetics = &rules().genetics;
    let genetic = get(&store, id).genetics.value[0];
    assert_eq!(genetics.female_offset(0), -12_000);
    let base = genetic - 12_000;
    assert_eq!(get(&store, id).base_height(genetics), base);
    for (years, tag) in [(18, "w-18"), (30, "w-30"), (45, "w-45")] {
        birthdays(&mut store, &pops, tag, 780, 0, years);
        let c = get(&store, id);
        assert_eq!(c.life.height_offset, 0);
        assert_eq!(
            c.shown_height(genetics),
            base,
            "at {years}: not her genetic height"
        );
        assert_eq!(c.shown_stat(genetics, 0), base);
    }
    // Save and load: the record, its food record and its shown height come back as they were.
    let bytes = store.to_bytes().expect("encode");
    let loaded = CharacterStore::from_bytes(&bytes).expect("decode");
    assert_eq!(get(&loaded, id), get(&store, id));
    assert_eq!(get(&loaded, id).shown_height(genetics), base);
    assert_eq!(get(&loaded, id).life.food_count, 19);
    // Archive: she dies, and her archived record reads the same height and weight.
    let mut env = Env::new("w-archive");
    let shown_weight = get(&store, id).shown_weight();
    store
        .die_with_events(
            &mut world(quiet(), &rules().lifecycle, &mut env, &pops),
            id,
            date(830, 1, 1),
            "fever",
        )
        .expect("died");
    let archived = env.archive.get(id).expect("read").expect("archived");
    assert_eq!(archived.shown_height(genetics), base);
    assert_eq!(archived.base_height(genetics), base);
    assert_eq!(archived.shown_weight(), shown_weight);
    assert_eq!(archived.life.food_count, 19);
}

#[test]
fn shown_height_is_held_to_the_floor_once_and_last() {
    // A genetic 105 cm woman has a base of 93 (the -12 offset). With a +2 nutrition offset she is 95, which the floor of 100 holds: the
    // floor applies to the total, once, last. Flooring the base first would show 102.
    let genetics = &rules().genetics;
    let mut c = person(1, date(780, 3, 5), "a", Sex::Female);
    c.genetics.value[0] = 105_000;
    c.life.height_offset = 2000;
    assert_eq!(c.base_height(genetics), 93_000);
    assert_eq!(c.shown_height(genetics), 100_000);
    // Above the floor the total is shown as it is.
    c.genetics.value[0] = 115_000;
    assert_eq!(c.shown_height(genetics), 105_000);
}

#[test]
fn r13_child_height_samples_food_not_blended_needs() {
    let mut pops = Pops::new();
    pops.blend = Some(500);
    pops.feed("a", 0);
    let mut store = CharacterStore::default();
    let id = founder(
        &mut store,
        &pops,
        Sex::Male,
        "a",
        date(768, 3, 5),
        date(768, 3, 5),
    );
    assert_eq!(get(&store, id).life.food_sum, 0);
    birthdays(&mut store, &pops, "r13-food-only", 768, 0, 1);
    assert_eq!(get(&store, id).life.food_count, 2);
    assert_eq!(get(&store, id).life.food_sum, 0);
}

// ======================================================================================================================
// Determinism and the records
// ======================================================================================================================

#[test]
fn a_childhood_is_deterministic_under_the_seed_and_its_record_round_trips() {
    let run = |tag: &str| {
        let (pops, mut store) = (Pops::new(), CharacterStore::default());
        pops.feed("a", 750);
        let id = founder(
            &mut store,
            &pops,
            Sex::Female,
            "a",
            date(780, 3, 5),
            date(780, 3, 5),
        );
        birthdays(&mut store, &pops, tag, 780, 0, 20);
        apply_food(&mut store, date(800, 1, 1), 2000, 2400);
        (store.to_bytes().expect("encode"), id)
    };
    let (first, id) = run("det-a");
    let (second, _) = run("det-b");
    assert_eq!(first, second, "the same seed gives the same bytes");
    let loaded = CharacterStore::from_bytes(&first).expect("decode");
    assert_eq!(loaded.to_bytes().expect("encode"), first);
    let c = get(&loaded, id);
    assert_eq!(c.life.food_count, 19);
    assert!(c.life.height_offset < 0 && c.life.height_offset >= -8000);
    assert!(c.shown_weight() >= 30_000);
}

#[test]
fn a_child_born_into_the_store_starts_its_food_record_at_birth() {
    // `create_child` takes the first sample at birth, and the child's weight is its base weight.
    let (pops, mut store) = (Pops::new(), CharacterStore::default());
    pops.feed("a", 850);
    let father = founder(
        &mut store,
        &pops,
        Sex::Male,
        "a",
        date(760, 3, 5),
        date(780, 3, 5),
    );
    let mother = founder(
        &mut store,
        &pops,
        Sex::Female,
        "a",
        date(762, 3, 5),
        date(780, 3, 5),
    );
    let archive = Archive::open(path("born-arch")).expect("archive");
    let ctx = Context {
        rules: &rules().genetics,
        personality: &rules().personality,
        events: quiet(),
        lifecycle: &rules().lifecycle,
        seed: 3,
        tick: date(781, 1, 1),
    };
    let mut env = Env::new("born");
    let child = store
        .create_child_with_events(
            &mut world(quiet(), &rules().lifecycle, &mut env, &pops),
            &ctx,
            NewCharacter {
                name: String::new(),
                sex: Sex::Female,
                birth: date(781, 1, 1),
                pop: locator("a"),
                house: String::new(),
            },
            &irish(),
            &ck_characters::Lineage {
                father,
                mother,
                archive: &archive,
            },
        )
        .expect("a child");
    let c = get(&store, child);
    assert_eq!(
        (c.life.food_count, c.life.food_sum, c.life.food_age),
        (1, 850, 0)
    );
    assert_eq!(c.life.height_offset, 0);
    assert_eq!(
        c.shown_weight(),
        c.base_weight(&rules().genetics).max(30_000)
    );
    assert_eq!(
        c.shown_height(&rules().genetics),
        c.base_height(&rules().genetics).max(100_000)
    );
}

#[test]
fn the_birth_day_sample_is_replaced_once_after_the_step_and_only_for_the_days_newborns() {
    // A child created before the step holds the value it saw; the phase C pass replaces it with the day's, keeping one sample, and
    // leaves a character born another day alone.
    let (pops, mut store) = (Pops::new(), CharacterStore::default());
    pops.feed("a", 810);
    let born = founder(
        &mut store,
        &pops,
        Sex::Male,
        "a",
        date(780, 3, 5),
        date(780, 3, 5),
    );
    let older = founder(
        &mut store,
        &pops,
        Sex::Male,
        "a",
        date(779, 3, 5),
        date(780, 3, 5),
    );
    assert_eq!(get(&store, born).life.food_sum, 810);
    pops.feed("a", 819);
    let mut env = Env::new("birth-sample");
    store
        .run_birth_samples(
            &mut world(quiet(), &rules().lifecycle, &mut env, &pops),
            date(780, 3, 5),
        )
        .expect("samples");
    let c = get(&store, born);
    assert_eq!(
        (c.life.food_count, c.life.food_sum, c.life.food_age),
        (1, 819, 0)
    );
    assert_eq!(c.life.height_offset, 0);
    assert_eq!(get(&store, older).life.food_sum, 810, "born another day");
    // Run again on the same day: still one sample.
    store
        .run_birth_samples(
            &mut world(quiet(), &rules().lifecycle, &mut env, &pops),
            date(780, 3, 5),
        )
        .expect("samples");
    assert_eq!(get(&store, born).life.food_count, 1);
}

#[test]
fn a_height_coefficient_the_loader_admits_reaches_the_cap_instead_of_overflowing() {
    // `height_per_food_point` and `height_reference` of 9e15 are 9e18 thousandths each and fit 64 bits: the product of the coefficient
    // and the reference term is far past 128 bits, and the cap of -8 cm still decides the adult offset. At age 2 it is -8 x 2/18 = -0.889.
    let huge = 9_000_000_000_000_000_000_i64;
    let lifecycle = lifecycle_with(|l| {
        l.nutrition.height_per_food_milli = huge;
        l.nutrition.height_reference_milli = huge;
    });
    let nutrition = &lifecycle.nutrition;
    assert_eq!(height_offset(nutrition, 3, 2700, 2, None), Ok(-889));
    assert_eq!(height_offset(nutrition, 3, 2700, 18, None), Ok(-8000));
    // Above the reference the same size reaches the other cap: 9e18 x (1e6 - 9e18/1000) is negative too, so use a tiny reference.
    let rich = lifecycle_with(|l| {
        l.nutrition.height_per_food_milli = huge;
        l.nutrition.height_reference_milli = 0;
    });
    assert_eq!(height_offset(&rich.nutrition, 3, 2700, 18, None), Ok(2000));
    assert_eq!(height_offset(&rich.nutrition, 3, 2700, 9, None), Ok(1000));
    // Through the pass: the birthdays at 1 and 2 keep all three samples and the offset follows.
    let (pops, mut store) = (Pops::new(), CharacterStore::default());
    pops.feed("a", 900);
    let id = founder(
        &mut store,
        &pops,
        Sex::Male,
        "a",
        date(780, 3, 5),
        date(780, 3, 5),
    );
    let mut env = Env::new("huge-height");
    for year in [781, 782] {
        store
            .run_birthdays(
                &mut world(quiet(), lifecycle, &mut env, &pops),
                date(year, 3, 5),
            )
            .expect("a birthday with admitted coefficients");
    }
    let c = get(&store, id);
    assert_eq!((c.life.food_count, c.life.food_sum), (3, 2700));
    assert_eq!(c.life.height_offset, -889);
}

#[test]
fn the_pops_protein_record_adds_a_term_to_the_height_offset() {
    let nutrition = &rules().lifecycle.nutrition;
    let record = |permille: i64| Some(permille * 1_000_000);
    // A mean of 900 is the food reference: no food term. A record of 150 per mille is 0.02 cm x 30 above 120.
    assert_eq!(height_offset(nutrition, 3, 2700, 18, record(150)), Ok(600));
    assert_eq!(height_offset(nutrition, 3, 2700, 9, record(150)), Ok(300));
    assert_eq!(height_offset(nutrition, 3, 2700, 18, record(120)), Ok(0));
    assert_eq!(height_offset(nutrition, 3, 2700, 18, record(90)), Ok(-600));
    // No record, no term.
    assert_eq!(height_offset(nutrition, 3, 2700, 18, None), Ok(0));
    // The terms add before the cap: food 1000 (+3 cm) and protein 150 (+0.6 cm) hold at +2, and at age 9 they are +1.
    assert_eq!(height_offset(nutrition, 3, 3000, 18, record(150)), Ok(2000));
    assert_eq!(height_offset(nutrition, 3, 3000, 9, record(150)), Ok(1000));
    // A lean childhood with little protein adds to the loss: food 800 (-3 cm) and protein 90 (-0.6 cm).
    assert_eq!(height_offset(nutrition, 3, 2400, 18, record(90)), Ok(-3600));
}
