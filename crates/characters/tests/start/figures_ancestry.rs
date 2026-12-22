//! Authored figures, ancestry, archives, names and history.

use super::*;

#[test]
fn a_figure_is_made_in_its_pop_with_its_house_office_name_byname_and_languages() {
    let s = go("fixed");
    let king = live(&s, "Zzking");
    assert_eq!(king.pop, locator("court", 0));
    assert_eq!(king.sex, Sex::Male);
    assert_eq!(king.birth, date(720, 1, 1), "a year alone is 1 January");
    assert_eq!(king.life.house, "ui_x");
    assert_eq!(king.office, Some(Office::Ruler));
    // The byname matches the Irish model `oirdnide` of epithets.toml, whose importance it takes; the other has none, so 40.
    assert_eq!(king.life.byname, "Oirdnide");
    assert_eq!(king.life.byname_importance, 45);
    let abbot = live(&s, "Zzabbot");
    assert_eq!(abbot.life.byname, "Odar");
    assert_eq!(abbot.life.byname_importance, 40);
    assert_eq!(abbot.office, Some(Office::HighCleric));
    assert_eq!(abbot.pop, locator("church", 0));
    // The shown name carries the byname.
    let father = s.store.get(king.father).cloned();
    let shown = ck_characters::cycle::shown_name(&king, father.as_ref(), shipped());
    assert!(shown.ends_with("Oirdnide"), "{shown}");
    // Languages: the mother tongue is the data's, the second languages exactly the ones it names, each in its range and rolled once.
    assert_eq!(king.life.tongue, "old_irish");
    assert!(king.life.languages.is_empty());
    assert_eq!(abbot.life.tongue, "old_irish");
    let latin = abbot.life.languages.get("latin").copied().expect("Latin");
    assert!((600..=950).contains(&latin), "{latin}");
    assert_eq!(abbot.life.languages.len(), 1);
    let english = live(&s, "eng1");
    assert_eq!(english.life.tongue, "old_english");
    assert_eq!(english.life.dialect, "northumbrian");
    // The excluded traits are never given to a real figure: blindness and madness at any grade, a fool at grade S (4) or above.
    for name in [
        "Zzking", "Zzqueen", "Zzprince", "Zzabbot", "Zzking2", "eng1", "isle1", "hermit1",
    ] {
        let c = live(&s, name);
        assert_eq!(c.grade("blind"), 0, "{name}");
        assert_eq!(c.grade("madness"), 0, "{name}");
        assert!(c.grade("fool") < 4, "{name}");
    }
}

#[test]
fn a_real_figure_and_a_dead_parent_record_their_authored_key_and_no_generated_character_does() {
    let s = go("figure_key");
    let data = data();
    for figure in &data.figures {
        assert_eq!(named(&s, &figure.name).life.figure, figure.key);
    }
    for parent in &data.dead_parents {
        assert_eq!(named(&s, &parent.name).life.figure, parent.key);
    }
    // Every live character with a key is one of the figures, each once: the people the generator made have none.
    let keyed: Vec<&str> = s
        .store
        .iter()
        .map(|c| c.life.figure.as_str())
        .filter(|key| !key.is_empty())
        .collect();
    let mut distinct = keyed.clone();
    distinct.sort_unstable();
    distinct.dedup();
    assert_eq!(distinct.len(), keyed.len(), "a key names one character");
    assert!(keyed.len() >= 5 && keyed.len() < s.store.iter().count());
    assert!(
        keyed
            .iter()
            .all(|key| data.figures.iter().any(|figure| figure.key == *key)),
        "{keyed:?}"
    );
}

