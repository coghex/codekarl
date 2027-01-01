//! Starting a game: a new one from the scenario's start, or one loaded from a save. Everything here happens before a window
//! opens or a thread starts, so a refusal is a configuration error and nothing is left running.

use std::{
    collections::BTreeMap,
    io,
    path::{Path, PathBuf},
    sync::Arc,
};

use ck_economy::Rules;
use ck_log::Level;
use ck_sim::{Date, GameTime, Save, Simulation};

use super::{
    GameCommand, GameState, apply, economy,
    gameplay::{self, Gameplay, GameplayWiring},
    hashes,
    phases::Phases,
    saves::{Identity, build_id},
};
use crate::config::{GameConfig, VmConfig};

/// The VM whose entry script the scripts hash covers.
const GAMEPLAY_VM: &str = "gameplay";

/// What a game needs before it starts.
pub(crate) struct Request<'a> {
    /// The `[game]` table.
    pub(crate) game: &'a GameConfig,
    /// The configured VMs, for the scripts hash.
    pub(crate) vms: &'a [VmConfig],
    /// `--load PATH`.
    pub(crate) load: Option<&'a Path>,
    /// `--seed N`.
    pub(crate) seed: Option<u64>,
}

/// A game ready to start: the scenario (its map is the application's map) and the simulation.
pub(crate) struct Prepared {
    /// The loaded scenario.
    pub(crate) scenario: ck_map::Scenario,
    pub(super) identity: Identity,
    pub(super) simulation: Simulation<GameState, GameCommand>,
    pub(super) layers: ck_sim::MapLayers,
    pub(super) log_choices: ck_sim::LogChoices,
    pub(super) gameplay: Option<GameplayWiring>,
    #[cfg(test)]
    pub(super) opening_handoff: Option<ck_economy::opening_replay::StageAHandoff>,
    /// The shared economy rules the view is derived with; `None` for assets that predate M9.
    economy_rules: Option<Arc<Rules>>,
    weather: Option<Arc<WeatherData>>,
    pub(super) events: super::events::Fixture,
    /// The house names the character view shows (`houses.toml`, CK-375): empty for a scenario that ships no figures.
    houses: Arc<ck_characters::figures::Houses>,
    /// The place of each authored slot by its key (the load file's `[[slot]]`): the character view reads a spouse place there.
    slots: Arc<BTreeMap<String, String>>,
    /// Map-derived makeshift shelter by place, not saved in `EconomyState`.
    shelter_by_place: BTreeMap<String, u64>,
    /// The trade neighbours of each place, worked once when the scenario was prepared (CK-492 rule 2): the scheduler is rebuilt from it
    /// and not from the map again. Not saved.
    trade_by_place: BTreeMap<String, Vec<ck_economy::NearbyPlace>>,
    saves: PathBuf,
    history: super::history::Recorder,
    pub(super) storage: super::character_storage::Storage,
    /// Where the view builder finds the current archive reader (CK-377).
    archive_cell: super::character_storage::SourceCell,
    /// Where the view builder finds the current life-log reader (CK-378).
    log_cell: super::character_storage::LogCell,
    /// Where the scheduler's daily system finds the character storage (CK-363).
    characters_io: super::character_storage::Handle,
    /// The travel network the traders' looks read, when the rules have looks on (CK-433); none otherwise.
    pub(super) trade_routes: Option<Arc<super::trade_ways::TradeRoutes>>,
}

/// Eight bytes from the operating system, as a seed.
pub(crate) fn operating_system_seed() -> Result<u64, String> {
    let mut bytes = [0_u8; 8];
    // SAFETY: `getentropy` writes at most `bytes.len()` (8, within its limit of 256) bytes to the buffer it is given, which
    // is exactly that long; a failure is reported through the return value, which is checked below.
    let result = unsafe { libc::getentropy(bytes.as_mut_ptr().cast(), bytes.len()) };
    if result == 0 {
        Ok(u64::from_le_bytes(bytes))
    } else {
        Err(format!(
            "cannot get a seed from the operating system: {}",
            io::Error::last_os_error()
        ))
    }
}

