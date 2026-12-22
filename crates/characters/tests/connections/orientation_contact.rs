//! Orientation, contact and candidate discovery.

use super::*;

fn newborn(place: &str, sex: Sex) -> NewCharacter {
    NewCharacter {
        name: String::new(),
        sex,
        birth: date(768, 1, 1),
        pop: locator(place, 0),
        house: String::new(),
    }
}

#[test]
fn orientation_is_rolled_at_birth_by_the_weights_and_a_gay_or_bisexual_parent_boosts_gay_and_bisexual()
 {
    let lifecycle = &rules().lifecycle;
    let pops = Pops::new();
    let mut store = CharacterStore::default();
    let count = |store: &CharacterStore, which: Orientation, ids: &[u64]| {
        ids.iter()
            .filter(|id| get(store, **id).ties.orientation == which)
            .count()
    };
    // Founders: 92 straight, 4 gay, 3 bisexual, 1 asexual of 100.
    let founders: Vec<u64> = (0..1500)
        .map(|_| {
            store
                .create_founder(
                    &context(lifecycle),
                    newborn("a", Sex::Male),
                    &irish(),
                    &pops,
                )
                .expect("founder")
        })
        .collect();
    let total = founders.len();
    let near = |got: usize, per_cent: usize| {
        let want = total * per_cent / 100;
        eprintln!("{got} of {total}, want {want}");
        got.abs_diff(want) * 100 <= total * 3
    };
    assert!(near(count(&store, Orientation::Straight, &founders), 92));
    assert!(near(count(&store, Orientation::Gay, &founders), 4));
    assert!(near(count(&store, Orientation::Bisexual, &founders), 3));
    assert!(near(count(&store, Orientation::Asexual, &founders), 1));
    // Children of a gay father and a straight mother: gay and bisexual weights x 1.5, so gay 6 / 101.5 and bisexual 4.5 / 101.5.
    let father = founders
        .iter()
        .copied()
        .find(|id| get(&store, *id).ties.orientation == Orientation::Gay)
        .expect("a gay founder");
    let mother = store
        .create_founder(
            &context(lifecycle),
            newborn("a", Sex::Female),
            &irish(),
            &pops,
        )
        .expect("founder");
    let env = Env::new("orientation");
    let children: Vec<u64> = (0..1500)
        .map(|_| {
            store
                .state_create_child(
                    &context(lifecycle),
                    newborn("a", Sex::Male),
                    &irish(),
                    &Lineage {
                        father,
                        mother,
                        archive: &env.archive,
                    },
                    &pops,
                )
                .expect("child")
        })
        .collect();
    let gay_children = count(&store, Orientation::Gay, &children);
    let bi_children = count(&store, Orientation::Bisexual, &children);
    // The boosted shares (5.9% and 4.4%) are well above the unboosted ones (4% and 3%).
    assert!(
        gay_children * 100 > children.len() * 5,
        "gay {gay_children}"
    );
    assert!(
        bi_children * 100 > children.len() * 4 - children.len() / 2,
        "bisexual {bi_children}"
    );
    // It never changes: a birthday leaves it as it was.
    let mut env = Env::new("orientation-birthday");
    let before = get(&store, children[0]).ties.orientation;
    let mut world = world(lifecycle, &mut env, &pops, 7);
    store
        .run_birthdays(&mut world, date(769, 1, 1))
        .expect("birthdays");
    assert_eq!(get(&store, children[0]).ties.orientation, before);
}

#[test]
fn a_new_character_records_when_it_joined_its_place_and_its_pop() {
    let lifecycle = &rules().lifecycle;
    let pops = Pops::new();
    let mut store = CharacterStore::default();
    let id = store
        .create_founder(
            &context(lifecycle),
            newborn("a", Sex::Male),
            &irish(),
            &pops,
        )
        .expect("founder");
    let c = get(&store, id);
    assert_eq!(c.ties.location_since, date(768, 1, 1));
    assert_eq!(c.ties.in_pop_since, date(768, 1, 1));
    assert_eq!(c.ties.office_since, None);
}

