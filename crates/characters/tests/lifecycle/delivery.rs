//! Birth outcomes, multiple births, and delivery commits.

use super::*;

fn deliver(
    store: &mut CharacterStore,
    lifecycle: &LifeCycle,
    pops: &Pops,
    tag: &str,
) -> Result<(), EventError> {
    let mut env = Env::new(tag);
    store.run_deliveries(
        &mut world(quiet(), lifecycle, &mut env, pops),
        date(768, 10, 1),
    )
}

#[test]
fn named_delivery_counts_stillbirth_without_making_a_child_and_is_retry_safe() {
    let when = date(768, 10, 1);
    let seed = (0..100_000_u64)
        .find(|&seed| {
            let mut multiple =
                ck_characters::character_stream(seed, 1, "named.delivery.multiplicity", when);
            let mut still =
                ck_characters::character_stream(seed, 1, "named.delivery.stillbirth.0", when);
            let mut mother =
                ck_characters::character_stream(seed, 1, "named.delivery.mother", when);
            multiple.draw() > u64::MAX / 10
                && still.draw() < u64::MAX / 25
                && mother.draw() > u64::MAX / 10
        })
        .unwrap();
    let mut store = store_of(expecting("a"));
    let mut env = Env::new("named-stillbirth");
    let mut pops = Pops::new();
    pops.refuse_births = true;
    let mut context = world(quiet(), &rules().lifecycle, &mut env, &pops);
    context.seed = seed;
    assert!(store.deliver_named(&mut context, 1, when).is_err());
    assert_eq!(get(&store, 1).life.pregnant_by, Some(2));
    assert!(pops.calls().is_empty());
    pops.refuse_births = false;
    let mut context = world(quiet(), &rules().lifecycle, &mut env, &pops);
    context.seed = seed;
    let delivery = store.deliver_named(&mut context, 1, when).unwrap();
    assert!(delivery.children.is_empty());
    assert_eq!(pops.calls(), ["births a 0", "stillborn a 1"]);
    assert!(get(&store, 1).children.is_empty());
    assert_eq!(get(&store, 1).life.pregnant_by, None);
}

#[test]
fn named_live_birth_inherits_the_parents_and_marks_an_affected_infant() {
    let when = date(768, 10, 1);
    let seed = (0..100_000_u64)
        .find(|&seed| {
            [
                "named.delivery.multiplicity",
                "named.delivery.stillbirth.0",
                "named.delivery.mother",
            ]
            .into_iter()
            .all(|purpose| {
                ck_characters::character_stream(seed, 1, purpose, when).draw() > u64::MAX / 10
            })
        })
        .unwrap();
    let mut parents = expecting("a");
    for parent in &mut parents {
        parent.genetics.mendelian.insert(
            "phenylketonuria".into(),
            Mendel {
                copies: 2,
                shows: true,
            },
        );
    }
    let mut store = store_of(parents);
    let mut env = Env::new("named-live-birth");
    let pops = Pops::new();
    let mut context = world(quiet(), &rules().lifecycle, &mut env, &pops);
    context.seed = seed;
    let delivery = store.deliver_named(&mut context, 1, when).unwrap();
    assert_eq!(delivery.children.len(), 1);
    let baby = get(&store, delivery.children[0]);
    assert!(baby.genetics.mendelian["phenylketonuria"].shows);
    assert!(baby.life.disability.childhood_mark);
    let boy = ck_characters::character_stream(seed, 1, "named.delivery.sex.0", when)
        .below(1000)
        .unwrap()
        < 512;
    assert_eq!(baby.sex == Sex::Male, boy);
    assert_eq!(pops.calls(), ["births a 1"]);
}

