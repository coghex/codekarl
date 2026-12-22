//! Slot assignment, generated spouses, household placement and head counts.

use super::*;

#[test]
fn a_spouse_place_is_filled_by_the_subjects_spouse_and_a_lord_without_one_gets_a_generated_wife() {
    let s = go("places");
    // `spouse_of_ruler` binds to the living ruler at the slot's location: the named queen, and no new woman.
    let queen = live(&s, "Zzqueen");
    assert_eq!(queen.life.slot_key, "court_slot");
    assert!(
        s.store
            .iter()
            .all(|c| c.life.role != "spouse_of_ruler" || c.id != queen.id),
        "the named queen keeps her own life"
    );
    let ruler_places = s
        .store
        .iter()
        .filter(|c| {
            c.life.slot_key == "court_slot"
                && c.sex == Sex::Female
                && c.spouses.contains(&live(&s, "Zzking").id)
        })
        .count();
    assert_eq!(ruler_places, 1, "one place, one woman");
    // The lord is generated; his wife is generated and married to him and fills the `spouse_of_lord` place.
    let lords: Vec<_> = s.store.iter().filter(|c| c.life.role == "lord").collect();
    assert_eq!(lords.len(), 1);
    let lord = lords[0];
    assert_eq!(lord.pop, locator("court", 0));
    let wife = lord
        .spouses
        .iter()
        .filter_map(|id| s.store.get(*id))
        .find(|spouse| spouse.life.role == "spouse_of_lord")
        .expect("the lord's generated wife");
    assert_eq!(wife.life.slot_key, "lord_slot");
    assert_eq!(wife.sex, Sex::Female);
    assert!(wife.spouses.contains(&lord.id));
    // A ruler with no wife named has one by the end: generated and married, or made by his household, and bound to the place either way.
    let king2 = live(&s, "Zzking2");
    let wife2 = king2
        .spouses
        .iter()
        .filter_map(|id| s.store.get(*id))
        .find(|spouse| spouse.life.slot_key == "fort_slot")
        .expect("the ruler's wife");
    assert!(wife2.spouses.contains(&king2.id));
}

#[test]
fn the_slot_members_are_made_in_the_order_lord_first_then_the_rest_and_the_spouse_places_last() {
    let s = go("order");
    let lord = s
        .store
        .iter()
        .find(|c| c.life.role == "lord")
        .expect("a lord");
    let retainer = s
        .store
        .iter()
        .filter(|c| c.life.role == "retainer" && c.life.slot_key.is_empty())
        .map(|c| c.id)
        .collect::<Vec<_>>();
    // Members of the `lord_slot` are generated: the lord before the slot's retainer (ids grow in the order they are made).
    let lord_retainer = s
        .store
        .iter()
        .filter(|c| c.life.role == "retainer")
        .map(|c| c.id)
        .filter(|id| *id > lord.id)
        .count();
    assert!(
        lord_retainer >= 1,
        "the retainer of the lord's slot follows the lord: {retainer:?}"
    );
    // The household women and the court cleric are in the noble pop of the court, with their roles.
    let women = s
        .store
        .iter()
        .filter(|c| c.life.role == "household_woman")
        .count();
    assert_eq!(women, 2);
    let clerics: Vec<_> = s
        .store
        .iter()
        .filter(|c| c.life.role == "court_cleric")
        .collect();
    assert_eq!(clerics.len(), 1);
    assert_eq!(clerics[0].pop, locator("court", 0));
    // The community's scribes are in the church's clergy pop with their Latin.
    let scribes: Vec<_> = s.store.iter().filter(|c| c.life.role == "scribe").collect();
    assert_eq!(scribes.len(), 2);
    assert!(
        scribes
            .iter()
            .all(|c| c.pop == locator("church", 0) && c.life.languages.contains_key("latin"))
    );
}

#[test]
fn a_student_from_noble_families_is_taken_from_a_noble_pop_and_moved_to_the_school() {
    let s = go("students");
    let students: Vec<_> = s
        .store
        .iter()
        .filter(|c| c.life.slot_kind == "student")
        .collect();
    assert_eq!(students.len(), 2);
    for student in students {
        assert_eq!(student.life.slot_key, "church_slot");
        assert_eq!(student.life.slot_kind, "student");
        assert_eq!(
            student.pop,
            locator("church", 0),
            "moved to the school's clergy pop"
        );
        // It keeps its parents, as a fosterling does.
        assert_ne!(student.father, UNKNOWN);
    }
    // Every head moved into the school's clergy pop came from a noble pop: the students are of noble families, never of church or peasant ones.
    let into_school: Vec<_> = s
        .pops
        .moves
        .borrow()
        .iter()
        .filter(|(_, to)| *to == locator("church", 0))
        .cloned()
        .collect();
    assert!(!into_school.is_empty());
    for (from, _) in into_school {
        assert!(
            ["court", "fort"].contains(&from.place.as_str()) && from.slot == 0,
            "{from:?}"
        );
    }
    assert!(
        !s.pops.moves.borrow().is_empty(),
        "the students' heads moved with them"
    );
}

