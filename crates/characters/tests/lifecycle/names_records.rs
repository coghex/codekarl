//! Names, archived records, and deterministic life-cycle outcomes.

use super::*;

// --- Names ------------------------------------------------------------------------------------------------------------------

fn founder(store: &mut CharacterStore, sex: Sex, place: &str, birth: GameTime) -> u64 {
    let lifecycle = &rules().lifecycle;
    let ctx = Context {
        rules: &rules().genetics,
        personality: &rules().personality,
        events: quiet(),
        lifecycle,
        seed: 11,
        tick: birth,
    };
    store
        .create_founder(
            &ctx,
            NewCharacter {
                name: String::new(),
                sex,
                birth,
                pop: locator(place),
                house: String::new(),
            },
            &irish(),
            &Pops::new(),
        )
        .expect("founder")
}

#[test]
fn a_founder_is_named_from_the_pool_of_its_culture_by_sex_and_records_the_pool() {
    let lifecycle = &rules().lifecycle;
    let mut store = CharacterStore::default();
    for (place, pool) in [("a", "irish"), ("e", "english"), ("p", "pictish")] {
        for sex in [Sex::Male, Sex::Female] {
            for _ in 0..12 {
                let id = founder(&mut store, sex, place, date(740, 1, 1));
                let c = get(&store, id);
                assert_eq!(c.life.pool, pool);
                let names = &lifecycle.pools[pool];
                match sex {
                    Sex::Male => assert!(
                        names.men.iter().any(|(name, _)| *name == c.name),
                        "{}",
                        c.name
                    ),
                    Sex::Female => assert!(names.women.contains(&c.name), "{}", c.name),
                }
            }
        }
    }
    // Names differ between characters, and the same draw gives the same name.
    let names: std::collections::BTreeSet<_> = store.iter().map(|c| c.name.clone()).collect();
    assert!(names.len() > 12, "{names:?}");
    let mut again = CharacterStore::default();
    for place in ["a", "e", "p"] {
        for sex in [Sex::Male, Sex::Female] {
            for _ in 0..12 {
                founder(&mut again, sex, place, date(740, 1, 1));
            }
        }
    }
    assert_eq!(again, store);
}

#[test]
fn a_name_the_caller_gives_is_kept_and_a_culture_without_a_pool_cannot_be_drawn() {
    let ctx = |lifecycle: &'static LifeCycle| Context {
        rules: &rules().genetics,
        personality: &rules().personality,
        events: quiet(),
        lifecycle,
        seed: 1,
        tick: date(740, 1, 1),
    };
    let mut store = CharacterStore::default();
    let new = |name: &str| NewCharacter {
        name: name.to_owned(),
        sex: Sex::Male,
        birth: date(740, 1, 1),
        pop: locator("a"),
        house: String::new(),
    };
    let id = store
        .create_founder(
            &ctx(&rules().lifecycle),
            new("Named"),
            &irish(),
            &Pops::new(),
        )
        .expect("founder");
    assert_eq!(get(&store, id).name, "Named");
    assert_eq!(get(&store, id).life.pool, "irish");
    let empty: &'static LifeCycle = Box::leak(Box::default());
    let error = store
        .create_founder(&ctx(empty), new(""), &irish(), &Pops::new())
        .unwrap_err();
    assert_eq!(error, ck_characters::Error::Culture);
}

fn named(id: u64, sex: Sex, name: &str, pool: &str) -> Character {
    let mut c = person(id, date(740, 6, 1), "a", sex);
    name.clone_into(&mut c.name);
    pool.clone_into(&mut c.life.pool);
    c
}

#[test]
fn the_shown_name_adds_the_patronym_and_the_fathers_genitive_from_the_recorded_pools() {
    let lifecycle = &rules().lifecycle;
    let father = named(2, Sex::Male, "Domnall", "irish");
    let mut son = named(3, Sex::Male, "Áed", "irish");
    son.father = 2;
    let mut daughter = named(4, Sex::Female, "Brigit", "irish");
    daughter.father = 2;
    assert_eq!(
        shown_name(&son, Some(&father), lifecycle),
        "Áed mac Domnaill"
    );
    assert_eq!(
        shown_name(&daughter, Some(&father), lifecycle),
        "Brigit ingen Domnaill"
    );
    // English: no patronymic.
    let english = named(5, Sex::Male, "Offa", "english");
    let english_father = named(6, Sex::Male, "Cuthbert", "english");
    assert_eq!(
        shown_name(&english, Some(&english_father), lifecycle),
        "Offa"
    );
    // An unknown father, a father whose name is not in his pool, and a child with no pool: none.
    assert_eq!(shown_name(&son, None, lifecycle), "Áed");
    let stranger = named(7, Sex::Male, "Nobody", "irish");
    assert_eq!(shown_name(&son, Some(&stranger), lifecycle), "Áed");
    let poolless = named(8, Sex::Male, "Áed", "");
    assert_eq!(shown_name(&poolless, Some(&father), lifecycle), "Áed");
}

