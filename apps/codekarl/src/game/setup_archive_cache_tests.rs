//! CK-490: external archive changes must be seen at the next pass.
use super::*;
use ck_characters::{ArchiveSink, Character, GeneticRecord, PersonalityRecord, PopLocator, Sex};
use ck_sim::Canonical;
use std::io::{Seek, SeekFrom, Write};
use std::os::unix::fs::PermissionsExt;

fn dead(id: u64, father: u64) -> Character {
    let born = GameTime::from_date(Date {
        year: 700,
        month: 1,
        day: 1,
        hour: 0,
    })
    .unwrap();
    let died = GameTime::from_date(Date {
        year: 768,
        month: 1,
        day: 1,
        hour: 0,
    })
    .unwrap();
    Character {
        id,
        name: format!("c{id}"),
        sex: Sex::Male,
        birth: born,
        death: Some(died),
        pop: PopLocator {
            place: "fixture".to_owned(),
            slot: 0,
        },
        father,
        mother: ck_characters::UNKNOWN,
        spouses: Vec::new(),
        children: Vec::new(),
        office: None,
        full_until: None,
        genetics: Box::new(GeneticRecord::default()),
        personality: PersonalityRecord::default(),
        life: Box::default(),
        ties: Box::default(),
    }
}

#[test]
fn external_append_and_same_length_parent_edit_are_seen_next_pass() {
    let dir = crate::testing::Dir::new();
    let path = dir.0.join("ARCH");
    let first = dead(1, 101);
    let second = dead(2, 102);
    let mut other = ck_characters::Archive::open(&path).unwrap();
    other.append_all(std::slice::from_ref(&first)).unwrap();
    let mut cache = ArchiveCache::default();
    assert_eq!(cache.open(&dir.0).children_of(101).unwrap(), vec![1]);
    other.append(&second).unwrap();
    assert_eq!(cache.open(&dir.0).children_of(102).unwrap(), vec![2]);

    let before = std::fs::metadata(&path).unwrap();
    let mut changed = first.clone();
    changed.father = 103;
    let bytes = changed.to_bytes().unwrap();
    assert_eq!(bytes.len(), first.to_bytes().unwrap().len());
    let mut file = std::fs::OpenOptions::new().write(true).open(&path).unwrap();
    file.seek(SeekFrom::Start(20)).unwrap();
    file.write_all(&bytes).unwrap();
    file.set_times(
        std::fs::FileTimes::new()
            .set_modified(before.modified().unwrap() + std::time::Duration::from_secs(1)),
    )
    .unwrap();
    assert_eq!(std::fs::metadata(&path).unwrap().len(), before.len());
    let pass = cache.open(&dir.0);
    assert!(pass.children_of(101).unwrap().is_empty());
    assert_eq!(pass.children_of(103).unwrap(), vec![1]);
}

#[test]
fn inaccessible_file_is_down_for_one_pass_and_recovers() {
    let dir = crate::testing::Dir::new();
    let path = dir.0.join("ARCH");
    let first = dead(1, 101);
    ck_characters::Archive::open(&path)
        .unwrap()
        .append(&first)
        .unwrap();
    let mut cache = ArchiveCache::default();
    assert_eq!(cache.open(&dir.0).children_of(101).unwrap(), vec![1]);
    let before = std::fs::metadata(&path).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o444)).unwrap();
    {
        let mut pass = cache.open(&dir.0);
        assert!(pass.children_of(101).is_err());
        assert!(pass.append(&dead(2, 102)).is_err());
    }
    let after = std::fs::metadata(&path).unwrap();
    assert_eq!(before.len(), after.len());
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
    let mut pass = cache.open(&dir.0);
    assert_eq!(pass.children_of(101).unwrap(), vec![1]);
    pass.append(&dead(2, 102)).unwrap();
    assert_eq!(pass.children_of(102).unwrap(), vec![2]);
}