#[test]
fn a_pop_that_would_hold_fewer_heads_than_characters_is_raised_at_the_start_and_each_addition_is_counted()
 {
    // The court's noble pop has room for the figures only: the king's household and the slots overflow it.
    let refused = started("net-off", 1, 12, false);
    assert!(
        matches!(refused, Err(StartError::Engine(_))),
        "without the safety net a full pop refuses a character, as in play"
    );
    let s = started("net-on", 1, 12, true).expect("the start with the safety net");
    let raised: u64 = s.report.raised.iter().map(|(_, n)| n).sum();
    assert!(raised > 0, "the court's pop was raised");
    assert_eq!(
        s.report.raised,
        s.pops.raised_at_start(),
        "the report is the populations' own count"
    );
    for (pop, count) in &s.report.raised {
        assert_eq!(pop.place, "court", "only the crowded pop");
        assert!(*count > 0);
    }
    // Every pop holds at least its characters at the end, and the heads of each pop are what it had, what the net added and what moved.
    let moves = s.pops.moves.borrow();
    for (pop, _, _) in s.pops.all_pops() {
        let characters = s.store.pop_count(&pop) as u64;
        let heads = s.pops.heads(&pop).expect("a pop");
        assert!(
            heads >= characters,
            "{pop:?}: {heads} heads, {characters} characters"
        );
        let initial = pops(12).heads(&pop).expect("a pop");
        let added = s.pops.raised.borrow().get(&pop).copied().unwrap_or(0);
        let moved_in = moves.iter().filter(|(_, to)| *to == pop).count() as u64;
        let moved_out = moves.iter().filter(|(from, _)| *from == pop).count() as u64;
        assert_eq!(heads, initial + added + moved_in - moved_out, "{pop:?}");
    }
    assert!(
        s.report
            .lines()
            .iter()
            .any(|line| line.contains("raised by")),
        "the start log names each raised pop"
    );
    // In play, the refusal stands: a full pop is not raised (the default `make_room` raises nothing).
    let plain = Pops::new().pop("tiny", 0, "noble", "mumu", 1);
    assert!(!plain.make_room(&locator("tiny", 0)).expect("a pop"));
}

#[test]
fn the_ages_of_generated_slot_members_come_from_the_data_and_a_role_not_in_it_takes_other() {
    // The shipped table: a retainer is 16 to 45, a court cleric 25 to 60.
    let s = go("ages");
    let age = |c: &Character| {
        let (born, now) = (
            c.birth.date().expect("a date"),
            start_day().date().expect("a date"),
        );
        u32::from(now.year - born.year) - u32::from((now.month, now.day) < (born.month, born.day))
    };
    let retainers: Vec<_> = s
        .store
        .iter()
        .filter(|c| c.life.role == "retainer")
        .collect();
    assert_eq!(retainers.len(), 3);
    assert!(
        retainers.iter().all(|c| (16..=45).contains(&age(c))),
        "{:?}",
        retainers.iter().map(|c| age(c)).collect::<Vec<_>>()
    );
    let cleric = s
        .store
        .iter()
        .find(|c| c.life.role == "court_cleric")
        .expect("a cleric");
    assert!((25..=60).contains(&age(cleric)));
    // A table of the test's own: retainers 20 to 21, `other` 40 to 41 for every role it does not name.
    let mut custom = shipped().clone();
    custom.generator.slots.member_ages = [
        ("retainer".to_owned(), [20, 21]),
        ("other".to_owned(), [40, 41]),
    ]
    .into();
    let custom: &'static ck_economy::LifeCycle = Box::leak(Box::new(custom));
    let pops = pops(400);
    let mut env = Env::new("ages-custom");
    let mut store = CharacterStore::default();
    {
        let mut w = world(custom, &mut env, &pops, 1);
        store
            .start_768(&mut w, &data(), start_day())
            .expect("a start");
    }
    let by_role = |role: &str| -> Vec<u32> {
        store
            .iter()
            .filter(|c| c.life.role == role)
            .map(age)
            .collect()
    };
    assert!(
        by_role("retainer").iter().all(|a| (20..=21).contains(a)),
        "{:?}",
        by_role("retainer")
    );
    assert!(
        by_role("household_woman")
            .iter()
            .all(|a| (40..=41).contains(a)),
        "not in the table: other"
    );
    assert!(by_role("scribe").iter().all(|a| (40..=41).contains(a)));
    assert!(!by_role("scribe").is_empty());
}

