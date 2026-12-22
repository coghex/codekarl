//! Population cells, disability, coming of age, deaths and refused commits.

use super::*;

#[test]
fn character_population_cell_uses_exact_age_sex_and_disability() {
    use ck_economy::population::{Sex as PopSex, Stage};
    let mut c = person(1, date(753, 10, 10), "home", Sex::Female);
    assert_eq!(
        c.population_cell(date(768, 10, 9)).unwrap().stage,
        Stage::Child
    );
    c.life.disability.disabled = true;
    let cell = c.population_cell(date(768, 10, 10)).unwrap();
    assert_eq!(cell.sex, PopSex::Woman);
    assert_eq!(cell.stage, Stage::Disabled);
}

#[test]
fn census_counts_named_cells_by_pop_and_sex() {
    let mut child = person(1, date(760, 1, 1), "a", Sex::Female);
    child.life.disability.childhood_mark = true;
    let adult = person(2, date(740, 1, 1), "a", Sex::Male);
    let elder = person(3, date(700, 1, 1), "b", Sex::Female);
    let census = store_of(vec![child, adult, elder])
        .population_census(date(768, 1, 1))
        .unwrap();
    assert_eq!(census[&locator("a")].women.children, 1);
    assert_eq!(census[&locator("a")].women.marked_children, 1);
    assert_eq!(census[&locator("a")].men.adults, 1);
    assert_eq!(census[&locator("b")].women.elders, 1);
}

#[test]
fn named_rickets_mark_follows_todays_status_and_survives_reload() {
    let child = person(1, date(760, 1, 1), "a", Sex::Female);
    let mut store = store_of(vec![child]);
    let mut pops = Pops::new();
    let day = date(768, 1, 1);
    let food = &rules().food_energy;
    for seed in 0..2000 {
        store.run_named_rickets(&pops, food, seed, day).unwrap();
    }
    assert!(!store.get(1).unwrap().life.pelvis_mark);
    pops.vitamin_d_pm = 399;
    for seed in 0..10000 {
        store.run_named_rickets(&pops, food, seed, day).unwrap();
        if store.get(1).unwrap().life.pelvis_mark {
            break;
        }
    }
    assert!(store.get(1).unwrap().life.pelvis_mark);
    let mut bytes = Vec::new();
    store.encode(&mut bytes).unwrap();
    let restored = CharacterStore::decode(&mut ck_sim::Reader::new(&bytes)).unwrap();
    assert!(restored.get(1).unwrap().life.pelvis_mark);
}

#[test]
fn marked_named_child_crosses_once_and_remains_disabled_after_reload() {
    let mut child = person(1, date(753, 10, 10), "a", Sex::Female);
    child.life.disability.childhood_mark = true;
    let mut store = store_of(vec![child]);
    let pops = Pops::new();
    let mut env = Env::new("age-crossing");
    let day = date(768, 10, 10);
    store.run_named_age_crossings(&pops, day).unwrap();
    assert_eq!(pops.calls(), ["age Child Disabled true"]);
    let c = get(&store, 1);
    assert!(c.life.disability.disabled);
    assert!(!c.life.disability.childhood_mark);
    let mut bytes = Vec::new();
    store.encode(&mut bytes).unwrap();
    let mut restored = CharacterStore::from_bytes(&bytes).unwrap();
    restored
        .run_pre_economy(
            &mut world(quiet(), &rules().lifecycle, &mut env, &pops),
            day,
            &Pressure::new(),
        )
        .unwrap();
    assert_eq!(pops.calls(), ["age Child Disabled true"]);
}

#[test]
fn opening_cells_do_not_cross_again_on_the_opening_birthday() {
    let mut store = store_of(vec![person(1, date(753, 10, 10), "a", Sex::Female)]);
    let day = date(768, 10, 10);
    store.mark_opening_population_cells(day);
    let pops = Pops::new();
    let mut env = Env::new("opening-crossing");
    store
        .run_pre_economy(
            &mut world(quiet(), &rules().lifecycle, &mut env, &pops),
            day,
            &Pressure::new(),
        )
        .unwrap();
    assert!(pops.calls().is_empty());
}

