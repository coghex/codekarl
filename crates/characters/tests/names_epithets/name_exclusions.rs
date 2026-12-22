//! Sibling exclusions, direct naming, and archived relatives.

use super::*;

// --- The names to avoid ---------------------------------------------------------------------------------------------------

/// The shipped data with the `irish` pool cut to `men` and `women` and no namesake kinds.
fn small_pool(men: &[&str], women: &[&str]) -> LifeCycle {
    lifecycle_with(|l| {
        l.namesakes.order.clear();
        let pool = l.pools.get_mut("irish").expect("irish pool");
        pool.men = men
            .iter()
            .map(|n| ((*n).to_owned(), format!("{n}s")))
            .collect();
        pool.women = women.iter().map(|n| (*n).to_owned()).collect();
    })
}

fn with_children(
    mut members: BTreeMap<u64, Character>,
    extra: Vec<Character>,
) -> BTreeMap<u64, Character> {
    for c in extra {
        members.insert(c.id, c);
    }
    members
}

fn child_of(id: u64, name: &str, father: u64, mother: u64) -> Character {
    let mut c = named(id, Sex::Male, name);
    c.birth = date(765, 1, 1);
    c.father = father;
    c.mother = mother;
    c
}

#[test]
fn a_living_full_siblings_name_is_excluded_from_the_pool_but_a_half_or_dead_sibling_does_not_exclude()
 {
    let lifecycle = small_pool(&["Aaa", "Bbb"], &["Aaa", "Bbb"]);
    // Without a sibling both names are drawn.
    let (sons, daughters) = trials(&lifecycle, &family(), &[]);
    assert!(
        sons.contains(&"Aaa".to_owned()) && sons.contains(&"Bbb".to_owned()),
        "{sons:?}"
    );
    assert!(
        daughters.contains(&"Aaa".to_owned()) && daughters.contains(&"Bbb".to_owned()),
        "{daughters:?}"
    );
    // A living full sibling `Aaa` (both parents the child's) takes it out of the draw; a half sibling (another mother) `Bbb` and a
    // dead full sibling `Bbb` take nothing out.
    let mut other_mother = named(60, Sex::Female, "Zother");
    other_mother.birth = date(745, 1, 1);
    let members = with_children(
        family(),
        vec![
            child_of(50, "Aaa", 2, 1),
            child_of(51, "Bbb", 2, 60),
            other_mother,
            child_of(52, "Bbb", 2, 1),
        ],
    );
    let (sons, daughters) = trials(&lifecycle, &members, &[52]);
    assert!(all_are(&sons, "Bbb"), "{sons:?}");
    assert!(all_are(&daughters, "Bbb"), "{daughters:?}");
    // The dead one is archived and does not exclude: were the living `Aaa` dead too, both names would be free again.
    let (sons, _) = trials(&lifecycle, &members, &[50, 52]);
    assert!(sons.contains(&"Aaa".to_owned()), "{sons:?}");
}

#[test]
fn a_siblings_name_is_excluded_from_the_namesake_candidates_and_the_pool() {
    // The only namesake candidate (the dead grandfather) is called Aaa, which is also a pool name, and a living full sibling is Aaa.
    let lifecycle = lifecycle_with(|l| {
        l.namesakes.order = vec![("grandfather".to_owned(), PPB)];
        let pool = l.pools.get_mut("irish").expect("irish pool");
        pool.men = vec![
            ("Aaa".to_owned(), "Aaas".to_owned()),
            ("Bbb".to_owned(), "Bbbs".to_owned()),
        ];
        pool.women = vec!["Aaa".to_owned(), "Bbb".to_owned()];
    });
    let mut members = family();
    for id in [20, 31] {
        "Aaa".clone_into(&mut members.get_mut(&id).unwrap().name);
    }
    // No sibling: the namesake is certain.
    let (sons, daughters) = trials(&lifecycle, &members, &[20, 31]);
    assert!(all_are(&sons, "Aaa") && all_are(&daughters, "Aaa"));
    // A living full sibling named Aaa: the candidate goes (the kind has none), and the pool draw avoids it too.
    let members = with_children(members, vec![child_of(50, "Aaa", 2, 1)]);
    let (sons, daughters) = trials(&lifecycle, &members, &[20, 31]);
    assert!(all_are(&sons, "Bbb"), "{sons:?}");
    assert!(all_are(&daughters, "Bbb"), "{daughters:?}");
}

