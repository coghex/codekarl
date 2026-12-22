//! Household completion, marriages, conceptions and nursing.

use super::*;

/// A man and his wife and their named child, all of one house in one pop, for the household cases.
fn couple() -> CharacterStore {
    let mut husband = aged(1, Sex::Male, 50, "tara", 0, "uí_néill");
    husband.birth = date(718, 5, 5);
    let mut wife = aged(2, Sex::Female, 45, "tara", 0, "uí_néill");
    wife.birth = date(723, 3, 3);
    let mut child = aged(3, Sex::Male, 18, "tara", 0, "uí_néill");
    child.birth = date(750, 6, 1);
    (husband.spouses, wife.spouses) = (vec![2], vec![1]);
    (husband.children, wife.children) = (vec![3], vec![3]);
    (child.father, child.mother) = (1, 2);
    store_of(vec![husband, wife, child])
}

#[test]
fn a_household_gets_its_parents_a_named_spouse_and_children_around_the_named_child_once() {
    let pops = Pops::new().pop("tara", 0, "noble", "ulaid", 1_000_000);
    let mut env = Env::new("household");
    let mut store = couple();
    let out = store
        .complete_household(&mut world(shipped(), &mut env, &pops, 6), 1, today())
        .expect("completed");
    assert!(out.completed && out.output.is_none());
    assert_eq!((out.spouse, out.spouse_generated), (Some(2), false));
    // The parents of both, generated into the house, conditioned on their births.
    for id in [1, 2] {
        let c = store.get(id).expect("live");
        assert_ne!((c.father, c.mother), (UNKNOWN, UNKNOWN), "{id}");
        for parent in [c.father, c.mother] {
            let p = record(&store, &env, parent);
            assert_eq!(p.life.house, "uí_néill");
            assert!(p.children.contains(&id));
            assert!(out.parents.contains(&parent));
        }
    }
    // The wedding: the first day both are marriageable (he at 14 in 732, she at 12 in 735).
    assert_eq!(out.wedding, Some(date(735, 3, 3)));
    assert!(!out.children.is_empty(), "thirty-three years of marriage");
    let nursing = shipped().conception.nursing_months;
    let named = (
        months_before(date(750, 6, 1), 9),
        first_after(date(750, 6, 1), nursing),
    );
    let mut births = Vec::new();
    for id in &out.children {
        let c = store.get(*id).expect("live");
        assert_eq!((c.father, c.mother), (1, 2));
        assert!(
            c.birth >= first_after(date(735, 3, 3), 9),
            "none conceived before the wedding"
        );
        assert!(c.birth <= today());
        // No generated interval (conception, birth, nursing) overlaps the named child's window.
        let (from, to) = (months_before(c.birth, 9), first_after(c.birth, nursing));
        assert!(from >= named.1 || to <= named.0, "{:?} overlaps", c.birth);
        assert_eq!(c.life.house, "uí_néill");
        births.push(c.birth);
    }
    assert!(births.windows(2).all(|pair| pair[0] <= pair[1]));
    for id in [1, 2] {
        assert!(store.get(id).expect("live").life.household_complete);
    }
    assert_whole(&store, &env, &pops);
    // A second completion, for either spouse, does nothing.
    let done = store.clone();
    for id in [1, 2] {
        let again = store
            .complete_household(&mut world(shipped(), &mut env, &pops, 6), id, today())
            .expect("nothing to do");
        assert!(!again.completed && again.children.is_empty() && again.created.is_empty());
        assert_eq!(store, done);
    }
}