#[test]
fn the_office_marker_dates_only_a_different_value_and_a_move_dates_the_pop_and_the_place() {
    let lifecycle = &rules().lifecycle;
    let pops = Pops::new();
    let mut env = Env::new("since");
    let mut first = man(1, 40, "a");
    first.ties.location_since = date(750, 1, 1);
    first.ties.in_pop_since = date(751, 1, 1);
    let mut store = store_of(vec![first]);
    store
        .set_office(1, Some(Office::Ruler), date(760, 1, 1))
        .expect("office");
    assert_eq!(get(&store, 1).ties.office_since, Some(date(760, 1, 1)));
    store
        .set_office(1, Some(Office::Ruler), date(765, 1, 1))
        .expect("same marker");
    assert_eq!(get(&store, 1).ties.office_since, Some(date(760, 1, 1)));
    store
        .set_office(1, Some(Office::Heir), date(766, 1, 1))
        .expect("a different one");
    assert_eq!(get(&store, 1).ties.office_since, Some(date(766, 1, 1)));
    let mut world = world(lifecycle, &mut env, &pops, 7);
    // A move to another slot of the same place dates the pop only; one to another place dates both.
    store
        .move_to_with_events(&mut world, 1, locator("a", 1), date(767, 1, 1))
        .expect("move");
    assert_eq!(get(&store, 1).ties.in_pop_since, date(767, 1, 1));
    // The place did not change: its date stays the one it had.
    assert_eq!(get(&store, 1).ties.location_since, date(750, 1, 1));
    let before = get(&store, 1).ties.location_since;
    store
        .move_to_with_events(&mut world, 1, locator("b", 0), date(767, 6, 1))
        .expect("move");
    assert_eq!(get(&store, 1).ties.in_pop_since, date(767, 6, 1));
    assert_eq!(get(&store, 1).ties.location_since, date(767, 6, 1));
    assert_ne!(before, date(767, 6, 1));
}

#[test]
fn contact_is_the_highest_shared_live_setting_plus_the_extra_for_each_further_one() {
    let lifecycle = &rules().lifecycle;
    let pops = Pops::new()
        .kind("m", 0, "clergy")
        .kind("c", 0, "peasant")
        .kind("c", 1, "peasant");
    let store = store_of(vec![
        // household: the same pop and the same non-empty house.
        housed(man(1, 30, "h"), "ui_neill"),
        housed(man(2, 30, "h"), "ui_neill"),
        // not a household: unrelated and houseless in one pop.
        man(3, 30, "h"),
        man(4, 30, "h"),
        // a household of close kin without a house: parent and child.
        man(5, 50, "k"),
        {
            let mut son = man(6, 20, "k");
            son.father = 5;
            son
        },
        // monastery: the same clergy pop (and no house, no kin).
        man(7, 30, "m"),
        man(8, 30, "m"),
        // same_location: the same place, different pops (peasants, so no court).
        man(9, 30, "c"),
        in_slot(man(10, 30, "c"), 1),
        // somewhere else.
        man(11, 30, "z"),
    ]);
    // household 0.9.
    assert_eq!(contact(&store, lifecycle, &pops, 1, 2), 900_000_000);
    // unrelated houseless characters in one pop are not a household: no setting at all (the pop is a noble one but has no ruler).
    assert_eq!(contact(&store, lifecycle, &pops, 3, 4), 0);
    // parent and child.
    assert_eq!(contact(&store, lifecycle, &pops, 5, 6), 900_000_000);
    // monastery 0.6.
    assert_eq!(contact(&store, lifecycle, &pops, 7, 8), 600_000_000);
    // same_location 0.1.
    assert_eq!(contact(&store, lifecycle, &pops, 9, 10), 100_000_000);
    // another place: none.
    assert_eq!(contact(&store, lifecycle, &pops, 1, 11), 0);
}

#[test]
fn two_nobles_in_one_noble_pop_with_a_ruler_in_another_are_a_court_and_the_extra_setting_caps_at_one()
 {
    let lifecycle = &rules().lifecycle;
    let pops = Pops::new();
    let store = store_of(vec![
        // Two nobles in noble pop slot 0 of place "k", and a ruler in slot 1 of the same place.
        man(1, 30, "k"),
        man(2, 30, "k"),
        ruler(in_slot(man(3, 50, "k"), 1)),
        // The same pair at a place with no ruler: no court.
        man(4, 30, "q"),
        man(5, 30, "q"),
        // A house and a court at once: 0.9 + 0.05.
        housed(man(6, 30, "r"), "ui_neill"),
        housed(man(7, 30, "r"), "ui_neill"),
        ruler(in_slot(man(8, 50, "r"), 1)),
    ]);
    assert_eq!(contact(&store, lifecycle, &pops, 1, 2), 500_000_000);
    assert_eq!(contact(&store, lifecycle, &pops, 4, 5), 0);
    assert_eq!(contact(&store, lifecycle, &pops, 6, 7), 950_000_000);
    // The extra setting never takes the contact past 1.
    let mut capped = lifecycle.clone();
    capped.connections.extra_setting_ppb = 900_000_000;
    assert_eq!(contact(&store, &capped, &pops, 6, 7), PPB);
}

#[test]
fn an_inert_setting_gives_no_contact() {
    let mut lifecycle = rules().lifecycle.clone();
    lifecycle
        .connections
        .settings
        .get_mut("household")
        .expect("household")
        .live = false;
    let pops = Pops::new();
    let store = store_of(vec![
        housed(man(1, 30, "h"), "ui_neill"),
        housed(man(2, 30, "h"), "ui_neill"),
    ]);
    assert_eq!(contact(&store, &lifecycle, &pops, 1, 2), 0);
}

// --- The circle ----------------------------------------------------------------------------------------------------------------

