//! Stretch, save/load, history, weather, payday and switching integration tests for game setup.

use super::*;
use crate::game::{
    controls::Control,
    core::{Core, Message, Outputs},
    stretch::StretchState,
    view,
};
use ck_sim::{Cadence, Scheduler};
use std::{
    collections::BTreeMap,
    fs,
    sync::{Arc, Mutex},
    time::Duration,
};
use validation_tests::{fix_sums, target};

fn fixture(dir: &Path) -> (GameConfig, Prepared) {
    let game = GameConfig {
        scenario: Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../crates/map/tests/network/scenarios/fixture"),
        saves: dir.join("saves"),
        events_fixture: None,
    };
    let prepared = prepare(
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
    (game, prepared)
}

fn first_place_and_pop_food(
    view: &view::EconomyView,
) -> (&view::PlaceFoodSummaryView, &view::FoodEnergyView) {
    view.places
        .iter()
        .find_map(|p| Some((&p.food_summary, &p.pops.first()?.food_energy)))
        .expect("ireland-768 has a pop")
}

fn write_save_without_history(source: &Prepared, path: &Path, date: Date, closed: bool) {
    let mut save = source.simulation.save(source.identity.meta(42));
    save.time = GameTime::from_date(date).unwrap();
    for place in &mut save.state.economy.places {
        place.counters.closed = closed;
    }
    // The supper record must agree with the clock, so the moved save is one of a game that opened at that hour.
    let rules = source.economy_rules.as_ref().unwrap();
    save.state.economy.supper = ck_economy::SupperState::default();
    ck_economy::initialize_supper(rules, &mut save.state.economy, save.time.hours()).unwrap();
    let mut archive = fs::File::open(source.storage.path.join("ARCH")).unwrap();
    let mut logs = fs::File::open(source.storage.path.join("LOGS")).unwrap();
    let lengths = (
        archive.metadata().unwrap().len(),
        logs.metadata().unwrap().len(),
    );
    let mut file = fs::File::create(path).unwrap();
    save.write_with_sections(
        &mut file,
        &mut [
            (*b"ARCH", lengths.0, &mut archive),
            (*b"LOGS", lengths.1, &mut logs),
        ],
    )
    .unwrap();
}

fn assert_pre_rollover_reload_keeps_opening_month_label(
    source: &Prepared,
    path: &Path,
    live: &mut Core<GameState, GameCommand>,
) {
    let oct_31 = Date {
        year: 768,
        month: 10,
        day: 31,
        hour: 23,
    };
    let nov_1_pre = Date {
        year: 768,
        month: 11,
        day: 1,
        hour: 6,
    };
    let build_view = view_builder(source.view_wiring());
    let uninterrupted = build_view(source.simulation.state(), oct_31);
    let (unint_place, unint_pop) = first_place_and_pop_food(&uninterrupted);
    assert!(!unint_place.month_closed);
    assert_eq!(unint_place.month_date, Some((768, 10)));
    assert_eq!(unint_pop.month_date, Some((768, 10)));
    assert!(unint_pop.month_includes_seed);

    write_save_without_history(source, path, nov_1_pre, false);
    live.dispatch(Message::Control(Control::Quickload), Duration::ZERO);
    let reloaded = live.snapshot();
    assert_eq!(reloaded.date, nov_1_pre);
    let (rel_place, rel_pop) = first_place_and_pop_food(reloaded.economy.as_ref().unwrap());
    assert!(!rel_place.month_closed);
    assert_eq!(rel_place.month_date, unint_place.month_date);
    assert_eq!(rel_pop.month_date, unint_pop.month_date);
    assert!(rel_pop.month_includes_seed);
}

/// A quickload brings back the saved month to compare with, not the one the running game had since moved on to.
fn assert_quickload_restores_the_saved_food_anchor(
    source: &Prepared,
    path: &Path,
    saves: &Path,
    mut live: Core<GameState, GameCommand>,
) {
    use crate::game::history::{MonthRecord, PlaceRecord, Recorder};
    let dec_2 = Date {
        year: 768,
        month: 12,
        day: 2,
        hour: 13,
    };
    write_save_without_history(source, path, dec_2, true);
    live.dispatch(Message::Control(Control::Quickload), Duration::ZERO);
    let place = live
        .snapshot()
        .economy
        .as_ref()
        .and_then(|view| view.places.iter().find(|place| !place.pops.is_empty()))
        .map(|place| place.id.clone())
        .expect("ireland-768 has a pop");
    let month = |month, food_year_pm| MonthRecord {
        year: 768,
        month,
        places: vec![PlaceRecord {
            id: place.clone(),
            tag: None,
            people: 0,
            workers: 0,
            dependents: 0,
            food_year_pm: Some(food_year_pm),
            births: 0,
            deaths: 0,
            goods: Vec::new(),
            pops: Vec::new(),
        }],
    };
    let with_november = |live: Core<GameState, GameCommand>, campaign, november| {
        let mut history = Recorder::new(saves, campaign, (768, 10));
        history.record(month(10, 910));
        history.record(month(11, november));
        live.with_history(history, history_builder(None))
    };
    let anchor = |live: &Core<GameState, GameCommand>| {
        let snapshot = live.snapshot();
        let food = &snapshot
            .economy
            .as_ref()
            .unwrap()
            .place(&place)
            .unwrap()
            .food_summary;
        (food.previous_month, food.previous_sustainability_pm)
    };
    live = with_november(live, 55, 1080);
    assert_eq!(anchor(&live), (Some((768, 11)), Some(1080)));
    live.dispatch(Message::Control(Control::Quicksave), Duration::ZERO);
    live = with_november(live, 99, 420);
    assert_eq!(anchor(&live), (Some((768, 11)), Some(420)));
    live.dispatch(Message::Control(Control::Quickload), Duration::ZERO);
    assert_eq!(anchor(&live), (Some((768, 11)), Some(1080)));
}

fn save_with(prepared: &Prepared, path: &Path, states: BTreeMap<u64, StretchState>) -> u64 {
    let mut save = prepared.simulation.save(prepared.identity.meta(42));
    save.state.stretches = states;
    let digest = save.digest().unwrap();
    let mut archive = fs::File::open(prepared.storage.path.join("ARCH")).unwrap();
    let mut logs = fs::File::open(prepared.storage.path.join("LOGS")).unwrap();
    let lengths = (
        archive.metadata().unwrap().len(),
        logs.metadata().unwrap().len(),
    );
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let mut file = fs::File::create(path).unwrap();
    save.write_with_sections(
        &mut file,
        &mut [
            (*b"ARCH", lengths.0, &mut archive),
            (*b"LOGS", lengths.1, &mut logs),
        ],
    )
    .unwrap();
    digest
}

/// Give a second game the identical opening and its own live storage.
fn fork_shipped_opening(
    dir: &Path,
    source: &Prepared,
    start: fn(&Path, Option<&Path>) -> Prepared,
) -> Prepared {
    let path = dir.join("opening.cksave");
    let digest = save_with(source, &path, source.simulation.state().stretches.clone());
    let forked = start(dir, Some(&path));
    assert_eq!(forked.simulation.digest().unwrap(), digest);
    assert_ne!(forked.storage.path, source.storage.path);
    forked
}

/// A new game of the shipped scenario, as the game starts it.
fn shipped_start(dir: &Path, load: Option<&Path>) -> Prepared {
    let game = GameConfig {
        scenario: Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/scenarios/ireland-768"),
        saves: dir.join("saves"),
        events_fixture: None,
    };
    if load.is_none() {
        crate::testing::seed_shared_prepared(&game, (768, 10, 9, 0));
    }
    prepare(
        &Request {
            game: &game,
            vms: &[],
            load,
            seed: if load.is_some() { None } else { Some(42) },
        },
        || Ok(42),
        &mut |_, _| {},
    )
    .unwrap()
}

#[derive(Clone)]
struct ShippedOpening {
    state: GameState,
    time: GameTime,
    rules: Arc<Rules>,
    scenario: Arc<ck_map::Scenario>,
}

/// Several witnesses only need the real opening state and its inputs.
/// Keep the initial game out of the fixture so callers never share its storage or scheduler.
fn shipped_opening() -> ShippedOpening {
    static OPENING: std::sync::LazyLock<Mutex<ShippedOpening>> = std::sync::LazyLock::new(|| {
        let dir = crate::testing::Dir::new();
        let game = shipped_start(&dir.0, None);
        Mutex::new(ShippedOpening {
            state: game.simulation.state().clone(),
            time: game.simulation.time(),
            rules: game.economy_rules.unwrap(),
            scenario: Arc::new(game.scenario),
        })
    });
    let mut result = OPENING.lock().unwrap().clone();
    result.state.economy = crate::testing::private_economy_clone(&result.state.economy);
    result
}

/// CK-514: the shipped start moved to `(month, day, hour)` of 768, for a test that needs a later moment: it steps hours from there and
/// not from the 9th of October. The shipped rules, map and scenario are copied once under `dir/assets` with only the start edited, and
/// a load of a save made here reads the same copy, so a save and its load see one scenario.
fn shipped_start_from(
    dir: &Path,
    load: Option<&Path>,
    (month, day, hour): (u8, u8, u8),
) -> Prepared {
    let assets = dir.join("assets");
    let freshly_copied = !assets.exists();
    if freshly_copied {
        let shipped = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
        for part in ["game", "map", "scenarios/ireland-768"] {
            copy_tree(&shipped.join(part), &assets.join(part));
        }
        let file = assets.join("scenarios/ireland-768/scenario.toml");
        let text = fs::read_to_string(&file).unwrap();
        let moved = text.replace(
            "month = 10, day = 9, hour = 0",
            &format!("month = {month}, day = {day}, hour = {hour}"),
        );
        assert_ne!(moved, text, "the shipped start is 9 October 768, hour 0");
        fs::write(&file, moved).unwrap();
    }
    let game = GameConfig {
        scenario: assets.join("scenarios/ireland-768"),
        saves: dir.join("saves"),
        events_fixture: None,
    };
    if load.is_none() && freshly_copied {
        crate::testing::seed_shared_prepared(&game, (768, month, day, hour));
    }
    prepare(
        &Request {
            game: &game,
            vms: &[],
            load,
            seed: if load.is_some() { None } else { Some(42) },
        },
        || Ok(42),
        &mut |_, _| {},
    )
    .unwrap()
}

/// The shipped start at 22:00 on 31 October, a few hours before the first 1st (CK-514).
fn shipped_start_on_the_31st(dir: &Path, load: Option<&Path>) -> Prepared {
    shipped_start_from(dir, load, (10, 31, 22))
}

/// The shipped start at 09:00 on 1 November, two hours before the payday noon's look (CK-514).
fn shipped_start_on_payday_morning(dir: &Path, load: Option<&Path>) -> Prepared {
    shipped_start_from(dir, load, (11, 1, 9))
}

/// The shipped start at 22:00 on 31 December 768, a few hours before the turn of the year (CK-514).
fn shipped_start_on_new_years_eve(dir: &Path, load: Option<&Path>) -> Prepared {
    shipped_start_from(dir, load, (12, 31, 22))
}

/// A directory copied with its files and folders.
fn copy_tree(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_tree(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), target).unwrap();
        }
    }
}

