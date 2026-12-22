//! Marriage candidate generation and minor houses.

use super::*;

#[test]
fn a_marriage_candidate_is_refused_by_an_all_male_clergy_pop() {
    let mut pops = Pops::new().pop("tara", 0, "clergy", "ulaid", 100);
    let mut cells = ck_economy::population::Population::default();
    cells.men.children = 1;
    cells.men.adults = 99;
    pops.cells = Some(cells);
    let mut env = Env::new("candidate-cell");
    let mut store = store_of(vec![aged(1, Sex::Male, 14, "tara", 0, "house")]);
    let made = store
        .top_up_pool(&mut world(shipped(), &mut env, &pops, 3), 1, today())
        .unwrap();
    assert!(made.made.is_empty());
    assert_eq!(store.iter().count(), 1);
}

#[test]
fn a_marriage_candidate_is_refused_when_the_only_matching_person_is_away() {
    let mut pops = Pops::new().pop("tara", 0, "clergy", "ulaid", 101);
    let mut cells = ck_economy::population::Population::default();
    cells.men.children = 1;
    cells.men.adults = 99;
    cells.women.adults = 1;
    pops.cells = Some(cells);
    pops.away.women.adults = 1;
    let mut env = Env::new("candidate-cell-away");
    let mut store = store_of(vec![aged(1, Sex::Male, 14, "tara", 0, "house")]);
    let made = store
        .top_up_pool(&mut world(shipped(), &mut env, &pops, 3), 1, today())
        .unwrap();
    assert!(made.made.is_empty());
    assert_eq!(store.iter().count(), 1);
}

#[test]
fn a_marriage_candidate_can_use_an_available_person_in_her_cell() {
    let mut pops = Pops::new().pop("tara", 0, "noble", "ulaid", 1_000_000);
    let mut cells = ck_economy::population::Population::default();
    cells.men.children = 100;
    cells.men.adults = 100;
    cells.men.elders = 100;
    cells.women.children = 100;
    cells.women.adults = 100;
    cells.women.elders = 100;
    pops.cells = Some(cells);
    let mut env = Env::new("candidate-cell-available");
    let mut store = store_of(vec![aged(1, Sex::Male, 14, "tara", 0, "house")]);
    let made = store
        .top_up_pool(&mut world(shipped(), &mut env, &pops, 3), 1, today())
        .unwrap();
    assert_eq!(
        made.made.len(),
        shipped().marriage.pool.min_candidates as usize
    );
}

#[test]
fn a_top_up_generates_candidates_of_marriageable_age_in_new_minor_houses_with_distinct_keys() {
    let pops = Pops::new().pop("tara", 0, "noble", "ulaid", 1_000_000);
    let mut env = Env::new("candidates");
    // A boy of 14 (the age at which a man is marriageable), and a pool of names with one man's name, so that every father is "Áed".
    let mut data: LifeCycle = shipped().clone();
    data.pools.get_mut("irish").expect("pool").men = vec![("Áed".into(), "Áeda".into())];
    let mut store = store_of(vec![aged(1, Sex::Male, 14, "tara", 0, "uí_néill")]);
    let made = store
        .top_up_pool(&mut world(&data, &mut env, &pops, 3), 1, today())
        .expect("generated")
        .made;
    assert_eq!(made.len(), data.marriage.pool.min_candidates as usize);
    let mut houses = std::collections::BTreeSet::new();
    for id in &made {
        let c = store.get(*id).expect("live").clone();
        assert_eq!(c.sex, Sex::Female);
        // Marriageable (12 for a woman), within the seeker's free gap and the fertile ends: 15 to 24.
        assert!(
            CharacterStore::marriageable(&world(&data, &mut env, &pops, 3), &c, today())
                .expect("age")
        );
        assert!(
            (15..=24).contains(&age_on(&c, today())),
            "{}",
            age_on(&c, today())
        );
        assert!(store.unmarried(&c));
        assert_ne!((c.father, c.mother), (UNKNOWN, UNKNOWN));
        let father = record(&store, &env, c.father);
        assert_eq!(father.name, "Áed");
        assert_eq!(c.life.house, father.life.house);
        assert!(c.life.house.starts_with("Áed_tara"), "{}", c.life.house);
        houses.insert(c.life.house.clone());
    }
    assert_eq!(
        houses.len(),
        made.len(),
        "two same-named fathers at one place get distinct keys: {houses:?}"
    );
    assert!(
        houses.contains("Áed_tara")
            && houses.contains("Áed_tara_2")
            && houses.contains("Áed_tara_3")
    );
    // They are in the pool, and the pool is full, so a second top-up makes none.
    let w = world(&data, &mut env, &pops, 3);
    assert_eq!(
        store.marriage_pool(&w, 1, today()).expect("pool").len(),
        made.len()
    );
    let again = store
        .top_up_pool(&mut world(&data, &mut env, &pops, 3), 1, today())
        .expect("generated")
        .made;
    assert!(again.is_empty());
    assert_whole(&store, &env, &pops);
}

