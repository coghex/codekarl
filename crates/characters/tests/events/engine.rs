//! Event order, chances, effects, and refusals.

use super::*;

// --- The event engine -------------------------------------------------------------------------------------------------

#[test]
fn events_run_in_data_order_and_read_what_earlier_events_changed() {
    let first_then_second = only_events(
        r#"
[[event]]
id = "first"
trigger = "happening:test"
chance = 1
effects = [{ raise_grade = "melancholy" }]
text = "{name} brooded."
[[event]]
id = "second"
trigger = "happening:test"
when = { has = ["melancholy"] }
chance = 1
effects = [{ stress = 7 }]
text = "{name} fretted."
"#,
    );
    let second_then_first = only_events(
        r#"
[[event]]
id = "second"
trigger = "happening:test"
when = { has = ["melancholy"] }
chance = 1
effects = [{ stress = 7 }]
text = "{name} fretted."
[[event]]
id = "first"
trigger = "happening:test"
chance = 1
effects = [{ raise_grade = "melancholy" }]
text = "{name} brooded."
"#,
    );
    for (rules, fretted) in [(&first_then_second, true), (&second_then_first, false)] {
        let mut store = store_of(vec![man(1, "a")]);
        let mut env = Env::new(&format!("order-{fretted}"));
        store
            .report_happening(
                &mut world(rules, &mut env, &POPS),
                1,
                "test",
                date(768, 1, 1),
            )
            .expect("happening");
        assert_eq!(get(&store, 1).personality.melancholy, 1);
        assert_eq!(get(&store, 1).personality.stress > 0, fretted);
        assert_eq!(env.lines(1).len(), if fretted { 2 } else { 1 });
    }
}

#[test]
fn the_exact_chance_is_one_rational_rounded_down_once_and_capped_at_one() {
    // birth_of_child_joy: 0.25 x blood 5 (exactly 1) / (1 + 100/20): 0.25 / 6 = 41,666,666.67 ppb.
    let event = &shipped().events[0];
    assert_eq!(event.id, "birth_of_child_joy");
    let mut c = man(1, "a");
    c.genetics.value[9..13].copy_from_slice(&[5000, 10_000, 10_000, 0]);
    c.personality.stress = 100_000;
    assert_eq!(threshold(&c), 0);
    let pop = PopFacts {
        kind: "noble".into(),
        group: "gaelic".into(),
        luxuries_pm: 600,
    };
    assert_eq!(chance_ppb(event, &c, &pop).expect("chance"), 41_666_666);
    // Below the threshold the stress factor is 1.
    c.personality.stress = 0;
    assert_eq!(chance_ppb(event, &c, &pop).expect("chance"), 250_000_000);
    // A cause multiplies: 0.021 x black bile 10 (1.75) x over 6 = 0.2205 exactly.
    let cause = shipped()
        .events
        .iter()
        .find(|e| e.id == "death_in_family_melancholy")
        .expect("event");
    c.personality.stress = 100_000;
    c.genetics.value[11] = 10_000;
    assert_eq!(chance_ppb(cause, &c, &pop).expect("chance"), 220_500_000);
    // And the product is capped at 1.
    let capped = only_events(
        r#"
[[event]]
id = "capped"
trigger = "happening:test"
chance = 0.5
factors = [{ stress = "cause" }]
effects = []
text = "{name}."
"#,
    );
    assert_eq!(
        chance_ppb(&capped.events[0], &c, &pop).expect("chance"),
        1_000_000_000
    );
}

#[test]
fn the_same_seed_character_and_tick_roll_the_same() {
    let rules = edited(
        &[(
            "chance = 0.25\nfactors = [{ humour = \"blood\" }, { stress = \"lift\" }]",
            "chance = 0.5\nfactors = [{ humour = \"blood\" }, { stress = \"lift\" }]",
        )],
        &[],
    );
    let outcome = |tick: GameTime, tag: &str| {
        let mut c = man(1, "a");
        c.personality.melancholy = 2;
        let mut store = store_of(vec![c]);
        let mut env = Env::new(tag);
        store
            .report_happening(&mut world(&rules, &mut env, &POPS), 1, "child_born", tick)
            .expect("happening");
        get(&store, 1).personality.melancholy
    };
    assert_eq!(
        outcome(date(768, 3, 3), "same-a"),
        outcome(date(768, 3, 3), "same-b")
    );
    // Over many ticks the roll is neither always a success nor always a failure.
    let lifted = (1..=28)
        .filter(|day| outcome(date(768, 3, *day), &format!("spread-{day}")) == 1)
        .count();
    assert!((4..=24).contains(&lifted), "{lifted} of 28 at chance 1/2");
}