#[test]
fn an_exhausted_pool_falls_back_to_the_full_pool() {
    let lifecycle = small_pool(&["Aaa"], &["Aaa"]);
    let members = with_children(family(), vec![child_of(50, "Aaa", 2, 1)]);
    let (sons, daughters) = trials(&lifecycle, &members, &[]);
    assert!(
        all_are(&sons, "Aaa") && all_are(&daughters, "Aaa"),
        "{sons:?} {daughters:?}"
    );
}

#[test]
fn in_a_twin_or_triplet_delivery_a_later_child_avoids_the_names_chosen_for_the_earlier_ones() {
    // The grandfathers of both sides (20 and 31) are called Zeno, who is also in the pool, and the namesake is certain: the first
    // child is named for a grandfather; the second cannot be (the name is taken) and the pool offers it, but not again.
    let multiple = |twins: u32, triplets: u32, men: &[&str]| {
        lifecycle_with(|l| {
            l.namesakes.order = vec![("grandfather".to_owned(), PPB)];
            l.conception.twins_ppb = twins;
            l.conception.triplets_ppb = triplets;
            let pool = l.pools.get_mut("irish").expect("irish pool");
            pool.men = men
                .iter()
                .map(|n| ((*n).to_owned(), format!("{n}s")))
                .collect();
            pool.women = men.iter().map(|n| (*n).to_owned()).collect();
        })
    };
    let mut members = family();
    for id in [20, 31] {
        "Zeno".clone_into(&mut members.get_mut(&id).unwrap().name);
    }
    for next in 1000..1016 {
        let twins = deliver(&multiple(PPB, 0, &["Zeno", "Qux"]), &members, &[], next);
        assert_eq!(twins.len(), 2);
        assert_eq!(twins[0].name, "Zeno", "named for a grandfather");
        assert_eq!(twins[1].name, "Qux", "the name is taken: another");
        let triplets = deliver(
            &multiple(0, PPB, &["Zeno", "Qux", "Rit"]),
            &members,
            &[],
            next,
        );
        assert_eq!(triplets.len(), 3);
        let names: BTreeSet<&str> = triplets.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(
            names,
            BTreeSet::from(["Zeno", "Qux", "Rit"]),
            "three different names"
        );
        assert_eq!(triplets[0].name, "Zeno");
    }
}

#[test]
fn resolution_reads_stored_base_names_so_a_relatives_epithet_changes_nothing() {
    let lifecycle = kind("grandfather");
    let plain = born(&lifecycle, &family(), &[20], 1000);
    assert_eq!(
        plain.name,
        if plain.sex == Sex::Male { GRAN } else { GRANNY }
    );
    let mut with_epithets = family();
    with_epithets
        .get_mut(&20)
        .unwrap()
        .life
        .epithets
        .insert("the_wise".into(), date(740, 1, 1));
    with_epithets
        .get_mut(&20)
        .unwrap()
        .life
        .epithets
        .insert("the_blind".into(), date(741, 1, 1));
    let again = born(&lifecycle, &with_epithets, &[20], 1000);
    assert_eq!(
        again.name, plain.name,
        "the epithet text is no part of the namesake's name"
    );
}

#[test]
fn the_same_world_gives_the_same_names_and_a_save_keeps_them() {
    let lifecycle = kind("grandfather");
    let first = deliver(&lifecycle, &family(), &[20], 1003);
    let second = deliver(&lifecycle, &family(), &[20], 1003);
    assert_eq!(first, second);
    let store = store_of(first);
    assert_eq!(reloaded(&store), store);
}

