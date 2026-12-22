//! Generated family histories, deaths, births and population charges.

use super::*;

/// A hundred men of the court (born 738 to 757) with no wife named: their households generate wives and children (CK-370 §5), on a pop with room for all of them.
fn sample() -> FigureData {
    let figures: Vec<Fig> = (0..100_u16)
        .map(|n| {
            let key: &'static str = Box::leak(format!("sample{n}").into_boxed_str());
            Fig {
                name: key,
                house: "ui_s",
                ..fig(key, "court", "noble", "m", 738 + n % 20)
            }
        })
        .collect();
    let (research, load) = files(&figures, &[], &[], "", EXCLUDED);
    FigureData::parse(&research, &load).expect("the sample loads")
}

fn sample_start(tag: &str, seed: u64, lifecycle: &'static ck_economy::LifeCycle) -> Started {
    let pops = pops(100_000);
    let mut env = Env::new(tag);
    let mut store = CharacterStore::default();
    let report = {
        let mut w = world(lifecycle, &mut env, &pops, seed);
        store
            .start_768(&mut w, &sample(), start_day())
            .expect("the sample start")
    };
    Started {
        store,
        env,
        pops,
        report,
    }
}

/// The records of the generated children of the sample's men, live and archived, and the men.
fn sample_children(s: &Started) -> (Vec<Character>, Vec<Character>) {
    let men: Vec<Character> = s
        .store
        .iter()
        .filter(|c| c.name.starts_with("sample"))
        .cloned()
        .collect();
    let ids: Vec<u64> = men.iter().map(|c| c.id).collect();
    let live = s.store.iter().filter(|c| ids.contains(&c.father)).cloned();
    let dead = s
        .env
        .archived_ids()
        .into_iter()
        .filter_map(|id| s.env.archive.get(id).expect("readable"))
        .filter(|c| ids.contains(&c.father));
    (men, live.chain(dead).collect())
}

#[test]
fn with_the_death_curve_on_generated_children_die_and_are_archived_dated_and_linked() {
    let s = sample_start("curve-on", 3, shipped());
    let (men, children) = sample_children(&s);
    assert_eq!(
        men.len(),
        100,
        "every figure is live: only the relatives die"
    );
    assert!(children.len() > 150, "a large sample: {}", children.len());
    let dead: Vec<&Character> = children.iter().filter(|c| c.death.is_some()).collect();
    let (dead_count, total) = (dead.len(), children.len());
    assert!(
        (20 * total..=45 * total).contains(&(100 * dead_count)),
        "{dead_count} of {total}: the share is outside 0.20 to 0.45"
    );
    for child in dead {
        let died = child.death.expect("a date");
        assert!(died >= child.birth && died <= start_day(), "{child:?}");
        assert!(child.archivable());
        assert!(s.store.get(child.id).is_none(), "archived, not live");
        let father = s.store.get(child.father).expect("a live father");
        assert!(father.children.contains(&child.id), "linked to its family");
        assert_eq!(
            support::record(&s.store, &s.env, child.id).death,
            child.death
        );
    }
}

#[test]
fn a_generated_wife_can_die_at_a_birth_and_is_archived_on_that_day() {
    let mut found = Vec::new();
    let mut wives = 0;
    for seed in 1..=4 {
        let s = sample_start(&format!("wives-{seed}"), seed, shipped());
        let (men, children) = sample_children(&s);
        let mut mothers: Vec<u64> = children.iter().map(|c| c.mother).collect();
        mothers.sort_unstable();
        mothers.dedup();
        for mother in mothers {
            wives += 1;
            let wife = support::record(&s.store, &s.env, mother);
            if wife.life.death_cause.as_deref() == Some("childbirth") {
                // Archived on the day of a delivery, with no child of hers born after it.
                let died = wife.death.expect("a date");
                let mine: Vec<&Character> =
                    children.iter().filter(|c| c.mother == mother).collect();
                assert!(
                    mine.iter().any(|c| c.birth == died),
                    "dated at a birth: {died:?}"
                );
                assert!(mine.iter().all(|c| c.birth <= died));
                assert!(s.store.get(mother).is_none());
                assert!(
                    men.iter().any(|m| m.spouses.contains(&mother)),
                    "still her husband's spouse"
                );
                found.push(mother);
            }
        }
    }
    assert!(wives > 100, "{wives}");
    assert!(
        !found.is_empty(),
        "a childbirth death is possible: none among {wives} wives"
    );
}