/// A store with a boy of 14 and one man's name in the Irish pool, whose top-up makes `made`: the new minor houses (CK-375 §1).
fn minor_houses(genitive: &str) -> (CharacterStore, Vec<u64>, LifeCycle, Env, Pops) {
    let pops = Pops::new().pop("tara", 0, "noble", "ulaid", 1_000_000);
    let mut env = Env::new("house_names");
    let mut data: LifeCycle = shipped().clone();
    data.pools.get_mut("irish").expect("pool").men = vec![("Áed".into(), genitive.into())];
    let mut store = store_of(vec![
        aged(1, Sex::Male, 14, "tara", 0, "uí_néill"),
        aged(2, Sex::Male, 26, "tara", 0, ""),
    ]);
    let made = store
        .top_up_pool(&mut world(&data, &mut env, &pops, 3), 1, today())
        .expect("generated")
        .made;
    (store, made, data, env, pops)
}

#[test]
fn a_new_minor_house_is_named_once_from_its_founder_and_keeps_the_name() {
    let (mut store, made, data, mut env, pops) = minor_houses("Áeda");
    assert!(made.len() >= 3);
    let houses: Vec<String> = made
        .iter()
        .map(|id| store.get(*id).expect("live").life.house.clone())
        .collect();
    // A Gaelic culture: "Clann <the founder's genitive>", also for the key that took a suffix; a house of the data has no saved name.
    assert!(houses.contains(&"Áed_tara".to_owned()) && houses.contains(&"Áed_tara_3".to_owned()));
    for house in &houses {
        assert_eq!(store.house_name(house), Some("Clann Áeda"), "{house}");
    }
    assert_eq!(store.house_name("uí_néill"), None);
    // The names are saved: a reload keeps them, and a store with none encodes differently from one with some.
    let loaded = reloaded(&store);
    assert_eq!(loaded, store);
    assert_eq!(loaded.house_name("Áed_tara_2"), Some("Clann Áeda"));
    // A member who married in keeps the house's name: the man with no house takes his wife's house on marriage.
    let wife = *made.first().expect("a made woman");
    let house = store.get(wife).expect("live").life.house.clone();
    store
        .arrange_marriage(&mut world(&data, &mut env, &pops, 3), 2, wife, today())
        .expect("married");
    assert_eq!(store.get(2).expect("live").life.house, house);
    assert_eq!(store.house_name(&house), Some("Clann Áeda"));
    // The founder (the wife's father) is archived: the house keeps its name, which was never read from him.
    let founder = store.get(wife).expect("live").father;
    store
        .die_with_events(
            &mut world(&data, &mut env, &pops, 3),
            founder,
            today(),
            "natural",
        )
        .expect("died");
    assert!(store.get(founder).is_none(), "the founder is archived");
    assert_eq!(store.house_name(&house), Some("Clann Áeda"));
    let again = reloaded(&store);
    assert_eq!(again.house_name(&house), Some("Clann Áeda"));
}

#[test]
fn a_name_the_pool_has_no_genitive_for_makes_a_house_of_that_name() {
    let (store, made, ..) = minor_houses("");
    let house = store.get(made[0]).expect("live").life.house.clone();
    assert_eq!(store.house_name(&house), Some("house of Áed"));
}

#[test]
fn a_house_of_another_culture_is_the_house_of_its_founder() {
    let pops = Pops::new().pop("york", 0, "noble", "northumbrian", 1_000_000);
    let mut env = Env::new("house_names_english");
    let mut store = store_of(vec![aged(1, Sex::Male, 14, "york", 0, "x")]);
    let made = store
        .top_up_pool(&mut world(shipped(), &mut env, &pops, 3), 1, today())
        .expect("generated")
        .made;
    assert!(!made.is_empty());
    for id in &made {
        let c = store.get(*id).expect("live");
        let founder = record(&store, &env, c.father);
        assert_eq!(
            store.house_name(&c.life.house),
            Some(format!("house of {}", founder.name).as_str()),
            "{}",
            c.life.house
        );
    }
}

#[test]
fn a_commoner_seeker_gets_commoners_without_a_house_and_a_pop_with_no_head_to_spare_yields_none() {
    let pops = Pops::new().pop("farm", 0, "peasant", "ulaid", 1_000_000);
    let mut env = Env::new("commoner");
    let mut store = store_of(vec![aged(1, Sex::Female, 30, "farm", 0, "")]);
    let made = store
        .top_up_pool(&mut world(shipped(), &mut env, &pops, 4), 1, today())
        .expect("generated")
        .made;
    assert_eq!(made.len(), 3);
    for id in &made {
        let c = store.get(*id).expect("live");
        assert_eq!(
            (c.sex, c.pop.clone(), c.life.house.as_str()),
            (Sex::Male, locator("farm", 0), "")
        );
        // A man's age within ten years of hers, and within the fertile curve of men.
        assert!((20..=40).contains(&age_on(c, today())));
    }
    // One head and one character: nothing can be made, nothing is changed.
    let tight = Pops::new().pop("farm", 0, "peasant", "ulaid", 1);
    let mut store = store_of(vec![aged(1, Sex::Female, 30, "farm", 0, "")]);
    let before = store.clone();
    let made = store
        .top_up_pool(&mut world(shipped(), &mut env, &tight, 4), 1, today())
        .expect("no error")
        .made;
    assert!(made.is_empty());
    assert_eq!(store, before);
}

