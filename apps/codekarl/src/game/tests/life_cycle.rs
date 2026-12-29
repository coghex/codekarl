//! The life cycle inside the economy's daily system (CK-364 §4): deaths and births commit before the economy's step, count in
//! the pops' monthly births and deaths without being added to them, and what a failing step leaves is left for the next one.
//!
//! The economy is the real 768 start; the arithmetic of the netting itself is pinned in the economy crate.

use std::{
    collections::BTreeMap,
    path::PathBuf,
    sync::{Arc, Mutex, OnceLock},
};

use ck_characters::{
    Character, CharacterStore, GeneticRecord, PersonalityRecord, PopLocator, Sex, UNKNOWN,
};
use ck_economy::{EconomyState, Rules};
use ck_sim::{Canonical, Date, GameTime, Scheduler, Simulation};

use super::date;
use crate::game::{
    GameCommand, GameState, apply, character_storage::Handle,
    setup::register_economy_callback_with_storage,
};

fn at(year: u16, month: u8, day: u8, hour: u8) -> GameTime {
    GameTime::from_date(date(year, month, day, hour)).unwrap()
}

pub(super) fn assets() -> PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets")
}

/// The shipped rules and the 768 start of Ireland.
fn start() -> &'static (Rules, EconomyState) {
    static START: OnceLock<(Rules, EconomyState)> = OnceLock::new();
    START.get_or_init(|| {
        let rules = Rules::load(assets().join("game/economy.toml")).unwrap();
        let (state, _) = crate::testing::shared_shipped_economy(0);
        (rules, state)
    })
}

/// A pop with workers and dependents to spare, and its place and slot: the pop the characters live in.
fn the_pop(state: &EconomyState) -> PopLocator {
    for place in &state.places {
        for (slot, pop) in place.pops.iter().enumerate() {
            if pop.workers >= 100 && pop.dependents >= 20 {
                return PopLocator {
                    place: place.id.clone(),
                    slot: u32::try_from(slot).unwrap(),
                };
            }
        }
    }
    panic!("the start has a populous pop");
}

/// The start's economy cut to the place of one pop (CK-514): a test of a month's bookkeeping of that pop's deaths and births needs the pop's
/// place and its daily system, not the other places' three weeks of the shipped economy.
fn one_place(state: &EconomyState, pop: &PopLocator) -> EconomyState {
    let mut cut = crate::testing::private_economy_clone(state);
    cut.places.retain(|place| place.id == pop.place);
    assert_eq!(cut.places.len(), 1);
    cut
}

fn heads(state: &EconomyState, pop: &PopLocator) -> (u64, u64) {
    let pop = pop_of(state, pop);
    (pop.workers, pop.dependents)
}

fn pop_of<'a>(state: &'a EconomyState, pop: &PopLocator) -> &'a ck_economy::PopState {
    &state
        .places
        .iter()
        .find(|place| place.id == pop.place)
        .unwrap()
        .pops[pop.slot as usize]
}