#[test]
fn with_the_death_curve_off_every_generated_relative_survives_as_in_the_first_draft() {
    let s = sample_start("curve-off", 3, without_relative_deaths());
    let (men, children) = sample_children(&s);
    assert_eq!(men.len(), 100);
    assert!(children.len() > 150);
    assert!(
        children
            .iter()
            .all(|c| c.death.is_none() && s.store.get(c.id).is_some()),
        "every child is live"
    );
    // Every wife is live too: no childbirth death.
    for child in &children {
        assert!(s.store.get(child.mother).is_some());
    }
    assert!(s.env.archived_ids().iter().all(|id| {
        let c = s.env.archive.get(*id).expect("readable").expect("held");
        c.life.death_cause.as_deref() != Some("childbirth")
    }));
}

#[test]
fn an_abroad_parent_never_rolls_a_death_and_has_no_pop_while_an_on_map_one_may_die() {
    let s = go("abroad-roll");
    let mut dead_on_map = 0;
    for name in [
        "isle1", "isle2", "isle3", "isle4", "isle5", "isle6", "Zzabbot",
    ] {
        let child = named(&s, name);
        for parent in [child.father, child.mother] {
            if support::record(&s.store, &s.env, parent).death.is_some() {
                dead_on_map += 1;
            }
        }
    }
    assert!(
        dead_on_map > 0,
        "the on-map control relatives die by the curve, with dates"
    );
    let reopened = Archive::open(s.env.archive_path()).expect("reopens");
    let mut abroad = 0;
    for name in ["eng1", "eng2", "eng3", "eng4", "eng5", "eng6"] {
        let child = named(&s, name);
        for parent in [child.father, child.mother] {
            let record = reopened.get(parent).expect("readable").expect("held");
            assert_eq!(
                record.life.departure,
                Departure::Abroad,
                "{name}'s parent is abroad: it never reached the curve"
            );
            assert_eq!(record.death, None, "no date");
            assert!(
                record.pop.place.is_empty(),
                "no on-map pop: {:?}",
                record.pop
            );
            assert!(record.archivable());
            // The family lookup resolves through it, and the canonical encoding keeps it.
            assert!(record.children.contains(&child.id));
            assert_eq!(support::record(&s.store, &s.env, parent), record);
            assert_eq!(
                Character::from_bytes(&record.to_bytes().expect("encodes")).expect("decodes"),
                record
            );
            abroad += 1;
        }
    }
    assert_eq!(abroad, 12);
    assert_eq!(s.report.abroad, 12);
}

/// Everyone made at the start, live and archived.
fn everyone(s: &Started) -> Vec<Character> {
    s.store.iter().cloned().chain(archived(s)).collect()
}

#[test]
fn a_spouse_a_slot_names_does_not_roll_and_an_unslotted_generated_wife_dies_at_her_first_delivery_when_forced()
 {
    // Every delivery kills the wife: the ruler's wife (named by the slot, made by his household) must live, and an unslotted man's wife dies at
    // her first delivery, on its day, with no later birth.
    let lifecycle = certain(|l| {
        l.generation_death.childbirth_ppb = ck_economy::genetics::PPB;
    });
    let mut figures = men_of("plain", "fort", "m", 20, 738);
    figures.push(Fig {
        name: "Zzking2",
        house: "ui_w",
        office: "ruler",
        ..fig("king2", "fort", "noble", "m", 738)
    });
    let s = started_with(
        "protected",
        1,
        100_000,
        true,
        &data_of(&figures, &[], FORT_SLOT),
        (lifecycle, &support::rules().events),
    )
    .expect("the start");
    let king2 = live(&s, "Zzking2");
    let wife = king2
        .spouses
        .iter()
        .find_map(|id| s.store.get(*id))
        .expect("the ruler's wife is alive");
    assert!(wife.life.death_cause.is_none() && s.store.get(wife.id).is_some());
    assert_eq!(
        wife.life.slot_key, "fort_slot",
        "she is the one the slot names"
    );
    let kids = everyone(&s)
        .into_iter()
        .filter(|c| c.mother == wife.id)
        .count();
    assert!(kids >= 2, "she bore child after child: {kids}");
    // The control wives: each who gave birth died at that delivery, and none had a later one.
    let people = everyone(&s);
    let mut died = 0;
    for n in 0..20 {
        let man = live(&s, &format!("plain{n}"));
        for spouse in &man.spouses {
            let wife = support::record(&s.store, &s.env, *spouse);
            let births: Vec<GameTime> = people
                .iter()
                .filter(|c| c.mother == wife.id)
                .map(|c| c.birth)
                .collect();
            let Some(first) = births.iter().min() else {
                continue;
            };
            assert_eq!(
                wife.life.death_cause.as_deref(),
                Some("childbirth"),
                "plain{n}'s wife"
            );
            assert_eq!(wife.death, Some(*first), "dated on the day of the delivery");
            assert!(
                births.iter().all(|b| b == first),
                "no delivery after a fatal one"
            );
            assert!(s.store.get(wife.id).is_none());
            died += 1;
        }
    }
    assert!(died >= 10, "{died}");
}

