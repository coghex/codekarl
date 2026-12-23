//! The event engine, the yearly check, deeds, precedence and skills (CK-363, characters slice 4).
//!
//! Characters whose exact state a case needs are built as records and loaded through the canonical encoding. Events are the
//! shipped ones, or the shipped text with a stated edit (usually a chance of 1, so a roll cannot hide the behaviour under test).

use ck_characters::{
    Archive, ArchiveSink, Character, CharacterStore, Context, EventError, GeneticRecord, LifeLog,
    Lineage, LogSink, NewCharacter, PersonalityRecord, PopLocator, Populations, Sex, UNKNOWN,
    World, character_stream,
    events::{PopFacts, chance_ppb},
    genetics::succeeds,
    personality::threshold,
};

use ck_economy::{
    Epithet, EpithetScope, EpithetTrigger, EventRules, PopGenetics, Rules,
    events::{Conditions, Registry, Trigger},
    genetics::PPB,
};

use ck_sim::{Canonical, Date, GameTime};

use std::{collections::BTreeMap, io, path::PathBuf, sync::OnceLock};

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

fn asset(name: &str) -> String {
    std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../assets/game/")
            .join(name),
    )
    .expect("shipped data")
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

fn shipped() -> &'static EventRules {
    &rules().events
}

/// The shipped data with each `(from, to)` applied once, to the events file or to the attributes file.
fn edited(events: &[(&str, &str)], attributes: &[(&str, &str)]) -> EventRules {
    let apply = |mut text: String, edits: &[(&str, &str)]| {
        for (from, to) in edits {
            assert!(
                text.contains(from),
                "the shipped text no longer contains {from:?}"
            );
            text = text.replacen(from, to, 1);
        }
        text
    };
    let pop_types: Vec<&str> = rules().pop_types.iter().map(|p| p.id.as_str()).collect();
    EventRules::parse(
        "character-events.toml",
        &apply(asset("events/character-events.toml"), events),
        "attributes-skills.toml",
        &apply(asset("events/attributes-skills.toml"), attributes),
        &Registry {
            peoples: &rules().peoples,
            genetics: &rules().genetics,
            pop_types: &pop_types,
        },
    )
    .expect("edited rules")
}

/// The shipped events plus these extra events (a TOML text of `[[event]]` tables).
fn with_events(extra: &str) -> EventRules {
    let pop_types: Vec<&str> = rules().pop_types.iter().map(|p| p.id.as_str()).collect();
    EventRules::parse(
        "character-events.toml",
        &format!("{}\n{extra}", asset("events/character-events.toml")),
        "attributes-skills.toml",
        &asset("events/attributes-skills.toml"),
        &Registry {
            peoples: &rules().peoples,
            genetics: &rules().genetics,
            pop_types: &pop_types,
        },
    )
    .expect("rules with extra events")
}

/// Only these events (the attributes file is the shipped one).
fn only_events(text: &str) -> EventRules {
    let pop_types: Vec<&str> = rules().pop_types.iter().map(|p| p.id.as_str()).collect();
    EventRules::parse(
        "character-events.toml",
        text,
        "attributes-skills.toml",
        &asset("events/attributes-skills.toml"),
        &Registry {
            peoples: &rules().peoples,
            genetics: &rules().genetics,
            pop_types: &pop_types,
        },
    )
    .expect("rules of only these events")
}

/// The pops: `a` noble, `m` monk, `p` peasant (all Irish, `ulaid`); `b` is a Pictish noble pop. Luxuries are a field.
struct Pops {
    luxuries: u16,
}

impl Populations for Pops {
    fn heads(&self, _: &PopLocator) -> Option<u64> {
        Some(1_000_000)
    }
    fn culture(&self, locator: &PopLocator) -> Option<String> {
        Some(
            if locator.place == "b" {
                "cruthin"
            } else {
                "ulaid"
            }
            .to_owned(),
        )
    }
    fn kind(&self, locator: &PopLocator) -> Option<String> {
        Some(
            match locator.place.as_str() {
                "m" => "clergy",
                "p" => "peasant",
                _ => "noble",
            }
            .to_owned(),
        )
    }
    fn luxuries_pm(&self, _: &PopLocator) -> Option<u16> {
        Some(self.luxuries)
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

const POPS: Pops = Pops { luxuries: 600 };

fn path(tag: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!("ck-events-{}-{tag}", std::process::id()));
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

fn world<'a>(
    rules: &'a EventRules,
    env: &'a mut Env,
    pops: &'a Pops,
) -> World<'a, Pops, Archive, LifeLog> {
    World {
        rules,
        personality: &ck_rules().personality,
        genetics: &ck_rules().genetics,
        lifecycle: &ck_rules().lifecycle,
        seed: 7,
        populations: pops,
        archive: &mut env.archive,
        logs: &mut env.logs,
    }
}

fn ck_rules() -> &'static Rules {
    rules()
}

/// A record with the given humours and personality, in pop `place`.
fn person(id: u64, birth: GameTime, place: &str, sex: Sex) -> Character {
    let mut genetics = GeneticRecord::default();
    genetics.value[9..13].copy_from_slice(&[5000; 4]);
    for stat in 0..9 {
        genetics.value[stat] = 10_000;
    }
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
        life: Box::default(),
        ties: Box::default(),
    }
}

fn man(id: u64, place: &str) -> Character {
    person(id, date(740, 6, 1), place, Sex::Male)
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

fn irish() -> PopGenetics {
    rules().genetics.seed_pop("ulaid").expect("Irish start set")
}

fn context(tick: GameTime) -> Context<'static> {
    Context {
        rules: &rules().genetics,
        personality: &rules().personality,
        events: shipped(),
        lifecycle: &rules().lifecycle,
        seed: 7,
        tick,
    }
}

mod engine;
mod happenings;
mod skills;
