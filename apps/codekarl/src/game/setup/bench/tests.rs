use std::{
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
    time::Duration,
};

use ck_economy::{
    Delays, Hours, Job, JobKind, Leg, Mode, Plan, Vehicle, food_expedition::FoodRoster,
    run_trade_hour,
};
use ck_sim::{Cadence, Canonical, Scheduler, Simulation};
use serde_json::Value;

use super::*;
use crate::{
    game::{
        apply, controls::Control, core::Message, economy::TRADE_LOOKS, setup::test_core_running,
        slot::MapLayer, tests::small_opening_scenario,
    },
    sim_bench::{self, Cost, Counter, Options},
    testing::Dir,
};

/// Counts its own readings, and fails at one of them if told to.
#[derive(Default)]
struct Readings {
    read: AtomicU64,
    fails_at: Option<u64>,
}

impl Counter for Readings {
    fn read(&self) -> Result<Cost, String> {
        let read = self.read.fetch_add(1, Ordering::SeqCst);
        if self.fails_at == Some(read) {
            return Err("the counter is broken".to_owned());
        }
        Ok(Cost {
            instructions: read,
            cycles: read,
            cpu_ns: read,
            wall_ns: read,
        })
    }
}

fn options(dir: &Dir, scenario: PathBuf, days: u64, threads: usize) -> Options {
    Options {
        scenario,
        seed: 42,
        days,
        threads,
        out: dir.0.join("result.json"),
    }
}

/// A new game with the shipped rules' trader looks on, which a test build has off on every thread that does not ask for them.
fn with_looks(options: &Options, scratch: &Path, phases: &Phases) -> Result<Prepared, String> {
    TRADE_LOOKS.with(|flag| flag.set(true));
    new_game(&options.scenario, options.seed, scratch, phases)
}

fn measured(options: &Options, counter: Arc<dyn Counter>) -> Value {
    sim_bench::run(options, counter, |hours, scratch, phases| {
        Game::over(with_looks(options, scratch, &phases)?, hours, phases)
    })
    .unwrap();
    serde_json::from_str(&std::fs::read_to_string(&options.out).unwrap()).unwrap()
}

/// The small scenario measured for some days from another day of its year.
fn measured_from(day: &str, days: u64) -> Value {
    let dir = Dir::new();
    let scenario = small_opening_scenario(&dir);
    let file = scenario.join("scenario.toml");
    let text = std::fs::read_to_string(&file).unwrap();
    let moved = text.replacen("month = 10, day = 9", day, 1);
    assert_ne!(moved, text);
    std::fs::write(file, moved).unwrap();
    measured(
        &options(&dir, scenario, days, 1),
        Arc::new(Readings::default()),
    )
}

/// The sum of a count over a list of costs.
fn sum(rows: &Value, count: &str) -> u64 {
    rows.as_array()
        .unwrap()
        .iter()
        .map(|row| row[count].as_u64().unwrap())
        .sum()
}

