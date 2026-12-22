//! Death, coming of age, conception, delivery and names (CK-364, characters slice 5a).
//!
//! Characters whose exact state a case needs are built as records and loaded through the canonical encoding. The events are none
//! (a quiet world), so a happening's roll cannot hide the behaviour under test, except where the shipped events are the subject.

use ck_characters::{
    Archive, ArchiveSink, Character, CharacterStore, Context, EventError, GeneticRecord, LifeLog,
    LogSink, NewCharacter, PersonalityRecord, PopLocator, Populations, Sex, UNKNOWN, World,
    cycle::{self, Pressure, shown_name},
    genetics::Mendel,
};

use ck_economy::{EventRules, LifeCycle, PopGenetics, Rules, events::Registry};

use ck_sim::{Canonical, Date, GameTime, Stream};

use std::{cell::RefCell, collections::BTreeMap, io, path::PathBuf, sync::OnceLock};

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

/// No events at all: a death or a birth then writes only the lines the life cycle itself writes.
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

/// The pops: `a` and `m` Irish nobles (`ulaid`), `e` an English one (`northumbrian`) and `p` a Pictish one. Every pop has `heads`
/// heads; head changes are recorded in `calls`, and a refused addition of births is a field.
struct Pops {
    heads: u64,
    religion: &'static str,
    necessities: u16,
    vitamin_d_pm: u16,
    refuse_births: bool,
    refuse_heads: bool,
    calls: RefCell<Vec<String>>,
}

impl Pops {
    fn new() -> Self {
        Self {
            heads: 1_000_000,
            religion: "",
            necessities: 1000,
            vitamin_d_pm: 1000,
            refuse_births: false,
            refuse_heads: false,
            calls: RefCell::new(Vec::new()),
        }
    }
    fn calls(&self) -> Vec<String> {
        self.calls.borrow().clone()
    }
}

