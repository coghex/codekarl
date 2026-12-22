//! Trait levels, standing, birthday passes, persistence and integer-state checks.

use super::*;

#[test]
fn trait_levels_are_set_through_the_api_up_to_sss() {
    let mut store = store_of(vec![calm(1, BALANCED)]);
    for (which, level) in [
        (LevelTrait::Drunkard, 6),
        (LevelTrait::RageFits, 3),
        (LevelTrait::Melancholy, 1),
    ] {
        store.state_set_trait_level(1, which, level).expect("level");
    }
    let record = mind_of(&store, 1);
    assert_eq!(
        (record.drunkard, record.rage_fits, record.melancholy),
        (6, 3, 1)
    );
    let before = bytes(&store);
    assert_eq!(
        store.state_set_trait_level(1, LevelTrait::Drunkard, 7),
        Err(Error::Level)
    );
    assert_eq!(
        store.state_set_trait_level(2, LevelTrait::Drunkard, 1),
        Err(Error::MissingCharacter)
    );
    assert_eq!(bytes(&store), before);
}

// --- Standing ---------------------------------------------------------------------------------------------------

#[test]
fn standing_changes_are_checked_and_a_result_that_does_not_fit_is_a_named_error() {
    let mut store = store_of(vec![calm(1, BALANCED)]);
    store
        .change_standing(1, Standing::Honour, 1500)
        .expect("add");
    store
        .change_standing(1, Standing::Honour, -4000)
        .expect("subtract");
    store
        .change_standing(1, Standing::Fame, i64::MAX)
        .expect("up to the bound");
    store
        .change_standing(1, Standing::Popularity, i64::MIN)
        .expect("down to the bound");
    let record = mind_of(&store, 1);
    assert_eq!(
        (record.honour, record.fame, record.popularity),
        (-2500, i64::MAX, i64::MIN)
    );
    let before = bytes(&store);
    assert_eq!(
        store.change_standing(1, Standing::Fame, 1),
        Err(Error::StandingRange)
    );
    assert_eq!(
        store.change_standing(1, Standing::Popularity, -1),
        Err(Error::StandingRange)
    );
    assert_eq!(bytes(&store), before, "the value is unchanged");
    assert_eq!(
        store.change_standing(5, Standing::Fame, 1),
        Err(Error::MissingCharacter)
    );
}

#[test]
fn the_yearly_fade_rounds_toward_zero_and_is_exact_at_the_64_bit_bounds() {
    let rules = shipped();
    let held = |popularity, fame, honour| PersonalityRecord {
        popularity,
        fame,
        honour,
        ..mind()
    };
    let birth = date(750, 3, 5);
    let mut store = store_of(vec![
        person(1, birth, BALANCED, held(1999, -1999, 1)),
        person(2, birth, BALANCED, held(i64::MAX, i64::MIN, i64::MAX - 1)),
        person(3, birth, BALANCED, held(0, 19, -19)),
    ]);
    store.birthday_pass(rules, date(751, 3, 5)).expect("pass");
    let fade = |value: i64| i64::try_from(i128::from(value) * 950 / 1000).expect("fits");
    let one = mind_of(&store, 1);
    assert_eq!(
        (one.popularity, one.fame, one.honour),
        (1899, -1899, 0),
        "toward zero, not down"
    );
    let two = mind_of(&store, 2);
    assert_eq!(two.popularity, fade(i64::MAX));
    assert_eq!(two.fame, fade(i64::MIN));
    assert_eq!(two.honour, fade(i64::MAX - 1));
    assert_eq!(
        two.popularity, 8_762_203_435_012_037_016,
        "i64::MAX x 0.95, with no intermediate wrap"
    );
    assert_eq!(two.fame, -8_762_203_435_012_037_017, "i64::MIN x 0.95");
    let three = mind_of(&store, 3);
    assert_eq!((three.popularity, three.fame, three.honour), (0, 18, -18));
}

// --- The birthday pass -------------------------------------------------------------------------------------------

#[test]
fn the_birthday_pass_runs_on_the_birthday_and_not_on_the_birth_date() {
    let rules = shipped();
    let marked = PersonalityRecord {
        honour: 1000,
        ..mind()
    };
    let leap = date(772, 2, 29);
    assert!(ck_sim::is_leap_year(772) && !ck_sim::is_leap_year(773) && ck_sim::is_leap_year(776));
    let born = |id, birth| person(id, birth, BALANCED, marked);
    let run = |today: GameTime| {
        let mut store = store_of(vec![
            born(1, date(768, 3, 5)),
            born(2, leap),
            born(3, date(769, 3, 5)),
        ]);
        store.birthday_pass(rules, today).expect("pass");
        [1, 2, 3].map(|id| mind_of(&store, id).honour != 1000)
    };
    assert_eq!(
        run(date(769, 3, 5)),
        [true, false, false],
        "after the birth year"
    );
    assert_eq!(
        run(date(768, 3, 5)),
        [false, false, false],
        "a character born today has no pass that day"
    );
    assert_eq!(run(date(769, 3, 6)), [false, false, false]);
    assert_eq!(run(date(770, 3, 5)), [true, false, true]);
    // 29 February: on 1 March in a common year, on the leap day in a leap year, never on 28 February or the day after.
    assert_eq!(run(date(773, 3, 1)), [false, true, false]);
    assert_eq!(run(date(773, 2, 28)), [false, false, false]);
    assert_eq!(run(date(776, 2, 29)), [false, true, false]);
    assert_eq!(run(date(776, 3, 1)), [false, false, false]);
    assert_eq!(
        run(date(772, 3, 1)),
        [false, false, false],
        "the leap year of birth itself: before the date's anniversary"
    );
}