#[test]
fn a_day_is_measured_and_written_with_its_monthly_figures_unavailable() {
    let dir = Dir::new();
    let options = options(&dir, small_opening_scenario(&dir), 1, 1);
    let result = measured(&options, sim_bench::process_counter().unwrap());
    assert_eq!(result["options"]["seed"], 42);
    assert_eq!(result["options"]["days"], 1);
    assert_eq!(result["build_profile"], env!("CK_BUILD_PROFILE"));
    assert_eq!(result["start"], "0768-10-09 00:00");
    assert_eq!(result["active_places"], 4);
    assert_eq!(result["ticks"], 24);
    assert_eq!(result["days"][0]["date"], "0768-10-09");
    assert_eq!(result["first_of_month_days"]["days"], 0);
    let calls = |name: &str| {
        result["phases"]
            .as_array()
            .unwrap()
            .iter()
            .find(|phase| phase["name"] == name)
            .unwrap()["calls"]
            .as_u64()
            .unwrap()
    };
    for hourly in [
        "weather",
        "named_hour",
        "place_hour",
        "trade_hour",
        "trader_looks",
        "hourly_snapshot",
        "other",
    ] {
        // The weather has two parts: its own system and the hour's temperatures.
        let expected = if hourly == "weather" { 48 } else { 24 };
        assert_eq!(calls(hourly), expected, "{hourly}");
    }
    for daily in [
        "midnight_ageing",
        "noon_economy",
        "noon_characters",
        "noon_view",
        "supper_economy",
        "supper_characters",
        "supper_view",
    ] {
        assert_eq!(calls(daily), 1, "{daily}");
    }
    for count in ["instructions", "cycles", "cpu_ns", "wall_ns"] {
        let total = result["total"][count].as_u64().unwrap();
        assert!(total > 0, "{count}");
        assert_eq!(sum(&result["phases"], count), total, "{count}");
        assert_eq!(sum(&result["days"], count), total, "{count}");
        assert_eq!(result["per_place_per_day"][count], total / 4, "{count}");
    }
    let figures = &result["figures"];
    assert_eq!(figures["last_closed_month"], "unavailable");
    let kinds = figures["population"]["by_kind"].as_object().unwrap();
    let people = figures["population"]["total"].as_u64().unwrap();
    assert!(people > 0);
    assert_eq!(
        kinds.values().map(|n| n.as_u64().unwrap()).sum::<u64>(),
        people
    );
    // The next run does not replace the record this one made.
    let kept = std::fs::read(&options.out).unwrap();
    let refused = sim_bench::run(&options, Arc::new(Readings::default()), |_, _, _| {
        panic!("nothing is prepared")
    })
    .unwrap_err();
    assert!(refused.contains("already exists"), "{refused}");
    assert_eq!(std::fs::read(&options.out).unwrap(), kept);
}

#[test]
fn two_threads_prepare_and_run_the_game_and_only_its_times_are_given() {
    let dir = Dir::new();
    let options = options(&dir, small_opening_scenario(&dir), 1, 2);
    let result = measured(&options, sim_bench::process_counter().unwrap());
    assert_eq!(result["preparing_threads"], 2);
    assert_eq!(result["running_threads"], 2);
    assert!(result.get("phases").is_none());
    assert!(result["first_of_month_days"].get("phases").is_none());
    for cost in [&result["total"], &result["days"][0]] {
        assert!(cost["cpu_ns"].as_u64().unwrap() > 0);
        assert!(cost["wall_ns"].as_u64().unwrap() > 0);
        assert!(cost.get("instructions").is_none());
        assert!(cost.get("cycles").is_none());
    }
}

#[test]
fn the_first_of_a_month_builds_the_view_once_more_as_a_game_with_a_history_does() {
    let result = measured_from("month = 11, day = 1", 1);
    assert_eq!(result["start"], "0768-11-01 00:00");
    assert_eq!(result["first_of_month_days"]["days"], 1);
    let phases = result["first_of_month_days"]["phases"].as_array().unwrap();
    let month = phases.iter().find(|p| p["name"] == "month_view").unwrap();
    assert_eq!(month["calls"], 1);
    // That noon also closes the counters, but of an October the run did not play.
    assert_eq!(result["figures"]["last_closed_month"], "unavailable");
}

#[test]
fn a_month_the_run_played_is_named_and_given_once_it_has_closed() {
    let result = measured_from("month = 11, day = 30", 2);
    let closed = &result["figures"]["last_closed_month"];
    assert_eq!(closed["month"], "0768-11");
    let used = closed["goods_used"].as_object().unwrap();
    assert!(used.values().any(|units| units.as_u64().unwrap() > 0));

    let date = |year, month, day| Date {
        year,
        month,
        day,
        hour: 0,
    };
    for (start, last, expected) in [
        (date(768, 11, 1), date(768, 11, 30), None),
        (date(768, 11, 1), date(768, 12, 1), Some((768, 11))),
        (date(768, 10, 9), date(768, 11, 1), Some((768, 10))),
        (date(768, 12, 1), date(769, 1, 1), Some((768, 12))),
        (date(769, 1, 1), date(769, 1, 1), None),
        (date(1, 1, 1), date(1, 1, 31), None),
    ] {
        assert_eq!(closed_month(start, last), expected, "{start:?} {last:?}");
    }
}

