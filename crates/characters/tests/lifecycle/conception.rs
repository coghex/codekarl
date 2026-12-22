//! Conception odds, timing, and father selection.

use super::*;

// --- Conception -------------------------------------------------------------------------------------------------------------

fn conception(couple: &[Character], pops: &Pops, lifecycle: &LifeCycle, today: GameTime) -> u32 {
    let store = store_of(couple.to_vec());
    let mut env = Env::new("conception-chance");
    let world = world(quiet(), lifecycle, &mut env, pops);
    store
        .conception_ppb(&world, get(&store, 1), get(&store, 2), today)
        .expect("chance")
}

#[test]
fn the_conception_chance_is_the_worked_product_exactly() {
    let lifecycle = &rules().lifecycle;
    let today = date(768, 1, 1);
    // A woman of 35 (0.85) and a man of 40 (1.0), both of fecundity 10, trying: 0.2 x 0.85.
    let couple = couple(date(732, 6, 1), date(727, 6, 1));
    let pops = Pops::new();
    assert_eq!(conception(&couple, &pops, lifecycle, today), 170_000_000);
    // The Latin church's days of abstinence: x 0.85.
    let christian = Pops {
        religion: "christianity",
        ..Pops::new()
    };
    assert_eq!(
        conception(&couple, &christian, lifecycle, today),
        144_500_000
    );
    // Both fecundities 25 on the plateau: 0.2 x 2.5 x 2.5 is above 1, and the chance is capped at 1.
    let mut fertile = self::couple(date(743, 6, 1), date(738, 6, 1));
    for c in &mut fertile {
        c.genetics.value[8] = 25_000;
    }
    assert_eq!(conception(&fertile, &pops, lifecycle, today), 1_000_000_000);
    assert_eq!(
        conception(&fertile, &christian, lifecycle, today),
        1_000_000_000,
        "0.2 x 6.25 x 0.85 is still above 1"
    );
    // Fecundity 5 each: 0.2 x 0.5 x 0.5 (the stat is shown as thousandths, divided by 10).
    let mut barren = self::couple(date(743, 6, 1), date(738, 6, 1));
    for c in &mut barren {
        c.genetics.value[8] = 5_000;
    }
    assert_eq!(conception(&barren, &pops, lifecycle, today), 50_000_000);
}

#[test]
fn the_age_curves_are_linear_between_points_and_flat_beyond_their_ends() {
    let lifecycle = &rules().lifecycle;
    let today = date(768, 1, 1);
    let pops = Pops::new();
    // The woman's age and the man's, and the chance, with the other on the plateau (25 and 30).
    let chance = |woman_age: u16, man_age: u16| {
        conception(
            &couple(
                date(768 - woman_age - 1, 6, 1),
                date(768 - man_age - 1, 6, 1),
            ),
            &pops,
            lifecycle,
            today,
        )
    };
    assert_eq!(chance(25, 30), 200_000_000);
    assert_eq!(
        chance(14, 30),
        0,
        "below the first point's age: its factor 0"
    );
    assert_eq!(chance(60, 30), 0, "above the last: 0");
    // 47 lies at 0.17 between (45, 0.25) and (50, 0.05); a wife past 42 is avoiding (x 0.1).
    assert_eq!(chance(47, 30), 3_400_000);
    // A man of 16 lies a third of the way from (15, 0) to (18, 1): 0.2 / 3 rounded down.
    assert_eq!(chance(25, 16), 66_666_666);
    assert_eq!(chance(25, 90), 10_000_000, "above 80 the factor stays 0.05");
}

#[test]
fn the_relation_mode_sets_the_factor() {
    let lifecycle = &rules().lifecycle;
    let today = date(768, 1, 1);
    let pops = Pops::new();
    let mode = |edit: &dyn Fn(&mut [Character]), woman_age: u16| {
        let mut pair = couple(date(768 - woman_age - 1, 6, 1), date(727, 6, 1));
        edit(&mut pair);
        conception(&pair, &pops, lifecycle, today)
    };
    let nothing = |_: &mut [Character]| {};
    assert_eq!(mode(&nothing, 25), 200_000_000, "trying");
    // A noble husband wants four children: with four together it is neutral (x 0.5), with three it is still trying.
    let children = |count: u64| {
        move |pair: &mut [Character]| {
            for c in pair.iter_mut() {
                c.children = (10..10 + count).collect();
            }
        }
    };
    assert_eq!(mode(&children(3), 25), 200_000_000);
    assert_eq!(mode(&children(4), 25), 100_000_000, "neutral");
    // Avoidance (x 0.1) from the wife's 42nd year: 43 is 0.39 on the curve.
    assert_eq!(mode(&nothing, 43), 7_800_000);
    assert_eq!(mode(&nothing, 42), 9_200_000, "42 is 0.46 on the curve");
    // Lust or chastity moves it one step: chastity (+5) trying to neutral and neutral to avoidance, lust (-5) the other way.
    let lust = |value: i64| move |pair: &mut [Character]| pair[0].personality.vice[2] = value;
    assert_eq!(mode(&lust(5000), 25), 100_000_000);
    assert_eq!(mode(&lust(4999), 25), 200_000_000);
    assert_eq!(
        mode(&lust(-5000), 25),
        200_000_000,
        "trying cannot go further"
    );
    let neutral_then = |value: i64| {
        move |pair: &mut [Character]| {
            children(4)(pair);
            pair[0].personality.vice[2] = value;
        }
    };
    assert_eq!(
        mode(&neutral_then(5000), 25),
        20_000_000,
        "neutral to avoidance"
    );
    assert_eq!(
        mode(&neutral_then(-5000), 25),
        200_000_000,
        "neutral to trying"
    );
    // Low necessities in the wife's pop are avoidance too.
    let poor = Pops {
        necessities: 599,
        ..Pops::new()
    };
    let pair = couple(date(742, 6, 1), date(727, 6, 1));
    assert_eq!(conception(&pair, &poor, lifecycle, today), 20_000_000);
    let enough = Pops {
        necessities: 600,
        ..Pops::new()
    };
    assert_eq!(conception(&pair, &enough, lifecycle, today), 200_000_000);
}