#[test]
fn a_figure_with_no_authored_genitive_patronymic_or_byname_is_still_the_real_figure_beside_a_generated_namesake()
 {
    // One man's name in the Irish pool, which a figure called the same has no authored mark to tell from: only its key does.
    let mut lifecycle = shipped().clone();
    lifecycle.pools.get_mut("irish").expect("pool").men = vec![("Aed".into(), "Aeda".into())];
    let lifecycle: &'static ck_economy::LifeCycle = Box::leak(Box::new(lifecycle));
    let mut all = figures();
    all.push(Fig {
        name: "Aed",
        ..fig("aed", "court", "noble", "m", 740)
    });
    let data = data_with(EXCLUDED, &all);
    let s = started_with(
        "namesake",
        1,
        400,
        false,
        &data,
        (lifecycle, &support::rules().events),
    )
    .expect("the start");
    let namesakes: Vec<_> = s.store.iter().filter(|c| c.name == "Aed").collect();
    assert!(
        namesakes.len() >= 2,
        "a generated namesake exists: {}",
        namesakes.len()
    );
    let real = |store: &CharacterStore| {
        store
            .iter()
            .filter(|c| c.life.figure == "aed")
            .map(|c| c.id)
            .collect::<Vec<_>>()
    };
    let before = real(&s.store);
    assert_eq!(before.len(), 1, "exactly one of them is the figure");
    assert!(
        namesakes
            .iter()
            .filter(|c| c.life.figure.is_empty())
            .count()
            >= 1
    );
    // After a save and a reload, the same one.
    let loaded =
        CharacterStore::from_bytes(&s.store.to_bytes().expect("encodes")).expect("decodes");
    assert_eq!(real(&loaded), before);
}

#[test]
fn an_excluded_trait_is_never_given_to_a_real_figure_and_a_forced_one_is() {
    let names = [
        "Zzking", "Zzqueen", "Zzprince", "Zzabbot", "Zzking2", "isle1", "isle2", "isle3", "isle4",
        "isle5", "isle6", "hermit1", "hermit2",
    ];
    let shown = |s: &Started| {
        names
            .iter()
            .filter(|name| {
                let c = live(s, name);
                c.grade("beauty") > 0 || c.grade("left_handed") > 0
            })
            .count()
    };
    // Without exclusions, common traits show among the figures: the test has something to keep off.
    let open = started_on("open", 1, 400, false, &data_with("", &figures())).expect("a start");
    assert!(
        shown(&open) > 0,
        "with nothing excluded some figure shows beauty or left-handedness"
    );
    // With them excluded, none does, however the roll and the generated years went.
    let closed = started_on("closed", 1, 400, false, &data()).expect("a start");
    assert_eq!(shown(&closed), 0);
    // A forced trait is the figure's: the abbot's stammer and the king's keen eye are given, whatever the recipe rolled.
    let mut forced = figures();
    for f in &mut forced {
        match f.key {
            "abbot" => f.forced = "\"stammer\"",
            "king" => f.forced = "\"keen_eyed\"",
            _ => {}
        }
    }
    let s = started_on("forced", 1, 400, false, &data_with(EXCLUDED, &forced)).expect("a start");
    assert!(live(&s, "Zzabbot").grade("stammer") >= 1);
    assert!(live(&s, "Zzking").grade("keen_eyed") >= 1);
}

#[test]
fn a_figure_dead_before_the_start_is_archived_with_its_dates_and_never_live() {
    let s = go("dead");
    assert!(
        s.store
            .iter()
            .all(|c| !["Zzmay", "Zzunknown", "Zzeithne"].contains(&c.name.as_str()))
    );
    // Died on 18 May 768: archived with that date.
    let may = named(&s, "Zzmay");
    assert_eq!(may.death, Some(date(768, 5, 18)));
    assert_eq!(may.life.departure, Departure::None);
    assert!(may.archivable());
    // Died before the start in a year nobody recorded: archived with an unknown death.
    let unknown = named(&s, "Zzunknown");
    assert_eq!(unknown.death, None);
    assert_eq!(unknown.life.departure, Departure::DeathUnknown);
    assert!(unknown.archivable());
    // A year alone is 1 January.
    assert_eq!(named(&s, "Zzeithne").death, Some(date(768, 1, 1)));
    // The dead parent with no recorded death: archived as unknown, through a real reopen of the archive and the canonical encoding.
    let suibne = named(&s, "suibne");
    assert_eq!(suibne.life.departure, Departure::DeathUnknown);
    let reopened = Archive::open(s.env.archive_path()).expect("the archive reopens");
    let again = reopened.get(suibne.id).expect("readable").expect("held");
    assert_eq!(again, suibne);
    let bytes = again.to_bytes().expect("encodes");
    assert_eq!(Character::from_bytes(&bytes).expect("decodes"), again);
    // A dead parent with a death year is dated 1 January of it.
    assert_eq!(named(&s, "ui_y_dad").death, Some(date(750, 1, 1)));
    // No archived record took a head: the court's pop has no more heads taken than it has live characters.
    let court = locator("court", 0);
    assert!(s.store.pop_count(&court) as u64 <= s.pops.heads(&court).expect("the pop"));
}

