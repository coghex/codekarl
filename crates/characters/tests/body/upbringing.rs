//! Upbringing, household snapshots, noise and calling changes.

use super::*;

#[test]
fn a_worked_yearly_pull_toward_a_two_parent_one_sibling_household() {
    // Household average: vice (3000 - 1000 + 1000) / 3 = 1000, manner (10000 + 0 + 5000) / 3 = 5000. The child at 5000 and 0 moves 4%
    // of the way: 5000 + 0.04 (1000 - 5000) = 4840 and 0 + 0.04 (5000 - 0) = 200. With no noise nothing else moves it.
    let members = household(10, (5000, 0), [(3000, 10_000), (-1000, 0)], (1000, 5000));
    let (store, _) = brought_up(no_noise(), "worked", members, quiet(), date(800, 6, 1));
    let child = get(&store, 3);
    assert_eq!(child.personality.vice[0], 4840);
    assert_eq!(child.personality.manner[0], 200);
    // The other pairs are all 0 in a household of 0: nothing to move.
    assert_eq!(child.personality.vice[1..], [0; 6]);
    assert_eq!(child.personality.manner[1..], [0; 8]);
    // Only the child had a birthday: the household's own values stand.
    assert_eq!(get(&store, 1).personality.vice[0], 3000);
    assert_eq!(get(&store, 4).personality.manner[0], 5000);
}

#[test]
fn the_pull_is_exact_and_rounded_once_to_the_thousandth() {
    // A household of both parents at one value (the sibling taken away): a child at 0 toward 1 moves 0.04 thousandths, which is 0; toward
    // 13 it moves 0.52, which rounds to 1; a child at 13 toward 0 reaches 12.48, which is 12; at -13 toward 0 it reaches -12.48, which
    // is -12; and at 0 toward -13 it moves -0.52, which rounds away from zero to -1.
    for (child, parent, want) in [
        (0, 1, 0),
        (0, 13, 1),
        (13, 0, 12),
        (-13, 0, -12),
        (0, -13, -1),
    ] {
        let mut members = household(10, (child, 0), [(parent, 0), (parent, 0)], (parent, 0));
        members.remove(3);
        let (store, _) = brought_up(no_noise(), "rounded", members, quiet(), date(800, 6, 1));
        assert_eq!(
            get(&store, 3).personality.vice[0],
            want,
            "child {child} toward {parent}"
        );
    }
}

#[test]
fn a_child_with_no_household_takes_only_the_noise() {
    // No parent and no sibling in the store: with no noise nothing moves, and with the shipped noise the values are drawn.
    let mut child = person(3, date(790, 6, 1), "a", Sex::Male);
    child.personality.vice[0] = 5000;
    child.personality.manner[0] = -3000;
    let (store, _) = brought_up(
        no_noise(),
        "alone-still",
        vec![child.clone()],
        quiet(),
        date(800, 6, 1),
    );
    assert_eq!(get(&store, 3).personality, child.personality);
    let (store, _) = brought_up(
        &rules().lifecycle,
        "alone-drawn",
        vec![child.clone()],
        quiet(),
        date(800, 6, 1),
    );
    assert_ne!(get(&store, 3).personality.vice, child.personality.vice);
    // Parents who are not live (here: recorded but absent) are no household either.
    let mut orphan = child.clone();
    (orphan.father, orphan.mother) = (1, 2);
    let (store, _) = brought_up(no_noise(), "orphan", vec![orphan], quiet(), date(800, 6, 1));
    assert_eq!(get(&store, 3).personality, child.personality);
}

#[test]
fn the_noise_has_the_spread_of_the_data_over_a_large_sample() {
    // 400 children with no household and every value at 0 turn 10 on one day: each value is one draw of the noise, so the sample's
    // spread is the data's (0.48 for a vice/virtue, 1.28 for a manner), its mean 0. The seed is fixed, so the result is exact.
    let children: Vec<Character> = (1..=400)
        .map(|id| person(id, date(790, 6, 1), "a", Sex::Male))
        .collect();
    let (store, _) = brought_up(
        &rules().lifecycle,
        "spread",
        children,
        quiet(),
        date(800, 6, 1),
    );
    let (mut vice, mut manner) = (Vec::new(), Vec::new());
    for c in store.iter() {
        vice.extend(c.personality.vice);
        manner.extend(c.personality.manner);
    }
    for (name, sample, spread) in [("vice", &vice, 480_i128), ("manner", &manner, 1280)] {
        let n = i128::try_from(sample.len()).expect("a count");
        let total: i128 = sample.iter().map(|v| i128::from(*v)).sum();
        // Squares about the mean, scaled by n^2 to stay in integers: n sum(v^2) - (sum v)^2 = n^2 variance.
        let squares: i128 = sample.iter().map(|v| i128::from(*v) * i128::from(*v)).sum();
        let variance_n2 = n * squares - total * total;
        let expected_n2 = n * n * spread * spread;
        assert!(
            variance_n2 * 100 > expected_n2 * 88 && variance_n2 * 100 < expected_n2 * 112,
            "{name}: variance {variance_n2} against {expected_n2} (n^2 x spread^2)"
        );
        assert!(
            total.abs() * 100 < n * spread * 6,
            "{name}: mean {total} / {n}"
        );
    }
}

