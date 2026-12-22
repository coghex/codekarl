//! Marriage, the automatic part (CK-366, characters slice 5c): houses, the wish, the pool, scoring, acceptance and the marriage as one
//! transition.
//!
//! Characters whose exact state a case needs are built as records and loaded through the canonical encoding. The events are none (a
//! quiet world) except where the shipped `marriage` happening is the subject. A roll is checked against the stream it names, so an
//! outcome is exact, not statistical.

use ck_characters::{
    Archive, ArchiveSink, Character, CharacterStore, Context, EventError, GeneticRecord, Ledger,
    LifeLog, LifeRecord, Lineage, LogSink, NewCharacter, Office, PersonalityRecord, PopLocator,
    Populations, Sex, UNKNOWN, World, character_stream, genetics::succeeds, personality_opinion,
};

use ck_economy::{
    CounterBuckets, EconomyState, EventRules, LifeCycle, MoveUndo, NearbyPlace, PlaceState,
    PlaceTrade, PopConsumption, PopGenetics, PopState, Rules, TradeCounters, events::Registry,
};

use ck_sim::{Canonical, Date, GameTime};

use std::{
    cell::RefCell,
    collections::BTreeMap,
    io,
    path::PathBuf,
    sync::{
        OnceLock,
        atomic::{AtomicU64, Ordering},
    },
};

const PPB: u32 = 1_000_000_000;

/// A point of score, in nanopoints.
const POINT: i128 = 1_000_000_000;

fn date(year: u16, month: u8, day: u8) -> GameTime {
    GameTime::from_date(Date {
        year,
        month,
        day,
        hour: 0,
    })
    .expect("valid date")
}

