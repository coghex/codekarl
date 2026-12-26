//! Court slots, fosters, hostages and students.

use super::*;

#[test]
fn repeated_fills_never_choose_a_character_with_a_slot_twice_and_a_missing_child_is_generated() {
    let pops = pops();
    let mut env = Env::new("repeat");
    let kids: Vec<_> = (1..=5)
        .map(|id| aged(id, Sex::Male, 10, "emain", 0, "b"))
        .collect();
    let mut store = store_of(kids);
    let mut placed = Vec::new();
    let mut generated = 0;
    for (n, count) in [3, 3].into_iter().enumerate() {
        let out = fill(
            &mut store,
            &mut env,
            &pops,
            &slot(&format!("k{n}"), "fosterling", "a", count),
        )
        .expect("filled");
        placed.extend(out.placed.iter().copied());
        generated += out.generated.len();
        assert_eq!(out.unfilled, 0);
    }
    assert_eq!(placed.len(), 6);
    assert_eq!(
        placed
            .iter()
            .collect::<std::collections::BTreeSet<_>>()
            .len(),
        6,
        "{placed:?}"
    );
    assert_eq!(generated, 1);
    assert!(
        placed[..5].iter().all(|id| *id <= 5),
        "people who exist come first: {placed:?}"
    );
    assert!(placed[5] > 5);
    for id in &placed {
        let c = store.get(*id).expect("live");
        assert_eq!(
            (c.life.slot_kind.as_str(), c.pop.clone()),
            ("fosterling", locator("tara", 0))
        );
        assert!(c.life.slot_key.starts_with('k'));
    }
    // The generated child has real parents of the house it came from.
    let child = store.get(placed[5]).expect("live");
    assert_eq!(child.life.house_of_birth, "b");
    assert_ne!((child.father, child.mother), (UNKNOWN, UNKNOWN));
    assert!(pops.moves.borrow().len() >= 5);
    assert_whole(&store, &env, &pops);
}

#[test]
fn a_rulers_son_is_fostered_out_to_a_house_without_a_living_ruler_and_never_into_one_with() {
    let pops = pops();
    let mut env = Env::new("ruler");
    let mut son = aged(11, Sex::Male, 10, "emain", 0, "b");
    son.father = 10;
    let mut father = ruler(aged(10, Sex::Male, 48, "emain", 0, "b"));
    father.children = vec![11];
    let court_ruler = ruler(aged(12, Sex::Male, 46, "tara", 0, "a"));
    let base = store_of(vec![father, son, court_ruler]);
    // A court whose house has a living ruler does not take him: a child is generated instead.
    let mut store = base.clone();
    let out = fill(
        &mut store,
        &mut env,
        &pops,
        &slot("ruled", "fosterling", "a", 1),
    )
    .expect("filled");
    assert_eq!(out.generated.len(), 1);
    assert_ne!(out.placed[0], 11);
    assert!(store.get(11).expect("live").life.slot_key.is_empty());
    // A court whose house has none takes him.
    let mut store = base.clone();
    let out = fill(
        &mut store,
        &mut env,
        &pops,
        &slot("free", "fosterling", "c", 1),
    )
    .expect("filled");
    assert_eq!((out.placed.clone(), out.generated.len()), (vec![11], 0));
    assert_eq!(store.get(11).expect("live").pop, locator("tara", 0));
    // And never into his own court: a court of house `b` takes none of its own ruler's children.
    let mut store = base.clone();
    let out = fill(
        &mut store,
        &mut env,
        &pops,
        &slot("own", "fosterling", "b", 1),
    )
    .expect("filled");
    assert_ne!(out.placed[0], 11);
    assert_whole(&store, &env, &pops);
}