// --- Coming of age ----------------------------------------------------------------------------------------------------------

#[test]
fn a_character_comes_of_age_once_on_the_birthday_of_its_subgroup_and_sex() {
    // Gaelic (the Irish pops) 17 and 14, English 15 and 12.
    let lifecycle = &rules().lifecycle;
    for (place, sex, majority) in [
        ("a", Sex::Male, 17),
        ("a", Sex::Female, 14),
        ("e", Sex::Male, 15),
        ("e", Sex::Female, 12),
    ] {
        let born = date(740, 5, 5);
        let mut store = store_of(vec![person(1, born, place, sex)]);
        let pops = Pops::new();
        let mut env = Env::new(&format!("age-{place}-{majority}"));
        let came = |env: &Env| {
            env.lines(1)
                .iter()
                .filter(|line| line.as_str() == "c1 came of age.")
                .count()
        };
        for years in 1..=majority + 3 {
            store
                .run_birthdays(
                    &mut world(&rules().events, lifecycle, &mut env, &pops),
                    date(740 + years, 5, 5),
                )
                .expect("birthdays");
            let expected = usize::from(years >= majority);
            assert_eq!(came(&env), expected, "{place} {sex:?} at {years}");
        }
        // Not on any other day of the year.
        store
            .run_birthdays(
                &mut world(&rules().events, lifecycle, &mut env, &pops),
                date(740 + majority + 4, 5, 6),
            )
            .expect("birthdays");
        assert_eq!(came(&env), 1);
    }
}

#[test]
fn a_character_created_of_age_never_comes_of_age() {
    let lifecycle = &rules().lifecycle;
    let mut store = store_of(vec![person(1, date(700, 5, 5), "a", Sex::Male)]);
    let pops = Pops::new();
    let mut env = Env::new("never");
    for years in 60..65 {
        store
            .run_birthdays(
                &mut world(&rules().events, lifecycle, &mut env, &pops),
                date(700 + years, 5, 5),
            )
            .expect("birthdays");
    }
    assert!(!env.lines(1).iter().any(|line| line.contains("came of age")));
}

// --- Death ------------------------------------------------------------------------------------------------------------------

#[test]
fn death_is_certain_at_the_105th_birthday_once_before_the_monthly_roll_and_for_a_character_found_older()
 {
    let lifecycle = &rules().lifecycle;
    // A is 105 on 805-3-1, which is a 1st; B was already older when found; C is 104.
    let mut a = person(1, date(700, 3, 1), "a", Sex::Male);
    a.name = "Alpha".into();
    let b = person(2, date(690, 1, 1), "a", Sex::Female);
    let c = person(3, date(700, 6, 1), "a", Sex::Male);
    let mut store = store_of(vec![a, b, c]);
    let pops = Pops::new();
    let mut env = Env::new("certain");
    // No pressure on the pop: nothing but certain death can kill C on the 1st.
    let pressure = Pressure::from([(locator("a"), 0)]);
    store
        .run_pre_economy(
            &mut world(quiet(), lifecycle, &mut env, &pops),
            date(805, 3, 1),
            &pressure,
        )
        .expect("the 1st");
    assert!(store.get(1).is_none() && store.get(2).is_none());
    assert!(store.get(3).is_some(), "104 is not certain");
    for id in [1, 2] {
        let record = env.archive.get(id).expect("read").expect("archived");
        assert_eq!(record.death, Some(date(805, 3, 1)));
        assert_eq!(record.life.death_cause.as_deref(), Some("age"));
    }
    assert_eq!(env.lines(1), ["Alpha died in old age."], "once");
    assert_eq!(env.lines(2), ["c2 died in old age."]);
    // Each death removed one head, counted once, as an adult.
    assert_eq!(pops.calls(), ["death a adult", "death a adult"]);
}

