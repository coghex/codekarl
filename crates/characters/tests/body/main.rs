//! Upbringing, height and weight (CK-367, characters slice 5d).
//!
//! Characters whose exact state a case needs are built as records and loaded through the canonical encoding; founders are made through
//! the store where the case is about creation. The events are none (a quiet world) except where a case needs one, so a roll cannot hide
//! the behaviour under test.

use ck_characters::{
    Archive, Character, CharacterStore, Context, GeneticRecord, LifeLog, NewCharacter,
    PersonalityRecord, PopLocator, Populations, Sex, UNKNOWN, World, body::height_offset,
};

use ck_economy::{EventRules, LifeCycle, PopGenetics, Rules, events::Registry};

use ck_sim::{Canonical, Date, GameTime};

use std::{cell::RefCell, collections::BTreeMap, path::PathBuf, sync::OnceLock};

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

fn events_of(text: &str) -> EventRules {
    let pop_types: Vec<&str> = rules().pop_types.iter().map(|p| p.id.as_str()).collect();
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
    .expect("an events file")
}

/// No events at all.
fn quiet() -> &'static EventRules {
    static QUIET: OnceLock<EventRules> = OnceLock::new();
    QUIET.get_or_init(|| events_of(""))
}

fn irish() -> PopGenetics {
    rules().genetics.seed_pop("ulaid").expect("Irish start set")
}

/// The shipped life-cycle data with `change` applied, kept for the length of the test run.
fn lifecycle_with(change: impl FnOnce(&mut LifeCycle)) -> &'static LifeCycle {
    let mut lifecycle = rules().lifecycle.clone();
    change(&mut lifecycle);
    Box::leak(Box::new(lifecycle))
}

/// The shipped data with the upbringing's noise taken away: only the pull is left to see.
fn no_noise() -> &'static LifeCycle {
    lifecycle_with(|l| {
        l.upbringing.noise_vice_virtue = 0;
        l.upbringing.noise_manner = 0;
    })
}

/// The pops: every pop is Irish (`ulaid`) of type `kind`; each has the necessities `food` gives it (1000 when it gives none) and the
/// luxuries `luxuries`.
struct Pops {
    kind: &'static str,
    luxuries: u16,
    blend: Option<u16>,
    food: RefCell<BTreeMap<String, u16>>,
}

impl Pops {
    fn new() -> Self {
        Self {
            kind: "noble",
            luxuries: 600,
            blend: None,
            food: RefCell::new(BTreeMap::new()),
        }
    }
    fn feed(&self, place: &str, necessities: u16) {
        self.food.borrow_mut().insert(place.to_owned(), necessities);
    }
}