#[test]
fn a_court_whose_nearest_house_is_its_own_takes_the_next_permitted_house_and_none_in_reach_gets_a_minor_house()
 {
    let pops = pops();
    let mut env = Env::new("nearest");
    let base = store_of(vec![
        aged(20, Sex::Male, 50, "tara", 0, "own"),
        aged(21, Sex::Male, 50, "emain", 0, "other"),
        aged(22, Sex::Male, 50, "far", 0, "farther"),
    ]);
    let mut store = base.clone();
    let out = fill(
        &mut store,
        &mut env,
        &pops,
        &slot("a", "fosterling", "own", 1),
    )
    .expect("filled");
    let child = store.get(out.placed[0]).expect("live");
    assert_eq!(
        child.life.house_of_birth, "other",
        "not its own house, not one out of reach"
    );
    assert_eq!(child.pop, locator("tara", 0));
    // The family is real: a generated couple of that house (live ones placed in the house's pop, which is where the member is).
    assert_ne!((child.father, child.mother), (UNKNOWN, UNKNOWN));
    assert_eq!(record(&store, &env, child.father).life.house, "other");
    // With only its own house within reach, a generated couple of a new minor house at the court's place has the child.
    let alone = store_of(vec![
        aged(20, Sex::Male, 50, "tara", 0, "own"),
        aged(22, Sex::Male, 50, "far", 0, "farther"),
    ]);
    let mut store = alone.clone();
    let out = fill(
        &mut store,
        &mut env,
        &pops,
        &slot("b", "fosterling", "own", 1),
    )
    .expect("filled");
    let child = store.get(out.placed[0]).expect("live");
    let father = record(&store, &env, child.father);
    assert_eq!(child.life.house_of_birth, format!("{}_tara", father.name));
    assert_eq!(father.life.house, child.life.house_of_birth);
    assert_eq!(child.pop, locator("tara", 0));
    // A hostage with no other ruling house leaves the place unfilled and records a warning, and creates nothing.
    let mut store = alone.clone();
    let out = fill(&mut store, &mut env, &pops, &slot("h", "hostage", "own", 1)).expect("filled");
    assert_eq!(
        (out.placed.len(), out.unfilled, out.warnings.len()),
        (0, 1, 1),
        "{out:?}"
    );
    assert_eq!(store, alone);
    assert_whole(&store, &env, &pops);
}

#[test]
fn a_refused_later_step_leaves_nothing() {
    let pops = pops();
    let mut env = Env::new("refused");
    // A child who exists and must move, and (separately) a child to be generated and then moved.
    let existing = store_of(vec![aged(1, Sex::Male, 10, "emain", 0, "b")]);
    let generated = store_of(vec![aged(1, Sex::Male, 40, "emain", 0, "b")]);
    for base in [existing, generated] {
        let mut store = base.clone();
        pops.refuse_moves.set(true);
        let error = fill(
            &mut store,
            &mut env,
            &pops,
            &slot("x", "fosterling", "a", 1),
        )
        .unwrap_err();
        pops.refuse_moves.set(false);
        assert!(
            matches!(error, EventError::Rules(Error::Lifecycle)),
            "{error:?}"
        );
        assert_eq!(store, base);
        assert!(pops.moves.borrow().is_empty());
        assert!(env.archived_ids().is_empty());
    }
    // The same slot then fills.
    let mut store = store_of(vec![aged(1, Sex::Male, 40, "emain", 0, "b")]);
    assert!(
        fill(
            &mut store,
            &mut env,
            &pops,
            &slot("x", "fosterling", "a", 1)
        )
        .is_ok()
    );
    // A second place that is refused undoes the first: the first child's move was made, then the second's was refused.
    let pops = self::pops();
    let base = store_of(vec![
        aged(1, Sex::Male, 10, "emain", 0, "b"),
        aged(2, Sex::Male, 10, "emain", 0, "b"),
    ]);
    let mut store = base.clone();
    pops.moves_allowed.set(Some(1));
    let error = fill(
        &mut store,
        &mut env,
        &pops,
        &slot("t", "fosterling", "a", 2),
    )
    .unwrap_err();
    pops.moves_allowed.set(None);
    assert!(
        matches!(error, EventError::Rules(Error::Lifecycle)),
        "{error:?}"
    );
    assert_eq!(store, base);
    assert!(pops.moves.borrow().is_empty(), "the first move was undone");
    assert_eq!(pops.heads(&locator("tara", 0)), Some(1_000_000));
    assert_eq!(pops.heads(&locator("emain", 0)), Some(1_000_000));
}