#[test]
fn the_monthly_age_roll_does_not_use_the_historical_all_cause_curve() {
    let mut lifecycle = rules().lifecycle.clone();
    lifecycle.death.live_age_ppb = 1_000_000_000;
    // Ages 1, 10, 40 and 70. The live age cause only applies to the last person,
    // even under pressure that would have made the historical all-cause curve fatal.
    let mut store = store_of(vec![
        person(1, date(798, 6, 1), "a", Sex::Female),
        person(2, date(789, 6, 1), "a", Sex::Male),
        person(3, date(759, 6, 1), "a", Sex::Female),
        person(4, date(729, 6, 1), "a", Sex::Male),
    ]);
    let pops = Pops::new();
    let mut env = Env::new("lines");
    let pressure = Pressure::from([(locator("a"), 1_000_000_000_000_000)]);
    store
        .run_monthly_deaths(
            &mut world(quiet(), &lifecycle, &mut env, &pops),
            date(800, 1, 1),
            &pressure,
        )
        .expect("the monthly roll");
    assert_eq!(store.iter().count(), 3);
    assert!(env.lines(1).is_empty() && env.lines(2).is_empty() && env.lines(3).is_empty());
    assert_eq!(env.lines(4), ["c4 died in old age."]);
    assert_eq!(
        env.archive
            .get(4)
            .unwrap()
            .unwrap()
            .life
            .death_cause
            .as_deref(),
        Some("age")
    );
    assert_eq!(pops.calls(), ["death a adult"]);
}

#[test]
fn the_annual_chance_reads_the_characters_own_values_and_its_pops_pressure() {
    let lifecycle = &rules().lifecycle;
    let today = date(800, 1, 1);
    let mut man = person(1, date(759, 6, 1), "a", Sex::Male);
    let chance = |c: &Character, pressure: &Pressure| {
        CharacterStore::annual_death_ppb(c, &rules().genetics, lifecycle, pressure, today)
            .expect("chance")
    };
    assert_eq!(chance(&man, &Pressure::new()), 9_828_427, "age 40, neutral");
    // K comes from the character's pop.
    let pressure = Pressure::from([(locator("a"), 2_000_000_000)]);
    assert_eq!(chance(&man, &pressure), 19_656_854);
    let elsewhere = Pressure::from([(locator("m"), 2_000_000_000)]);
    assert_eq!(chance(&man, &elsewhere), 9_828_427);
    // Constitution (4th stat from the end) scales the base term, longevity the old-age term, both floored at 0.3.
    man.genetics.value[7] = 14_000;
    assert_eq!(chance(&man, &Pressure::new()), 8_708_427);
    man.genetics.value[7] = 40_000;
    assert_eq!(chance(&man, &Pressure::new()), 4_928_427);
    let mut old = person(2, date(719, 6, 1), "a", Sex::Male);
    old.genetics.value[6] = 3_000;
    assert_eq!(chance(&old, &Pressure::new()), 129_188_046);
    old.genetics.value[6] = 40_000;
    assert_eq!(chance(&old, &Pressure::new()), 34_152_899);
}

#[test]
fn an_archive_failure_refuses_a_death_with_nothing_changed_and_the_next_pass_tries_again() {
    let lifecycle = &rules().lifecycle;
    let mut store = store_of(vec![person(1, date(690, 1, 1), "a", Sex::Male)]);
    let before = store.to_bytes().expect("encode");
    let pops = Pops::new();
    let mut logs = LifeLog::open(path("flaky-archive-logs")).expect("logs");
    let mut archive = FlakyArchive {
        inner: Archive::open(path("flaky-archive-arch")).expect("archive"),
        armed: true,
    };
    {
        let mut world = World {
            rules: quiet(),
            personality: &rules().personality,
            genetics: &rules().genetics,
            lifecycle,
            seed: 7,
            populations: &pops,
            archive: &mut archive,
            logs: &mut logs,
        };
        let error = store
            .run_certain_deaths(&mut world, date(800, 1, 1))
            .unwrap_err();
        assert!(matches!(error, EventError::Archive(_)), "{error:?}");
    }
    assert_eq!(store.to_bytes().expect("encode"), before, "nothing changed");
    assert_eq!(
        pops.calls(),
        ["death a adult", "restored"],
        "the head was put back"
    );
    assert!(logs.read(1).expect("log").is_empty(), "no line was written");
    archive.armed = false;
    let mut world = World {
        rules: quiet(),
        personality: &rules().personality,
        genetics: &rules().genetics,
        lifecycle,
        seed: 7,
        populations: &pops,
        archive: &mut archive,
        logs: &mut logs,
    };
    store
        .run_certain_deaths(&mut world, date(800, 2, 1))
        .expect("the next pass");
    assert!(store.get(1).is_none());
    assert_eq!(pops.calls(), ["death a adult", "restored", "death a adult"]);
}