#[test]
fn an_archive_state_is_one_of_a_death_an_unknown_death_or_abroad_and_not_two() {
    let s = go("states");
    let mut both = named(&s, "Zzmay");
    both.life.departure = Departure::Abroad;
    assert!(
        !both.archivable(),
        "a dated death and an abroad state are two"
    );
    let mut live_record = live(&s, "Zzking");
    assert!(!live_record.archivable() && live_record.is_live_form());
    live_record.life.departure = Departure::DeathUnknown;
    assert!(live_record.archivable() && !live_record.is_live_form());
    // The archive refuses a record that is two states and a live one, and accepts the three states once each.
    let mut env = Env::new("states2");
    assert!(env.archive.append(&both).is_err());
    let alive = live(&s, "Zzprince");
    assert!(env.archive.append(&alive).is_err());
    // An abroad record has no pop on the map: one that still names a pop of the economy is refused at append, and the empty place is accepted
    // and survives a reopen.
    let mut abroad = alive;
    abroad.life.departure = Departure::Abroad;
    assert!(
        !abroad.archivable(),
        "abroad with an on-map pop is not canonical"
    );
    assert!(env.archive.append(&abroad).is_err());
    abroad.pop = ck_characters::PopLocator {
        place: String::new(),
        slot: 0,
    };
    assert!(abroad.archivable());
    env.archive
        .append(&abroad)
        .expect("an abroad record with no pop is archivable");
    let reopened = Archive::open(env.archive_path()).expect("reopens");
    assert_eq!(reopened.get(abroad.id).expect("readable"), Some(abroad));
    // The public creation path gives the same form: a character generated as `End::Abroad` has no pop.
    let pops = pops(400);
    let mut made = Env::new("states3");
    let mut store = CharacterStore::default();
    let id = {
        let mut w = world(shipped(), &mut made, &pops, 1);
        let mut request = ck_characters::generator::GenerateRequest::new(
            locator("court", 0),
            Sex::Male,
            ck_characters::generator::Birth::On(date(740, 1, 1)),
            "far",
            start_day(),
        );
        request.end = Some(ck_characters::generator::End::Abroad);
        store.generate(&mut w, &request).expect("generated").id
    };
    let far = support::record_in(&store, &made.archive, id);
    assert_eq!(far.life.departure, Departure::Abroad);
    assert!(
        far.archivable() && far.pop.place.is_empty(),
        "{:?}",
        far.pop
    );
    assert!(store.get(id).is_none());
}

#[test]
fn a_named_living_parent_gives_its_lineage_and_a_missing_parent_is_generated_before_its_child() {
    let s = go("ancestry");
    let (king, queen, prince) = (
        live(&s, "Zzking"),
        live(&s, "Zzqueen"),
        live(&s, "Zzprince"),
    );
    assert_eq!((prince.father, prince.mother), (king.id, queen.id));
    assert_eq!(
        prince.genetics.paternal, king.genetics.paternal,
        "a son's line is his father's"
    );
    assert_eq!(
        prince.genetics.maternal, queen.genetics.maternal,
        "a child's mother line is its mother's"
    );
    assert!(king.children.contains(&prince.id) && queen.children.contains(&prince.id));
    // The king names no parents: they are generated, and made before him.
    assert_ne!(king.father, UNKNOWN);
    assert_ne!(king.mother, UNKNOWN);
    assert!(king.father < king.id && king.mother < king.id);
    let father = support::record(&s.store, &s.env, king.father);
    assert_eq!(father.sex, Sex::Male);
    assert!(father.children.contains(&king.id));
    // The queen's named father is the dead parent, made before her.
    let dad = named(&s, "ui_y_dad");
    assert_eq!(queen.father, dad.id);
    assert!(dad.id < queen.id);
    assert_eq!(
        dad.father, UNKNOWN,
        "a dead parent's own parents are the unknown character"
    );
    // The queen's house of birth is hers, and her house is her husband's.
    assert_eq!(queen.life.house_of_birth, "ui_y");
    assert_eq!(queen.life.house, "ui_x");
    // A figure born after 752 has no generated past.
    assert!(prince.birth > date(752, 12, 31));
}