#[test]
fn the_circle_holds_the_closest_up_to_its_size_by_contact_then_id_and_ignores_other_locations() {
    let mut lifecycle = rules().lifecycle.clone();
    lifecycle.connections.circle.size = 3;
    let pops = Pops::new();
    let mut env = Env::new("circle");
    // 1 is the subject; 2, 3, 4 are household (0.9), 5, 6 are same_location (0.1); 7 is a child too young to count (age 5).
    let mut characters = vec![housed(man(1, 40, "h"), "ui_neill")];
    for id in [4, 2, 3] {
        characters.push(housed(man(id, 40, "h"), "ui_neill"));
    }
    for id in [6, 5] {
        characters.push(in_slot(man(id, 40, "h"), 1));
    }
    characters.push(housed(man(7, 5, "h"), "ui_neill"));
    let store = store_of(characters);
    let world = world(&lifecycle, &mut env, &pops, 7);
    assert_eq!(
        store.circle_of(&world, 1, today()).expect("circle"),
        vec![2, 3, 4]
    );
    // With room for more, the same-location pair follows the household, by id.
    let mut wide = lifecycle.clone();
    wide.connections.circle.size = 20;
    let mut env = Env::new("circle-wide");
    let world = ck_characters_world(&wide, &mut env, &pops);
    assert_eq!(
        store.circle_of(&world, 1, today()).expect("circle"),
        vec![2, 3, 4, 5, 6]
    );
}

fn ck_characters_world<'a>(
    lifecycle: &'a LifeCycle,
    env: &'a mut Env,
    pops: &'a Pops,
) -> World<'a, Pops, Archive, LifeLog> {
    world(lifecycle, env, pops, 7)
}

#[test]
fn candidate_discovery_does_not_grow_when_characters_are_added_at_an_unrelated_location() {
    let lifecycle = &rules().lifecycle;
    let pops = Pops::new();
    let mut env = Env::new("discovery");
    let mut characters: Vec<Character> = (1..=5)
        .map(|id| housed(man(id, 40, "h"), "ui_neill"))
        .collect();
    let small = store_of(characters.clone());
    characters.extend((100..400).map(|id| man(id, 40, "elsewhere")));
    let large = store_of(characters);
    let work = |store: &CharacterStore, env: &mut Env| {
        store.reset_candidates_visited();
        let world = ck_characters_world(lifecycle, env, &pops);
        store.circle_of(&world, 1, today()).expect("circle");
        store.candidates_visited()
    };
    // The five at the location, once to find the candidates and once to look for a ruler among them.
    assert_eq!(work(&small, &mut env), 10);
    assert_eq!(work(&large, &mut env), work(&small, &mut env));
}

#[test]
fn the_birthday_path_does_no_work_for_characters_at_unrelated_locations_tier_and_house_lookups_included()
 {
    let mut lifecycle = certain(&["friend"]);
    sure_moment(&mut lifecycle, "house_glory");
    let pops = Pops::new();
    let group = || {
        let mut glorious = housed(man(1, 30, "h"), "ui_neill");
        glorious.personality.fame = 20_000;
        vec![
            glorious,
            housed(ruler(man(2, 50, "h")), "ui_neill"),
            housed(man(3, 30, "h"), "ui_neill"),
        ]
    };
    let run = |extra: u64| {
        let mut characters = group();
        // Other locations and houses, with birthdays on other days: nothing of theirs is due.
        characters.extend(
            (100..100 + extra)
                .map(|id| housed(born_on(man(id, 30, "elsewhere"), 6, 6), "ui_other")),
        );
        let mut store = store_of(characters);
        store.reset_candidates_visited();
        let mut env = Env::new("bounded");
        store
            .run_birthdays(&mut world(&lifecycle, &mut env, &pops, 7), today())
            .expect("birthdays");
        // The glorious member of a ruling house gained its passion, so the house lookup ran.
        assert_eq!(get(&store, 1).ties.passions.len(), 1);
        store.candidates_visited()
    };
    let small = run(0);
    assert!(small > 0);
    assert_eq!(run(300), small);
}

#[test]
fn a_zero_boost_with_no_straight_or_asexual_weight_is_refused_when_the_data_loads() {
    let mut text = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../assets/game/lifecycle/connections.toml"),
    )
    .expect("shipped data");
    text = text.replace(
        "weights = { straight = 92, gay = 4, bisexual = 3, asexual = 1 }",
        "weights = { straight = 0, gay = 4, bisexual = 3, asexual = 0 }",
    );
    text = text.replace("parent_boost = 1.5 ", "parent_boost = 0 ");
    let pop_types: Vec<&str> = rules().pop_types.iter().map(|p| p.id.as_str()).collect();
    let error = rules()
        .events
        .parse_connections(
            "connections.toml",
            &text,
            &Registry {
                peoples: &rules().peoples,
                genetics: &rules().genetics,
                pop_types: &pop_types,
            },
        )
        .unwrap_err();
    assert!(
        error.entry.contains("orientation.parent_boost"),
        "{error:?}"
    );
}