impl Populations for Pops {
    fn heads(&self, _: &PopLocator) -> Option<u64> {
        Some(1_000_000)
    }
    fn culture(&self, _: &PopLocator) -> Option<String> {
        Some("ulaid".to_owned())
    }
    fn kind(&self, _: &PopLocator) -> Option<String> {
        Some(self.kind.to_owned())
    }
    fn luxuries_pm(&self, _: &PopLocator) -> Option<u16> {
        Some(self.luxuries)
    }
    fn religion(&self, _: &PopLocator) -> Option<String> {
        Some(String::new())
    }
    fn necessities_pm(&self, locator: &PopLocator) -> Option<u16> {
        self.blend.or_else(|| self.food_part_pm(locator))
    }
    fn food_part_pm(&self, locator: &PopLocator) -> Option<u16> {
        Some(
            self.food
                .borrow()
                .get(&locator.place)
                .copied()
                .unwrap_or(1000),
        )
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
    let path = std::env::temp_dir().join(format!("ck-body-{}-{tag}", std::process::id()));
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

/// A record with ordinary stats (a man of 70 kg and 175 cm), humours of 5, in pop `place`, whose weight is its base weight.
fn person(id: u64, birth: GameTime, place: &str, sex: Sex) -> Character {
    let mut genetics = GeneticRecord::default();
    genetics.value[9..13].copy_from_slice(&[5000; 4]);
    for stat in 0..9 {
        genetics.value[stat] = 10_000;
    }
    genetics.value[0] = 175_000;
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
    character.life.weight = character.base_weight(&rules().genetics);
    character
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

/// A founder of `sex` born on `birth` and created on `created`, in pop `place`.
fn founder(
    store: &mut CharacterStore,
    pops: &Pops,
    sex: Sex,
    place: &str,
    birth: GameTime,
    created: GameTime,
) -> u64 {
    let ctx = Context {
        rules: &rules().genetics,
        personality: &rules().personality,
        events: quiet(),
        lifecycle: &rules().lifecycle,
        seed: 11,
        tick: created,
    };
    store
        .create_founder(
            &ctx,
            NewCharacter {
                name: String::new(),
                sex,
                birth,
                pop: locator(place),
                house: String::new(),
            },
            &irish(),
            pops,
        )
        .expect("a founder")
}

/// The birthday pass of every birthday of a character born on 5 March `born`, from the one after `from` through `to` inclusive.
fn birthdays(store: &mut CharacterStore, pops: &Pops, tag: &str, born: u16, from: u16, to: u16) {
    let mut env = Env::new(tag);
    for year in (born + from + 1)..=(born + to) {
        store
            .run_birthdays(
                &mut world(quiet(), &rules().lifecycle, &mut env, pops),
                date(year, 3, 5),
            )
            .expect("birthdays");
    }
}

/// The nutrition offset by an independent route: exact integers, half away from zero, one rounding.
fn expected_offset(sum: i128, count: i128, age: i128) -> i64 {
    let denominator = 1000 * count;
    let adult =
        (30 * (1000 * sum - 900_000 * count)).clamp(-8000 * denominator, 2000 * denominator);
    let (numerator, scale) = (adult * age.min(18), denominator * 18);
    let half = scale / 2;
    let rounded = if numerator >= 0 {
        (numerator + half) / scale
    } else {
        -((-numerator + half) / scale)
    };
    i64::try_from(rounded).expect("fits")
}

// ======================================================================================================================
// Upbringing
// ======================================================================================================================

/// A pass on the day of the birthday of `child` (born 790-6-1 in a world of 800-6-1) with the household's members loaded as they stand.
fn brought_up(
    lifecycle: &'static LifeCycle,
    tag: &str,
    members: Vec<Character>,
    events: &EventRules,
    on: GameTime,
) -> (CharacterStore, Env) {
    let mut store = store_of(members);
    let mut env = Env::new(tag);
    store
        .run_birthdays(&mut world(events, lifecycle, &mut env, &Pops::new()), on)
        .expect("birthdays");
    (store, env)
}

/// A household: a father (1) and a mother (2), a sibling (4) and the child (3) turning `age` on 800-6-1, none of the others on their
/// birthday. The values are the first vice/virtue pair and the first manner pair.
fn household(
    age: u16,
    child: (i64, i64),
    parents: [(i64, i64); 2],
    sibling: (i64, i64),
) -> Vec<Character> {
    let mut members = Vec::new();
    for (id, birth, values, sex) in [
        (1, date(760, 1, 1), parents[0], Sex::Male),
        (2, date(762, 1, 1), parents[1], Sex::Female),
        (3, date(800 - age, 6, 1), child, Sex::Male),
        (4, date(795, 1, 1), sibling, Sex::Female),
    ] {
        let mut c = person(id, birth, "a", sex);
        c.personality.vice[0] = values.0;
        c.personality.manner[0] = values.1;
        if id >= 3 {
            (c.father, c.mother) = (1, 2);
        }
        members.push(c);
    }
    members
}

// ======================================================================================================================
// Weight
// ======================================================================================================================

fn apply_food(store: &mut CharacterStore, when: GameTime, intake: i64, burn: i64) {
    use ck_economy::food_energy::CellEnergy;
    let meal = CellEnergy { intake, burn };
    let meals = BTreeMap::from([(("a".to_owned(), 0), vec![Some(meal); 10])]);
    let physical_meals = meals.clone();
    store
        .run_daily_food_weights(
            when,
            &rules().genetics,
            &rules().lifecycle.nutrition,
            &rules().food_energy,
            &meals,
            &ck_economy::body::BodyRules::default(),
            &Pops::new(),
        )
        .expect("daily food weights");
    assert_eq!(
        meals, physical_meals,
        "gluttony cannot change the physical meal"
    );
}

mod height;
mod upbringing;
mod weight;