pub(super) fn character(id: u64, born: GameTime, pop: &PopLocator, sex: Sex) -> Character {
    let mut genetics = GeneticRecord::default();
    genetics.value[9..13].copy_from_slice(&[5000; 4]);
    for stat in 0..9 {
        genetics.value[stat] = 10_000;
    }
    genetics.value[1] = 68_000;
    let life = ck_characters::life::LifeRecord {
        weight: if sex == Sex::Female { 58_000 } else { 68_000 },
        ..ck_characters::life::LifeRecord::default()
    };
    Character {
        id,
        name: format!("c{id}"),
        sex,
        birth: born,
        death: None,
        pop: pop.clone(),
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

pub(super) fn store_of(characters: Vec<Character>) -> CharacterStore {
    let next = characters.iter().map(|c| c.id).max().unwrap_or(0) + 1;
    let live: BTreeMap<u64, Character> = characters.into_iter().map(|c| (c.id, c)).collect();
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

/// A game with character storage in a directory of its own, driven one tick at a time.
struct Game {
    simulation: Simulation<GameState, GameCommand>,
    directory: PathBuf,
    handle: Handle,
}

impl Game {
    fn new(rules: Rules, characters: Vec<Character>, from: GameTime, tag: &str) -> Self {
        // CK-514: the place of the pop the characters live in, not the other places' days of the shipped economy.
        let economy = one_place(&start().1, &the_pop(&start().1));
        Self::with_economy(rules, economy, characters, from, tag)
    }

    fn with_economy(
        rules: Rules,
        mut economy: EconomyState,
        characters: Vec<Character>,
        from: GameTime,
        tag: &str,
    ) -> Self {
        let directory =
            std::env::temp_dir().join(format!("ck-life-cycle-{}-{tag}", std::process::id()));
        std::fs::remove_dir_all(&directory).ok();
        std::fs::create_dir_all(&directory).unwrap();
        let handle: Handle = Arc::new(Mutex::new(Some(directory.clone())));
        let characters = store_of(characters);
        super::super::setup::initialize_character_cells(
            &rules,
            &mut economy,
            &characters,
            from,
            &mut |_, _| {},
        )
        .unwrap();
        super::super::setup::seed_disease_with_ports(
            &rules,
            &BTreeMap::new(),
            &mut economy,
            &characters,
            42,
            from,
        )
        .unwrap();
        ck_economy::place_hour::opening(&rules, &mut economy, from.date().unwrap().hour).unwrap();
        // These fixtures start at their requested clock, including an afternoon opening.
        economy.supper = ck_economy::SupperState::default();
        ck_economy::initialize_supper(&rules, &mut economy, from.hours()).unwrap();
        let state = GameState {
            economy,
            characters,
            stretches: BTreeMap::new(),
            lows: crate::game::lows::Lows::default(),
        };
        let simulation = Self::simulate(rules, &handle, state, from);
        Self {
            simulation,
            directory,
            handle,
        }
    }

    fn simulate(
        rules: Rules,
        handle: &Handle,
        state: GameState,
        from: GameTime,
    ) -> Simulation<GameState, GameCommand> {
        let mut scheduler = Scheduler::<GameState>::new();
        register_economy_callback_with_storage(&mut scheduler, Arc::new(rules), Arc::clone(handle));
        Simulation::<GameState, GameCommand>::new(from, 42, state, scheduler, apply)
    }

    /// Carry on from where the game stands under other rules (the way a repaired data file would let a failing step succeed).
    fn swap_rules(&mut self, rules: Rules) {
        let now = GameTime::from_date(self.simulation.date().unwrap()).unwrap();
        let state = self.simulation.state().clone();
        self.simulation = Self::simulate(rules, &self.handle, state, now);
    }

    /// Run the real named hourly phase at a boundary in an isolated legacy scheduler fixture.
    fn named_hour(&mut self, rules: &Rules, when: GameTime) {
        let mut state = self.state().clone();
        let temperatures = state
            .economy
            .places
            .iter()
            .map(|place| (place.id.clone(), 140))
            .collect();
        let names = state
            .economy
            .places
            .iter()
            .map(|place| (place.id.clone(), place.id.clone()))
            .collect();
        super::super::setup::run_named_hour(
            rules,
            &mut state,
            when,
            42,
            &temperatures,
            &names,
            Some(&self.handle),
            &None,
        )
        .unwrap();
        let now = self.simulation.time();
        self.simulation = Self::simulate(rules.clone(), &self.handle, state, now);
    }

    /// Run every tick up to and including the economy's noon system of `day`; the economy system's failures are returned.
    fn through(&mut self, day: Date) -> Vec<String> {
        let mut failures = Vec::new();
        while self.simulation.date().unwrap() <= day {
            for error in self.simulation.step().unwrap() {
                assert!(matches!(
                    error.system.as_str(),
                    "economy.daily" | "economy.supper"
                ));
                failures.push(error.error.to_string());
            }
        }
        failures
    }

    fn state(&self) -> &GameState {
        self.simulation.state()
    }

    fn archived(&self, id: u64) -> Option<Character> {
        ck_characters::Archive::open(self.directory.join("ARCH"))
            .unwrap()
            .get(id)
            .unwrap()
    }
}

impl Drop for Game {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.directory).ok();
    }
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "One witness follows the same fuel state across both save boundaries."
)]
fn fuel_levels_and_stacks_survive_saves_before_and_after_noon() {
    let (rules, initial) = start();
    let mut economy = crate::testing::private_economy_clone(initial);
    let hardwood = rules.goods.iter().position(|g| g.id == "hardwood").unwrap();
    let peat = rules.goods.iter().position(|g| g.id == "peat").unwrap();
    let definition = rules.buildings.iter().find(|b| b.id == "farm").unwrap();
    // Weavers and tanners would lose their work when the levels are laid anew (CK-816).
    let suits = |farm: &ck_economy::BuildingState| {
        let mut methods = definition.methods.iter().zip(&farm.method_levels);
        farm.kind == "farm"
            && farm.levels >= 2
            && methods.all(|(method, levels)| {
                *levels == 0 || !["weaving", "tanning"].contains(&method.id.as_str())
            })
    };
    let place = economy
        .places
        .iter_mut()
        .find(|place| place.buildings.iter().any(suits) && !place.pops.is_empty())
        .unwrap();
    let farm = place.buildings.iter_mut().find(|b| suits(b)).unwrap();
    farm.method_levels.fill(0);
    farm.method_levels[0] = farm.levels - 2;
    farm.method_levels[2] = 1;
    farm.method_levels[3] = 1;
    // Methods 0, 2 and 3 are the field, wood and turf: the levels stand on pasture, forest and bog.
    farm.level_records = farm
        .method_levels
        .iter()
        .enumerate()
        .filter(|(_, count)| **count > 0)
        .flat_map(|(method, count)| {
            let ground = ["pasture", "", "forest", "bog"][method];
            std::iter::repeat_n((method, ground), *count as usize)
        })
        .enumerate()
        .map(|(number, (method, ground))| ck_economy::LevelRecord {
            ore_claim: None,
            ore_factor_pm: 1000,
            weight_pm: 1000,
            boat: None,
            boat_wear: ck_economy::boat_wear::BoatWear::default(),
            paused: false,
            number: u32::try_from(number).unwrap(),
            method: u32::try_from(method).unwrap(),
            ground: Some(ground.to_owned()),
            paydays: ck_economy::MATURE_PAYDAYS,
            unpaid_work: if definition.methods[method].grows {
                definition.methods[method]
                    .annual_output
                    .keys()
                    .filter(|good| !ck_economy::herd_supplies(rules, definition, good))
                    .map(|good| (good.clone(), ck_economy::bigint::Big::default()))
                    .collect()
            } else {
                BTreeMap::new()
            },
            upkeep_year: BTreeMap::new(),
            unpaid_month: BTreeMap::new(),
            shear_month: ck_economy::upkeep::ShearMonth::default(),
            last_switch: None,
            byproduct_carries: BTreeMap::new(),
            paydays_at_pause: None,
            paused_month: None,
        })
        .collect();
    (farm.method_suitability, farm.herd_grazing_sums) =
        ck_economy::derive_level_sums(rules, definition, &farm.level_records).unwrap();
    farm.stock[hardwood] = 1;
    place.pops[0].stock[peat] = 1;
    place.pops[0].consumption.hearth_milli = 100;
    place.pops[0].consumption.fuel_need_month = 20;
    place.pops[0].consumption.fuel_burned_month = 10;
    place.pops[0].consumption.fuel_death_carry = 9;
    let identity = super::identity("aa");
    for after_noon in [false, true] {
        let mut game = Game::with_economy(
            rules.clone(),
            economy.clone(),
            vec![],
            at(768, 1, 2, 11),
            "fuel-save",
        );
        if after_noon {
            assert!(game.through(noon(768, 1, 2)).is_empty());
        }
        let digest = game.simulation.digest().unwrap();
        let bytes = game.simulation.save(identity.meta(42)).to_bytes().unwrap();
        let loaded = ck_sim::Save::<GameState>::from_bytes(&bytes, &identity.expected()).unwrap();
        assert_eq!(loaded.digest().unwrap(), digest);
        let actual = &game.simulation.state().economy.places;
        if !after_noon {
            assert!(
                actual
                    .iter()
                    .flat_map(|p| &p.pops)
                    .any(|p| p.consumption.hearth_milli > 0
                        && p.consumption.fuel_need_month > 0
                        && p.consumption.fuel_burned_month > 0
                        && p.consumption.fuel_death_carry > 0)
            );
        }
        for (saved, live) in loaded.state.economy.places.iter().zip(actual) {
            assert_eq!(saved.buildings, live.buildings);
            assert_eq!(saved.pops, live.pops);
        }
        let mut scheduler = Scheduler::<GameState>::new();
        register_economy_callback_with_storage(
            &mut scheduler,
            Arc::new(rules.clone()),
            Arc::clone(&game.handle),
        );
        let mut resumed =
            Simulation::<GameState, GameCommand>::from_save(loaded, scheduler, apply).unwrap();
        for _ in 0..24 {
            let errors = game.simulation.step().unwrap();
            assert!(errors.is_empty(), "unbroken: {errors:?}");
            let errors = resumed.step().unwrap();
            assert!(errors.is_empty(), "resumed: {errors:?}");
        }
        assert_eq!(resumed.digest().unwrap(), game.simulation.digest().unwrap());
    }
}