#[test]
fn an_insult_adds_more_stress_at_high_yellow_bile_than_the_same_stress_otherwise() {
    let rules = with_events(
        r#"
[[event]]
id = "plain_ten"
trigger = "happening:plain"
chance = 1
effects = [{ stress = 10 }]
text = "{name} was troubled."
"#,
    );
    let stress_after = |happening: &str, tag: &str| {
        let mut c = man(1, "a");
        c.genetics.value[10] = 9000;
        let mut store = store_of(vec![c]);
        let mut env = Env::new(tag);
        store
            .report_happening(
                &mut world(&rules, &mut env, &POPS),
                1,
                happening,
                date(768, 1, 1),
            )
            .expect("happening");
        get(&store, 1).personality.stress
    };
    let insulted = stress_after("insulted", "insult");
    let plain = stress_after("plain", "plain");
    assert!(insulted > plain, "{insulted} vs {plain}");
}

#[test]
fn an_events_effects_commit_as_one_unit() {
    let rules = only_events(
        r#"
[[event]]
id = "overflow"
trigger = "happening:test"
chance = 1
effects = [{ stress = 10 }, { raise_grade = "melancholy" }, { standing = "fame", add = 1 }]
text = "{name} was undone."
"#,
    );
    let mut c = man(1, "a");
    c.personality.fame = i64::MAX;
    let mut store = store_of(vec![c]);
    let before = store.to_bytes().expect("encode");
    let mut env = Env::new("unit");
    let error = store
        .report_happening(
            &mut world(&rules, &mut env, &POPS),
            1,
            "test",
            date(768, 1, 1),
        )
        .unwrap_err();
    assert!(
        matches!(
            error,
            EventError::Rules(ck_characters::Error::StandingRange)
        ),
        "{error:?}"
    );
    assert_eq!(
        store.to_bytes().expect("encode"),
        before,
        "the character is unchanged"
    );
    assert!(env.lines(1).is_empty());
}

#[test]
fn die_stops_the_later_effects_and_writes_its_line_to_the_archived_log() {
    let rules = only_events(
        r#"
[[event]]
id = "fatal"
trigger = "happening:test"
chance = 1
effects = [{ standing = "fame", add = 3 }, { die = "fever" }, { stress = 50 }]
text = "{name} died of a fever."
"#,
    );
    let mut store = store_of(vec![man(1, "a")]);
    let mut env = Env::new("die");
    store
        .report_happening(
            &mut world(&rules, &mut env, &POPS),
            1,
            "test",
            date(768, 5, 5),
        )
        .expect("happening");
    assert!(store.get(1).is_none(), "the character is dead");
    let dead = env.archive.get(1).expect("archive").expect("archived");
    assert_eq!(dead.death, Some(date(768, 5, 5)));
    assert_eq!(dead.life.death_cause.as_deref(), Some("fever"));
    assert_eq!(
        dead.personality.fame, 3000,
        "effects before the death were applied"
    );
    assert_eq!(dead.personality.stress, 0, "effects after it did not run");
    let lines = env.logs.read(1).expect("log");
    assert_eq!(lines.len(), 1);
    assert_eq!(lines[0].text, "c1 died of a fever.");
    assert_eq!(lines[0].date, date(768, 5, 5));
}

#[test]
fn the_shipped_drank_less_at_c_logs_with_none() {
    let rules = edited(
        &[(
            "chance = 0.05\nfactors = [{ stress = \"lift\" }]\neffects = [{ lower_grade = \"drunkard\" }]",
            "chance = 1\nfactors = [{ stress = \"lift\" }]\neffects = [{ lower_grade = \"drunkard\" }]",
        )],
        &[],
    );
    let mut c = person(1, date(730, 4, 4), "a", Sex::Male);
    c.personality.drunkard = 1;
    let mut store = store_of(vec![c]);
    let mut env = Env::new("drank");
    store
        .run_birthdays(&mut world(&rules, &mut env, &POPS), date(768, 4, 4))
        .expect("birthday");
    assert_eq!(get(&store, 1).personality.drunkard, 0);
    assert!(
        env.lines(1).contains(&"c1 drank less (none).".to_owned()),
        "{:?}",
        env.lines(1)
    );
}

#[test]
fn a_successful_roll_that_changes_nothing_writes_no_line() {
    let rules = edited(
        &[(
            "chance = 0.021\nfactors = [{ humour = \"black_bile\" }, { stress = \"cause\" }]\neffects = [{ raise_grade = \"melancholy\" }]\ntext = \"Grief settled",
            "chance = 1\nfactors = [{ humour = \"black_bile\" }, { stress = \"cause\" }]\neffects = [{ raise_grade = \"melancholy\" }]\ntext = \"Grief settled",
        )],
        &[],
    );
    let mut c = man(1, "a");
    c.personality.melancholy = 6;
    let mut store = store_of(vec![c]);
    let mut env = Env::new("sss");
    store
        .report_happening(
            &mut world(&rules, &mut env, &POPS),
            1,
            "death_in_family",
            date(768, 1, 1),
        )
        .expect("happening");
    assert_eq!(get(&store, 1).personality.melancholy, 6);
    let lines = env.lines(1);
    assert!(
        lines.iter().all(|line| !line.contains("melancholy")),
        "{lines:?}"
    );
    // The grief line (a stress effect) is written whatever the roll.
    assert!(
        lines.contains(&"c1 mourned a death in the family.".to_owned()),
        "{lines:?}"
    );
}