#[test]
fn a_slot_row_places_only_its_authored_sex_and_a_craft_role_has_the_craft_at_c() {
    for seed in 1..=4 {
        let s = started("slot-sex", seed, 400, false).expect("the start");
        // Fosterlings of a male row are boys and of a female row girls, whether chosen from the existing children or generated for the place.
        let of = |slot: &str| -> Vec<Character> {
            s.store
                .iter()
                .filter(|c| c.life.slot_key == slot)
                .cloned()
                .collect()
        };
        let (boys, girls) = (of("fost_m"), of("fost_f"));
        assert_eq!(boys.len(), 3, "seed {seed}");
        assert_eq!(girls.len(), 3, "seed {seed}");
        assert!(
            boys.iter()
                .all(|c| c.sex == Sex::Male && c.life.slot_kind == "fosterling"),
            "seed {seed}"
        );
        assert!(
            girls
                .iter()
                .all(|c| c.sex == Sex::Female && c.life.slot_kind == "fosterling"),
            "seed {seed}"
        );
        // The students of the church's male row are boys.
        assert!(
            of("church_slot")
                .iter()
                .filter(|c| c.life.slot_kind == "student")
                .all(|c| c.sex == Sex::Male),
            "seed {seed}"
        );
    }
    let s = go("slot-craft");
    // A role that is a craft (`judge`, `poet`, `scribe`, `herdsman`) grants it at C (grade 1) from the start.
    for role in ["judge", "poet", "herdsman", "scribe"] {
        let members: Vec<_> = s.store.iter().filter(|c| c.life.role == role).collect();
        assert!(!members.is_empty(), "{role}");
        assert!(
            members.iter().all(|c| c.grade(role) >= 1),
            "{role} has its craft"
        );
    }
    // A role that is not a craft grants nothing: a retainer has no craft of that name.
    assert!(
        s.store
            .iter()
            .filter(|c| c.life.role == "retainer")
            .all(|c| c.grade("retainer") == 0)
    );
}

#[test]
fn the_slot_a_member_or_a_spouse_fills_is_recorded_and_a_spouse_already_placed_fills_no_second_place()
 {
    let s = go("slot-record");
    // Ordinary members carry the slot's key and their role as the kind of their place.
    for retainer in s.store.iter().filter(|c| c.life.role == "retainer") {
        assert!(
            ["court_slot", "lord_slot"].contains(&retainer.life.slot_key.as_str()),
            "{:?}",
            retainer.life.slot_key
        );
        assert_eq!(retainer.life.slot_kind, "retainer");
    }
    let lord = s
        .store
        .iter()
        .find(|c| c.life.role == "lord")
        .expect("a lord");
    assert_eq!(
        (lord.life.slot_key.as_str(), lord.life.slot_kind.as_str()),
        ("lord_slot", "lord")
    );
    // The named queen fills `court_slot`'s spouse place, with its role as the kind.
    let queen = live(&s, "Zzqueen");
    assert_eq!(
        (queen.life.slot_key.as_str(), queen.life.slot_kind.as_str()),
        ("court_slot", "spouse_of_ruler")
    );
    // The generated wife of the lord, and a spouse place of the same ruler in another slot: she already fills one, so it stays unfilled.
    let wife = lord
        .spouses
        .iter()
        .filter_map(|id| s.store.get(*id))
        .find(|c| c.life.role == "spouse_of_lord")
        .expect("the lord's wife");
    assert_eq!(
        (wife.life.slot_key.as_str(), wife.life.slot_kind.as_str()),
        ("lord_slot", "spouse_of_lord")
    );
    assert!(
        s.report
            .warnings
            .iter()
            .any(|w| w.contains("spouse_again")
                && w.contains("already fills a place of `court_slot`")),
        "{:?}",
        s.report.warnings
    );
    assert_eq!(
        queen.life.slot_key, "court_slot",
        "she stays where she was placed"
    );
}