#[test]
fn a_hostage_is_a_son_of_another_ruling_house_from_any_distance_and_gains_the_captors_tongue_once()
{
    let pops = pops();
    let mut env = Env::new("hostage");
    let base = store_of(vec![
        ruler(aged(30, Sex::Male, 40, "york", 0, "wessex")),
        aged(31, Sex::Male, 12, "york", 0, "wessex"),
        aged(32, Sex::Male, 12, "emain", 0, "minor"),
        aged(33, Sex::Female, 12, "york", 0, "wessex"),
        ruler(aged(34, Sex::Male, 44, "tara", 0, "own")),
        aged(35, Sex::Male, 12, "tara", 0, "own"),
    ]);
    let mut store = base.clone();
    let out = fill(&mut store, &mut env, &pops, &slot("h", "hostage", "own", 1)).expect("filled");
    assert_eq!(
        out.placed,
        [31],
        "a son of a ruling house that is not the court's"
    );
    let hostage = store.get(31).expect("live");
    assert_eq!(
        (hostage.life.slot_kind.as_str(), hostage.pop.clone()),
        ("hostage", locator("tara", 0))
    );
    let range = shipped().generator.languages.hostage_raised;
    let irish = hostage.life.languages["old_irish"];
    assert!((range.low..=range.high).contains(&irish), "{irish}");
    assert!(
        !hostage.life.languages.contains_key("old_english"),
        "his own tongue is no second language"
    );
    // Placed once: another slot does not choose him again, and his language stands.
    let out = fill(
        &mut store,
        &mut env,
        &pops,
        &slot("h2", "hostage", "own", 1),
    )
    .expect("filled");
    assert_ne!(out.placed[0], 31);
    assert_eq!(
        store.get(31).expect("live").life.languages["old_irish"],
        irish
    );
    assert_whole(&store, &env, &pops);
}

#[test]
fn a_fosterling_placed_among_another_tongue_gains_it_once() {
    // The rules read `northumbrian` as of the court's subgroup, so that an English child is a candidate for an Irish court.
    let mut events = rules().events.clone();
    events
        .culture_group
        .insert("northumbrian".into(), "gaelic".into());
    let events: &'static ck_economy::EventRules = Box::leak(Box::new(events));
    let pops = pops();
    let mut env = Env::new("tongue");
    let mut store = store_of(vec![aged(1, Sex::Female, 10, "york", 0, "wessex")]);
    let out = store
        .fill_slot(
            &mut world_with(events, shipped(), &mut env, &pops, 5),
            &slot("f", "fosterling", "own", 1),
        )
        .expect("filled");
    assert_eq!(out.placed, [1]);
    let range = shipped().generator.languages.fostered_among;
    let strength = store.get(1).expect("live").life.languages["old_irish"];
    assert!((range.low..=range.high).contains(&strength));
    // Another slot does not choose her again, and nothing changes her languages.
    let out = store
        .fill_slot(
            &mut world_with(events, shipped(), &mut env, &pops, 5),
            &slot("g", "fosterling", "own", 1),
        )
        .expect("filled");
    assert_ne!(out.placed[0], 1);
    assert_eq!(
        store.get(1).expect("live").life.languages["old_irish"],
        strength
    );
    assert_eq!(store.get(1).expect("live").life.languages.len(), 1);
}

#[test]
fn a_student_comes_from_a_noble_or_monk_family_else_from_the_places_peasants() {
    let pops = pops()
        .pop("clonard", 0, "clergy", "ulaid", 1_000_000)
        .apart("tara", "clonard", 20_000);
    let mut env = Env::new("student");
    let mut store = store_of(vec![
        aged(1, Sex::Male, 14, "emain", 0, "b"),
        aged(2, Sex::Female, 12, "tara", 1, ""),
        aged(3, Sex::Male, 15, "clonard", 0, ""),
        aged(4, Sex::Male, 25, "emain", 0, "b"),
    ]);
    let out = fill(&mut store, &mut env, &pops, &slot("s", "student", "a", 3)).expect("filled");
    // The two of noble and monk families come first; the peasant child only when no such child is left.
    let mut first_two = out.placed[..2].to_vec();
    first_two.sort_unstable();
    assert_eq!(first_two, [1, 3]);
    assert_eq!(out.placed[2], 2);
    assert!(out.generated.is_empty());
    // A man of 25 is no student.
    assert!(store.get(4).expect("live").life.slot_key.is_empty());
    assert_whole(&store, &env, &pops);
}

