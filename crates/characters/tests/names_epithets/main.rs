//! Namesakes and epithets (CK-365, characters slice 5b).
//!
//! Characters whose exact state a case needs are built as records and loaded through the canonical encoding. The events are none
//! (a quiet world), so a happening's roll cannot hide the behaviour under test. A chance that a case needs to be certain is set in a
//! copy of the shipped life-cycle data; the data itself is the shipped data.

use ck_characters::{
    Archive, Character, CharacterStore, Context, GeneticRecord, LifeLog, Lineage, NewCharacter,
    Office, PersonalityRecord, PopLocator, Populations, Sex, UNKNOWN, World, cycle::shown_name,
    genetics::Mendel,
};

use ck_economy::{
    Epithet, EventRules, LifeCycle, PopGenetics, Rules, events::Registry, genetics::PPB,
};

use ck_sim::{Canonical, Date, GameTime};

use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
    sync::{
        OnceLock,
        atomic::{AtomicU64, Ordering},
    },
};

fn at(year: u16, month: u8, day: u8, hour: u8) -> GameTime {
    GameTime::from_date(Date {
        year,
        month,
        day,
        hour,
    })
    .expect("valid date")
}

fn date(year: u16, month: u8, day: u8) -> GameTime {
    at(year, month, day, 0)
}

fn locator(place: &str) -> PopLocator {
    PopLocator {
        place: place.into(),
        slot: 0,
    }
}

fn rules() -> &'static Rules {
    static RULES: OnceLock<Rules> = OnceLock::new();
    RULES.get_or_init(|| {
        Rules::load(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/game/economy.toml"),
        )
        .expect("shipped rules")
    })
}

/// No events at all: a birth or a happening then runs only what the life cycle itself does.
fn quiet() -> &'static EventRules {
    static QUIET: OnceLock<EventRules> = OnceLock::new();
    QUIET.get_or_init(|| {
        let pop_types: Vec<&str> = rules().pop_types.iter().map(|p| p.id.as_str()).collect();
        EventRules::parse(
            "character-events.toml",
            "",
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
        .expect("an events file with no events")
    })
}

fn irish() -> PopGenetics {
    rules().genetics.seed_pop("ulaid").expect("Irish start set")
}

/// The pops: `a` an Irish noble pop (`ulaid`, gaelic) and `e` an English one (`northumbrian`); every pop has the same `religion`.
struct Pops {
    religion: &'static str,
}

impl Populations for Pops {
    fn heads(&self, _: &PopLocator) -> Option<u64> {
        Some(1_000_000)
    }
    fn culture(&self, locator: &PopLocator) -> Option<String> {
        Some(
            match locator.place.as_str() {
                "e" => "northumbrian",
                _ => "ulaid",
            }
            .to_owned(),
        )
    }
    fn kind(&self, _: &PopLocator) -> Option<String> {
        Some("noble".to_owned())
    }
    fn luxuries_pm(&self, _: &PopLocator) -> Option<u16> {
        Some(600)
    }
    fn religion(&self, _: &PopLocator) -> Option<String> {
        Some(self.religion.to_owned())
    }
    fn genetics(&self, _: &PopLocator) -> Option<PopGenetics> {
        Some(irish())
    }
    fn distance_m(&self, a: &PopLocator, b: &PopLocator) -> Option<u64> {
        (a.place == b.place).then_some(0)
    }
    fn move_head(
        &self,
        _: &PopLocator,
        _: &PopLocator,
        _: bool,
    ) -> Result<ck_economy::MoveUndo, ck_characters::Error> {
        Ok(ck_economy::MoveUndo::default())
    }
    fn restore_move(&self, _: &ck_economy::MoveUndo) {}
}

const PAGAN: Pops = Pops { religion: "" };

const CHRISTIAN: Pops = Pops {
    religion: "christianity",
};

fn unique(tag: &str) -> PathBuf {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let path = std::env::temp_dir().join(format!(
        "ck-names-{}-{tag}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::remove_file(&path).ok();
    path
}

struct Env {
    archive: Archive,
    logs: LifeLog,
}

impl Env {
    fn new(tag: &str) -> Self {
        Self {
            archive: Archive::open(unique(&format!("{tag}-arch"))).expect("archive"),
            logs: LifeLog::open(unique(&format!("{tag}-logs"))).expect("logs"),
        }
    }
}

fn world<'a>(
    lifecycle: &'a LifeCycle,
    env: &'a mut Env,
    pops: &'a Pops,
) -> World<'a, Pops, Archive, LifeLog> {
    World {
        rules: quiet(),
        personality: &rules().personality,
        genetics: &rules().genetics,
        lifecycle,
        seed: 7,
        populations: pops,
        archive: &mut env.archive,
        logs: &mut env.logs,
    }
}