#[test]
fn named_pelvis_mark_changes_the_maternal_outcome() {
    let when = date(768, 10, 1);
    let seed = (0..100_000_u64)
        .find(|&seed| {
            let mut multiple =
                ck_characters::character_stream(seed, 1, "named.delivery.multiplicity", when);
            let mut mother =
                ck_characters::character_stream(seed, 1, "named.delivery.mother", when);
            let draw = mother.draw();
            multiple.draw() > u64::MAX / 10
                && draw > u64::MAX / 1000 * 12
                && draw < u64::MAX / 1000 * 36
        })
        .unwrap();
    let mut unmarked = store_of(expecting("a"));
    let mut marked_pair = expecting("a");
    marked_pair[0].life.pelvis_mark = true;
    let mut marked = store_of(marked_pair);
    let pops = Pops::new();
    let mut normal_env = Env::new("maternal-unmarked");
    let mut marked_env = Env::new("maternal-marked");
    let mut normal_world = world(quiet(), &rules().lifecycle, &mut normal_env, &pops);
    normal_world.seed = seed;
    let mut marked_world = world(quiet(), &rules().lifecycle, &mut marked_env, &pops);
    marked_world.seed = seed;
    unmarked.deliver_named(&mut normal_world, 1, when).unwrap();
    marked.deliver_named(&mut marked_world, 1, when).unwrap();
    assert!(unmarked.get(1).is_some());
    assert!(marked.get(1).is_none());
}

#[test]
fn named_mother_dies_once_after_the_delivery_when_her_roll_hits() {
    let when = date(768, 10, 1);
    let seed = (0..100_000_u64)
        .find(|&seed| {
            let mut multiple =
                ck_characters::character_stream(seed, 1, "named.delivery.multiplicity", when);
            let mut mother =
                ck_characters::character_stream(seed, 1, "named.delivery.mother", when);
            multiple.draw() > u64::MAX / 10 && mother.draw() < u64::MAX / 100
        })
        .unwrap();
    let mut store = store_of(expecting("a"));
    let mut env = Env::new("named-maternal-death");
    let pops = Pops::new();
    let mut context = world(quiet(), &rules().lifecycle, &mut env, &pops);
    context.seed = seed;
    store.deliver_named(&mut context, 1, when).unwrap();
    assert!(store.get(1).is_none());
    assert_eq!(
        context
            .archive
            .get(1)
            .unwrap()
            .unwrap()
            .life
            .death_cause
            .as_deref(),
        Some("childbirth")
    );
    assert_eq!(
        pops.calls()
            .iter()
            .filter(|call| call.starts_with("death "))
            .count(),
        1
    );
}

#[test]
fn a_delivery_makes_the_child_into_the_mothers_pop_with_a_drawn_name_and_clears_the_pregnancy() {
    let lifecycle = &rules().lifecycle;
    let mut store = store_of(expecting("a"));
    let pops = Pops::new();
    deliver(&mut store, lifecycle, &pops, "delivery").expect("delivery");
    let child = get(&store, 3);
    assert_eq!((child.father, child.mother), (2, 1));
    assert_eq!(child.pop, locator("a"));
    assert_eq!(child.birth, date(768, 10, 1));
    assert_eq!(child.life.pool, "irish");
    let pool = &lifecycle.pools["irish"];
    match child.sex {
        Sex::Male => assert!(pool.men.iter().any(|(name, _)| *name == child.name)),
        Sex::Female => assert!(pool.women.contains(&child.name)),
    }
    assert_eq!(get(&store, 1).children, [3]);
    assert_eq!(get(&store, 2).children, [3]);
    let mother = get(&store, 1);
    assert_eq!((mother.life.pregnant_by, mother.life.due), (None, None));
    assert_eq!(mother.life.nursing_until, Some(date(769, 10, 1)));
    // One dependent added to the mother's pop, counted as one pending birth.
    assert_eq!(pops.calls(), ["births a 1"]);
    // The same world again gives the same child.
    let mut again = store_of(expecting("a"));
    deliver(&mut again, lifecycle, &Pops::new(), "delivery-again").expect("delivery");
    assert_eq!(again, store);
}