#[test]
fn the_named_spouse_is_the_living_one_and_the_archived_wife_stays_archived() {
    let s = go("spouses");
    let (king, queen) = (live(&s, "Zzking"), live(&s, "Zzqueen"));
    let eithne = named(&s, "Zzeithne");
    assert!(king.spouses.contains(&queen.id) && queen.spouses.contains(&king.id));
    assert!(
        king.spouses.contains(&eithne.id),
        "the archived wife stays a link"
    );
    assert!(eithne.spouses.contains(&king.id));
    assert!(
        s.store.get(eithne.id).is_none(),
        "she is archived, not live"
    );
    // The household was completed once and the king has exactly one living wife.
    let living: Vec<_> = king
        .spouses
        .iter()
        .filter(|id| s.store.get(**id).is_some())
        .collect();
    assert_eq!(living, [&queen.id]);
    assert!(king.life.household_complete && queen.life.household_complete);
}

#[test]
fn a_known_year_is_kept_a_later_death_is_history_and_creation_follows_parents_then_birth_then_key()
{
    let figures = vec![
        Fig {
            name: "Zzlate",
            alive: false,
            before_start: true,
            died: Some(762),
            ..fig("late", "court", "noble", "m", 720)
        },
        Fig {
            name: "Zzfuture",
            died: Some(780),
            died_date: "0780-01-05",
            ..fig("future", "court", "noble", "m", 730)
        },
        Fig {
            name: "Zztiea",
            ..fig("tie_a", "court", "noble", "m", 740)
        },
        Fig {
            name: "Zztieb",
            ..fig("tie_b", "court", "noble", "m", 740)
        },
        Fig {
            name: "Zzkid",
            father: "tie_b",
            ..fig("kid", "court", "noble", "m", 741)
        },
    ];
    let s = started_on("order", 1, 400, false, &data_of(&figures, &[], "")).expect("the start");
    // `died_before_start` with a known year keeps the year (1 January), and the unknown value is for records with no date at all.
    let late = named(&s, "Zzlate");
    assert_eq!(late.death, Some(date(762, 1, 1)));
    assert_eq!(late.life.departure, Departure::None);
    // A living figure's later death is history: it is live.
    assert!(s.store.get(live(&s, "Zzfuture").id).is_some());
    // Ties by birth date then key; a child after its parent.
    let (a, b, kid) = (live(&s, "Zztiea"), live(&s, "Zztieb"), live(&s, "Zzkid"));
    assert!(a.id < b.id, "equal births are made in key order");
    assert_eq!(kid.father, b.id);
    assert!(b.id < kid.id);
}

#[test]
fn a_historical_link_to_a_character_made_later_is_written_when_the_record_is_appended() {
    let figures = vec![
        Fig {
            name: "Zzgrandsire",
            house: "ui_a",
            alive: false,
            died: Some(750),
            ..fig("grandsire", "court", "noble", "m", 700)
        },
        Fig {
            name: "Zzheir",
            house: "ui_a",
            father: "grandsire",
            ..fig("heir", "court", "noble", "m", 725)
        },
        Fig {
            name: "Zzdeada",
            alive: false,
            died: Some(745),
            ..fig("deada", "court", "noble", "f", 720)
        },
        Fig {
            name: "Zzdeadb",
            alive: false,
            died: Some(748),
            ..fig("deadb", "court", "noble", "m", 722)
        },
        Fig {
            name: "Zzmum",
            alive: false,
            died: Some(750),
            spouse: "dad2",
            ..fig("mum", "court", "noble", "f", 700)
        },
        Fig {
            name: "Zzdad2",
            spouse: "mum",
            ..fig("dad2", "court", "noble", "m", 710)
        },
        Fig {
            name: "Zzson",
            father: "dad2",
            mother: "mum",
            ..fig("son", "court", "noble", "m", 730)
        },
    ];
    let strands = [
        ("grandsire", "heir", "rival", 2),
        ("deada", "deadb", "friend", 1),
        ("heir", "deada", "love", 3),
        ("deadb", "heir", "respect", 2),
    ];
    let s =
        started_on("links", 1, 400, false, &data_of(&figures, &strands, "")).expect("the start");
    let reopened = Archive::open(s.env.archive_path()).expect("reopens");
    let held = |name: &str| {
        let id = named(&s, name).id;
        reopened.get(id).expect("readable").expect("held")
    };
    let (grandsire, first_dead, second_dead, mum) = (
        held("Zzgrandsire"),
        held("Zzdeada"),
        held("Zzdeadb"),
        held("Zzmum"),
    );
    let (heir, dad2) = (live(&s, "Zzheir"), live(&s, "Zzdad2"));
    // A bond between an archived ancestor and its later-made descendant is on the archived end only, and is history: the living end holds none.
    assert_eq!(grandsire.ties.strength(heir.id, "rival"), 2);
    assert_eq!(heir.ties.strength(grandsire.id, "rival"), 0);
    // A bond joining two archived figures is on both records.
    assert_eq!(first_dead.ties.strength(second_dead.id, "friend"), 1);
    assert_eq!(second_dead.ties.strength(first_dead.id, "friend"), 1);
    // A one-way feeling is on the archived record only when the archived figure is the one that holds it (`a` toward `b`).
    assert_eq!(
        second_dead.ties.strength(heir.id, "respect"),
        2,
        "deadb holds respect for the heir"
    );
    // A one-way feeling from a living figure toward an archived one is kept as it was authored: inbound history on the archived record (through
    // the reopen), never an outgoing feeling of the archived figure and never a live bond.
    assert_eq!(
        first_dead.ties.inbound_strength(heir.id, "love"),
        3,
        "the heir's authored love for deada"
    );
    assert_eq!(
        first_dead.ties.strength(heir.id, "love"),
        0,
        "not deada's own feeling"
    );
    assert_eq!(
        heir.ties.strength(first_dead.id, "love"),
        0,
        "and history, not a live bond"
    );
    // An archived spouse made before the living one it is married to lists it, and the living one lists her.
    assert!(mum.id < dad2.id);
    assert!(mum.spouses.contains(&dad2.id));
    assert!(dad2.spouses.contains(&mum.id));
    assert_eq!(live(&s, "Zzson").mother, mum.id);
    // No second record: each archived figure is held once.
    for name in ["Zzgrandsire", "Zzdeada", "Zzdeadb", "Zzmum"] {
        let id = named(&s, name).id;
        assert_eq!(reopened.ids().filter(|held| *held == id).count(), 1);
    }
}

