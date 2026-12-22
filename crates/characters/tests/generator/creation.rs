//! Creation requests, parents, roles, slots and population constraints.

use super::*;

#[test]
fn a_birth_is_drawn_in_the_range_and_the_mother_is_alive_at_it_and_the_father_at_conception() {
    let (from, to) = (date(722, 1, 1), date(724, 12, 31));
    let (mut dead_fathers, mut dead_mothers, mut both_alive) = (0, 0, 0);
    for seed in 0..80 {
        let pops = tara();
        let mut env = Env::new("recipe");
        let mut store = CharacterStore::default();
        let made = store
            .generate(
                &mut world(shipped(), &mut env, &pops, seed),
                &request(Sex::Male, from, to, "k"),
            )
            .expect("generated");
        let c = store.get(made.id).expect("live").clone();
        assert!(c.birth >= from && c.birth <= to, "seed {seed}");
        assert!(made.output.is_none());
        let father = record(&store, &env, c.father);
        let mother = record(&store, &env, c.mother);
        assert_eq!((father.sex, mother.sex), (Sex::Male, Sex::Female));
        // Their own parents are the unknown character.
        for parent in [&father, &mother] {
            assert_eq!((parent.father, parent.mother), (UNKNOWN, UNKNOWN));
            assert_eq!(parent.pop, c.pop);
            assert_eq!(parent.spouses.len(), 1);
            assert_eq!(parent.children, [c.id]);
        }
        // Alive when they must be, and fertile at the birth.
        assert!(
            mother.death.is_none_or(|died| died > c.birth),
            "seed {seed}"
        );
        assert!(
            father
                .death
                .is_none_or(|died| died > months_before(c.birth, 9)),
            "seed {seed}"
        );
        assert!((15..=51).contains(&age_on(&mother, c.birth)), "seed {seed}");
        assert!((15..=80).contains(&age_on(&father, c.birth)), "seed {seed}");
        // Dead ones are archived with their death date and cause, no later than today; living ones are placed.
        for parent in [&father, &mother] {
            match parent.death {
                Some(died) => {
                    assert!(died <= today());
                    assert!(parent.life.death_cause.is_some());
                    assert!(store.get(parent.id).is_none() && env.archive.contains(parent.id));
                    assert!(made.archived.contains(&parent.id));
                }
                None => assert!(store.get(parent.id).is_some()),
            }
        }
        dead_fathers += i32::from(father.death.is_some());
        dead_mothers += i32::from(mother.death.is_some());
        both_alive += i32::from(father.death.is_none() && mother.death.is_none());
        // The lineage: the child's paternal line is its father's, its maternal line its mother's.
        assert_eq!(c.genetics.paternal, father.genetics.paternal);
        assert_eq!(c.genetics.maternal, mother.genetics.maternal);
        assert_whole(&store, &env, &pops);
    }
    assert!(
        dead_fathers > 0 && dead_mothers > 0 && both_alive > 0,
        "{dead_fathers} {dead_mothers} {both_alive}"
    );
}

#[test]
fn the_same_request_makes_the_same_character_and_another_seed_another() {
    let make = |seed: u64, key: &str| {
        let pops = tara();
        let mut env = Env::new("determinism");
        let mut store = CharacterStore::default();
        let made = store
            .generate(
                &mut world(shipped(), &mut env, &pops, seed),
                &request(Sex::Female, date(730, 1, 1), date(733, 12, 31), key),
            )
            .expect("generated");
        let ids = env.archived_ids();
        let lines = env.lines(made.id);
        (store.to_bytes().expect("encode"), ids, lines, made.id)
    };
    assert_eq!(make(5, "a"), make(5, "a"));
    assert_ne!(make(5, "a").0, make(6, "a").0);
    // The request's key is part of the identity of its dates.
    assert_ne!(make(5, "a").0, make(5, "b").0);
}

#[test]
fn a_generated_character_is_saved_loaded_and_read_back_from_the_archive() {
    let pops = tara();
    let mut env = Env::new("readback");
    let mut store = CharacterStore::default();
    let mut ids = Vec::new();
    for seed in 0..6 {
        let made = store
            .generate(
                &mut world(shipped(), &mut env, &pops, seed),
                &request(
                    Sex::Male,
                    date(690, 1, 1),
                    date(700, 12, 31),
                    &format!("k{seed}"),
                ),
            )
            .expect("generated");
        ids.push(made.id);
    }
    assert!(
        !env.archived_ids().is_empty(),
        "old characters have dead parents"
    );
    let reopened = ck_characters::Archive::open(env.archive_path()).expect("reopen");
    for id in env.archived_ids() {
        let held = reopened.get(id).expect("read").expect("held");
        assert!(held.death.is_some() && held.life.death_cause.is_some());
        assert_eq!(held, env.archive.get(id).expect("read").expect("held"));
    }
    let loaded = CharacterStore::from_bytes(&store.to_bytes().expect("encode")).expect("decode");
    assert_eq!(loaded, store);
    for id in ids {
        assert_eq!(loaded.get(id), store.get(id));
    }
    assert_whole(&store, &env, &pops);
}

