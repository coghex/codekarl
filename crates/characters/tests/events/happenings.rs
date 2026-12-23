//! Birth, marriage, death, deeds, precedence and birthday happenings.

use super::*;

// --- Life events that emit happenings ---------------------------------------------------------------------------------

fn new_child(place: &str) -> NewCharacter {
    NewCharacter {
        name: "kid".into(),
        sex: Sex::Female,
        birth: date(768, 2, 2),
        pop: locator(place),
        house: String::new(),
    }
}

#[test]
fn a_new_child_emits_child_born_to_each_live_parent_only() {
    let father = man(1, "a");
    let mother = person(2, date(745, 1, 1), "a", Sex::Female);
    let mut store = store_of(vec![father, mother]);
    let mut env = Env::new("born");
    let archive_for_lineage = Archive::open(path("born-lineage")).expect("archive");
    let lineage = Lineage {
        father: 1,
        mother: 2,
        archive: &archive_for_lineage,
    };
    let child = store
        .create_child_with_events(
            &mut world(shipped(), &mut env, &POPS),
            &context(date(768, 2, 2)),
            new_child("a"),
            &irish(),
            &lineage,
        )
        .expect("child");
    assert_eq!(child, 3);
    for parent in [1, 2] {
        assert!(
            env.lines(parent)
                .contains(&format!("A child was born to c{parent}.")),
            "{:?}",
            env.lines(parent)
        );
    }
    assert!(env.lines(child).is_empty(), "the child is not a recipient");
    // An unknown parent is not a recipient: only the mother's line is added.
    let lineage = Lineage {
        father: UNKNOWN,
        mother: 2,
        archive: &archive_for_lineage,
    };
    store
        .create_child_with_events(
            &mut world(shipped(), &mut env, &POPS),
            &context(date(768, 2, 3)),
            new_child("a"),
            &irish(),
            &lineage,
        )
        .expect("child");
    assert_eq!(env.lines(1).len(), 1);
    assert_eq!(env.lines(2).len(), 2);
}

#[test]
fn a_death_emits_death_in_family_to_its_live_family() {
    let mut father = man(1, "a");
    father.children = vec![3];
    let mut mother = person(2, date(745, 1, 1), "a", Sex::Female);
    mother.children = vec![3];
    mother.spouses = vec![1];
    father.spouses = vec![2];
    let mut dead_child = person(3, date(765, 1, 1), "a", Sex::Female);
    dead_child.father = 1;
    dead_child.mother = 2;
    let stranger = man(4, "a");
    let mut store = store_of(vec![father, mother, dead_child, stranger]);
    let mut env = Env::new("bereave");
    store
        .die_with_events(
            &mut world(shipped(), &mut env, &POPS),
            3,
            date(768, 6, 6),
            "plague",
        )
        .expect("death");
    assert!(store.get(3).is_none());
    assert_eq!(
        env.archive
            .get(3)
            .expect("archive")
            .expect("archived")
            .life
            .death_cause
            .as_deref(),
        Some("plague")
    );
    for relative in [1, 2] {
        assert!(
            env.lines(relative)
                .contains(&format!("c{relative} mourned a death in the family."))
        );
        assert_eq!(get(&store, relative).personality.stress, 25_000);
    }
    assert!(env.lines(4).is_empty(), "a stranger is not family");
    assert!(env.lines(3).is_empty(), "nor is the dead");
}

/// Half the deaths in a family are answered by `withdrew`.
fn withdrew_rules() -> EventRules {
    only_events(
        r#"
[[event]]
id = "withdrew"
trigger = "happening:death_in_family"
chance = 0.5
effects = []
text = "{name} withdrew."
"#,
    )
}