#[test]
fn vice_and_virtue_are_held_to_seven_and_manner_is_not_bounded() {
    // A noise 50 points wide throws values far past 7: a vice/virtue stays within -7..=7 (and reaches the bound), a manner does not.
    let wide = lifecycle_with(|l| {
        l.upbringing.noise_vice_virtue = 50_000;
        l.upbringing.noise_manner = 50_000;
    });
    let children: Vec<Character> = (1..=100)
        .map(|id| person(id, date(790, 6, 1), "a", Sex::Male))
        .collect();
    let (store, _) = brought_up(wide, "clamp", children, quiet(), date(800, 6, 1));
    let vice: Vec<i64> = store.iter().flat_map(|c| c.personality.vice).collect();
    let manner: Vec<i64> = store.iter().flat_map(|c| c.personality.manner).collect();
    assert!(vice.iter().all(|v| (-7000..=7000).contains(v)));
    assert!(
        vice.contains(&7000) && vice.contains(&-7000),
        "both bounds reached"
    );
    assert!(manner.iter().any(|v| v.abs() > 7000), "a manner passes 7");
}

#[test]
fn upbringing_stops_at_to_age() {
    // `to_age` is 14: the birthday on which a character turns 13 brings it up, the one on which it turns 14 does not.
    for (age, moves) in [(13, true), (14, false), (20, false)] {
        let members = household(age, (5000, 0), [(0, 0), (0, 0)], (0, 0));
        let (store, _) = brought_up(no_noise(), "stops", members, quiet(), date(800, 6, 1));
        let vice = get(&store, 3).personality.vice[0];
        assert_eq!(vice != 5000, moves, "turning {age}: {vice}");
    }
}

#[test]
fn a_relative_in_the_snapshot_who_dies_earlier_that_day_still_counts() {
    // The father (id 1, 40) has his birthday too and a yearly event kills him in his own pass, before the child's (id 3). The child's
    // household is the snapshot taken before the pass, so he still counts: the father at 10,000 and the mother at 0 average 5000, and
    // the child at 0 moves 0.04 of the way to 200.
    let fatal = events_of(
        r#"
[[event]]
id = "fatal"
trigger = "yearly"
chance = 1
effects = [{ die = "fever" }]
text = "{name} died of a fever."
"#,
    );
    let mut members = household(10, (0, 0), [(10_000, 0), (0, 0)], (0, 0));
    members.remove(3);
    members[0].birth = date(760, 6, 1);
    members[1].birth = date(762, 1, 1);
    let (store, env) = brought_up(no_noise(), "dies", members, &fatal, date(800, 6, 1));
    assert!(store.get(1).is_none(), "the father died that day");
    assert_eq!(env.lines(1).len(), 1);
    assert_eq!(get(&store, 3).personality.vice[0], 200, "he still counted");
}

#[test]
fn an_upbringing_change_that_invalidates_a_calling_is_removed_that_day() {
    // An ascetic (a monk's calling) falls when his gluttony or lust passes 0. A monk child at 0 whose household sits at -4000 is pulled
    // to -160 by upbringing, and the same day's precedence removes the calling, with its line. With a household at 0 he keeps it.
    let monastic = || {
        let mut pops = Pops::new();
        pops.kind = "clergy";
        pops
    };
    for (household_value, kept) in [(-4000, false), (0, true)] {
        let mut members = household(
            10,
            (0, 0),
            [(household_value, 0), (household_value, 0)],
            (household_value, 0),
        );
        for c in &mut members {
            c.personality.vice[4] = c.personality.vice[0];
            c.personality.vice[0] = 0;
        }
        members[2].life.grades.insert("ascetic".to_owned(), 1);
        let mut store = store_of(members);
        let mut env = Env::new("calling");
        store
            .run_birthdays(
                &mut world(quiet(), no_noise(), &mut env, &monastic()),
                date(800, 6, 1),
            )
            .expect("birthdays");
        let child = get(&store, 3);
        assert_eq!(
            child.grade("ascetic") > 0,
            kept,
            "household at {household_value}"
        );
        assert_eq!(
            env.lines(3).iter().any(|line| line == "c3 lost ascetic."),
            !kept
        );
    }
}

#[test]
fn a_noise_spread_the_loader_admits_clamps_a_vice_instead_of_failing() {
    // A vice/virtue noise as wide as the representation: the value is far past 7 and is held to it, in a household of several.
    let wide = lifecycle_with(|l| l.upbringing.noise_vice_virtue = i64::MAX);
    let mut members = household(10, (0, 0), [(3000, 0), (-1000, 0)], (1000, 0));
    let mut second = members[3].clone();
    second.id = 5;
    members.push(second);
    let (store, _) = brought_up(wide, "wide-noise", members, quiet(), date(800, 6, 1));
    assert!(
        get(&store, 3)
            .personality
            .vice
            .iter()
            .all(|v| (-7000..=7000).contains(v))
    );
}