/// A trip of nine hours each way with one animal of `species` and an ox-cart, by two people of the pop.
fn trip(rules: &Rules, pop: usize, destination: usize, species: &str, cart: u64) -> Plan {
    let good = |id: &str| rules.goods.iter().position(|good| good.id == id).unwrap();
    let leg = Leg {
        tide: None,
        mode: Mode::Land,
        terms: Vec::new(),
        fixed: Hours::from(9_u128),
        delays: Delays::Along,
        key: [0; 4],
        along: Vec::new(),
        path: Vec::new(),
    };
    let mut plan = Plan {
        market_days: 1,
        back_load: None,
        planning_food: FoodRoster::default(),
        planned_food_kcal: 0,
        destination: u32::try_from(destination).unwrap(),
        out: vec![leg.clone()],
        back: vec![leg],
        vehicles: vec![cart],
        people: vec![(u32::try_from(pop).unwrap(), 2)],
        cargo: vec![0; rules.goods.len()],
        wanted: vec![0; rules.goods.len()],
        supplies: vec![0; rules.goods.len()],
        arrival: None,
    };
    plan.cargo[good(species)] = 1;
    plan.supplies[good("oats")] = 8;
    plan
}

/// The economy before and after the order of a trip that takes an animal out of a herd into its job, the trip's place and the
/// animal's species: by the first pop that owns a herd with one to spare, which is given a cart and food for it.
fn ordered_trip(
    rules: &Rules,
    mut start: EconomyState,
    now: GameTime,
) -> (EconomyState, EconomyState, usize, usize) {
    let oats = rules.goods.iter().position(|g| g.id == "oats").unwrap();
    let ox_cart = rules
        .vehicles
        .iter()
        .position(|v| v.id == "ox_cart")
        .unwrap();
    start.trade.vehicles += 1;
    let cart = start.trade.vehicles;
    for place in 0..start.places.len() {
        for pop in 0..start.places[place].pops.len() {
            let mut before = start.clone();
            before.places[place].pops[pop].stock[oats] += 20;
            before.places[place].trade.vehicles.push(Vehicle {
                number: cart,
                kind: u32::try_from(ox_cart).unwrap(),
                pop: u32::try_from(pop).unwrap(),
                free: true,
                materials: None,
            });
            for (index, species) in rules.herd_species.iter().enumerate() {
                let mut ordered = before.clone();
                let destination = usize::from(place == 0);
                let plan = trip(rules, pop, destination, &species.animal, cart);
                let order = ordered.order_trade(rules, place, pop, plan, now.hours());
                if order.is_ok()
                    && ordered.places[place].trade.jobs.last().unwrap().animals[index] == 1
                {
                    return (before, ordered, place, index);
                }
            }
        }
    }
    panic!("no pop has an animal to spare");
}

