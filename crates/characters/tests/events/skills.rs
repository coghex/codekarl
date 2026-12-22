//! Skills, education, use, focus, and event replay.

use super::*;

// --- Skills -----------------------------------------------------------------------------------------------------------

fn use_factor_one(c: &mut Character) {
    for skill in &shipped().skills.list {
        c.life.use_factor.insert(skill.clone(), 1000);
    }
}

#[test]
fn growth_by_use_and_decay_follow_the_worked_formula() {
    // A noble man's leadership use is 0.6, at factor 1: year one is 3.0 x 0.6 = 1.8 and nothing decays from 0.
    let mut c = person(1, date(750, 4, 4), "a", Sex::Male);
    use_factor_one(&mut c);
    let mut store = store_of(vec![c]);
    let mut env = Env::new("growth");
    let quiet = only_events("");
    store
        .run_birthdays(&mut world(&quiet, &mut env, &POPS), date(768, 4, 4))
        .expect("birthday");
    assert_eq!(get(&store, 1).skill("leadership"), 1800);
}

#[test]
fn a_second_year_of_growth_and_decay_gives_the_worked_value() {
    // Year two: level 1.8, use 0.6: gain 1.8 / (1 + (1.8 / 12)^2) = 1.7604, loss 1.8 x (0.04 x 0.6 + 0.2 x 0.4) = 0.1872.
    let mut c = person(1, date(750, 4, 4), "a", Sex::Male);
    use_factor_one(&mut c);
    let mut store = store_of(vec![c]);
    let mut env = Env::new("growth2");
    let quiet = only_events("");
    for year in [768, 769] {
        store
            .run_birthdays(&mut world(&quiet, &mut env, &POPS), date(year, 4, 4))
            .expect("birthday");
    }
    assert_eq!(get(&store, 1).skill("leadership"), 3373);
}

#[test]
fn a_fully_used_skill_settles_near_twenty_over_decades() {
    let rules = edited(
        &[],
        &[(
            "husbandry = 0.9\ncraftsmanship = 0.3\nmartial_prowess = 0.2\n[skills.use.peasant.f]",
            "husbandry = 1.0\ncraftsmanship = 0.3\nmartial_prowess = 0.2\n[skills.use.peasant.f]",
        )],
    );
    let mut c = person(1, date(700, 4, 4), "p", Sex::Male);
    use_factor_one(&mut c);
    let mut store = store_of(vec![c]);
    let mut env = Env::new("settle");
    let quiet = {
        let mut quiet = rules.clone();
        quiet
            .events
            .retain(|event| event.trigger == Trigger::Happening("never".into()));
        quiet
    };
    for year in 768..=840 {
        store
            .run_birthdays(&mut world(&quiet, &mut env, &POPS), date(year, 4, 4))
            .expect("birthday");
    }
    let level = get(&store, 1).skill("husbandry");
    assert!((19_000..=21_000).contains(&level), "{level}");
}

#[test]
fn home_education_reads_the_snapshot_so_a_teacher_who_dies_that_day_still_teaches() {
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
    let outcome = |teacher: u64, pupil: u64, tag: &str| {
        let mut old = person(teacher, date(730, 4, 4), "a", Sex::Male);
        old.life.skills.insert("leadership".into(), 10_000);
        old.life.grades.insert("poet".into(), 3);
        let child = person(pupil, date(763, 4, 4), "a", Sex::Female);
        let mut store = store_of(vec![old, child]);
        let mut env = Env::new(tag);
        store
            .run_birthdays(&mut world(&rules, &mut env, &POPS), date(768, 4, 4))
            .expect("birthday");
        assert!(store.get(teacher).is_none(), "the teacher died in stage 3");
        store.get(pupil).expect("the pupil lives").clone()
    };
    // The pupil is five, under the training age, with neutral aptitude, scholarship 0 and a balanced focus:
    // 0.05 x 1.0 x 1.0 x (10 - 0) = 0.5 exactly, whichever of them goes first.
    let after_teacher = outcome(1, 2, "teach-1");
    let before_teacher = outcome(2, 1, "teach-2");
    assert_eq!(after_teacher.skill("leadership"), 500);
    assert_eq!(before_teacher.skill("leadership"), 500);
    // Skills only, never attributes: the pupil gained no craft, and nothing but skills moved.
    assert_eq!(after_teacher.grade("poet"), 0);
    assert_eq!(after_teacher.life.grades, BTreeMap::new());
    assert_eq!(after_teacher.genetics, before_teacher.genetics);
}