#[test]
fn a_yearly_marriage_wish_with_a_short_pool_generates_the_candidates() {
    let pops = Pops::new().pop("tara", 0, "noble", "ulaid", 1_000_000);
    let mut env = Env::new("wired");
    let mut data: LifeCycle = shipped().clone();
    data.marriage.wish.men = vec![(12, PPB)];
    data.marriage.wish.women = vec![(12, PPB)];
    let mut seeker = aged(1, Sex::Male, 20, "tara", 0, "uí_néill");
    seeker.birth = date(748, 3, 3);
    let mut store = store_of(vec![seeker]);
    store
        .run_birthdays(&mut world(&data, &mut env, &pops, 3), date(768, 3, 3))
        .expect("the birthday pass");
    let women: Vec<_> = store
        .iter()
        .filter(|c| c.sex == Sex::Female && (15..=30).contains(&age_on(c, date(768, 3, 3))))
        .collect();
    assert!(women.len() >= 3, "{}", women.len());
    assert!(women.iter().all(|c| c.father != UNKNOWN));
    assert_whole(&store, &env, &pops);
}

#[test]
fn a_new_minor_house_never_takes_a_key_an_archived_family_kept() {
    let pops = Pops::new().pop("tara", 0, "noble", "ulaid", 1_000_000);
    let mut data: LifeCycle = shipped().clone();
    data.pools.get_mut("irish").expect("pool").men = vec![("Áed".into(), "Áeda".into())];
    let mut env = Env::new("old-house");
    // The first family of that name is dead and archived: no living member holds its key.
    let mut late = aged(1, Sex::Male, 60, "tara", 0, "Áed_tara");
    late.death = Some(date(765, 8, 1));
    ck_characters::ArchiveSink::append(&mut env.archive, &late).expect("archived");
    let mut store = store_of(vec![aged(2, Sex::Male, 14, "tara", 0, "court")]);
    let made = store
        .top_up_pool(&mut world(&data, &mut env, &pops, 3), 2, today())
        .expect("generated")
        .made;
    let houses: std::collections::BTreeSet<String> = made
        .iter()
        .map(|id| store.get(*id).expect("live").life.house.clone())
        .collect();
    assert!(!houses.contains("Áed_tara"), "{houses:?}");
    assert!(houses.contains("Áed_tara_2"), "{houses:?}");
}

#[test]
fn a_new_minor_house_never_takes_a_key_a_living_person_was_born_into() {
    let pops = Pops::new().pop("tara", 0, "noble", "ulaid", 1_000_000);
    let mut data: LifeCycle = shipped().clone();
    data.pools.get_mut("irish").expect("pool").men = vec![("Áed".into(), "Áeda".into())];
    let mut env = Env::new("natal");
    // A woman born into `Áed_tara` who married into another house: no living member holds the key now.
    let mut wife = aged(1, Sex::Female, 30, "tara", 0, "other");
    wife.life.house_of_birth = "Áed_tara".into();
    let mut store = store_of(vec![wife, aged(2, Sex::Male, 14, "tara", 0, "court")]);
    let made = store
        .top_up_pool(&mut world(&data, &mut env, &pops, 3), 2, today())
        .expect("generated")
        .made;
    let houses: std::collections::BTreeSet<String> = made
        .iter()
        .map(|id| store.get(*id).expect("live").life.house.clone())
        .collect();
    assert!(!houses.contains("Áed_tara"), "{houses:?}");
    assert!(houses.contains("Áed_tara_2"), "{houses:?}");
}

#[test]
fn a_successful_marriage_wish_is_kept_when_no_spouse_fits_on_the_first_of_january() {
    let pops = Pops::new().pop("tara", 0, "noble", "ulaid", 1_000_000);
    let mut data: LifeCycle = shipped().clone();
    // No wish at 14, a certain one at 15, and no free age gap: on 1 January 755 he is 14 and no wife of fourteen is fertile, but on his
    // fifteenth birthday, when the wish succeeds, a wife of fifteen is.
    data.marriage.wish.men = vec![(14, 0), (15, PPB)];
    data.marriage.score.age_gap_free = 0;
    let mut env = Env::new("narrow-gap");
    let mut man = aged(1, Sex::Male, 15, "tara", 0, "uí_néill");
    man.birth = date(740, 7, 15);
    let mut store = store_of(vec![man]);
    let out = store
        .complete_household(&mut world(&data, &mut env, &pops, 6), 1, date(755, 7, 16))
        .expect("completed");
    assert!(out.spouse_generated, "{out:?}");
    assert_eq!(out.wedding, Some(date(755, 1, 1)));
    let wife = store.get(out.spouse.expect("a wife")).expect("live");
    assert_eq!(age_on(wife, date(755, 7, 15)), 15);
    assert_whole(&store, &env, &pops);
}
