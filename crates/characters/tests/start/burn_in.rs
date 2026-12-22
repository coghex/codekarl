//! Burn-in, known strands, advancement and determinism.

use super::*;

#[test]
fn the_burn_in_runs_every_year_once_for_everyone_and_makes_and_removes_no_one() {
    let s = go("burn");
    // Lines dated 753-767 exist: the years of the burn-in, in their own years; and the pasts ended at 752 (nothing is dated twice a year
    // by the yearly stage: the stages of a year run on one birthday of it).
    let mut in_burn_in = 0;
    let mut after_start = 0;
    for c in s.store.iter() {
        for line in s.env.logs.read(c.id).expect("a log") {
            let year = year_of(line.date);
            if (753..=767).contains(&year) {
                in_burn_in += 1;
            }
            if line.date > start_day() {
                after_start += 1;
            }
        }
    }
    assert!(in_burn_in > 0, "events accumulate over the burn-in");
    assert_eq!(after_start, 0, "nothing is dated after the start");
    // A second run of the burn-in over the same characters changes who is alive and who is archived in no way: no deaths and no births.
    let mut s = s;
    let before: Vec<u64> = s.store.iter().map(|c| c.id).collect();
    let archived_before = s.env.archived_ids();
    {
        let mut w = world(shipped(), &mut s.env, &s.pops, 1);
        s.store
            .run_start_burn_in(&mut w, start_day())
            .expect("the burn-in");
    }
    assert_eq!(
        s.store.iter().map(|c| c.id).collect::<Vec<_>>(),
        before,
        "no one was born or died"
    );
    assert_eq!(s.env.archived_ids(), archived_before, "no one was archived");
    // Strands accumulate between characters who live near each other.
    let linked = s.store.iter().filter(|c| !c.ties.links.is_empty()).count();
    assert!(linked > 0, "strands were made");
}

#[test]
fn a_generated_past_stops_at_the_end_of_752_and_the_burn_in_runs_the_rest() {
    let pops = pops(400);
    let mut env = Env::new("past");
    let mut store = CharacterStore::default();
    store.begin_start(date(753, 1, 1));
    let id = {
        let mut w = world(shipped(), &mut env, &pops, 3);
        let mut request = ck_characters::generator::GenerateRequest::new(
            locator("court", 0),
            Sex::Male,
            ck_characters::generator::Birth::On(date(700, 3, 3)),
            "old",
            start_day(),
        );
        request.house = "ui_x".to_owned();
        store.generate(&mut w, &request).expect("a generation").id
    };
    store.end_start();
    let last = env
        .logs
        .read(id)
        .expect("a log")
        .iter()
        .map(|line| line.date)
        .max();
    assert!(
        last.is_some_and(|day| day < date(753, 1, 1)),
        "{last:?}: the generated past ended with 752"
    );
    // A character born after 752 has no past at all.
    let mut w = world(shipped(), &mut env, &pops, 3);
    store.begin_start(date(753, 1, 1));
    let young = ck_characters::generator::GenerateRequest::new(
        locator("court", 0),
        Sex::Female,
        ck_characters::generator::Birth::On(date(760, 1, 1)),
        "young",
        start_day(),
    );
    let young_id = store.generate(&mut w, &young).expect("a generation").id;
    store.end_start();
    assert!(env.logs.read(young_id).expect("a log").is_empty());
    // The burn-in then runs 753-767 for the first and skips the second until its first birthday.
    {
        let mut w = world(shipped(), &mut env, &pops, 3);
        store
            .run_start_burn_in(&mut w, start_day())
            .expect("the burn-in");
    }
    let lines = env.logs.read(id).expect("a log");
    assert!(
        lines
            .iter()
            .any(|line| (753..=767).contains(&year_of(line.date)))
    );
    assert!(lines.iter().all(|line| line.date < start_day()));
    assert!(
        env.logs
            .read(young_id)
            .expect("a log")
            .iter()
            .all(|line| year_of(line.date) >= 761)
    );
}

#[test]
fn the_known_strands_hold_between_live_characters_and_a_dead_ones_is_in_its_archived_record() {
    let s = go("strands");
    let (abbot, isle1) = (live(&s, "Zzabbot"), live(&s, "isle1"));
    // Between two live characters: the authored strength, on both members (a rivalry is a bond), whatever the burn-in made.
    assert_eq!(abbot.ties.strength(isle1.id, "rival"), 2);
    assert_eq!(isle1.ties.strength(abbot.id, "rival"), 2);
    // With a dead one: written into its archived record when it was appended (read back through a real reopen), with no second record, and the
    // living partner holds nothing of it (a history, not a bond).
    let reopened = Archive::open(s.env.archive_path()).expect("reopens");
    let may_id = named(&s, "Zzmay").id;
    let may = reopened.get(may_id).expect("readable").expect("held");
    assert_eq!(may.ties.strength(abbot.id, "rival"), 3);
    assert_eq!(abbot.ties.strength(may_id, "rival"), 0);
    assert_eq!(reopened.ids().filter(|id| *id == may_id).count(), 1);
    assert_eq!(
        s.report.strands, 1,
        "only the strand between two live characters was set after the burn-in"
    );
}