#[test]
fn a_delivery_with_an_archived_father_and_after_the_mother_moved_pop() {
    let mut risk_free = rules().lifecycle.clone();
    risk_free.generation_death.childbirth_ppb = 0;
    let lifecycle = &risk_free;
    // The father died and is archived; the mother lives in pop `m` now.
    let mut pair = expecting("m");
    let mut father = pair.remove(1);
    father.death = Some(date(768, 5, 5));
    pair[0].spouses.clear();
    // The archived father's identifier is spent: the next one is 3.
    let mut store = store_with_next(pair, 3);
    let mut env = Env::new("archived-father");
    env.archive.append(&father).expect("archive the father");
    let pops = Pops::new();
    store
        .run_deliveries(
            &mut world(quiet(), lifecycle, &mut env, &pops),
            date(768, 10, 1),
        )
        .expect("delivery");
    let child = get(&store, 3);
    assert_eq!((child.father, child.mother), (2, 1));
    assert_eq!(child.pop, locator("m"), "the mother's current pop");
    assert_eq!(pops.calls(), ["births m 1"]);
    // An archived father is linked from the child only.
    assert_eq!(get(&store, 1).children, [3]);
}

/// Sixty mothers `100 + 2k` with a husband `101 + 2k` each (the mothers shown as `bearer` when asked to be), all due on 768-10-1.
fn many_mothers(count: u64, bearer: bool) -> CharacterStore {
    let mut all = Vec::new();
    for k in 0..count {
        let mut mother = person(100 + 2 * k, date(743, 6, 1), "a", Sex::Female);
        mother.life.pregnant_by = Some(101 + 2 * k);
        mother.life.due = Some(date(768, 10, 1));
        if bearer {
            mother.genetics.mendelian.insert(
                "twin_bearer".to_owned(),
                Mendel {
                    copies: 2,
                    shows: true,
                },
            );
        }
        all.push(mother);
        all.push(person(101 + 2 * k, date(738, 6, 1), "a", Sex::Male));
    }
    store_of(all)
}

#[test]
fn the_number_of_children_is_one_roll_with_twin_bearer_tripling_the_chances() {
    // Chances large enough for a small sample: triplets 0.1 and twins 0.3, tripled for a bearer (0.3 and 0.9, capped so t + w <= 1).
    let mut lifecycle = rules().lifecycle.clone();
    lifecycle.conception.twins_ppb = 300_000_000;
    lifecycle.conception.triplets_ppb = 100_000_000;
    lifecycle.generation_death.childbirth_ppb = 0;
    let count = |bearer: bool| {
        let mut store = many_mothers(240, bearer);
        let pops = Pops::new();
        deliver(&mut store, &lifecycle, &pops, &format!("multiple-{bearer}")).expect("deliveries");
        let mut sizes = [0_u32; 4];
        for k in 0..240 {
            sizes[get(&store, 100 + 2 * k).children.len()] += 1;
        }
        sizes
    };
    let plain = count(false);
    assert_eq!(plain.iter().sum::<u32>(), 240);
    // 0.6 singles, 0.3 twins, 0.1 triplets of 240: 144, 72, 24.
    assert!((120..=170).contains(&plain[1]), "singles {plain:?}");
    assert!((50..=95).contains(&plain[2]), "twins {plain:?}");
    assert!((10..=40).contains(&plain[3]), "triplets {plain:?}");
    let bearers = count(true);
    // t = 0.3, w = min(0.9, 0.7): no singles at all, 0.7 twins and 0.3 triplets: 168 and 72.
    assert_eq!(bearers[1], 0, "{bearers:?}");
    assert!((140..=195).contains(&bearers[2]), "{bearers:?}");
    assert!((45..=100).contains(&bearers[3]), "{bearers:?}");
}