#[test]
fn a_child_made_directly_is_named_by_the_same_rules_and_an_unknown_parent_has_no_full_siblings() {
    let lifecycle = small_pool(&["Aaa", "Bbb"], &["Aaa", "Bbb"]);
    let ctx = |tick: GameTime| Context {
        rules: &rules().genetics,
        personality: &rules().personality,
        events: quiet(),
        lifecycle: &lifecycle,
        seed: 3,
        tick,
    };
    let newborn = |sex: Sex, birth: GameTime| NewCharacter {
        name: String::new(),
        sex,
        birth,
        pop: locator("a"),
        house: String::new(),
    };
    // Siblings of the same father with an unknown mother are not full siblings: nothing is excluded, so both names are drawn.
    let env = Env::new("direct");
    let mut seen = BTreeSet::new();
    for next in 100..140 {
        let mut store = store_with_next(
            vec![named(2, Sex::Male, "Zfather"), {
                let mut c = child_of(50, "Aaa", 2, UNKNOWN);
                c.birth = date(765, 1, 1);
                c
            }],
            next,
        );
        let id = store
            .state_create_child(
                &ctx(date(768, 1, 1)),
                newborn(Sex::Male, date(768, 1, 1)),
                &irish(),
                &Lineage {
                    father: 2,
                    mother: UNKNOWN,
                    archive: &env.archive,
                },
                &PAGAN,
            )
            .expect("child");
        seen.insert(get(&store, id).name.clone());
    }
    assert_eq!(seen, BTreeSet::from(["Aaa".to_owned(), "Bbb".to_owned()]));
    // Both parents known: the living full sibling's name is out.
    for next in 100..120 {
        let mut store = store_with_next(
            vec![
                named(2, Sex::Male, "Zfather"),
                named(1, Sex::Female, "Zmother"),
                child_of(50, "Aaa", 2, 1),
            ],
            next,
        );
        let id = store
            .state_create_child(
                &ctx(date(768, 1, 1)),
                newborn(Sex::Male, date(768, 1, 1)),
                &irish(),
                &Lineage {
                    father: 2,
                    mother: 1,
                    archive: &env.archive,
                },
                &PAGAN,
            )
            .expect("child");
        assert_eq!(get(&store, id).name, "Bbb");
    }
    // A name the caller gives is kept: no namesake, no exclusion.
    let mut store = store_with_next(
        vec![
            named(2, Sex::Male, "Zfather"),
            named(1, Sex::Female, "Zmother"),
            child_of(50, "Aaa", 2, 1),
        ],
        100,
    );
    let id = store
        .state_create_child(
            &ctx(date(768, 1, 1)),
            NewCharacter {
                name: "Aaa".into(),
                ..newborn(Sex::Male, date(768, 1, 1))
            },
            &irish(),
            &Lineage {
                father: 2,
                mother: 1,
                archive: &env.archive,
            },
            &PAGAN,
        )
        .expect("child");
    assert_eq!(get(&store, id).name, "Aaa");
}

#[test]
fn a_founder_takes_no_namesake_and_excludes_nothing() {
    let lifecycle = kind("father");
    let ctx = Context {
        rules: &rules().genetics,
        personality: &rules().personality,
        events: quiet(),
        lifecycle: &lifecycle,
        seed: 11,
        tick: date(768, 1, 1),
    };
    let mut store = store_of(vec![named(1, Sex::Male, "Zfather")]);
    let id = store
        .create_founder(
            &ctx,
            NewCharacter {
                name: String::new(),
                sex: Sex::Male,
                birth: date(740, 1, 1),
                pop: locator("a"),
                house: String::new(),
            },
            &irish(),
            &PAGAN,
        )
        .expect("founder");
    assert!(none_is_a_relative(&[get(&store, id).name.clone()]));
}

// --- Review 1 (CK-365): posthumous brothers and the hour of a death ------------------------------------------------------------