#[test]
fn a_man_whose_fourteenth_birthday_is_in_july_marries_no_earlier_than_that_birthday() {
    let pops = Pops::new().pop("tara", 0, "noble", "ulaid", 1_000_000);
    let mut env = Env::new("july");
    let mut data: LifeCycle = shipped().clone();
    data.marriage.wish.men = vec![(12, PPB)];
    data.marriage.wish.women = vec![(12, PPB)];
    let mut man = aged(1, Sex::Male, 28, "tara", 0, "uí_néill");
    man.birth = date(740, 7, 15);
    let mut store = store_of(vec![man]);
    let out = store
        .complete_household(&mut world(&data, &mut env, &pops, 6), 1, today())
        .expect("completed");
    // Certain in the first year: not 1 January 754 but the birthday, 15 July.
    assert_eq!(out.wedding, Some(date(754, 7, 15)));
    assert!(out.spouse_generated);
    let wife_id = out.spouse.expect("a wife");
    let (husband, wife) = (
        store.get(1).expect("live"),
        store.get(wife_id).expect("live"),
    );
    assert_eq!(
        (&husband.spouses, &wife.spouses),
        (&vec![wife_id], &vec![1])
    );
    assert_eq!(wife.sex, Sex::Female);
    assert_eq!(
        wife.life.house, "uí_néill",
        "the wife takes her husband's house"
    );
    assert!(age_on(wife, date(754, 7, 15)) >= 12);
    // The `marriage` happening is dated as the wedding.
    let lines = env.logs.read(1).expect("log");
    assert!(
        lines.iter().any(|line| line.date == date(754, 7, 15)),
        "{lines:?}"
    );
    assert_whole(&store, &env, &pops);
    // With no wish at all there is no marriage and no children, but the parents are made and the household is complete.
    let mut never: LifeCycle = shipped().clone();
    never.marriage.wish.men = vec![(12, 0)];
    never.marriage.wish.women = vec![(12, 0)];
    let mut lone = aged(1, Sex::Male, 28, "tara", 0, "uí_néill");
    lone.birth = date(740, 7, 15);
    let mut store = store_of(vec![lone]);
    let out = store
        .complete_household(&mut world(&never, &mut env, &pops, 6), 1, today())
        .expect("completed");
    assert_eq!(
        (out.spouse, out.wedding, out.children.len()),
        (None, None, 0)
    );
    assert_eq!(out.parents.len(), 2);
    assert!(store.get(1).expect("live").life.household_complete);
}

/// The life-cycle data with every month a conception (the curves at 1, the factors at 1), so that a month is skipped only by a rule.
fn fertile() -> LifeCycle {
    let mut data: LifeCycle = shipped().clone();
    data.conception.monthly_ppb = u32::try_from(PPB).expect("a probability");
    data.conception.women = vec![(15, PPB), (60, PPB)];
    data.conception.men = vec![(15, PPB), (90, PPB)];
    data.conception.church_abstinence_ppb = PPB;
    data.conception.twins_ppb = 0;
    data.conception.triplets_ppb = 0;
    data.relations.mode_factor = [PPB; 3];
    // These cases are about the rules of slice 7's households: every child lives to be counted.
    data.generator.relatives.survive_by_death_curve = false;
    data
}

/// A young couple, wed on 1 January 764 (both marriageable then), with a fecundity that makes every chance 1.
fn young_couple(named_birth: Option<GameTime>) -> CharacterStore {
    let mut husband = aged(1, Sex::Male, 18, "tara", 0, "uí_néill");
    husband.birth = date(750, 1, 1);
    let mut wife = aged(2, Sex::Female, 16, "tara", 0, "uí_néill");
    wife.birth = date(752, 1, 1);
    for c in [&mut husband, &mut wife] {
        c.genetics.value[8] = 30_000;
    }
    (husband.spouses, wife.spouses) = (vec![2], vec![1]);
    let mut people = vec![];
    if let Some(born) = named_birth {
        let mut child = aged(3, Sex::Female, 1, "tara", 0, "uí_néill");
        child.birth = born;
        (child.father, child.mother) = (1, 2);
        (husband.children, wife.children) = (vec![3], vec![3]);
        people.push(child);
    }
    people.push(husband);
    people.push(wife);
    store_of(people)
}