/// Loads the scenario and builds the game: new, or loaded from `request.load`.
///
/// `entropy` supplies a new game's seed when `--seed` did not. `log` receives the `sim` records: the new game's seed (once),
/// or the loaded save.
///
/// # Errors
/// A message for a configuration error: the scenario or its start date, an unreadable file, a save that is refused (with its
/// named error), or a seed that cannot be had.
pub(crate) fn prepare(
    request: &Request<'_>,
    entropy: impl FnOnce() -> Result<u64, String>,
    log: &mut dyn FnMut(Level, String),
) -> Result<Prepared, String> {
    prepare_inner(request, entropy, log, false, &None)
}

/// Validate and load the same game without creating a history lock or storage in the saves tree.
pub(crate) fn prepare_readonly(
    request: &Request<'_>,
    entropy: impl FnOnce() -> Result<u64, String>,
    log: &mut dyn FnMut(Level, String),
) -> Result<Prepared, String> {
    prepare_inner(request, entropy, log, true, &None)
}

#[expect(
    clippy::too_many_lines,
    reason = "Scenario identity, rules-derived qualities, save loading and deterministic startup are configured together before the owner starts."
)]
fn prepare_inner(
    request: &Request<'_>,
    entropy: impl FnOnce() -> Result<u64, String>,
    log: &mut dyn FnMut(Level, String),
    readonly: bool,
    phases: &Phases,
) -> Result<Prepared, String> {
    let original_directory = request.game.scenario.as_path();
    let original_root = original_directory
        .parent()
        .and_then(Path::parent)
        .ok_or_else(|| {
            format!(
                "[game] scenario directory {} is not under assets/scenarios",
                original_directory.display()
            )
        })?;
    let snapshot = if request.load.is_none() {
        match super::prepared::Snapshot::new(original_root, &std::env::temp_dir()) {
            Ok(snapshot) => Some(snapshot),
            Err(error) => {
                log(
                    Level::Warn,
                    format!("prepared start: input snapshot unavailable: {error}"),
                );
                None
            }
        }
    } else {
        None
    };
    let snapshot_directory = snapshot.as_ref().map(|snapshot| {
        snapshot
            .root()
            .join("scenarios")
            .join(original_directory.file_name().unwrap_or_default())
    });
    let directory = snapshot_directory.as_deref().unwrap_or(original_directory);
    let scenario = ck_map::load_scenario(directory).map_err(|error| format!("[game] {error}"))?;
    let start = Date {
        year: scenario.start.year,
        month: scenario.start.month,
        day: scenario.start.day,
        hour: scenario.start.hour,
    };
    let start_time = GameTime::from_date(start)
        .map_err(|error| format!("[game] scenario `{}`: its start date: {error}", scenario.id))?;
    let gameplay_entry = request
        .vms
        .iter()
        .find(|vm| vm.name == GAMEPLAY_VM)
        .map(|vm| vm.entry.as_path());
    let asset_root = directory.parent().and_then(Path::parent).ok_or_else(|| {
        format!(
            "[game] scenario directory {} is not under assets/scenarios",
            directory.display()
        )
    })?;
    let economy_rules = economy::load_rules(asset_root)?.map(Arc::new);
    require_the_tide_for_tidal_stretches(&scenario, economy_rules.as_deref())?;
    let weather = if economy_rules.is_some() && asset_root.join("game/weather.toml").exists() {
        Some(Arc::new(WeatherData::load(asset_root, &scenario)?))
    } else {
        None
    };
    let events = if let Some(path) = &request.game.events_fixture {
        let goods = economy_rules.as_ref().map_or_else(Vec::new, |rules| {
            rules.goods.iter().map(|g| g.id.clone()).collect()
        });
        let places = scenario
            .locations
            .iter()
            .map(|p| p.id.clone())
            .collect::<Vec<_>>();
        super::events::Fixture::load(path, &goods, &places)?
    } else {
        super::events::Fixture::default()
    };
    let houses = Arc::new(load_houses(directory)?);
    let slots = Arc::new(load_slot_locations(directory)?);
    let DayTables {
        quality_by_place,
        land_by_place: land_for_switching,
        shelter_by_place,
        nearby_by_place,
        trade_by_place,
    } = DayTables::build(&scenario, economy_rules.as_deref())?;
    let reach_by_place = marriage_reach(
        &scenario,
        economy_rules
            .as_deref()
            .map_or(0, |rules| rules.lifecycle.marriage.pool.far_m),
    );
    let identity = Identity {
        build: build_id(),
        scenario: scenario.id.clone(),
        scenario_hash: hashes::scenario_hash(directory)
            .map_err(|error| format!("[game] {error}"))?,
        map_hash: hashes::map_directory(directory)
            .and_then(|map| {
                hashes::map_hash_with_backdrop(&map, asset_root, economy_rules.is_some())
            })
            .map_err(|error| format!("[game] {error}"))?,
        scripts_hash: hashes::scripts_hash(gameplay_entry)?,
        rules_hash: hashes::rules_hash(asset_root)?,
        start,
    };
    let gameplay_runtime = request
        .vms
        .iter()
        .any(|vm| vm.name == GAMEPLAY_VM)
        .then(|| Gameplay::new(0));
    let place_names = place_names(&scenario);
    let joint_maps = Arc::new(JointMaps::new(&scenario));
    let trade_routes = trade_routes(
        &scenario,
        asset_root,
        economy_rules.as_deref(),
        &trade_by_place,
    )?;
    let characters_io = super::character_storage::Handle::default();
    let archive_cell = super::character_storage::SourceCell::default();
    let log_cell = super::character_storage::LogCell::default();
    let scheduler = || {
        gameplay_scheduler_with_rules(
            gameplay_runtime.as_ref(),
            economy_rules.clone(),
            quality_by_place.clone(),
            land_for_switching.clone(),
            shelter_by_place.clone(),
            nearby_by_place.clone(),
            reach_by_place.clone(),
            trade_by_place.clone(),
            place_names.clone(),
            weather.clone(),
            Some(Arc::clone(&characters_io)),
            trade_routes.clone(),
            Some(Arc::clone(&joint_maps)),
            phases,
        )
    };
    let temp_parent = std::env::temp_dir();
    let storage_parent = if readonly {
        temp_parent.as_path()
    } else {
        request.game.saves.parent().unwrap_or(Path::new("."))
    };
    let (simulation, storage, layers, log_choices, history, opening_handoff) = if let Some(path) =
        request.load
    {
        use std::io::{Seek, SeekFrom};
        let mut file = std::fs::File::open(path)
            .map_err(|error| format!("cannot read save {}: {error}", path.display()))?;
        let handoff = if readonly {
            super::history::Handoff::detached()
        } else {
            super::history::Handoff::begin(&mut file, &request.game.saves)
        };
        file.seek(SeekFrom::Start(0)).map_err(|e| e.to_string())?;
        let staging = super::character_storage::Storage::fresh_path(storage_parent)
            .map_err(|e| e.to_string())?;
        let (mut save, _) = Save::<GameState>::read_with_sections(
            &mut file,
            &identity.expected(),
            &staging,
            &[*b"ARCH", *b"LOGS"],
        )
        .map_err(|e| format!("save {}: {e}", path.display()))?;
        let storage = super::character_storage::Storage::at(staging, None, None, None);
        if let Some(rules) = economy_rules.as_deref() {
            ck_economy::rehydrate_market_prices(rules, &mut save.state.economy)
                .map_err(|e| e.to_string())?;
            ck_economy::validate_culture_goods(rules, &save.state.economy)
                .map_err(|e| e.to_string())?;
            ck_economy::validate_death_plans(rules, &save.state.economy)
                .map_err(|e| e.to_string())?;
            ck_economy::validate_fuel_state(rules, &save.state.economy)
                .map_err(|e| e.to_string())?;
            ck_economy::validate_food_state(rules, &save.state.economy)
                .map_err(|e| e.to_string())?;
            ck_economy::validate_supper_state_at(rules, &save.state.economy, save.time.hours())
                .map_err(|e| e.to_string())?;
            ck_economy::validate_wage_state(rules, &save.state.economy)
                .map_err(|e| e.to_string())?;
            ck_economy::validate_trade_state_at(rules, &save.state.economy, save.time.hours())
                .map_err(|e| e.to_string())?;
        }
        let expected = super::stretch::starting(scenario.network.as_ref())
            .into_keys()
            .collect();
        super::stretch::validate(&save.state.stretches, &expected)?;
        // The routes of a loaded game are worked from the stretches the save holds, before the game is built on it (CK-478 rule 6).
        if let Some(routes) = &trade_routes {
            routes
                .lock()
                .begin(super::travel::current_way_states(&save.state.stretches))
                .map_err(|error| {
                    format!(
                        "save {}: the routes of its stretches: {error}",
                        path.display()
                    )
                })?;
        }
        if let Some(rules) = economy_rules.as_deref() {
            ck_economy::validate_level_records(rules, &save.state.economy)
                .map_err(|error| format!("save {}: {error}", path.display()))?;
            ck_economy::validate_water_access(rules, &land_for_switching, &save.state.economy)
                .map_err(|error| format!("save {}: {error}", path.display()))?;
            ck_economy::ore_claims::validate_saved_claims(
                rules,
                &land_for_switching,
                &save.state.economy,
            )
            .map_err(|error| format!("save {}: {error}", path.display()))?;
            let date = save
                .time
                .date()
                .map_err(|error| format!("save {}: {error}", path.display()))?;
            ck_economy::validate_switch_years(&save.state.economy, date.year, date.month)
                .map_err(|error| format!("save {}: {error}", path.display()))?;
            ck_economy::local_tools::fill(rules, &land_for_switching, &mut save.state.economy);
            ck_economy::boat_wear::set_ways(rules, &land_for_switching, &mut save.state.economy)
                .and_then(|()| ck_economy::boat_wear::validate(rules, &save.state.economy, date))
                .map_err(|error| format!("save {}: {error}", path.display()))?;
        }
        validate_weather_list(weather.as_deref(), &save.state.lows)?;
        super::character_storage::Storage::validate(&storage.path, &save.state)
            .map_err(|e| e.to_string())?;
        let layers = save.meta.layers;
        let log_choices = save.meta.log;
        let simulation = Simulation::from_save(save, scheduler(), apply)
            .map_err(|error| format!("save {}: {error}", path.display()))?;
        let date = simulation.date().unwrap_or(start);
        let history = handoff
            .finish(&mut file, &request.game.saves, date)
            .map_err(|e| e.to_string())?;
        log(Level::Info, format!("loaded {} at {date}", path.display()));
        (simulation, storage, layers, log_choices, history, None)
    } else {
        let seed = match request.seed {
            Some(seed) => seed,
            None => entropy()?,
        };
        log(
            Level::Info,
            format!(
                "new game, seed {seed:016x}, start seed {:016x}",
                scenario.start_seed
            ),
        );
        let climate = match (&weather, &economy_rules) {
            (Some(weather), Some(rules)) => {
                weather.normal_fuel_climate(start, rules.fuel_heat_base_tenths)?
            }
            _ => BTreeMap::new(),
        };
        let inputs = economy::starting_economy_inputs(asset_root, directory, &scenario)?;
        // The routes of a new game are worked from its starting stretches, whether its opening is built or read from the prepared
        // start: first for what the places ask of those that boil salt (CK-787).
        if let Some(routes) = &trade_routes {
            routes
                .lock()
                .begin(super::trade_ways::starting_states(&scenario))
                .map_err(|error| format!("[game] the routes of the new game: {error}"))?;
        }
        let (economy_state, load_report) =
            if let (Some(rules), Some((_, data, starts))) = (economy_rules.as_deref(), &inputs) {
                let seed = scenario.start_seed;
                match &trade_routes {
                    Some(routes) => ck_economy::build_structural_state_with_ways(
                        rules,
                        data,
                        starts,
                        start,
                        seed,
                        &climate,
                        &mut *routes.lock(),
                    ),
                    None => ck_economy::build_structural_state(
                        rules, data, starts, start, seed, &climate,
                    ),
                }
                .map_err(|error| error.to_string())?
            } else {
                (ck_economy::EconomyState::default(), Vec::new())
            };
        // The reports that depend on the hands are logged once the opening has its final ones (CK-707).
        let hands = match economy_rules.as_deref() {
            Some(rules) if inputs.is_some() => {
                ck_economy::opening_staffing_report(rules, &economy_state)
                    .map_err(|error| error.to_string())?
            }
            _ => Vec::new(),
        };
        for line in load_report.iter().filter(|line| !hands.contains(line)) {
            log(Level::Info, format!("economy start: {line}"));
        }
        let cache_dir = if snapshot.is_some()
            && !scenario.id.is_empty()
            && scenario
                .id
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-')
        {
            Some(storage_parent.join("prepared").join(&scenario.id))
        } else {
            None
        };
        let people_record = if cache_dir.is_some() {
            super::prepared::people_record(
                &identity,
                asset_root,
                scenario.start_seed,
                start,
                &economy_state,
                inputs.as_ref().map(|(_, _, starts)| starts.as_slice()),
            )
        } else {
            Err("input snapshot unavailable or invalid scenario id".into())
        };
        let people_path = cache_dir.as_ref().map(|dir| dir.join("people"));
        let loaded_people = match (&people_record, &people_path) {
            (Ok(record), Some(path)) => super::prepared::load_part(
                path,
                record,
                &identity,
                start_time,
                scenario.start_seed,
                storage_parent,
                economy_rules.as_deref(),
            ),
            (Err(reason), _) => Err(reason.clone()),
            _ => Err("prepared directory unavailable".into()),
        };
        let (mut state, mut storage, opening_handoff) = match loaded_people {
            Ok(result) => {
                log(Level::Info, "prepared people: used".into());
                result
            }
            Err(reason) => {
                let started = std::time::Instant::now();
                let storage = super::character_storage::Storage::empty(storage_parent)
                    .map_err(|e| e.to_string())?;
                let mut economy_state = economy_state;
                let (characters, named) = new_game_characters(
                    directory,
                    &scenario,
                    economy_rules.as_deref(),
                    &mut economy_state,
                    &storage.path,
                    scenario.start_seed,
                    start_time,
                    log,
                )?;
                let opening_handoff = if let (Some(rules), Some((_, data, starts))) =
                    (economy_rules.as_deref(), &inputs)
                {
                    let (handoff, _) = ck_economy::complete_stage_a(
                        rules,
                        data,
                        starts,
                        start,
                        &ck_economy::OpeningPeople {
                            seed: scenario.start_seed,
                            named: &named,
                        },
                        &mut economy_state,
                    )
                    .map_err(|error| error.to_string())?;
                    Some(handoff)
                } else {
                    None
                };
                let state = GameState {
                    economy: economy_state,
                    characters,
                    stretches: super::stretch::starting(scenario.network.as_ref()),
                    lows: crate::game::lows::Lows::default(),
                };
                let kept = match (&people_record, &people_path) {
                    (Ok(record), Some(path)) => super::prepared::save_part(
                        path,
                        record,
                        &identity,
                        start_time,
                        scenario.start_seed,
                        &state,
                        &storage.path,
                        opening_handoff.as_ref(),
                    )
                    .map_err(|e| e.to_string()),
                    (Err(error), _) => Err(error.clone()),
                    _ => Err("prepared directory unavailable".into()),
                };
                match kept {
                    Ok(()) => log(
                        Level::Info,
                        format!(
                            "prepared people: built again ({reason}) in {:.3} s",
                            started.elapsed().as_secs_f64()
                        ),
                    ),
                    Err(error) => log(
                        Level::Warn,
                        format!(
                            "prepared people: built and not kept ({error}) in {:.3} s",
                            started.elapsed().as_secs_f64()
                        ),
                    ),
                }
                (state, storage, opening_handoff)
            }
        };
        for line in opening_handoff
            .iter()
            .flat_map(|handoff| handoff.staffing.iter().chain(&handoff.herds))
        {
            log(Level::Info, format!("economy start: {line}"));
        }
        // The cached people part is the character opening; disease and cold use the current rules and seeded weather.
        // Initialize them after loading or building people, before hashing or generating the prepared trade opening.
        let degree_hours = if let Some(rules) = economy_rules.as_deref() {
            ck_economy::rehydrate_market_prices(rules, &mut state.economy)
                .map_err(|error| error.to_string())?;
            seed_disease_opening(
                rules,
                &scenario,
                &mut state.economy,
                &state.characters,
                scenario.start_seed,
                start_time,
            )?;
            degree_hours_for(weather.as_deref(), rules, start)?
        } else {
            BTreeMap::new()
        };
        let opening_record = if cache_dir.is_some() {
            super::prepared::opening_record(
                &identity,
                scenario.start_seed,
                economy_rules.as_deref(),
                &state,
                &storage.path,
                opening_handoff.as_ref(),
                &degree_hours,
            )
        } else {
            Err("input snapshot unavailable or invalid scenario id".into())
        };
        let opening_path = cache_dir.as_ref().map(|dir| dir.join("opening"));
        let loaded_opening = match (&opening_record, &opening_path) {
            (Ok(record), Some(path)) => super::prepared::load_part(
                path,
                record,
                &identity,
                start_time,
                scenario.start_seed,
                storage_parent,
                None,
            ),
            (Err(reason), _) => Err(reason.clone()),
            _ => Err("prepared directory unavailable".into()),
        };
        match loaded_opening {
            Ok((loaded, loaded_storage, _)) => {
                log(Level::Info, "prepared opening: used".into());
                state = loaded;
                if let Some(rules) = economy_rules.as_deref() {
                    ck_economy::rehydrate_market_prices(rules, &mut state.economy)
                        .map_err(|error| error.to_string())?;
                }
                storage = loaded_storage;
            }
            Err(reason) => {
                let started = std::time::Instant::now();
                open_trade(
                    economy_rules.as_deref(),
                    trade_routes.as_ref(),
                    &scenario,
                    &mut state.economy,
                    opening_handoff.as_ref(),
                    &degree_hours,
                    start_time,
                    scenario.start_seed,
                    log,
                )?;
                let kept = match (&opening_record, &opening_path) {
                    (Ok(record), Some(path)) => super::prepared::save_part(
                        path,
                        record,
                        &identity,
                        start_time,
                        scenario.start_seed,
                        &state,
                        &storage.path,
                        None,
                    )
                    .map_err(|e| e.to_string()),
                    (Err(error), _) => Err(error.clone()),
                    _ => Err("prepared directory unavailable".into()),
                };
                match kept {
                    Ok(()) => log(
                        Level::Info,
                        format!(
                            "prepared opening: built again ({reason}) in {:.3} s",
                            started.elapsed().as_secs_f64()
                        ),
                    ),
                    Err(error) => log(
                        Level::Warn,
                        format!(
                            "prepared opening: built and not kept ({error}) in {:.3} s",
                            started.elapsed().as_secs_f64()
                        ),
                    ),
                }
            }
        }
        if let (Some(rules), Some(handoff)) = (economy_rules.as_deref(), opening_handoff.as_ref()) {
            log_opening_readiness(rules, &state.economy, handoff, log)?;
        }
        state.economy.waters.seed = seed;
        if let Some(rules) = economy_rules.as_deref() {
            ck_economy::boat_wear::set_ways(rules, &land_for_switching, &mut state.economy)?;
            ck_economy::local_tools::fill(rules, &land_for_switching, &mut state.economy);
            ck_economy::initialize_supper(rules, &mut state.economy, start_time.hours())
                .map_err(|e| e.to_string())?;
        }
        state
            .characters
            .set_play_seed(scenario.start_seed, seed, start_time);
        (
            Simulation::new(start_time, seed, state, scheduler(), apply),
            storage,
            ck_sim::MapLayers::default(),
            ck_sim::LogChoices::default(),
            super::history::Recorder::new(
                &request.game.saves,
                operating_system_seed()?,
                (start.year, start.month),
            ),
            opening_handoff,
        )
    };
    let mut storage = storage;
    storage.attach(&characters_io, &archive_cell, &log_cell);
    if let Some(gameplay) = &gameplay_runtime {
        gameplay.set_seed(simulation.seed());
    }
    let gameplay = gameplay_runtime.map(|runtime| GameplayWiring {
        runtime,
        config: gameplay::canonical_config(&scenario.id, start),
    });
    #[cfg(not(test))]
    let _ = opening_handoff;
    Ok(Prepared {
        scenario,
        identity,
        simulation,
        #[cfg(test)]
        opening_handoff,
        layers,
        log_choices,
        gameplay,
        economy_rules,
        weather,
        events,
        houses,
        slots,
        shelter_by_place,
        trade_by_place,
        trade_routes,
        saves: request.game.saves.clone(),
        history,
        storage,
        characters_io,
        archive_cell,
        log_cell,
    })
}