#[test]
fn hourly_deaths_use_the_birth_hour_and_record_the_selected_cause_once() {
    let birth = GameTime::from_date(Date {
        year: 695,
        month: 1,
        day: 1,
        hour: 8,
    })
    .unwrap();
    let mut store = store_of(vec![person(1, birth, "a", Sex::Male)]);
    let pops = Pops::new();
    let mut logs = LifeLog::open(path("hourly-death-logs")).unwrap();
    let mut archive = Archive::open(path("hourly-death-archive")).unwrap();
    let mut world = World {
        rules: quiet(),
        personality: &rules().personality,
        genetics: &rules().genetics,
        lifecycle: &rules().lifecycle,
        seed: 7,
        populations: &pops,
        archive: &mut archive,
        logs: &mut logs,
    };
    let odds = BTreeMap::from([(1, vec![])]);
    let hour = |hour| {
        GameTime::from_date(Date {
            year: 800,
            month: 1,
            day: 1,
            hour,
        })
        .unwrap()
    };
    store.run_hourly_deaths(&mut world, hour(7), &odds).unwrap();
    assert!(store.get(1).is_some());
    store.run_hourly_deaths(&mut world, hour(8), &odds).unwrap();
    assert!(store.get(1).is_none());
    assert_eq!(
        world
            .archive
            .get(1)
            .unwrap()
            .unwrap()
            .life
            .death_cause
            .as_deref(),
        Some("age")
    );
    assert_eq!(pops.calls(), ["death a adult"]);
}

#[test]
fn hourly_cause_is_archived_and_missing_odds_refuse_the_whole_pass() {
    let mut store = store_of(vec![person(1, date(780, 1, 1), "a", Sex::Male)]);
    let pops = Pops::new();
    let mut logs = LifeLog::open(path("hourly-cause-logs")).unwrap();
    let mut archive = Archive::open(path("hourly-cause-archive")).unwrap();
    let mut world = World {
        rules: quiet(),
        personality: &rules().personality,
        genetics: &rules().genetics,
        lifecycle: &rules().lifecycle,
        seed: 7,
        populations: &pops,
        archive: &mut archive,
        logs: &mut logs,
    };
    assert!(
        store
            .run_hourly_deaths(&mut world, date(800, 1, 1), &BTreeMap::new())
            .is_err()
    );
    assert!(store.get(1).is_some());
    assert!(pops.calls().is_empty());
    let odds = BTreeMap::from([(
        1,
        vec![("cold".into(), ck_sim::exact_ratio::ExactRatio::ONE)],
    )]);
    store
        .run_hourly_deaths(&mut world, date(800, 1, 1), &odds)
        .unwrap();
    assert_eq!(
        world
            .archive
            .get(1)
            .unwrap()
            .unwrap()
            .life
            .death_cause
            .as_deref(),
        Some("cold")
    );
    assert_eq!(pops.calls(), ["death a adult"]);
}

// --- The review's findings ---------------------------------------------------------------------------------------------------