#[test]
fn a_conception_whose_interval_would_overlap_a_named_births_window_is_skipped() {
    let pops = Pops::new().pop("tara", 0, "noble", "ulaid", 1_000_000);
    let data = fertile();
    let run = |named: Option<GameTime>, tag: &str| {
        let mut env = Env::new(tag);
        let mut store = young_couple(named);
        // Their parents are unknown to the loader here, so the household generates them too: ids are above the people's.
        let out = store
            .complete_household(&mut world(&data, &mut env, &pops, 6), 1, date(768, 10, 9))
            .expect("completed");
        let births: Vec<GameTime> = out
            .children
            .iter()
            .map(|id| store.get(*id).expect("live").birth)
            .collect();
        (births, out.wedding, out.pregnant)
    };
    let (baseline, wedding, _) = run(None, "baseline");
    assert_eq!(wedding, Some(date(764, 1, 1)));
    assert!(baseline.len() >= 3, "{baseline:?}");
    // Every month conceives, so one child every 21 months (nine to the birth, twelve of nursing).
    assert_eq!(baseline[0], date(764, 10, 1));
    assert_eq!(baseline[1], date(766, 7, 1));
    // A named child whose conception falls in the nursing of the second generated child: the birth of that child is before the window,
    // but its nursing would run into the named conception.
    let named = first_after(baseline[1], 15);
    let nursing = shipped().conception.nursing_months;
    let (window_from, window_to) = (months_before(named, 9), first_after(named, nursing));
    assert!(baseline[1] < window_from && first_after(baseline[1], nursing) >= window_from);
    let (births, _, _) = run(Some(named), "named");
    assert!(
        !births.contains(&baseline[1]),
        "{births:?}: the month was skipped"
    );
    for birth in &births {
        let (from, to) = (months_before(*birth, 9), first_after(*birth, nursing));
        assert!(
            from > window_to || to < window_from,
            "{birth:?} overlaps {window_from:?}..{window_to:?}"
        );
    }
    // What comes before the window is as it was, and nothing after it fits in what is left of the years: the window and its nursing span
    // twenty-one months, as long as the cycle itself.
    assert_eq!(births, [baseline[0]]);
    // A named child early in the marriage: the generated conceptions that would overlap its window are skipped, and the first
    // that does not (after its nursing) is conceived, so the generated births all come after the window.
    let early = date(765, 4, 1);
    let (births, _, pregnant) = run(Some(early), "early");
    let (from, to) = (months_before(early, 9), first_after(early, nursing));
    // The named window runs from 1 July 764 to 1 April 766, an interval that ends on the day its nursing does: a conception on that day
    // is allowed (5a), so the first child is conceived on 1 April 766 and born on 1 January 767, and the next on 1 January 768, born on
    // 1 October 768, before today.
    assert_eq!(births, [date(767, 1, 1), date(768, 10, 1)]);
    assert_eq!(pregnant, None);
    assert!(births.iter().all(|birth| months_before(*birth, 9) >= to));
    assert!(!births.contains(&baseline[0]) && from < baseline[0]);
}

#[test]
fn a_conception_after_the_last_birth_that_is_not_yet_due_leaves_the_mother_pregnant() {
    let pops = Pops::new().pop("tara", 0, "noble", "ulaid", 1_000_000);
    let data = fertile();
    let mut env = Env::new("pregnant");
    let mut store = young_couple(None);
    // Conceptions in 764-01, 765-10, 767-07: the last is due on 768-04, after 767-10-09.
    let day = date(767, 10, 9);
    let out = store
        .complete_household(&mut world(&data, &mut env, &pops, 6), 1, day)
        .expect("completed");
    assert_eq!(out.pregnant, Some(2));
    let wife = store.get(2).expect("live");
    assert_eq!(
        (wife.life.pregnant_by, wife.life.due),
        (Some(1), Some(date(768, 4, 1)))
    );
    assert_eq!(out.children.len(), 2);
    assert_whole(&store, &env, &pops);
}

#[test]
fn a_household_is_one_transaction_and_a_full_pop_leaves_nothing() {
    let data = fertile();
    // Room for the couple and one more head: the first generated child fits, the second does not.
    let pops = Pops::new().pop("tara", 0, "noble", "ulaid", 4);
    let mut env = Env::new("tight");
    let base = young_couple(None);
    let mut store = base.clone();
    let error = store
        .complete_household(&mut world(&data, &mut env, &pops, 6), 1, date(768, 10, 9))
        .unwrap_err();
    assert!(
        matches!(error, EventError::Rules(Error::PopFull)),
        "{error:?}"
    );
    assert_eq!(store, base);
    assert!(env.archived_ids().is_empty());
    assert!(!store.get(1).expect("live").life.household_complete);
}

#[test]
fn the_same_household_is_the_same_whenever_it_is_completed() {
    let pops = Pops::new().pop("tara", 0, "noble", "ulaid", 1_000_000);
    let make = |tag: &str| {
        let mut env = Env::new(tag);
        let mut store = couple();
        let out = store
            .complete_household(&mut world(shipped(), &mut env, &pops, 6), 1, today())
            .expect("completed");
        (
            ck_sim::Canonical::to_bytes(&store).expect("encode"),
            out.children,
            env.archived_ids(),
        )
    };
    assert_eq!(make("a"), make("b"));
}