mod archive_cache;
pub(crate) mod bench;
mod character_passes;
mod economy_day;
mod named_odds;
mod opening;
mod ore_export;
mod places;
mod scheduler;
mod trade;
mod weather;
mod wiring;

#[cfg(test)]
use archive_cache::TEST_ARCHIVE_REFERENCES;
use archive_cache::{ArchiveCache, DeferredArchive, DeferredLog, open_archive, open_logs};
pub(crate) use character_passes::run_named_hour;
use character_passes::{
    CHARACTER_STREAM, first_places_by_id, named_census_rows, run_character_passes_cached,
    run_pre_economy_passes_cached, watched_census_rows,
};
#[cfg(test)]
pub(crate) use character_passes::{run_character_passes, run_pre_economy_passes};
#[cfg_attr(
    not(test),
    expect(
        unused_imports,
        reason = "Preserve crate::game::setup API paths outside test builds."
    )
)]
pub(crate) use economy_day::{DayInputs, run_economy_day};
pub(crate) use economy_day::{DayTables, degree_hours_for};
#[cfg(test)]
pub(crate) use economy_day::{register_economy_callback, register_economy_callback_with_storage};
use economy_day::{register_economy_callback_with_context, register_supper};
pub(super) use opening::new_game_characters;
pub(crate) use opening::{
    initialize_character_cells, seed_disease_opening, seed_disease_with_ports,
};
use opening::{load_houses, load_slot_locations};
#[cfg_attr(
    not(test),
    expect(
        unused_imports,
        reason = "Preserve crate::game::setup API paths outside test builds."
    )
)]
pub(crate) use places::ground_distance_m;
use places::sea_neighbours;
pub(crate) use places::{
    english_place_names, marriage_reach, max_recruit_range_m, nearby_places, place_names,
    trade_neighbours, visit_radius_m,
};
#[cfg(test)]
use places::{land_joins, nearby_places_for_locations, sea_neighbours_for_positions};
#[expect(
    unused_imports,
    reason = "Preserve crate::game::setup::Connected path for callers of connect."
)]
pub(crate) use scheduler::Connected;
#[cfg_attr(
    not(test),
    expect(
        unused_imports,
        reason = "Preserve crate::game::setup API paths outside test builds."
    )
)]
pub(crate) use scheduler::register_gameplay_lua_callbacks;
#[cfg(test)]
pub(crate) use scheduler::scheduler_for_demography_test;
pub(crate) use scheduler::{JointMaps, connect};
use scheduler::{SchedulerInputs, UNRECOVERABLE_SYSTEMS, gameplay_scheduler_with_rules, hours_of};
pub(crate) use trade::{
    load_travel_rules, register_trade_hourly, require_the_tide_for_tidal_stretches, trade_routes,
};
use trade::{log_opening_readiness, open_trade};
pub(crate) use weather::WeatherData;
use weather::validate_weather_list;
#[cfg(test)]
use wiring::core_over;
use wiring::{CoreParts, history_builder};
#[cfg_attr(
    not(test),
    expect(
        unused_imports,
        reason = "Preserve crate::game::setup API paths outside test builds."
    )
)]
pub(super) use wiring::{ViewWiring, view_builder};
#[cfg(test)]
pub(super) use wiring::{test_core, test_core_running};

#[cfg(test)]
mod nearby_place_tests;

#[cfg(test)]
mod neighbour_land_tests;

#[cfg(test)]
mod island_neighbour_tests;

#[cfg(test)]
#[path = "setup_trade_tests.rs"]
mod trade_tests;

#[cfg(test)]
pub(super) mod stretch_save_tests;

#[cfg(test)]
mod switch_replay_tests;

#[cfg(test)]
#[path = "setup_archive_cache_tests.rs"]
mod archive_cache_tests;