fn noon(year: u16, month: u8, day: u8) -> Date {
    date(year, month, day, crate::game::core::ECONOMY_HOUR)
}

#[test]
fn surplus_after_death_survives_saves_on_both_sides_of_noon() {
    let (base_rules, initial) = start();
    let mut rules = base_rules.clone();
    let mut economy = crate::testing::private_economy_clone(initial);
    economy.places.truncate(1);
    let place = &mut economy.places[0];
    for good in 0..rules.goods.len() {
        ck_economy::fixtures::clear_fixture_good(place, good);
    }
    place.pops.truncate(1);
    let hemp = rules.goods.iter().position(|g| g.id == "hemp").unwrap();
    rules.goods[hemp].pop_limit_milli = 1_000;
    let pop = &mut place.pops[0];
    pop.workers = 2;
    pop.dependents = 0;
    pop.stock.fill(0);
    pop.stock[hemp] = 2;
    pop.employment.clear();
    place.buildings.clear();
    let when = at(768, 2, 1, 11);
    let characters = CharacterStore::default();
    super::super::setup::initialize_character_cells(
        &rules,
        &mut economy,
        &characters,
        when,
        &mut |_, _| {},
    )
    .unwrap();
    super::super::setup::seed_disease_with_ports(
        &rules,
        &BTreeMap::new(),
        &mut economy,
        &characters,
        42,
        when,
    )
    .unwrap();
    for hour in [11, 13] {
        let mut game = Game::with_economy(
            rules.clone(),
            economy.clone(),
            vec![],
            at(768, 2, 1, 11),
            &format!("surplus-save-{hour}"),
        );
        let failures = game.through(noon(768, 2, 1));
        assert!(failures.is_empty(), "{failures:?}");
        let mut after = game.state().clone();
        let place = &mut after.economy.places[0];
        let sex = if place.pops[0].cells.men.adults > 0 {
            ck_economy::population::Sex::Man
        } else {
            ck_economy::population::Sex::Woman
        };
        ck_economy::place_deaths::remove(
            &rules,
            place,
            0,
            &ck_economy::population::Population::default(),
            sex,
            ck_economy::population::Stage::Adult,
            None,
        )
        .unwrap();
        let now = game.simulation.time();
        game.simulation = Game::simulate(rules.clone(), &game.handle, after, now);
        assert_eq!(game.state().economy.places[0].pops[0].workers, 1);
        assert_eq!(game.state().economy.places[0].pops[0].stock[hemp], 2);
        while game.simulation.date().unwrap() < date(768, 2, 2, hour) {
            assert!(game.simulation.step().unwrap().is_empty());
        }
        let identity = super::identity("aa");
        let bytes = game.simulation.save(identity.meta(42)).to_bytes().unwrap();
        let loaded = ck_sim::Save::<GameState>::from_bytes(&bytes, &identity.expected()).unwrap();
        let mut scheduler = Scheduler::<GameState>::new();
        register_economy_callback_with_storage(
            &mut scheduler,
            Arc::new(rules.clone()),
            Arc::clone(&game.handle),
        );
        let mut resumed =
            Simulation::<GameState, GameCommand>::from_save(loaded, scheduler, apply).unwrap();
        for _ in 0..24 {
            assert!(game.simulation.step().unwrap().is_empty());
            assert!(resumed.step().unwrap().is_empty());
        }
        assert_eq!(resumed.state().economy, game.state().economy);
        assert_eq!(resumed.state().economy.places[0].pops[0].stock[hemp], 1);
    }
}

