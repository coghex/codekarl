//! Epithet acquisition, precedence, display, and persistence.

use super::*;

// ======================================================================================================================
// Epithets
// ======================================================================================================================

/// The epithets held by a character born 700-5-5 in pop `place`, after the birthday pass of its `years`th birthday.
fn gained(
    lifecycle: &LifeCycle,
    years: u16,
    place: &str,
    sex: Sex,
    tweak: impl FnOnce(&mut Character),
) -> BTreeSet<String> {
    let mut c = person(1, date(700, 5, 5), place, sex);
    tweak(&mut c);
    let mut store = store_of(vec![c]);
    let mut env = Env::new("birthday");
    store
        .run_birthdays(
            &mut world(lifecycle, &mut env, &PAGAN),
            date(700 + years, 5, 5),
        )
        .expect("birthdays");
    get(&store, 1)
        .epithets()
        .map(|(key, _)| key.to_owned())
        .collect()
}

fn set(keys: &[&str]) -> BTreeSet<String> {
    keys.iter().map(|key| (*key).to_owned()).collect()
}

fn blind() -> Mendel {
    Mendel {
        copies: 2,
        shows: true,
    }
}

#[test]
fn a_height_epithet_reads_the_shown_height_through_the_one_route() {
    // becc: an adult whose shown height is at most 160 cm for a man and 150 for a woman (CK-367 §3a). The shown height is the base (the
    // genetic height and a woman's -12 cm) plus the nutrition offset, so neither the genetic height alone nor the base alone decides.
    let becc = |sex: Sex, genetic: i64, offset: i64| {
        gained(&only("becc"), 30, "a", sex, |c| {
            c.genetics.value[0] = genetic;
            c.life.height_offset = offset;
        })
    };
    // A woman: 162 - 12 = 150 is short enough, 163 - 12 = 151 is not; her genetic 160 would not be, but her shown 148 is.
    assert_eq!(becc(Sex::Female, 162_000, 0), set(&["becc"]));
    assert_eq!(becc(Sex::Female, 163_000, 0), set(&[]));
    assert_eq!(becc(Sex::Female, 160_000, 0), set(&["becc"]));
    // The nutrition offset counts: a poor childhood (-8 cm) brings a woman of 168 - 12 = 156 down to 148; a rich one (+2) takes one of
    // 162 - 12 = 150 up to 152.
    assert_eq!(becc(Sex::Female, 168_000, -8000), set(&["becc"]));
    assert_eq!(becc(Sex::Female, 162_000, 2000), set(&[]));
    // A man has no offset but the nutrition one: 160 is short enough, 161 is not, 165 - 5 = 160 is.
    assert_eq!(becc(Sex::Male, 160_000, 0), set(&["becc"]));
    assert_eq!(becc(Sex::Male, 161_000, 0), set(&[]));
    assert_eq!(becc(Sex::Male, 165_000, -5000), set(&["becc"]));
}