impl Populations for Pops {
    fn nutrient_status(&self, _: &PopLocator, _: usize) -> Option<i64> {
        Some(i64::from(self.vitamin_d_pm) * 1000)
    }
    fn age_person(
        &self,
        _: &PopLocator,
        from: ck_economy::population::PersonCell,
        to: ck_economy::population::PersonCell,
    ) -> Result<(), ck_characters::Error> {
        self.calls.borrow_mut().push(format!(
            "age {:?} {:?} {}",
            from.stage, to.stage, from.childhood_mark
        ));
        Ok(())
    }
    fn heads(&self, _: &PopLocator) -> Option<u64> {
        Some(self.heads)
    }
    fn culture(&self, locator: &PopLocator) -> Option<String> {
        Some(
            match locator.place.as_str() {
                "e" => "northumbrian",
                "p" => "pictish",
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
    fn necessities_pm(&self, _: &PopLocator) -> Option<u16> {
        Some(self.necessities)
    }
    fn genetics(&self, _: &PopLocator) -> Option<PopGenetics> {
        Some(irish())
    }
    fn add_births(&self, locator: &PopLocator, count: u64) -> Result<(), ck_characters::Error> {
        if self.refuse_births {
            return Err(ck_characters::Error::MissingPop);
        }
        self.calls
            .borrow_mut()
            .push(format!("births {} {count}", locator.place));
        Ok(())
    }
    fn add_named_delivery(
        &self,
        locator: &PopLocator,
        people: &[ck_economy::population::PersonCell],
        stillborn: &[ck_economy::population::Sex],
    ) -> Result<(), ck_characters::Error> {
        self.add_birth_people(locator, people)?;
        if !stillborn.is_empty() {
            self.calls.borrow_mut().push(format!(
                "stillborn {} {}",
                locator.place,
                stillborn.len()
            ));
        }
        Ok(())
    }
    fn remove_head(
        &self,
        locator: &PopLocator,
        minor: bool,
    ) -> Result<ck_economy::HeadUndo, ck_characters::Error> {
        if self.refuse_heads {
            return Err(ck_characters::Error::MissingPop);
        }
        self.calls.borrow_mut().push(format!(
            "death {} {}",
            locator.place,
            if minor { "minor" } else { "adult" }
        ));
        Ok(ck_economy::HeadUndo::default())
    }
    fn restore_head(&self, _: &ck_economy::HeadUndo) {
        self.calls.borrow_mut().push("restored".to_owned());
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

/// The file of a test's storage, as it is now.
fn existing(tag: &str) -> PathBuf {
    std::env::temp_dir().join(format!("ck-lifecycle-{}-{tag}", std::process::id()))
}

/// A new, empty file of a test's storage.
fn path(tag: &str) -> PathBuf {
    let path = existing(tag);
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
    events: &'a EventRules,
    lifecycle: &'a LifeCycle,
    env: &'a mut Env,
    pops: &'a Pops,
) -> World<'a, Pops, Archive, LifeLog> {
    World {
        rules: events,
        personality: &rules().personality,
        genetics: &rules().genetics,
        lifecycle,
        seed: 7,
        populations: pops,
        archive: &mut env.archive,
        logs: &mut env.logs,
    }
}

/// A record with ordinary stats, humours of 5 and fecundity 10, in pop `place`.
fn person(id: u64, birth: GameTime, place: &str, sex: Sex) -> Character {
    let mut genetics = GeneticRecord::default();
    genetics.value[9..13].copy_from_slice(&[5000; 4]);
    for stat in 0..9 {
        genetics.value[stat] = 10_000;
    }
    // A man of 70 kg: the shown weight is held to a floor of 30 kg, so a weight of 10 would be an extreme.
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

fn store_of(characters: Vec<Character>) -> CharacterStore {
    let next = characters.iter().map(|c| c.id).max().unwrap_or(0) + 1;
    store_with_next(characters, next)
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

fn get(store: &CharacterStore, id: u64) -> &Character {
    store.get(id).expect("live")
}

/// A married couple: woman 1 (born `woman`) and man 2 (born `man`) in pop `a`.
fn couple(woman: GameTime, man: GameTime) -> Vec<Character> {
    let mut wife = person(1, woman, "a", Sex::Female);
    let mut husband = person(2, man, "a", Sex::Male);
    wife.spouses = vec![2];
    husband.spouses = vec![1];
    vec![wife, husband]
}

/// An archive whose append fails while `armed`.
struct FlakyArchive {
    inner: Archive,
    armed: bool,
}

impl ArchiveSink for FlakyArchive {
    fn append(&mut self, record: &Character) -> io::Result<()> {
        if self.armed {
            Err(io::Error::other("injected archive failure"))
        } else {
            self.inner.append(record)
        }
    }
    fn get(&self, id: u64) -> io::Result<Option<Character>> {
        self.inner.get(id)
    }
    fn children_of(&self, parent: u64) -> io::Result<Vec<u64>> {
        self.inner.children_of(parent)
    }
}

/// A log whose append fails while `armed`.
struct FlakyLog {
    inner: LifeLog,
    armed: bool,
}

impl LogSink for FlakyLog {
    fn append(&mut self, id: u64, date: GameTime, text: &str) -> io::Result<()> {
        if self.armed {
            Err(io::Error::other("injected log failure"))
        } else {
            self.inner.append(id, date, text)
        }
    }
}

// --- Delivery ---------------------------------------------------------------------------------------------------------------

/// A pregnant woman 1 (in pop `place`) and her husband 2, due on 768-10-1.
fn expecting(place: &str) -> Vec<Character> {
    let mut pair = couple(date(743, 6, 1), date(738, 6, 1));
    pair[0].pop = locator(place);
    pair[0].life.pregnant_by = Some(2);
    pair[0].life.due = Some(date(768, 10, 1));
    pair
}

mod age_death;
mod conception;
mod delivery;
mod names_records;