#[test]
fn an_event_with_no_effects_and_a_stress_event_at_zero_always_log() {
    let mut c = person(1, date(750, 1, 1), "a", Sex::Female);
    c.genetics.value[9] = 5000;
    let mut store = store_of(vec![c]);
    let mut env = Env::new("always");
    let mut world = world(shipped(), &mut env, &POPS);
    store
        .report_happening(&mut world, 1, "coming_of_age", date(768, 1, 1))
        .expect("happening");
    store
        .report_happening(&mut world, 1, "marriage", date(768, 1, 2))
        .expect("happening");
    assert_eq!(get(&store, 1).personality.stress, 0);
    assert_eq!(
        env.lines(1),
        vec!["c1 came of age.".to_owned(), "c1 married.".to_owned()]
    );
}

/// A pop source that knows culture and size but no pop type.
struct NoKinds;

impl Populations for NoKinds {
    fn heads(&self, _: &PopLocator) -> Option<u64> {
        Some(10)
    }
    fn culture(&self, _: &PopLocator) -> Option<String> {
        Some("ulaid".to_owned())
    }
    fn distance_m(&self, a: &PopLocator, b: &PopLocator) -> Option<u64> {
        (a.place == b.place).then_some(0)
    }
    fn move_head(
        &self,
        _: &PopLocator,
        _: &PopLocator,
        _: bool,
    ) -> Result<ck_economy::MoveUndo, ck_characters::Error> {
        Ok(ck_economy::MoveUndo::default())
    }
    fn restore_move(&self, _: &ck_economy::MoveUndo) {}
}

#[test]
fn a_missing_character_and_an_unresolvable_pop_are_refused() {
    let mut store = store_of(vec![man(1, "a")]);
    let mut env = Env::new("refuse");
    let mut world = world(shipped(), &mut env, &POPS);
    assert!(matches!(
        store.report_happening(&mut world, 9, "marriage", date(768, 1, 1)),
        Err(EventError::Rules(ck_characters::Error::MissingCharacter))
    ));
    let mut env = Env::new("refuse-pop");
    let mut blind = World {
        rules: shipped(),
        personality: &rules().personality,
        genetics: &ck_rules().genetics,
        lifecycle: &ck_rules().lifecycle,
        seed: 7,
        populations: &NoKinds,
        archive: &mut env.archive,
        logs: &mut env.logs,
    };
    assert!(matches!(
        store.report_happening(&mut blind, 1, "marriage", date(768, 1, 1)),
        Err(EventError::Rules(ck_characters::Error::Pop))
    ));
}

#[test]
fn a_chance_is_exact_when_an_intermediate_product_is_far_past_128_bits() {
    let pop = PopFacts {
        kind: "noble".into(),
        group: "gaelic".into(),
        luxuries_pm: 600,
    };
    let c = man(1, "a");
    let huge = "{ pop_type = { noble = 1000000000000 } }";
    let rules = |factors: &str| {
        only_events(&format!(
            "[[event]]\nid = \"big\"\ntrigger = \"happening:test\"\nchance = 1\nfactors = [{factors}]\neffects = []\ntext = \"{{name}}.\"\n"
        ))
    };
    // Three huge multipliers cap at 1.
    let capped = rules(&format!("{huge}, {huge}, {huge}"));
    assert_eq!(
        chance_ppb(&capped.events[0], &c, &pop).expect("chance"),
        1_000_000_000
    );
    // A late multiplier the subject's type lacks makes the whole product zero.
    let zero = rules(&format!(
        "{huge}, {huge}, {huge}, {{ pop_type = {{ clergy = 1 }} }}"
    ));
    assert_eq!(chance_ppb(&zero.events[0], &c, &pop).expect("chance"), 0);
    // Late fractions bring a huge intermediate back down to an exact value: 1e36 (three huge multipliers) x 0.001^13 = 0.001.
    let tail = std::iter::repeat_n("{ pop_type = { noble = 0.001 } }", 13)
        .collect::<Vec<_>>()
        .join(", ");
    let reduced = rules(&format!("{huge}, {huge}, {huge}, {tail}"));
    assert_eq!(
        chance_ppb(&reduced.events[0], &c, &pop).expect("chance"),
        1_000_000
    );
}