/// A world for the namesake of a son (or daughter) of father 2 whose own father 20 is dead (archived, the list of his children frozen
/// at 2, 22 and 23), when a half-brother `Zposthumous` of the father is born to him afterwards through the creation path with an
/// unknown mother and then dies: his record names 20 as father and no list names him.
fn with_a_posthumous_half_brother(next: u64) -> Character {
    let lifecycle = kind("uncle");
    let family = family();
    let mut env = Env::new("posthumous");
    let mut live = Vec::new();
    for (id, c) in &family {
        if *id == 20 {
            let mut c = c.clone();
            c.death = Some(date(760, 1, 1));
            env.archive.append_record(&c);
        } else {
            let mut c = c.clone();
            // The father's brother and sister of the family are alive here: only the posthumous one is dead.
            if *id == 22 || *id == 23 {
                c.father = 20;
            }
            live.push(c);
        }
    }
    let mut store = store_with_next(live, next);
    let ctx = Context {
        rules: &rules().genetics,
        personality: &rules().personality,
        events: quiet(),
        lifecycle: &lifecycle,
        seed: 5,
        tick: date(761, 3, 3),
    };
    let half_brother = store
        .state_create_child(
            &ctx,
            NewCharacter {
                name: "Zposthumous".into(),
                sex: Sex::Male,
                birth: date(761, 3, 3),
                pop: locator("a"),
                house: String::new(),
            },
            &irish(),
            &Lineage {
                father: 20,
                mother: UNKNOWN,
                archive: &env.archive,
            },
            &PAGAN,
        )
        .expect("a child born after its father died");
    assert_eq!(half_brother, next);
    // The father's father is archived: his child list is not changed by the birth.
    let grandfather = env.archive.get(20).expect("read").expect("archived");
    assert_eq!(grandfather.children, [2, 22, 23]);
    store
        .die_with_events(
            &mut world(&lifecycle, &mut env, &PAGAN),
            half_brother,
            date(765, 1, 1),
            "fever",
        )
        .expect("death");
    store
        .run_deliveries(&mut world(&lifecycle, &mut env, &PAGAN), date(768, 10, 1))
        .expect("delivery");
    store
        .iter()
        .find(|c| c.mother == 1)
        .expect("the delivered child")
        .clone()
}

#[test]
fn a_dead_half_brother_born_after_the_shared_parent_was_archived_is_an_uncle() {
    let mut sons = 0;
    for next in 1000..1016 {
        let child = with_a_posthumous_half_brother(next);
        if child.sex == Sex::Male {
            sons += 1;
            assert_eq!(child.name, "Zposthumous", "named for the dead half-brother");
        } else {
            // A daughter's side is the mother's: no uncle there.
            assert!(none_is_a_relative(&[child.name]));
        }
    }
    assert!(sons >= 3, "{sons} sons");
}

#[test]
fn a_father_who_dies_later_on_the_day_of_the_birth_is_not_a_namesake() {
    let lifecycle = kind("father");
    let env = Env::new("hour");
    let born_after_death = |died: GameTime| {
        let mut father = named(2, Sex::Male, "Zfather");
        father.death = Some(died);
        let mut archive = Env::new("hour-archive");
        archive.archive.append_record(&father);
        let mut store = store_with_next(vec![named(1, Sex::Female, "Zmother")], 100);
        let ctx = Context {
            rules: &rules().genetics,
            personality: &rules().personality,
            events: quiet(),
            lifecycle: &lifecycle,
            seed: 3,
            tick: at(768, 1, 1, 6),
        };
        let id = store
            .state_create_child(
                &ctx,
                NewCharacter {
                    name: String::new(),
                    sex: Sex::Male,
                    birth: at(768, 1, 1, 6),
                    pop: locator("a"),
                    house: String::new(),
                },
                &irish(),
                &Lineage {
                    father: 2,
                    mother: 1,
                    archive: &archive.archive,
                },
                &PAGAN,
            )
            .expect("child");
        get(&store, id).name.clone()
    };
    drop(env);
    // Dead before the birth and at the very tick of it (a death that runs before the delivery of the same tick): a namesake.
    assert_eq!(born_after_death(at(768, 1, 1, 5)), "Zfather");
    assert_eq!(born_after_death(at(768, 1, 1, 6)), "Zfather");
    assert_eq!(born_after_death(date(767, 12, 31)), "Zfather");
    // Dead later the same day, or any later day: not yet dead at the birth.
    assert_ne!(born_after_death(at(768, 1, 1, 18)), "Zfather");
    assert_ne!(born_after_death(date(768, 1, 2)), "Zfather");
}