#[test]
fn two_starts_on_one_seed_are_the_same_and_another_seed_differs() {
    let (a, b, c) = (
        started("det-a", 11, 400, false).expect("a start"),
        started("det-b", 11, 400, false).expect("a start"),
        started("det-c", 12, 400, false).expect("a start"),
    );
    let digest = |s: &Started| {
        let mut bytes = s.store.to_bytes().expect("encodes");
        for id in s.env.archived_ids() {
            bytes.extend(
                s.env
                    .archive
                    .get(id)
                    .expect("readable")
                    .expect("held")
                    .to_bytes()
                    .expect("encodes"),
            );
        }
        for c in s.store.iter() {
            for line in s.env.logs.read(c.id).expect("a log") {
                bytes.extend(format!("{}:{:?}:{}", line.id, line.date, line.text).bytes());
            }
        }
        ck_sim::fnv1a(&bytes)
    };
    assert_eq!(
        digest(&a),
        digest(&b),
        "the same seed makes the same state, archive and dated logs"
    );
    assert_ne!(digest(&a), digest(&c), "another seed differs");
    assert_eq!(a.report, b.report);
}

/// The shipped events with one more: every year, everyone raises `madness` a grade, and a line says so.
fn events_with_fair_years() -> &'static ck_economy::EventRules {
    let mut text = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../assets/game/events/character-events.toml"),
    )
    .expect("the shipped events");
    text += "\n[[event]]\nid = \"tmp_fair_years\"\ntrigger = \"yearly\"\nwhen = {}\nchance = 1.0\neffects = [{ raise_grade = \"madness\" }]\ntext = \"{name} lost their wits ({grade}).\"\n";
    support::events_from(&text)
}

#[test]
fn an_excluded_trait_is_not_gained_during_the_start_and_leaves_no_effect_or_line() {
    let events = events_with_fair_years();
    let s =
        started_with("fair", 1, 100_000, false, &data(), (shipped(), events)).expect("the start");
    let lines_of = |c: &Character| -> Vec<String> {
        s.env
            .logs
            .read(c.id)
            .expect("a log")
            .into_iter()
            .map(|line| line.text)
            .collect()
    };
    let figures = [
        "Zzking", "Zzqueen", "Zzprince", "Zzabbot", "Zzking2", "isle1", "isle2", "hermit1",
    ];
    for name in figures {
        let c = live(&s, name);
        assert_eq!(c.grade("madness"), 0, "{name} is never given madness");
        assert!(
            !lines_of(&c)
                .iter()
                .any(|line| line.contains("lost their wits")),
            "{name} has no line of gaining it: {:?}",
            lines_of(&c)
        );
    }
    // The event is live for anyone who is not a real figure: generated characters lose their wits, and the lines say so.
    let others: Vec<&Character> = s
        .store
        .iter()
        .filter(|c| c.life.byname.is_empty() && !figures.contains(&c.name.as_str()))
        .collect();
    assert!(
        others.iter().any(|c| c.grade("beauty") > 0),
        "a generated character gains it"
    );
    assert!(others.iter().any(|c| {
        lines_of(c)
            .iter()
            .any(|line| line.contains("lost their wits"))
    }));
}

#[test]
fn a_craft_grade_a_figure_is_never_given_is_not_reached_by_advancement_and_leaves_no_line() {
    let mut events = support::rules().events.clone();
    events.craft_rise.rise_ppb = u32::MAX;
    let events: &'static ck_economy::EventRules = Box::leak(Box::new(events));
    let mut figures = men_of("crafter", "court", "m", 6, 738);
    for f in &mut figures {
        f.forced = "\"poet\"";
    }
    // The first three are never given `poet` at B or above; the others are the control.
    let (strict, free) = figures.split_at(3);
    let mut all: Vec<Fig> = strict.to_vec();
    all.extend(free.iter().cloned());
    let (research, load) = files(&all, &[], &[], "", EXCLUDED);
    let research = research.replacen(
        "forced = [\"poet\"]",
        "forced = [\"poet\"]\nexcluded = [\"poet:B\"]",
        3,
    );
    let data = FigureData::parse(&research, &load).expect("the data loads");
    let s =
        started_with("crafts", 1, 100_000, false, &data, (shipped(), events)).expect("the start");
    let rose = |c: &Character| -> usize {
        s.env
            .logs
            .read(c.id)
            .expect("a log")
            .iter()
            .filter(|line| line.text.contains("grew in skill as"))
            .count()
    };
    let (mut control_rose, mut control_grades) = (0, 0);
    for n in 0..6 {
        let c = live(&s, &format!("crafter{n}"));
        if n < 3 {
            assert_eq!(c.grade("poet"), 1, "crafter{n} stays at C");
            assert_eq!(rose(&c), 0, "no line of a rise it never had");
        } else {
            control_rose += rose(&c);
            control_grades += usize::from(c.grade("poet") > 1);
        }
    }
    assert!(
        control_rose > 0 && control_grades > 0,
        "advancement is live for those not excluded: {control_rose} {control_grades}"
    );
}

#[test]
fn strand_lines_name_a_character_by_its_derived_name_with_the_authored_genitive_or_the_pools() {
    let mut figures = figures();
    for f in &mut figures {
        if f.key == "king" {
            f.genitive = "Zzkings";
        }
    }
    let s =
        started_on("derived", 1, 400, false, &data_with(EXCLUDED, &figures)).expect("the start");
    let (mut authored, mut pool) = (0, 0);
    let pool_genitives: Vec<String> = shipped().pools["irish"]
        .men
        .iter()
        .map(|(_, g)| g.clone())
        .collect();
    for c in s.store.iter() {
        for line in s.env.logs.read(c.id).expect("a log") {
            // A line that names the king's son gives the patronymic with the king's authored genitive.
            authored += usize::from(line.text.contains("Zzprince mac Zzkings"));
            // A line that names a generated character gives its pool patronymic: `mac` and a genitive of the pool.
            pool += usize::from(
                pool_genitives
                    .iter()
                    .any(|g| line.text.contains(&format!(" mac {g} "))),
            );
        }
    }
    assert!(
        authored > 0,
        "a line names the king's son with the authored genitive"
    );
    assert!(
        pool > 0,
        "a line names a generated character with the pool's genitive"
    );
}
