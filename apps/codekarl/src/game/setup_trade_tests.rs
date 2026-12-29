//! CK-478 rules 3, 5 and 6 over the game's real opening, hourly system and load paths: one store, owned by the game, that the opening
//! works and the hours read, and that a load builds anew from its saved stretches before any hour runs.
//!
//! The cases run the real `open_trade` and `register_trade_hourly` in a real `Simulation` with looks on, over the shipped network and
//! the seven places of the look trace (they work the routes of every place, so they take long), and read what the routes did
//! from the tally the game's routes keep (never from timing).

use std::{collections::BTreeMap, sync::Arc};

use ck_sim::{Scheduler, Simulation};

use super::super::trade_ways::{Reach, SearchWatch, TradeNetwork, TradeRoutes};
use super::{GameState, Level, Rules, apply, open_trade, register_trade_hourly};

fn root() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The shipped network and the economy of the looks over it: a peasant's hand cart, looks every seven hours, the limits the look trace's
/// fixture was recorded with.
fn world() -> (Arc<TradeNetwork>, ck_map::Scenario, Rules) {
    let scenario = ck_map::load_scenario(root().join("assets/scenarios/ireland-768")).unwrap();
    let travel = std::fs::read_to_string(root().join("assets/game/travel.toml")).unwrap();
    let mut rules = ck_economy::fixtures::rules_with(&["hand_cart"]);
    rules.expedition.looks = true;
    rules.expedition.look_hours = 7;
    for (kind, limit) in [
        ("peasant", 168),
        ("labourer", 168),
        ("clergy", 720),
        ("noble", 720),
    ] {
        rules.expedition.limit_hours.insert(kind.to_owned(), limit);
    }
    let travel = ck_sim::travel::TravelRules::parse(&travel).unwrap();
    let reach = Reach::of(&travel, &rules);
    let network = Arc::new(TradeNetwork {
        scenario: scenario.clone(),
        rules: travel,
        neighbours: super::trade_neighbours(&scenario, 2_000),
        radius_m: 2000,
        reach,
    });
    (network, scenario, rules)
}

fn economy(rules: &Rules) -> ck_economy::EconomyState {
    ck_economy::fixtures::world(vec![
        ck_economy::fixtures::home_place(rules, "armagh", 1400, 4000),
        ck_economy::fixtures::dest_place(rules, "clogher", 8000, 1500),
        ck_economy::fixtures::dest_place(rules, "clones", 3000, 1500),
        ck_economy::fixtures::home_place(rules, "dromore", 1200, 2500),
        ck_economy::fixtures::dest_place(rules, "dunleer", 1000, 500),
        ck_economy::fixtures::dest_place(rules, "dromiskin", 5000, 1200),
        ck_economy::fixtures::dest_place(rules, "connor", 2000, 900),
    ])
}

fn start() -> ck_sim::GameTime {
    ck_sim::GameTime::from_date(ck_sim::Date {
        year: 768,
        month: 3,
        day: 10,
        hour: 6,
    })
    .unwrap()
}

/// A simulation over `state` at `time` with the game's own hourly trade system reading `routes`.
fn simulation(
    rules: &Arc<Rules>,
    routes: &Arc<TradeRoutes>,
    time: ck_sim::GameTime,
    state: GameState,
) -> Simulation<GameState, super::GameCommand> {
    let mut scheduler = Scheduler::<GameState>::new();
    register_trade_hourly(
        &mut scheduler,
        Arc::clone(rules),
        Some(Arc::clone(routes)),
        BTreeMap::new(),
        BTreeMap::new(),
        &None,
    );
    Simulation::new(time, 7, state, scheduler, apply)
}