/// Every level of the economy as (place, building, level number) with its method and year of last switch.
type LevelMethod = (String, usize, u32, u32, Option<(u16, u8)>);

fn level_methods(prepared: &Prepared) -> Vec<LevelMethod> {
    let mut levels = Vec::new();
    for place in &prepared.simulation.state().economy.places {
        for (index, building) in place.buildings.iter().enumerate() {
            for record in &building.level_records {
                levels.push((
                    place.id.clone(),
                    index,
                    record.number,
                    record.method,
                    record.last_switch,
                ));
            }
        }
    }
    levels
}

fn step_to(prepared: &mut Prepared, month: u8, day: u8, hour: u8) {
    loop {
        let date = prepared.simulation.date().unwrap();
        if (date.month, date.day, date.hour) == (month, day, hour) {
            return;
        }
        crate::testing::assert_step_succeeds(&mut prepared.simulation);
    }
}

/// A save written from `save` beside `source`'s character storage.
fn write_save(source: &Prepared, save: &Save<GameState>, path: &Path) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let mut archive = fs::File::open(source.storage.path.join("ARCH")).unwrap();
    let mut logs = fs::File::open(source.storage.path.join("LOGS")).unwrap();
    let lengths = (
        archive.metadata().unwrap().len(),
        logs.metadata().unwrap().len(),
    );
    let mut file = fs::File::create(path).unwrap();
    save.write_with_sections(
        &mut file,
        &mut [
            (*b"ARCH", lengths.0, &mut archive),
            (*b"LOGS", lengths.1, &mut logs),
        ],
    )
    .unwrap();
}