#[test]
fn a_father_who_dies_after_conceiving_still_has_the_child_and_a_mother_who_dies_pregnant_loses_it()
{
    // Women of the court with no husband named: their husbands are generated and die on their 26th birthday (a forced draw).
    let lifecycle = certain(|l| l.generation_death.certain_at = 26);
    let s = started_with(
        "father",
        1,
        100_000,
        false,
        &data_of(&men_of("fem", "court", "f", 60, 738), &[], ""),
        (lifecycle, &support::rules().events),
    )
    .expect("the start");
    let people = everyone(&s);
    let (mut posthumous, mut checked) = (0, 0);
    let husbands: Vec<Character> = (0..60)
        .flat_map(|n| live(&s, &format!("fem{n}")).spouses)
        .map(|id| support::record(&s.store, &s.env, id))
        .filter(|c| c.death.is_some())
        .collect();
    assert!(!husbands.is_empty(), "the forced draw killed some husbands");
    for husband in husbands {
        let died = husband.death.expect("a date");
        for child in people.iter().filter(|c| c.father == husband.id) {
            checked += 1;
            // Conceived while he lived (the 1st of a month before his death), delivered perhaps after it.
            assert!(
                months_before_of(child.birth, 9) < died,
                "conceived after his death: {:?} {died:?}",
                child.birth
            );
            posthumous += usize::from(child.birth > died);
        }
    }
    assert!(
        checked > 0 && posthumous > 0,
        "a child delivered after its father died: {posthumous} of {checked}"
    );
    // Wives made for men of the court die on their 30th birthday: no child of theirs is born after it.
    let lifecycle = certain(|l| l.generation_death.certain_at = 30);
    let s = started_with(
        "mother",
        1,
        100_000,
        false,
        &data_of(&men_of("man", "court", "m", 60, 738), &[], ""),
        (lifecycle, &support::rules().events),
    )
    .expect("the start");
    let people = everyone(&s);
    let mut wives = 0;
    for wife in archived(&s).into_iter().filter(|c| {
        c.sex == Sex::Female
            && c.death.is_some()
            && c.life.death_cause.as_deref() != Some("childbirth")
    }) {
        wives += 1;
        let died = wife.death.expect("a date");
        assert!(
            people
                .iter()
                .filter(|c| c.mother == wife.id)
                .all(|c| c.birth <= died),
            "a child born to a mother after her death"
        );
    }
    assert!(
        wives > 0,
        "some wives died of natural causes before the start"
    );
    // A pregnancy carried into the opening always has a living mother: no archived record is pregnant.
    assert!(
        archived(&s)
            .iter()
            .all(|c| c.life.pregnant_by.is_none() && c.life.due.is_none())
    );
    for c in s.store.iter().filter(|c| c.life.pregnant_by.is_some()) {
        assert!(c.life.due.is_some_and(|due| due > start_day()) && c.sex == Sex::Female);
    }
}

/// The date `months` months before `time`, on its day (for the conception of a child).
fn months_before_of(time: GameTime, months: u32) -> GameTime {
    support::months_before(time, months)
}

