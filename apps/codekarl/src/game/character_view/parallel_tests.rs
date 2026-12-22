//! Compare the dispatched tabs against an independent serial traversal.

use super::*;
use ck_characters::{GeneticRecord, PersonalityRecord, PopLocator, UNKNOWN};
use ck_sim::{Canonical, GameTime};

fn record(id: u64, value: i64, rules: &Rules) -> Character {
    let mut c = Character {
        id,
        name: format!("Person {id}"),
        sex: Sex::Male,
        birth: GameTime::from_hours(0),
        death: None,
        pop: PopLocator {
            place: "fixture".into(),
            slot: 0,
        },
        father: UNKNOWN,
        mother: UNKNOWN,
        spouses: Vec::new(),
        children: Vec::new(),
        office: None,
        full_until: None,
        genetics: Box::new(GeneticRecord::default()),
        personality: PersonalityRecord::default(),
        life: Box::default(),
        ties: Box::default(),
    };
    c.genetics.value[0] = 160_000 + value;
    c.genetics.value[9..13].copy_from_slice(&[1_000, -2_000, 6_500, 12_000]);
    c.life.height_offset = value;
    c.life.weight = 70_500 + value;
    c.life
        .skills
        .insert(rules.events.skills.list[0].clone(), value);
    c.personality.vice[0] = -value;
    c.personality.manner[0] = value;
    c.personality.stress = 35_000 + value;
    c.personality.honour = -value;
    c.personality.popularity = value;
    c.personality.fame = -500;
    let graded = rules
        .events
        .catalog_order
        .iter()
        .find(|key| {
            let entry = &rules.events.catalog[*key];
            entry.graded
                && !entry.inherited
                && !matches!(entry.kind, Kind::InheritedTrait | Kind::MindTrait)
        })
        .expect("graded attribute");
    let ungraded = rules
        .events
        .catalog_order
        .iter()
        .find(|key| {
            let entry = &rules.events.catalog[*key];
            !entry.graded
                && !entry.inherited
                && !matches!(entry.kind, Kind::InheritedTrait | Kind::MindTrait)
        })
        .expect("ungraded attribute");
    if id == 7 {
        c.life.grades.insert(graded.clone(), 3);
    } else if id == 42 {
        c.life.grades.insert(ungraded.clone(), 1);
    }
    c
}

// Use the canonical fixture format, preserving exactly the live record set.
fn store_of(records: Vec<Character>) -> CharacterStore {
    let next = records.iter().map(|c| c.id).max().unwrap_or(0) + 1;
    let live: BTreeMap<u64, Character> = records.into_iter().map(|c| (c.id, c)).collect();
    let mut bytes = Vec::new();
    next.encode(&mut bytes).unwrap();
    live.encode(&mut bytes).unwrap();
    0_u64.encode(&mut bytes).unwrap();
    0_u64.encode(&mut bytes).unwrap();
    Option::<GameTime>::None.encode(&mut bytes).unwrap();
    BTreeMap::<String, String>::new()
        .encode(&mut bytes)
        .unwrap();
    CharacterStore::from_bytes(&bytes).unwrap()
}

fn compare_tabs(store: &CharacterStore, view: &CharacterView, rules: &Rules) {
    let serial: BTreeMap<_, _> = store.iter().map(|c| (c.id, first_tab(c, rules))).collect();
    assert_eq!(
        view.tabs.keys().collect::<Vec<_>>(),
        serial.keys().collect::<Vec<_>>()
    );
    assert_eq!(view.tabs, serial);
    assert_eq!(
        view.cards.iter().map(|card| card.id).collect::<Vec<_>>(),
        serial.keys().copied().collect::<Vec<_>>()
    );
}

#[test]
fn ck634_live_first_tabs_match_serial_on_one_and_eight_threads() {
    let rules = ck_economy::fixtures::shipped();
    for threads in [1, 8] {
        rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .build()
            .unwrap()
            .install(|| {
                let empty = BTreeMap::new();
                let houses = Houses::default();
                let inputs = Inputs {
                    rules: &rules,
                    places: &empty,
                    english: &empty,
                    houses: &houses,
                    slots: &empty,
                };
                let economy = EconomyState::default();
                let date = Date {
                    year: 768,
                    month: 10,
                    day: 9,
                    hour: 13,
                };
                let records = vec![
                    record(42, 4_500, &rules),
                    record(7, 1_500, &rules),
                    record(103, -500, &rules),
                ];
                for count in 0..=records.len() {
                    let store = store_of(records[..count].to_vec());
                    let view = build(&store, &economy, &inputs, date);
                    compare_tabs(&store, &view, &rules);
                }
                let store = store_of(records.clone());
                let original = build(&store, &economy, &inputs, date);
                assert_eq!(
                    original.tabs.keys().copied().collect::<Vec<_>>(),
                    [7, 42, 103]
                );
                assert_ne!(original.tabs[&7].traits, original.tabs[&42].traits);
                assert_ne!(original.tabs[&7].body, original.tabs[&42].body);
                let keep = original.clone();
                let mut changed = records;
                changed.retain(|c| c.id != 42);
                changed.iter_mut().find(|c| c.id == 7).unwrap().life.weight += 5_000;
                let new_store = store_of(changed);
                let new_view = build(&new_store, &economy, &inputs, Date { day: 10, ..date });
                compare_tabs(&new_store, &new_view, &rules);
                assert_eq!(original, keep);
                assert!(new_view.first_tab(42).is_none());
                assert_ne!(original.first_tab(7), new_view.first_tab(7));
            });
    }
}