#[test]
fn humour_drift_pulls_each_pair_and_rounds_to_the_nearest_thousandth() {
    let rules = shipped();
    let birth = date(750, 3, 5);
    let today = date(751, 3, 5);
    let drift = |humours: [i64; 4], vice: [i64; 7]| {
        let mut store = store_of(vec![person(
            1,
            birth,
            humours,
            PersonalityRecord { vice, ..mind() },
        )]);
        store.birthday_pass(rules, today).expect("pass");
        mind_of(&store, 1).vice
    };
    // blood 8 leans to lust (index 2) and gluttony (4): 0.01 x 3 = 0.03 toward the sin; black bile 7 to envy (3);
    // yellow bile 3 to wrath (5) and pride (0) toward the virtue; phlegm 5 to nothing.
    assert_eq!(
        drift([8000, 3000, 7000, 5000], [0; 7]),
        [20, 0, -30, -20, -30, 20, 0]
    );
    // greed has no humour; humours at 5 leave every pair alone.
    assert_eq!(
        drift(BALANCED, [1000, 2000, 3000, 4000, 5000, 6000, 7000]),
        [1000, 2000, 3000, 4000, 5000, 6000, 7000]
    );
    // exact halves round away from zero: the pull 0.5 thousandths is 1, the pull -0.5 is -1.
    assert_eq!(drift([5050, 5000, 5000, 5000], [0; 7])[2], -1);
    assert_eq!(drift([4950, 5000, 5000, 5000], [0; 7])[2], 1);
    // held to -7..=7 at both ends.
    assert_eq!(drift([10_000, 0, 10_000, 10_000], [-7000; 7])[2], -7000);
    assert_eq!(drift([0, 10_000, 0, 0], [7000; 7])[2], 7000);
}

#[test]
fn the_passes_depend_only_on_a_characters_own_state() {
    let rules = shipped();
    let marked = |stress, honour| PersonalityRecord {
        stress,
        honour,
        melancholy: 2,
        vice: [1000, -2000, 3000, -4000, 5000, -6000, 7000],
        ..mind()
    };
    let characters = || {
        vec![
            person(
                1,
                date(750, 3, 5),
                [8000, 3000, 7000, 5000],
                marked(50_000, 1999),
            ),
            person(
                2,
                date(740, 3, 5),
                [2000, 9000, 1000, 6000],
                marked(80_000, -1999),
            ),
            person(3, date(751, 3, 5), BALANCED, marked(10_000, 3)),
            person(
                4,
                date(700, 7, 9),
                [9000, 9000, 9000, 9000],
                marked(99_999, 77),
            ),
        ]
    };
    let mut together = store_of(characters());
    together.monthly_recovery(rules).expect("recovery");
    together
        .birthday_pass(rules, date(756, 3, 5))
        .expect("birthday");
    for character in characters() {
        let id = character.id;
        let mut alone = store_of(vec![character]);
        alone.monthly_recovery(rules).expect("recovery");
        alone
            .birthday_pass(rules, date(756, 3, 5))
            .expect("birthday");
        assert_eq!(
            mind_of(&alone, id),
            mind_of(&together, id),
            "character {id}"
        );
    }
    // the same results whatever order the records were inserted in.
    let mut reversed = characters();
    reversed.reverse();
    let mut other = store_of(reversed);
    other.monthly_recovery(rules).expect("recovery");
    other
        .birthday_pass(rules, date(756, 3, 5))
        .expect("birthday");
    assert_eq!(bytes(&other), bytes(&together));
    // one pass of each changed something, so the comparison is not vacuous.
    assert_ne!(mind_of(&together, 1), marked(50_000, 1999));
}

// --- Save, archive, no floating point --------------------------------------------------------------------------------

#[test]
fn save_load_and_the_archive_keep_every_new_field() {
    let rich = PersonalityRecord {
        vice: [-7000, -1, 0, 1, 2, 3, 7000],
        manner: [-24_000, 1, 2, 3, 4, 5, 6, 7, 31_000],
        stress: 77_777,
        popularity: i64::MIN,
        fame: -3,
        honour: i64::MAX,
        drunkard: 6,
        rage_fits: 3,
        melancholy: 1,
    };
    let store = store_of(vec![person(1, date(750, 1, 1), [1, 2, 3, 4], rich)]);
    let restored = CharacterStore::from_bytes(&bytes(&store)).expect("load");
    assert_eq!(mind_of(&restored, 1), rich);
    assert_eq!(bytes(&restored), bytes(&store));
    let mut store = store;
    let mut grave = archive("save");
    store
        .state_die(1, date(760, 1, 1), &mut grave)
        .expect("die");
    let reopened = Archive::open(
        std::env::temp_dir().join(format!("ck-personality-{}-save", std::process::id())),
    )
    .expect("reopen");
    let found = reopened.get(1).expect("read").expect("archived");
    assert_eq!(found.personality, rich);
    assert_eq!(found.genetics.value[9..13], [1, 2, 3, 4]);
}

#[test]
fn the_new_state_and_its_data_use_no_floating_point() {
    let sources = ["src/personality.rs", "../economy/src/personality.rs"];
    for source in sources {
        let text =
            std::fs::read_to_string(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(source))
                .expect("source");
        let code: String = text
            .lines()
            .filter(|line| !line.trim_start().starts_with("//"))
            .collect::<Vec<_>>()
            .join("\n");
        assert!(!code.contains("f32") && !code.contains("f64"), "{source}");
        assert!(
            text.contains("#![deny(clippy::float_arithmetic)]"),
            "{source}"
        );
    }
}
