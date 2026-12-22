//! Happenings, passion growth, renewal, decay and target names.

use super::*;

// --- Happenings ------------------------------------------------------------------------------------------------------------------

fn event_world<'a>(
    lifecycle: &'a LifeCycle,
    env: &'a mut Env,
    pops: &'a Pops,
) -> World<'a, Pops, Archive, LifeLog> {
    World {
        rules: &rules().events,
        ..world(lifecycle, env, pops, 7)
    }
}

fn sure(lifecycle: &mut LifeCycle, rule: &str) {
    lifecycle
        .connections
        .strands
        .happenings
        .get_mut(rule)
        .expect("a rule")
        .chance_ppb = PPB;
}

#[test]
fn an_insult_gives_the_stress_event_and_the_insulters_hatred_in_the_insulted() {
    let mut lifecycle = certain(&[]);
    sure(&mut lifecycle, "insult");
    let pops = Pops::new();
    let mut env = Env::new("insult");
    let mut store = store_of(vec![
        housed(man(1, 30, "h"), "ui_neill"),
        housed(man(2, 30, "h"), "ui_neill"),
    ]);
    let stress_before = get(&store, 1).personality.stress;
    store
        .report_happening_with(
            &mut event_world(&lifecycle, &mut env, &pops),
            1,
            "insulted",
            Some(2),
            today(),
        )
        .expect("insulted");
    assert_eq!(strength(&store, 1, 2, "hatred"), 1);
    assert_eq!(strength(&store, 2, 1, "hatred"), 0);
    assert!(get(&store, 1).personality.stress > stress_before);
    assert_eq!(
        env.lines(1).last().map(String::as_str),
        Some("c1 came to hate c2.")
    );
}

#[test]
fn a_killing_reported_after_the_victim_is_archived_gives_each_surviving_relative_hatred_and_the_passion_once()
 {
    let mut lifecycle = certain(&[]);
    lifecycle.connections.passions.coarse_ppb = PPB;
    for moment in &mut lifecycle.connections.passions.moments {
        if moment.key == "kin_killed" {
            moment.chance_ppb = PPB;
        }
    }
    let pops = Pops::new();
    let mut env = Env::new("killing");
    // The victim (10) is archived: his father 11, his son 12 and his wife 13 live on; so does the killer, 20, of another house.
    let mut victim = housed(man(10, 40, "h"), "ui_neill");
    victim.father = 11;
    victim.children = vec![12];
    victim.spouses = vec![13];
    victim.death = Some(date(768, 1, 1));
    env.archive.append(&victim).expect("archive");
    let mut son = coarse(housed(man(12, 15, "h"), "ui_neill"));
    son.father = 10;
    let mut wife = housed(woman(13, 38, "h"), "ui_neill");
    wife.spouses = vec![10];
    let mut store = store_of(vec![
        housed(man(11, 65, "h"), "ui_neill"),
        son,
        wife,
        housed(man(20, 35, "h"), "ui_briain"),
    ]);
    store
        .report_killing(
            &mut world(&lifecycle, &mut env, &pops, 7),
            10,
            20,
            date(768, 1, 2),
        )
        .expect("a killing");
    for relative in [11, 12, 13] {
        assert_eq!(
            strength(&store, relative, 20, "hatred"),
            1,
            "relative {relative}"
        );
        let passions = &get(&store, relative).ties.passions;
        assert_eq!(passions.len(), 1, "relative {relative}");
        assert_eq!(
            passions[0].target,
            PassionTarget {
                kind: 2,
                key: "ui_briain".into()
            }
        );
        assert_eq!((passions[0].kind, passions[0].strength), (2, 3));
    }
    assert_eq!(strength(&store, 20, 11, "hatred"), 0);
    assert!(get(&store, 20).ties.passions.is_empty());
}

#[test]
fn a_dead_killer_draws_no_hatred_but_the_passion_toward_his_house_and_a_houseless_one_none() {
    let mut lifecycle = certain(&[]);
    lifecycle.connections.passions.full_ppb = PPB;
    for moment in &mut lifecycle.connections.passions.moments {
        if moment.key == "kin_killed" {
            moment.chance_ppb = PPB;
        }
    }
    let pops = Pops::new();
    let mut env = Env::new("dead-killer");
    let mut killer = housed(man(20, 35, "h"), "ui_briain");
    killer.death = Some(date(768, 1, 2));
    env.archive.append(&killer).expect("archive");
    let mut houseless = man(21, 35, "h");
    houseless.death = Some(date(768, 1, 2));
    env.archive.append(&houseless).expect("archive");
    let mut victim = housed(man(10, 40, "h"), "ui_neill");
    victim.death = Some(date(768, 1, 1));
    victim.spouses = vec![13];
    env.archive.append(&victim).expect("archive");
    let mut wife = housed(woman(13, 38, "h"), "ui_neill");
    wife.spouses = vec![10];
    let mut store = store_of(vec![wife]);
    let mut world = world(&lifecycle, &mut env, &pops, 7);
    store
        .report_killing(&mut world, 10, 20, date(768, 1, 3))
        .expect("a killing");
    assert_eq!(strength(&store, 13, 20, "hatred"), 0);
    assert_eq!(get(&store, 13).ties.passions.len(), 1);
    assert_eq!(get(&store, 13).ties.passions[0].target.key, "ui_briain");
    // A houseless killer: no passion (and no new one).
    store
        .report_killing(&mut world, 10, 21, date(768, 1, 4))
        .expect("a killing");
    assert_eq!(get(&store, 13).ties.passions.len(), 1);
}

