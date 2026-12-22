//! Daily nutrition, baseline and weight changes.

use super::*;

#[test]
fn r13_balanced_and_gluttonous_weights_survive_reload() {
    let mut neutral = person(1, date(760, 1, 1), "a", Sex::Male);
    let mut glutton = person(2, date(760, 1, 1), "a", Sex::Male);
    neutral.life.weight = 70_000;
    glutton.life.weight = 70_000;
    glutton.personality.vice[4] = -7000;
    let mut uninterrupted = store_of(vec![neutral, glutton]);
    let mut resumed = CharacterStore::from_bytes(&uninterrupted.to_bytes().unwrap()).unwrap();
    for day in 0..30 {
        apply_food(&mut uninterrupted, date(780, 1, 1), 2500, 2500);
        apply_food(&mut resumed, date(780, 1, 1), 2500, 2500);
        if day == 14 {
            resumed = CharacterStore::from_bytes(&resumed.to_bytes().unwrap()).unwrap();
        }
    }
    assert_eq!(get(&uninterrupted, 1).shown_weight(), 70_000);
    assert_eq!(get(&uninterrupted, 2).shown_weight(), 70_510);
    assert_eq!(
        uninterrupted.to_bytes().unwrap(),
        resumed.to_bytes().unwrap()
    );
    for _ in 0..300 {
        apply_food(&mut uninterrupted, date(780, 1, 1), 0, 4000);
    }
    assert_eq!(
        get(&uninterrupted, 1).shown_weight(),
        get(&uninterrupted, 2).shown_weight()
    );
}

#[test]
fn r11_founder_starts_at_height_floor_when_baseline_is_lighter() {
    let pops = Pops::new();
    let now = date(768, 3, 5);
    let ctx = Context {
        rules: &rules().genetics,
        personality: &rules().personality,
        events: quiet(),
        lifecycle: &rules().lifecycle,
        seed: 11,
        tick: now,
    };
    let mut genes = irish();
    genes.mean[0] = 175_000;
    genes.mean[1] = 30_000;
    genes.sd[0] = 0;
    genes.sd[1] = 0;
    let mut store = CharacterStore::default();
    let id = store
        .create_founder(
            &ctx,
            NewCharacter {
                name: String::new(),
                sex: Sex::Male,
                birth: now,
                pop: locator("a"),
                house: String::new(),
            },
            &genes,
            &pops,
        )
        .unwrap();
    let c = get(&store, id);
    assert_eq!(c.shown_height(&rules().genetics), 175_000);
    assert_eq!(c.shown_weight(), 36_750);
}

#[test]
fn r11_height_floor_stops_losses_and_birthday_does_not_lift_weight() {
    let pops = Pops::new();
    pops.feed("a", 0);
    let mut short = person(1, date(760, 3, 5), "a", Sex::Male);
    short.genetics.value[0] = 150_000;
    short.genetics.value[1] = 30_000;
    short.life.weight = 30_000;
    let mut tall = person(2, date(760, 3, 5), "a", Sex::Male);
    tall.genetics.value[0] = 175_000;
    tall.genetics.value[1] = 30_000;
    tall.life.weight = 36_750;
    let mut store = store_of(vec![short, tall]);
    apply_food(&mut store, date(780, 3, 5), 0, 4000);
    assert_eq!(get(&store, 1).shown_weight(), 30_000);
    assert_eq!(get(&store, 2).shown_weight(), 36_750);

    let full = Pops::new();
    let mut child = person(3, date(768, 3, 5), "a", Sex::Male);
    child.genetics.value[0] = 158_000;
    child.genetics.value[1] = 30_000;
    child.life.weight = 30_000;
    child.life.food_count = 1;
    child.life.food_sum = 1000;
    child.life.food_age = 0;
    let mut children = store_of(vec![child]);
    birthdays(&mut children, &full, "r11-child-birthdays", 768, 0, 1);
    assert_eq!(get(&children, 3).shown_height(&rules().genetics), 158_111);
    assert_eq!(get(&children, 3).shown_weight(), 30_000);
    birthdays(&mut children, &full, "r11-child-birthdays-2", 768, 1, 2);
    assert_eq!(get(&children, 3).shown_height(&rules().genetics), 158_222);
    assert_eq!(get(&children, 3).shown_weight(), 30_000);
    full.feed("a", 0);
    apply_food(&mut children, date(770, 3, 5), 0, 4000);
    assert_eq!(get(&children, 3).shown_weight(), 30_000);
}

#[test]
fn absent_cell_meal_leaves_weight_unchanged() {
    let mut c = person(1, date(760, 1, 1), "a", Sex::Male);
    c.life.weight = 40_000;
    let mut store = store_of(vec![c]);
    store
        .run_daily_food_weights(
            date(780, 1, 1),
            &rules().genetics,
            &rules().lifecycle.nutrition,
            &rules().food_energy,
            &BTreeMap::new(),
            &ck_economy::body::BodyRules::default(),
            &Pops::new(),
        )
        .unwrap();
    assert_eq!(get(&store, 1).shown_weight(), 40_000);
}