#[test]
fn an_authored_genitive_and_patronymic_take_precedence_and_a_generated_characters_come_from_the_pool()
 {
    let mut figures = figures();
    for f in &mut figures {
        match f.key {
            "king" => {
                f.genitive = "Zzkings";
                f.patronymic = "mac Zzfather";
            }
            "queen" => f.patronymic = "ingen Zzdad",
            _ => {}
        }
    }
    let s = started_on("names", 1, 400, false, &data_with(EXCLUDED, &figures)).expect("the start");
    let (king, queen, prince) = (
        live(&s, "Zzking"),
        live(&s, "Zzqueen"),
        live(&s, "Zzprince"),
    );
    let shown = |c: &Character| {
        let father = support::record(&s.store, &s.env, c.father);
        ck_characters::cycle::shown_name(c, (c.father != UNKNOWN).then_some(&father), shipped())
    };
    // The figure's own patronymic, whatever the pool would derive.
    assert!(
        shown(&king).starts_with("Zzking mac Zzfather"),
        "{}",
        shown(&king)
    );
    assert!(
        shown(&queen).starts_with("Zzqueen ingen Zzdad"),
        "{}",
        shown(&queen)
    );
    // Its authored genitive is the one its children's patronymics use: the pool's word, the father's authored genitive.
    assert_eq!(shown(&prince), "Zzprince mac Zzkings");
    // A generated character whose father is a generated one with a pool name takes the pool's genitive.
    let pool = &shipped().pools["irish"].men;
    let generated = s
        .store
        .iter()
        .filter(|c| {
            c.sex == Sex::Male
                && c.life.pool == "irish"
                && c.father != UNKNOWN
                && c.life.patronymic.is_empty()
        })
        .find_map(|c| {
            let father = support::record(&s.store, &s.env, c.father);
            let (_, genitive) = pool.iter().find(|(name, _)| *name == father.name)?;
            (father.life.genitive.is_empty())
                .then(|| (c.clone(), father.name.clone(), genitive.clone()))
        })
        .expect("a generated son of a generated father with a pool name");
    assert!(
        shown(&generated.0).contains(&format!("mac {}", generated.2)),
        "{} of {}",
        shown(&generated.0),
        generated.1
    );
    // A line that names a real figure gives its authored patronymic: the strand lines of the burn-in name both ends.
    let mut named_lines = 0;
    for c in s.store.iter() {
        for line in s.env.logs.read(c.id).expect("a log") {
            named_lines += usize::from(line.text.contains("Zzking mac Zzfather"));
        }
    }
    assert!(
        named_lines > 0,
        "a log line names the king with his authored patronymic"
    );
}