#[test]
fn long_rule_needs_ten_years_of_the_marker_at_the_location_and_a_move_or_a_new_marker_restarts_it()
{
    let mut lifecycle = certain(&[]);
    sure_moment(&mut lifecycle, "long_rule");
    let pops = Pops::new();
    let run = |office_since: GameTime, location_since: GameTime| {
        let mut ruler = ruler(man(1, 40, "h"));
        ruler.ties.office_since = Some(office_since);
        ruler.ties.location_since = location_since;
        let mut env = Env::new("long-rule");
        let mut store = store_of(vec![ruler]);
        birthdays(&mut store, &lifecycle, &mut env, &pops, today());
        (get(&store, 1).ties.passions.clone(), env.lines(1))
    };
    let (passions, lines) = run(date(750, 1, 1), date(750, 1, 1));
    assert_eq!(passions.len(), 1);
    assert_eq!(
        passions[0].target,
        PassionTarget {
            kind: 0,
            key: "h".into()
        }
    );
    assert_eq!((passions[0].kind, passions[0].strength), (1, 3));
    assert_eq!(lines, vec!["c1 came to love h."]);
    // Nine years at the location, however long the marker; nine years of the marker, however long at the location.
    assert!(run(date(750, 1, 1), date(759, 6, 1)).0.is_empty());
    assert!(run(date(759, 6, 1), date(750, 1, 1)).0.is_empty());
}

#[test]
fn a_passion_that_fades_to_nothing_ends_with_its_line_and_a_tenth_point_logs() {
    let mut lifecycle = certain(&[]);
    sure_moment(&mut lifecycle, "long_rule");
    let pops = Pops::new();
    let mut env = Env::new("passion-lines");
    let mut c = ruler(man(1, 40, "h"));
    c.ties.office_since = Some(date(750, 1, 1));
    c.ties.location_since = date(750, 1, 1);
    c.ties.passions.push(love_of("h", 9, date(767, 1, 1)));
    let mut store = store_of(vec![c]);
    birthdays(&mut store, &lifecycle, &mut env, &pops, today());
    assert_eq!(get(&store, 1).ties.passions[0].strength, 10);
    assert_eq!(
        env.lines(1),
        vec!["c1's love for h became a burning passion."]
    );
    let lifecycle = certain(&[]);
    let mut c = man(2, 40, "h");
    c.ties.passions.push(love_of("h", 1, date(750, 1, 1)));
    let mut store = store_of(vec![c]);
    birthdays(&mut store, &lifecycle, &mut env, &pops, today());
    assert!(get(&store, 2).ties.passions.is_empty());
    assert_eq!(env.lines(2), vec!["c2's love for h faded."]);
}

// --- Review 1 ----------------------------------------------------------------------------------------------------------------------

fn stress_of(store: &CharacterStore, id: u64) -> i64 {
    get(store, id).personality.stress
}

#[test]
fn survivors_of_one_battle_each_get_a_count_one_stress_event_and_each_pair_one_friend_roll() {
    let mut lifecycle = certain(&[]);
    sure(&mut lifecycle, "battle_comrades");
    let pops = Pops::new();
    // The battle event of the shipped data, and a control character who survives one battle alone.
    let events = events_from(
        "[[event]]\nid = \"battle_stress\"\ntrigger = \"happening:battle_survived\"\nchance = 1\neffects = [{ stress = 7 }, { count = \"battles_survived\", add = 1 }]\ntext = \"{name} survived a battle.\"\n",
    );
    let mut env = Env::new("battle");
    let mut store = store_of(vec![
        housed(man(1, 30, "h"), "ui_neill"),
        housed(man(2, 30, "h"), "ui_neill"),
        housed(man(3, 30, "h"), "ui_neill"),
    ]);
    {
        let mut world = World {
            rules: events,
            ..world(&lifecycle, &mut env, &pops, 7)
        };
        for survivor in [1, 2, 3] {
            store
                .report_happening_with(&mut world, survivor, "battle_survived", None, today())
                .expect("battle survived");
        }
        for (a, b) in [(1, 2), (1, 3), (2, 3)] {
            store
                .report_happening_with(&mut world, a, "battle_comrades", Some(b), today())
                .expect("comrades");
        }
    }
    for id in [1, 2, 3] {
        // Exactly one stress event and one count each, whatever the pairs did.
        assert_eq!(stress_of(&store, id), 7_000, "survivor {id}");
        assert_eq!(
            get(&store, id).life.counters.get("battles_survived"),
            Some(&1)
        );
    }
    for (a, b) in [(1, 2), (1, 3), (2, 3)] {
        assert_eq!(strength(&store, a, b, "friend"), 1);
        assert_eq!(strength(&store, b, a, "friend"), 1);
    }
}