#[test]
fn an_animal_counts_once_wherever_it_is_and_no_longer_when_slaughtered() {
    let kept = Kept::new();
    let scratch = Dir::new();
    let mut prepared = kept.prepare(&scratch.0, &None).unwrap();
    let rules = prepared.economy_rules.clone().unwrap();
    let now = prepared.simulation.time();
    let start = prepared.simulation.state().economy.clone();
    let (before, mut economy, place, index) = ordered_trip(&rules, start, now);
    let animal = rules.herd_species[index].animal.clone();
    let in_herds = |economy: &EconomyState| {
        economy
            .places
            .iter()
            .flat_map(|place| &place.buildings)
            .filter_map(|building| building.herds.get(index))
            .sum::<u64>()
    };
    let living = living_animals(&rules, &before);

    // The cart's ox is one of the living, given or built.
    let mut without = before.clone();
    without.places[place].trade.vehicles.pop();
    let mut cattle = living_animals(&rules, &without);
    *cattle.get_mut("cattle").unwrap() += 1;
    assert_eq!(cattle, living);

    // In the waiting job.
    assert_eq!(in_herds(&economy), in_herds(&before) - 1);
    assert_eq!(living_animals(&rules, &economy), living);

    // On the way, with the cart away too.
    let date = |hours| GameTime::from_hours(hours).date().unwrap();
    run_trade_hour(&rules, &mut economy, date(now.hours() + 1)).unwrap();
    let trips = &mut economy.places[place].trade.expeditions;
    let away = trips.last_mut().expect("the trip has left");
    let good = rules.goods.iter().position(|g| g.id == animal).unwrap();
    assert_eq!((away.cargo[good], away.vehicles.len()), (1, 1));
    assert_eq!(living_animals(&rules, &economy), living);

    // Bought at a market and not yet packed: held apart from the cargo.
    let away = economy.places[place].trade.expeditions.last_mut().unwrap();
    away.cargo[good] = 0;
    away.received_live[good] = 1;
    // What was planned, loaded, bought or sold so far is a record of the trip, not a holding.
    away.received[good] = 1;
    away.homeward_load[good] = 1;
    away.sold[good] = 1;
    assert_eq!(living_animals(&rules, &economy), living);

    // Every animal of the kind away from the herds, as the result's own figures give it.
    let mut all_away = economy.clone();
    let mut moved = 0;
    for building in all_away.places.iter_mut().flat_map(|p| &mut p.buildings) {
        if let Some(head) = building.herds.get_mut(index) {
            moved += std::mem::take(head);
        }
    }
    all_away.places[place]
        .trade
        .expeditions
        .last_mut()
        .unwrap()
        .cargo[good] = moved;
    assert_eq!(in_herds(&all_away), 0);
    rebuilt(&mut prepared, Scheduler::new(), |state| {
        state.economy = all_away;
    });
    let game = Game::over(prepared, 24, None).unwrap();
    assert_eq!(game.figures().unwrap().animals, living);

    // Slaughtered: the job that held it keeps its yield and the record of what it held.
    let mut origin = vec![0; rules.herd_species.len()];
    origin[index] = 1;
    let mut slaughtered = economy;
    let trade = &mut slaughtered.places[place].trade;
    trade.expeditions.last_mut().unwrap().received_live[good] = 0;
    trade.jobs.push(Job {
        number: slaughtered.trade.jobs + 1,
        pop: 0,
        made: now.hours(),
        need_goods: vec![0; rules.goods.len()],
        need_animals: origin.clone(),
        kind: JobKind::Held { origin },
        stock: vec![1; rules.goods.len()],
        animals: vec![0; rules.herd_species.len()],
        fleece: BTreeMap::new(),
        conditions: ck_economy::herd_condition::Conditions::default(),
        hands: None,
        given_up: Some(now.hours()),
    });
    let mut fewer = living;
    *fewer.get_mut(&animal).unwrap() -= 1;
    assert_eq!(living_animals(&rules, &slaughtered), fewer);
}

/// The same game with other systems and a changed state.
fn rebuilt(
    prepared: &mut Prepared,
    scheduler: Scheduler<GameState>,
    change: impl FnOnce(&mut GameState),
) {
    let mut state = prepared.simulation.state().clone();
    change(&mut state);
    prepared.simulation = Simulation::new(prepared.simulation.time(), 42, state, scheduler, apply);
}

/// The small scenario and its new game's prepared parts, worked once for all the cases of a table: each case's scratch directory gets a
/// copy, as a second new game of the same scenario would find them.
struct Kept {
    dir: Dir,
    scenario: PathBuf,
}

impl Kept {
    fn new() -> Self {
        let dir = Dir::new();
        let scenario = small_opening_scenario(&dir);
        let kept = Self { dir, scenario };
        drop(with_looks(&kept.options(1), &kept.dir.0, &None).unwrap());
        TRADE_LOOKS.with(|flag| flag.set(false));
        kept
    }