#[test]
fn the_shown_name_is_derived_from_stored_state_and_survives_a_save_a_move_and_the_fathers_death() {
    let lifecycle = &rules().lifecycle;
    // A Pictish child (map / merch) of an Irish father: the genitive comes from the father's recorded pool.
    let father = named(2, Sex::Male, "Domnall", "irish");
    let mut child = named(3, Sex::Male, "Bridei", "pictish");
    child.father = 2;
    let mut store = store_of(vec![father, child]);
    let shown = |store: &CharacterStore, archive: &Archive| {
        let c = store.lookup(3, archive).expect("read").expect("child");
        store
            .shown_name_of(&c, lifecycle, archive)
            .expect("shown name")
    };
    let mut env = Env::new("shown");
    let before = shown(&store, &env.archive);
    assert_eq!(before, "Bridei map Domnaill");
    // The father moves to an English pop and dies: the recorded pools decide, never the current pop or culture.
    let pops = Pops::new();
    store
        .move_to_with_events(
            &mut world(quiet(), lifecycle, &mut env, &pops),
            2,
            locator("e"),
            date(768, 1, 1),
        )
        .expect("move");
    store
        .die_with_events(
            &mut world(quiet(), lifecycle, &mut env, &pops),
            2,
            date(768, 2, 1),
            "fever",
        )
        .expect("death");
    assert_eq!(shown(&store, &env.archive), before);
    // And after a save and a load of the store and a reopening of the archive.
    let loaded = CharacterStore::from_bytes(&store.to_bytes().expect("encode")).expect("decode");
    let reopened = Archive::open(existing("shown-arch")).expect("reopen");
    assert_eq!(shown(&loaded, &reopened), before);
}

// --- The records, the archive and determinism ------------------------------------------------------------------------------

#[test]
fn an_archived_record_keeps_the_pool_the_pregnancy_and_the_cause_across_a_reopening() {
    let lifecycle = &rules().lifecycle;
    let mut pair = expecting("a");
    pair[0].life.nursing_until = Some(date(769, 1, 1));
    pair[0].birth = date(690, 1, 1);
    let mut store = store_of(pair);
    let pops = Pops::new();
    let mut env = Env::new("readback");
    store
        .run_certain_deaths(
            &mut world(quiet(), lifecycle, &mut env, &pops),
            date(800, 1, 1),
        )
        .expect("deaths");
    let record = env.archive.get(1).unwrap().unwrap();
    assert_eq!(record.life.pool, "irish");
    assert_eq!(record.life.pregnant_by, Some(2));
    assert_eq!(record.life.due, Some(date(768, 10, 1)));
    assert_eq!(record.life.nursing_until, Some(date(769, 1, 1)));
    assert_eq!(record.life.death_cause.as_deref(), Some("age"));
    let reopened = Archive::open(existing("readback-arch")).expect("reopen");
    assert_eq!(reopened.get(1).unwrap().unwrap(), record);
}

#[test]
fn the_same_world_gives_the_same_deaths_births_and_conceptions() {
    let lifecycle = &rules().lifecycle;
    let run = |tag: &str| {
        let mut all = Vec::new();
        for k in 0..30_u64 {
            let mut wife = person(10 + 2 * k, date(740, 6, 1), "a", Sex::Female);
            wife.genetics.value[8] = 14_000 + 100 * i64::try_from(k).unwrap();
            let mut husband = person(11 + 2 * k, date(735, 6, 1), "a", Sex::Male);
            wife.spouses = vec![husband.id];
            husband.spouses = vec![wife.id];
            all.push(wife);
            all.push(husband);
        }
        let mut store = store_of(all);
        let pops = Pops::new();
        let mut env = Env::new(tag);
        for month in 1..=12_u8 {
            let today = date(768, month, 1);
            let mut world = world(quiet(), lifecycle, &mut env, &pops);
            store
                .run_pre_economy(&mut world, today, &Pressure::new())
                .expect("phase A");
            store
                .run_conceptions(&mut world, today)
                .expect("conceptions");
        }
        (
            store.to_bytes().expect("encode"),
            pops.calls(),
            std::fs::read(path(&format!("{tag}-logs"))).unwrap_or_default(),
        )
    };
    let (first, calls, _) = run("determinism-a");
    let (second, again, _) = run("determinism-b");
    assert_eq!(first, second);
    assert_eq!(calls, again);
    assert!(
        calls.iter().any(|call| call.starts_with("births")),
        "the year had births: {calls:?}"
    );
}

#[test]
fn the_death_lines_are_the_designers_wording() {
    for (age, line) in [
        (0, "{name} died in infancy."),
        (1, "{name} died in infancy."),
        (2, "{name} died young."),
        (14, "{name} died young."),
        (15, "{name} died."),
        (59, "{name} died."),
        (60, "{name} died in old age."),
        (110, "{name} died in old age."),
    ] {
        assert_eq!(cycle::death_line(age), line, "{age}");
    }
    assert_eq!(cycle::DIED_IN_CHILDBIRTH, "{name} died in childbirth.");
}

#[test]
fn a_pop_without_a_ledger_changes_no_heads() {
    // The unit fixtures that exercise only the shell have no ledger: a bare head-count function accepts and ignores both changes.
    let heads = |_: &PopLocator| Some(5_u64);
    assert!(heads.add_births(&locator("a"), 1).is_ok());
    assert!(heads.remove_head(&locator("a"), true).is_ok());
    assert!(heads.genetics(&locator("a")).is_none());
    assert_eq!(UNKNOWN, 0);
}