fn digest(state: &GameState) -> u64 {
    format!("{:?}", state.economy)
        .bytes()
        .fold(0xcbf2_9ce4_8422_2325, |digest, byte| {
            (digest ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
        })
}

fn counts(watch: &SearchWatch) -> crate::game::trade_ways::SearchCounts {
    watch.lock().unwrap().clone()
}

#[test]
fn the_opening_works_the_game_s_routes_and_the_hours_read_them_without_working_them_again() {
    let (network, scenario, rules) = world();
    let watch = SearchWatch::default();
    let routes = TradeRoutes::watched(Arc::clone(&network), Arc::clone(&watch));
    let mut economy = economy(&rules);
    let handoff = ck_economy::fixtures::no_imports(&rules, &mut economy);
    open_trade(
        Some(&rules),
        Some(&routes),
        &scenario,
        &mut economy,
        Some(&handoff),
        &BTreeMap::new(),
        start(),
        42,
        &mut |_: Level, _: String| {},
    )
    .unwrap();
    let opened = counts(&watch);
    assert_eq!(
        opened.prepares, 1,
        "the opening worked every place's routes once"
    );
    assert!(opened.forward > 0 && opened.reverse > 0);
    // The hourly system of the same game reads the same routes: the stretches are the new game's, so nothing is worked again.
    let stretches = crate::game::stretch::starting(scenario.network.as_ref());
    let state = GameState {
        economy,
        stretches,
        ..GameState::default()
    };
    let rules = Arc::new(rules);
    let mut play = simulation(&rules, &routes, start(), state);
    for _ in 0..48 {
        crate::testing::assert_step_succeeds(&mut play);
    }
    let played = counts(&watch);
    assert_eq!(played.prepares, 1, "the hours work no route again");
    assert_eq!(
        (played.forward, played.reverse),
        (opened.forward, opened.reverse),
        "and make no search"
    );
    assert!(
        played.journeys > opened.journeys,
        "the looks of the hours read the routes the opening worked: {} ways asked after the opening, {} before",
        played.journeys,
        opened.journeys
    );
}

#[test]
fn a_load_builds_its_routes_from_the_saved_stretches_before_an_hour_runs_and_continues_the_unbroken_game()
 {
    let (network, scenario, rules) = world();
    let rules = Arc::new(rules);
    let new_game = |watch: &SearchWatch| {
        let routes = TradeRoutes::watched(Arc::clone(&network), Arc::clone(watch));
        let mut economy = economy(&rules);
        let handoff = ck_economy::fixtures::no_imports(&rules, &mut economy);
        open_trade(
            Some(&rules),
            Some(&routes),
            &scenario,
            &mut economy,
            Some(&handoff),
            &BTreeMap::new(),
            start(),
            42,
            &mut |_: Level, _: String| {},
        )
        .unwrap();
        let state = GameState {
            economy,
            stretches: crate::game::stretch::starting(scenario.network.as_ref()),
            ..GameState::default()
        };
        (routes, state)
    };
    // The unbroken game: 48 hours.
    let unbroken_watch = SearchWatch::default();
    let (unbroken_routes, state) = new_game(&unbroken_watch);
    let mut unbroken = simulation(&rules, &unbroken_routes, start(), state);
    for _ in 0..48 {
        crate::testing::assert_step_succeeds(&mut unbroken);
    }
    // The same game saved at hour 24 and loaded: its state and time are carried over, its routes are the loaded game's own, worked from
    // the stretches the save holds before the load is published, so that the first hour finds them there.
    let first_watch = SearchWatch::default();
    let (first_routes, state) = new_game(&first_watch);
    let mut first = simulation(&rules, &first_routes, start(), state);
    for _ in 0..24 {
        crate::testing::assert_step_succeeds(&mut first);
    }
    let (saved_time, saved) = (first.time(), first.state().clone());
    let loaded_watch = SearchWatch::default();
    let loaded_routes = TradeRoutes::watched(Arc::clone(&network), Arc::clone(&loaded_watch));
    assert_eq!(counts(&loaded_watch).prepares, 0, "a new store is empty");
    loaded_routes
        .stage(crate::game::travel::current_way_states(&saved.stretches))
        .unwrap();
    assert!(
        loaded_routes.install_staged(),
        "the staged routes are put in place"
    );
    let before = counts(&loaded_watch);
    assert_eq!(before.prepares, 1, "built from the saved stretches");
    assert!(before.forward > 0 && before.reverse > 0);
    let mut loaded = simulation(&rules, &loaded_routes, saved_time, saved);
    for _ in 0..24 {
        crate::testing::assert_step_succeeds(&mut loaded);
    }
    assert_eq!(
        digest(loaded.state()),
        digest(unbroken.state()),
        "a game saved and loaded goes on as the unbroken game does"
    );
    let after = counts(&loaded_watch);
    assert_eq!(after.prepares, 1, "no hour worked the routes again");
    assert_eq!(
        (after.forward, after.reverse),
        (before.forward, before.reverse)
    );
    assert!(
        after.journeys > before.journeys,
        "a later look read the rebuilt routes: {} ways asked after the load, {} at it",
        after.journeys,
        before.journeys
    );
}

// ---- review 2: a loaded game's routes are staged and installed when the load commits ----

use std::time::Duration;

use super::super::controls::Control;
use super::super::core::{Message, Outputs};
use super::{GameConfig, Prepared, Request, prepare, test_core_running};

/// A real game on the map crate's fixture network (stretches, a landing, places) with the routes of that network given to it as its own: the
/// shipped travel rules over the fixture's places. Looks are off in the shipped economy rules, but the load's validation stages the routes
/// of a game that has them whatever the rules say, which is the path under test.
fn fixture_game(dir: &std::path::Path) -> (GameConfig, Prepared, Arc<TradeRoutes>, SearchWatch) {
    let game = GameConfig {
        scenario: root().join("crates/map/tests/network/scenarios/fixture"),
        saves: dir.join("saves"),
        events_fixture: None,
    };
    let mut prepared = prepare(
        &Request {
            game: &game,
            vms: &[],
            load: None,
            seed: Some(42),
        },
        || Ok(42),
        &mut |_, _| {},
    )
    .unwrap();
    let scenario = ck_map::load_scenario(&game.scenario).unwrap();
    let travel = std::fs::read_to_string(root().join("assets/game/travel.toml")).unwrap();
    let travel = ck_sim::travel::TravelRules::parse(&travel).unwrap();
    // The fixture game has no economy rules to work a distance out from (looks are off in it): a distance that holds every place of the fixture.
    let reach = Reach::fixed(travel.top_speed_mh(1300, 1000), 2000, Some(250_000));
    let network = Arc::new(TradeNetwork {
        neighbours: super::trade_neighbours(&scenario, 2_000),
        scenario,
        rules: travel,
        radius_m: 2000,
        reach,
    });
    let watch = SearchWatch::default();
    let routes = TradeRoutes::watched(network, Arc::clone(&watch));
    routes
        .lock()
        .begin(crate::game::travel::current_way_states(
            &prepared.simulation.state().stretches,
        ))
        .unwrap();
    prepared.trade_routes = Some(Arc::clone(&routes));
    (game, prepared, routes, watch)
}

/// The stretches of a game with every road worn one level, so that its routes are not those of the starting stretches.
fn worn(
    stretches: &BTreeMap<u64, crate::game::stretch::StretchState>,
) -> BTreeMap<u64, ck_sim::travel::WayState> {
    let mut states = crate::game::travel::current_way_states(stretches);
    for way in states.values_mut() {
        way.condition = way.condition.saturating_sub(7);
    }
    states
}

/// What the running routes hold, for a comparison before and after a load: the stretches' states they are worked for, the searches and trims
/// they hold and the temporary routes their callers keep.
fn held(routes: &TradeRoutes) -> (Vec<(u64, u32)>, usize, usize, usize) {
    let ways = routes.lock();
    (
        ways.way_states()
            .iter()
            .map(|(id, state)| (*id, u32::from(state.condition)))
            .collect(),
        ways.store().searches(),
        ways.store().trims(),
        ways.store().temporaries(),
    )
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "One real game: saved, worn, refused after staging, then loaded, read back at each step."
)]
fn a_real_in_play_load_installs_its_saved_routes_when_it_commits_and_a_refused_load_leaves_the_running_routes_as_they_were()
 {
    let dir = crate::testing::Dir::new();
    let (game, mut prepared, routes, watch) = fixture_game(&dir.0);
    // The game's economy rules, so that the load's validation checks the trade state after it has staged the routes.
    prepared.economy_rules = Some(Arc::new(ck_economy::fixtures::rules_with(&[])));
    let mut initial = prepared.simulation.state().clone();
    let time = prepared.simulation.time();
    ck_economy::initialize_supper(
        prepared.economy_rules.as_deref().unwrap(),
        &mut initial.economy,
        time.hours(),
    )
    .unwrap();
    prepared.simulation = Simulation::new(time, 42, initial, Scheduler::new(), apply);

    let saved_states =
        crate::game::travel::current_way_states(&prepared.simulation.state().stretches);
    let wear = worn(&prepared.simulation.state().stretches);
    let log = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    let logged = Arc::clone(&log);
    let (playing_state, playing_time, playing_meta) = (
        prepared.simulation.state().clone(),
        prepared.simulation.time(),
        prepared.identity.meta(42),
    );
    let mut playing = test_core_running(
        prepared,
        game.saves.clone(),
        Outputs {
            log: Box::new(move |_, message| logged.lock().unwrap().push(message)),
            publish: Box::new(|_| {}),
            fail: Box::new(|message| panic!("{message}")),
        },
    );
    playing.dispatch(Message::Control(Control::Quicksave), Duration::ZERO);
    let path = super::super::saves::quicksave_path(&game.saves);
    let saved = std::fs::read(&path).unwrap();
    // The running game's roads wear and a caller of its routes keeps a temporary route.
    {
        let mut ways = routes.lock();
        ways.begin(wear.clone()).unwrap();
        let party = ck_economy::Party {
            profile: "cart".to_owned(),
            boat_only: false,
        };
        let places: Vec<String> = ways.places().iter().map(|(name, _)| name.clone()).collect();
        let (from, to) = (places[0].clone(), places[1].clone());
        ways.temporary_route(&from, &to, &party, ck_economy::Modes::LAND)
            .unwrap()
            .expect("a temporary route between two places");
    }
    let running = held(&routes);
    assert_eq!(
        running.0.len(),
        wear.len(),
        "the running routes are the worn roads'"
    );
    assert_eq!(running.3, 1, "and a caller holds a temporary route");
    // A load the later validation refuses (a trade counter that cannot issue another number), after the state's stretches have passed and its
    // routes have been staged. The routes of its
    // stretches were worked beside the running ones before that, and the running ones are what they were.
    let mut damaged = Vec::new();
    {
        let mut state = playing_state.clone();
        state.economy.trade.vehicles = u64::MAX;
        Simulation::new(
            playing_time,
            42,
            state,
            Scheduler::<GameState>::new(),
            apply,
        )
        .save(playing_meta.clone())
        .write_with_sections(
            &mut damaged,
            &mut [
                (*b"ARCH", 0, &mut std::io::empty()),
                (*b"LOGS", 0, &mut std::io::empty()),
            ],
        )
        .unwrap();
    }
    std::fs::write(&path, &damaged).unwrap();
    let prepared_before = watch.lock().unwrap().prepares;
    playing.dispatch(Message::Control(Control::Quickload), Duration::ZERO);
    assert!(
        watch.lock().unwrap().prepares > prepared_before,
        "the routes of the refused save's stretches were worked (staged) before the refusal"
    );
    assert!(
        log.lock()
            .unwrap()
            .iter()
            .any(|line| line.starts_with("quickload refused: ")),
        "the load was refused: {:?}",
        log.lock().unwrap()
    );
    assert_eq!(
        held(&routes),
        running,
        "a refused load leaves the running routes as they were"
    );
    // The real save loads: its routes are worked from the stretches it holds, put in place with the game, and the outgoing game's temporary
    // route is gone with it.
    std::fs::write(&path, &saved).unwrap();
    playing.dispatch(Message::Control(Control::Quickload), Duration::ZERO);
    let (states, searches, _, temporaries) = held(&routes);
    assert_eq!(
        states,
        saved_states
            .iter()
            .map(|(id, state)| (*id, u32::from(state.condition)))
            .collect::<Vec<_>>(),
        "the loaded game's routes are those of its saved stretches"
    );
    assert!(searches > 0, "worked before an hour runs");
    assert_eq!(
        temporaries, 0,
        "the outgoing game's temporary routes are gone"
    );
}