#[test]
fn kin_of_the_courts_house_weigh_three_times_the_others() {
    let pops = pops();
    let mut kin = 0;
    for seed in 0..200 {
        let mut env = Env::new("kin");
        let mut store = store_of(vec![
            aged(1, Sex::Male, 10, "emain", 0, "a"),
            aged(2, Sex::Male, 10, "emain", 0, "b"),
        ]);
        let out = store
            .fill_slot(
                &mut world(shipped(), &mut env, &pops, seed),
                &slot("w", "fosterling", "a", 1),
            )
            .expect("filled");
        kin += usize::from(out.placed[0] == 1);
    }
    // 3 in 4, over 200 fills: 150 +- 4 standard deviations (4 x 6).
    assert!((126..=174).contains(&kin), "{kin}");
}

#[test]
fn a_generated_place_child_is_a_twin_of_a_sibling_or_nine_months_from_every_one() {
    let pops = pops();
    // The birth of the boy of ten generated on `day` for the slot `key`, to a couple whose wife has daughters born on `births`, the last one
    // dead.
    let born = |day: GameTime, key: &str, births: &[GameTime]| {
        let mut env = Env::new("spaced");
        let mut father = aged(10, Sex::Male, 40, "emain", 0, "b");
        let mut mother = aged(11, Sex::Female, 36, "emain", 0, "b");
        father.spouses = vec![11];
        mother.spouses = vec![10];
        let mut daughters = Vec::new();
        for (id, birth) in (1..).zip(births) {
            let mut daughter = person(id, Sex::Female, *birth, locator("emain", 0), "b");
            daughter.mother = 11;
            mother.children.push(id);
            daughters.push(daughter);
        }
        if let Some(mut dead) = daughters.pop() {
            dead.death = Some(date(760, 1, 1));
            ck_characters::ArchiveSink::append(&mut env.archive, &dead).expect("archived");
        }
        let mut store = store_of([vec![father, mother], daughters].concat());
        let mut asked = slot(key, "fosterling", "a", 1);
        asked.today = day;
        asked.sex = Some(Sex::Male);
        asked.ages = Some(SlotAges {
            male: [10, 10],
            female: [10, 10],
        });
        let out = fill(&mut store, &mut env, &pops, &asked).expect("filled");
        assert_eq!(out.generated, out.placed);
        let child = store.get(out.placed[0]).expect("live");
        assert_eq!((child.father, child.mother), (10, 11), "the couple stays");
        child.birth
    };
    // A boy of ten on 9 October 768 was born from 10 October 757 to 9 October 758.
    let (first, second, third) = (date(757, 11, 30), date(758, 5, 11), date(758, 2, 21));
    for (key, births, expected, why) in [
        ("k0", vec![], first, "the drawn date"),
        ("k0", vec![date(758, 8, 30)], first, "nine months before"),
        ("k0", vec![date(757, 2, 28)], first, "nine months after"),
        ("k0", vec![date(758, 1, 10)], date(758, 1, 10), "a twin"),
        (
            "k0",
            vec![date(757, 12, 15), date(756, 12, 1)],
            date(757, 12, 15),
            "a twin of the living one of two",
        ),
        (
            "k0",
            vec![date(758, 7, 30)],
            date(757, 10, 30),
            "nine months before is nearer than a twin",
        ),
        (
            "k0",
            vec![date(757, 10, 5)],
            date(758, 7, 5),
            "a twin would be eleven",
        ),
        ("k9", vec![], second, "the drawn date"),
        (
            "k9",
            vec![date(758, 9, 25)],
            date(758, 9, 25),
            "137 days either way: the later",
        ),
        ("k3", vec![], third, "the drawn date"),
        (
            "k3",
            vec![date(757, 5, 31)],
            date(758, 3, 1),
            "February has no 31st",
        ),
    ] {
        assert_eq!(
            born(today(), key, &births),
            expected,
            "{key} {births:?}: {why}"
        );
    }
    // Drawn for the last day of a month, a birth may move by nine whole months: 1 March is the first day nine months after 31 May. A twin of
    // the daughter would be eleven.
    let spring = date(768, 5, 30);
    assert_eq!(born(spring, "k203", &[]), date(757, 5, 31));
    assert_eq!(
        born(spring, "k203", &[date(757, 5, 30)]),
        date(758, 3, 1),
        "nine months after the drawn date and the daughter's birth"
    );
}