#[test]
fn a_named_parent_is_used_and_lists_the_child_and_a_parent_of_the_wrong_sex_is_refused_with_nothing_made()
 {
    let pops = tara();
    let mut env = Env::new("named");
    let father = person(
        1,
        Sex::Male,
        date(720, 3, 3),
        locator("tara", 0),
        "uí_néill",
    );
    let mother = person(2, Sex::Female, date(728, 4, 4), locator("tara", 0), "");
    let mut store = store_of(vec![father, mother]);
    let mut asked = request(Sex::Female, date(750, 1, 1), date(750, 12, 31), "named");
    asked.father = 1;
    asked.mother = 2;
    let made = store
        .generate(&mut world(shipped(), &mut env, &pops, 3), &asked)
        .expect("generated");
    assert_eq!(made.created, [3]);
    let c = store.get(3).expect("live");
    assert_eq!((c.father, c.mother), (1, 2));
    // The child takes its father's house, and both parents list it.
    assert_eq!(c.life.house, "uí_néill");
    assert_eq!(store.get(1).expect("live").children, [3]);
    assert_eq!(store.get(2).expect("live").children, [3]);
    // A father who is a woman.
    let before = store.clone();
    asked.father = 2;
    let error = store
        .generate(&mut world(shipped(), &mut env, &pops, 3), &asked)
        .unwrap_err();
    assert!(
        matches!(error, EventError::Rules(Error::WrongSex)),
        "{error:?}"
    );
    assert_eq!(store, before);
    assert_whole(&store, &env, &pops);
}

#[test]
fn a_role_is_stored_and_is_not_an_office_and_a_role_outside_the_vocabulary_is_refused() {
    let pops = tara();
    let mut env = Env::new("role");
    let mut store = CharacterStore::default();
    let mut asked = request(Sex::Male, date(730, 1, 1), date(735, 12, 31), "role");
    asked.role = Some("steward".into());
    asked.office = Some(ck_characters::Office::HighCleric);
    let made = store
        .generate(&mut world(shipped(), &mut env, &pops, 1), &asked)
        .expect("generated");
    let c = store.get(made.id).expect("live");
    assert_eq!(c.life.role, "steward");
    assert_eq!(c.office, Some(ck_characters::Office::HighCleric));
    asked.role = Some("cardinal".into());
    let before = store.clone();
    let error = store
        .generate(&mut world(shipped(), &mut env, &pops, 1), &asked)
        .unwrap_err();
    assert!(matches!(error, EventError::Rules(Error::Role)), "{error:?}");
    assert_eq!(store, before);
    // Every role of the vocabulary is accepted.
    for (n, role) in ROLES.iter().enumerate() {
        asked.role = Some((*role).to_owned());
        asked.key = format!("role{n}");
        store
            .generate(&mut world(shipped(), &mut env, &pops, 1), &asked)
            .unwrap_or_else(|error| panic!("{role}: {error:?}"));
    }
}

#[test]
fn a_slot_of_an_unknown_kind_is_refused_and_a_court_that_does_not_exist_too() {
    use ck_characters::generator::SlotRequest;
    let pops = tara();
    let mut env = Env::new("kinds");
    let mut store = CharacterStore::default();
    let mut asked = SlotRequest {
        key: "k".into(),
        kind: "squire".into(),
        court: locator("tara", 0),
        house: String::new(),
        count: 1,
        ages: None,
        today: today(),
        sex: None,
        slot: String::new(),
        noble_families_only: false,
    };
    let error = store
        .fill_slot(&mut world(shipped(), &mut env, &pops, 1), &asked)
        .unwrap_err();
    assert!(matches!(error, EventError::Rules(Error::Slot)), "{error:?}");
    asked.kind = "fosterling".into();
    asked.court = locator("nowhere", 0);
    let error = store
        .fill_slot(&mut world(shipped(), &mut env, &pops, 1), &asked)
        .unwrap_err();
    assert!(
        matches!(error, EventError::Rules(Error::MissingPop)),
        "{error:?}"
    );
    assert_eq!(store, CharacterStore::default());
}