/// A record with ordinary stats (a man of 70 kg), humours of 5 and fecundity 10, in pop `place`, of the `irish` name pool.
fn person(id: u64, birth: GameTime, place: &str, sex: Sex) -> Character {
    let mut genetics = GeneticRecord::default();
    genetics.value[9..13].copy_from_slice(&[5000; 4]);
    for stat in 0..9 {
        genetics.value[stat] = 10_000;
    }
    genetics.value[1] = 70_000;
    let mut life = ck_characters::LifeRecord::default();
    "irish".clone_into(&mut life.pool);
    let mut character = Character {
        id,
        name: format!("c{id}"),
        sex,
        birth,
        death: None,
        pop: locator(place),
        father: UNKNOWN,
        mother: UNKNOWN,
        spouses: Vec::new(),
        children: Vec::new(),
        office: None,
        full_until: None,
        genetics: Box::new(genetics),
        personality: PersonalityRecord::default(),
        life: Box::new(life),
        ties: Box::default(),
    };
    // Its weight is the base weight, as a character's is when it is created (CK-367).
    character.life.weight = character.base_weight(&rules().genetics);
    character
}

fn store_with_next(characters: Vec<Character>, next: u64) -> CharacterStore {
    let live: BTreeMap<u64, Character> = characters.into_iter().map(|c| (c.id, c)).collect();
    let mut bytes = Vec::new();
    next.encode(&mut bytes).expect("encode");
    live.encode(&mut bytes).expect("encode");
    0_u64.encode(&mut bytes).expect("encode");
    0_u64.encode(&mut bytes).expect("encode");
    Option::<GameTime>::None.encode(&mut bytes).expect("encode");
    BTreeMap::<String, String>::new()
        .encode(&mut bytes)
        .expect("encode");
    CharacterStore::from_bytes(&bytes).expect("a store of these records")
}

fn store_of(characters: Vec<Character>) -> CharacterStore {
    let next = characters.iter().map(|c| c.id).max().unwrap_or(0) + 1;
    store_with_next(characters, next)
}

fn get(store: &CharacterStore, id: u64) -> &Character {
    store.get(id).expect("live")
}

fn reloaded(store: &CharacterStore) -> CharacterStore {
    CharacterStore::from_bytes(&store.to_bytes().expect("encode")).expect("decode")
}

/// The shipped life-cycle data with `edit` applied, no risk of dying at a delivery and single births.
fn lifecycle_with(edit: impl FnOnce(&mut LifeCycle)) -> LifeCycle {
    let mut lifecycle = rules().lifecycle.clone();
    lifecycle.generation_death.childbirth_ppb = 0;
    // One child at a delivery unless a case asks for more.
    lifecycle.conception.twins_ppb = 0;
    lifecycle.conception.triplets_ppb = 0;
    edit(&mut lifecycle);
    lifecycle
}

/// The shipped data where every epithet but `key` has no chance and `key` is certain.
fn only(key: &str) -> LifeCycle {
    lifecycle_with(|l| {
        assert!(l.epithets.iter().any(|e| e.key == key), "no epithet {key}");
        for epithet in &mut l.epithets {
            epithet.chance_ppb = if epithet.key == key { PPB } else { 0 };
        }
    })
}

// ======================================================================================================================
// Namesakes
// ======================================================================================================================

/// Names no pool offers, so a child that carries one of them was named for that relative.
const GRAN: &str = "Zgran";

// father's father (20)
const NAN: &str = "Znan";

// father's mother (21)
const UNCLE: &str = "Zuncle";

// father's brother (22)
const AUNT: &str = "Zaunt";

// father's sister (23)
const FATHER: &str = "Zfather";

// the father (2)
const GRAMPS: &str = "Zgramps";

// mother's father (30)
const GRANNY: &str = "Zgranny";

// mother's mother (31)
const MOTHERS_SISTER: &str = "Zsister";

// (32)
const MOTHERS_BROTHER: &str = "Zbrother";

// (33)
const ANC_FF: &str = "Zancff";

// father's father's father (40)
const ANC_FFM: &str = "Zancffm";

// father's father's mother (41)
const ANC_MF: &str = "Zancmf";

// father's mother's father (42)
const ANC_MMM: &str = "Zancmmm";

// mother's mother's mother (43)

fn named(id: u64, sex: Sex, name: &str) -> Character {
    let mut c = person(id, date(680, 1, 1), "a", sex);
    name.clone_into(&mut c.name);
    c
}