#[test]
fn each_gainable_epithet_is_gained_by_its_own_rule_and_only_then() {
    let g = |key: &str, years, place, tweak: &dyn Fn(&mut Character)| {
        gained(&only(key), years, place, Sex::Male, |c| tweak(c))
    };
    // gluindub: no condition, but gaelic only (the English pop `e` is of another subgroup).
    assert_eq!(g("gluindub", 30, "a", &|_| {}), set(&["gluindub"]));
    assert_eq!(g("gluindub", 30, "e", &|_| {}), set(&[]));
    // find: `grade_min = { beauty = 2 }`.
    let beauty = |level: u8| {
        move |c: &mut Character| {
            c.genetics.level.insert("beauty".into(), level);
        }
    };
    assert_eq!(g("find", 30, "a", &beauty(2)), set(&["find"]));
    assert_eq!(g("find", 30, "a", &beauty(6)), set(&["find"]));
    assert_eq!(g("find", 30, "a", &beauty(1)), set(&[]));
    // the_wise: `skill_min = { scholarship = 18 }` (the margins are wide: a birthday also moves skills).
    let scholarship = |level: i64| {
        move |c: &mut Character| {
            c.life.skills.insert("scholarship".into(), level);
        }
    };
    assert_eq!(
        g("the_wise", 30, "a", &scholarship(40_000)),
        set(&["the_wise"])
    );
    assert_eq!(g("the_wise", 30, "a", &scholarship(5_000)), set(&[]));
    // the_bold: `manner_min = { wary_daring = 12 }` and `count_min = { battles_survived = 3 }`.
    let bold = |manner: i64, battles: u64| {
        move |c: &mut Character| {
            c.personality.manner[3] = manner;
            c.life.counters.insert("battles_survived".into(), battles);
        }
    };
    assert_eq!(g("the_bold", 30, "a", &bold(15_000, 3)), set(&["the_bold"]));
    assert_eq!(g("the_bold", 30, "a", &bold(15_000, 9)), set(&["the_bold"]));
    assert_eq!(
        g("the_bold", 30, "a", &bold(15_000, 2)),
        set(&[]),
        "too few battles"
    );
    assert_eq!(
        g("the_bold", 30, "a", &bold(5_000, 3)),
        set(&[]),
        "not daring enough"
    );
    // the_blind and the_lame: a trait held (`has`), universal (also in the English pop).
    let has = |key: &'static str| {
        move |c: &mut Character| {
            c.genetics.mendelian.insert(key.into(), blind());
        }
    };
    assert_eq!(g("the_blind", 30, "a", &has("blind")), set(&["the_blind"]));
    assert_eq!(g("the_blind", 30, "e", &has("blind")), set(&["the_blind"]));
    assert_eq!(g("the_blind", 30, "a", &|_| {}), set(&[]));
    assert_eq!(
        g("the_lame", 30, "a", &has("club_foot")),
        set(&["the_lame"])
    );
    assert_eq!(g("the_lame", 30, "a", &has("blind")), set(&[]));
    // the_fat: the shown weight at least 1.3 times the base weight (CK-367 §3a): the stored weight against the roll. A base of nothing
    // divides by nothing: not gained.
    let weight = |base: i64, shown: i64| {
        move |c: &mut Character| {
            c.genetics.value[1] = base;
            c.life.weight = shown;
        }
    };
    assert_eq!(
        g("the_fat", 30, "a", &weight(70_000, 91_000)),
        set(&["the_fat"]),
        "exactly 1.3"
    );
    assert_eq!(
        g("the_fat", 30, "a", &weight(70_000, 90_999)),
        set(&[]),
        "a thousandth short"
    );
    assert_eq!(g("the_fat", 30, "a", &weight(70_000, 70_000)), set(&[]));
    assert_eq!(g("the_fat", 30, "a", &weight(0, 50_000)), set(&[]));
    // the_old: `age = [70, 200]`.
    assert_eq!(g("the_old", 70, "a", &|_| {}), set(&["the_old"]));
    assert_eq!(g("the_old", 71, "a", &|_| {}), set(&["the_old"]));
    assert_eq!(g("the_old", 69, "a", &|_| {}), set(&[]));
}

#[test]
fn becc_needs_adulthood_and_the_shown_height_at_most_the_limit_of_its_sex() {
    let becc = only("becc");
    let height = |value: i64| move |c: &mut Character| c.genetics.value[0] = value;
    // A man: at most 160 cm. Majority is 17 for a Gaelic man and 14 for a Gaelic woman.
    for (years, value, expect) in [
        (30, 160_000, true),
        (30, 160_001, false),
        (17, 120_000, true),
        (16, 120_000, false),
    ] {
        assert_eq!(
            gained(&becc, years, "a", Sex::Male, height(value)),
            if expect { set(&["becc"]) } else { set(&[]) },
            "man of {years}, {value}"
        );
    }
    // A woman shows her genetic value and a woman's offset: at most 150 cm.
    let offset = rules().genetics.female_offset(0);
    for (years, shown, expect) in [
        (30, 150_000, true),
        (30, 150_001, false),
        (14, 100_000, true),
        (13, 100_000, false),
    ] {
        assert_eq!(
            gained(&becc, years, "a", Sex::Female, height(shown - offset)),
            if expect { set(&["becc"]) } else { set(&[]) },
            "woman of {years}, shown {shown}"
        );
    }
}

#[test]
fn a_non_gaelic_character_gains_a_universal_epithet_but_not_a_gaelic_one() {
    // Every epithet is certain: the English character gains what its conditions and scope allow and no more.
    let certain = lifecycle_with(|l| {
        for epithet in &mut l.epithets {
            epithet.chance_ppb = PPB;
        }
    });
    let english = gained(&certain, 70, "e", Sex::Male, |c| {
        c.genetics.mendelian.insert("blind".into(), blind());
    });
    assert_eq!(english, set(&["the_blind", "the_old"]));
    // The Irish man also gains the two gaelic ones that hold: `gluindub` (no condition) and `becc` (an adult of shown height at most
    // 160 cm: the stats here are ordinary, which shows as the floor of 100 cm).
    let irish = gained(&certain, 70, "a", Sex::Male, |c| {
        c.genetics.mendelian.insert("blind".into(), blind());
    });
    assert_eq!(irish, set(&["becc", "gluindub", "the_blind", "the_old"]));
}

