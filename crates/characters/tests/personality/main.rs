//! Character personality, stress, standing and opinion contracts (CK-362, characters slice 3).
//!
//! Characters whose exact state a case needs are built as records and loaded through the canonical encoding; the creation
//! path is tested through the store. Statistical tests use fixed seeds and integer arithmetic; each states its tolerance.

use ck_characters::{
    Archive, Character, CharacterStore, Context, Error, EventKind, GeneticRecord, LevelTrait,
    Lineage, NewCharacter, Office, PersonalityRecord, PopLocator, Populations, Sex, Standing,
    StressKind, UNKNOWN,
    personality::{child_value, threshold},
};

use ck_economy::{
    Personality, PopGenetics, Rules,
    personality::{MANNER_PAIRS, VICE_PAIRS},
};

use ck_sim::{Canonical, Date, GameTime};

use std::{collections::BTreeMap, path::PathBuf, sync::OnceLock};

fn date(year: u16, month: u8, day: u8) -> GameTime {
    GameTime::from_date(Date {
        year,
        month,
        day,
        hour: 0,
    })
    .expect("valid date")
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

fn shipped() -> &'static Personality {
    &rules().personality
}

fn irish() -> PopGenetics {
    rules().genetics.seed_pop("ulaid").expect("Irish start set")
}

/// The pops of the tests: place `a` is Irish (`ulaid`), `b` is Pictish (`cruthin`), `n` has a culture the data does not
/// hold, and `x` has none. Every pop has room for a million.
struct Pops;

impl Populations for Pops {
    fn heads(&self, _: &PopLocator) -> Option<u64> {
        Some(1_000_000)
    }
    fn culture(&self, locator: &PopLocator) -> Option<String> {
        match locator.place.as_str() {
            "a" => Some("ulaid".to_owned()),
            "b" => Some("cruthin".to_owned()),
            "n" => Some("narnia".to_owned()),
            _ => None,
        }
    }
    fn distance_m(&self, a: &PopLocator, b: &PopLocator) -> Option<u64> {
        (a.place == b.place).then_some(0)
    }
    fn move_head(
        &self,
        _: &PopLocator,
        _: &PopLocator,
        _: bool,
    ) -> Result<ck_economy::MoveUndo, Error> {
        Ok(ck_economy::MoveUndo::default())
    }
    fn restore_move(&self, _: &ck_economy::MoveUndo) {}
}

/// The shipped personality data with `edit` applied: a fixture for the draws.
fn fixture(edit: impl FnOnce(&mut Personality)) -> Personality {
    let mut data = shipped().clone();
    edit(&mut data);
    data
}

fn context(personality: &Personality, seed: u64) -> Context<'_> {
    Context {
        rules: &rules().genetics,
        personality,
        events: &rules().events,
        lifecycle: &rules().lifecycle,
        seed,
        tick: date(768, 1, 1),
    }
}

fn new(sex: Sex, place: &str) -> NewCharacter {
    NewCharacter {
        name: "x".into(),
        sex,
        birth: date(768, 1, 1),
        pop: locator(place),
        house: String::new(),
    }
}

fn archive(tag: &str) -> Archive {
    let path: PathBuf =
        std::env::temp_dir().join(format!("ck-personality-{}-{tag}", std::process::id()));
    std::fs::remove_file(&path).ok();
    Archive::open(path).expect("archive")
}

/// A record with the given humours (blood, yellow bile, black bile, phlegm, in thousandths) and personality.
fn person(id: u64, birth: GameTime, humours: [i64; 4], mind: PersonalityRecord) -> Character {
    let mut genetics = GeneticRecord::default();
    genetics.value[9..13].copy_from_slice(&humours);
    Character {
        id,
        name: format!("c{id}"),
        sex: Sex::Male,
        birth,
        death: None,
        pop: locator("a"),
        father: UNKNOWN,
        mother: UNKNOWN,
        spouses: Vec::new(),
        children: Vec::new(),
        office: None,
        full_until: None,
        genetics: Box::new(genetics),
        personality: mind,
        life: Box::default(),
        ties: Box::default(),
    }
}

const BALANCED: [i64; 4] = [5000; 4];

fn mind() -> PersonalityRecord {
    PersonalityRecord::default()
}

fn calm(id: u64, humours: [i64; 4]) -> Character {
    person(id, date(750, 6, 1), humours, mind())
}

/// A store holding exactly these records.
fn store_of(characters: Vec<Character>) -> CharacterStore {
    let next = characters.iter().map(|c| c.id).max().unwrap_or(0) + 1;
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

fn mind_of(store: &CharacterStore, id: u64) -> PersonalityRecord {
    store.get(id).expect("live").personality
}

fn bytes(store: &CharacterStore) -> Vec<u8> {
    store.to_bytes().expect("encode")
}

mod inheritance;
mod opinion;
mod state_passes;
mod stress;