#[test]
fn two_deaths_in_a_family_at_one_tick_each_have_rolls_of_their_own() {
    let rules = withdrew_rules();
    let mut lifecycle = ck_rules().lifecycle.clone();
    lifecycle.epithets = vec![Epithet {
        key: "bereft".into(),
        shown: "the Bereft".into(),
        importance: 1,
        scope: EpithetScope::Universal,
        trigger: EpithetTrigger::Happening("death_in_family".into()),
        when: Conditions::default(),
        chance_ppb: PPB / 2,
    }];
    // Father `f` loses his children `100 + f` and `200 + f` in the order given. For each father: whether he withdrew at the death of
    // each child, and whether he was bereft after the first death and after the second.
    let bury = |order: [usize; 2], tag: &str| {
        let children = |father: u64| [100 + father, 200 + father];
        let mut people = Vec::new();
        for id in 1..=64 {
            let mut father = man(id, "a");
            father.children = children(id).to_vec();
            people.push(father);
            for child in children(id) {
                let mut child = person(child, date(765, 1, 1), "a", Sex::Female);
                child.father = id;
                people.push(child);
            }
        }
        let mut store = store_of(people);
        let mut env = Env::new(tag);
        let (mut withdrew, mut bereft) = (vec![[false; 2]; 64], vec![[false; 2]; 64]);
        for (index, id) in (1..=64).enumerate() {
            for (nth, child) in order.into_iter().enumerate() {
                let before = env.lines(id).len();
                let mut world = world(&rules, &mut env, &POPS);
                world.lifecycle = &lifecycle;
                store
                    .die_with_events(&mut world, children(id)[child], date(768, 6, 6), "plague")
                    .expect("death");
                withdrew[index][child] = env.lines(id).len() > before;
                bereft[index][nth] = get(&store, id).epithets().next().is_some();
            }
        }
        (withdrew, bereft)
    };
    let (withdrew, bereft) = bury([0, 1], "two-deaths");
    assert_eq!(
        (
            withdrew.iter().any(|[a, b]| a != b),
            bereft.iter().any(|[first, second]| !first && *second)
        ),
        (true, true),
        "over 64 fathers, the second death's event and epithet rolls against the first's"
    );
    // The rolls go with the dead, not with the order of the deaths.
    assert_eq!(bury([1, 0], "two-deaths-reversed").0, withdrew);
}

#[test]
fn a_death_in_the_family_that_names_no_dead_rolls_on_the_events_own_purpose() {
    let rules = withdrew_rules();
    let mut store = store_of(vec![man(1, "a")]);
    let mut env = Env::new("nameless-death");
    for day in 1..=28 {
        let today = date(768, 3, day);
        let before = env.lines(1).len();
        store
            .report_happening(
                &mut world(&rules, &mut env, &POPS),
                1,
                "death_in_family",
                today,
            )
            .expect("happening");
        // The key is spelled out: a generated past rolls on it too.
        let draw = character_stream(7, 1, "event.withdrew", today)
            .below(u64::from(PPB))
            .expect("draw");
        assert_eq!(
            env.lines(1).len() > before,
            succeeds(draw, PPB / 2),
            "day {day}"
        );
    }
}

#[test]
fn marrying_an_existing_spouse_emits_nothing_and_applies_no_relief() {
    let mut a = man(1, "a");
    a.personality.stress = 30_000;
    let mut b = person(2, date(745, 1, 1), "a", Sex::Female);
    b.personality.stress = 30_000;
    let mut store = store_of(vec![a, b]);
    let mut env = Env::new("marry");
    let mut world = world(shipped(), &mut env, &POPS);
    store
        .marry_with_events(&mut world, 1, 2, date(768, 4, 4))
        .expect("marriage");
    assert_eq!(get(&store, 1).personality.stress, 20_000);
    assert_eq!(get(&store, 2).personality.stress, 20_000);
    store
        .marry_with_events(&mut world, 1, 2, date(768, 4, 5))
        .expect("repeat");
    assert_eq!(
        get(&store, 1).personality.stress,
        20_000,
        "no second relief"
    );
    assert_eq!(env.lines(1), vec!["c1 married.".to_owned()]);
    assert_eq!(env.lines(2), vec!["c2 married.".to_owned()]);
}

