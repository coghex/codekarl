//! Burn-in, conception, namesakes, opinion, archives and replay.

use super::*;

// --- Settling in and the burn-in -------------------------------------------------------------------------------------------------

#[test]
fn the_burn_in_runs_the_yearly_rolls_for_everyone_in_date_order_and_is_deterministic() {
    let lifecycle = certain(&["friend"]);
    let pops = Pops::new();
    let run = || {
        let mut env = Env::new("burn");
        let mut store = store_of(vec![
            housed(man(1, 30, "h"), "ui_neill"),
            housed(man(2, 30, "h"), "ui_neill"),
            housed(woman(3, 30, "h"), "ui_neill"),
        ]);
        store
            .burn_in(
                &mut world(&lifecycle, &mut env, &pops, 7),
                3,
                date(768, 1, 1),
            )
            .expect("burn in");
        store
    };
    let first = run();
    assert_eq!(strength(&first, 1, 2, "friend"), 3);
    assert_eq!(strength(&first, 2, 3, "friend"), 3);
    assert_eq!(
        first.to_bytes().expect("encode"),
        run().to_bytes().expect("encode")
    );
}

// --- Hand-offs -------------------------------------------------------------------------------------------------------------------

/// The shipped data with every conception certain for a woman and a man of any age in the mode `trying` and none in any other.
fn only_trying(lover_trying_ppb: u32) -> LifeCycle {
    let mut data = certain(&[]);
    data.conception.monthly_ppb = PPB;
    data.conception.women = vec![(0, u64::from(PPB))];
    data.conception.men = vec![(0, u64::from(PPB))];
    data.conception.church_abstinence_ppb = u64::from(PPB);
    data.relations.mode_factor = [u64::from(PPB), 0, 0];
    data.relations.lover_trying_ppb = lover_trying_ppb;
    data
}

fn lovers(woman_id: u64, man_id: u64) -> Vec<Character> {
    let mut characters = vec![
        housed(woman(woman_id, 25, "h"), "ui_neill"),
        housed(man(man_id, 27, "h"), "ui_briain"),
    ];
    bond(&mut characters, woman_id, man_id, "lover", 1, 767);
    characters
}

fn conceive(
    store: &mut CharacterStore,
    lifecycle: &LifeCycle,
    env: &mut Env,
    pops: &Pops,
    day: GameTime,
) {
    store
        .run_conceptions(&mut world(lifecycle, env, pops, 7), day)
        .expect("conceptions");
}

#[test]
fn a_male_lover_who_is_not_a_spouse_can_father_a_child_in_a_year_he_is_trying_and_a_same_sex_lover_never()
 {
    let pops = Pops::new();
    let mut env = Env::new("lover-child");
    // His year's mode is certain trying: the monthly check conceives.
    let lifecycle = only_trying(PPB);
    let mut store = store_of(lovers(1, 2));
    conceive(&mut store, &lifecycle, &mut env, &pops, date(768, 2, 1));
    assert_eq!(get(&store, 1).life.pregnant_by, Some(2));
    // A woman's female lover never enters conception, nor does a man's male one.
    let mut characters = vec![
        housed(woman(1, 25, "h"), "ui_neill"),
        housed(woman(2, 27, "h"), "ui_briain"),
    ];
    bond(&mut characters, 1, 2, "lover", 1, 767);
    let mut store = store_of(characters);
    conceive(&mut store, &lifecycle, &mut env, &pops, date(768, 2, 1));
    assert_eq!(get(&store, 1).life.pregnant_by, None);
    // A spouse who is also a lover gets his one attempt, as a spouse.
    let mut characters = lovers(1, 2);
    find(&mut characters, 1).spouses.push(2);
    find(&mut characters, 2).spouses.push(1);
    // A lover is never trying in this data, so a child can only come by the couple's own mode as spouses (trying: no children yet).
    let mut store = store_of(characters);
    conceive(
        &mut store,
        &only_trying(0),
        &mut env,
        &pops,
        date(768, 2, 1),
    );
    assert_eq!(get(&store, 1).life.pregnant_by, Some(2));
    // The spouse's mode (trying, no children) is certain to fail here and the lover's year (neutral) would conceive: a spouse who is also
    // a lover gets no second attempt as a lover, so there is no child.
    let mut none = only_trying(0);
    none.relations.mode_factor = [0, PPB.into(), 0];
    let mut characters = lovers(1, 2);
    find(&mut characters, 1).spouses.push(2);
    find(&mut characters, 2).spouses.push(1);
    let mut store = store_of(characters);
    conceive(&mut store, &none, &mut env, &pops, date(768, 2, 1));
    assert_eq!(get(&store, 1).life.pregnant_by, None);
}