/// Turns the shipped rules' trade on for the games this test thread starts (the application's tests run with it off, see `load_rules`), and
/// back off when the test ends, however it ends.
struct LooksOn;

impl LooksOn {
    fn new() -> Self {
        crate::game::economy::TRADE_LOOKS.with(|flag| flag.set(true));
        Self
    }
}

impl Drop for LooksOn {
    fn drop(&mut self) {
        crate::game::economy::TRADE_LOOKS.with(|flag| flag.set(false));
    }
}

/// The shipped assets the game reads, copied under `into/assets` with economy looks enabled: the
/// rules, the map and Ireland's scenario.
fn assets_with_looks(into: &std::path::Path) -> GameConfig {
    fn copy(from: &std::path::Path, to: &std::path::Path) {
        std::fs::create_dir_all(to).unwrap();
        for entry in std::fs::read_dir(from).unwrap() {
            let entry = entry.unwrap();
            let target = to.join(entry.file_name());
            if entry.file_type().unwrap().is_dir() {
                copy(&entry.path(), &target);
            } else {
                std::fs::copy(entry.path(), target).unwrap();
            }
        }
    }
    let assets = into.join("assets");
    for part in ["game", "map", "scenarios/ireland-768"] {
        copy(&root().join("assets").join(part), &assets.join(part));
    }
    let economy = assets.join("game/economy.toml");
    let text = std::fs::read_to_string(&economy).unwrap();
    assert!(
        text.contains("looks = true"),
        "the shipped game has looks enabled"
    );
    GameConfig {
        scenario: assets.join("scenarios/ireland-768"),
        saves: into.join("saves"),
        events_fixture: None,
    }
}