// ======================================================================================================================
// Strength (CK-459 §2.5)
// ======================================================================================================================

const DAILY_UNITS: i64 = 1000;

// a point a year, in 365ths of a thousandth of a point

#[test]
fn a_well_fed_character_holds_its_effective_baseline() {
    let genetics = &rules().genetics;
    let mut c = person(1, date(760, 1, 1), "a", Sex::Male);
    let base = c.base_weight(genetics);
    c.life.weight = base;
    let baseline = c.shown_strength(genetics);
    let mut store = store_of(vec![c]);
    for _ in 0..30 {
        apply_food(&mut store, date(780, 1, 1), 2500, 2500);
    }
    // After thirty days of a full table the shown strength is unchanged.
    assert_eq!(get(&store, 1).shown_strength(genetics), baseline);
    assert_eq!(
        get(&store, 1).life.strength_units,
        baseline * ck_economy::weight::STRENGTH_UNITS
    );
}

#[test]
fn a_starved_character_loses_a_365th_of_a_point_a_day_down_to_three_below_and_no_further() {
    let genetics = &rules().genetics;
    let mut c = person(1, date(760, 1, 1), "a", Sex::Male);
    let base = c.base_weight(genetics);
    let baseline = c.shown_strength(genetics);
    c.life.weight = base * 80 / 100; // below 850 per mille
    let mut store = store_of(vec![c]);
    for day in 1..=10 {
        apply_food(&mut store, date(780, 1, 1), 2500, 2500);
        assert_eq!(
            get(&store, 1).life.strength_units,
            baseline * ck_economy::weight::STRENGTH_UNITS - day * DAILY_UNITS,
            "day {day}"
        );
    }
    // Set at b - 3 and starved, it falls no further.
    let mut at_floor = person(2, date(760, 1, 1), "a", Sex::Male);
    at_floor.life.weight = at_floor.base_weight(genetics) * 80 / 100;
    at_floor.life.strength_units = (baseline - 3000) * ck_economy::weight::STRENGTH_UNITS;
    let mut store = store_of(vec![at_floor]);
    for _ in 0..5 {
        apply_food(&mut store, date(780, 1, 1), 2500, 2500);
    }
    assert_eq!(get(&store, 2).shown_strength(genetics), baseline - 3000);
}

#[test]
fn a_fed_character_below_its_baseline_climbs_back_a_365th_of_a_point_a_day() {
    let genetics = &rules().genetics;
    let mut c = person(1, date(760, 1, 1), "a", Sex::Male);
    c.life.weight = c.base_weight(genetics);
    let baseline = c.shown_strength(genetics);
    let start = (baseline - 2000) * ck_economy::weight::STRENGTH_UNITS;
    c.life.strength_units = start;
    let mut store = store_of(vec![c]);
    for day in 1..=7 {
        apply_food(&mut store, date(780, 1, 1), 2500, 2500);
        assert_eq!(
            get(&store, 1).life.strength_units,
            start + day * DAILY_UNITS
        );
    }
}

#[test]
fn ck622_supper_changes_only_its_diners_weight_and_noon_changes_strength() {
    use ck_economy::food_energy::CellEnergy;

    let genetics = &rules().genetics;
    let mut diner = person(1, date(760, 1, 1), "a", Sex::Male);
    diner.life.weight = diner.base_weight(genetics) * 80 / 100;
    let initial_weight = diner.life.weight;
    let initial_strength = diner.shown_strength(genetics) * ck_economy::weight::STRENGTH_UNITS;
    diner.life.strength_units = initial_strength;
    let mut absent = diner.clone();
    absent.id = 2;
    absent.pop.place = "b".to_owned();
    let mut store = store_of(vec![diner, absent]);
    let meal = CellEnergy {
        intake: 0,
        burn: 4000,
    };
    let meals = BTreeMap::from([(("a".to_owned(), 0), vec![Some(meal); 10])]);
    let body = ck_economy::body::BodyRules::default();
    let pops = Pops::new();
    store
        .run_supper_weights(
            date(780, 1, 1),
            genetics,
            &rules().lifecycle.nutrition,
            &rules().food_energy,
            &meals,
            &body,
            &pops,
        )
        .unwrap();
    let supper_weight = get(&store, 1).life.weight;
    assert!(supper_weight < initial_weight);
    assert_eq!(get(&store, 2).life.weight, initial_weight);
    assert_eq!(get(&store, 1).life.strength_units, initial_strength);
    store.run_noon_strength(genetics, &body, &pops).unwrap();
    assert_eq!(get(&store, 1).life.weight, supper_weight);
    assert_eq!(get(&store, 2).life.weight, initial_weight);
    assert_eq!(
        get(&store, 1).life.strength_units,
        initial_strength - DAILY_UNITS
    );
}