/// An archive whose append fails while `armed`.
struct FlakyArchive {
    inner: Archive,
    armed: bool,
}

impl ArchiveSink for FlakyArchive {
    fn append(&mut self, record: &Character) -> io::Result<()> {
        if self.armed {
            Err(io::Error::other("injected archive failure"))
        } else {
            self.inner.append(record)
        }
    }
    fn get(&self, id: u64) -> io::Result<Option<Character>> {
        self.inner.get(id)
    }
    fn children_of(&self, parent: u64) -> io::Result<Vec<u64>> {
        self.inner.children_of(parent)
    }
}

/// A log whose append fails while `armed`.
struct FlakyLog {
    inner: LifeLog,
    armed: bool,
}

impl LogSink for FlakyLog {
    fn append(&mut self, id: u64, date: GameTime, text: &str) -> io::Result<()> {
        if self.armed {
            Err(io::Error::other("injected log failure"))
        } else {
            self.inner.append(id, date, text)
        }
    }
}

fn fatal_rules() -> EventRules {
    only_events(
        r#"
[[event]]
id = "fatal"
trigger = "happening:test"
chance = 1
effects = [{ stress = 5 }, { die = "fever" }]
text = "{name} died of a fever."
[[event]]
id = "grief"
trigger = "happening:death_in_family"
chance = 1
effects = [{ stress = 25 }]
text = "{name} mourned."
"#,
    )
}

#[test]
fn a_failing_archive_append_leaves_the_character_live_with_no_line_and_no_bereavement() {
    let rules = fatal_rules();
    let mut son = person(2, date(765, 1, 1), "a", Sex::Male);
    son.father = 1;
    let mut father = man(1, "a");
    father.children = vec![2];
    let mut store = store_of(vec![father, son]);
    let before = store.to_bytes().expect("encode");
    let mut env = Env::new("flaky-archive");
    let mut archive = FlakyArchive {
        inner: Archive::open(path("flaky-archive-arch")).expect("archive"),
        armed: true,
    };
    let mut world = World {
        rules: &rules,
        personality: &ck_rules().personality,
        genetics: &ck_rules().genetics,
        lifecycle: &ck_rules().lifecycle,
        seed: 7,
        populations: &POPS,
        archive: &mut archive,
        logs: &mut env.logs,
    };
    let error = store
        .report_happening(&mut world, 1, "test", date(768, 1, 1))
        .unwrap_err();
    assert!(matches!(error, EventError::Archive(_)), "{error:?}");
    assert_eq!(
        store.to_bytes().expect("encode"),
        before,
        "nothing changed, the earlier stress effect included"
    );
    assert!(env.lines(1).is_empty());
    assert!(env.lines(2).is_empty(), "no bereavement was emitted");
    assert!(!archive.inner.contains(1));
}

#[test]
fn a_failing_log_append_after_a_committed_death_returns_the_error_and_the_death_stands() {
    let rules = fatal_rules();
    let mut store = store_of(vec![man(1, "a")]);
    let mut archive = Archive::open(path("flaky-log-arch")).expect("archive");
    let mut logs = FlakyLog {
        inner: LifeLog::open(path("flaky-log-logs")).expect("logs"),
        armed: true,
    };
    let mut world = World {
        rules: &rules,
        personality: &ck_rules().personality,
        genetics: &ck_rules().genetics,
        lifecycle: &ck_rules().lifecycle,
        seed: 7,
        populations: &POPS,
        archive: &mut archive,
        logs: &mut logs,
    };
    let error = store
        .report_happening(&mut world, 1, "test", date(768, 1, 1))
        .unwrap_err();
    assert!(matches!(error, EventError::Log(_)), "{error:?}");
    assert!(store.get(1).is_none(), "the death stands");
    assert!(archive.contains(1));
    assert!(logs.inner.read(1).expect("log").is_empty());
}

// --- Deeds ------------------------------------------------------------------------------------------------------------