/// CK-478 rules 5 and 6 through the real start from a save, with looks on: a game started from a save is given routes worked from the stretches
/// the save holds before it is built, which are not the starting stretches' when the roads have worn; the game that wrote the save keeps
/// its own routes.
#[test]
fn a_game_started_from_a_save_holds_the_routes_of_its_saved_stretches_before_an_hour_runs() {
    let dir = crate::testing::Dir::new();
    let _looks = LooksOn::new();
    let game = assets_with_looks(&dir.0);
    let prepare_game = |load: Option<&std::path::Path>| {
        prepare(
            &Request {
                game: &game,
                vms: &[],
                load,
                seed: Some(42),
            },
            || Ok(42),
            &mut |_, _| {},
        )
        .unwrap()
    };
    crate::testing::seed_shared_prepared(&game, (768, 10, 9, 0));
    let started = prepare_game(None);
    let first = started
        .trade_routes
        .clone()
        .expect("looks are on: the game has routes");
    let starting = held(&first);
    assert!(
        starting.1 > 0,
        "the opening worked the routes of the new game"
    );
    // Wear the roads of the game that will write the save, and save it.
    let mut worn_state = started.simulation.state().clone();
    for stretch in worn_state.stretches.values_mut() {
        stretch.condition = stretch.condition.saturating_sub(11);
    }
    let (time, meta) = (started.simulation.time(), started.identity.meta(42));
    let mut bytes = Vec::new();
    Simulation::new(
        time,
        42,
        worn_state.clone(),
        Scheduler::<GameState>::new(),
        apply,
    )
    .save(meta)
    .write_with_sections(
        &mut bytes,
        &mut [
            (*b"ARCH", 0, &mut std::io::empty()),
            (*b"LOGS", 0, &mut std::io::empty()),
        ],
    )
    .unwrap();
    let path = super::super::saves::quicksave_path(&game.saves);
    std::fs::create_dir_all(&game.saves).unwrap();
    std::fs::write(&path, bytes).unwrap();
    let loaded = prepare_game(Some(&path));
    let routes = loaded
        .trade_routes
        .clone()
        .expect("the loaded game has routes");
    assert!(
        !Arc::ptr_eq(&routes, &first),
        "the loaded game's routes are its own"
    );
    let (states, searches, _, temporaries) = held(&routes);
    assert_eq!(
        states,
        crate::game::travel::current_way_states(&worn_state.stretches)
            .iter()
            .map(|(id, state)| (*id, u32::from(state.condition)))
            .collect::<Vec<_>>(),
        "worked from the stretches the save holds, before any hour"
    );
    assert!(searches > 0 && temporaries == 0);
    assert_eq!(
        held(&first),
        starting,
        "the routes of the game that wrote the save are as they were"
    );
}