#[test]
fn generate_request_builds_the_default_request() {
    let asked = GenerateRequest::new(
        locator("tara", 0),
        Sex::Male,
        Birth::On(date(750, 1, 1)),
        "k",
        today(),
    );
    assert_eq!(
        (asked.father, asked.mother, asked.house.as_str()),
        (UNKNOWN, UNKNOWN, "")
    );
}

#[test]
fn nursing_a_household_began_survives_the_hand_over_to_play() {
    let pops = Pops::new().pop("tara", 0, "noble", "ulaid", 1_000_000);
    let data = fertile();
    let mut env = Env::new("nursing");
    let mut store = young_couple(None);
    let mut w = world(&data, &mut env, &pops, 6);
    let outcome = store
        .complete_household(&mut w, 1, date(764, 10, 9))
        .expect("completed");
    assert_eq!(outcome.children.len(), 1);
    assert_eq!(
        store.get(outcome.children[0]).expect("live").birth,
        date(764, 10, 1)
    );
    assert_eq!(
        store.get(2).expect("live").life.nursing_until,
        Some(date(765, 10, 1))
    );
    // The real monthly path: no conception in the month after the birth, though the chances are all 1; one on the day the nursing ends.
    store
        .run_conceptions(&mut w, date(764, 11, 1))
        .expect("a month");
    assert_eq!(
        store.get(2).expect("live").life.pregnant_by,
        None,
        "still nursing until October 765"
    );
    store
        .run_conceptions(&mut w, date(765, 10, 1))
        .expect("a month");
    assert_eq!(store.get(2).expect("live").life.pregnant_by, Some(1));
}

#[test]
fn a_named_births_window_ends_on_its_nursing_deadline_and_a_conception_that_day_is_allowed() {
    let pops = Pops::new().pop("tara", 0, "noble", "ulaid", 1_000_000);
    let data = fertile();
    let mut env = Env::new("deadline");
    let mut store = young_couple(Some(date(765, 4, 1)));
    let outcome = store
        .complete_household(&mut world(&data, &mut env, &pops, 6), 1, date(767, 3, 1))
        .expect("completed");
    assert_eq!(
        store.get(outcome.children[0]).expect("live").birth,
        date(767, 1, 1),
        "April 766 was the first eligible conception, on the named child's nursing deadline"
    );
}

#[test]
fn a_mothers_named_birth_by_another_father_reserves_her_window() {
    let pops = Pops::new().pop("tara", 0, "noble", "ulaid", 1_000_000);
    let data = fertile();
    let mut env = Env::new("other-father");
    let baseline = young_couple(Some(date(765, 4, 1)));
    let mut records: Vec<_> = baseline.iter().cloned().collect();
    records
        .iter_mut()
        .find(|c| c.id == 1)
        .expect("husband")
        .children
        .clear();
    records
        .iter_mut()
        .find(|c| c.id == 3)
        .expect("child")
        .father = 4;
    let mut other = aged(4, Sex::Male, 42, "tara", 0, "other");
    other.children.push(3);
    records.push(other);
    let mut store = store_of(records);
    let outcome = store
        .complete_household(&mut world(&data, &mut env, &pops, 6), 1, date(765, 4, 2))
        .expect("completed");
    assert!(
        outcome.children.is_empty(),
        "her named pregnancy reserves July 764 onward"
    );
}

#[test]
fn a_reused_couple_must_live_where_a_child_may_come_from() {
    let pops = pops();
    let mut env = Env::new("couple-reach");
    // The only couple of the house is 200 km away; its one member in reach is at Emain.
    let mut husband = aged(1, Sex::Male, 35, "far", 0, "same-house");
    let mut wife = aged(2, Sex::Female, 35, "far", 0, "same-house");
    husband.spouses = vec![2];
    wife.spouses = vec![1];
    let near = aged(3, Sex::Male, 50, "emain", 0, "same-house");
    let mut store = store_of(vec![husband, wife, near]);
    let out = fill(
        &mut store,
        &mut env,
        &pops,
        &slot("f", "fosterling", "court", 1),
    )
    .expect("filled");
    let child = store.get(out.placed[0]).expect("live");
    let father = record(&store, &env, child.father);
    assert_ne!(father.id, 1, "not the couple outside the reach");
    assert_eq!(
        father.pop,
        locator("emain", 0),
        "a generated couple in the qualifying pop"
    );
}