#[test]
fn a_rescue_and_a_duel_with_a_live_counterpart_and_nothing_for_one_a_fatal_event_killed() {
    let mut lifecycle = certain(&[]);
    sure(&mut lifecycle, "rescue");
    sure(&mut lifecycle, "duel");
    let pops = Pops::new();
    let mut env = Env::new("rescue");
    let mut store = store_of(vec![
        housed(man(1, 30, "h"), "ui_neill"),
        housed(man(2, 30, "h"), "ui_neill"),
        housed(man(3, 30, "h"), "ui_neill"),
        housed(man(4, 30, "h"), "ui_neill"),
    ]);
    {
        let mut world = world(&lifecycle, &mut env, &pops, 7);
        store
            .report_happening_with(&mut world, 1, "rescued", Some(2), today())
            .expect("rescued");
        assert_eq!(
            (
                strength(&store, 1, 2, "love"),
                strength(&store, 1, 2, "respect")
            ),
            (1, 1)
        );
        assert_eq!(
            (
                strength(&store, 2, 1, "love"),
                strength(&store, 2, 1, "respect")
            ),
            (0, 0)
        );
        store
            .report_happening_with(&mut world, 1, "duel", Some(2), today())
            .expect("duel");
        assert_eq!(
            (
                strength(&store, 1, 2, "rival"),
                strength(&store, 2, 1, "rival")
            ),
            (1, 1)
        );
        assert_eq!(
            (
                strength(&store, 1, 2, "respect"),
                strength(&store, 2, 1, "respect")
            ),
            (2, 1)
        );
    }
    // An earlier event kills the character the happening is reported to: its strands never run, for either end.
    let fatal = events_from(
        "[[event]]\nid = \"fatal_rescue\"\ntrigger = \"happening:rescued\"\nchance = 1\neffects = [{ die = \"misadventure\" }]\ntext = \"{name} died.\"\n\n[[event]]\nid = \"fatal_duel\"\ntrigger = \"happening:duel\"\nchance = 1\neffects = [{ die = \"the duel\" }]\ntext = \"{name} died.\"\n",
    );
    let mut world = World {
        rules: fatal,
        ..world(&lifecycle, &mut env, &pops, 7)
    };
    store
        .report_happening_with(&mut world, 3, "rescued", Some(4), today())
        .expect("rescued");
    assert!(store.get(3).is_none());
    assert_eq!(strength(&store, 4, 3, "love"), 0);
    assert!(get(&store, 4).ties.links.is_empty());
    store
        .report_happening_with(&mut world, 1, "duel", Some(4), today())
        .expect("duel");
    assert!(store.get(1).is_none());
    assert_eq!(
        (
            strength(&store, 4, 1, "rival"),
            strength(&store, 4, 1, "respect")
        ),
        (0, 0)
    );
    // A counterpart who is not live gets nothing and is no error.
    store
        .report_happening_with(&mut world, 2, "insulted", Some(99), today())
        .expect("a missing counterpart");
    assert_eq!(strength(&store, 2, 99, "hatred"), 0);
}

#[test]
fn a_renewing_moment_on_the_due_date_prevents_the_fade_that_was_due_that_day() {
    let pops = Pops::new();
    let mut env = Env::new("renewal");
    // Renewed on 3 March 758, so the first point is due exactly on the birthday of 768.
    let build = |lifecycle: &LifeCycle| {
        let mut c = ruler(man(1, 40, "h"));
        c.ties.office_since = Some(date(750, 1, 1));
        c.ties.location_since = date(750, 1, 1);
        c.ties.passions.push(love_of("h", 5, date(758, 3, 3)));
        let mut store = store_of(vec![c]);
        let mut env = Env::new("renewal-run");
        birthdays(&mut store, lifecycle, &mut env, &Pops::new(), today());
        store
    };
    // Without a renewing moment it fades.
    let faded = build(&certain(&[]));
    assert_eq!(get(&faded, 1).ties.passions[0].strength, 4);
    // With one it renews first: a point gained, none lost.
    let mut lifecycle = certain(&[]);
    sure_moment(&mut lifecycle, "long_rule");
    let renewed = build(&lifecycle);
    let passion = &get(&renewed, 1).ties.passions[0];
    assert_eq!((passion.strength, passion.renewed), (6, today()));
    let _ = (&pops, &mut env);
}