#[test]
fn non_trade_opening_finalizes_cold_with_the_first_day_map() {
    let dir = crate::testing::Dir::new();
    let directory = crate::game::tests::small_opening_scenario(&dir);
    let assets = directory.parent().unwrap().parent().unwrap();
    let scenario = ck_map::load_scenario(&directory).unwrap();
    let (mut rules, scenario_data, starts) =
        crate::game::economy::starting_economy_inputs(assets, &directory, &scenario)
            .unwrap()
            .unwrap();
    let date = ck_sim::Date {
        year: scenario.start.year,
        month: scenario.start.month,
        day: scenario.start.day,
        hour: scenario.start.hour,
    };
    let weather = super::WeatherData::load(assets, &scenario).unwrap();
    let climate = weather
        .normal_fuel_climate(date, rules.fuel_heat_base_tenths)
        .unwrap();
    let (mut base, _, handoff) =
        ck_economy::starting_state_for_opening(&rules, &scenario_data, &starts, date, 42, &climate)
            .unwrap();
    let peat = ck_economy::fixtures::good(&rules, "peat");
    let hours = BTreeMap::from([(base.places[0].id.clone(), 100)]);
    let pop = &mut base.places[0].pops[0];
    let kind = rules
        .pop_types
        .iter()
        .find(|kind| kind.id == pop.kind)
        .unwrap();
    let heads = u128::from(pop.workers + pop.dependents);
    let need = heads * u128::from(kind.fuel_need_milli_day)
        + heads * u128::from(kind.fuel_heat_micro_per_degree_day) * 100 / 240_000;
    for (good, definition) in rules.goods.iter().enumerate() {
        if definition.category_supplied("fuel", 1) > 0 {
            ck_economy::fixtures::clear_fixture_pop_good(pop, good);
        }
    }
    pop.consumption.hearth_milli = 0;
    pop.stock[peat] =
        u64::try_from(need / (2 * rules.goods[peat].category_supplied("fuel", 1))).unwrap();
    let time = ck_sim::GameTime::from_date(date).unwrap();
    for looks in [false, true] {
        rules.expedition.looks = looks;
        let mut expected = base.clone();
        ck_economy::finalize_opening_cold(&rules, &mut expected, Some(&hours)).unwrap();
        ck_economy::place_hour::opening(&rules, &mut expected, date.hour).unwrap();
        let mut actual = base.clone();
        open_trade(
            Some(&rules),
            None,
            &scenario,
            &mut actual,
            Some(&handoff),
            &hours,
            time,
            42,
            &mut |_, _| {},
        )
        .unwrap();
        assert_eq!(actual, expected);
        for (after, before) in actual.places.iter().zip(&base.places) {
            for (after, before) in after.pops.iter().zip(&before.pops) {
                assert_eq!(after.stock, before.stock);
            }
            for (after, before) in after.buildings.iter().zip(&before.buildings) {
                assert_eq!(after.stock, before.stock);
            }
        }
        let cover = actual.places[0].pops[0].cold_state.cover_pm;
        assert!(cover > 0 && cover < 1000);
        assert_ne!(cover, base.places[0].pops[0].cold_state.cover_pm);
    }
}