#[test]
fn a_lovers_mode_is_one_draw_for_the_calendar_year_the_same_every_month_and_after_a_reload() {
    let pops = Pops::new();
    let mut env = Env::new("lover-mode");
    let lifecycle = only_trying(100_000_000);
    // The draw the engine takes: the woman's stream, purpose `lover_mode.2`, at 1 January of the year.
    let trying = rolls(7, 1, "lover_mode.2", date(768, 1, 1), 100_000_000);
    let mut store = store_of(lovers(1, 2));
    conceive(&mut store, &lifecycle, &mut env, &pops, date(768, 2, 1));
    assert_eq!(get(&store, 1).life.pregnant_by.is_some(), trying);
    if !trying {
        // The same pair a month later and after a reload: still not trying, so still no child.
        let mut store = reloaded(&store);
        conceive(&mut store, &lifecycle, &mut env, &pops, date(768, 3, 1));
        conceive(&mut store, &lifecycle, &mut env, &pops, date(768, 4, 1));
        assert_eq!(get(&store, 1).life.pregnant_by, None);
    }
    // Over many pairs both outcomes occur, each as its own draw says.
    let mut seen = [false; 2];
    for woman_id in 1..200_u64 {
        let expected = rolls(7, woman_id, "lover_mode.500", date(768, 1, 1), 100_000_000);
        seen[usize::from(expected)] = true;
    }
    assert_eq!(seen, [true, true]);
}

#[test]
fn a_father_names_his_son_for_a_friend_from_his_live_or_his_archived_record() {
    let mut lifecycle = certain(&[]);
    lifecycle.namesakes.order = vec![("fathers_friend".to_owned(), PPB)];
    let pops = Pops::new();
    let newborn = || NewCharacter {
        name: String::new(),
        sex: Sex::Male,
        birth: date(768, 3, 3),
        pop: locator("h", 0),
        house: String::new(),
    };
    for dead in [false, true] {
        let mut env = Env::new("namesake");
        let mut friend = housed(man(2, 40, "h"), "ui_neill");
        "Cormac".clone_into(&mut friend.name);
        let mut characters = vec![housed(man(1, 45, "h"), "ui_neill"), friend];
        bond(&mut characters, 1, 2, "friend", 4, 760);
        let father = characters.remove(0);
        let mut store = store_of(characters);
        let mut father = father;
        let (father_id, lineage_father) = if dead {
            father.death = Some(date(767, 1, 1));
            env.archive.append(&father).expect("archive");
            (1, 1)
        } else {
            let mut all = store_of(vec![father.clone(), get(&store, 2).clone()]);
            std::mem::swap(&mut store, &mut all);
            (1, 1)
        };
        let id = store
            .state_create_child(
                &Context {
                    seed: 7,
                    tick: date(768, 3, 3),
                    ..context(&lifecycle)
                },
                newborn(),
                &irish(),
                &Lineage {
                    father: lineage_father,
                    mother: UNKNOWN,
                    archive: &env.archive,
                },
                &pops,
            )
            .expect("child");
        let _ = father_id;
        assert_eq!(get(&store, id).name, "Cormac", "dead father: {dead}");
    }
}

// --- Opinion, death and the archive -----------------------------------------------------------------------------------------------

#[test]
fn opinion_adds_each_strand_and_each_passion_aimed_at_the_other_per_point_and_is_pure() {
    let lifecycle = &rules().lifecycle;
    let pops = Pops::new();
    let mut env = Env::new("opinion");
    let mut characters = vec![
        housed(man(1, 30, "h"), "ui_neill"),
        housed(man(2, 30, "h"), "ui_briain"),
    ];
    bond(&mut characters, 1, 2, "friend", 4, 760);
    find(&mut characters, 1)
        .ties
        .links
        .get_mut(&2)
        .expect("link")
        .strands[kind_at("love")]
    .strength = 2;
    find(&mut characters, 1)
        .ties
        .links
        .get_mut(&2)
        .expect("link")
        .strands[kind_at("hatred")]
    .strength = 1;
    find(&mut characters, 1).ties.passions.push(Passion {
        kind: 0,
        target: PassionTarget {
            kind: 2,
            key: "ui_briain".into(),
        },
        strength: 3,
        renewed: date(760, 1, 1),
        last_fade: date(760, 1, 1),
    });
    let store = store_of(characters);
    let world = world(lifecycle, &mut env, &pops, 7);
    let plain =
        ck_characters::personality_opinion(&rules().personality, get(&store, 1), get(&store, 2))
            .expect("opinion");
    // friend 4 x 3, love 2 x 4, hatred 1 x -4, loyalty 3 x 2, each in thousandths of a point.
    let expected = plain + (4 * 3 + 2 * 4 - 4 + 3 * 2) * 1000;
    assert_eq!(store.opinion(&world, 1, 2).expect("opinion"), expected);
    assert_eq!(store.opinion(&world, 1, 2).expect("opinion"), expected);
    // The bond counts for both, the one-way feelings and the passion for the holder only.
    let back =
        ck_characters::personality_opinion(&rules().personality, get(&store, 2), get(&store, 1))
            .expect("opinion");
    assert_eq!(
        store.opinion(&world, 2, 1).expect("opinion"),
        back + 4 * 3 * 1000
    );
}