    fn options(&self, days: u64) -> Options {
        options(&self.dir, self.scenario.clone(), days, 1)
    }

    fn prepare(&self, scratch: &Path, phases: &Phases) -> Result<Prepared, String> {
        let parts = Path::new("prepared").join("opening_stocks_small");
        std::fs::create_dir_all(scratch.join(&parts)).unwrap();
        for part in ["people", "opening"] {
            let part = parts.join(part);
            std::fs::copy(self.dir.0.join(&part), scratch.join(&part)).unwrap();
        }
        with_looks(&self.options(1), scratch, phases)
    }
}

/// Runs a game that must not give a result, and says why it did not.
fn refused(
    options: &Options,
    counter: Readings,
    prepare: impl FnOnce(u64, &Path, Phases) -> Result<Game, String> + Send,
) -> String {
    let cause = sim_bench::run(options, Arc::new(counter), prepare).unwrap_err();
    assert!(!options.out.exists(), "{cause}");
    cause
}

#[test]
fn an_error_a_failure_or_an_unreadable_counter_stops_the_run_with_its_cause_and_no_result() {
    let kept = Kept::new();
    let one = kept.options(1);
    let system = refused(&one, Readings::default(), |hours, scratch, phases| {
        let mut prepared = kept.prepare(scratch, &phases)?;
        let mut scheduler = Scheduler::<GameState>::new();
        scheduler
            .register("bench.broken", Cadence::Daily { hour: 3 }, |_, _| {
                Err("the granary fell down".into())
            })
            .unwrap();
        rebuilt(&mut prepared, scheduler, |_| {});
        Game::over(prepared, hours, phases)
    });
    assert!(system.contains("the granary fell down"), "{system}");
    let terminal = refused(&one, Readings::default(), |hours, scratch, phases| {
        let mut game = Game::over(kept.prepare(scratch, &phases)?, hours, phases)?;
        game.core = game
            .core
            .with_terminal_probe(|| Some("the script is stuck".to_owned()));
        Ok(game)
    });
    assert!(terminal.contains("the script is stuck"), "{terminal}");
    let broken = Readings {
        fails_at: Some(10),
        ..Readings::default()
    };
    let counter = refused(&one, broken, |hours, scratch, phases| {
        Game::over(kept.prepare(scratch, &phases)?, hours, phases)
    });
    assert!(counter.contains("the counter is broken"), "{counter}");
}

#[test]
fn a_run_that_cannot_be_measured_is_refused_with_its_reason_and_no_result() {
    let kept = Kept::new();
    let one = kept.options(1);
    let plain = |hours, scratch: &Path, phases: Phases| {
        Game::over(kept.prepare(scratch, &phases)?, hours, phases)
    };
    for days in [4_000_000, u64::MAX] {
        let calendar = refused(&kept.options(days), Readings::default(), plain);
        assert!(calendar.contains("end of the calendar"), "{calendar}");
    }
    let places = refused(&one, Readings::default(), |hours, scratch, phases| {
        let mut prepared = kept.prepare(scratch, &phases)?;
        rebuilt(&mut prepared, Scheduler::new(), |state| {
            state.economy.places.clear();
        });
        Game::over(prepared, hours, phases)
    });
    assert!(places.contains("no active economy places"), "{places}");
    let network = refused(&one, Readings::default(), |hours, scratch, phases| {
        let mut prepared = kept.prepare(scratch, &phases)?;
        prepared.trade_routes = None;
        Game::over(prepared, hours, phases)
    });
    assert!(network.contains("no travel network"), "{network}");
    // The command's own preparation, on a thread that has not asked for looks.
    let looks = refused(&one, Readings::default(), |hours, scratch, phases| {
        Game::prepare(&one.scenario, one.seed, hours, scratch, phases)
    });
    assert!(looks.contains("trader looks off"), "{looks}");

    let file = kept.scenario.join("scenario.toml");
    let text = std::fs::read_to_string(&file).unwrap();
    let moved = text.replacen("day = 9, hour = 0", "day = 9, hour = 6", 1);
    assert_ne!(moved, text);
    std::fs::write(file, moved).unwrap();
    let late = refused(&one, Readings::default(), plain);
    assert!(late.contains("starts at 06:00"), "{late}");

    for option in ["--days", "--threads"] {
        let (scenario, out) = (one.scenario.to_str().unwrap(), one.out.to_str().unwrap());
        let arguments = ["--scenario", scenario, "--out", out, option, "0"];
        let number = sim_bench::command(arguments.map(str::to_owned)).unwrap_err();
        assert!(
            number.contains(option) && number.contains("at least 1"),
            "{number}"
        );
        assert!(!one.out.exists(), "{option}");
    }
}

