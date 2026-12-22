//! Connections and passions (CK-368, characters slice 6): orientation, contact, the circle, the yearly strand rolls, fade, the
//! happenings that make strands, passions, the replays, the lover and namesake hand-offs, opinion terms and log lines.
//!
//! Characters whose exact state a case needs are built as records and loaded through the canonical encoding. The events are none (a
//! quiet world). A roll is checked against the stream it names or forced by the data (a chance of 1), so an outcome is exact, not
//! statistical, except where a rate over a large sample is the subject.

use ck_characters::{
    Archive, ArchiveSink, Character, CharacterStore, Context, GeneticRecord, LifeLog, LifeRecord,
    Lineage, NewCharacter, Office, Orientation, Passion, PassionTarget, PersonalityRecord,
    PopLocator, Populations, Sex, UNKNOWN, World, character_stream, genetics::succeeds,
    ties::Strand,
};

use ck_economy::{EventRules, LifeCycle, PopGenetics, Rules, events::Registry};

use ck_sim::{Canonical, Date, GameTime};

use std::{
    collections::BTreeMap,
    path::PathBuf,
    sync::{
        OnceLock,
        atomic::{AtomicU64, Ordering},
    },
};

const PPB: u32 = 1_000_000_000;

fn date(year: u16, month: u8, day: u8) -> GameTime {
    GameTime::from_date(Date {
        year,
        month,
        day,
        hour: 0,
    })
    .expect("valid date")
}

/// The day the yearly rolls of these tests are made: the birthday of every character built by [`person`].
fn today() -> GameTime {
    date(768, 3, 3)
}