#[test]
fn a_reused_couple_must_have_been_of_age_to_be_the_parents() {
    use ck_characters::generator::SlotAges;
    let pops = pops();
    let mut env = Env::new("chronology");
    // A man of fourteen, married to a woman of forty-two, in a house within reach: he was born three years after a child of seventeen.
    let mut husband = aged(1, Sex::Male, 14, "emain", 0, "h");
    let mut wife = aged(2, Sex::Female, 42, "emain", 0, "h");
    husband.spouses = vec![2];
    wife.spouses = vec![1];
    let mut store = store_of(vec![husband, wife]);
    let mut asked = slot("c", "fosterling", "court", 1);
    asked.ages = Some(SlotAges {
        male: [17, 17],
        female: [17, 17],
    });
    let out = fill(&mut store, &mut env, &pops, &asked).expect("filled");
    let child = store.get(out.placed[0]).expect("live");
    let father = record(&store, &env, child.father);
    assert_ne!(father.id, 1, "he was not yet born");
    assert!(father.birth < child.birth);
    assert_whole(&store, &env, &pops);
}

#[test]
fn completing_a_completed_household_needs_no_write_access_to_the_archive() {
    use ck_characters::ArchiveSink;
    let pops = Pops::new().pop("tara", 0, "noble", "ulaid", 1_000_000);
    let mut env = Env::new("readonly");
    let mut store = couple();
    store
        .complete_household(&mut world(shipped(), &mut env, &pops, 6), 1, today())
        .expect("completed");
    // The archive can be read and not written, as a save on a read-only volume is.
    let path = env.archive_path().to_owned();
    let mut permissions = std::fs::metadata(&path).expect("file").permissions();
    permissions.set_readonly(true);
    std::fs::set_permissions(&path, permissions).expect("read only");
    let done = store.clone();
    let again = store
        .complete_household(&mut world(shipped(), &mut env, &pops, 6), 2, today())
        .expect("nothing to do, nothing to write");
    assert!(!again.completed);
    assert_eq!(store, done);
    // An empty batch is a no-op on such an archive.
    env.archive.append_all(&[]).expect("an empty batch");
    let mut permissions = std::fs::metadata(&path).expect("file").permissions();
    #[expect(
        clippy::permissions_set_readonly_false,
        reason = "a temporary file of a test, made writable again to be removed"
    )]
    permissions.set_readonly(false);
    std::fs::set_permissions(&path, permissions).expect("writable");
}

#[test]
fn a_successful_household_wish_keeps_a_marriageable_spouse_when_the_preferred_age_window_is_empty()
{
    let pops = Pops::new().pop("tara", 0, "noble", "ulaid", 1_000_000);
    let mut data: LifeCycle = shipped().clone();
    // A certain wish at 65: the free gap puts the youngest candidate at 55, beyond the end of the fertile curve of women (51), so the
    // preferred window is empty on 1 January and on the birthday alike.
    data.marriage.wish.men = vec![(64, 0), (65, PPB)];
    let mut env = Env::new("old-groom");
    let mut man = aged(1, Sex::Male, 65, "tara", 0, "uí_néill");
    man.birth = date(703, 1, 1);
    let mut store = store_of(vec![man]);
    let out = store
        .complete_household(&mut world(&data, &mut env, &pops, 6), 1, date(768, 1, 2))
        .expect("completed");
    assert!(out.spouse_generated, "{out:?}");
    assert_eq!(out.wedding, Some(date(768, 1, 1)));
    let wife = store.get(out.spouse.expect("a wife")).expect("live");
    assert!(age_on(wife, date(768, 1, 1)) >= 12, "marriageable");
    assert_whole(&store, &env, &pops);
}

#[test]
fn ck467_opening_day_conception_uses_start_seed_with_different_play_seeds() {
    let day = date(764, 1, 1);
    let data = fertile();
    let make = |play_seed, tag| {
        let pops = Pops::new().pop("tara", 0, "noble", "ulaid", 1_000_000);
        let mut env = Env::new(tag);
        let mut store = young_couple(None);
        store.set_play_seed(768, play_seed, day);
        let out = store
            .complete_household(&mut world(&data, &mut env, &pops, 768), 1, day)
            .unwrap();
        let wife = store.get(2).unwrap();
        (out.pregnant, wife.life.pregnant_by, wife.life.due)
    };
    let a = make(100, "ck467-a");
    let b = make(200, "ck467-b");
    assert_eq!(a, (Some(2), Some(1), Some(date(764, 10, 1))));
    assert_eq!(a, b);
}