#[test]
fn the_archive_finds_children_by_recorded_parent_and_rebuilds_that_index_on_opening() {
    use ck_characters::ArchiveSink;
    let path = unique("children-of");
    let mut archive = Archive::open(&path).expect("archive");
    let dead = |id: u64, father: u64, mother: u64| {
        let mut c = named(id, Sex::Male, "Zdead");
        c.father = father;
        c.mother = mother;
        c.death = Some(date(760, 1, 1));
        c
    };
    for record in [
        dead(5, 20, 21),
        dead(6, 20, UNKNOWN),
        dead(7, UNKNOWN, 21),
        dead(8, UNKNOWN, UNKNOWN),
    ] {
        archive.append(&record).expect("append");
    }
    let check = |archive: &Archive| {
        assert_eq!(archive.children_of(20).unwrap(), [5, 6]);
        assert_eq!(archive.children_of(21).unwrap(), [5, 7]);
        assert_eq!(archive.children_of(99).unwrap(), Vec::<u64>::new());
        // The unknown character is nobody's parent.
        assert_eq!(archive.children_of(UNKNOWN).unwrap(), Vec::<u64>::new());
    };
    check(&archive);
    check(&Archive::open(&path).expect("reopened"));
}

#[test]
fn an_uncle_or_an_ancestor_who_dies_later_on_the_day_of_the_birth_is_not_a_namesake() {
    // The father 2 (a son of the live 20) has an archived brother 22 (an uncle) and an archived grandfather's father 40, a
    // great-grandfather: `ancestor` reaches 40 through 20. The child is born at 06:00; the relative's death is before, at or after.
    let named_at = |which: &str, died: GameTime| {
        let lifecycle = kind(which);
        let mut archive = Env::new("hour-relatives");
        let mut father = named(2, Sex::Male, "Zfather");
        father.father = 20;
        let mut grandfather = named(20, Sex::Male, "Zgrand");
        grandfather.father = 40;
        let mut uncle = named(22, Sex::Male, UNCLE);
        uncle.father = 20;
        uncle.death = Some(died);
        let mut great = named(40, Sex::Male, ANC_FF);
        great.death = Some(died);
        archive
            .archive
            .append_record(&if which == "uncle" { uncle } else { great });
        let mut store = store_with_next(
            vec![named(1, Sex::Female, "Zmother"), father, grandfather],
            100,
        );
        let ctx = Context {
            rules: &rules().genetics,
            personality: &rules().personality,
            events: quiet(),
            lifecycle: &lifecycle,
            seed: 3,
            tick: at(768, 1, 1, 6),
        };
        let id = store
            .state_create_child(
                &ctx,
                NewCharacter {
                    name: String::new(),
                    sex: Sex::Male,
                    birth: at(768, 1, 1, 6),
                    pop: locator("a"),
                    house: String::new(),
                },
                &irish(),
                &Lineage {
                    father: 2,
                    mother: 1,
                    archive: &archive.archive,
                },
                &PAGAN,
            )
            .expect("child");
        get(&store, id).name.clone()
    };
    for (which, relative) in [("uncle", UNCLE), ("ancestor", ANC_FF)] {
        assert_eq!(
            named_at(which, at(768, 1, 1, 5)),
            relative,
            "{which} died before"
        );
        assert_eq!(
            named_at(which, at(768, 1, 1, 6)),
            relative,
            "{which} died at the tick"
        );
        assert_eq!(
            named_at(which, date(767, 6, 1)),
            relative,
            "{which} died long before"
        );
        assert_ne!(
            named_at(which, at(768, 1, 1, 18)),
            relative,
            "{which} died later that day"
        );
        assert_ne!(
            named_at(which, date(768, 1, 2)),
            relative,
            "{which} died the next day"
        );
    }
}
