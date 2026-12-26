//! Generated histories, logs, skills, reference rates and source constraints.

use super::*;

#[test]
fn a_fatal_yearly_event_in_a_generated_past_is_skipped_and_others_still_apply() {
    // `doom` kills every character every year; `gift` counts a deed; the battle happening counts a battle.
    let events = events_from(
        r#"
[[event]]
id = "doom"
trigger = "yearly"
chance = 1
effects = [{ die = "doom" }]
text = "{name} died."

[[event]]
id = "gift"
trigger = "yearly"
chance = 1
effects = [{ count = "duels_won", add = 1 }]
text = "{name} had a year."

[[event]]
id = "battle_survived"
trigger = "happening:battle_survived"
chance = 1
effects = [{ count = "battles_survived", add = 1 }]
text = "{name} fought."
"#,
    );
    let mut data = shipped().clone();
    let ppb = PPB;
    for chance in data.generator.past.battles.values_mut() {
        *chance = ppb;
    }
    // No other happening acts: the battle and the fatal event are the subject.
    for chance in data.generator.past.happenings.values_mut() {
        *chance = 0;
    }
    data.generator.past.new_friend_ppb = 0;
    data.generator.past.raids_noble_m_ppb = 0;
    data.generator.past.raids_martial_focus_ppb = 0;
    data.generator.past.duel_chance_ppb = 0;
    let pops = tara();
    let mut env = Env::new("fatal");
    let mut store = CharacterStore::default();
    // Sixty-nine today (the 70th birthday is the day after): its birthdays at 15..=69 are yearly checks, those at 16..=55 are battles.
    let man = store
        .generate(
            &mut world_with(events, &data, &mut env, &pops, 11),
            &request(Sex::Male, date(698, 10, 10), date(698, 10, 10), "man"),
        )
        .expect("generated");
    let c = store
        .get(man.id)
        .expect("a character whose past never kills lives");
    assert!(c.death.is_none() && !env.archive.contains(man.id));
    let lines = env.lines(man.id);
    assert!(lines.iter().all(|line| !line.contains("died")), "{lines:?}");
    assert_eq!(
        lines
            .iter()
            .filter(|line| line.contains("had a year"))
            .count(),
        55
    );
    assert_eq!(c.life.counters["duels_won"], 55);
    assert_eq!(
        c.life.counters["battles_survived"], 40,
        "battles only from 16 to 55"
    );
    // A woman fights no battle; a man of 29 fights from 16 to 29.
    let woman = store
        .generate(
            &mut world_with(events, &data, &mut env, &pops, 11),
            &request(Sex::Female, date(698, 10, 10), date(698, 10, 10), "woman"),
        )
        .expect("generated");
    assert!(
        !store
            .get(woman.id)
            .expect("live")
            .life
            .counters
            .contains_key("battles_survived")
    );
    let young = store
        .generate(
            &mut world_with(events, &data, &mut env, &pops, 11),
            &request(Sex::Male, date(738, 10, 10), date(738, 10, 10), "young"),
        )
        .expect("generated");
    assert_eq!(
        store.get(young.id).expect("live").life.counters["battles_survived"],
        14
    );
    // No head was debited, and no birth booked: a generated live character represents someone already counted.
    assert_eq!((pops.deaths.get(), pops.births.get()), (0, 0));
}

#[test]
fn the_past_is_a_dated_life_log_that_ends_before_today_and_a_birth_after_today_is_refused() {
    let pops = tara();
    let mut env = Env::new("dated");
    let mut store = CharacterStore::default();
    let made = store
        .generate(
            &mut world(shipped(), &mut env, &pops, 7),
            &GenerateRequest::new(
                locator("tara", 0),
                Sex::Male,
                Birth::On(date(723, 4, 4)),
                "dated",
                today(),
            ),
        )
        .expect("generated");
    let lines = env.logs.read(made.id).expect("log");
    assert!(!lines.is_empty());
    // Each line is on a birthday (4 April), from the 15th to the 45th, and none is on or after today.
    for line in &lines {
        let d = line.date.date().expect("a date");
        assert_eq!((d.month, d.day), (4, 4), "{line:?}");
        assert!(line.date < today() && d.year >= 723 + 12, "{line:?}");
    }
    // A birth after today is refused with nothing made.
    let before = store.clone();
    let error = store
        .generate(
            &mut world(shipped(), &mut env, &pops, 7),
            &GenerateRequest::new(
                locator("tara", 0),
                Sex::Male,
                Birth::On(date(769, 1, 1)),
                "future",
                today(),
            ),
        )
        .unwrap_err();
    assert!(
        matches!(error, EventError::Rules(Error::Generator)),
        "{error:?}"
    );
    assert_eq!(store, before);
}

/// A life log that refuses every line.
struct Down;

impl ck_characters::LogSink for Down {
    fn append(&mut self, _: u64, _: ck_sim::GameTime, _: &str) -> std::io::Result<()> {
        Err(std::io::Error::other("the log is down"))
    }
}