fn locator(place: &str, slot: u32) -> PopLocator {
    PopLocator {
        place: place.into(),
        slot,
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

/// No events at all: nothing but the life cycle and the connections writes a line or changes a character.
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

/// An event file with `text` and the shipped attributes.
fn events_from(text: &str) -> &'static EventRules {
    let pop_types: Vec<&str> = rules().pop_types.iter().map(|p| p.id.as_str()).collect();
    Box::leak(Box::new(
        EventRules::parse(
            "character-events.toml",
            text,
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
        .expect("events"),
    ))
}

fn irish() -> PopGenetics {
    rules().genetics.seed_pop("ulaid").expect("Irish start set")
}

/// The shipped data with no marriage wish (a birthday arranges no marriage) and every base chance 0 except those of `kinds`, which are
/// certain wherever the pair's contact is 1 and the factors are neutral: the household's contact is 1 and the passions never roll.
fn certain(kinds: &[&str]) -> LifeCycle {
    let mut data = rules().lifecycle.clone();
    data.marriage.wish.men = vec![(12, 0)];
    data.marriage.wish.women = vec![(12, 0)];
    let rules = &mut data.connections;
    for (kind, base) in &mut rules.strands.base_ppb {
        *base = if kinds.contains(&kind.as_str()) {
            PPB
        } else {
            0
        };
    }
    rules.strands.hatred_chance_ppb = 0;
    rules
        .settings
        .get_mut("household")
        .expect("household")
        .contact_ppb = PPB;
    for moment in &mut rules.passions.moments {
        moment.chance_ppb = 0;
    }
    data
}

/// The pops: every place is a Christian noble Irish pop (`ulaid`) with room for a million, unless a case names a pop's type.
struct Pops {
    kinds: BTreeMap<(&'static str, u32), &'static str>,
    /// Whether the source has display names for passion targets (the economy has none).
    named: bool,
}

impl Pops {
    fn new() -> Self {
        Self {
            kinds: BTreeMap::new(),
            named: false,
        }
    }
    fn named(mut self) -> Self {
        self.named = true;
        self
    }
    fn kind(mut self, place: &'static str, slot: u32, kind: &'static str) -> Self {
        self.kinds.insert((place, slot), kind);
        self
    }
}

impl Populations for Pops {
    fn target_name(&self, kind: &str, key: &str) -> Option<String> {
        self.named.then(|| format!("the {kind} of {key}"))
    }
    fn heads(&self, _: &PopLocator) -> Option<u64> {
        Some(1_000_000)
    }
    fn culture(&self, _: &PopLocator) -> Option<String> {
        Some("ulaid".to_owned())
    }
    fn kind(&self, locator: &PopLocator) -> Option<String> {
        Some(
            self.kinds
                .get(&(locator.place.as_str(), locator.slot))
                .copied()
                .unwrap_or("noble")
                .to_owned(),
        )
    }
    fn luxuries_pm(&self, _: &PopLocator) -> Option<u16> {
        Some(600)
    }
    fn religion(&self, _: &PopLocator) -> Option<String> {
        Some("christianity".to_owned())
    }
    fn necessities_pm(&self, _: &PopLocator) -> Option<u16> {
        Some(1000)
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

fn path(tag: &str) -> PathBuf {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let path = std::env::temp_dir().join(format!(
        "ck-connections-{}-{tag}-{}",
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
}

fn world<'a, P: Populations>(
    lifecycle: &'a LifeCycle,
    env: &'a mut Env,
    pops: &'a P,
    seed: u64,
) -> World<'a, P, Archive, LifeLog> {
    World {
        rules: quiet(),
        personality: &rules().personality,
        genetics: &rules().genetics,
        lifecycle,
        seed,
        populations: pops,
        archive: &mut env.archive,
        logs: &mut env.logs,
    }
}

/// A record with ordinary stats and a neutral personality in pop `place`, slot 0, with its birthday on 3 March.
fn person(id: u64, age: u16, place: &str, sex: Sex) -> Character {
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
        birth: date(768 - age, 3, 3),
        death: None,
        pop: locator(place, 0),
        father: UNKNOWN,
        mother: UNKNOWN,
        spouses: Vec::new(),
        children: Vec::new(),
        office: None,
        // Full tier unless a case makes a character coarse: a coarse character rolls only with full-tier partners.
        full_until: Some(date(900, 1, 1)),
        genetics: Box::new(genetics),
        personality: PersonalityRecord::default(),
        life: Box::new(life),
        ties: Box::default(),
    }
}

fn man(id: u64, age: u16, place: &str) -> Character {
    person(id, age, place, Sex::Male)
}

fn woman(id: u64, age: u16, place: &str) -> Character {
    person(id, age, place, Sex::Female)
}

fn housed(mut c: Character, house: &str) -> Character {
    house.clone_into(&mut c.life.house);
    c
}

fn in_slot(mut c: Character, slot: u32) -> Character {
    c.pop.slot = slot;
    c
}

fn ruler(mut c: Character) -> Character {
    c.office = Some(Office::Ruler);
    c
}

fn coarse(mut c: Character) -> Character {
    c.full_until = None;
    c
}

fn gay(mut c: Character) -> Character {
    c.ties.orientation = Orientation::Gay;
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

fn reloaded(store: &CharacterStore) -> CharacterStore {
    CharacterStore::from_bytes(&store.to_bytes().expect("encode")).expect("decode")
}

/// The roll a stream gives for chance `p`, as the engine takes it.
fn rolls(seed: u64, id: u64, purpose: &str, tick: GameTime, p: u32) -> bool {
    let draw = character_stream(seed, id, purpose, tick)
        .below(u64::from(PPB))
        .expect("a draw");
    succeeds(draw, p)
}

fn birthdays(
    store: &mut CharacterStore,
    lifecycle: &LifeCycle,
    env: &mut Env,
    pops: &Pops,
    day: GameTime,
) {
    store
        .run_birthdays(&mut world(lifecycle, env, pops, 7), day)
        .expect("birthdays");
}

// --- Data and orientation ---------------------------------------------------------------------------------------------------

fn context(lifecycle: &LifeCycle) -> Context<'_> {
    Context {
        rules: &rules().genetics,
        personality: &rules().personality,
        events: &rules().events,
        lifecycle,
        seed: 7,
        tick: date(768, 1, 1),
    }
}

// --- Contact -----------------------------------------------------------------------------------------------------------------

fn contact(store: &CharacterStore, lifecycle: &LifeCycle, pops: &Pops, a: u64, b: u64) -> u32 {
    let mut env = Env::new("contact");
    let world = world(lifecycle, &mut env, pops, 7);
    store.contact_ppb(&world, a, b).expect("contact")
}

// --- Helpers for the strands -------------------------------------------------------------------------------------------------

fn kind_at(kind: &str) -> usize {
    ck_economy::events::ALL_KINDS
        .iter()
        .position(|known| *known == kind)
        .expect("a strand kind")
}

fn find(characters: &mut [Character], id: u64) -> &mut Character {
    characters
        .iter_mut()
        .find(|c| c.id == id)
        .expect("a character")
}

/// A bond of `kind` between `a` and `b`, stored on both, last grown in `grew`.
fn bond(characters: &mut [Character], a: u64, b: u64, kind: &str, strength: u8, grew: u16) {
    for (x, y) in [(a, b), (b, a)] {
        let link = find(characters, x).ties.links.entry(y).or_default();
        link.strands[kind_at(kind)] = Strand {
            strength,
            grew,
            faded: 0,
        };
    }
}

fn born_on(mut c: Character, month: u8, day: u8) -> Character {
    let year = c.birth.date().expect("date").year;
    c.birth = date(year, month, day);
    c
}

fn strength(store: &CharacterStore, holder: u64, partner: u64, kind: &str) -> u8 {
    get(store, holder).ties.strength(partner, kind)
}

fn manner_index(name: &str) -> usize {
    ck_economy::personality::MANNER_PAIRS
        .iter()
        .position(|known| *known == name)
        .expect("a manner pair")
}

fn chance(store: &CharacterStore, lifecycle: &LifeCycle, a: u64, b: u64, kind: &str) -> u32 {
    let pops = Pops::new();
    let mut env = Env::new("chance");
    let world = world(lifecycle, &mut env, &pops, 7);
    store
        .strand_chance_ppb(&world, a, b, kind, today())
        .expect("a chance")
}

// --- Fade and the 1 January resolution ---------------------------------------------------------------------------------------------

fn new_year(
    store: &mut CharacterStore,
    lifecycle: &LifeCycle,
    env: &mut Env,
    pops: &Pops,
    year: u16,
) {
    store
        .run_new_year(&mut world(lifecycle, env, pops, 7), date(year, 1, 1))
        .expect("the 1 January resolution");
}

// --- Passions --------------------------------------------------------------------------------------------------------------------

fn love_of(place: &str, strength: u8, renewed: GameTime) -> Passion {
    Passion {
        kind: 1,
        target: PassionTarget {
            kind: 0,
            key: place.into(),
        },
        strength,
        renewed,
        last_fade: renewed,
    }
}

fn sure_moment(lifecycle: &mut LifeCycle, key: &str) {
    for moment in &mut lifecycle.connections.passions.moments {
        if moment.key == key {
            moment.chance_ppb = PPB;
        }
    }
}

mod handoffs_replay;
mod happenings_passions;
mod orientation_contact;
mod promotion_backfill;
mod yearly_strands;