#[test]
fn a_passion_fades_one_point_for_each_full_interval_across_a_save() {
    let lifecycle = certain(&[]);
    let pops = Pops::new();
    let mut env = Env::new("passion-fade");
    let mut c = man(1, 40, "h");
    c.ties.passions.push(love_of("h", 5, date(750, 1, 1)));
    let mut store = store_of(vec![c]);
    birthdays(&mut store, &lifecycle, &mut env, &pops, today());
    let passion = &get(&store, 1).ties.passions[0];
    assert_eq!((passion.strength, passion.last_fade), (4, date(760, 1, 1)));
    let mut store = reloaded(&store);
    birthdays(&mut store, &lifecycle, &mut env, &pops, date(769, 3, 3));
    assert_eq!(get(&store, 1).ties.passions[0].strength, 4);
    birthdays(&mut store, &lifecycle, &mut env, &pops, date(770, 3, 3));
    assert_eq!(get(&store, 1).ties.passions[0].strength, 3);
}

#[test]
fn a_passion_line_names_its_target_by_the_sources_display_name_and_state_keeps_the_key() {
    let mut lifecycle = certain(&[]);
    sure_moment(&mut lifecycle, "long_rule");
    let mut ruler = ruler(man(1, 40, "h"));
    ruler.ties.office_since = Some(date(750, 1, 1));
    ruler.ties.location_since = date(750, 1, 1);
    for (pops, line) in [
        (Pops::new(), "c1 came to love h."),
        (Pops::new().named(), "c1 came to love the place of h."),
    ] {
        let mut env = Env::new("names");
        let mut store = store_of(vec![ruler.clone()]);
        birthdays(&mut store, &lifecycle, &mut env, &pops, today());
        assert_eq!(env.lines(1), vec![line]);
        assert_eq!(get(&store, 1).ties.passions[0].target.key, "h");
    }
}

#[test]
fn a_killer_who_is_close_kin_of_the_victim_still_gets_the_event_but_no_hatred_of_himself() {
    let mut lifecycle = certain(&[]);
    lifecycle.connections.passions.full_ppb = PPB;
    for moment in &mut lifecycle.connections.passions.moments {
        if moment.key == "kin_killed" {
            moment.chance_ppb = PPB;
        }
    }
    let events = events_from(
        "[[event]]\nid = \"grief\"\ntrigger = \"happening:kin_killed\"\nchance = 1\neffects = [{ stress = 9 }]\ntext = \"{name} grieved.\"\n",
    );
    let pops = Pops::new();
    let mut env = Env::new("kin-killer");
    let mut victim = housed(man(10, 40, "h"), "ui_neill");
    victim.father = 11;
    victim.death = Some(date(768, 1, 1));
    env.archive.append(&victim).expect("archive");
    let mut brother = housed(man(12, 35, "h"), "ui_neill");
    brother.father = 11;
    let mut store = store_of(vec![housed(man(11, 65, "h"), "ui_neill"), brother]);
    store
        .report_killing(
            &mut World {
                rules: events,
                ..world(&lifecycle, &mut env, &pops, 7)
            },
            10,
            12,
            date(768, 1, 2),
        )
        .expect("a killing");
    // The father and the brother-killer both grieve; the father hates the killer, the killer none of himself.
    assert_eq!(stress_of(&store, 11), 9_000);
    assert_eq!(stress_of(&store, 12), 9_000);
    assert_eq!(strength(&store, 11, 12, "hatred"), 1);
    assert_eq!(strength(&store, 12, 12, "hatred"), 0);
}

#[test]
fn the_ledger_names_a_place_by_the_scenarios_display_name_and_nothing_else() {
    let mut economy = ck_economy::EconomyState::default();
    let reach = BTreeMap::new();
    let names: BTreeMap<String, String> = [("armagh".to_owned(), "Ard Mhacha".to_owned())].into();
    let ledger = ck_characters::Ledger::with_nearby(&mut economy, &reach).with_place_names(&names);
    assert_eq!(
        ledger.target_name("place", "armagh").as_deref(),
        Some("Ard Mhacha")
    );
    assert_eq!(ledger.target_name("place", "unknown"), None);
    assert_eq!(ledger.target_name("religion", "armagh"), None);
}