/// The 1st on which conceptions are run, for couples whose chance is 1 or 0.
fn conceive(store: &mut CharacterStore, today: GameTime) -> Result<(), EventError> {
    let lifecycle = &rules().lifecycle;
    let pops = Pops::new();
    let mut env = Env::new("conceive");
    store.run_conceptions(&mut world(quiet(), lifecycle, &mut env, &pops), today)
}

/// A couple whose conception chance is 1: fecundity 25 on the plateau.
fn sure_couple() -> Vec<Character> {
    let mut pair = couple(date(743, 6, 1), date(738, 6, 1));
    for c in &mut pair {
        c.genetics.value[8] = 25_000;
    }
    pair
}

#[test]
fn a_conception_sets_the_father_and_the_due_1st_nine_months_on_and_survives_a_save() {
    let mut store = store_of(sure_couple());
    conceive(&mut store, date(768, 1, 1)).expect("conceptions");
    let wife = get(&store, 1);
    assert_eq!(wife.life.pregnant_by, Some(2));
    assert_eq!(wife.life.due, Some(date(768, 10, 1)));
    assert_eq!(get(&store, 2).life.pregnant_by, None, "men do not conceive");
    // A pregnant woman does not conceive again.
    conceive(&mut store, date(768, 2, 1)).expect("conceptions");
    assert_eq!(get(&store, 1).life.due, Some(date(768, 10, 1)));
    // The pregnancy is canonical, saved state.
    let bytes = store.to_bytes().expect("encode");
    let loaded = CharacterStore::from_bytes(&bytes).expect("decode");
    assert_eq!(loaded, store);
    assert_eq!(get(&loaded, 1).life.pregnant_by, Some(2));
    assert_eq!(get(&loaded, 1).life.due, Some(date(768, 10, 1)));
}

#[test]
fn the_first_success_wins_among_husbands_in_identifier_order() {
    // Three husbands listed out of order: 7 is barren, 5 and 3 are sure; 3 comes first by identifier.
    let mut wife = person(1, date(743, 6, 1), "a", Sex::Female);
    wife.genetics.value[8] = 25_000;
    wife.spouses = vec![7, 5, 3];
    let husband = |id: u64, fecundity: i64| {
        let mut h = person(id, date(738, 6, 1), "a", Sex::Male);
        h.genetics.value[8] = fecundity;
        h.spouses = vec![1];
        h
    };
    let mut store = store_of(vec![
        wife.clone(),
        husband(7, 0),
        husband(5, 25_000),
        husband(3, 25_000),
    ]);
    conceive(&mut store, date(768, 1, 1)).expect("conceptions");
    assert_eq!(get(&store, 1).life.pregnant_by, Some(3));
    // Without 3 and 5 the barren husband cannot succeed.
    let mut store = store_of(vec![wife, husband(7, 0)]);
    conceive(&mut store, date(768, 1, 1)).expect("conceptions");
    assert_eq!(get(&store, 1).life.pregnant_by, None);
}

#[test]
fn a_woman_may_conceive_again_on_the_1st_of_her_nursing_deadline() {
    let mut pair = sure_couple();
    pair[0].life.nursing_until = Some(date(769, 1, 1));
    let mut store = store_of(pair);
    conceive(&mut store, date(768, 12, 1)).expect("conceptions");
    assert_eq!(get(&store, 1).life.pregnant_by, None, "still nursing");
    conceive(&mut store, date(769, 1, 1)).expect("conceptions");
    assert_eq!(
        get(&store, 1).life.pregnant_by,
        Some(2),
        "on the deadline's own 1st"
    );
}

#[test]
fn only_live_husbands_count_and_only_men() {
    let mut pair = sure_couple();
    pair[0].spouses = vec![2, 9];
    let mut store = store_of(pair);
    conceive(&mut store, date(768, 1, 1)).expect("conceptions");
    assert_eq!(get(&store, 1).life.pregnant_by, Some(2), "9 is not live");
    let mut widow = sure_couple();
    widow[0].spouses = vec![9];
    let mut store = store_of(vec![widow[0].clone()]);
    conceive(&mut store, date(768, 1, 1)).expect("conceptions");
    assert_eq!(get(&store, 1).life.pregnant_by, None);
}