#[test]
fn a_deeds_grade_follows_its_counter_and_never_falls() {
    let mut store = store_of(vec![man(1, "a")]);
    let mut env = Env::new("deeds");
    let mut world = world(shipped(), &mut env, &POPS);
    let mut grades = Vec::new();
    for battle in 1..=30_u16 {
        store
            .report_happening(&mut world, 1, "battle_survived", date(768, 1, 1))
            .expect("battle");
        let c = get(&store, 1);
        assert_eq!(c.life.counters["battles_survived"], u64::from(battle));
        grades.push(c.grade("veteran"));
    }
    assert_eq!(grades[1], 0, "two battles: not yet");
    assert_eq!(grades[2], 1, "veteran C at 3 battles");
    assert_eq!(grades[5], 2, "B at 6");
    assert_eq!(grades[27], 6, "SSS at 28");
    assert!(
        grades.windows(2).all(|pair| pair[0] <= pair[1]),
        "a deed never falls: {grades:?}"
    );
    assert_eq!(get(&store, 1).personality.fame, 30_000);
}

// --- Precedence -------------------------------------------------------------------------------------------------------

fn monk_with(grades: &[&str]) -> Character {
    let mut c = man(1, "m");
    for key in grades {
        c.life.grades.insert((*key).to_owned(), 1);
    }
    c
}

#[test]
fn an_ascetic_whose_gluttony_passes_zero_loses_ascetic_then_its_dependants_the_same_day() {
    let mut c = monk_with(&["ascetic", "cele_de", "saintly"]);
    c.personality.vice[4] = -1000;
    let mut store = store_of(vec![c]);
    let mut env = Env::new("ascetic");
    store
        .apply_precedence(&mut world(shipped(), &mut env, &POPS), 1, date(768, 1, 1))
        .expect("precedence");
    let c = get(&store, 1);
    assert!(
        ["ascetic", "cele_de", "saintly"]
            .iter()
            .all(|key| c.grade(key) == 0)
    );
    assert_eq!(
        env.lines(1),
        vec![
            "c1 lost ascetic.".to_owned(),
            "c1 lost cele de.".to_owned(),
            "c1 lost saintly.".to_owned()
        ]
    );
    // A held attribute whose conditions hold stays.
    let mut keeper = monk_with(&["ascetic"]);
    keeper.personality.vice[4] = 0;
    keeper.personality.vice[2] = 0;
    let mut store = store_of(vec![keeper]);
    let mut env = Env::new("ascetic-keeps");
    store
        .apply_precedence(&mut world(shipped(), &mut env, &POPS), 1, date(768, 1, 1))
        .expect("precedence");
    assert_eq!(get(&store, 1).grade("ascetic"), 1);
    assert!(env.lines(1).is_empty());
}

#[test]
fn inherited_land_removes_fennid_sets_the_flag_then_precedence_removes_rigfennid() {
    let mut c = person(1, date(748, 1, 1), "a", Sex::Male);
    c.life.grades.insert("fennid".into(), 1);
    c.life.grades.insert("rigfennid".into(), 1);
    let mut store = store_of(vec![c]);
    let mut env = Env::new("land");
    store
        .report_happening(
            &mut world(shipped(), &mut env, &POPS),
            1,
            "inherited_land",
            date(768, 1, 1),
        )
        .expect("happening");
    let c = get(&store, 1);
    assert!(c.life.holds_land);
    assert_eq!((c.grade("fennid"), c.grade("rigfennid")), (0, 0));
    assert_eq!(
        env.lines(1),
        vec![
            "c1 came into his land and left the fían.".to_owned(),
            "c1 lost rigfennid.".to_owned()
        ]
    );
}