#[test]
fn the_pilgrimage_epithet_goes_to_a_christian_and_not_to_a_character_of_another_religion() {
    let lifecycle = only("the_pilgrim");
    let held = |pops: &Pops, happening: &str| {
        let mut store = store_of(vec![person(1, date(720, 5, 5), "a", Sex::Male)]);
        let mut env = Env::new("pilgrim");
        store
            .report_happening(
                &mut world(&lifecycle, &mut env, pops),
                1,
                happening,
                date(768, 3, 3),
            )
            .expect("happening");
        get(&store, 1)
            .epithets()
            .map(|(key, _)| key.to_owned())
            .collect::<BTreeSet<_>>()
    };
    assert_eq!(held(&CHRISTIAN, "pilgrimage"), set(&["the_pilgrim"]));
    assert_eq!(held(&PAGAN, "pilgrimage"), set(&[]));
    assert_eq!(
        held(&Pops { religion: "islam" }, "pilgrimage"),
        set(&[]),
        "another religion"
    );
    // Another happening gains nothing, and the yearly pass never gains a happening's epithet.
    assert_eq!(held(&CHRISTIAN, "marriage"), set(&[]));
    let mut store = store_of(vec![person(1, date(720, 5, 5), "a", Sex::Male)]);
    let mut env = Env::new("pilgrim-yearly");
    store
        .run_birthdays(
            &mut world(&lifecycle, &mut env, &CHRISTIAN),
            date(768, 5, 5),
        )
        .expect("birthdays");
    assert_eq!(get(&store, 1).epithets().count(), 0);
}

#[test]
fn an_epithet_is_kept_after_its_condition_fails_and_is_never_gained_twice() {
    let lifecycle = only("the_blind");
    let mut blind_man = person(1, date(700, 5, 5), "a", Sex::Male);
    blind_man.genetics.mendelian.insert("blind".into(), blind());
    let mut store = store_of(vec![blind_man]);
    let mut env = Env::new("kept");
    store
        .run_birthdays(&mut world(&lifecycle, &mut env, &PAGAN), date(730, 5, 5))
        .expect("birthdays");
    let first: Vec<_> = get(&store, 1).epithets().collect();
    assert_eq!(first, [("the_blind", date(730, 5, 5))]);
    // The sight comes back (the trait is gone) and a year goes by: the epithet stays, with the date it was gained.
    let mut loaded = reloaded(&store);
    let mut cured = get(&loaded, 1).clone();
    cured.genetics.mendelian.clear();
    loaded = store_of(vec![cured]);
    loaded
        .run_birthdays(&mut world(&lifecycle, &mut env, &PAGAN), date(731, 5, 5))
        .expect("birthdays");
    assert_eq!(get(&loaded, 1).epithets().collect::<Vec<_>>(), first);
    // And while the condition still holds it is not gained again (the first date stands).
    let mut again = get(&loaded, 1).clone();
    again.genetics.mendelian.insert("blind".into(), blind());
    let mut loaded = store_of(vec![again]);
    loaded
        .run_birthdays(&mut world(&lifecycle, &mut env, &PAGAN), date(732, 5, 5))
        .expect("birthdays");
    assert_eq!(get(&loaded, 1).epithets().collect::<Vec<_>>(), first);
}

#[test]
fn the_gain_is_a_roll_on_the_epithet_purpose_deterministic_exact_at_the_ends() {
    // A chance of one half over 200 characters: some gain and some do not, and the same world gives the same result.
    let half = lifecycle_with(|l| {
        for epithet in &mut l.epithets {
            epithet.chance_ppb = if epithet.key == "gluindub" {
                PPB / 2
            } else {
                0
            };
        }
    });
    let run = || {
        let mut all = Vec::new();
        for id in 1..=200 {
            all.push(person(id, date(700, 5, 5), "a", Sex::Male));
        }
        let mut store = store_of(all);
        let mut env = Env::new("half");
        store
            .run_birthdays(&mut world(&half, &mut env, &PAGAN), date(730, 5, 5))
            .expect("birthdays");
        store
    };
    let (first, second) = (run(), run());
    assert_eq!(first, second, "deterministic");
    let held = first.iter().filter(|c| c.epithets().count() == 1).count();
    assert!((70..=130).contains(&held), "{held} of 200 at one half");
    assert_eq!(reloaded(&first), first, "a save keeps the epithets");
    // The ends are exact: never at 0, always at 1 (`only` makes every other epithet 0).
    let none = lifecycle_with(|l| l.epithets.iter_mut().for_each(|e| e.chance_ppb = 0));
    assert_eq!(gained(&none, 30, "a", Sex::Male, |_| {}), set(&[]));
    assert_eq!(
        gained(&only("gluindub"), 30, "a", Sex::Male, |_| {}),
        set(&["gluindub"])
    );
}

