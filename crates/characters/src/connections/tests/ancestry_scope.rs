//! Ancestry caching, exact chance products and seed stability tests.

use super::super::{Chance, Lines, ScopedLines, time_of};
use crate::{
    Archive, ArchiveSink, Character, CharacterStore, GeneticRecord, LifeRecord, PersonalityRecord,
    PopLocator, Sex, UNKNOWN, character_stream,
};
use ck_sim::{Date, GameTime};
use std::collections::BTreeMap;

fn date() -> GameTime {
    GameTime::from_date(Date {
        year: 768,
        month: 1,
        day: 1,
        hour: 0,
    })
    .unwrap()
}

fn person(id: u64) -> Character {
    Character {
        id,
        name: format!("person{id}"),
        sex: Sex::Male,
        birth: date(),
        death: None,
        pop: PopLocator {
            place: "a".into(),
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
        life: Box::new(LifeRecord::default()),
        ties: Box::default(),
    }
}

fn cached(store: &CharacterStore, archive: &Archive, id: u64) -> Lines {
    let mut scope = store.ancestry.0.borrow_mut();
    let mut local = BTreeMap::new();
    let cache = ScopedLines::select(&mut scope, archive.revision(), &mut local);
    store.lines(archive, cache, store.get(id).unwrap()).unwrap()
}

fn fresh(store: &CharacterStore, archive: &Archive, id: u64) -> Lines {
    store
        .lines(archive, &mut BTreeMap::new(), store.get(id).unwrap())
        .unwrap()
}

#[test]
fn signed_chance_keeps_zero_negative_and_double_negative_rules() {
    let mut zero = Chance::default();
    zero.push(0, 1);
    assert_eq!(zero.finish(1_000_000_000), 0);
    let mut negative = Chance::default();
    negative.push(-1, 2);
    assert_eq!(negative.finish(1_000_000_000), 0);
    let mut positive = Chance::default();
    positive.push(-1, 2);
    positive.push(-1, 2);
    assert_eq!(positive.finish(1_000_000_000), 250_000_000);
}

#[test]
fn scoped_ancestry_tracks_subject_ancestor_and_archival_changes() {
    let path = std::env::temp_dir().join(format!("ck384-ancestry-{}", std::process::id()));
    let _ = std::fs::remove_file(&path);
    let mut archive = Archive::open(&path).unwrap();
    archive.begin_scope();
    let mut store = CharacterStore::default();
    for id in 1..=5 {
        store.put(person(id));
    }
    store.set_parents(1, 2, UNKNOWN, date()).unwrap();
    store.begin_ancestry_scope();
    assert_eq!(cached(&store, &archive, 1), fresh(&store, &archive, 1));
    store.set_parents(1, 3, UNKNOWN, date()).unwrap();
    assert_eq!(cached(&store, &archive, 1), fresh(&store, &archive, 1));
    store.set_parents(3, 4, UNKNOWN, date()).unwrap();
    assert_eq!(cached(&store, &archive, 1), fresh(&store, &archive, 1));
    let mut archived = store.take(3).unwrap();
    archived.death = Some(date());
    archive.append(&archived).unwrap();
    assert_eq!(cached(&store, &archive, 1), fresh(&store, &archive, 1));
    assert!(!store.ancestry.0.borrow().as_ref().unwrap().1.is_empty());
    store.end_ancestry_scope();
    store.begin_ancestry_scope();
    assert!(store.ancestry.0.borrow().as_ref().unwrap().1.is_empty());
    assert_eq!(cached(&store, &archive, 1), fresh(&store, &archive, 1));
    let _ = std::fs::remove_file(path);
}

#[test]
fn ck467_period_seeds_survive_round_trip_at_october_and_january_starts() {
    use ck_sim::Canonical;
    for (month, day) in [(10, 9), (1, 1)] {
        let start = time_of(768, month, day).unwrap();
        let closing = time_of(768, 1, 1).unwrap();
        let next_close = time_of(769, 1, 1).unwrap();
        let mut a = CharacterStore::default();
        a.fix_seed(768);
        let generated =
            character_stream(a.stable_seed(0), 17, "rivalry_hatred.767.18", closing).draw();
        a.set_play_seed(768, 100, start);
        let mut b = a.clone();
        b.set_play_seed(768, 200, start);
        let close = |s: &CharacterStore, when| {
            character_stream(s.period_seed(0, when), 17, "rivalry_hatred.767.18", when).draw()
        };
        let daily = |s: &CharacterStore| s.dated_stream(0, 17, "daily", start).unwrap().draw();
        let annual = |s: &CharacterStore| {
            character_stream(
                s.yearly_seed(0, closing).unwrap(),
                17,
                "lover_mode.18",
                closing,
            )
            .draw()
        };
        assert_eq!(generated, close(&a, closing));
        assert_eq!(close(&a, closing), close(&b, closing));
        assert_ne!(daily(&a), daily(&b));
        assert_ne!(annual(&a), annual(&b));
        assert_ne!(close(&a, next_close), close(&b, next_close));
        for original in [&a, &b] {
            let restored = CharacterStore::from_bytes(&original.to_bytes().unwrap()).unwrap();
            assert_eq!(close(original, closing), close(&restored, closing));
            assert_eq!(daily(original), daily(&restored));
            assert_eq!(annual(original), annual(&restored));
        }
    }
}