#[test]
fn herds_and_fleece_survive_saves_on_both_sides_of_noon() {
    let rules = start().0.clone();
    let mut economy = crate::testing::private_economy_clone(&start().1);
    economy.places.retain(|place| {
        place
            .buildings
            .iter()
            .any(|building| building.herds.get(2).copied().unwrap_or(0) > 0)
    });
    economy.places.truncate(1);
    let herd = economy.places[0]
        .buildings
        .iter_mut()
        .find(|building| building.herds.get(2).copied().unwrap_or(0) > 0)
        .unwrap();
    assert!(herd.herds[2] > 0);
    herd.recipe_state
        .fleece
        .insert("sheep".into(), herd.herds[2] * 1000);
    for hour in [11, 13] {
        let from = at(768, 2, 1, hour);
        let mut game = Game::with_economy(
            rules.clone(),
            economy.clone(),
            Vec::new(),
            from,
            &format!("herd-save-{hour}"),
        );
        let identity = crate::game::saves::Identity {
            build: "herd-test".into(),
            scenario: "fixture".into(),
            scenario_hash: "0".repeat(64),
            map_hash: "0".repeat(64),
            scripts_hash: "0".repeat(64),
            rules_hash: "0".repeat(64),
            start: date(768, 2, 1, hour),
        };
        let saved = game.simulation.save(identity.meta(42));
        let bytes = saved.to_bytes().unwrap();
        let mut loaded =
            ck_sim::Save::<GameState>::from_bytes(&bytes, &identity.expected()).unwrap();
        ck_economy::rehydrate_market_prices(&rules, &mut loaded.state.economy).unwrap();
        assert_eq!(loaded.state.economy, game.state().economy);
        let mut scheduler = Scheduler::<GameState>::new();
        register_economy_callback_with_storage(
            &mut scheduler,
            Arc::new(rules.clone()),
            Arc::clone(&game.handle),
        );
        let mut resumed =
            Simulation::<GameState, GameCommand>::from_save(loaded, scheduler, apply).unwrap();
        for _ in 0..24 {
            assert!(game.simulation.step().unwrap().is_empty());
            assert!(resumed.step().unwrap().is_empty());
        }
        assert_eq!(resumed.state().economy, game.state().economy);
        assert_eq!(resumed.digest().unwrap(), game.simulation.digest().unwrap());
    }
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "Both dates are saved at both hours and stepped side by side with the live game in one pass."
)]
fn level_records_and_production_carries_survive_saves_on_both_sides_of_noon_at_the_new_year() {
    let rules = start().0.clone();
    let mut economy = crate::testing::private_economy_clone(&start().1);
    economy.places.retain(|place| {
        place
            .buildings
            .iter()
            .any(|building| building.kind == "farm" && building.level_records.len() >= 2)
    });
    economy.places.truncate(1);
    let farm = economy.places[0]
        .buildings
        .iter_mut()
        .find(|building| building.kind == "farm")
        .unwrap();
    let definition = rules.buildings.iter().find(|b| b.id == "farm").unwrap();
    // A carry above nothing in the first good of each method that has a level, and one young level among the mature.
    let positions = u128::from(farm.levels) * u128::from(definition.methods[0].jobs[0].places);
    for (method, levels) in farm.method_levels.iter().enumerate() {
        if *levels > 0 {
            farm.production_carries[method] =
                vec![positions * 12_000_000_000 / 3; rules.goods.len()];
        }
    }
    farm.level_records[0].paydays = 5;
    // Saved on 31 December and on 1 January, at 11:00 and at 13:00 of the same live game (stepped through its noon, not built again
    // at that hour): each is the unbroken game from there on, through the payday of 1 January.
    for (year, month, day) in [(768, 12, 31), (769, 1, 1)] {
        let mut game = Game::with_economy(
            rules.clone(),
            economy.clone(),
            Vec::new(),
            at(year, month, day, 11),
            &format!("level-save-{month}-{day}"),
        );
        let reload = |game: &Game, hour: u8| {
            let identity = crate::game::saves::Identity {
                build: "level-test".into(),
                scenario: "fixture".into(),
                scenario_hash: "0".repeat(64),
                map_hash: "0".repeat(64),
                scripts_hash: "0".repeat(64),
                rules_hash: "0".repeat(64),
                start: date(year, month, day, hour),
            };
            let bytes = game.simulation.save(identity.meta(42)).to_bytes().unwrap();
            let mut loaded =
                ck_sim::Save::<GameState>::from_bytes(&bytes, &identity.expected()).unwrap();
            ck_economy::rehydrate_market_prices(&rules, &mut loaded.state.economy).unwrap();
            assert_eq!(loaded.digest().unwrap(), game.simulation.digest().unwrap());
            let mut scheduler = Scheduler::<GameState>::new();
            register_economy_callback_with_storage(
                &mut scheduler,
                Arc::new(rules.clone()),
                Arc::clone(&game.handle),
            );
            Simulation::<GameState, GameCommand>::from_save(loaded, scheduler, apply).unwrap()
        };
        let mut eleven = reload(&game, 11);
        assert!(game.through(noon(year, month, day)).is_empty());
        let mut thirteen = reload(&game, 13);
        // The 11:00 resume runs its own noon, which the 13:00 save has already had: bring it to the same tick as the others.
        while eleven.date().unwrap() <= noon(year, month, day) {
            assert!(eleven.step().unwrap().is_empty());
        }
        // The derived market orders are not saved: the comparison leaves them out, as the digest does.
        let canonical = |economy: &EconomyState| {
            let mut economy = economy.clone();
            economy
                .places
                .iter_mut()
                .for_each(|place| place.last_market_orders = None);
            economy
        };
        for _ in 0..=24 {
            assert_eq!(eleven.date(), game.simulation.date());
            assert_eq!(thirteen.date(), game.simulation.date());
            assert_eq!(
                canonical(&eleven.state().economy),
                canonical(&game.state().economy)
            );
            assert_eq!(
                canonical(&thirteen.state().economy),
                canonical(&game.state().economy)
            );
            assert_eq!(eleven.digest().unwrap(), game.simulation.digest().unwrap());
            assert_eq!(
                thirteen.digest().unwrap(),
                game.simulation.digest().unwrap()
            );
            assert!(game.simulation.step().unwrap().is_empty());
            assert!(eleven.step().unwrap().is_empty());
            assert!(thirteen.step().unwrap().is_empty());
        }
        let building = game.state().economy.places[0]
            .buildings
            .iter()
            .find(|b| b.kind == "farm")
            .unwrap();
        assert!(
            building
                .production_carries
                .iter()
                .flatten()
                .any(|carry| *carry > 0),
            "a production carry above nothing at the end"
        );
    }
}