// --- The shown epithet -----------------------------------------------------------------------------------------------------

fn holding(epithets: &[(&str, GameTime)]) -> Character {
    let mut c = person(1, date(700, 5, 5), "a", Sex::Male);
    for (key, when) in epithets {
        c.life.epithets.insert((*key).to_owned(), *when);
    }
    c
}

fn shown<'a>(c: &Character, rules: &'a [Epithet]) -> Option<&'a str> {
    c.shown_epithet(rules).map(|e| e.key.as_str())
}

#[test]
fn the_shown_epithet_is_the_most_important_then_the_earlier_acquired_then_the_first_listed() {
    let list = &rules().lifecycle.epithets;
    let (early, late) = (date(730, 1, 1), date(740, 1, 1));
    // Higher importance wins whatever the order: the_wise 35, find 20.
    assert_eq!(
        shown(&holding(&[("find", early), ("the_wise", late)]), list),
        Some("the_wise")
    );
    assert_eq!(
        shown(&holding(&[("find", late), ("the_wise", early)]), list),
        Some("the_wise")
    );
    // Equal importance (35): the earlier acquired stays, whichever is listed first (the_wise is listed before the_blind).
    assert_eq!(
        shown(&holding(&[("the_wise", late), ("the_blind", early)]), list),
        Some("the_blind")
    );
    assert_eq!(
        shown(&holding(&[("the_wise", early), ("the_blind", late)]), list),
        Some("the_wise")
    );
    // Equal importance on the same day: the one listed first. The hour of the day is not part of the day.
    assert_eq!(
        shown(&holding(&[("the_blind", early), ("the_wise", early)]), list),
        Some("the_wise")
    );
    // Nothing held: nothing shown; a key the rules do not know is ignored.
    assert_eq!(shown(&holding(&[]), list), None);
    assert_eq!(shown(&holding(&[("not_an_epithet", early)]), list), None);
}

#[test]
fn equal_importance_on_one_day_from_a_yearly_and_a_happening_hook_shows_the_one_listed_first_in_both_orders_and_across_a_save()
 {
    // the_lame (yearly, 25) is listed before the_pilgrim (happening, 25): on one day the lame one is shown whichever hook ran first.
    let lifecycle = lifecycle_with(|l| {
        for epithet in &mut l.epithets {
            epithet.chance_ppb = if ["the_lame", "the_pilgrim"].contains(&epithet.key.as_str()) {
                PPB
            } else {
                0
            };
        }
    });
    let position = |key: &str| {
        lifecycle
            .epithets
            .iter()
            .position(|e| e.key == key)
            .expect(key)
    };
    assert!(position("the_lame") < position("the_pilgrim"));
    let mut lame = person(1, date(720, 5, 5), "a", Sex::Male);
    lame.genetics.mendelian.insert("club_foot".into(), blind());
    let day = (768, 5, 5);
    for yearly_first in [true, false] {
        let mut store = store_of(vec![lame.clone()]);
        let mut env = Env::new("same-day");
        // The two hooks run at different hours of the one day, with a save and a load between them.
        let yearly = |store: &mut CharacterStore, env: &mut Env| {
            store
                .run_birthdays(
                    &mut world(&lifecycle, env, &CHRISTIAN),
                    at(day.0, day.1, day.2, 2),
                )
                .expect("birthdays");
        };
        let pilgrimage = |store: &mut CharacterStore, env: &mut Env| {
            store
                .report_happening(
                    &mut world(&lifecycle, env, &CHRISTIAN),
                    1,
                    "pilgrimage",
                    at(day.0, day.1, day.2, 15),
                )
                .expect("happening");
        };
        if yearly_first {
            yearly(&mut store, &mut env);
            store = reloaded(&store);
            pilgrimage(&mut store, &mut env);
        } else {
            pilgrimage(&mut store, &mut env);
            store = reloaded(&store);
            yearly(&mut store, &mut env);
        }
        let c = get(&store, 1);
        assert_eq!(
            c.epithets().count(),
            2,
            "both held (yearly first: {yearly_first})"
        );
        assert_eq!(
            shown(c, &lifecycle.epithets),
            Some("the_lame"),
            "yearly first: {yearly_first}"
        );
        // Each stores the start of the day it was gained, whatever the hour.
        assert!(
            c.epithets()
                .all(|(_, when)| when == date(day.0, day.1, day.2))
        );
    }
}