#[test]
fn home_education_moves_a_child_toward_the_teacher_by_the_stated_fraction_and_focus() {
    // A child of 10 learns 0.05 x (10 - level) a year from the best of its pop; a church focus makes theology x1.5 and the rest x0.7.
    let rules = only_events("");
    let mut teacher = person(1, date(720, 9, 9), "m", Sex::Male);
    teacher.life.skills.insert("theology".into(), 10_000);
    teacher.life.skills.insert("husbandry".into(), 10_000);
    let mut pupil = person(2, date(758, 4, 4), "m", Sex::Male);
    pupil.life.focus = "church".into();
    use_factor_one(&mut pupil);
    let mut store = store_of(vec![teacher, pupil]);
    let mut env = Env::new("church");
    store
        .run_birthdays(&mut world(&rules, &mut env, &POPS), date(768, 4, 4))
        .expect("birthday");
    let c = get(&store, 2);
    // Theology use is capped at 1 after focus: growth is 3, then education adds 0.525.
    assert_eq!(c.skill("theology"), 3525, "church focus x1.5");
    // Husbandry: no use by a monk, so 0 from growth; then 0.05 x 10 x 0.7 = 0.35.
    assert_eq!(c.skill("husbandry"), 350, "off-focus x0.7");
}

#[test]
fn focus_and_use_are_drawn_once_at_birth_by_the_stated_odds() {
    let mut store = CharacterStore::default();
    let mut counts: BTreeMap<String, u32> = BTreeMap::new();
    let samples = 2000_u16;
    for n in 0..samples {
        let id = store
            .create_founder(
                &context(date(768, 1, 1)),
                NewCharacter {
                    name: "x".into(),
                    sex: Sex::Male,
                    birth: date(740, 1, 1),
                    pop: locator("a"),
                    house: String::new(),
                },
                &irish(),
                &POPS,
            )
            .expect("founder");
        let c = get(&store, id);
        assert!(
            c.life
                .use_factor
                .values()
                .all(|factor| (0..=1000).contains(factor))
        );
        assert!(
            c.life.skills.values().all(|level| *level == 0),
            "skills are 0 at birth"
        );
        *counts.entry(c.life.focus.clone()).or_default() += 1;
        if n == 0 {
            // The same seed, character and tick draw the same.
            let mut again = CharacterStore::default();
            let id = again
                .create_founder(
                    &context(date(768, 1, 1)),
                    NewCharacter {
                        name: "x".into(),
                        sex: Sex::Male,
                        birth: date(740, 1, 1),
                        pop: locator("a"),
                        house: String::new(),
                    },
                    &irish(),
                    &POPS,
                )
                .expect("founder");
            assert_eq!(get(&again, id).life, c.life);
        }
    }
    // Noble men: balanced 40, martial 30, statecraft 15, learning 10, church 5 (percent); tolerance 4 points.
    for (focus, percent) in [
        ("balanced", 40),
        ("martial", 30),
        ("statecraft", 15),
        ("learning", 10),
        ("church", 5),
    ] {
        let share = i64::from(counts.get(focus).copied().unwrap_or(0)) * 100 / i64::from(samples);
        assert!(
            (share - percent).abs() <= 4,
            "{focus}: {share}% vs {percent}%"
        );
    }
    // The record never changes after birth: a birthday leaves focus and use factors alone.
    let before = get(&store, 1).life.clone();
    let mut env = Env::new("drawn-once");
    store
        .run_birthdays(
            &mut world(&only_events(""), &mut env, &POPS),
            date(768, 1, 1),
        )
        .expect("birthday");
    let after = get(&store, 1).life.clone();
    assert_eq!(
        (&before.focus, &before.use_factor),
        (&after.focus, &after.use_factor)
    );
}

#[test]
fn the_record_saves_loads_and_reads_back_from_the_archive() {
    let mut c = man(1, "a");
    c.life.grades.insert("poet".into(), 2);
    c.life.counters.insert("battles_survived".into(), 7);
    c.life.skills.insert("oratory".into(), 4321);
    c.life.use_factor.insert("oratory".into(), 777);
    c.life.focus = "learning".into();
    c.life.holds_land = true;
    let store = store_of(vec![c.clone()]);
    let bytes = store.to_bytes().expect("encode");
    let loaded = CharacterStore::from_bytes(&bytes).expect("decode");
    assert_eq!(get(&loaded, 1).life, c.life);
    assert_eq!(loaded.to_bytes().expect("encode"), bytes);
    let archive_path = path("readback-arch");
    let mut archive = Archive::open(&archive_path).expect("archive");
    let mut loaded = loaded;
    loaded
        .state_die_of(1, date(768, 1, 1), Some("fever"), &mut archive)
        .expect("death");
    let dead = archive.get(1).expect("archive").expect("archived");
    assert_eq!(dead.life.grades, c.life.grades);
    assert_eq!(dead.life.counters, c.life.counters);
    assert_eq!(dead.life.skills, c.life.skills);
    assert_eq!(dead.life.use_factor, c.life.use_factor);
    assert_eq!(
        (dead.life.focus.as_str(), dead.life.holds_land),
        ("learning", true)
    );
    assert_eq!(dead.life.death_cause.as_deref(), Some("fever"));
    // The archive reopens with the record intact.
    let reopened = Archive::open(&archive_path).expect("reopen");
    assert_eq!(reopened.get(1).expect("archive").expect("archived"), dead);
}