#[test]
fn a_hospitaller_below_five_hundred_permille_luxuries_loses_it_on_the_first_only() {
    let make = || {
        store_of(vec![{
            let mut c = man(1, "a");
            c.life.grades.insert("hospitaller".into(), 1);
            c.personality.melancholy = 3;
            c
        }])
    };
    let (mut poor, mut rich) = (make(), make());
    let (mut poor_env, mut rich_env) = (Env::new("poor"), Env::new("rich"));
    let poor_pops = Pops { luxuries: 400 };
    poor.monthly_precedence(
        &mut world(shipped(), &mut poor_env, &poor_pops),
        date(768, 5, 1),
    )
    .expect("monthly");
    rich.monthly_precedence(&mut world(shipped(), &mut rich_env, &POPS), date(768, 5, 1))
        .expect("monthly");
    assert_eq!(get(&poor, 1).grade("hospitaller"), 0);
    assert_eq!(poor_env.lines(1), vec!["c1 lost hospitaller.".to_owned()]);
    assert_eq!(get(&rich, 1).grade("hospitaller"), 1);
    assert_eq!(
        get(&poor, 1).personality.melancholy,
        3,
        "a mind trait is untouched by precedence"
    );
}

// --- The birthday pass -------------------------------------------------------------------------------------------------

#[test]
fn the_birthday_pass_runs_one_order_and_a_craft_gained_that_day_first_rises_next_year() {
    // Every chance of interest is 1: a saintly grant, a poet grant, a craft rise of 1 at oratory 15.
    let rules = edited(
        &[
            (
                "chance = 0.005\neffects = [{ grant = \"saintly\" }",
                "chance = 1\neffects = [{ grant = \"saintly\" }",
            ),
            ("chance = 0.0004\nfactors", "chance = 1\nfactors"),
        ],
        &[("rise = 0.05", "rise = 1")],
    );
    let mut c = person(1, date(730, 4, 4), "m", Sex::Male);
    c.life.grades.insert("ascetic".into(), 1);
    c.life.skills.insert("theology".into(), 20_000);
    c.life.skills.insert("oratory".into(), 40_000);
    c.life.focus = "balanced".into();
    c.personality.vice = [5000; 7];
    c.personality.fame = 0;
    let mut store = store_of(vec![c]);
    let mut env = Env::new("order");
    store
        .run_birthdays(&mut world(&rules, &mut env, &POPS), date(768, 4, 4))
        .expect("birthday");
    let c = get(&store, 1);
    assert_eq!(c.grade("saintly"), 1);
    assert_eq!(
        c.personality.fame, 5000,
        "the grant came after the fade: fame ends the birthday at 5, not 4.75"
    );
    assert_eq!(c.grade("poet"), 1, "poet is granted at C");
    assert_eq!(
        c.grade("ascetic"),
        1,
        "precedence ran last and the ascetic held"
    );
    store
        .run_birthdays(&mut world(&rules, &mut env, &POPS), date(769, 4, 4))
        .expect("birthday");
    assert_eq!(
        get(&store, 1).grade("poet"),
        2,
        "the poet rises the next year (rise 1 x oratory 15 / 15)"
    );
    assert!(
        env.lines(1)
            .iter()
            .any(|line| line.contains("grew in skill as poet (B)")),
        "{:?}",
        env.lines(1)
    );
}

#[test]
fn a_birthday_that_kills_ends_the_characters_later_stages() {
    let rules = only_events(
        r#"
[[event]]
id = "fatal_year"
trigger = "yearly"
when = { age = [30, 200] }
chance = 1
effects = [{ die = "age" }]
text = "{name} died."
"#,
    );
    let mut c = person(1, date(730, 4, 4), "a", Sex::Male);
    c.life.skills.insert("leadership".into(), 5000);
    let mut store = store_of(vec![c]);
    let mut env = Env::new("dies");
    store
        .run_birthdays(&mut world(&rules, &mut env, &POPS), date(768, 4, 4))
        .expect("birthday");
    let dead = env.archive.get(1).expect("archive").expect("archived");
    assert_eq!(
        dead.skill("leadership"),
        5000,
        "the growth stage did not run for the dead"
    );
    assert_eq!(env.lines(1), vec!["c1 died.".to_owned()]);
}