#[test]
fn the_roll_decides_the_count_at_its_thresholds() {
    // The draw of mother 1 on purpose `delivery`: triplets when it is below t, twins when below t + w, one child otherwise.
    let lifecycle = &rules().lifecycle;
    let draw = Stream::new(7, "character:1:delivery".to_owned(), date(768, 10, 1))
        .below(1_000_000_000)
        .expect("draw");
    let children = |triplets: u32, twins: u32| {
        let mut lifecycle = lifecycle.clone();
        lifecycle.conception.triplets_ppb = triplets;
        lifecycle.conception.twins_ppb = twins;
        lifecycle.generation_death.childbirth_ppb = 0;
        let mut store = store_of(expecting("a"));
        deliver(&mut store, &lifecycle, &Pops::new(), "threshold").expect("delivery");
        get(&store, 1).children.len()
    };
    let draw = u32::try_from(draw).expect("a draw below 1e9");
    assert_eq!(children(draw + 1, 0), 3, "u < t");
    assert_eq!(children(draw, 0), 1, "u = t is not below it");
    assert_eq!(children(0, draw + 1), 2, "u < t + w");
    assert_eq!(children(0, draw), 1);
    assert_eq!(
        children(draw / 2 + 1, draw - draw / 2),
        2,
        "u >= t but u < t + w"
    );
}

#[test]
fn the_childbirth_risk_is_rolled_once_per_delivery_and_is_greater_under_16_and_over_40() {
    let mut lifecycle = rules().lifecycle.clone();
    // Twins always: one risk for the delivery, not one per child.
    lifecycle.conception.twins_ppb = 1_000_000_000;
    lifecycle.conception.triplets_ppb = 0;
    lifecycle.generation_death.childbirth_ppb = 1_000_000_000;
    let mut store = store_of(expecting("a"));
    let pops = Pops::new();
    let mut env = Env::new("risk-once");
    store
        .run_deliveries(
            &mut world(quiet(), &lifecycle, &mut env, &pops),
            date(768, 10, 1),
        )
        .expect("delivery");
    assert!(store.get(1).is_none(), "the mother died after the delivery");
    assert!(
        store.get(3).is_some() && store.get(4).is_some(),
        "both children stand"
    );
    assert_eq!(env.lines(1), ["c1 died in childbirth."], "once");
    assert_eq!(
        env.archive
            .get(1)
            .unwrap()
            .unwrap()
            .life
            .death_cause
            .as_deref(),
        Some("childbirth")
    );
    assert_eq!(pops.calls(), ["births a 2", "death a adult"]);
    // x1.5 at the extremes: a draw that is above the ordinary chance and below the raised one kills only the young mother.
    let draw = Stream::new(7, "character:1:childbirth".to_owned(), date(768, 10, 1))
        .below(1_000_000_000)
        .expect("draw");
    let base = u32::try_from(2 * draw / 3 + 2).expect("a chance");
    assert!(base <= u32::try_from(draw).unwrap() && 3 * u64::from(base) / 2 > draw);
    let dies = |born: GameTime| {
        let mut lifecycle = rules().lifecycle.clone();
        lifecycle.conception.twins_ppb = 0;
        lifecycle.conception.triplets_ppb = 0;
        lifecycle.generation_death.childbirth_ppb = base;
        let mut pair = expecting("a");
        pair[0].birth = born;
        let mut store = store_of(pair);
        deliver(&mut store, &lifecycle, &Pops::new(), "risk-age").expect("delivery");
        store.get(1).is_none()
    };
    assert!(!dies(date(743, 6, 1)), "25: the ordinary chance");
    assert!(dies(date(753, 6, 1)), "15: x1.5");
    assert!(dies(date(726, 6, 1)), "42: x1.5");
    assert!(!dies(date(728, 6, 1)), "40: the ordinary chance");
}

#[test]
fn a_pop_at_its_character_floor_still_delivers() {
    // The pop has exactly as many heads as characters: the delivery adds the child's head first.
    let lifecycle = &rules().lifecycle;
    let mut store = store_of(expecting("a"));
    let pops = Pops {
        heads: 2,
        ..Pops::new()
    };
    deliver(&mut store, lifecycle, &pops, "floor").expect("delivery");
    assert!(store.get(3).is_some());
    assert_eq!(pops.calls(), ["births a 1"]);
}