#[test]
fn down_pass_refuses_ancestry_then_a_real_death_and_recovers() {
    struct Pops;
    impl ck_characters::Populations for Pops {
        fn heads(&self, _: &PopLocator) -> Option<u64> {
            Some(10)
        }
        fn culture(&self, _: &PopLocator) -> Option<String> {
            Some("ulaid".into())
        }
        fn distance_m(&self, _: &PopLocator, _: &PopLocator) -> Option<u64> {
            Some(0)
        }
        fn move_head(
            &self,
            _: &PopLocator,
            _: &PopLocator,
            _: bool,
        ) -> Result<ck_economy::MoveUndo, ck_characters::Error> {
            Err(ck_characters::Error::Pop)
        }
        fn restore_move(&self, _: &ck_economy::MoveUndo) {}
    }
    let dir = crate::testing::Dir::new();
    let path = dir.0.join("ARCH");
    let existing = dead(1, 101);
    ck_characters::Archive::open(&path)
        .unwrap()
        .append(&existing)
        .unwrap();
    let mut cache = ArchiveCache::default();
    assert_eq!(cache.open(&dir.0).children_of(101).unwrap(), vec![1]);
    let mut living = dead(2, ck_characters::UNKNOWN);
    living.death = None;
    let mut bytes = Vec::new();
    3_u64.encode(&mut bytes).unwrap();
    BTreeMap::from([(2_u64, living)])
        .encode(&mut bytes)
        .unwrap();
    0_u64.encode(&mut bytes).unwrap();
    0_u64.encode(&mut bytes).unwrap();
    Option::<GameTime>::None.encode(&mut bytes).unwrap();
    BTreeMap::<String, String>::new()
        .encode(&mut bytes)
        .unwrap();
    let mut store = ck_characters::CharacterStore::from_bytes(&bytes).unwrap();
    let rules =
        Rules::load(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/game/economy.toml"))
            .unwrap();
    let mut logs = ck_characters::LifeLog::open(dir.0.join("LOGS")).unwrap();
    let day = GameTime::from_date(Date {
        year: 768,
        month: 2,
        day: 1,
        hour: 12,
    })
    .unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o444)).unwrap();
    {
        let mut archive = cache.open(&dir.0);
        assert!(
            archive.children_of(101).is_err(),
            "lookup fails before death"
        );
        let mut world = ck_characters::World {
            rules: &rules.events,
            personality: &rules.personality,
            genetics: &rules.genetics,
            lifecycle: &rules.lifecycle,
            seed: 42,
            populations: &Pops,
            archive: &mut archive,
            logs: &mut logs,
        };
        assert!(store.die_with_events(&mut world, 2, day, "fever").is_err());
        assert!(store.get(2).is_some(), "death was refused");
        store.monthly_recovery(&rules.personality).unwrap();
    }
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
    let mut archive = cache.open(&dir.0);
    assert_eq!(archive.children_of(101).unwrap(), vec![1]);
    let mut world = ck_characters::World {
        rules: &rules.events,
        personality: &rules.personality,
        genetics: &rules.genetics,
        lifecycle: &rules.lifecycle,
        seed: 42,
        populations: &Pops,
        archive: &mut archive,
        logs: &mut logs,
    };
    store.die_with_events(&mut world, 2, day, "fever").unwrap();
    assert!(store.get(2).is_none());
}

#[test]
fn replacement_storage_is_opened_and_refused_write_discards_cache() {
    let a = crate::testing::Dir::new();
    let b = crate::testing::Dir::new();
    ck_characters::Archive::open(a.0.join("ARCH"))
        .unwrap()
        .append(&dead(1, 101))
        .unwrap();
    ck_characters::Archive::open(b.0.join("ARCH"))
        .unwrap()
        .append(&dead(2, 102))
        .unwrap();
    let mut cache = ArchiveCache::default();
    assert_eq!(cache.open(&a.0).children_of(101).unwrap(), vec![1]);
    {
        let mut pass = cache.open(&b.0);
        assert!(pass.children_of(101).unwrap().is_empty());
        assert_eq!(pass.children_of(102).unwrap(), vec![2]);
        assert!(pass.append(&dead(2, 102)).is_err());
    }
    assert_eq!(cache.open(&b.0).children_of(102).unwrap(), vec![2]);
}