#[test]
fn the_live_chance_reads_the_shown_weight_against_the_base_weight() {
    // CK-367 §3a: the shown weight (the stored one) against the base weight, the genetic roll and a woman's offset together. A woman
    // at her base weight is not an extreme, whatever the offset; one who has fallen below 80% of it is. A man risen above 125% is
    // obese, which the body rules handle (CK-459 §3.3): the old high-weight multiplier is gone.
    let lifecycle = &rules().lifecycle;
    let today = date(800, 1, 1);
    let chance = |c: &Character| {
        CharacterStore::annual_death_ppb(c, &rules().genetics, lifecycle, &Pressure::new(), today)
            .expect("chance")
    };
    let mut woman = person(1, date(759, 6, 1), "a", Sex::Female);
    let base = woman.base_weight(&rules().genetics);
    assert!(base < 70_000, "the woman's offset lowers her base: {base}");
    assert_eq!(chance(&woman), 9_828_427, "at her base weight");
    woman.life.weight = base * 79 / 100;
    assert_eq!(chance(&woman), 11_794_112, "x1.2 of 9,828,427 below 80%");
    woman.life.weight = base * 80 / 100;
    assert_eq!(chance(&woman), 9_828_427, "exactly 80% is not an extreme");
    let mut man = person(2, date(759, 6, 1), "a", Sex::Male);
    assert_eq!(chance(&man), 9_828_427);
    man.life.weight = 70_000 * 126 / 100;
    assert_eq!(
        chance(&man),
        9_828_427,
        "above 125% is obesity, not an extreme"
    );
    man.life.weight = 70_000 * 150 / 100;
    assert_eq!(chance(&man), 9_828_427, "and no step beyond it");
}

#[test]
fn a_refused_head_change_leaves_the_character_whole_on_every_death_path() {
    let mut lifecycle = rules().lifecycle.clone();
    lifecycle.death.live_age_ppb = 1_000_000_000;
    lifecycle.death.live_age_from = 0;
    lifecycle.death.live_exponent = vec![ck_economy::bigint::Big::new(1_000_000_000); 106];
    let refusing = Pops {
        refuse_heads: true,
        ..Pops::new()
    };
    let fatal = fatal_events();
    for (tag, path) in [
        ("certain", 0),
        ("monthly", 1),
        ("fatal", 2),
        ("explicit", 3),
    ] {
        let mut store = store_of(vec![person(1, date(690, 1, 1), "a", Sex::Male)]);
        let before = store.to_bytes().expect("encode");
        let mut env = Env::new(&format!("refused-head-{tag}"));
        let events = if path == 2 { &fatal } else { quiet() };
        let mut world = world(events, &lifecycle, &mut env, &refusing);
        let today = date(800, 1, 1);
        let result = match path {
            0 => store.run_certain_deaths(&mut world, today),
            1 => {
                // The monthly roll for a character under the terminal age, certain to succeed.
                let mut young = store_of(vec![person(1, date(759, 6, 1), "a", Sex::Male)]);
                let pressure = Pressure::from([(locator("a"), 1_000_000_000_000_000)]);
                let result = young.run_monthly_deaths(&mut world, today, &pressure);
                assert!(young.get(1).is_some(), "{tag}");
                result
            }
            2 => store.report_happening(&mut world, 1, "test", today),
            _ => store.die_with_events(&mut world, 1, today, "fever"),
        };
        let error = result.unwrap_err();
        assert!(matches!(error, EventError::Rules(_)), "{tag}: {error:?}");
        if path != 1 {
            assert_eq!(store.to_bytes().expect("encode"), before, "{tag}");
            assert!(store.get(1).is_some(), "{tag}");
        }
        assert!(env.archive.get(1).unwrap().is_none(), "{tag}: not archived");
        assert!(env.lines(1).is_empty(), "{tag}: no line");
    }
}