#[test]
fn a_death_ends_the_strands_without_a_line_and_the_archive_keeps_them_as_they_were() {
    let lifecycle = certain(&[]);
    let pops = Pops::new();
    let mut env = Env::new("death");
    let mut characters = vec![
        housed(man(1, 30, "h"), "ui_neill"),
        housed(man(2, 30, "h"), "ui_neill"),
    ];
    bond(&mut characters, 1, 2, "friend", 6, 760);
    find(&mut characters, 2)
        .ties
        .passions
        .push(love_of("h", 4, date(760, 1, 1)));
    let mut store = store_of(characters);
    store
        .die_with_events(
            &mut world(&lifecycle, &mut env, &pops, 7),
            2,
            date(768, 1, 5),
            "illness",
        )
        .expect("death");
    assert!(!get(&store, 1).ties.links.contains_key(&2));
    assert!(env.lines(1).is_empty());
    let archived = env.archive.get(2).expect("read").expect("archived");
    assert_eq!(archived.ties.strength(1, "friend"), 6);
    assert_eq!(archived.ties.passions.len(), 1);
}

#[test]
fn the_state_saves_loads_and_replays_to_the_same_bytes() {
    let lifecycle = certain(&["friend", "respect"]);
    let pops = Pops::new();
    let characters = || {
        vec![
            housed(man(1, 30, "h"), "ui_neill"),
            housed(man(2, 30, "h"), "ui_neill"),
            housed(woman(3, 28, "h"), "ui_neill"),
        ]
    };
    let mut straight = store_of(characters());
    let mut env = Env::new("replay-a");
    for year in 768..772 {
        birthdays(&mut straight, &lifecycle, &mut env, &pops, date(year, 3, 3));
    }
    let mut saved = store_of(characters());
    let mut env = Env::new("replay-b");
    for year in 768..772 {
        birthdays(&mut saved, &lifecycle, &mut env, &pops, date(year, 3, 3));
        saved = reloaded(&saved);
    }
    assert_eq!(
        straight.to_bytes().expect("encode"),
        saved.to_bytes().expect("encode")
    );
    assert!(straight.iter().all(|c| !c.ties.links.is_empty()));
}

#[test]
fn the_complete_opinion_reads_a_passion_aimed_at_each_of_the_four_target_types() {
    let lifecycle = &rules().lifecycle;
    let pops = Pops::new();
    let mut env = Env::new("opinion-targets");
    let mut subject = housed(man(1, 30, "h"), "ui_neill");
    for (kind, key) in [
        (0, "p"),
        (1, "christianity"),
        (2, "ui_briain"),
        (3, "ulaid"),
    ] {
        subject.ties.passions.push(Passion {
            kind: 0,
            target: PassionTarget {
                kind,
                key: key.into(),
            },
            strength: 2,
            renewed: date(760, 1, 1),
            last_fade: date(760, 1, 1),
        });
    }
    // The other is at place `p`, of the Christian religion and the `ulaid` culture (the harness's pops), of house `ui_briain`.
    let other = housed(man(2, 30, "p"), "ui_briain");
    let store = store_of(vec![subject, other]);
    let world = world(lifecycle, &mut env, &pops, 7);
    let plain =
        ck_characters::personality_opinion(&rules().personality, get(&store, 1), get(&store, 2))
            .expect("opinion");
    // Four loyalty passions of strength 2 aimed at the other's place, religion, house and culture: 4 x 2 x 2 points.
    assert_eq!(
        store.opinion(&world, 1, 2).expect("opinion"),
        plain + 16_000
    );
    // The same through the free function.
    let total = ck_characters::opinion(
        world.personality,
        &lifecycle.connections,
        get(&store, 1),
        get(&store, 2),
        &ck_characters::PopTargets::of(&pops, get(&store, 2)),
    )
    .expect("opinion");
    assert_eq!(total, plain + 16_000);
}