// --- Review 1 ---------------------------------------------------------------------------------------------------------

#[test]
fn an_indulged_vice_cascades_through_precedence_the_same_day() {
    let mut c = monk_with(&["ascetic", "cele_de", "saintly"]);
    c.personality.vice[4] = 0;
    c.personality.vice[2] = 0;
    let mut store = store_of(vec![c]);
    let mut env = Env::new("indulge");
    store
        .indulge_with_events(
            &mut world(shipped(), &mut env, &POPS),
            1,
            "gluttony_temperance",
            date(768, 1, 1),
        )
        .expect("indulge");
    assert!(get(&store, 1).personality.vice[4] < 0);
    assert!(
        ["ascetic", "cele_de", "saintly"]
            .iter()
            .all(|key| get(&store, 1).grade(key) == 0)
    );
    assert_eq!(env.lines(1).len(), 3, "{:?}", env.lines(1));
}

#[test]
fn a_move_runs_precedence_because_the_pop_type_is_an_input() {
    let mut c = monk_with(&["ascetic"]);
    c.personality.vice[4] = 1000;
    c.personality.vice[2] = 1000;
    let mut store = store_of(vec![c]);
    let mut env = Env::new("move");
    store
        .move_to_with_events(
            &mut world(shipped(), &mut env, &POPS),
            1,
            locator("a"),
            date(768, 1, 1),
        )
        .expect("move");
    assert_eq!(
        get(&store, 1).grade("ascetic"),
        0,
        "ascetic needs a clergy pop"
    );
    assert_eq!(env.lines(1), vec!["c1 lost ascetic.".to_owned()]);
}

#[test]
fn precedence_scans_in_the_authored_catalog_order_not_alphabetical() {
    // The catalog writes hospitaller before fennid; both fail here (land held, luxuries 400), so the order of the lines shows it.
    let mut c = man(1, "a");
    c.life.holds_land = true;
    c.life.grades.insert("fennid".into(), 1);
    c.life.grades.insert("hospitaller".into(), 1);
    let mut store = store_of(vec![c]);
    let mut env = Env::new("authored");
    let poor = Pops { luxuries: 400 };
    store
        .apply_precedence(&mut world(shipped(), &mut env, &poor), 1, date(768, 1, 1))
        .expect("precedence");
    assert_eq!(
        env.lines(1),
        vec![
            "c1 lost hospitaller.".to_owned(),
            "c1 lost fennid.".to_owned()
        ]
    );
}

// --- Review 2 ---------------------------------------------------------------------------------------------------------

#[test]
fn a_later_yearly_event_sees_the_precedence_that_the_earlier_one_caused() {
    let rules = only_events(
        r#"
[[event]]
id = "drop"
trigger = "yearly"
when = { age = [15, 200] }
chance = 1
effects = [{ remove = "ascetic" }]
text = "{name} left the ascetic life."
[[event]]
id = "reward"
trigger = "yearly"
when = { has = ["cele_de"] }
chance = 1
effects = [{ standing = "fame", add = 1 }]
text = "{name} was rewarded."
"#,
    );
    let mut c = person(1, date(730, 4, 4), "m", Sex::Male);
    c.life.grades.insert("ascetic".into(), 1);
    c.life.grades.insert("cele_de".into(), 1);
    let mut store = store_of(vec![c]);
    let mut env = Env::new("yearly-cascade");
    store
        .run_birthdays(&mut world(&rules, &mut env, &POPS), date(768, 4, 4))
        .expect("birthday");
    assert_eq!(
        get(&store, 1).personality.fame,
        0,
        "the second event ran after cele_de fell"
    );
    assert_eq!(get(&store, 1).grade("cele_de"), 0);
    assert_eq!(
        env.lines(1),
        vec![
            "c1 left the ascetic life.".to_owned(),
            "c1 lost cele de.".to_owned()
        ]
    );
}