/// A game loaded two ways from one save: by a start from it and by a load during play into a core that runs the game's own
/// scheduler.
struct Loaded {
    label: String,
    started: Prepared,
    playing: Core<GameState, GameCommand>,
}

/// Saves `unbroken` where it stands and loads the save both ways; each load must hold the saved state.
/// The shipped start of the founders test: 09:00 on 1 December 768 (CK-514), the date its saves are made on.
fn shipped_start_on_december_morning(dir: &Path, load: Option<&Path>) -> Prepared {
    shipped_start_from(dir, load, (12, 1, 9))
}

fn load_both_ways(
    dir: &Path,
    game: &GameConfig,
    unbroken: &Prepared,
    label: &str,
    start: fn(&Path, Option<&Path>) -> Prepared,
) -> Loaded {
    let path = crate::game::saves::quicksave_path(&dir.join("saves"));
    let digest = save_with(
        unbroken,
        &path,
        unbroken.simulation.state().stretches.clone(),
    );
    let started = start(dir, Some(&path));
    assert_eq!(started.simulation.digest().unwrap(), digest, "{label}");
    assert_eq!(level_methods(&started), level_methods(unbroken), "{label}");
    let mut playing = test_core_running(
        start(dir, None),
        game.saves.clone(),
        Outputs {
            log: Box::new(|_, _| {}),
            publish: Box::new(|_| {}),
            fail: Box::new(|e| panic!("{e}")),
        },
    );
    playing.dispatch(Message::Control(Control::Quickload), Duration::ZERO);
    // What a save holds is the state without the day's cached market orders, which the next noon rebuilds.
    let mut saved = <ck_economy::EconomyState as ck_sim::Canonical>::from_bytes(
        &ck_sim::Canonical::to_bytes(&unbroken.simulation.state().economy).unwrap(),
    )
    .unwrap();
    ck_economy::rehydrate_market_prices(unbroken.economy_rules.as_deref().unwrap(), &mut saved)
        .unwrap();
    assert_eq!(
        playing.state().economy,
        saved,
        "{label}: a load during play"
    );
    assert_eq!(
        playing.date(),
        unbroken.simulation.date().unwrap(),
        "{label}"
    );
    Loaded {
        label: label.to_owned(),
        started,
        playing,
    }
}