#[test]
fn a_life_log_that_fails_after_the_commit_is_reported_and_does_not_undo_it() {
    let pops = tara();
    let mut archive = ck_characters::Archive::open(path("down-arch")).expect("archive");
    let mut logs = Down;
    let mut store = CharacterStore::default();
    let mut w = ck_characters::World {
        rules: &rules().events,
        personality: &rules().personality,
        genetics: &rules().genetics,
        lifecycle: shipped(),
        seed: 7,
        populations: &pops,
        archive: &mut archive,
        logs: &mut logs,
    };
    let made = store
        .generate(
            &mut w,
            &GenerateRequest::new(
                locator("tara", 0),
                Sex::Male,
                Birth::On(date(723, 4, 4)),
                "down",
                today(),
            ),
        )
        .expect("the commit stands");
    assert!(
        matches!(made.output, Some(EventError::Log(_))),
        "{:?}",
        made.output
    );
    assert!(store.get(made.id).is_some());
}

#[test]
fn a_candidate_log_failure_reaches_the_birthday_that_asked_for_it() {
    let pops = tara();
    let mut archive = ck_characters::Archive::open(path("candidate-arch")).expect("archive");
    let mut logs = Down;
    let mut data = shipped().clone();
    data.marriage.wish.men = vec![(12, PPB.into())];
    // One in a billion accepts, so the candidates count and the birthday ends after they are made.
    data.marriage.accept.base_ppb = 1;
    data.marriage.accept.per_score_ppb = 0;
    let events = events_from(
        r#"
[[event]]
id = "candidate_line"
trigger = "yearly"
chance = 1
when = { sex = "f" }
effects = [{ stress = 1 }]
text = "{name} has a memory."
"#,
    );
    let mut w = ck_characters::World {
        rules: events,
        personality: &rules().personality,
        genetics: &rules().genetics,
        lifecycle: &data,
        seed: 0,
        populations: &pops,
        archive: &mut archive,
        logs: &mut logs,
    };
    let mut store = store_of(vec![person(
        1,
        Sex::Male,
        date(728, 10, 9),
        locator("tara", 0),
        "",
    )]);
    let result = store.run_birthdays(&mut w, today());
    assert!(matches!(result, Err(EventError::Log(_))), "{result:?}");
    // The candidates stand.
    assert!(store.iter().any(|c| c.sex == Sex::Female && c.id > 1));
}

#[test]
fn a_monk_who_gains_latinist_in_the_past_gets_the_higher_latin_and_the_role_alone_the_lower() {
    let events = events_from(
        r#"
[[event]]
id = "learned"
trigger = "yearly"
chance = 1
effects = [{ grant = "latinist" }]
text = "{name} learned Latin."
"#,
    );
    let pops = Pops::new().pop("clonard", 0, "clergy", "ulaid", 1_000_000);
    let mut env = Env::new("latin");
    let mut store = CharacterStore::default();
    let build = |store: &mut CharacterStore, env: &mut Env, quiet: bool, key: &str| {
        let events = if quiet { &rules().events } else { events };
        let mut asked = GenerateRequest::new(
            locator("clonard", 0),
            Sex::Male,
            Birth::On(date(723, 5, 5)),
            key,
            today(),
        );
        asked.role = Some("monk".into());
        let made = store
            .generate(&mut world_with(events, shipped(), env, &pops, 4), &asked)
            .expect("generated");
        store.get(made.id).expect("live").clone()
    };
    let learned = build(&mut store, &mut env, false, "learned");
    assert!(learned.grade("latinist") > 0);
    let latin = learned.life.languages["latin"];
    let (monk, latinist) = (
        shipped().generator.languages.latin_by_office["monk"],
        shipped().generator.languages.latinist,
    );
    assert!((latinist.low..=latinist.high).contains(&latin), "{latin}");
    assert!(latin > monk.high, "the higher of the two sources stands");
    // The same character without the craft has only what its role gives, and Irish is its mother tongue, never a second language.
    let plain = build(&mut store, &mut env, true, "plain");
    assert_eq!(plain.grade("latinist"), 0);
    let latin = plain.life.languages["latin"];
    assert!((monk.low..=monk.high).contains(&latin), "{latin}");
    assert!(!plain.life.languages.contains_key("old_irish"));
    assert_eq!(
        (plain.life.tongue.as_str(), plain.life.dialect.as_str()),
        ("old_irish", "irish")
    );
    // A role with no Latin has none (in a world with no events, in which no craft is gained).
    let mut asked = GenerateRequest::new(
        locator("clonard", 0),
        Sex::Male,
        Birth::On(date(723, 5, 5)),
        "herd",
        today(),
    );
    asked.role = Some("herdsman".into());
    let quiet = events_from("");
    let made = store
        .generate(
            &mut world_with(quiet, shipped(), &mut env, &pops, 4),
            &asked,
        )
        .expect("generated");
    assert!(store.get(made.id).expect("live").life.languages.is_empty());
}