/// A world with one event: a fatal one on the happening `test`.
fn fatal_events() -> EventRules {
    let pop_types: Vec<&str> = rules().pop_types.iter().map(|p| p.id.as_str()).collect();
    EventRules::parse(
        "character-events.toml",
        r#"
[[event]]
id = "fatal"
trigger = "happening:test"
chance = 1
effects = [{ die = "fever" }]
text = "{name} died of a fever."
"#,
        "attributes-skills.toml",
        &std::fs::read_to_string(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../assets/game/events/attributes-skills.toml"),
        )
        .expect("shipped data"),
        &Registry {
            peoples: &rules().peoples,
            genetics: &rules().genetics,
            pop_types: &pop_types,
        },
    )
    .expect("a world with one fatal event")
}

/// An archive whose first append fails and whose later ones succeed, counting the attempts.
struct FailOnce {
    inner: Archive,
    attempts: u32,
}

impl ArchiveSink for FailOnce {
    fn append(&mut self, record: &Character) -> io::Result<()> {
        self.attempts += 1;
        if self.attempts == 1 {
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

#[test]
fn a_certain_death_refused_on_the_1st_is_not_rolled_again_in_the_monthly_pass() {
    let lifecycle = &rules().lifecycle;
    // 105 on 805-3-1, a 1st: the certain path's one attempt fails; the monthly pass must not make a second.
    let mut store = store_of(vec![person(1, date(700, 3, 1), "a", Sex::Male)]);
    let pops = Pops::new();
    let mut logs = LifeLog::open(path("fail-once-logs")).expect("logs");
    let mut archive = FailOnce {
        inner: Archive::open(path("fail-once-arch")).expect("archive"),
        attempts: 0,
    };
    let mut world = World {
        rules: quiet(),
        personality: &rules().personality,
        genetics: &rules().genetics,
        lifecycle,
        seed: 7,
        populations: &pops,
        archive: &mut archive,
        logs: &mut logs,
    };
    let error = store
        .run_pre_economy(&mut world, date(805, 3, 1), &Pressure::new())
        .unwrap_err();
    assert!(matches!(error, EventError::Archive(_)), "{error:?}");
    assert!(store.get(1).is_some(), "refused, so alive");
    assert_eq!(archive.attempts, 1, "one attempt, not two");
    // The next pre-economy phase tries again and the death commits.
    let mut world = World {
        rules: quiet(),
        personality: &rules().personality,
        genetics: &rules().genetics,
        lifecycle,
        seed: 7,
        populations: &pops,
        archive: &mut archive,
        logs: &mut logs,
    };
    store
        .run_pre_economy(&mut world, date(805, 3, 2), &Pressure::new())
        .expect("the next day");
    assert!(store.get(1).is_none());
    assert_eq!(archive.attempts, 2);
}

#[test]
fn a_warm_archive_reader_does_not_publish_a_death_to_a_detached_file() {
    let target = path("warm-archive-death");
    let detached = path("warm-archive-detached");
    let mut archive = Archive::open(&target).unwrap();
    let mut old = person(2, date(690, 1, 1), "a", Sex::Male);
    old.death = Some(date(750, 1, 1));
    archive.append(&old).unwrap();
    archive.begin_scope();
    assert!(archive.get(2).unwrap().is_some());
    std::fs::rename(&target, &detached).unwrap();
    let bytes = std::fs::read(&detached).unwrap();
    let mut store = store_of(vec![person(1, date(690, 1, 1), "a", Sex::Male)]);
    let before = store.to_bytes().unwrap();
    let pops = Pops::new();
    let mut logs = LifeLog::open(path("warm-archive-logs")).unwrap();
    let mut world = World {
        rules: quiet(),
        personality: &rules().personality,
        genetics: &rules().genetics,
        lifecycle: &rules().lifecycle,
        seed: 7,
        populations: &pops,
        archive: &mut archive,
        logs: &mut logs,
    };
    assert!(matches!(
        store.run_certain_deaths(&mut world, date(800, 1, 1)),
        Err(EventError::Archive(_))
    ));
    assert_eq!(store.to_bytes().unwrap(), before);
    assert_eq!(pops.calls(), ["death a adult", "restored"]);
    assert_eq!(std::fs::read(detached).unwrap(), bytes);
    assert!(!target.exists());
}