#[test]
fn a_pop_with_no_head_to_spare_refuses_the_generation_and_nothing_remains() {
    let mut env = Env::new("floor");
    // One head, held already by a character of the pop.
    let pops = Pops::new().pop("tara", 0, "noble", "ulaid", 1);
    let held = person(1, Sex::Male, date(740, 1, 1), locator("tara", 0), "");
    let mut store = store_of(vec![held]);
    let before = store.clone();
    let error = store
        .generate(
            &mut world(shipped(), &mut env, &pops, 2),
            &request(Sex::Male, date(745, 1, 1), date(745, 12, 31), "full"),
        )
        .unwrap_err();
    assert!(
        matches!(error, EventError::Rules(Error::PopFull)),
        "{error:?}"
    );
    assert_eq!(store, before);
    assert!(env.archived_ids().is_empty());
    assert!(env.lines(2).is_empty());
    // The next identifier is the one a fresh generation would have had.
    pops.set_heads("tara", 0, 10);
    let made = store
        .generate(
            &mut world(shipped(), &mut env, &pops, 2),
            &request(Sex::Male, date(745, 1, 1), date(745, 12, 31), "full"),
        )
        .expect("generated");
    assert!(made.created.contains(&made.id) && made.created.iter().all(|id| *id >= 2));
}

#[test]
fn an_archived_parent_takes_no_head() {
    // One head and no characters: it fits the child only when both parents are dead.
    let (mut fits, mut refused) = (0, 0);
    for seed in 0..60 {
        let pops = Pops::new().pop("tara", 0, "noble", "ulaid", 1);
        let mut env = Env::new("headless");
        let mut store = CharacterStore::default();
        let result = store.generate(
            &mut world(shipped(), &mut env, &pops, seed),
            &request(Sex::Male, date(715, 1, 1), date(718, 12, 31), "old"),
        );
        match result {
            Ok(made) => {
                assert_eq!(made.created.len(), 1, "seed {seed}");
                assert_eq!(made.archived.len(), 2, "seed {seed}");
                assert_eq!(store.pop_count(&locator("tara", 0)), 1);
                fits += 1;
            }
            Err(error) => {
                assert!(
                    matches!(error, EventError::Rules(Error::PopFull)),
                    "{error:?}"
                );
                assert_eq!(store, CharacterStore::default());
                assert!(env.archived_ids().is_empty());
                refused += 1;
            }
        }
    }
    assert!(fits > 0 && refused > 0, "{fits} {refused}");
}

#[test]
fn a_mother_is_not_archived_on_the_day_her_child_is_born_when_that_is_today() {
    let pops = tara();
    let mut env = Env::new("birthday-mother");
    let mut store = CharacterStore::default();
    // Every character is certain to die from its first year: a roll in an empty window would archive her.
    let mut lifecycle = shipped().clone();
    lifecycle.generation_death.certain_at = 1;
    let asked = GenerateRequest::new(
        locator("tara", 0),
        Sex::Male,
        Birth::On(today()),
        "today",
        today(),
    );
    let made = store
        .generate(&mut world(&lifecycle, &mut env, &pops, 0), &asked)
        .expect("generated");
    let child = store.get(made.id).expect("live");
    assert_eq!(record(&store, &env, child.mother).death, None);
}

#[test]
fn generated_parents_in_a_clergy_pop_are_clerics_with_children_straight_or_bisexual() {
    use ck_characters::Orientation;
    let pops = Pops::new().pop("tara", 0, "clergy", "ulaid", 1_000_000);
    // Weights that favour gay heavily: only the clergy-with-children rule keeps a parent straight.
    let mut lifecycle = shipped().clone();
    lifecycle.connections.orientation.weights = [1, 100, 0, 0];
    for seed in 0..8 {
        let mut env = Env::new("monk-parents");
        let mut store = CharacterStore::default();
        let asked = GenerateRequest::new(
            locator("tara", 0),
            Sex::Male,
            Birth::On(today()),
            "orientation",
            today(),
        );
        let made = store
            .generate(&mut world(&lifecycle, &mut env, &pops, seed), &asked)
            .expect("generated");
        let child = store.get(made.id).expect("live");
        for parent in [child.father, child.mother] {
            // Live or archived, the parent is read back from where it is kept.
            let ancestor = record(&store, &env, parent);
            assert_eq!(
                ancestor.ties.orientation,
                Orientation::Straight,
                "seed {seed}"
            );
        }
    }
}