/// Everything the daily economy changes in a place, as a running digest: prices, stores, herds, wages, staffing, the product carries
/// and the production carries in the old unit, and every pop's numbers and stores.
struct Digest(u64);

impl std::fmt::Write for Digest {
    fn write_str(&mut self, text: &str) -> std::fmt::Result {
        for byte in text.bytes() {
            self.0 = (self.0 ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
        }
        Ok(())
    }
}

fn year_digest(economy: &EconomyState) -> u64 {
    use std::fmt::Write as _;

    let mut digest = Digest(0xcbf2_9ce4_8422_2325);
    for place in &economy.places {
        write!(digest, "{} {:?}", place.id, place.prices_milli).unwrap();
        for building in &place.buildings {
            let scaled: Vec<u128> = building
                .production_carries
                .iter()
                .flatten()
                .copied()
                .collect();
            write!(
                digest,
                " {} {:?} {:?} {:?} {:?} {:?} {:?} {:?} {:?} {:?} {:?}",
                building.kind,
                building.stock,
                building.herds,
                building.wage_offers,
                building.wage_arrears,
                building.wage_current,
                building.fee_pending,
                building.wage_history,
                building.employment,
                building.herd_product_carries,
                scaled
            )
            .unwrap();
        }
        for pop in &place.pops {
            write!(
                digest,
                " {} {} {} {:?} {:?}",
                pop.kind, pop.workers, pop.dependents, pop.stock, pop.employment
            )
            .unwrap();
        }
    }
    digest.0
}

#[test]
#[ignore = "year-scale: steps a shipped year; it runs only in the methods.year group, and only when the owner asks for it"]
fn the_shipped_scenario_runs_a_year_from_its_seeded_opening() {
    use std::fmt::Write as _;

    let (rules, economy) = start();
    let mut game = Game::with_economy(
        rules.clone(),
        economy.clone(),
        Vec::new(),
        at(768, 1, 1, 0),
        "shipped-year",
    );
    let mut trace = String::new();
    for month in 1..=12 {
        for day in 1..=ck_sim::days_in_month(768, month).unwrap() {
            let failures = game.through(noon(768, month, day));
            assert!(failures.is_empty(), "{failures:?}");
            writeln!(
                trace,
                "768-{month:02}-{day:02} {:016x}",
                year_digest(&game.state().economy)
            )
            .unwrap();
        }
    }
    assert_eq!(trace, include_str!("shipped_pause_year.txt"));
}

#[test]
fn ck457_named_death_at_three_am_stays_in_the_new_month_across_save_and_noon() {
    let (rules, source) = start();
    let pop = the_pop(source);
    let mut economy = crate::testing::private_economy_clone(source);
    for person in economy.places.iter_mut().flat_map(|place| &mut place.pops) {
        person.demography.prepare_month(768, 2);
    }
    let place = economy
        .places
        .iter_mut()
        .find(|place| place.id == pop.place)
        .unwrap();
    let person = &mut place.pops[pop.slot as usize];
    assert!(
        person
            .demography
            .death("age", ck_economy::population::Sex::Man)
    );
    person.counters.current.deaths = 1;
    place.counters.current.deaths = 1;
    let old = character(1, at(663, 3, 1, 3), &pop, Sex::Male);
    let mut game = Game::with_economy(
        rules.clone(),
        economy,
        vec![old],
        at(768, 3, 1, 2),
        "midnight-counter",
    );
    assert!(game.simulation.step().unwrap().is_empty());
    game.named_hour(rules, at(768, 3, 1, 3));
    let saved = game
        .simulation
        .save(super::identity("aa").meta(42))
        .to_bytes()
        .unwrap();
    let decoded =
        ck_sim::Save::<GameState>::from_bytes(&saved, &super::identity("aa").expected()).unwrap();
    let person = pop_of(&decoded.state.economy, &pop);
    assert_eq!(person.demography.months[0].deaths["age"].men, 1);
    assert_eq!(person.demography.current.deaths["age"].men, 1);
    assert_eq!(
        (person.counters.last.deaths, person.counters.current.deaths),
        (1, 1)
    );
    assert!(game.through(noon(768, 3, 1)).is_empty());
    let person = pop_of(&game.state().economy, &pop);
    assert_eq!(
        (person.counters.last.deaths, person.counters.current.deaths),
        (1, 1)
    );
    assert_eq!(person.demography.current.deaths["age"].men, 1);
}

#[test]
fn a_certain_death_before_the_step_on_the_1st_counts_in_that_months_deaths_and_clears_the_pending_count()
 {
    let (rules, economy) = start();
    let pop = the_pop(economy);
    let before = heads(economy, &pop);
    // The hourly age rule makes this character die exactly on turning 105.
    let old = character(1, at(663, 2, 1, 0), &pop, Sex::Male);
    let mut game = Game::new(rules.clone(), vec![old], at(768, 1, 31, 0), "certain-first");
    assert!(game.through(noon(768, 1, 31)).is_empty());
    while game.simulation.time() < at(768, 2, 1, 0) {
        assert!(game.simulation.step().unwrap().is_empty());
    }
    game.named_hour(rules, at(768, 2, 1, 0));
    let failures = game.through(noon(768, 2, 1));
    assert!(failures.is_empty(), "{failures:?}");
    assert!(game.state().characters.get(1).is_none());
    let record = game.archived(1).expect("archived");
    assert_eq!(record.life.death_cause.as_deref(), Some("age"));
    let pop_state = pop_of(&game.state().economy, &pop);
    assert_eq!(
        (pop_state.pending_births, pop_state.pending_deaths),
        (0, 0),
        "the monthly step counted and cleared them"
    );
    assert!(
        pop_state.counters.current.deaths >= 1,
        "the character's death is among the month's: {}",
        pop_state.counters.current.deaths
    );
    let after = heads(&game.state().economy, &pop);
    assert!(
        after.0 + after.1 < before.0 + before.1,
        "{before:?} -> {after:?}"
    );
    // The named death is counted once, independently of anonymous deaths.
    let mut control = Game::new(
        rules.clone(),
        Vec::new(),
        at(768, 1, 31, 0),
        "certain-control",
    );
    assert!(control.through(noon(768, 2, 1)).is_empty());
    let control_deaths = pop_of(&control.state().economy, &pop)
        .counters
        .current
        .deaths;
    assert_eq!(
        pop_state.counters.current.deaths,
        control_deaths + 1,
        "the named death is counted once"
    );
}

#[test]
fn a_named_death_on_a_later_day_counts_immediately_and_once() {
    let (rules, economy) = start();
    let pop = the_pop(economy);
    let before = heads(economy, &pop);
    // 105 on 768-2-5.
    let old = character(1, at(663, 2, 5, 0), &pop, Sex::Female);
    let mut game = Game::new(rules.clone(), vec![old], at(768, 2, 2, 0), "certain-later");
    assert!(game.through(noon(768, 2, 4)).is_empty());
    assert!(game.state().characters.get(1).is_some());
    assert_eq!(pop_of(&game.state().economy, &pop).pending_deaths, 0);
    while game.simulation.time() < at(768, 2, 5, 0) {
        assert!(game.simulation.step().unwrap().is_empty());
    }
    game.named_hour(rules, at(768, 2, 5, 0));
    assert!(game.through(noon(768, 2, 5)).is_empty());
    assert!(game.state().characters.get(1).is_none());
    let pop_state = pop_of(&game.state().economy, &pop);
    assert_eq!(pop_state.pending_deaths, 0);
    assert_eq!(pop_state.demography.current.deaths["age"].women, 1);
    let removed = heads(&game.state().economy, &pop);
    assert_eq!(
        removed.0 + removed.1,
        before.0 + before.1 - 1,
        "the head left the pop at once"
    );
    // The next month keeps the death in February's closed bucket.
    assert!(game.through(noon(768, 3, 1)).is_empty());
    let pop_state = pop_of(&game.state().economy, &pop);
    assert_eq!(pop_state.pending_deaths, 0);
    assert_eq!(pop_state.demography.months[0].deaths["age"].women, 1);
}

#[test]
fn a_failing_economy_step_leaves_the_named_death_and_its_counter() {
    let (rules, economy) = start();
    let pop = the_pop(economy);
    let before = heads(economy, &pop);
    // Break the daily weight rules after the prior noon, so the 1st fails.
    let mut broken = rules.clone();
    broken.weight.relaxation_days = 0;
    let old = character(1, at(663, 2, 1, 0), &pop, Sex::Male);
    let mut game = Game::new(rules.clone(), vec![old], at(768, 1, 31, 0), "failing-step");
    assert!(game.through(noon(768, 1, 31)).is_empty());
    while game.simulation.time() < at(768, 2, 1, 0) {
        assert!(game.simulation.step().unwrap().is_empty());
    }
    game.named_hour(rules, at(768, 2, 1, 0));
    game.swap_rules(broken);
    let failures = game.through(noon(768, 2, 1));
    assert_eq!(failures.len(), 1, "{failures:?}");
    // The death committed in phase A stands, including its immediate cause counter.
    assert!(game.state().characters.get(1).is_none());
    assert!(game.archived(1).is_some());
    let pop_state = pop_of(&game.state().economy, &pop);
    assert_eq!(pop_state.pending_deaths, 0);
    assert_eq!(pop_state.demography.current.deaths["age"].men, 1);
    let after = heads(&game.state().economy, &pop);
    assert_eq!(after.0 + after.1, before.0 + before.1 - 1);
}

#[test]
fn a_delivery_before_the_step_counts_the_newborn_immediately() {
    let (rules, economy) = start();
    let pop = the_pop(economy);
    let before = heads(economy, &pop);
    let pregnant = || {
        let mut mother = character(1, at(743, 6, 1, 0), &pop, Sex::Female);
        mother.spouses = vec![2];
        mother.life.pregnant_by = Some(2);
        mother.life.due = Some(at(768, 2, 1, 0));
        "irish".clone_into(&mut mother.life.pool);
        let mut father = character(2, at(738, 6, 1, 0), &pop, Sex::Male);
        father.spouses = vec![1];
        "irish".clone_into(&mut father.life.pool);
        vec![mother, father]
    };
    // The step fails: the delivery and its immediate birth counter still stand.
    let mut broken = rules.clone();
    broken.food_energy.target_min_days = 0;
    let mut failing = Game::new(
        rules.clone(),
        pregnant(),
        at(768, 1, 31, 0),
        "birth-failing",
    );
    assert!(failing.through(noon(768, 1, 31)).is_empty());
    while failing.simulation.time() < at(768, 2, 1, 12) {
        assert!(failing.simulation.step().unwrap().is_empty());
    }
    failing.swap_rules(broken);
    assert_eq!(failing.through(noon(768, 2, 1)).len(), 1);
    let state = failing.state();
    let child = state.characters.get(3).expect("the child");
    assert_eq!((child.father, child.mother), (2, 1));
    assert_eq!(child.pop, pop);
    let pop_state = pop_of(&state.economy, &pop);
    assert_eq!(pop_state.pending_births, 0);
    assert_eq!(
        pop_state.demography.current.births.women + pop_state.demography.current.births.men,
        1
    );
    assert_eq!(heads(&state.economy, &pop), (before.0, before.1 + 1));
    // The successful step does not count the named delivery a second time.
    let mut game = Game::new(
        without_births(rules),
        pregnant(),
        at(768, 1, 31, 0),
        "birth-counted",
    );
    assert!(game.through(noon(768, 2, 1)).is_empty());
    assert!(game.state().characters.get(3).is_some());
    let pop_state = pop_of(&game.state().economy, &pop);
    assert_eq!(pop_state.pending_births, 0);
    assert_eq!(
        pop_state.demography.current.births.women + pop_state.demography.current.births.men,
        1,
        "the child's birth is counted once"
    );
    // The mother is no longer pregnant and nurses for a year.
    let mother = game.state().characters.get(1).expect("the mother lives");
    assert_eq!(mother.life.pregnant_by, None);
    assert_eq!(mother.life.nursing_until, Some(at(769, 2, 1, 0)));
}

#[test]
fn a_newborns_birth_sample_is_the_pops_food_after_the_days_step_and_the_creation_sample_stands_if_it_fails()
 {
    // CK-367 §2 and CK-458 r13 §5.5: the child's age-0 sample is the food part after the birth day's step, recorded once.
    let (rules, economy) = start();
    let pop = the_pop(economy);
    // Begin with a prior food reading distinct from what the shipped economy will produce on the birth day.
    let mut hungry = crate::testing::private_economy_clone(economy);
    {
        let place = hungry
            .places
            .iter_mut()
            .find(|p| p.id == pop.place)
            .unwrap();
        let state = &mut place.pops[pop.slot as usize];
        state.consumption.necessities_pm = 800;
        state.consumption.necessities_centi = 0;
        state.consumption.food_part_pm = 800;
        state.consumption.sustainability = Some(0);
    }
    let food_part = |game: &Game| pop_of(&game.state().economy, &pop).consumption.food_part_pm;
    let pregnant = || {
        let mut mother = character(1, at(743, 6, 1, 0), &pop, Sex::Female);
        mother.spouses = vec![2];
        mother.life.pregnant_by = Some(2);
        mother.life.due = Some(at(768, 2, 1, 0));
        "irish".clone_into(&mut mother.life.pool);
        let mut father = character(2, at(738, 6, 1, 0), &pop, Sex::Male);
        father.spouses = vec![1];
        "irish".clone_into(&mut father.life.pool);
        vec![mother, father]
    };
    let mut game = Game::with_economy(
        rules.clone(),
        hungry.clone(),
        pregnant(),
        at(768, 2, 1, 0),
        "birth-sample",
    );
    let day_before = food_part(&game);
    assert!(game.through(noon(768, 2, 1)).is_empty());
    let birth_day = food_part(&game);
    assert_ne!(day_before, birth_day, "the step changes the pop's food");
    let child = game.state().characters.get(3).expect("the child");
    assert_eq!(
        (
            child.life.food_count,
            child.life.food_sum,
            child.life.food_age
        ),
        (1, u64::from(birth_day), 0),
        "one sample, the birth day's value and not the day before's"
    );
    // The step fails on the 1st: the delivery stands with the sample taken at creation, one sample of the value it saw.
    let mut broken = rules.clone();
    broken.weight.relaxation_days = 0;
    let mut failing = Game::with_economy(
        rules.clone(),
        hungry,
        pregnant(),
        at(768, 2, 1, 0),
        "birth-sample-failing",
    );
    let seen = food_part(&failing);
    failing.swap_rules(broken);
    assert_eq!(failing.through(noon(768, 2, 1)).len(), 1);
    let child = failing.state().characters.get(3).expect("the child");
    assert_eq!(
        (child.life.food_count, child.life.food_sum),
        (1, u64::from(seen))
    );
}

/// The shipped rules with no births from the economy, so that the month's births are the characters' alone.
fn without_births(rules: &Rules) -> Rules {
    let mut rules = rules.clone();
    for rate in rules.birth_rules.base_pm_year.values_mut() {
        *rate = 0;
    }
    rules
}

/// The shipped rules with a fatal event on every birthday of a character of 15 or more.
fn with_fatal_birthdays(rules: &Rules) -> Rules {
    let mut rules = rules.clone();
    let pop_types: Vec<&str> = rules.pop_types.iter().map(|p| p.id.as_str()).collect();
    rules.events = ck_economy::EventRules::parse(
        "character-events.toml",
        r#"
[[event]]
id = "fatal"
trigger = "yearly"
chance = 1
effects = [{ die = "fever" }]
text = "{name} died of a fever."
"#,
        "attributes-skills.toml",
        &std::fs::read_to_string(assets().join("game/events/attributes-skills.toml")).unwrap(),
        &ck_economy::events::Registry {
            peoples: &rules.peoples,
            genetics: &rules.genetics,
            pop_types: &pop_types,
        },
    )
    .unwrap();
    rules
}

#[test]
fn a_fatal_event_in_phase_c_of_the_1st_and_the_next_months_step_count_it_once() {
    let (rules, economy) = start();
    let rules = with_fatal_birthdays(rules);
    let pop = the_pop(economy);
    let before = heads(economy, &pop);
    // 30 on 768-2-1: the birthday pass, after the economy's step, kills it.
    let doomed = character(1, at(738, 2, 1, 0), &pop, Sex::Male);
    let mut game = Game::with_economy(
        rules,
        one_place(economy, &pop),
        vec![doomed],
        at(768, 1, 31, 0),
        "phase-c",
    );
    assert!(game.through(noon(768, 2, 1)).is_empty());
    assert!(game.state().characters.get(1).is_none());
    assert_eq!(
        game.archived(1).unwrap().life.death_cause.as_deref(),
        Some("fever")
    );
    let february = pop_of(&game.state().economy, &pop);
    assert_eq!(february.pending_deaths, 0);
    assert_eq!(february.demography.current.deaths["fever"].men, 1);
    let after = heads(&game.state().economy, &pop);
    assert!(after.0 + after.1 < before.0 + before.1);
    // The next month keeps that death in the February bucket.
    assert!(game.through(noon(768, 3, 1)).is_empty());
    let march = pop_of(&game.state().economy, &pop);
    assert_eq!(march.pending_deaths, 0);
    assert_eq!(march.demography.months[0].deaths["fever"].men, 1);
}

#[test]
fn ck490_unwritable_archive_refuses_a_birthday_death_but_the_daily_step_and_next_pass_run() {
    use std::os::unix::fs::PermissionsExt;

    let (rules, economy) = start();
    let rules = with_fatal_birthdays(rules);
    let pop = the_pop(economy);
    let first = character(1, at(738, 2, 1, 0), &pop, Sex::Male);
    let second = character(2, at(738, 2, 2, 0), &pop, Sex::Male);
    let mut game = Game::new(rules, vec![first, second], at(768, 1, 31, 0), "ck490-down");
    assert!(game.through(noon(768, 1, 31)).is_empty());
    let path = game.directory.join("ARCH");
    let before = std::fs::metadata(&path).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o444)).unwrap();
    let failures = game.through(noon(768, 2, 1));
    assert!(!failures.is_empty(), "the refused death reports its error");
    assert!(
        game.state().characters.get(1).is_some(),
        "the death was refused"
    );
    assert!(
        pop_of(&game.state().economy, &pop).counters.closed,
        "the monthly economy step ran"
    );
    assert_eq!(std::fs::metadata(&path).unwrap().len(), before.len());
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
    assert!(game.through(noon(768, 2, 2)).is_empty());
    assert!(game.state().characters.get(2).is_none());
    assert_eq!(
        game.archived(2).unwrap().life.death_cause.as_deref(),
        Some("fever")
    );
}