/// Steps both loaded games to `end` and compares them with the unbroken game there, state for state.
fn follow_to(loaded: &mut Loaded, unbroken: &Prepared, end: Date) {
    while loaded.started.simulation.date().unwrap() != end {
        crate::testing::assert_step_succeeds(&mut loaded.started.simulation);
    }
    while loaded.playing.date() != end {
        loaded.playing.step_for_tests();
    }
    let label = &loaded.label;
    assert_eq!(
        loaded.started.simulation.digest().unwrap(),
        unbroken.simulation.digest().unwrap(),
        "{label}: the started game follows the unbroken one"
    );
    assert_eq!(
        ck_sim::Canonical::to_bytes(loaded.playing.state()).unwrap(),
        ck_sim::Canonical::to_bytes(unbroken.simulation.state()).unwrap(),
        "{label}: the game that loaded during play follows the unbroken one"
    );
    assert_eq!(
        level_methods(&loaded.started),
        level_methods(unbroken),
        "{label}"
    );
}

/// Empty herds with a milker ready and spare sea levels, so a profitable herding move can introduce founders.
#[expect(
    clippy::too_many_lines,
    reason = "The engineered start builds the milking levels, their workers and the staged move in one place."
)]
fn engineered_start(
    dir: &Path,
    start: (u8, u8, u8),
    stamp: Option<(u16, u8)>,
    plan_move: bool,
) -> Prepared {
    let source = shipped_start_from(dir, None, start);
    let rules =
        Rules::load(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/game/economy.toml"))
            .unwrap();
    let definition = rules.buildings.iter().find(|b| b.id == "farm").unwrap();
    let initial_method = definition
        .methods
        .iter()
        .position(|method| method.id == "beekeeping")
        .unwrap();
    let milk = rules
        .goods
        .iter()
        .position(|good| good.id == "cow_milk")
        .unwrap();
    let milking = definition
        .methods
        .iter()
        .position(|method| method.id == "milking")
        .unwrap();
    let mut save = source.simulation.save(source.identity.meta(42));
    let census = named_census_rows(&save.state, save.time).unwrap();
    for place in &mut save.state.economy.places {
        // A ready milker makes a new herd valuable to the whole building.
        place.prices_milli[milk] = rules.goods[milk].base_price * 5_000;
        for (index, farm) in place
            .buildings
            .iter_mut()
            .enumerate()
            .filter(|(_, b)| b.kind == "farm" && !b.level_records.is_empty())
        {
            for record in &mut farm.level_records {
                record.method = u32::try_from(initial_method).unwrap();
                record.ground = None;
                record.ore_claim = None;
                record.ore_factor_pm = 1000;
                record.weight_pm = 1000;
                record.boat = None;
                record.paused = false;
                record.paydays = ck_economy::MATURE_PAYDAYS;
                record.paydays_at_pause = None;
                record.paused_month = None;
                record.unpaid_work = definition.methods[initial_method]
                    .annual_output
                    .keys()
                    .map(|good| (good.clone(), ck_economy::bigint::Big::default()))
                    .collect();
            }
            let mut milk_record = farm.level_records[0].clone();
            milk_record.number = farm
                .level_records
                .iter()
                .map(|record| record.number)
                .max()
                .unwrap()
                + 1;
            milk_record.method = u32::try_from(milking).unwrap();
            milk_record.unpaid_work.clear();
            if stamp.is_some() {
                milk_record.last_switch = stamp;
            }
            farm.level_records.push(milk_record);
            farm.method_levels = vec![0; definition.methods.len()];
            farm.method_levels[initial_method] = farm.levels;
            farm.method_levels[milking] = 1;
            farm.units = farm.levels * definition.methods[initial_method].size_units
                + definition.methods[milking].size_units;
            farm.levels += 1;
            farm.herds.fill(0);
            farm.herd_birth_carries.fill(0);
            farm.herd_death_carries.fill(0);
            farm.recipe_state.fleece.clear();
            farm.recipe_state.conditions = ck_economy::herd_condition::Conditions::default();
            fix_sums(&rules, farm);
            // The replacement methods have smaller pools than the old fishing levels.
            // Clear the old assignments before staffing the engineered milkers below.
            for (pop, employment) in place.pops.iter_mut().zip(&mut farm.employment) {
                *employment = ck_economy::Employment::default();
                pop.employment[index] = ck_economy::Employment::default();
            }
            if plan_move {
                // Reproduce the prior-month decision using methods available at every farm.
                let cattle = definition
                    .methods
                    .iter()
                    .position(|method| method.id == "cattle_herding")
                    .unwrap();
                assert_eq!(
                    definition.methods[initial_method].size_units,
                    definition.methods[cattle].size_units
                );
                farm.planned_move = Some(ck_economy::PlannedMove {
                    ore_claims: Vec::new(),
                    records_version: farm.records_version,
                    sources: vec![ck_economy::PlannedSource {
                        number: 0,
                        method: u32::try_from(initial_method).unwrap(),
                        ground: None,
                    }],
                    target: u32::try_from(cattle).unwrap(),
                    grounds: vec![Some("pasture".to_owned())],
                    feeders: Vec::new(),
                    downsize: None,
                });
            }
        }
        // CK-456 forecasts the jobs actually staffed by sex. Give the
        // engineered milking level real anonymous women rather than only
        // adding the method record and assuming it has workers.
        let named = &census[&place.id];
        for index in 0..place.buildings.len() {
            if place.buildings[index].kind != "farm"
                || place.buildings[index].level_records.is_empty()
            {
                continue;
            }
            let mut need = 2_u64;
            for (pop_index, named_pop) in named.iter().enumerate() {
                let pop = &place.pops[pop_index];
                if pop.kind != "peasant" {
                    continue;
                }
                let home = place
                    .trade
                    .anonymous_at_home(pop_index, &pop.cells, named_pop)
                    .unwrap();
                let employed = pop
                    .employment
                    .iter()
                    .flat_map(|entry| entry.sex_jobs.values())
                    .map(|counts| counts.women)
                    .sum::<u64>();
                let take = need.min(home.women.adults.saturating_sub(employed));
                if take == 0 {
                    continue;
                }
                let building = &mut place.buildings[index];
                assert!(building.employment[pop_index].add_sex_job(
                    "peasant_labour",
                    ck_economy::population::Sex::Woman,
                    take
                ));
                assert!(place.pops[pop_index].employment[index].add_sex_job(
                    "peasant_labour",
                    ck_economy::population::Sex::Woman,
                    take
                ));
                need -= take;
                if need == 0 {
                    break;
                }
            }
        }
    }
    let path = crate::game::saves::quicksave_path(&dir.join("engineered"));
    write_save(&source, &save, &path);
    shipped_start_from(dir, Some(&path), start)
}

/// The places and buildings whose herds began with no animals and have some, in a level that moved: the founders.
fn founder_buildings(before: &Prepared, after: &Prepared) -> Vec<(String, usize)> {
    let mut found = Vec::new();
    for (was, now) in before
        .simulation
        .state()
        .economy
        .places
        .iter()
        .zip(&after.simulation.state().economy.places)
    {
        for (index, (b, a)) in was.buildings.iter().zip(&now.buildings).enumerate() {
            let original_method = b.level_records.first().map(|record| record.method);
            let moved = a.level_records.iter().any(|record| {
                Some(record.method) != original_method && record.last_switch == Some((768, 12))
            });
            if moved && b.herds.iter().all(|h| *h == 0) && a.herds.iter().any(|h| *h > 0) {
                found.push((now.id.clone(), index));
            }
        }
    }
    found
}

pub(in crate::game) use opening_and_payday_tests::shipped_october_opening_reports_first_payday_wood_supply;

mod ck622_tests;
mod ck623_tests;
mod history_recovery_tests;
mod opening_and_payday_tests;
mod switching_tests;
mod validation_tests;
mod weather_fuel_tests;