#[test]
fn a_run_of_events_is_deterministic() {
    let run = |tag: &str| {
        let mut store = store_of(vec![
            man(1, "a"),
            person(2, date(745, 1, 1), "a", Sex::Female),
        ]);
        let mut env = Env::new(tag);
        let mut world = world(shipped(), &mut env, &POPS);
        store
            .marry_with_events(&mut world, 1, 2, date(768, 1, 1))
            .expect("marriage");
        for day in 1..=20 {
            store
                .report_happening(&mut world, 1, "insulted", date(768, 2, day))
                .expect("insult");
            store
                .report_happening(&mut world, 2, "famine", date(768, 2, day))
                .expect("famine");
        }
        store
            .run_birthdays(&mut world, date(768, 6, 1))
            .expect("birthday");
        (
            store.to_bytes().expect("encode"),
            env.lines(1),
            env.lines(2),
        )
    };
    assert_eq!(run("det-a"), run("det-b"));
}

#[test]
fn the_new_sources_use_no_floating_point() {
    for file in ["events.rs", "life.rs", "skills.rs"] {
        let text = std::fs::read_to_string(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("src")
                .join(file),
        )
        .expect("source");
        for word in ["f32", "f64", "as f"] {
            assert!(!text.contains(word), "{file} mentions {word}");
        }
    }
    for file in [
        "events.rs",
        "events/parser.rs",
        "events/epithets.rs",
        "events/rules.rs",
    ] {
        let text = std::fs::read_to_string(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../economy/src")
                .join(file),
        )
        .expect("source");
        for word in ["f32", "f64", "as f"] {
            assert!(!text.contains(word), "economy {file} mentions {word}");
        }
    }
}

#[test]
fn a_use_spread_near_the_64_bit_limit_clamps_the_draw_instead_of_failing() {
    let rules = edited(
        &[],
        &[("use_spread = 0.4", "use_spread = 9223372036854775.807")],
    );
    let mut store = CharacterStore::default();
    let ctx = Context {
        rules: &self::rules().genetics,
        personality: &self::rules().personality,
        events: &rules,
        lifecycle: &self::rules().lifecycle,
        seed: 7,
        tick: date(768, 1, 1),
    };
    for _ in 0..20 {
        let id = store
            .create_founder(
                &ctx,
                NewCharacter {
                    name: "x".into(),
                    sex: Sex::Male,
                    birth: date(740, 1, 1),
                    pop: locator("a"),
                    house: String::new(),
                },
                &irish(),
                &POPS,
            )
            .expect("a wide use spread draws and clamps");
        assert!(
            get(&store, id)
                .life
                .use_factor
                .values()
                .all(|factor| (0..=1000).contains(factor))
        );
    }
}

#[test]
fn a_representable_skill_level_survives_a_large_growth_rate() {
    // gain_rate 10000: a noble man at use 0.8 reaches 8,000,000 on the first training birthday; the next gives 7,424,018.
    let mut rules = edited(&[], &[("gain_rate = 3.0", "gain_rate = 10000.0")]);
    rules.events.clear();
    let mut c = person(1, date(750, 4, 4), "a", Sex::Male);
    use_factor_one(&mut c);
    let mut store = store_of(vec![c]);
    let mut env = Env::new("big-growth");
    store
        .run_birthdays(&mut world(&rules, &mut env, &POPS), date(768, 4, 4))
        .expect("birthday");
    assert_eq!(get(&store, 1).skill("martial_prowess"), 8_000_000);
    store
        .run_birthdays(&mut world(&rules, &mut env, &POPS), date(769, 4, 4))
        .expect("birthday");
    assert_eq!(get(&store, 1).skill("martial_prowess"), 7_424_018);
}