#[test]
fn a_named_death_survives_a_failed_step_without_a_debit() {
    let (rules, economy) = start();
    let pop = the_pop(economy);
    let mut broken = rules.clone();
    broken.food_energy.target_min_days = 0;
    let old = character(1, at(663, 2, 1, 0), &pop, Sex::Male);
    let mut game = Game::with_economy(
        rules.clone(),
        one_place(economy, &pop),
        vec![old],
        at(768, 1, 31, 0),
        "debit",
    );
    assert!(game.through(noon(768, 1, 31)).is_empty());
    while game.simulation.time() < at(768, 2, 1, 0) {
        assert!(game.simulation.step().unwrap().is_empty());
    }
    game.named_hour(rules, at(768, 2, 1, 0));
    while game.simulation.time() < at(768, 2, 1, 12) {
        assert!(game.simulation.step().unwrap().is_empty());
    }
    let before_failed_noon = game.state().clone();
    game.swap_rules(broken);
    assert_eq!(game.through(noon(768, 2, 1)).len(), 1);
    let february = pop_of(&game.state().economy, &pop);
    assert_eq!(february.pending_deaths, 0);
    assert_eq!(february.demography.current.deaths["age"].men, 1);
    // Replay the repaired noon from its valid pre-noon state, including the already
    // committed named death. Continuing after a missed noon and supper is invalid.
    game.simulation = Game::simulate(
        rules.clone(),
        &game.handle,
        before_failed_noon,
        at(768, 2, 1, 12),
    );
    assert!(game.through(noon(768, 3, 1)).is_empty());
    let march = pop_of(&game.state().economy, &pop);
    assert_eq!(march.demography.months[0].deaths["age"].men, 1);
    assert!(game.through(noon(768, 4, 1)).is_empty());
    assert_eq!(
        pop_of(&game.state().economy, &pop).demography.months[1].deaths["age"].men,
        1
    );
}