#[test]
fn a_generated_spouses_death_rolls_start_on_the_first_of_january_after_the_wedding() {
    // A forced death on the 20th birthday: a wife wed at 14 or 15 would die on it, and only if it falls after the 1 January that follows the
    // wedding. One wed in the year before it is never killed on a birthday that falls before that January.
    let lifecycle = certain(|l| {
        l.generation_death.certain_at = 20;
        for ages in l.marriageable.values_mut() {
            ages.m = 14;
            ages.f = 14;
        }
    });
    let pops = pops(100_000);
    let mut env = Env::new("wedding-year");
    let mut store = CharacterStore::default();
    store.begin_start(start_day());
    let (mut weddings, mut dead, mut forced) = (0, 0, 0);
    for n in 0..60_u16 {
        let mut w = world(lifecycle, &mut env, &pops, u64::from(n) + 1);
        let mut request = ck_characters::generator::GenerateRequest::new(
            locator("court", 0),
            Sex::Male,
            ck_characters::generator::Birth::On(date(
                738 + n % 18,
                1 + u8::try_from(n % 12).expect("a month"),
                3,
            )),
            &format!("husband{n}"),
            start_day(),
        );
        request.house = "ui_x".to_owned();
        let id = store.generate(&mut w, &request).expect("a man").id;
        let out = store
            .complete_household(&mut w, id, start_day())
            .expect("a household");
        let (Some(spouse), Some(wedding)) =
            (out.spouse.filter(|_| out.spouse_generated), out.wedding)
        else {
            continue;
        };
        weddings += 1;
        let record = support::record_in(&store, &env.archive, spouse);
        if let Some(died) = record.death {
            dead += 1;
            // A natural death falls on a 1 January: the household's round of each year is taken on that day. The forced draw (the 16th
            // birthday) is the 1 January of the year of that birthday, exactly.
            if record.life.death_cause.as_deref() != Some("childbirth") {
                assert_eq!(
                    died,
                    date(year_of(died), 1, 1),
                    "natural deaths are dated 1 January"
                );
            }
            if record.life.death_cause.as_deref() == Some(ck_characters::cycle::CAUSE_OLD_AGE) {
                // The round is taken on its own date: the certain death is the first 1 January on or after the 20th birthday, never the January
                // of the year before it.
                let born = record.birth.date().expect("a date");
                let birthday = date(born.year + 20, born.month, born.day);
                let first_january = if birthday == date(born.year + 20, 1, 1) {
                    birthday
                } else {
                    date(born.year + 21, 1, 1)
                };
                // Her rolls start on the January after the wedding, so one who was already 20 then dies at that first round.
                let first_round = date(year_of(wedding) + 1, 1, 1);
                assert_eq!(
                    died,
                    first_january.max(first_round),
                    "certain at the first round that finds her 20"
                );
                forced += 1;
            }
            let next_january = date(year_of(wedding) + 1, 1, 1);
            assert!(
                died >= next_january,
                "wed {wedding:?}, dead {died:?}: a roll before the January after the wedding"
            );
        }
    }
    assert!(weddings > 20, "{weddings}");
    assert!(
        dead > 0,
        "the forced draw killed some wives, after that January"
    );
    assert!(
        forced > 0,
        "some wives died of the forced draw, on its January"
    );
}