// --- Review 2 ----------------------------------------------------------------------------------------------------------------------

#[test]
fn a_lovers_mode_is_the_same_on_every_check_of_the_year_whatever_seed_each_days_pass_is_given() {
    let pops = Pops::new();
    let lifecycle = only_trying(300_000_000);
    let mut seen = [false; 2];
    for woman_id in 1..40_u64 {
        let man_id = woman_id + 1000;
        // The game's own seed is fixed once; the passes are handed a different seed every day, as the scheduler does.
        let mut store = store_of(lovers(woman_id, man_id));
        store.fix_seed(99);
        let trying = rolls(
            99,
            woman_id,
            &format!("lover_mode.{man_id}"),
            date(768, 1, 1),
            300_000_000,
        );
        seen[usize::from(trying)] = true;
        let mut env = Env::new("stable-mode");
        store
            .run_conceptions(
                &mut world(&lifecycle, &mut env, &pops, 1_001),
                date(768, 2, 1),
            )
            .expect("conceptions");
        assert_eq!(
            get(&store, woman_id).life.pregnant_by.is_some(),
            trying,
            "february, woman {woman_id}"
        );
        if !trying {
            // A save, another day's seed, and a later month: still not trying, so still no child.
            let mut store = reloaded(&store);
            store
                .run_conceptions(
                    &mut world(&lifecycle, &mut env, &pops, 2_002),
                    date(768, 3, 1),
                )
                .expect("conceptions");
            assert_eq!(
                get(&store, woman_id).life.pregnant_by,
                None,
                "march, woman {woman_id}"
            );
        }
    }
    assert_eq!(seen, [true, true]);
}

// --- Review 3 ----------------------------------------------------------------------------------------------------------------------

#[test]
fn a_public_calendar_draw_on_an_unseeded_store_fixes_the_seed_so_a_reload_and_another_seed_change_nothing()
 {
    let pops = Pops::new();
    let lifecycle = only_trying(300_000_000);
    let mut seen = [false; 2];
    for woman_id in 1..40_u64 {
        let man_id = woman_id + 1000;
        // No pass has fixed the seed: the first public call does, from its own seed, and it is saved.
        let mut store = store_of(lovers(woman_id, man_id));
        let mut env = Env::new("unseeded");
        store
            .run_conceptions(
                &mut world(&lifecycle, &mut env, &pops, 1_001),
                date(768, 2, 1),
            )
            .expect("conceptions");
        let trying = rolls(
            1_001,
            woman_id,
            &format!("lover_mode.{man_id}"),
            date(768, 1, 1),
            300_000_000,
        );
        seen[usize::from(trying)] = true;
        assert_eq!(
            get(&store, woman_id).life.pregnant_by.is_some(),
            trying,
            "february, woman {woman_id}"
        );
        if !trying {
            let mut store = reloaded(&store);
            store
                .run_conceptions(
                    &mut world(&lifecycle, &mut env, &pops, 2_002),
                    date(768, 3, 1),
                )
                .expect("conceptions");
            assert_eq!(
                get(&store, woman_id).life.pregnant_by,
                None,
                "march, woman {woman_id}"
            );
        }
    }
    assert_eq!(seen, [true, true]);
}

#[test]
fn ck467_live_lover_mode_uses_play_seed_and_survives_save() {
    let lifecycle = only_trying(500_000_000);
    let pops = Pops::new();
    let start = date(768, 1, 1);
    let woman_id = (1..100)
        .find(|id| {
            rolls(
                101,
                *id,
                &format!("lover_mode.{}", id + 1000),
                start,
                500_000_000,
            ) != rolls(
                201,
                *id,
                &format!("lover_mode.{}", id + 1000),
                start,
                500_000_000,
            )
        })
        .unwrap();
    let mut outcomes = Vec::new();
    for seed in [100, 200] {
        let mut store = store_of(lovers(woman_id, woman_id + 1000));
        store.set_play_seed(768, seed, start);
        let mut restored = reloaded(&store);
        let mut env = Env::new("ck467-mode");
        for game in [&mut store, &mut restored] {
            conceive(game, &lifecycle, &mut env, &pops, start);
        }
        let result = get(&store, woman_id).life.pregnant_by;
        assert_eq!(result, get(&restored, woman_id).life.pregnant_by);
        outcomes.push(result);
    }
    assert_ne!(outcomes[0], outcomes[1]);
}