/// The share of `of` among `sample`, in ppb.
fn share(
    sample: &[&ck_characters::Character],
    of: impl Fn(&ck_characters::Character) -> bool,
) -> u64 {
    sample.iter().filter(|c| of(c)).count() as u64 * u64::from(PPB) / sample.len() as u64
}

fn within(rate: u64, reference: ck_economy::events::Reference, what: &str) {
    let (target, band) = (u64::from(reference.rate_ppb), u64::from(reference.band_ppb));
    assert!(
        rate.abs_diff(target) <= band,
        "{what}: {} per mille is outside {} +- {}",
        rate / 1_000_000,
        target / 1_000_000,
        band / 1_000_000
    );
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "one sample of three thousand men and every reference rate read from it"
)]
fn the_reference_rates_hold_for_a_thousand_men_of_forty_five_in_each_class() {
    let pops = Pops::new()
        .pop("tara", 0, "noble", "ulaid", 100_000_000)
        .pop("clonard", 0, "clergy", "ulaid", 100_000_000)
        .pop("farm", 0, "peasant", "ulaid", 100_000_000);
    let mut env = Env::new("reference");
    let mut store = CharacterStore::default();
    let mut make = |place: &str, n: u32| {
        let mut ids = Vec::new();
        for i in 0..n {
            let asked = GenerateRequest::new(
                locator(place, 0),
                Sex::Male,
                Birth::Between(date(722, 10, 10), date(723, 10, 9)),
                &format!("{place}{i}"),
                today(),
            );
            ids.push(
                store
                    .generate(&mut world(shipped(), &mut env, &pops, 768), &asked)
                    .expect("generated")
                    .id,
            );
        }
        ids
    };
    let noble = make("tara", 1000);
    let clergy = make("clonard", 1000);
    let peasant = make("farm", 1000);
    let pick = |ids: &[u64]| -> Vec<&ck_characters::Character> {
        ids.iter().map(|id| store.get(*id).expect("live")).collect()
    };
    let (noble, clergy, peasant) = (pick(&noble), pick(&clergy), pick(&peasant));
    let reference = &shipped().generator.reference;
    within(
        share(&noble, |c| c.grade("veteran") > 0),
        reference["veteran_noble_men_45"],
        "veteran noble men",
    );
    within(
        share(&clergy, |c| c.grade("scribe") > 0),
        reference["scribe_clergy_men_45"],
        "scribe clergy",
    );
    within(
        share(&clergy, |c| c.grade("latinist") > 0),
        reference["latinist_clergy_men_45"],
        "latinist clergy",
    );
    within(
        share(&noble, |c| c.grade("melancholy") > 0),
        reference["melancholy_noble_men_45"],
        "melancholy noble men",
    );
    within(
        share(&clergy, |c| c.grade("melancholy") > 0),
        reference["melancholy_clergy_men_45"],
        "melancholy clergy",
    );
    within(
        share(&noble, |c| c.grade("rage_fits") > 0),
        reference["rage_fits_noble_men_45"],
        "rage fits noble men",
    );
    within(
        share(&clergy, |c| c.grade("recluse") > 0),
        reference["recluse_clergy_men_45"],
        "recluse clergy",
    );
    within(
        share(&peasant, |c| c.grade("drunkard") > 0),
        reference["drunkard_peasant_men_45"],
        "drunkard peasant men",
    );
    let everyone: Vec<_> = noble
        .iter()
        .chain(&clergy)
        .chain(&peasant)
        .copied()
        .collect();
    within(
        share(&everyone, |c| c.grade("madness") > 0),
        reference["madness_any_men_45"],
        "madness",
    );
    // Orientation of lay characters.
    let lay: Vec<_> = noble.iter().chain(&peasant).copied().collect();
    let o = &shipped().generator.orientation;
    for (n, which) in [
        ck_characters::Orientation::Straight,
        ck_characters::Orientation::Gay,
        ck_characters::Orientation::Bisexual,
        ck_characters::Orientation::Asexual,
    ]
    .into_iter()
    .enumerate()
    {
        let rate = share(&lay, |c| c.ties.orientation == which);
        assert!(
            rate.abs_diff(u64::from(o.rates_ppb[n])) <= u64::from(o.band_ppb),
            "{which:?}: {rate}"
        );
    }
    assert_whole(&store, &env, &pops);
}

#[test]
fn the_generator_sources_use_no_floating_point() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/generator");
    for entry in std::fs::read_dir(dir).expect("sources") {
        let path = entry.expect("entry").path();
        let text = std::fs::read_to_string(&path).expect("source");
        assert!(
            text.contains("#![deny(clippy::float_arithmetic)]"),
            "{path:?}"
        );
        for line in text
            .lines()
            .filter(|line| !line.trim_start().starts_with("//"))
        {
            assert!(
                !line.contains("f64") && !line.contains("f32"),
                "{path:?}: {line}"
            );
        }
    }
}