/// CK-647, Part 1, acceptance 2: thirty days of the shipped start as the benchmark runs them leave the game the ordinary one leaves.
#[test]
#[ignore = "evidence: thirty days of the shipped game twice, in a release build"]
fn thirty_benchmark_days_leave_the_state_the_ordinary_game_leaves() {
    const HOURS: u64 = 30 * 24;
    let dir = Dir::new();
    let scenario =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets/scenarios/ireland-768");
    let options = options(&dir, scenario, 30, 1);
    let (bench_files, ordinary_files) = (dir.0.join("bench"), dir.0.join("ordinary"));

    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(1)
        .stack_size(8 << 20)
        .build()
        .unwrap();
    let (bench, bench_storage) = pool.install(|| {
        assert_eq!(rayon::current_num_threads(), 1);
        let prepared = with_looks(&options, &bench_files, &None).unwrap();
        let storage = prepared.storage.path.clone();
        let mut game = Game::over(prepared, HOURS, None).unwrap();
        for _ in 0..HOURS {
            game.run_hour();
            game.check().unwrap();
        }
        (game, storage)
    });

    let prepared = with_looks(&options, &ordinary_files, &None).unwrap();
    TRADE_LOOKS.with(|flag| flag.set(false));
    assert!(prepared.economy_rules.as_ref().unwrap().expedition.looks);
    assert!(prepared.trade_routes.is_some());
    let ordinary_storage = prepared.storage.path.clone();
    let saves = prepared.saves.clone();
    let outputs = Outputs {
        log: Box::new(|level, message| assert_ne!(level, Level::Error, "{message}")),
        publish: Box::new(drop),
        fail: Box::new(|message| panic!("{message}")),
    };
    let mut ordinary = test_core_running(prepared, saves, outputs);
    ordinary.dispatch(
        Message::SetMapLayer(MapLayer::Expeditions, true),
        Duration::ZERO,
    );
    ordinary.dispatch(Message::Control(Control::TogglePause), Duration::ZERO);
    // Speed 1 is one hour a second.
    for second in 1..=HOURS {
        ordinary.run_wake(Duration::from_secs(second), &mut || None);
    }
    assert!(!ordinary.stopped());
    assert!(
        ordinary.history_months().len() == 1,
        "the ordinary game has recorded October"
    );

    let (left, right) = (bench.core.simulation(), ordinary.simulation());
    assert_eq!(left.time(), right.time());
    assert_eq!(left.time().hours(), {
        let start = Date {
            year: 768,
            month: 10,
            day: 9,
            hour: 0,
        };
        GameTime::from_date(start).unwrap().hours() + HOURS
    });
    assert_eq!((left.pending_len(), right.pending_len()), (0, 0));
    assert!(left.state() == right.state(), "the states differ");
    assert!(
        left.state().to_bytes().unwrap() == right.state().to_bytes().unwrap(),
        "the saved states differ"
    );
    for name in ["ARCH", "LOGS"] {
        let read = |storage: &Path| std::fs::read(storage.join(name)).unwrap();
        let (left, right) = (read(&bench_storage), read(&ordinary_storage));
        assert!(left == right, "{name} differs");
        println!("{name}: {} equal bytes", left.len());
    }
}