fn age_at_start(c: &Character) -> u32 {
    let (born, now) = (
        c.birth.date().expect("a date"),
        start_day().date().expect("a date"),
    );
    u32::from(now.year - born.year) - u32::from((now.month, now.day) < (born.month, born.day))
}

/// No man of the data marries of his own accord: the household draws no wife, and a spouse place is the only way he gets one.
fn unwed(edit: impl FnOnce(&mut ck_economy::LifeCycle)) -> &'static ck_economy::LifeCycle {
    custom(|l| {
        l.marriage.wish.men = vec![(14, 0), (90, 0)];
        l.marriage.wish.women = vec![(12, 0), (60, 0)];
        edit(l);
    })
}

#[test]
fn a_spouse_place_always_gets_a_living_marriageable_wife_in_the_stated_window() {
    // A ruler of 78: no fertile age lies within his free gap, so the fertility limit is dropped and her age is in `[max(M, A - G), A + G]`.
    let old = vec![Fig {
        name: "Zzold",
        house: "ui_o",
        office: "ruler",
        ..fig("old", "fort", "noble", "m", 690)
    }];
    let lifecycle = unwed(|_| {});
    let (gap, minimum) = (
        lifecycle.marriage.score.age_gap_free,
        lifecycle.marriageable["christianity"].f,
    );
    for seed in 1..=6 {
        let s = started_with(
            "tier1",
            seed,
            400,
            false,
            &data_of(&old, &[], FORT_SLOT),
            (lifecycle, &support::rules().events),
        )
        .expect("the start");
        let ruler = live(&s, "Zzold");
        let wife = ruler
            .spouses
            .iter()
            .filter_map(|id| s.store.get(*id))
            .find(|c| c.life.slot_key == "fort_slot")
            .expect("a living wife");
        assert_eq!(
            (wife.life.slot_kind.as_str(), wife.sex),
            ("spouse_of_ruler", Sex::Female)
        );
        let age = age_at_start(wife);
        assert!(
            age >= minimum && (age >= 78 - gap) && age <= 78 + gap,
            "seed {seed}: age {age}, gap {gap}, minimum {minimum}"
        );
        assert!(wife.spouses.contains(&ruler.id));
    }
    // A ruler of 14, a free gap of 1 and a marriageable minimum of 16: the window `[max(16, 13), 15]` is empty, so she is the minimum, 16.
    let boy = vec![Fig {
        name: "Zzboy",
        house: "ui_o",
        office: "ruler",
        ..fig("boy", "fort", "noble", "m", 754)
    }];
    let lifecycle = unwed(|l| {
        l.marriage.score.age_gap_free = 1;
        l.marriageable
            .get_mut("christianity")
            .expect("christianity")
            .f = 16;
    });
    for seed in 1..=4 {
        let s = started_with(
            "tier2",
            seed,
            400,
            false,
            &data_of(&boy, &[], FORT_SLOT),
            (lifecycle, &support::rules().events),
        )
        .expect("the start");
        let ruler = live(&s, "Zzboy");
        assert_eq!(age_at_start(&ruler), 14);
        let wife = ruler
            .spouses
            .iter()
            .filter_map(|id| s.store.get(*id))
            .find(|c| c.life.slot_key == "fort_slot")
            .expect("a living wife");
        assert_eq!(
            age_at_start(wife),
            16,
            "seed {seed}: the youngest marriageable candidate"
        );
    }
}