/// The family of a child due on 768-10-1: mother 1 (pregnant by father 2); the father's parents 20 and 21 and their other children
/// 22 (a man) and 23 (a woman); the mother's parents 30 and 31 and their other children 32 (a woman) and 33 (a man); and three
/// generations above: 40 and 41 (the parents of 20), 42 (the father of 21) and 43 (the mother of 31).
fn family() -> BTreeMap<u64, Character> {
    let mut mother = person(1, date(743, 6, 1), "a", Sex::Female);
    mother.life.pregnant_by = Some(2);
    mother.life.due = Some(date(768, 10, 1));
    mother.father = 30;
    mother.mother = 31;
    mother.spouses = vec![2];
    let mut father = named(2, Sex::Male, FATHER);
    father.birth = date(738, 6, 1);
    father.father = 20;
    father.mother = 21;
    father.spouses = vec![1];
    let mut all = vec![mother, father];
    let mut add = |id, sex, name, father, mother, children: &[u64]| {
        let mut c = named(id, sex, name);
        c.father = father;
        c.mother = mother;
        c.children = children.to_vec();
        all.push(c);
    };
    add(20, Sex::Male, GRAN, 40, 41, &[2, 22, 23]);
    add(21, Sex::Female, NAN, 42, UNKNOWN, &[2, 22, 23]);
    add(22, Sex::Male, UNCLE, 20, 21, &[]);
    add(23, Sex::Female, AUNT, 20, 21, &[]);
    add(30, Sex::Male, GRAMPS, UNKNOWN, UNKNOWN, &[1, 32, 33]);
    add(31, Sex::Female, GRANNY, UNKNOWN, 43, &[1, 32, 33]);
    add(32, Sex::Female, MOTHERS_SISTER, 30, 31, &[]);
    add(33, Sex::Male, MOTHERS_BROTHER, 30, 31, &[]);
    add(40, Sex::Male, ANC_FF, UNKNOWN, UNKNOWN, &[20]);
    add(41, Sex::Female, ANC_FFM, UNKNOWN, UNKNOWN, &[20]);
    add(42, Sex::Male, ANC_MF, UNKNOWN, UNKNOWN, &[21]);
    add(43, Sex::Female, ANC_MMM, UNKNOWN, UNKNOWN, &[31]);
    all.into_iter().map(|c| (c.id, c)).collect()
}

/// Run the delivery of a family whose `dead` members are archived (died 760-1-1) and return the children, by identifier, when the
/// next free identifier is `next` (the identifier picks the child's sex and its rolls).
fn deliver(
    lifecycle: &LifeCycle,
    members: &BTreeMap<u64, Character>,
    dead: &[u64],
    next: u64,
) -> Vec<Character> {
    let mut env = Env::new("deliver");
    let mut live = Vec::new();
    for (id, c) in members {
        if dead.contains(id) {
            let mut c = c.clone();
            c.death = Some(date(760, 1, 1));
            env.archive.append_record(&c);
        } else {
            live.push(c.clone());
        }
    }
    let mut store = store_with_next(live, next);
    store
        .run_deliveries(&mut world(lifecycle, &mut env, &PAGAN), date(768, 10, 1))
        .expect("delivery");
    store.iter().filter(|c| c.id >= next).cloned().collect()
}

trait AppendRecord {
    fn append_record(&mut self, record: &Character);
}

impl AppendRecord for Archive {
    fn append_record(&mut self, record: &Character) {
        ck_characters::ArchiveSink::append(self, record).expect("archive a record");
    }
}

/// One child born when the next free identifier is `next`.
fn born(
    lifecycle: &LifeCycle,
    members: &BTreeMap<u64, Character>,
    dead: &[u64],
    next: u64,
) -> Character {
    let mut children = deliver(lifecycle, members, dead, next);
    assert_eq!(children.len(), 1);
    children.remove(0)
}

/// The names of the sons and of the daughters born over twenty-four trials.
fn trials(
    lifecycle: &LifeCycle,
    members: &BTreeMap<u64, Character>,
    dead: &[u64],
) -> (Vec<String>, Vec<String>) {
    let (mut sons, mut daughters) = (Vec::new(), Vec::new());
    for next in 1000..1024 {
        let child = born(lifecycle, members, dead, next);
        match child.sex {
            Sex::Male => sons.push(child.name),
            Sex::Female => daughters.push(child.name),
        }
    }
    assert!(
        sons.len() >= 3 && daughters.len() >= 3,
        "sons {sons:?} daughters {daughters:?}"
    );
    (sons, daughters)
}

/// Namesakes of one kind, certain when there is a candidate.
fn kind(kind: &str) -> LifeCycle {
    lifecycle_with(|l| l.namesakes.order = vec![(kind.to_owned(), PPB)])
}

fn all_are(names: &[String], expected: &str) -> bool {
    names.iter().all(|name| name == expected)
}

/// Whether no name is a relative's (a pool name instead).
fn none_is_a_relative(names: &[String]) -> bool {
    let pool = &rules().lifecycle.pools["irish"];
    names
        .iter()
        .all(|name| pool.men.iter().any(|(m, _)| m == name) || pool.women.contains(name))
}

mod epithets;
mod name_exclusions;
mod namesakes;