/// A small world: a seat of `heads` noble heads with peasants beside them (so a relative of a lay character stays in his pop), and a court.
fn tiny_pops(heads: u64) -> Pops {
    Pops::new()
        .pop("tiny", 0, "noble", "mumu", heads)
        .pop("tiny", 1, "peasant", "mumu", 100_000)
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "three forced lives of one wife (dies, lives, dies at a delivery), each run and read in turn"
)]
fn a_spouse_who_dies_before_the_opening_never_charges_a_head_and_one_who_lives_does() {
    let solo = vec![Fig {
        name: "Zzsolo",
        house: "ui_s",
        ..fig("solo", "tiny", "noble", "m", 745)
    }];
    // No child is conceived: the only question is the wife. A forced natural death on her 16th birthday takes her before the opening (the
    // pop has one head and one resident, and must stay so); a wife who lives takes the head the pop has to be raised for.
    let dies = certain(|l| {
        l.conception.monthly_ppb = 0;
        l.generation_death.certain_at = 16;
        for ages in l.marriageable.values_mut() {
            ages.m = 14;
            ages.f = 14;
        }
    });
    let lives = certain(|l| {
        l.conception.monthly_ppb = 0;
        for ages in l.marriageable.values_mut() {
            ages.m = 14;
            ages.f = 14;
        }
    });
    let run_seed = |lifecycle: &'static ck_economy::LifeCycle, seed: u64| {
        let pops = tiny_pops(1);
        pops.net.set(true);
        let mut env = Env::new("one-head");
        let mut store = CharacterStore::default();
        {
            let mut w =
                support::world_with(&support::rules().events, lifecycle, &mut env, &pops, seed);
            store
                .start_768(&mut w, &data_of(&solo, &[], ""), start_day())
                .expect("the start");
        }
        (store, pops, env)
    };
    let run = |lifecycle: &'static ck_economy::LifeCycle| run_seed(lifecycle, 1);
    let (store, pops, env) = run(dies);
    let wife = live_in(&store, "Zzsolo")
        .spouses
        .iter()
        .map(|id| support::record_in(&store, &env.archive, *id))
        .next()
        .expect("a wife");
    assert!(
        wife.death.is_some(),
        "the forced draw took her before the opening"
    );
    assert_eq!(
        store.pop_count(&locator("tiny", 0)),
        1,
        "only the resident is there"
    );
    assert!(
        pops.raised.borrow().is_empty(),
        "a spouse who is not there at the opening raises nothing: {:?}",
        pops.raised.borrow()
    );
    // Natural death is possible for her too: the first seed on which she lives.
    let (store, pops, _) = (1..40)
        .map(|seed| run_seed(lives, seed))
        .find(|(store, _, _)| {
            live_in(store, "Zzsolo")
                .spouses
                .iter()
                .any(|id| store.get(*id).is_some())
        })
        .expect("a seed on which she lives");
    let wife = live_in(&store, "Zzsolo")
        .spouses
        .iter()
        .find_map(|id| store.get(*id))
        .expect("a living wife");
    assert_eq!(wife.pop, locator("tiny", 0));
    // She is there at the opening (with her living parents, who are made in her pop), and the pop is raised by the people it holds beyond its
    // one head: she is charged, and exactly that.
    let present = store.pop_count(&locator("tiny", 0)) as u64;
    assert!(present >= 2, "{present}");
    assert_eq!(
        pops.raised.borrow().get(&locator("tiny", 0)).copied(),
        Some(present - 1),
        "one raise for each person there beyond the one head"
    );
    // A fatal delivery is the same: the wife who dies at it never took the head; only the child, who lives, did.
    let fatal = certain(|l| {
        l.generation_death.childbirth_ppb = ck_economy::genetics::PPB;
        l.conception.twins_ppb = 0;
        for ages in l.marriageable.values_mut() {
            ages.m = 14;
            ages.f = 14;
        }
    });
    let (store, pops, env) = run(fatal);
    let wife = live_in(&store, "Zzsolo")
        .spouses
        .iter()
        .map(|id| support::record_in(&store, &env.archive, *id))
        .next()
        .expect("a wife");
    assert_eq!(wife.life.death_cause.as_deref(), Some("childbirth"));
    let residents = store.pop_count(&locator("tiny", 0)) as u64;
    assert_eq!(
        pops.raised
            .borrow()
            .get(&locator("tiny", 0))
            .copied()
            .unwrap_or(0),
        residents - 1,
        "raised only for the people there: {residents}"
    );
}

#[test]
fn the_relatives_curve_belongs_to_the_start_and_an_ancestor_made_in_play_keeps_the_conditioned_stream()
 {
    // The same generate call outside the start, with the flag on and off: the parents' deaths are the same (CK-369's `ancestor` stream and its
    // conditioned windows), whatever the data's flag says; inside the start they come from the `relative` stream and may differ.
    let (mut same, mut differ_in_start) = (0, 0);
    for seed in 1..=40_u64 {
        let outcome = |lifecycle: &'static ck_economy::LifeCycle, in_start: bool| {
            let pops = pops(400);
            let mut env = Env::new("in-play");
            let mut store = CharacterStore::default();
            if in_start {
                store.begin_start(start_day());
            }
            let mut w = world(lifecycle, &mut env, &pops, seed);
            let request = ck_characters::generator::GenerateRequest::new(
                locator("court", 0),
                Sex::Female,
                ck_characters::generator::Birth::On(date(747, 1, 1)),
                "candidate",
                date(769, 3, 1),
            );
            let made = store.generate(&mut w, &request).expect("a candidate");
            let child = support::record_in(&store, &env.archive, made.id);
            [child.father, child.mother]
                .into_iter()
                .map(|id| support::record_in(&store, &env.archive, id).death)
                .collect::<Vec<_>>()
        };
        let (on, off) = (
            outcome(shipped(), false),
            outcome(without_relative_deaths(), false),
        );
        assert_eq!(on, off, "seed {seed}: in play the flag changes nothing");
        same += 1;
        differ_in_start +=
            usize::from(outcome(shipped(), true) != outcome(without_relative_deaths(), true));
    }
    assert_eq!(same, 40);
    assert!(
        differ_in_start > 0,
        "in the start the flag selects the other stream"
    );
}