#[test]
fn at_a_noble_seat_with_no_peasants_a_generated_lord_his_wife_and_an_authored_figures_household_stay_in_the_noble_pop()
 {
    let slots = r#"
[[slot]]
key = "crag_lord"
location = "crag"
[[slot.member]]
role = "lord"
count = 1
pop = "noble"
sex = "m"
[[slot.member]]
role = "spouse_of_lord"
count = 1
pop = "noble"
sex = "f"
"#;
    // An authored figure at the seat, with no wife named: his household generates a spouse and children (every month a conception).
    let figures = vec![Fig {
        name: "Zzcraggan",
        house: "ui_c",
        ..fig("craggan", "crag", "noble", "m", 745)
    }];
    let lifecycle = certain(|l| {
        for ages in l.marriageable.values_mut() {
            ages.m = 14;
            ages.f = 14;
        }
    });
    let pops = pops(400);
    pops.net.set(true);
    let mut env = Env::new("lord-wife");
    let mut store = CharacterStore::default();
    {
        let mut w = support::world_with(&support::rules().events, lifecycle, &mut env, &pops, 1);
        store
            .start_768(&mut w, &data_of(&figures, &[], slots), start_day())
            .expect("the start");
    }
    // The step-5 generated lord and his generated wife, who fills the spouse slot, are both in the seat's noble pop.
    let lord = store
        .iter()
        .find(|c| c.life.role == "lord")
        .expect("a lord")
        .clone();
    assert_eq!(lord.pop, locator("crag", 0));
    let wife = lord
        .spouses
        .iter()
        .filter_map(|id| store.get(*id))
        .find(|c| c.life.role == "spouse_of_lord")
        .expect("his wife");
    assert_eq!(
        (wife.life.slot_key.as_str(), wife.life.slot_kind.as_str()),
        ("crag_lord", "spouse_of_lord")
    );
    assert_eq!(
        wife.pop,
        locator("crag", 0),
        "she lives where the slot puts her, with her husband"
    );
    assert!(wife.spouses.contains(&lord.id));
    // The authored figure's generated spouse and children live in his noble pop too.
    let craggan = live_in(&store, "Zzcraggan");
    // Her fate is the household's (with a conception every month she may die at a delivery): live or archived, her pop is his.
    let spouse = craggan
        .spouses
        .iter()
        .map(|id| support::record_in(&store, &env.archive, *id))
        .next()
        .expect("a generated spouse");
    assert_eq!(
        spouse.pop, craggan.pop,
        "his generated spouse is in his noble pop"
    );
    assert!(!craggan.children.is_empty(), "the household has children");
    for child in craggan.children.iter().filter_map(|id| store.get(*id)) {
        assert_eq!(child.pop, craggan.pop, "his children stay in his noble pop");
    }
    assert_eq!(craggan.pop, locator("crag", 0));
    assert!(
        pops.moves.borrow().is_empty(),
        "no head moved: nobody was sent elsewhere"
    );
}

#[test]
fn a_spouse_a_slot_names_is_made_in_her_husbands_pop_even_where_his_relatives_live_elsewhere() {
    // A ruler in the clergy pop of `hermit` (a monastic place: its generated relatives live at the nearest peasant pop, `farm`), and the slot
    // that names his wife in the same pop. The household generates her in step 4 and step 5 binds her to the slot: she lives with him, and
    // her husband's own (generated) parents are at the farm.
    let slots = r#"
[[slot]]
key = "hermit_seat"
location = "hermit"
[[slot.member]]
role = "spouse_of_ruler"
count = 1
pop = "clergy"
sex = "f"
"#;
    let ruler = vec![Fig {
        name: "Zzabbot",
        house: "ui_a",
        office: "ruler",
        ..fig("abbot", "hermit", "clergy", "m", 738)
    }];
    let lifecycle = certain(|l| {
        l.generation_death.childbirth_ppb = 0;
        l.conception.monthly_ppb = 0;
    });
    for seed in 1..=6 {
        let s = started_with(
            "monastic-wife",
            seed,
            400,
            true,
            &data_of(&ruler, &[], slots),
            (lifecycle, &support::rules().events),
        )
        .expect("the start");
        let ruler = live(&s, "Zzabbot");
        let wife = ruler
            .spouses
            .iter()
            .find_map(|id| s.store.get(*id))
            .unwrap_or_else(|| panic!("seed {seed}: no living wife"));
        assert!(wife.life.household_complete, "seed {seed}: made in step 4");
        assert_eq!(
            (
                wife.life.slot_key.as_str(),
                wife.life.slot_kind.as_str(),
                wife.sex
            ),
            ("hermit_seat", "spouse_of_ruler", Sex::Female)
        );
        assert_eq!(ruler.pop, locator("hermit", 0));
        assert_eq!(
            wife.pop, ruler.pop,
            "seed {seed}: she lives with her husband"
        );
        // Her head is charged where she lives: the pop holds the two of them (and the net raised it for the people it holds).
        assert!(s.store.pop_count(&locator("hermit", 0)) >= 2);
        // The ordinary relative destination holds for the rest of the household: the ruler's parents are at the farm.
        let parents: Vec<_> = [ruler.father, ruler.mother]
            .into_iter()
            .filter_map(|id| s.store.get(id))
            .collect();
        assert!(
            parents.iter().all(|p| p.pop == locator("farm", 0)),
            "seed {seed}"
        );
    }
}