#[test]
fn the_order_of_the_file_and_not_of_the_keys_breaks_a_tie() {
    // `zzz` is listed first and sorts last: it is shown, whichever hook granted it first.
    let text = r#"
[epithet.zzz]
shown = "Zed"
importance = 10
scope = "universal"
trigger = "yearly"
when = {}
chance = 1.0

[epithet.aaa]
shown = "Ay"
importance = 10
scope = "universal"
trigger = "happening:pilgrimage"
when = {}
chance = 1.0
"#;
    let pop_types: Vec<&str> = rules().pop_types.iter().map(|p| p.id.as_str()).collect();
    let epithets = quiet()
        .parse_epithets(
            "epithets.toml",
            text,
            &Registry {
                peoples: &rules().peoples,
                genetics: &rules().genetics,
                pop_types: &pop_types,
            },
            &rules().religions,
        )
        .expect("a small epithets file");
    assert_eq!(
        epithets.iter().map(|e| e.key.as_str()).collect::<Vec<_>>(),
        ["zzz", "aaa"]
    );
    let lifecycle = lifecycle_with(|l| l.epithets = epithets.clone());
    let day = date(768, 5, 5);
    for yearly_first in [true, false] {
        let mut store = store_of(vec![person(1, date(720, 5, 5), "a", Sex::Male)]);
        let mut env = Env::new("file-order");
        if yearly_first {
            store
                .run_birthdays(&mut world(&lifecycle, &mut env, &PAGAN), day)
                .expect("birthdays");
            store
                .report_happening(
                    &mut world(&lifecycle, &mut env, &PAGAN),
                    1,
                    "pilgrimage",
                    day,
                )
                .expect("happening");
        } else {
            store
                .report_happening(
                    &mut world(&lifecycle, &mut env, &PAGAN),
                    1,
                    "pilgrimage",
                    day,
                )
                .expect("happening");
            store
                .run_birthdays(&mut world(&lifecycle, &mut env, &PAGAN), day)
                .expect("birthdays");
        }
        assert_eq!(
            shown(get(&store, 1), &lifecycle.epithets),
            Some("zzz"),
            "yearly first: {yearly_first}"
        );
    }
}

#[test]
fn the_shown_name_ends_with_the_shown_epithet_and_a_save_and_the_archive_keep_it() {
    let lifecycle = &rules().lifecycle;
    let father = {
        let mut f = person(2, date(700, 1, 1), "a", Sex::Male);
        "Domnall".clone_into(&mut f.name);
        f
    };
    let mut son = holding(&[("find", date(740, 1, 1)), ("the_wise", date(741, 1, 1))]);
    "Áed".clone_into(&mut son.name);
    son.id = 3;
    son.father = 2;
    // The 5a shown name, then the shown epithet's text; the base name is untouched.
    assert_eq!(
        shown_name(&son, Some(&father), lifecycle),
        "Áed mac Domnaill the Wise"
    );
    assert_eq!(son.name, "Áed");
    son.life.epithets.clear();
    assert_eq!(
        shown_name(&son, Some(&father), lifecycle),
        "Áed mac Domnaill"
    );
    son.life.epithets.insert("find".into(), date(740, 1, 1));
    assert_eq!(shown_name(&son, None, lifecycle), "Áed Find ('the Fair')");
    // Gaining an epithet does not touch the stored base name, and an archived record keeps its epithets across a reopening.
    let mut store = store_of(vec![father, son]);
    let mut env = Env::new("archived-epithets");
    store
        .die_with_events(
            &mut world(lifecycle, &mut env, &PAGAN),
            3,
            date(770, 1, 1),
            "fever",
        )
        .expect("death");
    let read = env.archive.get(3).expect("read").expect("archived");
    assert_eq!(read.name, "Áed");
    assert_eq!(
        read.epithets().collect::<Vec<_>>(),
        [("find", date(740, 1, 1))]
    );
}