#[test]
fn a_level_education_produces_still_grows_at_the_next_birthday() {
    // Education rate 1, age factor 1, scholarship coefficient 1 and focus x10, the loader's ceilings: a pupil with scholarship 80,000
    // and a teacher at 80,000 martial prowess gains 80,000 x 80,001 x 10 points. The next birthday, at the training age, decays it.
    let mut rules = edited(
        &[],
        &[
            ("rate = 0.05 ", "rate = 1.0 "),
            (
                "[[0, 1.0], [14, 0.3], [25, 0.1]]",
                "[[0, 1.0], [14, 1.0], [25, 1.0]]",
            ),
            (
                "scholarship_per_point = 0.02",
                "scholarship_per_point = 1.0",
            ),
            ("on = 1.5", "on = 10.0"),
        ],
    );
    rules.events.clear();
    let mut teacher = person(1, date(700, 6, 1), "a", Sex::Male);
    teacher
        .life
        .skills
        .insert("martial_prowess".into(), 80_000_000);
    let mut pupil = person(2, date(762, 4, 4), "a", Sex::Male);
    pupil.life.skills.insert("scholarship".into(), 80_000_000);
    pupil.life.focus = "martial".into();
    use_factor_one(&mut pupil);
    let mut store = store_of(vec![teacher, pupil]);
    let mut env = Env::new("big-education");
    store
        .run_birthdays(&mut world(&rules, &mut env, &POPS), date(768, 4, 4))
        .expect("birthday");
    assert_eq!(get(&store, 2).skill("martial_prowess"), 64_000_800_000_000);
    store
        .run_birthdays(&mut world(&rules, &mut env, &POPS), date(769, 4, 4))
        .expect("a representable level grows and decays");
    assert_eq!(get(&store, 2).skill("martial_prowess"), 61_440_768_000_000);
}

#[test]
fn craft_curve_uses_the_exact_skill_square() {
    let event = shipped()
        .events
        .iter()
        .find(|e| e.id == "craft_poet")
        .unwrap();
    let pop = PopFacts {
        kind: "noble".into(),
        group: "gaelic".into(),
        luxuries_pm: 600,
    };
    let mut c = man(1, "a");
    for (skill, expected) in [
        (0, 0),
        (5000, 100_000),
        (10_000, 400_000),
        (16_500, 1_089_000),
    ] {
        c.life.skills.insert("oratory".into(), skill);
        assert_eq!(chance_ppb(event, &c, &pop).unwrap(), expected);
    }
}

#[test]
fn focus_multiplies_yearly_use_and_can_be_disabled() {
    let mut rules = only_events("");
    rules
        .skills
        .profiles
        .get_mut(&("noble".into(), 'm'))
        .unwrap()
        .insert("leadership".into(), 800);
    rules
        .skills
        .focus_skills
        .insert("test".into(), vec!["leadership".into()]);
    rules.skills.focus_on = 1500;
    rules.skills.focus_off = 500;
    rules
        .skills
        .profiles
        .get_mut(&("noble".into(), 'm'))
        .unwrap()
        .insert("husbandry".into(), 800);
    let run = |on: bool| {
        let mut r = rules.clone();
        r.skills.focus_on_use = on;
        let mut c = person(1, date(750, 4, 4), "a", Sex::Male);
        c.life.focus = "test".into();
        use_factor_one(&mut c);
        let mut store = store_of(vec![c]);
        let mut env = Env::new(if on { "focus-on" } else { "focus-off" });
        store
            .run_birthdays(&mut world(&r, &mut env, &POPS), date(768, 4, 4))
            .unwrap();
        (
            get(&store, 1).skill("leadership"),
            get(&store, 1).skill("husbandry"),
        )
    };
    assert_eq!(run(true), (3000, 1200));
    assert_eq!(run(false), (2400, 2400));
}

#[test]
fn focus_on_use_defaults_to_false_and_rejects_non_boolean() {
    assert!(shipped().skills.focus_on_use);
    assert!(!edited(&[], &[("on_use = true", "")]).skills.focus_on_use);
    let pop_types: Vec<&str> = rules().pop_types.iter().map(|p| p.id.as_str()).collect();
    let bad = asset("events/attributes-skills.toml").replace("on_use = true", "on_use = 1");
    assert!(
        EventRules::parse(
            "character-events.toml",
            &asset("events/character-events.toml"),
            "attributes-skills.toml",
            &bad,
            &Registry {
                peoples: &rules().peoples,
                genetics: &rules().genetics,
                pop_types: &pop_types
            },
        )
        .is_err()
    );
}