#[test]
fn a_mother_of_another_tongue_gives_her_language_at_the_data_strength() {
    let pops = Pops::new().pop("tara", 0, "noble", "ulaid", 1_000_000).pop(
        "york",
        0,
        "noble",
        "northumbrian",
        1_000_000,
    );
    let mut env = Env::new("mother");
    let mother = {
        let mut m = person(1, Sex::Female, date(728, 4, 4), locator("york", 0), "");
        "old_english".clone_into(&mut m.life.tongue);
        "northumbrian".clone_into(&mut m.life.dialect);
        m
    };
    let father = person(2, Sex::Male, date(720, 3, 3), locator("tara", 0), "");
    let mut store = store_of(vec![mother, father]);
    let mut asked = request(Sex::Male, date(750, 1, 1), date(750, 12, 31), "mixed");
    asked.father = 2;
    asked.mother = 1;
    let made = store
        .generate(&mut world(shipped(), &mut env, &pops, 9), &asked)
        .expect("generated");
    let c = store.get(made.id).expect("live");
    assert_eq!(c.life.tongue, "old_irish");
    let range = shipped().generator.languages.foreign_mother;
    assert!((range.low..=range.high).contains(&c.life.languages["old_english"]));
    // A mother of the same tongue gives nothing.
    let mut asked = request(Sex::Male, date(750, 1, 1), date(750, 12, 31), "same");
    asked.father = 2;
    let own = store
        .generate(&mut world(shipped(), &mut env, &pops, 9), &asked)
        .expect("generated");
    assert!(store.get(own.id).expect("live").life.languages.is_empty());
}

#[test]
fn a_generated_cleric_with_children_is_straight_or_bisexual_and_clergy_weights_apply_in_a_clergy_pop()
 {
    use ck_characters::Orientation;
    let pops = Pops::new().pop("clonard", 0, "clergy", "ulaid", 1_000_000);
    let mut env = Env::new("clergy");
    let mut store = CharacterStore::default();
    let mut tally = [0_u32; 4];
    for n in 0..300 {
        let mut asked = GenerateRequest::new(
            locator("clonard", 0),
            Sex::Male,
            Birth::On(date(723, 5, 5)),
            &format!("p{n}"),
            today(),
        );
        asked.has_children = true;
        let made = store
            .generate(&mut world(shipped(), &mut env, &pops, 8), &asked)
            .expect("generated");
        let o = store.get(made.id).expect("live").ties.orientation;
        assert!(
            matches!(o, Orientation::Straight | Orientation::Bisexual),
            "{o:?}"
        );
        tally[usize::from(o == Orientation::Bisexual)] += 1;
    }
    assert!(tally[0] > 0 && tally[1] > 0, "{tally:?}");
}

#[test]
fn members_of_a_slot_are_generated_into_its_pop_with_their_role_in_one_transaction() {
    let pops = Pops::new().pop("clonard", 0, "clergy", "ulaid", 1_000_000);
    let mut env = Env::new("members");
    let mut store = CharacterStore::default();
    let member = |role: &str, sex: Sex, n: u32| Member {
        role: role.to_owned(),
        sex,
        birth: Birth::Between(date(710, 1, 1), date(730, 12, 31)),
        house: String::new(),
        office: None,
        key: format!("{role}.{n}"),
        slot: String::new(),
    };
    let members = [
        member("abbot", Sex::Male, 0),
        member("scribe", Sex::Male, 1),
        member("nun", Sex::Female, 2),
    ];
    let made = store
        .fill_members(
            &mut world(shipped(), &mut env, &pops, 6),
            &locator("clonard", 0),
            &members,
            today(),
        )
        .expect("generated");
    assert_eq!(made.ids.len(), 3);
    for (id, member) in made.ids.iter().zip(&members) {
        let c = store.get(*id).expect("live");
        assert_eq!(c.life.role, member.role);
        assert_eq!(c.pop, locator("clonard", 0));
        assert_ne!(c.father, UNKNOWN);
    }
    // Latin by office: an abbot's is in his range.
    let abbot = shipped().generator.languages.latin_by_office["abbot"];
    let latin = store.get(made.ids[0]).expect("live").life.languages["latin"];
    assert!((abbot.low..=abbot.high).contains(&latin));
    // A refused member leaves nothing of the others.
    let before = store.clone();
    let mut bad = members.to_vec();
    bad.push(member("cardinal", Sex::Male, 3));
    assert!(
        store
            .fill_members(
                &mut world(shipped(), &mut env, &pops, 6),
                &locator("clonard", 0),
                &bad,
                today()
            )
            .is_err()
    );
    assert_eq!(store, before);
    assert_whole(&store, &env, &pops);
}