/// The day the marriage wishes of these tests are made: the seekers' birthdays.
fn today() -> GameTime {
    date(768, 3, 3)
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

/// No events at all: nothing but the life cycle writes a line or changes a character.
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

/// The shipped life-cycle data with every wish certain (a single point at 1), so that a birthday decides nothing by chance until the
/// candidate's side answers, and **no generated candidates**: these cases are about the pool of 5c as the characters make it (the top-up
/// of a short pool, CK-369 §6, is tested with the generator).
fn eager() -> LifeCycle {
    let mut data = rules().lifecycle.clone();
    data.marriage.wish.men = vec![(12, u64::from(PPB))];
    data.marriage.wish.women = vec![(12, u64::from(PPB))];
    data.marriage.pool.min_candidates = 0;
    data
}

/// The pops: every place is a Christian noble Irish pop (`ulaid`) with room for a million unless a case says otherwise. Head changes
/// are real (a move takes one head from one place and gives it to another) and recorded; a move can be refused.
struct Pops {
    kinds: BTreeMap<&'static str, &'static str>,
    religions: BTreeMap<&'static str, &'static str>,
    distances: BTreeMap<(&'static str, &'static str), u64>,
    heads: RefCell<BTreeMap<String, u64>>,
    moves: RefCell<Vec<(String, String, bool)>>,
    restored: RefCell<u32>,
    refuse_move: bool,
}

impl Pops {
    fn new() -> Self {
        Self {
            kinds: BTreeMap::new(),
            religions: BTreeMap::new(),
            distances: BTreeMap::new(),
            heads: RefCell::new(BTreeMap::new()),
            moves: RefCell::new(Vec::new()),
            restored: RefCell::new(0),
            refuse_move: false,
        }
    }
    fn kind(mut self, place: &'static str, kind: &'static str) -> Self {
        self.kinds.insert(place, kind);
        self
    }
    fn religion(mut self, place: &'static str, religion: &'static str) -> Self {
        self.religions.insert(place, religion);
        self
    }
    fn apart(mut self, a: &'static str, b: &'static str, metres: u64) -> Self {
        self.distances.insert((a, b), metres);
        self
    }
    fn with_heads(self, place: &str, heads: u64) -> Self {
        self.heads.borrow_mut().insert(place.to_owned(), heads);
        self
    }
    fn heads_of(&self, place: &str) -> u64 {
        self.heads(&locator(place)).expect("heads")
    }
    fn moves(&self) -> Vec<(String, String, bool)> {
        self.moves.borrow().clone()
    }
}

impl Populations for Pops {
    fn heads(&self, locator: &PopLocator) -> Option<u64> {
        Some(
            self.heads
                .borrow()
                .get(&locator.place)
                .copied()
                .unwrap_or(1_000_000),
        )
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
    fn kind(&self, locator: &PopLocator) -> Option<String> {
        Some(
            self.kinds
                .get(locator.place.as_str())
                .copied()
                .unwrap_or("noble")
                .to_owned(),
        )
    }
    fn luxuries_pm(&self, _: &PopLocator) -> Option<u16> {
        Some(600)
    }
    fn religion(&self, locator: &PopLocator) -> Option<String> {
        Some(
            self.religions
                .get(locator.place.as_str())
                .copied()
                .unwrap_or("christianity")
                .to_owned(),
        )
    }
    fn necessities_pm(&self, _: &PopLocator) -> Option<u16> {
        Some(1000)
    }
    fn genetics(&self, _: &PopLocator) -> Option<PopGenetics> {
        Some(irish())
    }
    fn distance_m(&self, a: &PopLocator, b: &PopLocator) -> Option<u64> {
        if a.place == b.place {
            return Some(0);
        }
        self.distances
            .iter()
            .find(|((x, y), _)| {
                (*x == a.place && *y == b.place) || (*x == b.place && *y == a.place)
            })
            .map(|(_, metres)| *metres)
    }
    fn move_head(
        &self,
        from: &PopLocator,
        to: &PopLocator,
        minor: bool,
    ) -> Result<MoveUndo, ck_characters::Error> {
        if self.refuse_move || self.heads_of(&from.place) == 0 {
            return Err(ck_characters::Error::MissingPop);
        }
        let mut heads = self.heads.borrow_mut();
        *heads.entry(from.place.clone()).or_insert(1_000_000) -= 1;
        *heads.entry(to.place.clone()).or_insert(1_000_000) += 1;
        self.moves
            .borrow_mut()
            .push((from.place.clone(), to.place.clone(), minor));
        Ok(MoveUndo::default())
    }
    fn restore_move(&self, _: &MoveUndo) {
        let (from, to, _) = self.moves.borrow_mut().pop().expect("a move to put back");
        let mut heads = self.heads.borrow_mut();
        *heads.entry(from).or_insert(1_000_000) += 1;
        *heads.entry(to).or_insert(1_000_000) -= 1;
        *self.restored.borrow_mut() += 1;
    }
}

fn path(tag: &str) -> PathBuf {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let path = std::env::temp_dir().join(format!(
        "ck-marriage-{}-{tag}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::remove_file(&path).ok();
    path
}

/// An archive and a life log of one test.
struct Env {
    archive: Archive,
    logs: LifeLog,
}

impl Env {
    fn new(tag: &str) -> Self {
        Self {
            archive: Archive::open(path(&format!("{tag}-arch"))).expect("archive"),
            logs: LifeLog::open(path(&format!("{tag}-logs"))).expect("logs"),
        }
    }
    fn lines(&self, id: u64) -> Vec<String> {
        self.logs
            .read(id)
            .expect("log")
            .into_iter()
            .map(|line| line.text)
            .collect()
    }
    /// Archive `dead` as having died in 760.
    fn bury(&mut self, mut dead: Character) {
        dead.death = Some(date(760, 6, 6));
        self.archive.append(&dead).expect("append");
    }
}

fn world<'a, P: Populations>(
    events: &'a EventRules,
    lifecycle: &'a LifeCycle,
    env: &'a mut Env,
    pops: &'a P,
    seed: u64,
) -> World<'a, P, Archive, LifeLog> {
    World {
        rules: events,
        personality: &rules().personality,
        genetics: &rules().genetics,
        lifecycle,
        seed,
        populations: pops,
        archive: &mut env.archive,
        logs: &mut env.logs,
    }
}

/// A record with ordinary stats, a Christian pop's name pool and a neutral personality, in pop `place`.
fn person(id: u64, birth: GameTime, place: &str, sex: Sex) -> Character {
    let mut genetics = GeneticRecord::default();
    genetics.value[9..13].copy_from_slice(&[5000; 4]);
    for stat in 0..9 {
        genetics.value[stat] = 10_000;
    }
    genetics.value[1] = 70_000;
    let mut life = LifeRecord::default();
    "irish".clone_into(&mut life.pool);
    Character {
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
    }
}

/// A man or a woman who is `age` years old on [`today`], with a birthday on the 1st of January.
fn man(id: u64, age: u16, place: &str) -> Character {
    person(id, date(768 - age, 1, 1), place, Sex::Male)
}

fn woman(id: u64, age: u16, place: &str) -> Character {
    person(id, date(768 - age, 1, 1), place, Sex::Female)
}

/// A seeker, whose birthday is [`today`].
fn seeker(id: u64, age: u16, place: &str, sex: Sex) -> Character {
    person(id, date(768 - age, 3, 3), place, sex)
}

fn housed(mut c: Character, house: &str) -> Character {
    house.clone_into(&mut c.life.house);
    house.clone_into(&mut c.life.house_of_birth);
    c
}

fn ruler(mut c: Character) -> Character {
    c.office = Some(Office::Ruler);
    c
}

fn with_parents(mut c: Character, father: u64, mother: u64) -> Character {
    c.father = father;
    c.mother = mother;
    c
}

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

fn get(store: &CharacterStore, id: u64) -> &Character {
    store.get(id).expect("live")
}

fn bytes(store: &CharacterStore) -> Vec<u8> {
    store.to_bytes().expect("encode")
}

/// The roll a stream gives for chance `p`, as the engine takes it.
fn rolls(seed: u64, id: u64, purpose: &str, p: u32) -> bool {
    let draw = character_stream(seed, id, purpose, today())
        .below(u64::from(PPB))
        .expect("a draw");
    succeeds(draw, p)
}

// --- The pool ---------------------------------------------------------------------------------------------------------------

/// Places: `a` (the seeker's), `a2` (also `a`'s own place: another slot), `n` 30 km away, `f` 120 km, `z` 200 km, and `u` of unknown
/// distance.
fn map() -> Pops {
    Pops::new()
        .apart("a", "n", 30_000)
        .apart("a", "n2", 30_000)
        .apart("a", "f", 120_000)
        .apart("a", "z", 200_000)
}

fn pool(store: &CharacterStore, pops: &Pops, seeker: u64) -> Vec<u64> {
    let mut env = Env::new("pool");
    store
        .marriage_pool(
            &world(quiet(), &rules().lifecycle, &mut env, pops, 7),
            seeker,
            today(),
        )
        .expect("pool")
}

fn married(store: &CharacterStore, a: u64, b: u64) -> bool {
    get(store, a).spouses.contains(&b) && get(store, b).spouses.contains(&a)
}

mod economy;
mod eligibility;
mod proposal;
mod transition;