#[test]
fn a_delivery_that_is_refused_leaves_the_pregnancy_for_the_next_1st() {
    let lifecycle = &rules().lifecycle;
    let mut store = store_of(expecting("a"));
    let before = store.to_bytes().expect("encode");
    let refusing = Pops {
        refuse_births: true,
        ..Pops::new()
    };
    let mut env = Env::new("refused");
    let error = store
        .run_deliveries(
            &mut world(quiet(), lifecycle, &mut env, &refusing),
            date(768, 10, 1),
        )
        .unwrap_err();
    assert!(matches!(error, EventError::Rules(_)), "{error:?}");
    assert_eq!(store.to_bytes().expect("encode"), before);
    assert!(env.lines(1).is_empty() && env.lines(2).is_empty());
    // The next 1st: it delivers.
    let pops = Pops::new();
    store
        .run_deliveries(
            &mut world(quiet(), lifecycle, &mut env, &pops),
            date(768, 11, 1),
        )
        .expect("the next 1st");
    assert!(store.get(3).is_some());
    // A pop without room for the heads is refused too.
    let mut crowded = store_of(expecting("a"));
    let full = Pops {
        heads: 1,
        ..Pops::new()
    };
    let before = crowded.to_bytes().expect("encode");
    assert!(deliver(&mut crowded, lifecycle, &full, "crowded").is_err());
    assert_eq!(crowded.to_bytes().expect("encode"), before);
}

#[test]
fn the_refusal_of_the_second_twin_leaves_no_prefix_visible() {
    let mut lifecycle = rules().lifecycle.clone();
    lifecycle.conception.twins_ppb = 1_000_000_000;
    lifecycle.conception.triplets_ppb = 0;
    // Identifiers run out at the second child: the first would be u64::MAX - 1, the second u64::MAX, whose successor does not exist.
    let mut store = store_with_next(expecting("a"), u64::MAX - 1);
    let before = store.to_bytes().expect("encode");
    let pops = Pops::new();
    let mut env = Env::new("second-twin");
    let error = store
        .run_deliveries(
            &mut world(quiet(), &lifecycle, &mut env, &pops),
            date(768, 10, 1),
        )
        .unwrap_err();
    assert!(
        matches!(error, EventError::Rules(ck_characters::Error::Overflow)),
        "{error:?}"
    );
    assert_eq!(
        store.to_bytes().expect("encode"),
        before,
        "no id, child or link"
    );
    assert!(pops.calls().is_empty(), "no head");
    assert!(
        env.lines(1).is_empty() && env.lines(2).is_empty(),
        "no line"
    );
    let mother = get(&store, 1);
    assert_eq!(mother.life.pregnant_by, Some(2), "the pregnancy as it was");
    assert_eq!(
        mother.life.due,
        Some(date(768, 10, 1)),
        "due again on the next 1st"
    );
    assert_eq!(mother.life.nursing_until, None);
}

#[test]
fn a_failing_log_after_a_twin_delivery_leaves_both_children_committed_and_reports_it() {
    let mut lifecycle = rules().lifecycle.clone();
    lifecycle.conception.twins_ppb = 1_000_000_000;
    lifecycle.conception.triplets_ppb = 0;
    lifecycle.generation_death.childbirth_ppb = 1_000_000_000;
    let mut store = store_of(expecting("a"));
    let pops = Pops::new();
    let mut env = Env::new("flaky-log");
    let mut logs = FlakyLog {
        inner: LifeLog::open(path("flaky-log-logs")).expect("logs"),
        armed: true,
    };
    let mut world = World {
        rules: quiet(),
        personality: &rules().personality,
        genetics: &rules().genetics,
        lifecycle: &lifecycle,
        seed: 7,
        populations: &pops,
        archive: &mut env.archive,
        logs: &mut logs,
    };
    let delivery = store
        .deliver(&mut world, 1, date(768, 10, 1))
        .expect("the delivery committed");
    assert_eq!(delivery.children, [3, 4]);
    assert!(
        matches!(delivery.output, Some(EventError::Log(_))),
        "{:?}",
        delivery.output
    );
    assert!(store.get(3).is_some() && store.get(4).is_some());
    assert!(store.get(1).is_none(), "the mother's death stands too");
    assert_eq!(pops.calls(), ["births a 2", "death a adult"]);
}
