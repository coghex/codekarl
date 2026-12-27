//! Starting a game: a new one from the scenario's start, or one loaded from a save. Everything here happens before a window
//! opens or a thread starts, so a refusal is a configuration error and nothing is left running.

use std::{
    collections::{BTreeMap, VecDeque},
    io,
    path::{Path, PathBuf},
    sync::Arc,
};

use ck_economy::Rules;
use ck_economy::ore_claims::{MINIMUM_ORE_PM, free_ground::CutGround};
use ck_log::Level;
use ck_runtime::OwnerSpawn;
use ck_sim::{Cadence, Date, GameTime, Save, Scheduler, Simulation};

use super::{
    GameCommand, GameState, apply,
    controls::SimControls,
    core::{Core, ECONOMY_HOUR, Outputs, Rebuild},
    economy,
    gameplay::{self, Gameplay, GameplayWiring},
    hashes,
    owner::{SimOwner, channel},
    phases::{Looks, Phase, Phases, within},
    saves::{Identity, build_id},
    slot::SimSlot,
    view,
};
use crate::config::{GameConfig, VmConfig};
use crate::lifecycle::emit;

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
    trade_routes: Option<Arc<super::trade_ways::TradeRoutes>>,
}

impl Prepared {
    /// Export the loaded, validated world without advancing it.
    pub(crate) fn export_ore_claims(&self, path: &Path) -> Result<(), String> {
        let scenario = &self.scenario;
        let map = &scenario.map.data;
        let (digging, held) = claimed_ground(&self.simulation.state().economy)?;
        let grounds = match self.economy_rules.as_deref() {
            Some(rules) => super::free_ground::cut_map(scenario, &rules.terrain_order)?.ground,
            None => Vec::new(),
        };
        let pixels = ore_claim_pixels(scenario, &grounds, &digging, &held)?;
        let file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(path)
            .map_err(|e| e.to_string())?;
        let mut encoder = png::Encoder::new(file, map.crop.width, map.crop.height);
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().map_err(|e| e.to_string())?;
        writer.write_image_data(&pixels).map_err(|e| e.to_string())
    }
}

/// The places that dig ore of their own land, and the holder of each cell held beyond places' land, for ore, wood and turf.
type ClaimedGround<'a> = (
    std::collections::BTreeSet<&'a str>,
    BTreeMap<usize, &'a str>,
);

fn claimed_ground(economy: &ck_economy::EconomyState) -> Result<ClaimedGround<'_>, String> {
    let mut digging = std::collections::BTreeSet::new();
    let mut held = BTreeMap::new();
    for place in &economy.places {
        for record in place
            .buildings
            .iter()
            .flat_map(|building| &building.level_records)
        {
            let Some(claim) = &record.ore_claim else {
                continue;
            };
            // A level that cuts wood or turf names its ground; its own cells are no ore.
            if claim.local_pm > 0 && record.ground.is_none() {
                digging.insert(place.id.as_str());
            }
            for &cell in &claim.cells {
                held.insert(
                    usize::try_from(cell).map_err(|e| e.to_string())?,
                    place.id.as_str(),
                );
            }
        }
    }
    Ok((digging, held))
}

fn ore_place_colour(id: &str) -> [u8; 3] {
    let hash = id.bytes().fold(0x811c_9dc5_u32, |hash, byte| {
        (hash ^ u32::from(byte)).wrapping_mul(0x0100_0193)
    });
    [
        96 + u8::try_from(hash & 127).unwrap_or_default(),
        96 + u8::try_from((hash >> 8) & 127).unwrap_or_default(),
        96 + u8::try_from((hash >> 16) & 127).unwrap_or_default(),
    ]
}

/// The ore of the map in grey, the forest and bog beyond places' land without such ore in two plain shades, places' own
/// land tinted, and the held cells of all three in their holders' colours.
fn ore_claim_pixels(
    scenario: &ck_map::Scenario,
    grounds: &[Option<CutGround>],
    digging: &std::collections::BTreeSet<&str>,
    held: &BTreeMap<usize, &str>,
) -> Result<Vec<u8>, String> {
    let map = &scenario.map.data;
    let ore = map
        .materials
        .get("iron_ore")
        .ok_or("map has no iron ore layer")?;
    let width = usize::try_from(map.crop.width).map_err(|e| e.to_string())?;
    let mut pixels = vec![0_u8; map.cells.len() * 3];
    for (index, surface) in map.cells.iter().enumerate() {
        if !matches!(surface, ck_map::Surface::Land { .. }) {
            continue;
        }
        let gray = u8::try_from(u32::from(ore[index]).min(1000) * 255 / 1000).unwrap_or(u8::MAX);
        let mut rgb = match grounds.get(index).copied().flatten() {
            Some(CutGround::Forest) if ore[index] < MINIMUM_ORE_PM => [0, 72, 0],
            Some(CutGround::Bog) if ore[index] < MINIMUM_ORE_PM => [72, 44, 0],
            _ => [gray; 3],
        };
        if let Some(owner) = scenario.catchment_owners[index] {
            let id = scenario.locations[owner].id.as_str();
            rgb = if digging.contains(id) {
                [gray / 2, gray, gray / 2]
            } else {
                [gray / 2, gray / 2, gray]
            };
        }
        if let Some(id) = held.get(&index) {
            rgb = ore_place_colour(id);
        }
        pixels[index * 3..index * 3 + 3].copy_from_slice(&rgb);
    }
    for location in &scenario.locations {
        if !held.values().any(|id| *id == location.id) {
            continue;
        }
        let x = i64::from(location.cell.x) - i64::from(map.crop.origin.x);
        let y = i64::from(location.cell.y) - i64::from(map.crop.origin.y);
        if x >= 0 && y >= 0 && x < i64::from(map.crop.width) && y < i64::from(map.crop.height) {
            let row = usize::try_from(y).map_err(|e| e.to_string())?;
            let column = usize::try_from(x).map_err(|e| e.to_string())?;
            let index = (row * width + column) * 3;
            pixels[index..index + 3].copy_from_slice(&[255, 255, 255]);
        }
    }
    Ok(pixels)
}

#[cfg(test)]
#[test]
fn ore_picture_colours_held_cells_and_marks_the_holder() {
    let mut scenario = ck_map::fixture::location_scenario();
    let map = &mut scenario.map.data;
    map.materials
        .insert("iron_ore".into(), vec![600; map.cells.len()]);
    let width = usize::try_from(map.crop.width).unwrap();
    let location = &scenario.locations[0];
    let marker = usize::try_from(location.cell.y - map.crop.origin.y).unwrap() * width
        + usize::try_from(location.cell.x - map.crop.origin.x).unwrap();
    let cells: Vec<_> = map
        .cells
        .iter()
        .enumerate()
        .filter_map(|(index, cell)| {
            (matches!(cell, ck_map::Surface::Land { .. }) && index != marker).then_some(index)
        })
        .take(2)
        .collect();
    let water = map
        .cells
        .iter()
        .position(|cell| !matches!(cell, ck_map::Surface::Land { .. }))
        .unwrap();
    scenario.catchment_owners[cells[0]] = Some(0);
    let id = scenario.locations[0].id.as_str();
    let digging = std::collections::BTreeSet::from([id]);
    let held = BTreeMap::from([(cells[1], id)]);
    let pixels = ore_claim_pixels(&scenario, &[], &digging, &held).unwrap();
    let pixel = |index: usize| &pixels[index * 3..index * 3 + 3];
    assert_eq!(pixel(water), &[0, 0, 0]);
    assert_eq!(pixel(cells[0]), &[76, 153, 76]);
    assert_ne!(pixel(cells[1]), &[153, 153, 153]);
    assert_ne!(pixel(cells[1]), &[0, 0, 0]);
    assert_eq!(pixel(marker), &[255, 255, 255]);
}

#[cfg(test)]
#[test]
fn the_picture_shades_free_forest_and_bog_and_colours_the_cells_cut_there() {
    let mut scenario = ck_map::fixture::location_scenario();
    let map = &mut scenario.map.data;
    let land: Vec<_> = (0..map.cells.len())
        .filter(|&index| matches!(map.cells[index], ck_map::Surface::Land { .. }))
        .collect();
    let [forest, bog, ore, cut, own] = land[..5] else {
        panic!("the fixture map has five cells of land");
    };
    let mut amounts = vec![0; map.cells.len()];
    amounts[ore] = 600;
    map.materials.insert("iron_ore".into(), amounts);
    scenario.catchment_owners.fill(None);
    scenario.catchment_owners[own] = Some(0);
    let mut grounds = vec![None; scenario.map.data.cells.len()];
    for index in [forest, ore, cut, own] {
        grounds[index] = Some(CutGround::Forest);
    }
    grounds[bog] = Some(CutGround::Bog);

    let rules = ck_economy::fixtures::shipped();
    let mut place = ck_economy::fixtures::place(&rules, 1);
    // The marker of the holder's own cell is drawn above the picture, so the holder is no place of the map.
    place.id = "holder".into();
    ck_economy::fixtures::fishery(&rules, &mut place);
    let mut economy = ck_economy::fixtures::world(vec![place]);
    let building = &mut economy.places[0].buildings[0];
    building.level_records = vec![ck_economy::LevelRecord {
        ore_claim: Some(ck_economy::ore_claims::SavedOreClaim {
            local_pm: 1000,
            cells: vec![u32::try_from(cut).unwrap()],
        }),
        ore_factor_pm: 900,
        weight_pm: 900,
        boat: None,
        boat_wear: ck_economy::boat_wear::BoatWear::default(),
        paused: false,
        number: 0,
        method: 0,
        ground: Some("bog".into()),
        paydays: 13,
        paydays_at_pause: None,
        paused_month: None,
        unpaid_work: BTreeMap::new(),
        unpaid_month: BTreeMap::new(),
        shear_month: ck_economy::upkeep::ShearMonth::default(),
        upkeep_year: BTreeMap::new(),
        last_switch: None,
        byproduct_carries: BTreeMap::new(),
    }];
    let (digging, held) = claimed_ground(&economy).unwrap();
    assert!(digging.is_empty(), "own bog cells are no ore");
    let pixels = ore_claim_pixels(&scenario, &grounds, &digging, &held).unwrap();
    let pixel = |index: usize| &pixels[index * 3..index * 3 + 3];
    assert_eq!(pixel(forest), &[0, 72, 0]);
    assert_eq!(pixel(bog), &[72, 44, 0]);
    assert_eq!(pixel(ore), &[153, 153, 153], "ore stays in sight");
    assert_eq!(pixel(cut), &ore_place_colour("holder"));
    assert_eq!(pixel(own), &[0, 0, 0], "own land keeps the tint of its ore");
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
        let (economy_state, load_report) =
            if let (Some(rules), Some((_, data, starts))) = (economy_rules.as_deref(), &inputs) {
                ck_economy::build_structural_state(
                    rules,
                    data,
                    starts,
                    start,
                    scenario.start_seed,
                    &climate,
                )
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
        for line in opening_handoff.iter().flat_map(|handoff| &handoff.staffing) {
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
        // The routes of a new game are worked from its starting stretches, whether its opening is built or read from the prepared start.
        if let Some(routes) = &trade_routes {
            routes
                .lock()
                .begin(super::trade_ways::starting_states(&scenario))
                .map_err(|error| format!("[game] the routes of the new game: {error}"))?;
        }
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

pub(crate) fn seed_disease_opening(
    rules: &Rules,
    scenario: &ck_map::Scenario,
    economy: &mut ck_economy::EconomyState,
    characters: &ck_characters::CharacterStore,
    seed: u64,
    start: GameTime,
) -> Result<(), String> {
    let land = economy::land_counts(scenario, rules)?;
    let ports: BTreeMap<&str, bool> = scenario
        .locations
        .iter()
        .zip(land)
        .map(|(location, land)| (location.id.as_str(), land.sea > 0))
        .collect();
    seed_disease_with_ports(rules, &ports, economy, characters, seed, start)
}

pub(crate) fn seed_disease_with_ports(
    rules: &Rules,
    ports: &BTreeMap<&str, bool>,
    economy: &mut ck_economy::EconomyState,
    characters: &ck_characters::CharacterStore,
    seed: u64,
    start: GameTime,
) -> Result<(), String> {
    let census = characters
        .population_census(start)
        .map_err(|e| e.to_string())?;
    for place in &mut economy.places {
        let mut anonymous = Vec::with_capacity(place.pops.len());
        let mut total = 0_u64;
        for (slot, pop) in place.pops.iter().enumerate() {
            let locator = ck_characters::PopLocator {
                place: place.id.clone(),
                slot: u32::try_from(slot).map_err(|e| e.to_string())?,
            };
            let empty = ck_economy::population::Population::default();
            let named = census.get(&locator).unwrap_or(&empty);
            anonymous.push(
                pop.cells.without(named).ok_or_else(|| {
                    format!("{} pop {slot}: named census exceeds cells", place.id)
                })?,
            );
            total = total
                .checked_add(pop.workers)
                .and_then(|n| n.checked_add(pop.dependents))
                .ok_or("opening population overflow")?;
        }
        let mut stream = ck_sim::Stream::new(seed, format!("disease.opening.{}", place.id), start);
        let states = ck_economy::disease::seed_place(
            &rules.diseases.disease,
            &anonymous,
            &mut stream,
            total > 1000 || ports.get(place.id.as_str()).copied().unwrap_or(false),
        )?;
        for (pop, disease_state) in place.pops.iter_mut().zip(states) {
            pop.disease_state = disease_state;
        }
        let alleles = place
            .pops
            .iter()
            .map(|pop| {
                pop.genetics
                    .carrier
                    .get("phenylketonuria")
                    .copied()
                    .ok_or_else(|| format!("{}: missing PKU allele", place.id))
            })
            .collect::<Result<Vec<_>, _>>()?;
        let pku_draw = u32::try_from(stream.below(1_000_000).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
        let mark_draw = u32::try_from(stream.below(1_000_000).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
        let mut conditions =
            ck_economy::condition_seed::seed_pku(&anonymous, &alleles, pku_draw, mark_draw)
                .ok_or_else(|| format!("{}: invalid opening PKU memberships", place.id))?;
        let draws = rules
            .diseases
            .environmental
            .iter()
            .map(|_| {
                u32::try_from(stream.below(1_000_000).map_err(|e| e.to_string())?)
                    .map_err(|e| e.to_string())
            })
            .collect::<Result<Vec<_>, _>>()?;
        ck_economy::condition_seed::seed_environmental(
            &anonymous,
            &rules.diseases.environmental,
            &draws,
            &mut conditions,
        )
        .ok_or_else(|| format!("{}: invalid opening environmental memberships", place.id))?;
        seed_inherited_opening(rules, place, &anonymous, &mut stream, &mut conditions)?;
        ck_economy::condition_seed::seed_food_conditions(&anonymous, &mut conditions)
            .ok_or_else(|| format!("{}: invalid food condition memberships", place.id))?;
        for (pop, conditions) in place.pops.iter_mut().zip(conditions) {
            let pku = conditions
                .ids()
                .binary_search_by(|id| id.as_str().cmp("pku_mark"))
                .map_err(|_| "missing opening PKU condition")?;
            let marks = |index| -> Result<u64, String> {
                let counts = conditions
                    .cell(index)
                    .and_then(|cell| cell.states().nth(pku))
                    .ok_or("missing opening PKU states")?;
                counts[1]
                    .checked_add(counts[2])
                    .ok_or_else(|| "opening marks overflow".into())
            };
            pop.cells.men.marked_infants = marks(0)?;
            pop.cells.women.marked_infants = marks(1)?;
            pop.cells.men.marked_children = marks(2)?;
            pop.cells.women.marked_children = marks(3)?;
            pop.condition_states = Some(conditions);
        }
    }
    Ok(())
}

fn seed_inherited_opening(
    rules: &Rules,
    place: &ck_economy::PlaceState,
    anonymous: &[ck_economy::population::Population],
    stream: &mut ck_sim::Stream,
    conditions: &mut [ck_economy::conditions::ConditionStates],
) -> Result<(), String> {
    let genetic_alleles = place
        .pops
        .iter()
        .map(|pop| pop.genetics.carrier.clone())
        .collect::<Vec<_>>();
    let genetic_draws = (0..7)
        .map(|_| {
            u32::try_from(stream.below(1_000_000).map_err(|e| e.to_string())?)
                .map_err(|e| e.to_string())
        })
        .collect::<Result<Vec<_>, _>>()?;
    ck_economy::condition_seed::seed_genetic(
        anonymous,
        &genetic_alleles,
        &genetic_draws[..5],
        &mut *conditions,
    )
    .ok_or_else(|| format!("{}: invalid opening inherited memberships", place.id))?;
    ck_economy::condition_seed::seed_haemochromatosis(
        anonymous,
        &genetic_alleles,
        rules.diseases.haemochromatosis_onset_ppm_year,
        genetic_draws[5],
        genetic_draws[6],
        &mut *conditions,
    )
    .ok_or_else(|| format!("{}: invalid opening haemochromatosis memberships", place.id))?;
    Ok(())
}

pub(crate) struct WeatherData {
    backdrop: Option<ck_map::Backdrop>,
    steering_cache: Arc<std::sync::OnceLock<Vec<i64>>>,
    rules: ck_sim::weather::WeatherRules,
    places: Vec<(String, ck_sim::weather::WeatherPlace, [i64; 12])>,
    winds: Vec<Option<[(i64, i64, i64); 12]>>,
    cells: Vec<Option<(u32, u32)>>,
}

impl WeatherData {
    pub(crate) fn latitudes(&self) -> BTreeMap<String, i32> {
        self.places
            .iter()
            .map(|(id, place, _)| {
                (
                    id.clone(),
                    i32::try_from(place.latitude_e4).expect("scenario latitude fits i32"),
                )
            })
            .collect()
    }

    pub(crate) fn normal_fuel_climate(
        &self,
        start: Date,
        base: i64,
    ) -> Result<BTreeMap<String, ck_economy::StartFuelClimate>, String> {
        let year = i64::from(start.year);
        let epoch = ck_sim::weather::julian_day(1, 1, 1);
        let last_day = ck_sim::weather::julian_day(year, 12, 31) - epoch;
        let mut result = BTreeMap::new();
        for (id, place, _) in &self.places {
            let mut months = [0_u64; 12];
            let mut month_days = [0_u8; 12];
            let mut month_now = 0_u64;
            let mut year_days = 0_u64;
            for month in 1..=12_u8 {
                let days = ck_sim::days_in_month(start.year, month).map_err(|e| e.to_string())?;
                month_days[usize::from(month - 1)] = days;
                year_days += u64::from(days);
                for day in 1..=days {
                    let offset =
                        ck_sim::weather::julian_day(year, i64::from(month), i64::from(day)) - epoch;
                    let prior = if month == 1 && day == 1 {
                        last_day
                    } else {
                        offset - 1
                    };
                    let mut daily = 0_u64;
                    for (date, hours) in [(prior, 12..24), (offset, 0..12)] {
                        for hour in hours {
                            let temp = place.hour(&self.rules, date, hour)?;
                            let difference =
                                u64::try_from((i128::from(base) - i128::from(temp)).max(0))
                                    .map_err(|_| "fuel degree-hours overflow")?;
                            daily = daily
                                .checked_add(difference)
                                .ok_or("fuel degree-hours overflow")?;
                        }
                    }
                    let slot = usize::from(month - 1);
                    months[slot] = months[slot]
                        .checked_add(daily)
                        .ok_or("fuel degree-hours overflow")?;
                    if month == start.month && day < start.day {
                        month_now = month_now
                            .checked_add(daily)
                            .ok_or("fuel degree-hours overflow")?;
                    }
                }
            }
            months.rotate_left(usize::from(start.month - 1));
            month_days.rotate_left(usize::from(start.month - 1));
            result.insert(
                id.clone(),
                ck_economy::StartFuelClimate {
                    months,
                    month_days,
                    month_now,
                    days_now: start.day - 1,
                    year_days,
                },
            );
        }
        Ok(result)
    }

    pub(crate) fn load(root: &Path, scenario: &ck_map::Scenario) -> Result<Self, String> {
        use ck_sim::weather::{WeatherPlace, WeatherRules};
        let path = root.join("game/weather.toml");
        let text =
            std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let rules = WeatherRules::parse(&text)?;
        let backdrop_path = root.join("map/backdrop");
        let backdrop = if backdrop_path.exists() {
            Some(ck_map::load_backdrop(&backdrop_path).map_err(|e| e.to_string())?)
        } else {
            None
        };
        let field = backdrop
            .as_ref()
            .map(|b| super::wind::WindField::new(b, &rules))
            .transpose()?;
        let mut winds = Vec::new();
        let mut cells = Vec::new();
        let data = &scenario.map.data;
        let crop = data.crop;
        let mut places = Vec::new();
        for location in &scenario.locations {
            let x = usize::try_from(location.cell.x - crop.origin.x).map_err(|e| e.to_string())?;
            let y = usize::try_from(location.cell.y - crop.origin.y).map_err(|e| e.to_string())?;
            let index = y * crop.width as usize + x;
            let place = WeatherPlace {
                latitude_e4: i64::from(location.latitude_e4),
                longitude_e4: i64::from(location.longitude_e4),
                mean: i64::from(data.climate_temperature_tenths[index]),
                half_range: i64::from(data.climate_half_range[index]),
                nearness: i64::from(data.climate_sea_nearness[index]),
                phase: i64::from(data.climate_phase),
            };
            let expected = place.expected_year(&rules, i64::from(scenario.start.year))?;
            let monthly = field.as_ref().and_then(|field| {
                let i = u32::try_from(location.cell.x).ok()?;
                let j = u32::try_from(location.cell.y).ok()?;
                let mut values = [(0, 0, 0); 12];
                for (month, value) in values.iter_mut().enumerate() {
                    *value = field.monthly(i, j, month)?;
                }
                Some(values)
            });
            winds.push(monthly);
            cells.push(
                u32::try_from(location.cell.x)
                    .ok()
                    .zip(u32::try_from(location.cell.y).ok()),
            );
            places.push((location.id.clone(), place, expected));
        }
        let steering_cache = field
            .as_ref()
            .map(|f| f.steering_cache.clone())
            .unwrap_or_default();
        Ok(Self {
            backdrop,
            steering_cache,
            rules,
            places,
            winds,
            cells,
        })
    }

    fn validate_lows(&self, lows: &super::lows::Lows) -> Result<(), String> {
        match &self.backdrop {
            Some(backdrop) => {
                super::wind::WindField::new(backdrop, &self.rules)?.validate_list(lows)
            }
            None if lows.next >= 1 && lows.is_empty() => Ok(()),
            None => Err("weather list: no backdrop or invalid next number".into()),
        }
    }

    fn step_lows(&self, lows: &mut super::lows::Lows, date: Date) {
        if lows.is_empty() {
            return;
        }
        if let Some(backdrop) = &self.backdrop {
            let offset = ck_sim::weather::julian_day(
                i64::from(date.year),
                i64::from(date.month),
                i64::from(date.day),
            ) - ck_sim::weather::julian_day(1, 1, 1);
            let (year, month, day) = ck_sim::weather::gregorian(offset).expect("validated date");
            let mut field =
                super::wind::WindField::new(backdrop, &self.rules).expect("validated backdrop");
            field.steering_cache = self.steering_cache.clone();
            field.step(
                lows,
                year,
                usize::try_from(month).expect("valid month"),
                day,
            );
        }
    }

    pub(crate) fn daily_degree_hours(
        &self,
        date: Date,
        base: i64,
    ) -> Result<BTreeMap<String, u64>, String> {
        let day = ck_sim::weather::julian_day(
            i64::from(date.year),
            i64::from(date.month),
            i64::from(date.day),
        ) - ck_sim::weather::julian_day(1, 1, 1);
        self.places
            .iter()
            .map(|(id, place, _)| {
                Ok((id.clone(), place.noon_degree_hours(&self.rules, day, base)?))
            })
            .collect()
    }

    pub(crate) fn temperatures(&self, date: Date) -> BTreeMap<String, i64> {
        let day = ck_sim::weather::julian_day(
            i64::from(date.year),
            i64::from(date.month),
            i64::from(date.day),
        ) - ck_sim::weather::julian_day(1, 1, 1);
        self.places
            .iter()
            .map(|(id, place, _)| {
                (
                    id.clone(),
                    place
                        .hour(&self.rules, day, i64::from(date.hour))
                        .expect("validated weather hour"),
                )
            })
            .collect()
    }

    pub(crate) fn soak_temperatures(
        &self,
        date: Date,
        places: &std::collections::BTreeSet<String>,
    ) -> Result<BTreeMap<String, i64>, String> {
        let day = ck_sim::weather::julian_day(
            i64::from(date.year),
            i64::from(date.month),
            i64::from(date.day),
        ) - ck_sim::weather::julian_day(1, 1, 1);
        self.places
            .iter()
            .filter(|(id, _, _)| places.contains(id))
            .map(|(id, place, _)| {
                Ok((
                    id.clone(),
                    place.hour(&self.rules, day, i64::from(date.hour))?,
                ))
            })
            .collect()
    }

    pub(crate) fn soak_degree_hours(
        &self,
        date: Date,
        places: &std::collections::BTreeSet<String>,
        base: i64,
    ) -> Result<BTreeMap<String, u64>, String> {
        let day = ck_sim::weather::julian_day(
            i64::from(date.year),
            i64::from(date.month),
            i64::from(date.day),
        ) - ck_sim::weather::julian_day(1, 1, 1);
        self.places
            .iter()
            .filter(|(id, _, _)| places.contains(id))
            .map(|(id, place, _)| {
                Ok((id.clone(), place.noon_degree_hours(&self.rules, day, base)?))
            })
            .collect()
    }

    fn hourly(&self, lows: &super::lows::Lows, date: Date) -> super::slot::HourlyWeather {
        let day = ck_sim::weather::julian_day(
            i64::from(date.year),
            i64::from(date.month),
            i64::from(date.day),
        ) - ck_sim::weather::julian_day(1, 1, 1);
        let (year, month, day_of_month) =
            ck_sim::weather::gregorian(day).expect("validated weather day");
        let month_index = usize::try_from(month).expect("valid month");
        let needs_field = !lows.is_empty();
        let field = needs_field
            .then(|| {
                self.backdrop.as_ref().map(|backdrop| {
                    super::wind::WindField::new(backdrop, &self.rules).expect("validated backdrop")
                })
            })
            .flatten();
        self.places
            .iter()
            .enumerate()
            .map(|(index, (id, place, _))| {
                let temperature = place
                    .hour(&self.rules, day, i64::from(date.hour))
                    .expect("validated weather hour");
                let wind = if self.backdrop.is_some() {
                    self.cells
                        .get(index)
                        .copied()
                        .flatten()
                        .zip(self.winds.get(index).and_then(Option::as_ref))
                        .and_then(|((i, j), months)| {
                            if let Some(field) = field.as_ref() {
                                field.at_with_monthly(
                                    lows,
                                    i,
                                    j,
                                    months,
                                    year,
                                    month_index,
                                    day_of_month,
                                )
                            } else {
                                Some(super::wind::day(months, year, month_index, day_of_month))
                            }
                        })
                        .map(|(u, v, _)| {
                            let (knots, direction) = super::wind::display(u, v);
                            (knots, direction.to_owned())
                        })
                } else {
                    None
                };
                (id.clone(), (temperature, wind))
            })
            .collect()
    }

    fn add_to_view(&self, view: &mut view::EconomyView, date: Date) {
        let day = ck_sim::weather::julian_day(
            i64::from(date.year),
            i64::from(date.month),
            i64::from(date.day),
        ) - ck_sim::weather::julian_day(1, 1, 1)
            - i64::from(date.hour <= 12);
        let month = if date.hour <= 12 && date.day == 1 {
            if date.month == 1 { 12 } else { date.month - 1 }
        } else {
            date.month
        };
        let (year, gregorian_month, gregorian_day) =
            ck_sim::weather::gregorian(day).expect("validated weather day");
        for (index, (view, (_, place, expected))) in
            view.places.iter_mut().zip(&self.places).enumerate()
        {
            if let Some(Some(months)) = self.winds.get(index) {
                let (u, v, _) = super::wind::day(
                    months,
                    year,
                    usize::try_from(gregorian_month).expect("valid month"),
                    gregorian_day,
                );
                let (knots, direction) = super::wind::display(u, v);
                view.wind = Some((knots, direction.to_owned()));
            }
            view.temperature = Some((
                place
                    .daily_mean(&self.rules, day)
                    .expect("validated weather day"),
                month,
                expected[usize::from(month - 1)],
            ));
        }
    }
}

/// What the view builder needs: the economy and character views of a state are built from these (CK-375, CK-377).
pub(super) struct ViewWiring {
    rules: Option<Arc<Rules>>,
    weather: Option<Arc<WeatherData>>,
    place_ids: Vec<String>,
    land_by_place: BTreeMap<String, ck_economy::LandCounts>,
    place_names: Arc<BTreeMap<String, String>>,
    /// The English-first name of each place by id: its English name, else its local one (CK-423).
    place_names_english: Arc<BTreeMap<String, String>>,
    houses: Arc<ck_characters::figures::Houses>,
    slots: Arc<BTreeMap<String, String>>,
    /// Where the current archive reader is: a load replaces what it holds before the next view is built.
    archive_cell: super::character_storage::SourceCell,
    /// Where the current life-log reader is, replaced by a load like the archive reader.
    log_cell: super::character_storage::LogCell,
    start_year: u16,
    start_month: u8,
}

impl Prepared {
    /// The view builder's inputs.
    pub(super) fn view_wiring(&self) -> ViewWiring {
        let place_ids: Vec<String> = self
            .scenario
            .locations
            .iter()
            .map(|location| location.id.clone())
            .collect();
        let land_by_place = if let Some(rules) = self.economy_rules.as_deref() {
            economy::land_counts(&self.scenario, rules)
                .expect("the already-loaded scenario has valid catchments")
                .into_iter()
                .enumerate()
                .map(|(index, land)| (self.scenario.locations[index].id.clone(), land))
                .collect::<BTreeMap<_, _>>()
        } else {
            BTreeMap::new()
        };
        ViewWiring {
            rules: self.economy_rules.clone(),
            weather: self.weather.clone(),
            place_ids,
            land_by_place,
            place_names: Arc::new(place_names(&self.scenario)),
            place_names_english: Arc::new(english_place_names(&self.scenario)),
            houses: Arc::clone(&self.houses),
            slots: Arc::clone(&self.slots),
            archive_cell: Arc::clone(&self.archive_cell),
            log_cell: Arc::clone(&self.log_cell),
            start_year: self.scenario.start.year,
            start_month: self.scenario.start.month,
        }
    }
}

impl ViewWiring {
    /// The check a loaded state's building levels pass before it is installed (CK-406): every level record fits its method, and the
    /// carries are below their denominators, which depend on each place's mean fertility.
    pub(super) fn level_validation(
        &self,
    ) -> impl Fn(&mut GameState, Date) -> Result<(), String> + Send + 'static {
        let rules = self.rules.clone();
        let weather = self.weather.clone();
        let lands = self.land_by_place.clone();
        move |state, date| {
            validate_weather_list(weather.as_deref(), &state.lows)?;
            match rules.as_deref() {
                Some(rules) => {
                    ck_economy::validate_level_records(rules, &state.economy)?;
                    ck_economy::validate_water_access(rules, &lands, &state.economy)?;
                    ck_economy::ore_claims::validate_saved_claims(rules, &lands, &state.economy)?;
                    ck_economy::validate_switch_years(&state.economy, date.year, date.month)?;
                    ck_economy::boat_wear::set_ways(rules, &lands, &mut state.economy)?;
                    ck_economy::boat_wear::validate(rules, &state.economy, date)
                }
                None => Ok(()),
            }
        }
    }
}

fn validate_weather_list(
    weather: Option<&WeatherData>,
    lows: &super::lows::Lows,
) -> Result<(), String> {
    match weather {
        Some(data) => data.validate_lows(lows),
        None if lows.next >= 1 && lows.is_empty() => Ok(()),
        None => Err("weather list: no backdrop or invalid next number".into()),
    }
}

/// The economy view of a state, with the characters built with it so that they carry the same revision (CK-375 §1) and, for the relations tab,
/// the live records and the archive as published now (CK-377 §1).
pub(super) fn view_builder(wiring: ViewWiring) -> super::core::ViewBuilder<GameState> {
    Box::new(move |state: &GameState, date| {
        let census = GameTime::from_date(date)
            .ok()
            .and_then(|when| named_census_rows(state, when).ok());
        let mut view = view::build_with_census(
            wiring.rules.as_deref(),
            &state.economy,
            &wiring.place_ids,
            &wiring.land_by_place,
            date,
            census.as_ref(),
        );
        view.mark_seeded_opening_month((wiring.start_year, wiring.start_month));
        if let Some(weather) = &wiring.weather {
            weather.add_to_view(&mut view, date);
        }
        if let Some(rules_arc) = wiring.rules.as_ref() {
            let rules: &Rules = rules_arc;
            view.characters = super::character_view::build(
                &state.characters,
                &state.economy,
                &super::character_view::Inputs {
                    rules,
                    places: &wiring.place_names,
                    english: &wiring.place_names_english,
                    houses: &wiring.houses,
                    slots: &wiring.slots,
                },
                date,
            );
            // The relations tab reads this publication's world and keeps its archive readable. A failed archive read leaves the view without
            // one, and the tab refuses.
            let archive = wiring
                .archive_cell
                .lock()
                .ok()
                .and_then(|held| held.clone())
                .and_then(|source| source.view().ok());
            // The life log as published now: the records completely written so far, and no later one (CK-378 §2). A failed read leaves the
            // view without one, and `game.character_log` refuses.
            view.characters.log = wiring
                .log_cell
                .lock()
                .ok()
                .and_then(|held| held.clone())
                .and_then(|source| source.view().ok());
            view.characters.relations = super::character_relations::RelationsFacts::build(
                &state.characters,
                &state.economy,
                &super::character_relations::FactsInputs {
                    rules: rules_arc,
                    places: &wiring.place_names,
                    english: &wiring.place_names_english,
                    houses: &wiring.houses,
                    slots: &wiring.slots,
                    archive,
                    start_year: wiring.start_year,
                },
                date,
            );
        }
        view
    })
}

/// A core over a prepared game with the real view builder and storage, for tests of a load: the scheduler has no systems.
#[cfg(test)]
pub(super) fn test_core(
    prepared: Prepared,
    identity_saves: PathBuf,
    outputs: Outputs,
) -> Core<GameState, GameCommand> {
    core_over(prepared, identity_saves, outputs, Scheduler::new)
}

/// The same, with the scheduler the running game builds after a load: its daily system, with the map's land, quality and shelter.
#[cfg(test)]
pub(super) fn test_core_running(
    prepared: Prepared,
    identity_saves: PathBuf,
    outputs: Outputs,
) -> Core<GameState, GameCommand> {
    let inputs = SchedulerInputs::new(&prepared);
    core_over(prepared, identity_saves, outputs, move || {
        inputs.scheduler()
    })
}

/// What a core is built from, taken from a prepared game: the running game, the tests of a load and the benchmark (CK-647) build theirs
/// from the same parts, so they run and show the same game.
struct CoreParts {
    wiring: ViewWiring,
    rules: Option<Arc<Rules>>,
    routes: Option<Arc<super::trade_ways::TradeRoutes>>,
    stretch_ids: std::collections::BTreeSet<u64>,
    simulation: Simulation<GameState, GameCommand>,
    identity: Identity,
    saves: PathBuf,
    initial: (
        ck_sim::MapLayers,
        super::events::Fixture,
        ck_sim::LogChoices,
    ),
    storage: super::character_storage::Storage,
}

impl CoreParts {
    /// The parts, and beside them the history and the gameplay VM's wiring, which not every core has.
    fn split(prepared: Prepared) -> (Self, super::history::Recorder, Option<GameplayWiring>) {
        let wiring = prepared.view_wiring();
        let stretch_ids = prepared
            .simulation
            .state()
            .stretches
            .keys()
            .copied()
            .collect();
        let Prepared {
            identity,
            simulation,
            layers,
            log_choices,
            gameplay,
            economy_rules,
            events,
            saves,
            storage,
            history,
            trade_routes,
            ..
        } = prepared;
        let parts = Self {
            wiring,
            rules: economy_rules,
            routes: trade_routes,
            stretch_ids,
            simulation,
            identity,
            saves,
            initial: (layers, events, log_choices),
            storage,
        };
        (parts, history, gameplay)
    }

    /// The core, with everything a snapshot shows but the history. `runtime` is told the seed of each game that is loaded.
    fn core(
        self,
        scheduler: impl Fn() -> Scheduler<GameState> + Send + 'static,
        runtime: Option<Arc<Gameplay>>,
        outputs: Outputs,
    ) -> Core<GameState, GameCommand> {
        let Self {
            wiring,
            rules,
            routes,
            stretch_ids,
            simulation,
            identity,
            saves,
            initial,
            storage,
        } = self;
        let level_validation = wiring.level_validation();
        let hourly_weather = wiring.weather.clone();
        let expedition_rules = rules.clone();
        let trade_panel_rules = rules.clone();
        let commit_routes = routes.clone();
        Core::new_with_events(
            simulation,
            identity,
            saves,
            Rebuild {
                scheduler: Box::new(scheduler),
                reset: Box::new(move |seed| {
                    if let Some(runtime) = &runtime {
                        runtime.set_seed(seed);
                    }
                    // The load commits: its routes take the place of the running game's (CK-478 rule 6).
                    if let Some(routes) = &commit_routes {
                        routes.install_staged();
                    }
                }),
                apply,
            },
            outputs,
            Some(view_builder(wiring)),
            Some(Box::new(move |state: &GameState, date| {
                hourly_weather
                    .as_ref()
                    .map(|weather| weather.hourly(&state.lows, date))
                    .unwrap_or_default()
            })),
            initial,
        )
        .with_expeditions(move |state: &GameState, now| {
            expedition_rules.as_deref().map_or_else(Vec::new, |rules| {
                super::expedition_map::build(&state.economy, rules, now)
            })
        })
        .with_pop_trade(move |state: &GameState, now| {
            trade_panel_rules.as_deref().map_or_else(Vec::new, |rules| {
                super::trade_panel::build(&state.economy, rules, now)
            })
        })
        .with_state_validation(move |state: &mut GameState, date| {
            super::stretch::validate(&state.stretches, &stretch_ids)?;
            level_validation(state, date)?;
            // A load's routes are worked from the stretches it holds, beside the running game's, and put in place when the load commits
            // (CK-478 rule 6).
            if let Some(routes) = &routes {
                routes.stage(super::travel::current_way_states(&state.stretches))?;
            }
            if let Some(rules) = rules.as_deref() {
                ck_economy::rehydrate_market_prices(rules, &mut state.economy)
                    .map_err(|e| e.to_string())?;
                ck_economy::validate_culture_goods(rules, &state.economy)
                    .map_err(|e| e.to_string())?;
                ck_economy::validate_death_plans(rules, &state.economy)
                    .map_err(|e| e.to_string())?;
                ck_economy::validate_fuel_state(rules, &state.economy)
                    .map_err(|e| e.to_string())?;
                ck_economy::validate_food_state(rules, &state.economy)
                    .map_err(|e| e.to_string())?;
                ck_economy::validate_supper_state_at(rules, &state.economy, hours_of(date)?)
                    .map_err(|e| e.to_string())?;
                ck_economy::validate_wage_state(rules, &state.economy)
                    .map_err(|e| e.to_string())?;
                ck_economy::validate_trade_state_at(rules, &state.economy, hours_of(date)?)
                    .map_err(|e| e.to_string())?;
            }
            Ok(())
        })
        .with_character_storage(storage, super::character_storage::Storage::validate)
        .with_unrecoverable_systems(UNRECOVERABLE_SYSTEMS)
    }
}

#[cfg(test)]
fn core_over(
    prepared: Prepared,
    identity_saves: PathBuf,
    outputs: Outputs,
    scheduler: impl Fn() -> Scheduler<GameState> + Send + 'static,
) -> Core<GameState, GameCommand> {
    let history_rules = prepared.economy_rules.clone();
    let (mut parts, history, _) = CoreParts::split(prepared);
    parts.saves = identity_saves;
    parts
        .core(scheduler, None, outputs)
        .with_history(history, history_builder(history_rules))
}

fn history_builder(rules: Option<Arc<Rules>>) -> super::core::HistoryBuilder<GameState> {
    Box::new(move |state, year, month| {
        rules.as_ref().map_or_else(
            || super::history::MonthRecord {
                year,
                month,
                places: Vec::new(),
            },
            |rules| super::history::MonthRecord::sample(rules, &state.economy, year, month),
        )
    })
}

/// A game wired to the run: the controls the UI link sends presses through, the slot it reads, and the owner to spawn.
pub(crate) struct Connected {
    /// The main thread's end of the control channel.
    pub(crate) controls: SimControls,
    /// The slot the owner publishes to.
    pub(crate) slot: Arc<SimSlot>,
    /// The owner, to be spawned after every configured VM.
    pub(crate) spawn: OwnerSpawn,
    pub(crate) gameplay: Option<GameplayWiring>,
}

/// What a game's scheduler is built from, kept to build it again after each load: the running game and the tests of a load during
/// play build their scheduler from the same inputs.
struct SchedulerInputs {
    runtime: Option<Arc<Gameplay>>,
    rules: Option<Arc<Rules>>,
    quality_by_place: BTreeMap<String, ck_economy::FarmlandQuality>,
    land_by_place: BTreeMap<String, ck_economy::LandCounts>,
    shelter_by_place: BTreeMap<String, u64>,
    nearby_by_place: BTreeMap<String, Vec<ck_economy::NearbyPlace>>,
    reach_by_place: BTreeMap<String, Vec<ck_economy::NearbyPlace>>,
    trade_by_place: BTreeMap<String, Vec<ck_economy::NearbyPlace>>,
    place_names: BTreeMap<String, String>,
    weather: Option<Arc<WeatherData>>,
    characters_io: super::character_storage::Handle,
    trade_routes: Option<Arc<super::trade_ways::TradeRoutes>>,
    joint_maps: Arc<JointMaps>,
}

impl SchedulerInputs {
    fn new(prepared: &Prepared) -> Self {
        let wiring = prepared.view_wiring();
        let land_by_place = wiring.land_by_place.clone();
        let quality_by_place = land_by_place
            .iter()
            .map(|(id, land)| {
                (
                    id.clone(),
                    ck_economy::FarmlandQuality::of(land).expect("validated map fertility"),
                )
            })
            .collect::<BTreeMap<_, _>>();
        let rules = prepared.economy_rules.clone();
        Self {
            runtime: prepared
                .gameplay
                .as_ref()
                .map(|wiring| Arc::clone(&wiring.runtime)),
            nearby_by_place: nearby_places(
                &prepared.scenario,
                rules.as_deref().map_or(0, max_recruit_range_m),
            ),
            trade_by_place: prepared.trade_by_place.clone(),
            reach_by_place: marriage_reach(
                &prepared.scenario,
                rules
                    .as_deref()
                    .map_or(0, |rules| rules.lifecycle.marriage.pool.far_m),
            ),
            place_names: place_names(&prepared.scenario),
            weather: wiring.weather.clone(),
            characters_io: Arc::clone(&prepared.characters_io),
            trade_routes: prepared.trade_routes.clone(),
            joint_maps: Arc::new(JointMaps::new(&prepared.scenario)),
            shelter_by_place: prepared.shelter_by_place.clone(),
            rules,
            quality_by_place,
            land_by_place,
        }
    }

    fn scheduler(&self) -> Scheduler<GameState> {
        gameplay_scheduler_with_rules(
            self.runtime.as_ref(),
            self.rules.clone(),
            self.quality_by_place.clone(),
            self.land_by_place.clone(),
            self.shelter_by_place.clone(),
            self.nearby_by_place.clone(),
            self.reach_by_place.clone(),
            self.trade_by_place.clone(),
            self.place_names.clone(),
            self.weather.clone(),
            Some(Arc::clone(&self.characters_io)),
            self.trade_routes.clone(),
            Some(Arc::clone(&self.joint_maps)),
            &None,
        )
    }
}

#[cfg(test)]
pub(crate) fn scheduler_for_demography_test(prepared: &Prepared) -> Scheduler<GameState> {
    SchedulerInputs::new(prepared).scheduler()
}

/// Wires `prepared` to the run: `wake` wakes the main thread whenever the owner publishes.
pub(crate) fn connect(prepared: Prepared, wake: Arc<dyn Fn() + Send + Sync>) -> Connected {
    let scheduler_inputs = SchedulerInputs::new(&prepared);
    let history_rules = prepared.economy_rules.clone();
    let start = prepared.scenario.start;
    let (parts, history, gameplay) = CoreParts::split(prepared);
    let wiring_gameplay = gameplay.clone();
    let (sender, receiver) = channel();
    let controls = SimControls::with_wake(sender.clone(), Arc::clone(&wake));
    let history_host = controls.history().clone();
    let slot = SimSlot::new(wake);
    let owned_slot = Arc::clone(&slot);
    let spawn = OwnerSpawn::new("sim", move || {
        let publishing = Arc::clone(&owned_slot);
        let failing = Arc::clone(&owned_slot);
        let runtime = gameplay.as_ref().map(|wiring| Arc::clone(&wiring.runtime));
        let terminal_runtime = runtime.clone();
        let reset_runtime = runtime.clone();
        let build = move || {
            let outputs = Outputs {
                log: Box::new(|level, message| emit(level, "sim", format_args!("{message}"))),
                publish: Box::new(move |snapshot| publishing.publish(snapshot)),
                fail: Box::new(move |message| failing.fail(message)),
            };
            parts
                .core(move || scheduler_inputs.scheduler(), reset_runtime, outputs)
                .with_history(history, history_builder(history_rules))
                .with_history_host(history_host, start)
                .with_terminal_probe(move || {
                    terminal_runtime
                        .as_ref()
                        .and_then(|runtime| runtime.take_terminal_failure())
                })
        };
        SimOwner::spawn_with_gameplay(sender, receiver, owned_slot, build, runtime)
            .map(|owner| Box::new(owner) as Box<dyn ck_runtime::Owner>)
    });
    Connected {
        controls,
        slot,
        spawn,
        gameplay: wiring_gameplay,
    }
}

/// The game hour of a date the state validation is given, for checks of what the clock has already passed.
fn hours_of(date: Date) -> Result<u64, String> {
    GameTime::from_date(date)
        .map(GameTime::hours)
        .map_err(|_| "the date is outside the calendar".to_owned())
}

/// Distance inputs for the two independent disease travel links.
pub(crate) struct JointMaps {
    pub(crate) roads: BTreeMap<String, Vec<ck_economy::NearbyPlace>>,
    pub(crate) seas: BTreeMap<String, Vec<ck_economy::NearbyPlace>>,
}
impl JointMaps {
    pub(crate) fn new(scenario: &ck_map::Scenario) -> Self {
        let active: std::collections::BTreeSet<&str> = scenario
            .locations
            .iter()
            .filter(|location| !location.abandoned)
            .map(|location| location.id.as_str())
            .collect();
        let filter = |mut table: BTreeMap<String, Vec<ck_economy::NearbyPlace>>| {
            table.retain(|id, _| active.contains(id.as_str()));
            for neighbours in table.values_mut() {
                neighbours.retain(|place| active.contains(place.id.as_str()));
            }
            table
        };
        Self {
            roads: filter(nearby_places(scenario, 30_000)),
            seas: filter(sea_neighbours(scenario, 200_000)),
        }
    }
}

/// The systems registered below whose skipped step can never be made up: noon and supper each need the other's last one complete, and
/// noon needs all 24 hours of its birth and death plans. An error in one ends the run.
const UNRECOVERABLE_SYSTEMS: &[&str] = &["economy.daily", "economy.supper", "demography.hour"];

/// Wire the shared noon plan and its character-first hourly application.
#[expect(
    clippy::too_many_arguments,
    reason = "The scheduler receives the scenario's immutable economy tables."
)]
#[expect(
    clippy::too_many_lines,
    reason = "Register the ordered named, anonymous and economy passes with their shared context."
)]
fn register_joint_demography(
    scheduler: &mut Scheduler<GameState>,
    rules: Arc<Rules>,
    quality: BTreeMap<String, ck_economy::FarmlandQuality>,
    land: BTreeMap<String, ck_economy::LandCounts>,
    shelter: BTreeMap<String, u64>,
    recruitment: BTreeMap<String, Vec<ck_economy::NearbyPlace>>,
    reach: BTreeMap<String, Vec<ck_economy::NearbyPlace>>,
    trade: BTreeMap<String, Vec<ck_economy::NearbyPlace>>,
    names: BTreeMap<String, String>,
    weather: Option<Arc<WeatherData>>,
    storage: Option<super::character_storage::Handle>,
    maps: Arc<JointMaps>,
    phases: &Phases,
) {
    register_supper(
        scheduler,
        Arc::clone(&rules),
        weather
            .as_deref()
            .map_or_else(BTreeMap::new, WeatherData::latitudes),
        phases,
    );
    let mut archive_cache = ArchiveCache::default();
    let hour_rules = Arc::clone(&rules);
    let hour_weather = weather.clone();
    let hour_storage = storage.clone();
    let hour_names = names.clone();
    let hour_phases = phases.clone();
    let phases = phases.clone();
    scheduler
        .register("demography.hour", Cadence::Hourly, move |state, tick| {
            let weather_phase = within(&hour_phases, Phase::Weather);
            let temperature = match &hour_weather {
                Some(weather) => weather.temperatures(tick.date()),
                None => state
                    .economy
                    .places
                    .iter()
                    .map(|place| (place.id.clone(), 140))
                    .collect(),
            };
            drop(weather_phase);
            run_named_hour(
                &hour_rules,
                state,
                tick.time(),
                tick.seed(),
                &temperature,
                &hour_names,
                hour_storage.as_ref(),
                &hour_phases,
            )?;
            let census = watched_census_rows(state, tick.time(), &hour_phases)?;
            let _phase = within(&hour_phases, Phase::PlaceHour);
            ck_economy::place_hour::apply(
                &hour_rules,
                &mut state.economy,
                &ck_economy::place_hour::Inputs {
                    named: &census,
                    temperature: &temperature,
                    seed: tick.seed(),
                    when: tick.time(),
                },
            )
            .map_err(io::Error::other)?;
            Ok(())
        })
        .expect("demography hour name is unique");
    scheduler
        .register_with_streams(
            "economy.daily",
            Cadence::Daily { hour: ECONOMY_HOUR },
            &[CHARACTER_STREAM],
            move |state, tick| {
                let _phase = within(&phases, Phase::NoonEconomy);
                if state.economy.supper != ck_economy::SupperState::default() {
                    ck_economy::validate_supper_state_at(
                        &rules,
                        &state.economy,
                        tick.time().hours(),
                    )
                    .map_err(io::Error::other)?;
                }
                let degree_hours = degree_hours_for(weather.as_deref(), &rules, tick.date())
                    .map_err(io::Error::other)?;
                let census = watched_census_rows(state, tick.time(), &phases)?;
                let _food_ledger = ck_economy::run_joint_daily_economy(
                    &rules,
                    &mut state.economy,
                    tick.date(),
                    &ck_economy::JointDailyInputs {
                        named: &census,
                        quality: &quality,
                        shelter: &shelter,
                        recruitment: &recruitment,
                        disease_neighbours: &maps.roads,
                        disease_sea_neighbours: &maps.seas,
                        land: &land,
                        trade: &trade,
                        degree_hours: &degree_hours,
                        seed: tick.seed(),
                        latitudes: &weather
                            .as_deref()
                            .map_or_else(BTreeMap::new, WeatherData::latitudes),
                        marriage_law: false,
                    },
                )
                .map_err(io::Error::other)?;
                let _characters = within(&phases, Phase::NoonCharacters);
                state
                    .characters
                    .run_noon_strength(&rules.genetics, &rules.body, &state.economy)
                    .map_err(io::Error::other)?;
                let seed = tick.stream(CHARACTER_STREAM)?.draw();
                state
                    .characters
                    .run_named_rickets(&state.economy, &rules.food_energy, seed, tick.time())
                    .map_err(io::Error::other)?;
                run_character_passes_cached(
                    &rules,
                    state,
                    tick.time(),
                    seed,
                    &reach,
                    &names,
                    storage.as_ref(),
                    &mut archive_cache,
                )
            },
        )
        .expect("economy day name is unique");
}

#[expect(
    clippy::too_many_arguments,
    reason = "the rules and each place table the daily pass reads, the place names and the storage handle"
)]
fn gameplay_scheduler_with_rules(
    gameplay: Option<&Arc<Gameplay>>,
    rules: Option<Arc<Rules>>,
    quality_by_place: BTreeMap<String, ck_economy::FarmlandQuality>,
    land_by_place: BTreeMap<String, ck_economy::LandCounts>,
    shelter_by_place: BTreeMap<String, u64>,
    nearby_by_place: BTreeMap<String, Vec<ck_economy::NearbyPlace>>,
    reach_by_place: BTreeMap<String, Vec<ck_economy::NearbyPlace>>,
    trade_by_place: BTreeMap<String, Vec<ck_economy::NearbyPlace>>,
    place_names: BTreeMap<String, String>,
    weather: Option<Arc<WeatherData>>,
    characters_io: Option<super::character_storage::Handle>,
    trade_routes: Option<Arc<super::trade_ways::TradeRoutes>>,
    joint_maps: Option<Arc<JointMaps>>,
    phases: &Phases,
) -> Scheduler<GameState> {
    let mut scheduler = Scheduler::<GameState>::new();
    if let Some(weather) = weather.clone() {
        let phases = phases.clone();
        scheduler
            .register("weather.hourly", Cadence::Hourly, move |state, tick| {
                let _phase = within(&phases, Phase::Weather);
                weather.step_lows(&mut state.lows, tick.date());
                Ok(())
            })
            .expect("weather system name is unique");
    }
    if let Some(rules) = rules {
        let trade_quality = quality_by_place.clone();
        let ageing_phases = phases.clone();
        scheduler
            .register(
                "characters.population_ageing",
                Cadence::Daily { hour: 0 },
                move |state, tick| {
                    let _phase = within(&ageing_phases, Phase::MidnightAgeing);
                    let populations = ck_characters::Ledger::new(&mut state.economy);
                    state
                        .characters
                        .run_named_age_crossings(&populations, tick.time())
                        .map_err(|error| {
                            Box::new(error) as Box<dyn std::error::Error + Send + Sync>
                        })
                },
            )
            .expect("character population ageing system name is unique");
        if let Some(maps) = joint_maps {
            register_joint_demography(
                &mut scheduler,
                Arc::clone(&rules),
                quality_by_place,
                land_by_place,
                shelter_by_place,
                nearby_by_place,
                reach_by_place,
                trade_by_place,
                place_names,
                weather,
                characters_io,
                maps,
                phases,
            );
        } else {
            register_economy_callback_with_context(
                &mut scheduler,
                Arc::clone(&rules),
                quality_by_place,
                land_by_place,
                shelter_by_place,
                nearby_by_place,
                reach_by_place,
                trade_by_place,
                place_names,
                weather,
                characters_io,
            );
        }
        register_trade_hourly(
            &mut scheduler,
            Arc::clone(&rules),
            trade_routes,
            trade_quality,
            phases,
        );
    } else {
        scheduler
            .register(
                "economy.daily",
                Cadence::Daily { hour: ECONOMY_HOUR },
                |_, _| Ok(()),
            )
            .expect("the economy system name is unique");
    }
    if let Some(gameplay) = gameplay {
        register_gameplay_lua_callbacks(&mut scheduler, gameplay);
    }
    scheduler
}

/// A game with economy rules but no tide (its weather rules are absent, so there is no cosine table to compute it over) cannot play a
/// scenario that has a tidal stretch: every strand would be open, which is not a tide (CK-493 rule 3). A scenario with none needs no tide.
pub(crate) fn require_the_tide_for_tidal_stretches(
    scenario: &ck_map::Scenario,
    rules: Option<&Rules>,
) -> Result<(), String> {
    if has_a_tidal_stretch(scenario) && rules.is_some_and(|rules| rules.tide.is_none()) {
        return Err(
            "[game] the scenario has a tidal stretch and the game has no weather rules to compute its tide over"
                .to_owned(),
        );
    }
    Ok(())
}

/// The travel rules of an asset root, with the tide computed over the cosine table of that root's weather rules (CK-493 rule 3): the
/// table the economy's rules compute the party's tide over when they load from the same root, so planning and movement agree.
pub(crate) fn load_travel_rules(
    asset_root: &Path,
    scenario: &ck_map::Scenario,
) -> Result<ck_sim::travel::TravelRules, String> {
    let travel = std::fs::read_to_string(asset_root.join("game/travel.toml"))
        .map_err(|error| format!("[game] game/travel.toml: {error}"))?;
    let invalid = |error: String| format!("[game] game/travel.toml: {error}");
    // A network with no tidal stretch plans without a tide, and never opens the weather rules: the travel rules are validated all the
    // same (the removed key refused by name), and a weather file that is absent or malformed is not this planning's concern (CK-493
    // rule 3). Only a tidal stretch needs the cosine table to compute its tide over.
    if !has_a_tidal_stretch(scenario) {
        return ck_sim::travel::TravelRules::parse(&travel).map_err(invalid);
    }
    let weather = match std::fs::read_to_string(asset_root.join("game/weather.toml")) {
        Ok(text) => ck_sim::weather::WeatherRules::parse(&text)
            .map_err(|error| format!("[game] game/weather.toml: {error}"))?,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return Err(
                "[game] the scenario has a tidal stretch and the game has no weather rules to compute its tide over"
                    .to_owned(),
            );
        }
        Err(error) => return Err(format!("[game] game/weather.toml: {error}")),
    };
    ck_sim::travel::TravelRules::parse_with_cosine(&travel, &weather.cosine).map_err(invalid)
}

/// Whether a scenario's network has a tidal stretch.
fn has_a_tidal_stretch(scenario: &ck_map::Scenario) -> bool {
    scenario
        .network
        .as_ref()
        .is_some_and(|network| network.stretches.iter().any(|stretch| stretch.tidal))
}

/// The routes the traders' looks read (CK-433, CK-478): the game's one store over the travel network, made only when the rules have looks on, which the shipped rules do not until
/// part F opens a game with its first looks, so a game without them reads no travel rules and holds no copy of the map.
pub(crate) fn trade_routes(
    scenario: &ck_map::Scenario,
    asset_root: &Path,
    rules: Option<&Rules>,
    neighbours: &BTreeMap<String, Vec<ck_economy::NearbyPlace>>,
) -> Result<Option<Arc<super::trade_ways::TradeRoutes>>, String> {
    let Some(rules) = rules.filter(|rules| rules.expedition.looks) else {
        return Ok(None);
    };
    if scenario.network.is_none() {
        return Ok(None);
    }
    let travel = load_travel_rules(asset_root, scenario)?;
    let reach = super::trade_ways::Reach::of(&travel, rules);
    Ok(Some(super::trade_ways::TradeRoutes::new(Arc::new(
        super::trade_ways::TradeNetwork {
            scenario: scenario.clone(),
            rules: travel,
            neighbours: neighbours.clone(),
            radius_m: rules.expedition.visit_radius_m,
            reach,
        },
    ))))
}

/// Opens a new game with trade under way (CK-434, trade spec part F): after the herds are set and the people made, before the first tick,
/// the pops are given the goods of the opening and the nobles and monasteries their fleets, and every trader looks once. A game whose rules
/// have no looks, or whose scenario has no network, opens as before. A saved game is never opened again: its state already holds it.
#[expect(
    clippy::too_many_arguments,
    reason = "The opening receives the handoff, first-day weather and app route context explicitly."
)]
fn open_trade(
    rules: Option<&Rules>,
    network: Option<&Arc<super::trade_ways::TradeRoutes>>,
    scenario: &ck_map::Scenario,
    economy: &mut ck_economy::EconomyState,
    handoff: Option<&ck_economy::opening_replay::StageAHandoff>,
    degree_hours: &BTreeMap<String, u64>,
    start: GameTime,
    seed: u64,
    log: &mut dyn FnMut(Level, String),
) -> Result<(), String> {
    let Some(rules) = rules else {
        return Ok(());
    };
    let handoff = handoff.ok_or("opening handoff missing")?;
    if let Some(routes) = network.filter(|_| rules.expedition.looks) {
        // The game's own routes: worked here for the new game's stretches and read by the hourly trade system afterwards.
        let mut ways = routes.lock();
        ways.begin(super::trade_ways::starting_states(scenario))
            .map_err(|error| format!("[game] the routes of the opening of trade: {error}"))?;
        let report = ck_economy::run_opening(
            rules,
            economy,
            handoff,
            Some(degree_hours),
            start.hours(),
            seed,
            &mut *ways,
            &mut (),
        )
        .map_err(|error| format!("[game] the opening of trade: {error}"))?;
        log(
            Level::Info,
            format!(
                "opening: {} vehicles given, {} trips chosen ({} started), {} traders without a trip",
                report.fleets.len() as u64 + report.looks.given,
                report.looks.jobs,
                report.looks.started.len(),
                report.looks.idle.len(),
            ),
        );
    } else {
        ck_economy::finalize_opening_cold(rules, economy, Some(degree_hours))
            .map_err(|error| error.to_string())?;
    }
    ck_economy::place_hour::opening(
        rules,
        economy,
        start.date().map_err(|error| error.to_string())?.hour,
    )
    .map_err(|error| error.to_string())
}

fn log_opening_readiness(
    rules: &Rules,
    economy: &ck_economy::EconomyState,
    handoff: &ck_economy::opening_replay::StageAHandoff,
    log: &mut dyn FnMut(Level, String),
) -> Result<(), String> {
    let report = ck_economy::opening_replay::readiness_report(rules, economy, handoff)
        .map_err(|error| error.to_string())?;
    log(
        Level::Info,
        format!(
            "opening readiness fuel: {} places with no personal fuel",
            report.fuel.len()
        ),
    );
    for row in report.fuel {
        log(Level::Debug, format!("opening readiness fuel: {row:?}"));
    }
    for row in report.food {
        log(
            Level::Info,
            format!(
                "opening readiness food: {} {}/{} cohorts with no reachable food",
                row.kind,
                row.zero_food.len(),
                row.count
            ),
        );
        for (place, pop) in row.zero_food {
            log(
                Level::Debug,
                format!("opening readiness food: {} {place} pop {pop}", row.kind),
            );
        }
    }
    for row in report.production {
        log(
            Level::Info,
            format!(
                "opening readiness production: {} {}/{} places made any",
                row.good, row.made, row.able
            ),
        );
    }
    Ok(())
}

/// The trade systems' hour (CK-431, trade spec 11c.1): builds that are done complete, ready jobs start, expired jobs are given up. The
/// scheduler runs a tick's daily systems before its hourly ones, so at noon this follows the economy's daily step.
pub(crate) fn register_trade_hourly(
    scheduler: &mut Scheduler<GameState>,
    rules: Arc<Rules>,
    routes: Option<Arc<super::trade_ways::TradeRoutes>>,
    quality: BTreeMap<String, ck_economy::FarmlandQuality>,
    phases: &Phases,
) {
    // The traders' looks (CK-433, part D) run after the hour's jobs when the rules have them on and the game has a network to look at;
    // the routes they read are the game's own (the opening worked them) and are kept while no stretch's state changes.
    let routes = routes.filter(|_| rules.expedition.looks);
    let phases = phases.clone();
    scheduler
        .register("economy.trade", Cadence::Hourly, move |state, tick| {
            let _phase = within(&phases, Phase::TradeHour);
            let result = match routes.as_ref() {
                Some(routes) => {
                    let mut ways = routes.lock();
                    ways.begin(super::travel::current_way_states(&state.stretches))
                        .map_err(|problem| ck_economy::DataError {
                            file: "travel network".to_owned(),
                            entry: "trade.routes".to_owned(),
                            problem,
                        })
                        .and_then(|()| {
                            ck_economy::run_trade_hour_with_looks_and_quality(
                                &rules,
                                &mut state.economy,
                                tick.date(),
                                &mut *ways,
                                &mut Looks(&phases),
                                Some(&quality),
                            )
                        })
                }
                None => ck_economy::run_trade_hour_with_quality(
                    &rules,
                    &mut state.economy,
                    tick.date(),
                    &quality,
                ),
            };
            result
                .map_err(io::Error::other)
                .map_err(|error| Box::new(error) as Box<dyn std::error::Error + Send + Sync>)
        })
        .expect("the trade system name is unique");
}

/// The economy's daily system with the character storage published through `handle`, as the running game has it.
#[cfg(test)]
pub(crate) fn register_economy_callback_with_storage(
    scheduler: &mut Scheduler<GameState>,
    rules: Arc<Rules>,
    handle: super::character_storage::Handle,
) {
    register_economy_callback_with_context(
        scheduler,
        rules,
        BTreeMap::new(),
        BTreeMap::new(),
        BTreeMap::new(),
        BTreeMap::new(),
        BTreeMap::new(),
        BTreeMap::new(),
        BTreeMap::new(),
        None,
        Some(handle),
    );
}

#[cfg(test)]
pub(crate) fn register_economy_callback(scheduler: &mut Scheduler<GameState>, rules: Arc<Rules>) {
    register_economy_callback_with_context(
        scheduler,
        rules,
        BTreeMap::new(),
        BTreeMap::new(),
        BTreeMap::new(),
        BTreeMap::new(),
        BTreeMap::new(),
        BTreeMap::new(),
        BTreeMap::new(),
        None,
        None,
    );
}

/// The tables each place's daily economy step reads, built once from the scenario and the rules: the game's setup and the year witness
/// of `economy-soak --looks` both build them here, so the witness cannot drift from the game's day.
#[expect(
    clippy::struct_field_names,
    reason = "Each table keeps the name the economy's daily step gives its argument."
)]
pub(crate) struct DayTables {
    pub(crate) quality_by_place: BTreeMap<String, ck_economy::FarmlandQuality>,
    pub(crate) land_by_place: BTreeMap<String, ck_economy::LandCounts>,
    pub(crate) shelter_by_place: BTreeMap<String, u64>,
    pub(crate) nearby_by_place: BTreeMap<String, Vec<ck_economy::NearbyPlace>>,
    pub(crate) trade_by_place: BTreeMap<String, Vec<ck_economy::NearbyPlace>>,
}

impl DayTables {
    /// The tables of a scenario; empty where the assets have no economy rules.
    pub(crate) fn build(
        scenario: &ck_map::Scenario,
        rules: Option<&Rules>,
    ) -> Result<Self, String> {
        let by_id = |index: usize| scenario.locations[index].id.clone();
        let (mut quality_by_place, mut land_by_place, mut shelter_by_place) =
            (BTreeMap::new(), BTreeMap::new(), BTreeMap::new());
        if let Some(rules) = rules {
            for (index, land) in economy::land_counts(scenario, rules)?
                .into_iter()
                .enumerate()
            {
                quality_by_place.insert(
                    by_id(index),
                    ck_economy::FarmlandQuality::of(&land).map_err(|error| error.to_string())?,
                );
                shelter_by_place.insert(
                    by_id(index),
                    ck_economy::natural_shelter(rules, &land).map_err(|error| error.to_string())?,
                );
                land_by_place.insert(by_id(index), land);
            }
        }
        Ok(Self {
            quality_by_place,
            land_by_place,
            shelter_by_place,
            nearby_by_place: nearby_places(scenario, rules.map_or(0, max_recruit_range_m)),
            trade_by_place: trade_neighbours(scenario, visit_radius_m(rules)),
        })
    }
}

/// Each place's noon-to-noon heating degree-hours for the economy's day, as the game computes them from the shipped climate; none where
/// the scenario has no weather, which the economy reads as zero.
///
/// # Errors
/// A weather day outside the calendar.
pub(crate) fn degree_hours_for(
    weather: Option<&WeatherData>,
    rules: &Rules,
    date: Date,
) -> Result<BTreeMap<String, u64>, String> {
    Ok(weather
        .map(|data| data.daily_degree_hours(date, rules.fuel_heat_base_tenths))
        .transpose()?
        .unwrap_or_default())
}

/// What one day of the economy reads besides the rules and the state.
pub(crate) struct DayInputs<'a> {
    pub(crate) quality_by_place: &'a BTreeMap<String, ck_economy::FarmlandQuality>,
    pub(crate) shelter_by_place: &'a BTreeMap<String, u64>,
    pub(crate) nearby_by_place: &'a BTreeMap<String, Vec<ck_economy::NearbyPlace>>,
    pub(crate) land_by_place: &'a BTreeMap<String, ck_economy::LandCounts>,
    pub(crate) trade_by_place: &'a BTreeMap<String, Vec<ck_economy::NearbyPlace>>,
    pub(crate) degree_hours: &'a BTreeMap<String, u64>,
    pub(crate) latitudes: &'a BTreeMap<String, i32>,
}

/// The economy's step of one day, the one call the game's daily system and the year witness both make. `floors` are the characters' (the
/// witness has none).
///
/// # Errors
/// The economy's data error, as a message.
pub(crate) fn run_economy_day(
    rules: &Rules,
    economy: &mut ck_economy::EconomyState,
    date: Date,
    floors: &BTreeMap<(String, usize), u64>,
    inputs: &DayInputs<'_>,
) -> Result<ck_economy::ProductionLedger, String> {
    ck_economy::run_daily_economy_with_climate(
        rules,
        economy,
        date,
        inputs.quality_by_place,
        inputs.shelter_by_place,
        inputs.nearby_by_place,
        floors,
        inputs.land_by_place,
        inputs.trade_by_place,
        inputs.degree_hours,
        inputs.latitudes,
    )
    .map_err(|error| error.to_string())
}

#[expect(
    clippy::too_many_arguments,
    reason = "the rules and each place table the daily pass reads, the place names and the storage handle"
)]
fn register_economy_callback_with_context(
    scheduler: &mut Scheduler<GameState>,
    rules: Arc<Rules>,
    quality_by_place: BTreeMap<String, ck_economy::FarmlandQuality>,
    land_by_place: BTreeMap<String, ck_economy::LandCounts>,
    shelter_by_place: BTreeMap<String, u64>,
    nearby_by_place: BTreeMap<String, Vec<ck_economy::NearbyPlace>>,
    reach_by_place: BTreeMap<String, Vec<ck_economy::NearbyPlace>>,
    trade_by_place: BTreeMap<String, Vec<ck_economy::NearbyPlace>>,
    place_names: BTreeMap<String, String>,
    weather: Option<Arc<WeatherData>>,
    characters_io: Option<super::character_storage::Handle>,
) {
    register_supper(
        scheduler,
        Arc::clone(&rules),
        weather
            .as_deref()
            .map_or_else(BTreeMap::new, WeatherData::latitudes),
        &None,
    );
    let mut archive_cache = ArchiveCache::default();
    scheduler
        .register_with_streams(
            "economy.daily",
            Cadence::Daily { hour: ECONOMY_HOUR },
            &[CHARACTER_STREAM],
            move |state, tick| {
                if state.economy.supper != ck_economy::SupperState::default() {
                    ck_economy::validate_supper_state_at(
                        &rules,
                        &state.economy,
                        tick.time().hours(),
                    )
                    .map_err(io::Error::other)?;
                }
                let degree_hours = degree_hours_for(weather.as_deref(), &rules, tick.date())
                    .map_err(io::Error::other)?;
                // The characters' draws are keyed by this tick's draw of the system's own stream: deterministic under the master
                // seed, and drawn once for all three phases of the day.
                let seed = tick.stream(CHARACTER_STREAM)?.draw();
                for place in &mut state.economy.places {
                    for pop in &mut place.pops {
                        pop.demography
                            .prepare_month(tick.date().year, tick.date().month);
                    }
                }
                // Phase A, before the economy's step: the certain deaths and, on the 1st, the monthly mortality and the
                // deliveries. What it commits stays committed whatever the economy's step does next (CK-364 §4).
                let before = run_pre_economy_passes_cached(
                    &rules,
                    state,
                    tick.time(),
                    seed,
                    &place_names,
                    characters_io.as_ref(),
                    &mut archive_cache,
                );
                let mut floors = BTreeMap::new();
                for character in state.characters.iter() {
                    *floors
                        .entry((character.pop.place.clone(), character.pop.slot as usize))
                        .or_insert(0_u64) += 1;
                }
                let _food_ledger = run_economy_day(
                    &rules,
                    &mut state.economy,
                    tick.date(),
                    &floors,
                    &DayInputs {
                        quality_by_place: &quality_by_place,
                        shelter_by_place: &shelter_by_place,
                        nearby_by_place: &nearby_by_place,
                        land_by_place: &land_by_place,
                        trade_by_place: &trade_by_place,
                        degree_hours: &degree_hours,
                        latitudes: &weather
                            .as_deref()
                            .map_or_else(BTreeMap::new, WeatherData::latitudes),
                    },
                )
                .map_err(io::Error::other)
                .map_err(|error| Box::new(error) as Box<dyn std::error::Error + Send + Sync>)?;
                state
                    .characters
                    .run_noon_strength(&rules.genetics, &rules.body, &state.economy)
                    .map_err(io::Error::other)?;
                state
                    .characters
                    .run_named_rickets(&state.economy, &rules.food_energy, seed, tick.time())
                    .map_err(io::Error::other)
                    .map_err(|error| Box::new(error) as Box<dyn std::error::Error + Send + Sync>)?;
                // Phase C, after the economy's step. A failure of phase A is returned once both have run.
                let after = run_character_passes_cached(
                    &rules,
                    state,
                    tick.time(),
                    seed,
                    &reach_by_place,
                    &place_names,
                    characters_io.as_ref(),
                    &mut archive_cache,
                );
                before.and(after)
            },
        )
        .expect("the economy system name is unique");
}

// Supper is a daily system; daily systems run before the hour's work and travel.
fn register_supper(
    scheduler: &mut Scheduler<GameState>,
    rules: Arc<Rules>,
    latitudes: BTreeMap<String, i32>,
    phases: &Phases,
) {
    let phases = phases.clone();
    scheduler
        .register(
            "economy.supper",
            Cadence::Daily { hour: 18 },
            move |state, tick| {
                let _phase = within(&phases, Phase::SupperEconomy);
                // Household, pack and named effects are one transaction.
                let mut economy = state.economy.clone();
                let mut characters = state.characters.clone();
                ck_economy::validate_supper_state_at(&rules, &economy, tick.time().hours())
                    .map_err(io::Error::other)?;
                let (ledger, _) = ck_economy::run_supper_staged(
                    &rules,
                    &mut economy,
                    &state.economy.places,
                    tick.date(),
                    &latitudes,
                )
                .map_err(io::Error::other)?;
                let weights = within(&phases, Phase::SupperCharacters);
                characters
                    .run_supper_weights(
                        tick.time(),
                        &rules.genetics,
                        &rules.lifecycle.nutrition,
                        &rules.food_energy,
                        &ledger.cell_energy,
                        &rules.body,
                        &economy,
                    )
                    .map_err(io::Error::other)?;
                drop(weights);
                state.economy = economy;
                state.characters = characters;
                Ok(())
            },
        )
        .expect("economy supper name is unique");
}

/// The name of the economy system's stream the character events' seed comes from.
const CHARACTER_STREAM: &str = "characters.events";

/// Run named age crossings and deliveries before the economy's daily step.
///
/// With no characters, or without a storage handle (the unit fixtures that exercise only the shell), nothing is opened and nothing
/// happens: a death needs the archive.
#[cfg(test)]
pub(crate) fn run_pre_economy_passes(
    rules: &Rules,
    state: &mut GameState,
    tick: GameTime,
    seed: u64,
    _shelter_by_place: &BTreeMap<String, u64>,
    place_names: &BTreeMap<String, String>,
    storage: Option<&super::character_storage::Handle>,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    run_pre_economy_passes_cached(
        rules,
        state,
        tick,
        seed,
        place_names,
        storage,
        &mut ArchiveCache::default(),
    )
}

fn run_pre_economy_passes_cached(
    rules: &Rules,
    state: &mut GameState,
    tick: GameTime,
    seed: u64,
    place_names: &BTreeMap<String, String>,
    storage: Option<&super::character_storage::Handle>,
    archive_cache: &mut ArchiveCache,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let Some(path) = storage.and_then(|cell| cell.lock().ok()?.clone()) else {
        return Ok(());
    };
    if state.characters.iter().next().is_none() {
        return Ok(());
    }
    state.characters.fix_seed(seed);
    let mut archive = archive_cache.open(&path);
    let mut logs = open_logs(&path);
    let ledger = ck_characters::Ledger::new(&mut state.economy)
        .with_economy_rules(rules)
        .with_place_names(place_names);
    let mut world = ck_characters::World {
        rules: &rules.events,
        personality: &rules.personality,
        genetics: &rules.genetics,
        lifecycle: &rules.lifecycle,
        seed,
        populations: &ledger,
        archive: &mut archive,
        logs: &mut logs,
    };
    // A character promoted to the full tier has its passions backfilled first, before the day's deaths or anything else can consume or
    // change it (CK-368 §9); a failure keeps its saved window for the next pass and is returned after the pass has run.
    state.characters.begin_ancestry_scope();
    let backfilled = state.characters.backfill_promotions(&mut world, tick);
    let ages = state
        .characters
        .run_named_age_crossings(world.populations, tick);
    let deliveries = state.characters.run_named_deliveries(&mut world, tick);
    state.characters.end_ancestry_scope();
    ages?;
    deliveries?;
    backfilled?;
    logs.finish_scope()?;
    Ok(())
}

/// Build the named census in the same place and pop order as the economy.
fn named_census_rows(
    state: &GameState,
    when: GameTime,
) -> Result<
    BTreeMap<String, Vec<ck_economy::population::Population>>,
    Box<dyn std::error::Error + Send + Sync>,
> {
    let census = state.characters.population_census(when)?;
    state
        .economy
        .places
        .iter()
        .map(|place| {
            let rows = (0..place.pops.len())
                .map(|slot| {
                    let key = ck_characters::PopLocator {
                        place: place.id.clone(),
                        slot: u32::try_from(slot).map_err(io::Error::other)?,
                    };
                    Ok(census.get(&key).cloned().unwrap_or_default())
                })
                .collect::<Result<Vec<_>, io::Error>>()?;
            Ok((place.id.clone(), rows))
        })
        .collect()
}

/// The census the hour's systems read, as a phase of its own (CK-647).
fn watched_census_rows(
    state: &GameState,
    when: GameTime,
    phases: &Phases,
) -> Result<
    BTreeMap<String, Vec<ck_economy::population::Population>>,
    Box<dyn std::error::Error + Send + Sync>,
> {
    let _phase = within(phases, Phase::Census);
    named_census_rows(state, when)
}

// Preserve the first match used by the old linear lookup, even for duplicate IDs.
fn first_places_by_id(
    places: &[ck_economy::PlaceState],
) -> BTreeMap<&str, &ck_economy::PlaceState> {
    let mut result = BTreeMap::new();
    for place in places {
        result.entry(place.id.as_str()).or_insert(place);
    }
    result
}

pub(crate) mod bench;
mod named_odds;

/// Named deaths and deliveries, first in the hour's demographic order.
#[expect(
    clippy::too_many_arguments,
    reason = "the hour needs its rules, state, time, seed, place data, storage and observer"
)]
pub(crate) fn run_named_hour(
    rules: &Rules,
    state: &mut GameState,
    when: GameTime,
    seed: u64,
    temperatures: &BTreeMap<String, i64>,
    names: &BTreeMap<String, String>,
    storage: Option<&super::character_storage::Handle>,
    phases: &Phases,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let _phase = within(phases, Phase::NamedHour);
    let Some(path) = storage.and_then(|cell| cell.lock().ok()?.clone()) else {
        return Ok(());
    };
    if state.characters.iter().next().is_none() {
        return Ok(());
    }
    let date = when.date()?;
    ck_economy::place_hour::prepare_counters(&mut state.economy, date);
    let census = watched_census_rows(state, when, phases)?;
    let odds = named_odds::prepare(
        rules,
        &state.characters,
        &state.economy.places,
        &census,
        temperatures,
        when,
        seed,
    )?;
    let mut archive = DeferredArchive::new(&path);
    let mut logs = DeferredLog::new(&path);
    let populations = ck_characters::Ledger::new(&mut state.economy)
        .with_economy_rules(rules)
        .with_place_names(names);
    let mut world = ck_characters::World {
        rules: &rules.events,
        personality: &rules.personality,
        genetics: &rules.genetics,
        lifecycle: &rules.lifecycle,
        seed,
        populations: &populations,
        archive: &mut archive,
        logs: &mut logs,
    };
    state.characters.begin_ancestry_scope();
    let backfill = state.characters.backfill_promotions(&mut world, when);
    let deaths = state.characters.run_hourly_deaths(&mut world, when, &odds);
    let births = state.characters.run_named_deliveries(&mut world, when);
    state.characters.end_ancestry_scope();
    backfill.and(deaths).and(births)?;
    logs.finish_scope()?;
    Ok(())
}

/// The character passes of CK-362 and CK-363 and the conceptions of CK-364 (phase C of a day), run inside the economy's daily system
/// after that day's economy work: on the 1st the monthly stress recovery, then the birthday pass (humour drift, standing fade, the yearly
/// events, craft rise, skills, precedence, coming of age, the marriage wish and the strand rolls and passions of CK-368) and, on the 1st, the monthly precedence check and the conceptions. They
/// are not separate systems, and an economy error never reaches them. A life-log or archive failure after a committed change is
/// returned here, as the economy's errors are.
///
/// With no characters nothing is opened. Without a storage handle (the unit fixtures that exercise only the shell) the pass is
/// slice 3's: drift and fade, which needs neither the archive nor the logs.
#[cfg(test)]
pub(crate) fn run_character_passes(
    rules: &Rules,
    state: &mut GameState,
    tick: GameTime,
    seed: u64,
    reach_by_place: &BTreeMap<String, Vec<ck_economy::NearbyPlace>>,
    place_names: &BTreeMap<String, String>,
    storage: Option<&super::character_storage::Handle>,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    run_character_passes_cached(
        rules,
        state,
        tick,
        seed,
        reach_by_place,
        place_names,
        storage,
        &mut ArchiveCache::default(),
    )
}

#[expect(
    clippy::too_many_arguments,
    reason = "the pass needs its rules, state, time, place data, storage and archive cache"
)]
fn run_character_passes_cached(
    rules: &Rules,
    state: &mut GameState,
    tick: GameTime,
    seed: u64,
    reach_by_place: &BTreeMap<String, Vec<ck_economy::NearbyPlace>>,
    place_names: &BTreeMap<String, String>,
    storage: Option<&super::character_storage::Handle>,
    archive_cache: &mut ArchiveCache,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let first = tick.date()?.day == 1;
    state.characters.fix_seed(seed);
    if first {
        state.characters.monthly_recovery(&rules.personality)?;
    }
    let path = storage.and_then(|cell| cell.lock().ok()?.clone());
    let Some(path) = path else {
        state.characters.birthday_pass(&rules.personality, tick)?;
        return Ok(());
    };
    if state.characters.iter().next().is_none() {
        return Ok(());
    }
    // A storage that cannot be opened must not stop the character state from updating: the archive append is the prerequisite of a
    // death (an unavailable archive refuses it), and a life-log line is output (an unavailable log reports each line it cannot write).
    let mut archive = archive_cache.open(&path);
    let mut logs = open_logs(&path);
    let ledger = ck_characters::Ledger::with_nearby(&mut state.economy, reach_by_place)
        .with_economy_rules(rules)
        .with_place_names(place_names);
    let mut world = ck_characters::World {
        rules: &rules.events,
        personality: &rules.personality,
        genetics: &rules.genetics,
        lifecycle: &rules.lifecycle,
        seed,
        populations: &ledger,
        archive: &mut archive,
        logs: &mut logs,
    };
    // The birth-day samples of the day's newborns, after the economy's step (CK-367 §2), then the birthdays.
    state.characters.begin_ancestry_scope();
    let samples = state.characters.run_birth_samples(&mut world, tick);
    // On 1 January the closed year's bonds are resolved, once, before the day's birthdays (CK-368 §4).
    let new_year = state.characters.run_new_year(&mut world, tick);
    let birthdays = state.characters.run_birthdays(&mut world, tick);
    // On the 1st: the monthly precedence check and the conceptions.
    let (monthly, conceptions) = if first {
        (
            state.characters.monthly_precedence(&mut world, tick),
            state.characters.run_conceptions(&mut world, tick),
        )
    } else {
        (Ok(()), Ok(()))
    };
    state.characters.end_ancestry_scope();
    // All ran whatever the first reported; the first failure is the one returned.
    samples
        .and(new_year)
        .and(birthdays)
        .and(monthly)
        .and(conceptions)?;
    logs.finish_scope()?;
    Ok(())
}

/// An archive held between daily character passes, with the exact file version indexed.
#[derive(Default)]
struct ArchiveCache {
    kept: Option<(ArchiveStamp, ck_characters::Archive)>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct ArchiveStamp {
    path: PathBuf,
    device: u64,
    inode: u64,
    length: u64,
    modified: std::time::SystemTime,
}

impl ArchiveStamp {
    fn read(path: &Path, metadata: &std::fs::Metadata) -> io::Result<Self> {
        use std::os::unix::fs::MetadataExt;
        Ok(Self {
            path: path.to_owned(),
            device: metadata.dev(),
            inode: metadata.ino(),
            length: metadata.len(),
            modified: metadata.modified()?,
        })
    }
}

impl ArchiveCache {
    fn open(&mut self, directory: &Path) -> ArchivePass<'_> {
        let path = directory.join("ARCH");
        let opened = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(&path)
            .and_then(|file| ArchiveStamp::read(&path, &file.metadata()?));
        let (archive, stamp) = match opened {
            Err(error) => (Archived::Down(error.to_string()), None),
            Ok(stamp) => {
                let same = self.kept.as_ref().is_some_and(|(old, _)| *old == stamp);
                let archive = if same {
                    Ok(self.kept.take().expect("matching cache").1)
                } else {
                    self.kept = None;
                    ck_characters::Archive::open(&path)
                };
                match archive {
                    Ok(archive) => {
                        archive.begin_scope();
                        (Archived::Open(archive), Some(stamp))
                    }
                    Err(error) => (Archived::Down(error.to_string()), None),
                }
            }
        };
        ArchivePass {
            cache: self,
            archive,
            stamp,
            failed: false,
        }
    }
}

/// Owns one pass's scoped reader; returning it ends the scope even on early errors.
struct ArchivePass<'a> {
    cache: &'a mut ArchiveCache,
    archive: Archived,
    stamp: Option<ArchiveStamp>,
    failed: bool,
}

impl ArchivePass<'_> {
    fn written(&mut self, result: &io::Result<()>) {
        if result.is_err() {
            self.failed = true;
        } else if let Some(stamp) = &self.stamp {
            self.stamp = std::fs::metadata(&stamp.path)
                .and_then(|metadata| ArchiveStamp::read(&stamp.path, &metadata))
                .ok();
        }
    }
}

impl Drop for ArchivePass<'_> {
    fn drop(&mut self) {
        if let Archived::Open(archive) = &self.archive {
            archive.end_scope();
        }
        if !self.failed
            && let Some(stamp) = self.stamp.take()
            && let Archived::Open(archive) =
                std::mem::replace(&mut self.archive, Archived::Down(String::new()))
        {
            self.cache.kept = Some((stamp, archive));
        }
    }
}

impl ck_characters::ArchiveSink for ArchivePass<'_> {
    fn revision(&self) -> Option<u64> {
        ck_characters::ArchiveSink::revision(&self.archive)
    }
    fn append(&mut self, record: &ck_characters::Character) -> io::Result<()> {
        let result = ck_characters::ArchiveSink::append(&mut self.archive, record);
        self.written(&result);
        result
    }
    fn append_all(&mut self, records: &[ck_characters::Character]) -> io::Result<()> {
        let result = ck_characters::ArchiveSink::append_all(&mut self.archive, records);
        if !records.is_empty() {
            self.written(&result);
        }
        result
    }
    fn get(&self, id: u64) -> io::Result<Option<ck_characters::Character>> {
        ck_characters::ArchiveSink::get(&self.archive, id)
    }
    fn children_of(&self, parent: u64) -> io::Result<Vec<u64>> {
        ck_characters::ArchiveSink::children_of(&self.archive, parent)
    }
    fn house_in_use(&self, house: &str) -> io::Result<bool> {
        ck_characters::ArchiveSink::house_in_use(&self.archive, house)
    }
}

fn open_archive(path: &Path) -> Archived {
    match ck_characters::Archive::open(path.join("ARCH")) {
        Ok(archive) => {
            archive.begin_scope();
            Archived::Open(archive)
        }
        Err(error) => Archived::Down(error.to_string()),
    }
}

fn open_logs(path: &Path) -> Logged {
    match ck_characters::LifeLog::open(path.join("LOGS")) {
        Ok(mut logs) => {
            logs.begin_scope();
            Logged::Open(logs)
        }
        Err(error) => Logged::Down(error.to_string()),
    }
}

// The five-place test can resolve excluded living relatives as read-only references. They are not archive entries or live people.
#[cfg(test)]
thread_local! {
    static TEST_ARCHIVE_REFERENCES: std::cell::RefCell<BTreeMap<u64, ck_characters::Character>> = const { std::cell::RefCell::new(BTreeMap::new()) };
}

/// The archive of the character storage, or the reason it cannot be opened (every append then fails).
enum Archived {
    Open(ck_characters::Archive),
    Down(String),
}
impl ck_characters::ArchiveSink for Archived {
    fn revision(&self) -> Option<u64> {
        match self {
            Self::Open(archive) => ck_characters::ArchiveSink::revision(archive),
            Self::Down(_) => None,
        }
    }
    fn append(&mut self, record: &ck_characters::Character) -> io::Result<()> {
        match self {
            Self::Open(archive) => archive.append(record),
            Self::Down(reason) => Err(io::Error::other(reason.clone())),
        }
    }
    fn get(&self, id: u64) -> io::Result<Option<ck_characters::Character>> {
        match self {
            Self::Open(archive) => {
                let found = archive.get(id)?;
                #[cfg(test)]
                let found = found.or_else(|| {
                    TEST_ARCHIVE_REFERENCES.with(|refs| refs.borrow().get(&id).cloned())
                });
                Ok(found)
            }
            Self::Down(reason) => Err(io::Error::other(reason.clone())),
        }
    }
    fn children_of(&self, parent: u64) -> io::Result<Vec<u64>> {
        match self {
            Self::Open(archive) => ck_characters::ArchiveSink::children_of(archive, parent),
            Self::Down(reason) => Err(io::Error::other(reason.clone())),
        }
    }
    fn house_in_use(&self, house: &str) -> io::Result<bool> {
        match self {
            Self::Open(archive) => ck_characters::ArchiveSink::house_in_use(archive, house),
            Self::Down(reason) => Err(io::Error::other(reason.clone())),
        }
    }
    fn append_all(&mut self, records: &[ck_characters::Character]) -> io::Result<()> {
        // Nothing to publish needs no archive.
        if records.is_empty() {
            return Ok(());
        }
        match self {
            Self::Open(archive) => ck_characters::ArchiveSink::append_all(archive, records),
            Self::Down(reason) => Err(io::Error::other(reason.clone())),
        }
    }
}
/// The life logs of the character storage, or the reason they cannot be opened (every line then fails).
enum Logged {
    Open(ck_characters::LifeLog),
    Down(String),
}
impl Logged {
    fn finish_scope(&mut self) -> Result<(), ck_characters::EventError> {
        match self {
            Self::Open(logs) => logs.finish_scope().map_err(ck_characters::EventError::Log),
            Self::Down(_) => Ok(()),
        }
    }
}
impl ck_characters::LogSink for Logged {
    fn append(&mut self, id: u64, date: GameTime, text: &str) -> io::Result<()> {
        match self {
            Self::Open(logs) => logs.append(id, date, text),
            Self::Down(reason) => Err(io::Error::other(reason.clone())),
        }
    }
}

/// Open hourly storage only when an event actually reads or writes it.
struct DeferredArchive {
    path: PathBuf,
    opened: std::cell::OnceCell<Archived>,
}
impl DeferredArchive {
    fn new(path: &Path) -> Self {
        Self {
            path: path.to_owned(),
            opened: std::cell::OnceCell::new(),
        }
    }
    fn archive(&self) -> &Archived {
        self.opened.get_or_init(|| open_archive(&self.path))
    }
    fn archive_mut(&mut self) -> &mut Archived {
        self.opened.get_or_init(|| open_archive(&self.path));
        self.opened.get_mut().expect("archive initialized")
    }
}
impl ck_characters::ArchiveSink for DeferredArchive {
    fn revision(&self) -> Option<u64> {
        ck_characters::ArchiveSink::revision(self.archive())
    }
    fn append(&mut self, record: &ck_characters::Character) -> io::Result<()> {
        ck_characters::ArchiveSink::append(self.archive_mut(), record)
    }
    fn get(&self, id: u64) -> io::Result<Option<ck_characters::Character>> {
        ck_characters::ArchiveSink::get(self.archive(), id)
    }
    fn children_of(&self, parent: u64) -> io::Result<Vec<u64>> {
        ck_characters::ArchiveSink::children_of(self.archive(), parent)
    }
    fn house_in_use(&self, house: &str) -> io::Result<bool> {
        ck_characters::ArchiveSink::house_in_use(self.archive(), house)
    }
    fn append_all(&mut self, records: &[ck_characters::Character]) -> io::Result<()> {
        if records.is_empty() {
            return Ok(());
        }
        ck_characters::ArchiveSink::append_all(self.archive_mut(), records)
    }
}
struct DeferredLog {
    path: PathBuf,
    opened: Option<Logged>,
}
impl DeferredLog {
    fn new(path: &Path) -> Self {
        Self {
            path: path.to_owned(),
            opened: None,
        }
    }
    fn finish_scope(&mut self) -> Result<(), ck_characters::EventError> {
        self.opened.as_mut().map_or(Ok(()), Logged::finish_scope)
    }
}
impl ck_characters::LogSink for DeferredLog {
    fn append(&mut self, id: u64, date: GameTime, text: &str) -> io::Result<()> {
        let log = self.opened.get_or_insert_with(|| open_logs(&self.path));
        ck_characters::LogSink::append(log, id, date, text)
    }
}

/// The characters of a new game (CK-370): a scenario that ships its real figures (the research and load files [`hashes::figure_files`] names) starts with them, their families, the slots' people and the fifteen years of the burn-in, on its economy: the safety net may
/// raise a pop's dependents, which the start log reports. Any other scenario starts with none.
///
/// # Errors
/// A figures file that cannot be read or does not load, or a refusal of the start: the game does not start.
#[expect(
    clippy::too_many_arguments,
    reason = "the scenario's directory and map, the rules, the economy to start on, where the storage is, the seed, the day and the log"
)]
pub(super) fn new_game_characters(
    directory: &Path,
    scenario: &ck_map::Scenario,
    rules: Option<&Rules>,
    economy: &mut ck_economy::EconomyState,
    storage: &Path,
    seed: u64,
    start: GameTime,
    log: &mut dyn FnMut(Level, String),
) -> Result<(ck_characters::CharacterStore, ck_economy::NamedPeople), String> {
    let figures = hashes::figure_files(directory).map_err(|error| format!("[game] {error}"))?;
    let Some([research, load, houses]) = figures else {
        let characters = ck_characters::CharacterStore::default();
        let named = match rules {
            Some(rules) => initialize_character_cells(rules, economy, &characters, start, log)?,
            None => ck_economy::NamedPeople::new(),
        };
        return Ok((characters, named));
    };
    let rules = rules.ok_or_else(|| {
        format!(
            "[game] scenario `{}` starts with its real figures and needs the shared rules (`game/economy.toml`)",
            scenario.id
        )
    })?;
    let read = |path: &Path| {
        std::fs::read_to_string(path)
            .map_err(|error| format!("[game] cannot read {}: {error}", path.display()))
    };
    let houses = read(&houses)?;
    let data = ck_characters::figures::FigureData::parse(&read(&research)?, &read(&load)?)
        .and_then(|data| data.with_houses(&houses))
        .map_err(|error| format!("[game] scenario `{}`: {error}", scenario.id))?;
    let names = place_names(scenario);
    // Every place is within reach of every other at the start: the relatives of clergy are placed at the nearest place that has a pop for
    // them, however far (CK-370 §3 step 2), and the slots still apply their own reach.
    let reach = marriage_reach(scenario, u64::MAX);
    let mut archive = open_archive(storage);
    let mut logs = open_logs(storage);
    let ledger = ck_characters::Ledger::with_nearby(economy, &reach)
        .with_place_names(&names)
        .with_economy_rules(rules)
        .with_start_safety_net();
    let mut world = ck_characters::World {
        rules: &rules.events,
        personality: &rules.personality,
        genetics: &rules.genetics,
        lifecycle: &rules.lifecycle,
        seed,
        populations: &ledger,
        archive: &mut archive,
        logs: &mut logs,
    };
    let mut characters = ck_characters::CharacterStore::default();
    let report = characters
        .start_768(&mut world, &data, start)
        .map_err(|error| format!("[game] scenario `{}`: {error}", scenario.id))?;
    logs.finish_scope()
        .map_err(|error| format!("[game] scenario `{}`: {error}", scenario.id))?;
    for line in report.lines() {
        log(Level::Info, line);
    }
    let people = initialize_character_cells(rules, economy, &characters, start, log)?;
    characters.mark_opening_population_cells(start);
    Ok((characters, people))
}

/// Split every household into its cells of age and sex with its named people in them, and release the staff that cannot be anonymous.
/// Returns the named people by place and slot.
pub(crate) fn initialize_character_cells(
    rules: &Rules,
    economy: &mut ck_economy::EconomyState,
    characters: &ck_characters::CharacterStore,
    start: GameTime,
    log: &mut dyn FnMut(Level, String),
) -> Result<ck_economy::NamedPeople, String> {
    let mut named = ck_economy::NamedPeople::new();
    let character_cells = characters
        .population_census(start)
        .map_err(|error| format!("[game] character cell: {error}"))?;
    for place in &mut economy.places {
        for slot in 0..place.pops.len() {
            let pop = &mut place.pops[slot];
            let empty = ck_economy::population::Population::default();
            let people = character_cells
                .get(&ck_characters::PopLocator {
                    place: place.id.clone(),
                    slot: u32::try_from(slot)
                        .map_err(|_| "[game] pop slot exceeds u32".to_owned())?,
                })
                .unwrap_or(&empty);
            if people.workers() > pop.workers || people.dependents() > pop.dependents {
                let extra = people
                    .workers()
                    .saturating_sub(pop.workers)
                    .checked_add(people.dependents().saturating_sub(pop.dependents))
                    .ok_or_else(|| "[game] character population overflow".to_owned())?;
                log(
                    Level::Info,
                    format!(
                        "characters stages: pop {}/{} raised by {} for its characters",
                        place.id, slot, extra
                    ),
                );
            }
            pop.cells = ck_economy::population::Population::opening_with_named(
                pop.workers,
                pop.dependents,
                pop.kind == "clergy",
                people,
            )
            .ok_or_else(|| "[game] character population overflow".to_owned())?;
            pop.workers = pop.cells.workers();
            pop.dependents = pop.cells.dependents();
            ck_economy::reconcile_named_staff(rules, place, slot, people)
                .map_err(|error| format!("[game] opening staff: {error}"))?;
            named
                .entry(place.id.clone())
                .or_default()
                .push(people.clone());
        }
    }
    economy
        .finish_provisional_opening()
        .map_err(|error| error.to_string())?;
    let date = start
        .date()
        .map_err(|error| format!("[game] opening date: {error}"))?;
    ck_economy::security::sample_world(rules, economy, (date.year, date.month), &BTreeMap::new())
        .map_err(|error| format!("[game] opening security: {error}"))?;
    Ok(named)
}

/// The house names of the scenario (`houses.toml`, CK-375), for a new game and a loaded one alike: a scenario that ships no figures has none.
///
/// # Errors
/// A figure file that is missing, or a houses file that cannot be read or does not load.
fn load_houses(directory: &Path) -> Result<ck_characters::figures::Houses, String> {
    let Some([_, _, path]) =
        hashes::figure_files(directory).map_err(|error| format!("[game] {error}"))?
    else {
        return Ok(ck_characters::figures::Houses::default());
    };
    let text = std::fs::read_to_string(&path)
        .map_err(|error| format!("[game] cannot read {}: {error}", path.display()))?;
    ck_characters::figures::Houses::parse(&text).map_err(|error| format!("[game] {error}"))
}

/// The place of each slot of the scenario's load file by the slot's key (CK-375): empty for a scenario that ships no figures.
///
/// # Errors
/// A figure file that is missing or does not load.
fn load_slot_locations(directory: &Path) -> Result<BTreeMap<String, String>, String> {
    let Some([_, load, _]) =
        hashes::figure_files(directory).map_err(|error| format!("[game] {error}"))?
    else {
        return Ok(BTreeMap::new());
    };
    let text = std::fs::read_to_string(&load)
        .map_err(|error| format!("[game] cannot read {}: {error}", load.display()))?;
    ck_characters::figures::slot_locations(&text).map_err(|error| format!("[game] {error}"))
}

/// The display names of the scenario's places by id, which the character log lines show for a place.
pub(crate) fn place_names(scenario: &ck_map::Scenario) -> BTreeMap<String, String> {
    scenario
        .locations
        .iter()
        .map(|location| (location.id.clone(), location.name.clone()))
        .collect()
}

/// The English-first name of each of the scenario's places by id: its English name when it has one, else its local name (CK-423). The
/// character views carry the role lines and passion names built with these beside the ones built with [`place_names`], and the UI
/// calls pick between them by the player's choice.
pub(crate) fn english_place_names(scenario: &ck_map::Scenario) -> BTreeMap<String, String> {
    scenario
        .locations
        .iter()
        .map(|location| {
            (
                location.id.clone(),
                location
                    .name_en
                    .clone()
                    .unwrap_or_else(|| location.name.clone()),
            )
        })
        .collect()
}

pub(crate) fn nearby_places(
    scenario: &ck_map::Scenario,
    max_range_m: u32,
) -> BTreeMap<String, Vec<ck_economy::NearbyPlace>> {
    let locations = scenario
        .locations
        .iter()
        .map(|location| (location.id.clone(), location.cell))
        .collect::<Vec<_>>();
    nearby_places_for_locations(&locations, max_range_m)
}

/// The other places within `limit_m` of each place, the limit included, nearest first and ties in scenario order: the great-circle
/// distance on the ground in whole metres between authored positions, as in [`marriage_reach`].
fn sea_neighbours(
    scenario: &ck_map::Scenario,
    limit_m: u32,
) -> BTreeMap<String, Vec<ck_economy::NearbyPlace>> {
    let locations = scenario
        .locations
        .iter()
        .map(|p| (p.id.clone(), p.position))
        .collect::<Vec<_>>();
    sea_neighbours_for_positions(&locations, limit_m)
}

fn sea_neighbours_for_positions(
    locations: &[(String, ck_map::FixedPoint)],
    limit_m: u32,
) -> BTreeMap<String, Vec<ck_economy::NearbyPlace>> {
    let mut result = BTreeMap::new();
    for (index, (id, point)) in locations.iter().enumerate() {
        let mut neighbours = Vec::new();
        for (other_index, (other_id, other)) in locations.iter().enumerate() {
            if index == other_index {
                continue;
            }
            if let Some(metres) = ck_map::great_circle_metres(*point, *other)
                && metres <= u64::from(limit_m)
            {
                neighbours.push((metres, other_index, other_id.clone()));
            }
        }
        neighbours.sort_by_key(|(distance, index, _)| (*distance, *index));
        result.insert(
            id.clone(),
            neighbours
                .into_iter()
                .map(|(metres, _, id)| ck_economy::NearbyPlace {
                    id,
                    distance_m: u32::try_from(metres)
                        .expect("distance is within the u32 metre limit"),
                })
                .collect(),
        );
    }
    result
}

pub(crate) fn max_recruit_range_m(rules: &Rules) -> u32 {
    rules
        .buildings
        .iter()
        .filter_map(|building| building.recruit_range_m)
        // Contract matching and range breaks use the same ground-distance table.
        // Keep enough neighbours even when a contract reaches beyond any job.
        .chain(rules.contract_kinds.iter().filter_map(|kind| {
            kind.range_m
                .map(|range| u32::try_from(range).unwrap_or(u32::MAX))
        }))
        .max()
        .unwrap_or(0)
}

/// The places within `reach_m` of each place, nearest first, by the great-circle distance in whole metres between their authored
/// anchors (CK-366: the marriage pool's reach). The economy's recruitment table is a separate, approximate contract
/// ([`nearby_places`]) and is not used for this.
pub(crate) fn marriage_reach(
    scenario: &ck_map::Scenario,
    reach_m: u64,
) -> BTreeMap<String, Vec<ck_economy::NearbyPlace>> {
    let mut result = BTreeMap::new();
    for (source_index, source) in scenario.locations.iter().enumerate() {
        let mut places = scenario
            .locations
            .iter()
            .enumerate()
            .filter(|(index, _)| *index != source_index)
            .filter_map(|(index, place)| {
                let metres = ck_map::great_circle_metres(source.position, place.position)?;
                (metres <= reach_m).then_some((metres, index, place.id.clone()))
            })
            .collect::<Vec<_>>();
        places.sort_by_key(|(metres, index, _)| (*metres, *index));
        result.insert(
            source.id.clone(),
            places
                .into_iter()
                .filter_map(|(metres, _, id)| {
                    Some(ck_economy::NearbyPlace {
                        id,
                        distance_m: u32::try_from(metres).ok()?,
                    })
                })
                .collect(),
        );
    }
    result
}

/// The visiting radius the neighbour table reads: the rules' (`expedition.visit_radius_m`), or its default where a scenario has no
/// economy rules.
pub(crate) fn visit_radius_m(rules: Option<&Rules>) -> u64 {
    rules.map_or_else(
        || ck_economy::ExpeditionRules::default().visit_radius_m,
        |rules| rules.expedition.visit_radius_m,
    )
}

/// Neighbours trade directly (CK-492, the owner's r204): two places are neighbours when their rounded ground distance is under 4 km,
/// they are joined by land within their two visiting radii (`visit_radius_m`; see [`land_joins`]) and neither is an island place, one
/// the network gives an access entry because it is reached only by water. The table is worked once from the map, the network and the
/// places; the relation is symmetric and not passed on.
pub(crate) fn trade_neighbours(
    scenario: &ck_map::Scenario,
    visit_radius_m: u64,
) -> BTreeMap<String, Vec<ck_economy::NearbyPlace>> {
    let mut table = marriage_reach(scenario, 3_999);
    let islands: std::collections::BTreeSet<&str> = scenario
        .network
        .as_ref()
        .map(|network| network.access.iter().map(|a| a.place.as_str()).collect())
        .unwrap_or_default();
    let places: BTreeMap<&str, &ck_map::Location> = scenario
        .locations
        .iter()
        .map(|place| (place.id.as_str(), place))
        .collect();
    let map = &scenario.map.data;
    let is_land = |cell: ck_map::Cell| {
        map.crop.contains(cell) && {
            let column = i64::from(cell.x) - i64::from(map.crop.origin.x);
            let row = i64::from(cell.y) - i64::from(map.crop.origin.y);
            usize::try_from(row * i64::from(map.crop.width) + column)
                .ok()
                .and_then(|index| map.cells.get(index))
                .is_some_and(|surface| matches!(surface, ck_map::Surface::Land { .. }))
        }
    };
    for (id, adjacent) in &mut table {
        adjacent.retain(|other| {
            let (Some(first), Some(second)) =
                (places.get(id.as_str()), places.get(other.id.as_str()))
            else {
                return false;
            };
            !islands.contains(id.as_str())
                && !islands.contains(other.id.as_str())
                && land_joins(
                    (first.cell, first.position),
                    (second.cell, second.position),
                    visit_radius_m,
                    is_land,
                )
        });
    }
    table
}

/// Whether a chain of land cells joins two places inside their two visiting radii (CK-492 rule 1): cells that are not sea or lake, each
/// sharing a side with the next (a corner does not join), from the cell holding one place's centre to the cell holding the other's,
/// every cell with its centre within `radius_m` of one place's authored point or the other's. A river is not water here.
fn land_joins(
    first: (ck_map::Cell, ck_map::FixedPoint),
    second: (ck_map::Cell, ck_map::FixedPoint),
    radius_m: u64,
    is_land: impl Fn(ck_map::Cell) -> bool,
) -> bool {
    let half = ck_map::FIXED_PER_CELL / 2;
    let centre = |cell: ck_map::Cell| {
        Some(ck_map::FixedPoint {
            x: i32::try_from(i64::from(cell.x) * ck_map::FIXED_PER_CELL + half).ok()?,
            y: i32::try_from(i64::from(cell.y) * ck_map::FIXED_PER_CELL + half).ok()?,
        })
    };
    let usable = |cell: ck_map::Cell| {
        is_land(cell)
            && centre(cell).is_some_and(|point| {
                [first.1, second.1].into_iter().any(|place| {
                    ck_map::great_circle_metres(point, place).is_some_and(|m| m <= radius_m)
                })
            })
    };
    if !usable(first.0) || !usable(second.0) {
        return false;
    }
    let mut seen = std::collections::BTreeSet::from([first.0]);
    let mut queue = VecDeque::from([first.0]);
    while let Some(cell) = queue.pop_front() {
        if cell == second.0 {
            return true;
        }
        for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
            let next = ck_map::Cell {
                x: cell.x + dx,
                y: cell.y + dy,
            };
            if usable(next) && seen.insert(next) {
                queue.push_back(next);
            }
        }
    }
    false
}

fn nearby_places_for_locations(
    locations: &[(String, ck_map::Cell)],
    max_range_m: u32,
) -> BTreeMap<String, Vec<ck_economy::NearbyPlace>> {
    let mut result = BTreeMap::new();
    for (source_index, (source_id, source_cell)) in locations.iter().enumerate() {
        let mut destinations = locations
            .iter()
            .enumerate()
            .filter(|(index, _)| *index != source_index)
            .filter_map(|(index, (destination_id, destination_cell))| {
                let distance_m = ground_distance_m(*source_cell, *destination_cell)?;
                (distance_m <= u64::from(max_range_m)).then_some((
                    distance_m,
                    index,
                    destination_id.clone(),
                ))
            })
            .collect::<Vec<_>>();
        destinations.sort_by_key(|(distance_m, index, _)| (*distance_m, *index));
        result.insert(
            source_id.clone(),
            destinations
                .into_iter()
                .map(|(distance_m, _, id)| ck_economy::NearbyPlace {
                    id,
                    distance_m: u32::try_from(distance_m)
                        .expect("distance is bounded by the u32 maximum range"),
                })
                .collect(),
        );
    }
    result
}

pub(crate) fn ground_distance_m(first: ck_map::Cell, second: ck_map::Cell) -> Option<u64> {
    let dx = i64::from(first.x) - i64::from(second.x);
    let dy = i64::from(first.y) - i64::from(second.y);
    let squared = u128::try_from(
        i128::from(dx)
            .checked_mul(i128::from(dx))?
            .checked_add(i128::from(dy).checked_mul(i128::from(dy))?)?,
    )
    .ok()?;
    let cell_distance = u64::try_from(squared.isqrt()).ok()?;
    let midpoint_row = (i64::from(first.y) + i64::from(second.y)).div_euclid(2);
    let scale = u64::from(ck_map::ground_scale_for_row(midpoint_row));
    cell_distance
        .checked_mul(839)?
        .checked_mul(scale)
        .map(|scaled| scaled / 65_536)
}

pub(crate) fn register_gameplay_lua_callbacks(
    scheduler: &mut Scheduler<GameState>,
    gameplay: &Arc<Gameplay>,
) {
    let monthly = Arc::clone(gameplay);
    scheduler
        .register(
            "gameplay.on_month",
            Cadence::Daily { hour: ECONOMY_HOUR },
            move |_, tick| {
                if tick.date().day != 1 {
                    return Ok(());
                }
                monthly
                    .call("on_month", tick.date(), tick.time())
                    .map_err(io::Error::other)
                    .map_err(|error| Box::new(error) as Box<dyn std::error::Error + Send + Sync>)
            },
        )
        .expect("the gameplay monthly system name is unique");
    let daily = Arc::clone(gameplay);
    scheduler
        .register(
            "gameplay.on_day",
            Cadence::Daily { hour: ECONOMY_HOUR },
            move |_, tick| {
                daily
                    .call("on_day", tick.date(), tick.time())
                    .map_err(io::Error::other)
                    .map_err(|error| Box::new(error) as Box<dyn std::error::Error + Send + Sync>)
            },
        )
        .expect("the gameplay daily system name is unique");
}

#[cfg(test)]
mod nearby_place_tests {
    use super::{
        ground_distance_m, marriage_reach, max_recruit_range_m, nearby_places,
        nearby_places_for_locations, sea_neighbours_for_positions,
    };
    use ck_map::Cell;
    use std::{collections::BTreeMap, path::Path};

    #[test]
    fn named_place_index_matches_first_linear_match() {
        let rules = ck_economy::fixtures::shipped();
        let mut first = ck_economy::fixtures::place(&rules, 0);
        first.id = "duplicate".into();
        let mut second = ck_economy::fixtures::place(&rules, 1);
        second.id = "duplicate".into();
        let mut third = ck_economy::fixtures::place(&rules, 0);
        third.id = "other".into();
        let places = [first, second, third];
        let index = super::first_places_by_id(&places);
        for key in ["duplicate", "other", "missing"] {
            let expected = places.iter().find(|place| place.id == key);
            let actual = index.get(key).copied();
            assert_eq!(actual, expected);
            if let (Some(actual), Some(expected)) = (actual, expected) {
                assert!(std::ptr::eq(actual, expected));
            }
        }
    }

    #[test]
    fn sea_neighbours_use_exact_authored_positions_and_an_inclusive_limit() {
        // At 53.4 degrees north 100 cells (83,900 m on the projected map) are 50,023 m on the ground and 60 cells are 30,014 m.
        let source = ck_map::project(53.4, -6.0).expect("a real position");
        let east = |fixed: i32| ck_map::FixedPoint {
            x: source.x + fixed,
            y: source.y,
        };
        let positions = vec![
            ("source".to_owned(), source),
            // A metre past "east", in the same cell.
            ("beyond".to_owned(), east(100 * 32_768 + 66)),
            ("east".to_owned(), east(100 * 32_768)),
            ("west".to_owned(), east(-100 * 32_768)),
            ("near".to_owned(), east(60 * 32_768)),
        ];
        assert_eq!(
            ck_map::cell_of(positions[1].1),
            ck_map::cell_of(positions[2].1)
        );
        let sea = sea_neighbours_for_positions(&positions, 50_023);
        assert_eq!(
            sea["source"]
                .iter()
                .map(|p| (p.id.as_str(), p.distance_m))
                .collect::<Vec<_>>(),
            [("near", 30_014), ("east", 50_023), ("west", 50_023)],
            "nearest first, a tie in scenario order"
        );
    }

    #[test]
    fn the_scenarios_place_names_reach_the_character_passes_by_id() {
        let directory =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/scenarios/ireland-768");
        let scenario = ck_map::load_scenario(&directory).expect("Ireland scenario loads");
        let names = super::place_names(&scenario);
        assert_eq!(names["armagh"], "Ard Mhacha");
        assert_eq!(names.len(), scenario.locations.len());
    }

    /// The shipped Ireland scenario's English names (CK-423): the four places the hand check could not find, the fallback for a place with
    /// none, and the local names the character log prose is written with.
    #[test]
    fn ireland_has_english_names_where_one_is_established_and_the_log_names_stay_local() {
        let directory =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/scenarios/ireland-768");
        let scenario = ck_map::load_scenario(&directory).expect("Ireland scenario loads");
        let english = |id: &str| {
            scenario
                .locations
                .iter()
                .find(|location| location.id == id)
                .unwrap_or_else(|| panic!("{id} is shipped"))
                .name_en
                .as_deref()
        };
        for (id, name) in [
            ("armagh", "Armagh"),
            ("bangor", "Bangor"),
            ("birr", "Birr"),
            ("cork", "Cork"),
            ("skellig_michael", "Skellig Michael"),
            // From the CK-423 review: sites a first pass missed or named for another monument.
            ("rathmore", "Rathmore"),
            ("aidne_seat", "Rath Durlais"),
            ("dun_ailinne", "Dun Aillinne"),
            ("ui_maine_seat", "Dunamon"),
        ] {
            assert_eq!(english(id), Some(name), "{id}");
        }
        // A people's seat has no established English place name, and gets none: nothing is invented.
        assert_eq!(english("cairpre_seat"), None);
        let without: Vec<&str> = scenario
            .locations
            .iter()
            .filter(|location| location.name_en.is_none())
            .map(|location| location.id.as_str())
            .collect();
        assert_eq!(
            without,
            [
                "carraig_aille",
                "tir_amalgaid",
                "corco_modruad",
                "tethbae_seat",
                "cairpre_seat",
                "loegaire_seat",
                "uliathain_seat",
                "ciarraige_seat",
            ]
        );
        // Both maps are by id over every place: the English-first one falls back to the local name, and the one the log prose uses
        // is the local name whatever the English name is.
        let local = super::place_names(&scenario);
        let first = super::english_place_names(&scenario);
        assert_eq!(local["birr"], "Biorra");
        assert_eq!(first["birr"], "Birr");
        assert_eq!(local["cairpre_seat"], first["cairpre_seat"]);
        assert_eq!(first.len(), scenario.locations.len());
        for location in &scenario.locations {
            assert_eq!(local[&location.id], location.name);
            assert_eq!(
                first[&location.id],
                location.name_en.as_ref().unwrap_or(&location.name).as_str()
            );
        }
    }

    #[test]
    fn trade_neighbours_are_symmetric_pairs_strictly_inside_four_kilometres() {
        let directory =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/scenarios/ireland-768");
        let scenario = ck_map::load_scenario(&directory).expect("Ireland scenario loads");
        let neighbours = super::trade_neighbours(&scenario, 2_000);
        let count: usize = neighbours.values().map(Vec::len).sum();
        assert_eq!(count, 20, "ten pairs");
        for (id, adjacent) in &neighbours {
            for other in adjacent {
                assert!(other.distance_m < 4_000);
                assert!(
                    neighbours[&other.id]
                        .iter()
                        .any(|back| back.id == *id && back.distance_m == other.distance_m)
                );
            }
        }
    }

    /// CK-492: of the eleven shipped pairs under 4 km apart, the ten joined by land stay neighbours; Inisfallen, an island place across
    /// water from the Loch Léin seat, is a neighbour of no place.
    #[test]
    fn of_the_eleven_shipped_pairs_only_inisfallen_and_the_loch_lein_seat_are_no_longer_neighbours()
    {
        let directory =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/scenarios/ireland-768");
        let scenario = ck_map::load_scenario(&directory).expect("Ireland scenario loads");
        let straight = marriage_reach(&scenario, 3_999);
        let joined = super::trade_neighbours(&scenario, 2_000);
        let pairs = |table: &BTreeMap<String, Vec<ck_economy::NearbyPlace>>| {
            table
                .iter()
                .flat_map(|(id, near)| near.iter().map(move |other| (id.clone(), other.id.clone())))
                .collect::<std::collections::BTreeSet<_>>()
        };
        let (before, after) = (pairs(&straight), pairs(&joined));
        assert_eq!(before.len(), 22, "eleven pairs under 4 km");
        let lost: Vec<_> = before.difference(&after).cloned().collect();
        assert_eq!(
            lost,
            [
                ("inisfallen".to_owned(), "locha_lein".to_owned()),
                ("locha_lein".to_owned(), "inisfallen".to_owned()),
            ]
        );
        assert!(after.is_subset(&before));
        for place in ["inisfallen", "locha_lein"] {
            let distances = |table: &BTreeMap<String, Vec<ck_economy::NearbyPlace>>| {
                table[place]
                    .iter()
                    .filter(|other| !matches!(other.id.as_str(), "inisfallen" | "locha_lein"))
                    .map(|other| (other.id.clone(), other.distance_m))
                    .collect::<Vec<_>>()
            };
            assert_eq!(distances(&joined), distances(&straight), "{place}");
        }
    }
    #[test]
    fn ireland_island_monasteries_reach_their_ground_distance_neighbours() {
        let directory =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/scenarios/ireland-768");
        let scenario = ck_map::load_scenario(&directory).expect("Ireland scenario loads");
        let nearby = nearby_places(&scenario, 100_000);

        let skellig = &nearby["skellig_michael"];
        assert_eq!(
            skellig
                .iter()
                .take(2)
                .map(|place| place.id.as_str())
                .collect::<Vec<_>>(),
            ["illaunloughan", "church_island_valentia"]
        );
        for id in ["inisfallen", "ardfert"] {
            let place = skellig.iter().find(|place| place.id == id).unwrap();
            assert!(place.distance_m <= 100_000);
            assert!(place.distance_m > 30_000);
        }

        let inishmurray = &nearby["inishmurray"];
        let drumcliff = inishmurray
            .iter()
            .find(|place| place.id == "drumcliff")
            .expect("Drumcliff is inside the 100 km list");
        assert!(drumcliff.distance_m <= 30_000);

        // The sea links the disease pass reads, measured on the ground too.
        let seas = super::JointMaps::new(&scenario).seas;
        for (from, to) in [("bangor", "lusk"), ("lusk", "bangor")] {
            let link = seas[from].iter().find(|place| place.id == to);
            let metres = link.expect("within 200 km on the ground").distance_m;
            assert!((129_900..=129_950).contains(&metres), "{metres}");
        }
        assert!(seas.values().flatten().all(|p| p.distance_m <= 200_000));
    }

    #[test]
    fn ground_neighbour_table_covers_contract_range_beyond_hiring() {
        let mut rules = ck_economy::fixtures::shipped();
        let hiring = max_recruit_range_m(&rules);
        let contract_range = hiring.checked_add(10_000).unwrap();
        rules.contract_kinds[0].range_m = Some(u64::from(contract_range));
        assert_eq!(max_recruit_range_m(&rules), contract_range);
    }

    #[test]
    fn nearby_distances_use_ground_scale_and_inclusive_range() {
        let source = Cell { x: 0, y: 15_777 };
        let locations = vec![
            ("source".to_owned(), source),
            ("farm-in".to_owned(), Cell { x: 58, y: 15_777 }),
            ("farm-out".to_owned(), Cell { x: 59, y: 15_777 }),
            ("house-in".to_owned(), Cell { x: 193, y: 15_777 }),
            ("house-out".to_owned(), Cell { x: 194, y: 15_777 }),
            ("middle".to_owned(), Cell { x: 145, y: 15_777 }),
        ];
        assert_eq!(ground_distance_m(source, locations[1].1), Some(29_959));
        assert_eq!(ground_distance_m(source, locations[2].1), Some(30_475));
        assert_eq!(ground_distance_m(source, locations[3].1), Some(99_692));
        assert_eq!(ground_distance_m(source, locations[4].1), Some(100_208));
        assert_eq!(ground_distance_m(source, locations[5].1), Some(74_898));

        let farm_range = nearby_places_for_locations(&locations, 30_000);
        let farm_ids = farm_range["source"]
            .iter()
            .map(|place| place.id.as_str())
            .collect::<Vec<_>>();
        assert!(farm_ids.contains(&"farm-in"));
        assert!(!farm_ids.contains(&"farm-out"));
        assert!(!farm_ids.contains(&"house-in"));

        let monastery_range = nearby_places_for_locations(&locations, 100_000);
        let monastery_ids = monastery_range["source"]
            .iter()
            .map(|place| place.id.as_str())
            .collect::<Vec<_>>();
        assert!(monastery_ids.contains(&"house-in"));
        assert!(!monastery_ids.contains(&"house-out"));
        assert_eq!(monastery_ids.first(), Some(&"farm-in"));
    }

    #[test]
    fn ground_nearest_order_wins_over_cell_distance_and_ties_use_file_order() {
        let source = Cell { x: 0, y: 15_777 };
        let south = Cell { x: 0, y: 15_875 };
        let north = Cell { x: 0, y: 15_678 };
        assert_eq!(ground_distance_m(source, north), Some(50_872));
        assert_eq!(ground_distance_m(source, south), Some(50_878));
        let locations = vec![
            ("source".to_owned(), source),
            ("south-first".to_owned(), south),
            ("north-second".to_owned(), north),
            ("tie-first".to_owned(), Cell { x: 2, y: 15_777 }),
            ("tie-second".to_owned(), Cell { x: -2, y: 15_777 }),
        ];
        let nearby = nearby_places_for_locations(&locations, 100_000);
        let ids = nearby["source"]
            .iter()
            .map(|place| place.id.as_str())
            .collect::<Vec<_>>();
        let north_index = ids.iter().position(|id| *id == "north-second").unwrap();
        let south_index = ids.iter().position(|id| *id == "south-first").unwrap();
        assert!(
            north_index < south_index,
            "ground distance sorts before file order"
        );
        let tie_first_index = ids.iter().position(|id| *id == "tie-first").unwrap();
        let tie_second_index = ids.iter().position(|id| *id == "tie-second").unwrap();
        assert!(
            tie_first_index < tie_second_index,
            "equal distances keep file order"
        );
    }

    #[test]
    fn the_marriage_reach_is_the_great_circle_distance_between_the_authored_anchors() {
        let scenario = ck_map::load_scenario(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/scenarios/ireland-768"),
        )
        .expect("shipped scenario");
        let between = |reach: &BTreeMap<String, Vec<ck_economy::NearbyPlace>>, a: &str, b: &str| {
            reach[a]
                .iter()
                .find(|place| place.id == b)
                .map(|place| place.distance_m)
        };
        // Lorrha and Inisfallen are 150,704 m apart on the sphere between their authored points: out of a 150 km reach, though the
        // economy's approximate ground distance (a separate contract) puts them inside it.
        let near = marriage_reach(&scenario, 150_000);
        assert_eq!(between(&near, "lorrha", "inisfallen"), None);
        assert_eq!(between(&near, "inisfallen", "lorrha"), None);
        let wide = marriage_reach(&scenario, 200_000);
        let metres = between(&wide, "lorrha", "inisfallen").expect("within 200 km");
        assert!((150_600..=150_800).contains(&metres), "{metres}");
        assert_eq!(between(&wide, "inisfallen", "lorrha"), Some(metres));
        // Nearest first, every distance within the reach, and no place is near itself.
        for (place, others) in &wide {
            assert!(
                others
                    .windows(2)
                    .all(|pair| pair[0].distance_m <= pair[1].distance_m)
            );
            assert!(
                others
                    .iter()
                    .all(|other| other.distance_m <= 200_000 && other.id != *place)
            );
        }
    }
}

#[cfg(test)]
mod neighbour_land_tests {
    use ck_map::Cell;

    /// A fixture map for the rule of CK-492: rows of text, `.` land, `~` water (sea or lake alike to the rule), at the Ireland latitude
    /// where a cell is about 555 m on the ground; a place's cell is the `A` or `B`, and its authored point the middle of that cell.
    struct Grid(Vec<Vec<u8>>);

    impl Grid {
        fn new(rows: &[&str]) -> Self {
            Self(rows.iter().map(|row| row.bytes().collect()).collect())
        }

        fn cell(&self, mark: u8) -> Cell {
            for (y, row) in self.0.iter().enumerate() {
                if let Some(x) = row.iter().position(|byte| *byte == mark) {
                    return Cell {
                        x: 22_000 + i32::try_from(x).unwrap(),
                        y: 15_000 + i32::try_from(y).unwrap(),
                    };
                }
            }
            panic!("no {mark}");
        }

        fn land(&self, cell: Cell) -> bool {
            let (x, y) = (cell.x - 22_000, cell.y - 15_000);
            usize::try_from(y)
                .ok()
                .and_then(|y| self.0.get(y))
                .and_then(|row| usize::try_from(x).ok().and_then(|x| row.get(x)))
                .is_some_and(|byte| *byte != b'~')
        }

        fn point(&self, mark: u8) -> (Cell, ck_map::FixedPoint) {
            let cell = self.cell(mark);
            let at = |value: i32| value * 32_768 + 16_384;
            (
                cell,
                ck_map::FixedPoint {
                    x: at(cell.x),
                    y: at(cell.y),
                },
            )
        }

        fn joined(&self, radius_m: u64) -> bool {
            let (a, b) = (self.point(b'A'), self.point(b'B'));
            let forward = super::land_joins(a, b, radius_m, |cell| self.land(cell));
            assert_eq!(
                forward,
                super::land_joins(b, a, radius_m, |cell| self.land(cell)),
                "the relation is symmetric"
            );
            forward
        }
    }

    const BAND: &str = ".............";

    /// two places six cells apart (3.3 km) with plain land between them: neighbours.
    #[test]
    fn two_places_three_kilometres_apart_with_land_between_inside_the_radii_are_neighbours() {
        let grid = Grid::new(&[BAND, BAND, "...A......B..", BAND, BAND]);
        let (a, b) = (grid.point(b'A'), grid.point(b'B'));
        let metres = ck_map::great_circle_metres(a.1, b.1).unwrap();
        assert!((3_000..3_500).contains(&metres), "{metres} m");
        assert!(grid.joined(2_000));
    }

    /// A lake that fills the gap inside the radii, with land beyond them that joins the two only by a way round: not neighbours.
    #[test]
    fn a_lake_filling_the_gap_inside_the_radii_leaves_a_way_round_outside_them_no_join() {
        // The lake column is as tall as the two circles are at the middle (a radius of 2 km is about four cells; seven rows hold it);
        // the land above and below it lies outside both circles.
        let mut rows = vec![BAND.to_owned(); 13];
        rows[6] = "...A......B..".to_owned();
        for row in &mut rows[2..11] {
            row.replace_range(5..8, "~~~");
        }
        rows[6].replace_range(5..8, "~~~");
        let grid = Grid::new(&rows.iter().map(String::as_str).collect::<Vec<_>>());
        assert!(!grid.joined(2_000), "the way round lies outside the radii");
        // The same map with a wider reach has the way round inside the circles: joined.
        assert!(grid.joined(20_000));
        // And a gap in the lake inside the radii joins them.
        let mut open = rows.clone();
        open[6].replace_range(5..8, "...");
        assert!(Grid::new(&open.iter().map(String::as_str).collect::<Vec<_>>()).joined(2_000));
    }

    /// Land that touches only at a cell's corner is not a chain: cells must share a side.
    #[test]
    fn a_chain_that_touches_only_at_a_corner_does_not_join() {
        let grid = Grid::new(&[
            "~~~~~~~~~~~~~",
            "~A~~~~~~~~~~~",
            "~~.~~~~~~~~~~",
            "~~~.~~~~~~~~~",
            "~~~~.~~~~~~~~",
            "~~~~~.~~~~~~~",
            "~~~~~~.~~~~~~",
            "~~~~~~~B~~~~~",
        ]);
        assert!(!grid.joined(5_000));
        let sided = Grid::new(&[
            "~~~~~~~~~~~~~",
            "~A~~~~~~~~~~~",
            "~..~~~~~~~~~~",
            "~~..~~~~~~~~~",
            "~~~..~~~~~~~~",
            "~~~~..~~~~~~~",
            "~~~~~..~~~~~~",
            "~~~~~~.B~~~~~",
        ]);
        assert!(sided.joined(5_000));
    }

    /// A river is a line on the map and not a water cell, so it does not break a chain: rivers drawn across the straight way between
    /// each shipped pair change nothing, and the fixture's land stays joined.
    #[test]
    fn a_river_between_two_places_does_not_stop_them_being_neighbours() {
        let grid = Grid::new(&[BAND, "...A......B..", BAND]);
        assert!(grid.joined(2_000));
        let directory = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../assets/scenarios/ireland-768");
        let mut scenario = ck_map::load_scenario(&directory).expect("Ireland scenario loads");
        let before = super::trade_neighbours(&scenario, 2_000);
        let across = scenario
            .locations
            .iter()
            .flat_map(|a| {
                scenario
                    .locations
                    .iter()
                    .filter(move |b| a.id < b.id)
                    .map(move |b| {
                        let mid = |p: i32, q: i32| {
                            i32::try_from(i64::from(p).midpoint(i64::from(q))).unwrap()
                        };
                        let (x, y) = (
                            mid(a.position.x, b.position.x),
                            mid(a.position.y, b.position.y),
                        );
                        let reach = 8 * 32_768;
                        ck_map::RiverLine {
                            points: vec![
                                ck_map::FixedPoint {
                                    x: x - reach,
                                    y: y + reach,
                                },
                                ck_map::FixedPoint {
                                    x: x + reach,
                                    y: y - reach,
                                },
                            ],
                        }
                    })
            })
            .collect::<Vec<_>>();
        assert!(!across.is_empty());
        scenario.map.rivers.extend(across);
        assert_eq!(super::trade_neighbours(&scenario, 2_000), before);
    }
}

#[cfg(test)]
mod island_neighbour_tests {
    use super::trade_neighbours;
    use std::path::Path;

    /// CK-492 rule 1: a place with an access entry (offshore at all tides or at high tide) is no neighbour, even where the map shows its
    /// cell sharing a side with the shore's. Inisfallen's cell does share a side with the shore's (an owner edit made it so): with its
    /// entry taken away the pair is a neighbour pair again, so the access entry is what separates it.
    #[test]
    fn a_place_with_an_access_entry_is_no_neighbour_though_its_cell_shares_a_side_with_the_shore() {
        let directory =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/scenarios/ireland-768");
        let mut scenario = ck_map::load_scenario(&directory).expect("Ireland scenario loads");
        let has = |table: &std::collections::BTreeMap<String, Vec<ck_economy::NearbyPlace>>| {
            table["inisfallen"]
                .iter()
                .any(|other| other.id == "locha_lein")
        };
        assert!(!has(&trade_neighbours(&scenario, 2_000)));
        let network = scenario.network.as_mut().expect("the network");
        assert!(network.access.iter().any(|a| a.place == "inisfallen"));
        network.access.retain(|a| a.place != "inisfallen");
        assert!(
            has(&trade_neighbours(&scenario, 2_000)),
            "without the entry the map alone joins them"
        );
    }
}

#[cfg(test)]
#[path = "setup_trade_tests.rs"]
mod trade_tests;

#[cfg(test)]
pub(super) mod stretch_save_tests {
    use super::*;
    use crate::game::{controls::Control, core::Message, stretch::StretchState};
    use std::{
        collections::BTreeMap,
        fs,
        sync::{Arc, Mutex},
        time::Duration,
    };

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
        use super::super::history::{MonthRecord, PlaceRecord, Recorder};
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

    #[test]
    // Long run: selected by app.long.
    fn app_long_recovered_history_preserves_opening_month_seed_warning() {
        let dir = crate::testing::Dir::new();
        let game = GameConfig {
            scenario: Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../assets/scenarios/ireland-768"),
            saves: dir.0.join("saves"),
            events_fixture: None,
        };
        let new_game = || {
            prepare(
                &Request {
                    game: &game,
                    vms: &[],
                    load: None,
                    seed: Some(42),
                },
                || Ok(42),
                &mut |_, _| {},
            )
            .unwrap()
        };
        let quiet = || Outputs {
            log: Box::new(|_, _| {}),
            publish: Box::new(|_| {}),
            fail: Box::new(|e| panic!("{e}")),
        };
        let source = new_game();
        assert_eq!(
            (source.scenario.start.year, source.scenario.start.month),
            (768, 10)
        );
        let path = super::super::saves::quicksave_path(&game.saves);
        fs::create_dir_all(path.parent().unwrap()).unwrap();

        let nov_15 = Date {
            year: 768,
            month: 11,
            day: 15,
            hour: 13,
        };
        let dec_1 = Date {
            year: 768,
            month: 12,
            day: 1,
            hour: 13,
        };
        write_save_without_history(&source, &path, nov_15, true);

        let mut loaded = prepare(
            &Request {
                game: &game,
                vms: &[],
                load: Some(&path),
                seed: None,
            },
            || Ok(42),
            &mut |_, _| {},
        )
        .unwrap();
        assert_eq!(loaded.simulation.date().unwrap(), nov_15);
        let index =
            super::super::history::Index::decode(&loaded.history.trailer().unwrap()).unwrap();
        assert_eq!(index.origin, (768, 11));

        let build_view = view_builder(loaded.view_wiring());
        let dec_view = build_view(loaded.simulation.state(), dec_1);
        let (_, dec_food) = first_place_and_pop_food(&dec_view);
        assert!(dec_food.month_closed);
        assert_eq!(dec_food.month_date, Some((768, 11)));
        assert!(!dec_food.month_includes_seed);

        let loaded_core = test_core(loaded, game.saves.clone(), quiet());
        let nov_snap = loaded_core.snapshot();
        let (_, nov_food) = first_place_and_pop_food(nov_snap.economy.as_ref().unwrap());
        assert!(nov_food.month_closed);
        assert_eq!(nov_food.month_date, Some((768, 10)));
        assert!(nov_food.month_includes_seed);

        // Second real load path: live Quickload of the history-less November and December saves,
        // plus a pre-first-rollover Nov 1 06:00 reload whose unclosed buckets remain Oct 768.
        let mut live = test_core(new_game(), game.saves.clone(), quiet());
        live.dispatch(Message::Control(Control::Quickload), Duration::ZERO);
        let quick_nov = live.snapshot();
        assert_eq!(quick_nov.date, nov_15);
        let (_, quick_nov_food) = first_place_and_pop_food(quick_nov.economy.as_ref().unwrap());
        assert_eq!(quick_nov_food.month_date, Some((768, 10)));
        assert!(quick_nov_food.month_includes_seed);

        live.dispatch(Message::Control(Control::Quicksave), Duration::ZERO);
        let saved = fs::read(&path).unwrap();
        let len = usize::try_from(u64::from_le_bytes(
            saved[saved.len() - 16..saved.len() - 8].try_into().unwrap(),
        ))
        .unwrap();
        let live_index =
            super::super::history::Index::decode(&saved[saved.len() - 16 - len..]).unwrap();
        assert_eq!(live_index.origin, (768, 11));

        write_save_without_history(&source, &path, dec_1, true);
        live.dispatch(Message::Control(Control::Quickload), Duration::ZERO);
        let quick_dec = live.snapshot();
        assert_eq!(quick_dec.date, dec_1);
        let (_, quick_dec_food) = first_place_and_pop_food(quick_dec.economy.as_ref().unwrap());
        assert!(quick_dec_food.month_closed);
        assert_eq!(quick_dec_food.month_date, Some((768, 11)));
        assert!(!quick_dec_food.month_includes_seed);

        assert_pre_rollover_reload_keeps_opening_month_label(&source, &path, &mut live);
        assert_quickload_restores_the_saved_food_anchor(&source, &path, &game.saves, live);
    }

    #[test]
    fn damaged_history_loads_through_both_real_paths() {
        use sha2::{Digest, Sha256};
        let dir = crate::testing::Dir::new();
        let (game, prepared) = fixture(&dir.0);
        let expected_date = prepared.simulation.date().unwrap();
        let mut original = test_core_running(
            prepared,
            game.saves.clone(),
            Outputs {
                log: Box::new(|_, _| {}),
                publish: Box::new(|_| {}),
                fail: Box::new(|e| panic!("{e}")),
            },
        );
        original.dispatch(Message::Control(Control::Quicksave), Duration::ZERO);
        let path = super::super::saves::quicksave_path(&game.saves);
        let bytes = fs::read(&path).unwrap();
        let length = usize::try_from(u64::from_le_bytes(
            bytes[bytes.len() - 16..bytes.len() - 8].try_into().unwrap(),
        ))
        .unwrap();
        let start = bytes.len() - 16 - length;
        let original_index = super::super::history::Index::decode(&bytes[start..]).unwrap();
        let mut variants = vec![bytes[..start].to_vec(), bytes[..bytes.len() - 1].to_vec()];
        let mut damaged = bytes.clone();
        damaged[start + 20] ^= 1;
        variants.push(damaged);
        let mut unknown = bytes.clone();
        unknown[start + 8] = 2;
        let hash_at = bytes.len() - 16 - 32;
        let hash = Sha256::digest(&unknown[start..hash_at]);
        unknown[hash_at..hash_at + 32].copy_from_slice(&hash);
        variants.push(unknown);
        let mut garbage = bytes[..start].to_vec();
        garbage.extend_from_slice(b"garbage after end");
        variants.push(garbage);
        for variant in variants {
            fs::write(&path, variant).unwrap();
            let messages = Arc::new(Mutex::new(Vec::<String>::new()));
            let recorded = Arc::clone(&messages);
            let mut loaded = prepare(
                &Request {
                    game: &game,
                    vms: &[],
                    load: Some(&path),
                    seed: None,
                },
                || Ok(42),
                &mut |_, text| recorded.lock().unwrap().push(text.clone()),
            )
            .unwrap();
            assert_eq!(loaded.simulation.date().unwrap(), expected_date);
            let index =
                super::super::history::Index::decode(&loaded.history.trailer().unwrap()).unwrap();
            assert_ne!(index.campaign, original_index.campaign);
            assert!(index.years.is_empty());
            assert_eq!(index.origin, (expected_date.year, expected_date.month));
            assert!(
                messages
                    .lock()
                    .unwrap()
                    .iter()
                    .all(|line| !line.to_lowercase().contains("history"))
            );
            let (_, fresh) = fixture(&dir.0);
            let recorded = Arc::clone(&messages);
            let mut playing = test_core_running(
                fresh,
                game.saves.clone(),
                Outputs {
                    log: Box::new(move |_, text| recorded.lock().unwrap().push(text.clone())),
                    publish: Box::new(|_| {}),
                    fail: Box::new(|e| panic!("{e}")),
                },
            );
            playing.step_for_tests();
            playing.dispatch(Message::Control(Control::Quickload), Duration::ZERO);
            assert_eq!(playing.date(), expected_date);
            playing.dispatch(Message::Control(Control::Quicksave), Duration::ZERO);
            let saved = fs::read(&path).unwrap();
            let length = usize::try_from(u64::from_le_bytes(
                saved[saved.len() - 16..saved.len() - 8].try_into().unwrap(),
            ))
            .unwrap();
            let index =
                super::super::history::Index::decode(&saved[saved.len() - 16 - length..]).unwrap();
            assert_ne!(index.campaign, original_index.campaign);
            assert!(index.years.is_empty());
            assert_eq!(index.origin, (expected_date.year, expected_date.month));
            assert!(
                messages
                    .lock()
                    .unwrap()
                    .iter()
                    .all(|line| !line.to_lowercase().contains("history"))
            );
        }
    }

    #[test]
    fn changing_campaign_after_prefix_makes_a_gap_on_both_load_paths() {
        let dir = crate::testing::Dir::new();
        let (game, prepared) = fixture(&dir.0);
        let date = prepared.simulation.date().unwrap();
        let outputs = || Outputs {
            log: Box::new(|_, _| {}),
            publish: Box::new(|_| {}),
            fail: Box::new(|e| panic!("{e}")),
        };
        let mut source = test_core_running(prepared, game.saves.clone(), outputs());
        source.dispatch(Message::Control(Control::Quicksave), Duration::ZERO);
        let path = super::super::saves::quicksave_path(&game.saves);
        let bytes = fs::read(&path).unwrap();
        let len = usize::try_from(u64::from_le_bytes(
            bytes[bytes.len() - 16..bytes.len() - 8].try_into().unwrap(),
        ))
        .unwrap();
        let start = bytes.len() - 16 - len;
        let mut index = super::super::history::Index::decode(&bytes[start..]).unwrap();
        let old_campaign = index.campaign;
        index.campaign = old_campaign ^ 1;
        let mut replaced = bytes[..start].to_vec();
        replaced.extend(index.encode().unwrap());
        let arrange_change = || {
            fs::write(&path, &bytes).unwrap();
            let path = path.clone();
            let replaced = replaced.clone();
            super::super::history::BEFORE_HANDOFF_FINISH.with(|hook| {
                *hook.borrow_mut() = Some(Box::new(move || fs::write(path, replaced).unwrap()));
            });
        };
        arrange_change();
        let mut loaded = prepare(
            &Request {
                game: &game,
                vms: &[],
                load: Some(&path),
                seed: None,
            },
            || Ok(42),
            &mut |_, _| {},
        )
        .unwrap();
        let gap = super::super::history::Index::decode(&loaded.history.trailer().unwrap()).unwrap();
        assert_ne!(gap.campaign, old_campaign);
        assert_ne!(gap.campaign, index.campaign);
        assert!(gap.years.is_empty());
        assert_eq!(gap.origin, (date.year, date.month));
        let (_, fresh) = fixture(&dir.0);
        let mut playing = test_core_running(fresh, game.saves.clone(), outputs());
        arrange_change();
        playing.dispatch(Message::Control(Control::Quickload), Duration::ZERO);
        playing.dispatch(Message::Control(Control::Quicksave), Duration::ZERO);
        let saved = fs::read(&path).unwrap();
        let len = usize::try_from(u64::from_le_bytes(
            saved[saved.len() - 16..saved.len() - 8].try_into().unwrap(),
        ))
        .unwrap();
        let gap = super::super::history::Index::decode(&saved[saved.len() - 16 - len..]).unwrap();
        assert_ne!(gap.campaign, old_campaign);
        assert_ne!(gap.campaign, index.campaign);
        assert!(gap.years.is_empty());
        assert_eq!(gap.origin, (date.year, date.month));
    }

    #[test]
    fn damaged_core_with_intact_history_is_refused_and_keeps_running_lock() {
        let dir = crate::testing::Dir::new();
        let (game, prepared) = fixture(&dir.0);
        let date = prepared.simulation.date().unwrap();
        let mut playing = test_core_running(
            prepared,
            game.saves.clone(),
            Outputs {
                log: Box::new(|_, _| {}),
                publish: Box::new(|_| {}),
                fail: Box::new(|e| panic!("{e}")),
            },
        );
        playing.dispatch(Message::Control(Control::Quicksave), Duration::ZERO);
        let path = super::super::saves::quicksave_path(&game.saves);
        let bytes = fs::read(&path).unwrap();
        let len = usize::try_from(u64::from_le_bytes(
            bytes[bytes.len() - 16..bytes.len() - 8].try_into().unwrap(),
        ))
        .unwrap();
        let index = super::super::history::Index::decode(&bytes[bytes.len() - 16 - len..]).unwrap();
        let lock = fs::File::open(
            game.saves
                .join("history/locks")
                .join(format!("{:016x}.lock", index.campaign)),
        )
        .unwrap();
        for tag in [b"STAT", b"ARCH", b"LOGS", b"END\0"] {
            let mut corrupt = bytes.clone();
            let at = corrupt
                .windows(4)
                .position(|window| window == tag)
                .expect("section tag");
            corrupt[at + if tag == b"END\0" { 4 } else { 12 }] ^= 1;
            fs::write(&path, corrupt).unwrap();
            assert!(
                prepare(
                    &Request {
                        game: &game,
                        vms: &[],
                        load: Some(&path),
                        seed: None
                    },
                    || Ok(42),
                    &mut |_, _| {}
                )
                .is_err()
            );
            playing.dispatch(Message::Control(Control::Quickload), Duration::ZERO);
            assert_eq!(playing.date(), date);
            assert!(
                lock.try_lock().is_err(),
                "running campaign must remain locked"
            );
        }
        playing.dispatch(Message::Control(Control::Quicksave), Duration::ZERO);
        let saved = fs::read(&path).unwrap();
        let len = usize::try_from(u64::from_le_bytes(
            saved[saved.len() - 16..saved.len() - 8].try_into().unwrap(),
        ))
        .unwrap();
        let after = super::super::history::Index::decode(&saved[saved.len() - 16 - len..]).unwrap();
        assert_eq!(after.campaign, index.campaign);
    }

    #[test]
    #[expect(
        clippy::too_many_lines,
        reason = "the fixture matrix keeps both load paths and recovery together"
    )]
    fn unavailable_lock_stores_detach_both_load_paths_with_or_without_trailer() {
        use std::os::unix::fs::PermissionsExt;
        fn watched(f: impl FnOnce()) {
            let (tx, rx) = std::sync::mpsc::channel();
            super::super::history::COLLECTION_DONE
                .with(|hook| *hook.borrow_mut() = Some(Box::new(move || tx.send(()).unwrap())));
            f();
            rx.recv_timeout(Duration::from_secs(10)).unwrap();
        }
        for case in 0..3 {
            for intact in [false, true] {
                let dir = crate::testing::Dir::new();
                let (game, prepared) = fixture(&dir.0);
                let date = prepared.simulation.date().unwrap();
                let messages = Arc::new(Mutex::new(Vec::<String>::new()));
                let outputs = || Outputs {
                    log: {
                        let messages = Arc::clone(&messages);
                        Box::new(move |_, text| messages.lock().unwrap().push(text.clone()))
                    },
                    publish: Box::new(|_| {}),
                    fail: Box::new(|e| panic!("{e}")),
                };
                let mut source = None;
                watched(|| {
                    source = Some(test_core_running(prepared, game.saves.clone(), outputs()));
                });
                let mut source = source.unwrap();
                watched(|| {
                    source.dispatch(Message::Control(Control::Quicksave), Duration::ZERO);
                });
                drop(source);
                let path = super::super::saves::quicksave_path(&game.saves);
                let mut bytes = fs::read(&path).unwrap();
                let len = usize::try_from(u64::from_le_bytes(
                    bytes[bytes.len() - 16..bytes.len() - 8].try_into().unwrap(),
                ))
                .unwrap();
                if !intact {
                    bytes.truncate(bytes.len() - 16 - len);
                }
                fs::write(&path, &bytes).unwrap();
                let root = game.saves.join("history");
                fs::remove_dir_all(&root).unwrap();
                let locks = root.join("locks");
                match case {
                    0 => fs::write(&root, b"root").unwrap(),
                    1 => {
                        fs::create_dir(&root).unwrap();
                        fs::write(&locks, b"locks").unwrap();
                    }
                    _ => {
                        fs::create_dir_all(&locks).unwrap();
                        fs::create_dir(root.join("000000000000002a")).unwrap();
                        fs::write(root.join("000000000000002a/orphan.ckhist"), b"keep").unwrap();
                        fs::set_permissions(&locks, fs::Permissions::from_mode(0o555)).unwrap();
                    }
                }
                let mut loaded = prepare(
                    &Request {
                        game: &game,
                        vms: &[],
                        load: Some(&path),
                        seed: None,
                    },
                    || Ok(42),
                    &mut |_, text| messages.lock().unwrap().push(text.clone()),
                )
                .unwrap();
                assert_eq!(loaded.simulation.date().unwrap(), date);
                let index =
                    super::super::history::Index::decode(&loaded.history.trailer().unwrap())
                        .unwrap();
                assert!(index.years.is_empty());
                assert_eq!(index.origin, (date.year, date.month));
                assert!(
                    messages
                        .lock()
                        .unwrap()
                        .iter()
                        .all(|line| !line.to_lowercase().contains("history"))
                );
                super::super::history::COLLECTION_SCHEDULED.with(|count| count.set(0));
                loaded.history.collect_async();
                super::super::history::COLLECTION_SCHEDULED
                    .with(|count| assert_eq!(count.get(), 0));
                loaded.history.record(super::super::history::MonthRecord {
                    year: date.year,
                    month: 12,
                    places: vec![],
                });
                let index =
                    super::super::history::Index::decode(&loaded.history.trailer().unwrap())
                        .unwrap();
                assert!(index.years.is_empty());
                let (_, mut fresh) = fixture(&dir.0);
                let new_index =
                    super::super::history::Index::decode(&fresh.history.trailer().unwrap())
                        .unwrap();
                assert!(new_index.years.is_empty());
                assert_eq!(new_index.origin, (date.year, date.month));
                super::super::history::COLLECTION_SCHEDULED.with(|count| count.set(0));
                let mut playing = test_core_running(fresh, game.saves.clone(), outputs());
                super::super::history::COLLECTION_SCHEDULED
                    .with(|count| assert_eq!(count.get(), 0));
                playing.step_for_tests();
                playing.dispatch(Message::Control(Control::Quickload), Duration::ZERO);
                assert_eq!(playing.date(), date);
                playing.dispatch(Message::Control(Control::Quicksave), Duration::ZERO);
                let saved = fs::read(&path).unwrap();
                let len = usize::try_from(u64::from_le_bytes(
                    saved[saved.len() - 16..saved.len() - 8].try_into().unwrap(),
                ))
                .unwrap();
                let index =
                    super::super::history::Index::decode(&saved[saved.len() - 16 - len..]).unwrap();
                assert!(index.years.is_empty());
                assert_eq!(index.origin, (date.year, date.month));
                match case {
                    0 => {
                        assert_eq!(fs::read(&root).unwrap(), b"root");
                        fs::remove_file(&root).unwrap();
                    }
                    1 => {
                        assert_eq!(fs::read(&locks).unwrap(), b"locks");
                        fs::remove_file(&locks).unwrap();
                    }
                    _ => {
                        assert_eq!(fs::read_dir(&locks).unwrap().count(), 0);
                        assert_eq!(
                            fs::read(root.join("000000000000002a/orphan.ckhist")).unwrap(),
                            b"keep"
                        );
                        fs::set_permissions(&locks, fs::Permissions::from_mode(0o755)).unwrap();
                    }
                }
                drop(loaded);
                drop(playing);
                let recovered = prepare(
                    &Request {
                        game: &game,
                        vms: &[],
                        load: Some(&path),
                        seed: None,
                    },
                    || Ok(42),
                    &mut |_, _| {},
                )
                .unwrap();
                let lock =
                    fs::File::open(locks.join(format!("{:016x}.lock", index.campaign))).unwrap();
                assert!(lock.try_lock().is_err());
                drop(recovered);
            }
        }
    }

    #[test]
    fn unavailable_lock_store_loads_silently_and_keeps_its_bytes() {
        let dir = crate::testing::Dir::new();
        let (game, prepared) = fixture(&dir.0);
        let date = prepared.simulation.date().unwrap();
        let outputs = || Outputs {
            log: Box::new(|_, _| {}),
            publish: Box::new(|_| {}),
            fail: Box::new(|e| panic!("{e}")),
        };
        let mut source = test_core_running(prepared, game.saves.clone(), outputs());
        source.dispatch(Message::Control(Control::Quicksave), Duration::ZERO);
        drop(source);
        let root = game.saves.join("history");
        fs::remove_dir_all(&root).unwrap();
        fs::write(&root, b"unavailable lock store").unwrap();
        let path = super::super::saves::quicksave_path(&game.saves);
        let loaded = prepare(
            &Request {
                game: &game,
                vms: &[],
                load: Some(&path),
                seed: None,
            },
            || Ok(42),
            &mut |_, _| {},
        )
        .unwrap();
        assert_eq!(loaded.simulation.date().unwrap(), date);
        let (_, fresh) = fixture(&dir.0);
        let mut playing = test_core_running(fresh, game.saves.clone(), outputs());
        playing.step_for_tests();
        playing.dispatch(Message::Control(Control::Quickload), Duration::ZERO);
        assert_eq!(playing.date(), date);
        playing.dispatch(Message::Control(Control::Quicksave), Duration::ZERO);
        let bytes = fs::read(path).unwrap();
        let len = usize::try_from(u64::from_le_bytes(
            bytes[bytes.len() - 16..bytes.len() - 8].try_into().unwrap(),
        ))
        .unwrap();
        let index = super::super::history::Index::decode(&bytes[bytes.len() - 16 - len..]).unwrap();
        assert!(index.years.is_empty());
        assert_eq!(fs::read(root).unwrap(), b"unavailable lock store");
    }

    #[test]
    fn deleting_and_overwriting_saves_collects_other_campaign_but_not_own() {
        use crate::game::core::{SaveCall, SaveReply};
        use std::time::Duration;
        fn watched(f: impl FnOnce()) {
            let (tx, rx) = std::sync::mpsc::channel();
            super::super::history::COLLECTION_DONE
                .with(|hook| *hook.borrow_mut() = Some(Box::new(move || tx.send(()).unwrap())));
            f();
            rx.recv_timeout(Duration::from_secs(10))
                .expect("collection completed");
        }
        fn call(core: &mut Core<GameState, GameCommand>, action: SaveCall) {
            let (tx, rx) = std::sync::mpsc::channel();
            core.dispatch(Message::Save(action, tx), Duration::ZERO);
            assert!(matches!(rx.recv().unwrap(), SaveReply::Finished(Ok(()))));
        }
        // No process is created from the opening of the first campaign's lock until the last folder is collected: a fork of another
        // test would keep a copy of a lock descriptor past its drop, and the collection would skip that campaign (CK-479 review 3).
        let quiet = crate::boundary::supervisor::spawn_guard();
        let dir = crate::testing::Dir::new();
        let (game, prepared) = fixture(&dir.0);
        let outputs = || Outputs {
            log: Box::new(|_, _| {}),
            publish: Box::new(|_| {}),
            fail: Box::new(|e| panic!("{e}")),
        };
        let mut core = None;
        watched(|| core = Some(test_core_running(prepared, game.saves.clone(), outputs())));
        let mut core = core.unwrap();
        watched(|| {
            core.dispatch(Message::Control(Control::Quicksave), Duration::ZERO);
        });
        let quick = super::super::saves::quicksave_path(&game.saves);
        let bytes = fs::read(&quick).unwrap();
        let len = usize::try_from(u64::from_le_bytes(
            bytes[bytes.len() - 16..bytes.len() - 8].try_into().unwrap(),
        ))
        .unwrap();
        let start = bytes.len() - 16 - len;
        let own = super::super::history::Index::decode(&bytes[start..])
            .unwrap()
            .campaign;
        let other = own ^ 1;
        drop(super::super::history::Recorder::new(
            &game.saves,
            other,
            (768, 10),
        ));
        let folder = game.saves.join("history").join(format!("{other:016x}"));
        fs::create_dir_all(&folder).unwrap();
        let names = [
            format!("0768-{}.ckhist", "01".repeat(32)),
            format!("0769-{}.ckhist", "02".repeat(32)),
        ];
        for name in &names {
            fs::write(folder.join(name), b"year").unwrap();
        }
        let mut index = super::super::history::Index::decode(&bytes[start..]).unwrap();
        index.campaign = other;
        index.years = vec![(768, [1; 32]), (769, [2; 32])];
        let mut a = bytes[..start].to_vec();
        a.extend(index.encode().unwrap());
        fs::write(game.saves.join("a.cksave"), a).unwrap();
        index.years.pop();
        let mut b = bytes[..start].to_vec();
        b.extend(index.encode().unwrap());
        fs::write(game.saves.join("b.cksave"), b).unwrap();
        watched(|| call(&mut core, SaveCall::Delete("a.cksave".into())));
        assert!(folder.join(&names[0]).exists());
        assert!(!folder.join(&names[1]).exists());
        watched(|| call(&mut core, SaveCall::Over("b.cksave".into())));
        assert!(!folder.exists());
        let own_folder = game.saves.join("history").join(format!("{own:016x}"));
        fs::create_dir_all(&own_folder).unwrap();
        fs::write(own_folder.join(&names[0]), b"unsaved").unwrap();
        watched(|| call(&mut core, SaveCall::Over("b.cksave".into())));
        assert!(own_folder.join(&names[0]).exists());
        watched(|| call(&mut core, SaveCall::Delete("b.cksave".into())));
        assert!(own_folder.join(&names[0]).exists());
        let quick_name = quick.file_name().unwrap().to_str().unwrap().to_owned();
        watched(|| call(&mut core, SaveCall::Delete(quick_name)));
        assert!(own_folder.join(&names[0]).exists());
        drop(core);
        let (_, next) = fixture(&dir.0);
        let mut next_core = None;
        watched(|| next_core = Some(test_core_running(next, game.saves.clone(), outputs())));
        assert!(!own_folder.exists());
        drop(quiet);
        drop(next_core);
    }

    #[test]
    fn long_history_survives_start_quickload_and_named_save() {
        use crate::game::core::{SaveCall, SaveReply};
        use sha2::{Digest, Sha256};
        let dir = crate::testing::Dir::new();
        let (game, prepared) = fixture(&dir.0);
        let outputs = || Outputs {
            log: Box::new(|_, _| {}),
            publish: Box::new(|_| {}),
            fail: Box::new(|e| panic!("{e}")),
        };
        let mut source = test_core_running(prepared, game.saves.clone(), outputs());
        source.dispatch(Message::Control(Control::Quicksave), Duration::ZERO);
        let path = super::super::saves::quicksave_path(&game.saves);
        let mut bytes = fs::read(&path).unwrap();
        let len = usize::try_from(u64::from_le_bytes(
            bytes[bytes.len() - 16..bytes.len() - 8].try_into().unwrap(),
        ))
        .unwrap();
        let start = bytes.len() - 16 - len;
        let mut index = super::super::history::Index::decode(&bytes[start..]).unwrap();
        let folder = game
            .saves
            .join("history")
            .join(format!("{:016x}", index.campaign));
        fs::create_dir_all(&folder).unwrap();
        for year in 1..=2000_u16 {
            let month = super::super::history::MonthRecord {
                year,
                month: 1,
                places: vec![],
            };
            let content = super::super::history::encode_year(&[month]).unwrap();
            let hash: [u8; 32] = Sha256::digest(&content).into();
            fs::write(
                folder.join(format!(
                    "{year:04}-{}.ckhist",
                    super::super::history::hash_hex(&hash)
                )),
                content,
            )
            .unwrap();
            index.years.push((year, hash));
        }
        bytes.truncate(start);
        bytes.extend_from_slice(&index.encode().unwrap());
        assert!(bytes.len() - start > 65_536);
        fs::write(&path, &bytes).unwrap();
        let loaded = prepare(
            &Request {
                game: &game,
                vms: &[],
                load: Some(&path),
                seed: None,
            },
            || Ok(42),
            &mut |_, _| {},
        )
        .unwrap();
        let mut playing = test_core_running(loaded, game.saves.clone(), outputs());
        let (tx, rx) = std::sync::mpsc::channel();
        playing.dispatch(
            Message::Save(SaveCall::New("Long".into()), tx),
            Duration::ZERO,
        );
        assert!(matches!(rx.recv().unwrap(), SaveReply::Finished(Ok(()))));
        source.dispatch(Message::Control(Control::Quickload), Duration::ZERO);
        source.dispatch(Message::Control(Control::Quicksave), Duration::ZERO);
        let references = super::super::history::save_references(&game.saves).unwrap();
        assert_eq!(references.len(), 2);
        assert!(references.iter().all(|item| item.years == index.years));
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

    #[test]
    #[expect(
        clippy::too_many_lines,
        reason = "The same malformed saves must be checked through both loaders and their storage bindings."
    )]
    fn both_load_paths_refuse_bad_stretch_states_before_installing_storage() {
        let dir = crate::testing::Dir::new();
        let (game, prepared) = fixture(&dir.0);
        let original = prepared.simulation.state().stretches.clone();
        let ids: Vec<_> = original.keys().copied().collect();
        let mut cases = Vec::new();
        let mut missing = original.clone();
        missing.remove(&ids[0]);
        cases.push((missing, format!("missing stretch {}", ids[0])));
        let mut extra = original.clone();
        extra.insert(u64::MAX, original[&ids[0]].clone());
        cases.push((extra, format!("unexpected stretch {}", u64::MAX)));
        let mut both = original.clone();
        both.remove(&ids[0]);
        both.remove(&ids[1]);
        both.insert(u64::MAX, original[&ids[0]].clone());
        cases.push((both, format!("missing stretch {}", ids[0])));
        for (field, value) in [("category", 2), ("level", 6), ("condition", 1001)] {
            let mut bad = original.clone();
            let s = bad.get_mut(&ids[0]).unwrap();
            match field {
                "category" => s.category = u8::try_from(value).unwrap(),
                "level" => s.level = u8::try_from(value).unwrap(),
                _ => s.condition = value,
            }
            cases.push((bad, format!("stretch {}: invalid {field} {value}", ids[0])));
        }
        let path = super::super::saves::quicksave_path(&game.saves);
        let handle = Arc::clone(prepared.storage.handle.as_ref().unwrap());
        let archive = Arc::clone(prepared.storage.cell.as_ref().unwrap());
        let logs = Arc::clone(prepared.storage.log_cell.as_ref().unwrap());
        let original_path = handle.lock().unwrap().clone();
        let original_archive = archive.lock().unwrap().clone().unwrap();
        let original_logs = logs.lock().unwrap().clone().unwrap();
        for (bad, error) in cases {
            save_with(&prepared, &path, bad);
            let startup = prepare(
                &Request {
                    game: &game,
                    vms: &[],
                    load: Some(&path),
                    seed: None,
                },
                || Ok(42),
                &mut |_, _| {},
            );
            assert!(startup.err().unwrap().contains(&error));
            let records = Arc::new(Mutex::new(Vec::new()));
            let output = Arc::clone(&records);
            // Use a fresh prepared game for each refusal, with the actual attached storage and readers.
            let (_, running) = fixture(&dir.0);
            let (_, unbroken) = fixture(&dir.0);
            let running_handle = Arc::clone(running.storage.handle.as_ref().unwrap());
            let running_archive = Arc::clone(running.storage.cell.as_ref().unwrap());
            let running_logs = Arc::clone(running.storage.log_cell.as_ref().unwrap());
            let before_path = running_handle.lock().unwrap().clone();
            let before_archive = running_archive.lock().unwrap().clone().unwrap();
            let before_logs = running_logs.lock().unwrap().clone().unwrap();
            let mut core = test_core(
                running,
                game.saves.clone(),
                Outputs {
                    log: Box::new(move |_, line| output.lock().unwrap().push(line)),
                    publish: Box::new(|_| {}),
                    fail: Box::new(|e| panic!("{e}")),
                },
            );
            let mut control = test_core(
                unbroken,
                game.saves.clone(),
                Outputs {
                    log: Box::new(|_, _| {}),
                    publish: Box::new(|_| {}),
                    fail: Box::new(|e| panic!("{e}")),
                },
            );
            let before = core.digest();
            assert_eq!(before, control.digest());
            core.dispatch(Message::Control(Control::Quickload), Duration::ZERO);
            assert!(
                records
                    .lock()
                    .unwrap()
                    .iter()
                    .any(|line| line.contains(&error))
            );
            assert_eq!(core.digest(), before);
            for world in [&mut core, &mut control] {
                world.dispatch(Message::Control(Control::TogglePause), Duration::ZERO);
                for second in 1..=13 {
                    world.run_wake(Duration::from_secs(second), &mut || None);
                }
            }
            assert_eq!(core.digest(), control.digest());
            assert_eq!(core.snapshot().date.hour, 13, "the noon tick has completed");
            assert_eq!(*running_handle.lock().unwrap(), before_path);
            assert!(Arc::ptr_eq(
                running_archive.lock().unwrap().as_ref().unwrap(),
                &before_archive
            ));
            assert!(Arc::ptr_eq(
                running_logs.lock().unwrap().as_ref().unwrap(),
                &before_logs
            ));
        }
        assert_eq!(*handle.lock().unwrap(), original_path);
        assert!(Arc::ptr_eq(
            archive.lock().unwrap().as_ref().unwrap(),
            &original_archive
        ));
        assert!(Arc::ptr_eq(
            logs.lock().unwrap().as_ref().unwrap(),
            &original_logs
        ));
    }

    #[test]
    #[expect(
        clippy::too_many_lines,
        reason = "Each invalid fuel field is checked through both real load paths and their storage readers."
    )]
    // Long run: selected by app.long.
    fn app_long_both_load_paths_refuse_invalid_fuel_and_older_builds_without_installing_storage() {
        let dir = crate::testing::Dir::new();
        let game = GameConfig {
            scenario: Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../assets/scenarios/ireland-768"),
            saves: dir.0.join("saves"),
            events_fixture: None,
        };
        let new_game = || {
            prepare(
                &Request {
                    game: &game,
                    vms: &[],
                    load: None,
                    seed: Some(42),
                },
                || Ok(42),
                &mut |_, _| {},
            )
            .unwrap()
        };
        let source = new_game();
        let path = super::super::saves::quicksave_path(&game.saves);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        for (case, expected) in [
            (0, "hearth"),
            (1, "burned"),
            (2, "death_carry"),
            (3, "save is from build"),
        ] {
            let mut save = source.simulation.save(source.identity.meta(42));
            let pop = save
                .state
                .economy
                .places
                .iter_mut()
                .flat_map(|place| &mut place.pops)
                .next()
                .unwrap();
            match case {
                0 => pop.consumption.hearth_milli = 1000,
                1 => {
                    pop.consumption.fuel_need_month = 1;
                    pop.consumption.fuel_burned_month = 2;
                }
                2 => pop.consumption.fuel_death_carry = 12_000_000,
                _ => save.meta.build = format!("{}+0000000000000000", env!("CARGO_PKG_VERSION")),
            }
            let mut archive = fs::File::open(source.storage.path.join("ARCH")).unwrap();
            let mut logs = fs::File::open(source.storage.path.join("LOGS")).unwrap();
            let lengths = (
                archive.metadata().unwrap().len(),
                logs.metadata().unwrap().len(),
            );
            let mut file = fs::File::create(&path).unwrap();
            save.write_with_sections(
                &mut file,
                &mut [
                    (*b"ARCH", lengths.0, &mut archive),
                    (*b"LOGS", lengths.1, &mut logs),
                ],
            )
            .unwrap();
            let result = prepare(
                &Request {
                    game: &game,
                    vms: &[],
                    load: Some(&path),
                    seed: None,
                },
                || Ok(42),
                &mut |_, _| {},
            );
            assert!(result.err().unwrap().contains(expected));
            let running = new_game();
            let handle = Arc::clone(running.storage.handle.as_ref().unwrap());
            let archive = Arc::clone(running.storage.cell.as_ref().unwrap());
            let logs = Arc::clone(running.storage.log_cell.as_ref().unwrap());
            let before_path = handle.lock().unwrap().clone();
            let before_archive = archive.lock().unwrap().clone().unwrap();
            let before_logs = logs.lock().unwrap().clone().unwrap();
            let records = Arc::new(Mutex::new(Vec::new()));
            let output = Arc::clone(&records);
            let mut core = test_core(
                running,
                game.saves.clone(),
                Outputs {
                    log: Box::new(move |_, line| output.lock().unwrap().push(line)),
                    publish: Box::new(|_| {}),
                    fail: Box::new(|e| panic!("{e}")),
                },
            );
            let before = core.digest();
            core.dispatch(Message::Control(Control::Quickload), Duration::ZERO);
            assert!(
                records
                    .lock()
                    .unwrap()
                    .iter()
                    .any(|line| line.contains(expected))
            );
            assert_eq!(core.digest(), before);
            assert_eq!(*handle.lock().unwrap(), before_path);
            assert!(Arc::ptr_eq(
                archive.lock().unwrap().as_ref().unwrap(),
                &before_archive
            ));
            assert!(Arc::ptr_eq(
                logs.lock().unwrap().as_ref().unwrap(),
                &before_logs
            ));
        }
    }

    /// The first farm with two or more levels: the building each level-record case changes.
    fn target(save: &mut Save<GameState>) -> &mut ck_economy::BuildingState {
        save.state
            .economy
            .places
            .iter_mut()
            .flat_map(|place| &mut place.buildings)
            .find(|building| building.kind == "farm" && building.level_records.len() >= 2)
            .expect("the start has a farm of two levels")
    }

    /// The first such farm with a field at a place that cuts no wood and no turf, whose forest and bog have room for a field (CK-734).
    fn uncut_target(save: &mut Save<GameState>) -> &mut ck_economy::BuildingState {
        const TURF: usize = 2;
        save.state
            .economy
            .places
            .iter_mut()
            .filter(|place| {
                place.buildings.iter().all(|building| {
                    building.kind != "lumber_camp"
                        && (building.kind != "farm" || building.method_levels[TURF] == 0)
                })
            })
            .flat_map(|place| &mut place.buildings)
            .find(|building| {
                building.kind == "farm"
                    && building.level_records.len() >= 2
                    && building.method_levels[0] > 0
            })
            .expect("the start has a farm of two levels with a field where nothing is cut")
    }

    /// A field level's ground changed, as a played game's field on forest or bog ground would have it.
    fn field_on(building: &mut ck_economy::BuildingState, ground: &str) {
        let at = building
            .level_records
            .iter()
            .position(|record| record.method == 0)
            .expect("the farm has a field level");
        building.level_records[at].ground = Some(ground.to_owned());
    }

    /// A farm whose every level was cut at the start: no levels, no records, no counts.
    fn cut_farm(building: &mut ck_economy::BuildingState) {
        building.levels = 0;
        building.level_records.clear();
        building.method_levels.fill(0);
    }

    /// A cut farm has no job places; clear both mirrors just as a switch would.
    fn clear_cut_employment(save: &mut Save<GameState>) {
        for place in &mut save.state.economy.places {
            for (index, building) in place.buildings.iter_mut().enumerate() {
                if building.kind == "farm" && building.levels == 0 {
                    building.employment.fill(ck_economy::Employment::default());
                    for pop in &mut place.pops {
                        pop.employment[index] = ck_economy::Employment::default();
                    }
                }
            }
        }
    }

    /// The sums of a building follow its records, as a played game's do.
    fn fix_sums(rules: &Rules, building: &mut ck_economy::BuildingState) {
        let definition = rules
            .buildings
            .iter()
            .find(|item| item.id == building.kind)
            .unwrap();
        (building.method_suitability, building.herd_grazing_sums) =
            ck_economy::derive_level_sums(rules, definition, &building.level_records).unwrap();
    }

    /// A running game's quickload of the save written last installs it, with no refusal logged.
    fn assert_quickload_installs(
        core: &mut Core<GameState, GameCommand>,
        records: &Mutex<Vec<String>>,
        label: &str,
        expected: &ck_economy::EconomyState,
    ) {
        records.lock().unwrap().clear();
        let before = core.digest();
        core.dispatch(Message::Control(Control::Quickload), Duration::ZERO);
        let lines = records.lock().unwrap();
        assert!(
            !lines.iter().any(|line| line.contains("refused")),
            "{label}: {lines:?}"
        );
        assert_ne!(core.digest(), before, "{label}: the save is installed");
        assert_eq!(
            &core.state().economy,
            expected,
            "{label}: exactly the saved economy"
        );
    }

    type LevelChange = fn(&mut ck_economy::BuildingState);

    #[test]
    #[expect(
        clippy::too_many_lines,
        reason = "Each invalid level record is checked through both real load paths and their storage readers."
    )]
    // Long run: selected by app.long.
    fn app_long_both_load_paths_refuse_invalid_level_records_and_accept_land_levels_on_forest_and_bog()
     {
        let dir = crate::testing::Dir::new();
        let game = GameConfig {
            scenario: Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../assets/scenarios/ireland-768"),
            saves: dir.0.join("saves"),
            events_fixture: None,
        };
        let rules = Rules::load(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/game/economy.toml"),
        )
        .unwrap();
        let new_game = || {
            prepare(
                &Request {
                    game: &game,
                    vms: &[],
                    load: None,
                    seed: Some(42),
                },
                || Ok(42),
                &mut |_, _| {},
            )
            .unwrap()
        };
        let source = new_game();
        let path = super::super::saves::quicksave_path(&game.saves);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        // The first farm with two or more levels is the building each case changes.
        let write = |save: &Save<GameState>| {
            let mut archive = fs::File::open(source.storage.path.join("ARCH")).unwrap();
            let mut logs = fs::File::open(source.storage.path.join("LOGS")).unwrap();
            let lengths = (
                archive.metadata().unwrap().len(),
                logs.metadata().unwrap().len(),
            );
            let mut file = fs::File::create(&path).unwrap();
            save.write_with_sections(
                &mut file,
                &mut [
                    (*b"ARCH", lengths.0, &mut archive),
                    (*b"LOGS", lengths.1, &mut logs),
                ],
            )
            .unwrap();
        };
        let start_from = || {
            prepare(
                &Request {
                    game: &game,
                    vms: &[],
                    load: Some(&path),
                    seed: None,
                },
                || Ok(42),
                &mut |_, _| {},
            )
        };
        // Each fault of rule 12 in turn: method, ground, paydays, numbers, counts and carries.
        // Farm woodcutting moved to the lumber camp in CK-498.
        let refusals: [(&str, LevelChange); 15] = [
            ("is not one of the building's", |b| {
                b.level_records[0].method = 99;
            }),
            ("does not fit", |b| b.level_records[0].ground = None),
            ("does not fit", |b| {
                // A field level on ground that is no land terrain.
                b.level_records[0].ground = Some("sea".to_owned());
            }),
            ("does not fit", |b| {
                // A turf level on pasture ground.
                b.level_records[0].method = 2;
                b.level_records[0].ground = Some("pasture".to_owned());
            }),
            ("does not fit", |b| {
                // A turf level on forest ground.
                b.level_records[0].method = 2;
                b.level_records[0].ground = Some("forest".to_owned());
            }),
            ("does not fit", |b| {
                // A sea level with ground.
                b.level_records[0].method = 1;
                b.level_records[0].ground = Some("pasture".to_owned());
            }),
            ("missing unpaid work account", |b| {
                let record = b
                    .level_records
                    .iter_mut()
                    .find(|record| record.method == 0)
                    .unwrap();
                let good = record.unpaid_work.keys().next().unwrap().clone();
                record.unpaid_work.remove(&good);
            }),
            ("unexpected unpaid work account", |b| {
                b.level_records[0]
                    .unpaid_work
                    .insert("not_a_product".into(), ck_economy::bigint::Big::default());
            }),
            ("completed paydays", |b| b.level_records[0].paydays = 14),
            ("the number is used twice", |b| {
                b.level_records[0].number = b.level_records[1].number;
            }),
            ("the number is not below", |b| {
                b.level_records[0].number = b.levels;
            }),
            ("the level records count", |b| b.method_levels[0] += 1),
            ("the level records count", |b| {
                b.level_records.pop();
            }),
            ("the saved suitability sums are not those", |b| {
                // The values in order are the derived ones, but one has moved from a method's row to the next one's.
                let moved = b.method_suitability[0].pop().unwrap();
                b.method_suitability[1].insert(0, moved);
            }),
            ("is invalid for fixed tick", |b| {
                b.production_carries[0][0] = ck_economy::daily_production::TICKS_PER_UNIT;
            }),
        ];
        // CK-514: one running game serves every refusal (a new game is the slow part), and every refusal leaves it as it was.
        let running = new_game();
        let handle = Arc::clone(running.storage.handle.as_ref().unwrap());
        let archive = Arc::clone(running.storage.cell.as_ref().unwrap());
        let logs = Arc::clone(running.storage.log_cell.as_ref().unwrap());
        let before_path = handle.lock().unwrap().clone();
        let before_archive = archive.lock().unwrap().clone().unwrap();
        let before_logs = logs.lock().unwrap().clone().unwrap();
        let records = Arc::new(Mutex::new(Vec::new()));
        let output = Arc::clone(&records);
        let mut core = test_core(
            running,
            game.saves.clone(),
            Outputs {
                log: Box::new(move |_, line| output.lock().unwrap().push(line)),
                publish: Box::new(|_| {}),
                fail: Box::new(|e| panic!("{e}")),
            },
        );
        for (expected, change) in refusals {
            let mut save = source.simulation.save(source.identity.meta(42));
            change(target(&mut save));
            clear_cut_employment(&mut save);
            write(&save);
            let result = start_from();
            let message = result.err().expect("a start from the save refuses it");
            assert!(message.contains(expected), "{message}");
            assert!(message.contains("building farm"), "{message}");
            records.lock().unwrap().clear();
            let before = core.digest();
            core.dispatch(Message::Control(Control::Quickload), Duration::ZERO);
            assert!(
                records
                    .lock()
                    .unwrap()
                    .iter()
                    .any(|line| line.contains(expected)),
                "{expected}"
            );
            assert_eq!(core.digest(), before, "the running game is as it was");
            assert_eq!(*handle.lock().unwrap(), before_path);
            assert!(Arc::ptr_eq(
                archive.lock().unwrap().as_ref().unwrap(),
                &before_archive
            ));
            assert!(Arc::ptr_eq(
                logs.lock().unwrap().as_ref().unwrap(),
                &before_logs
            ));
        }
        // Saves that are good records, loaded by both ways: a field level on forest ground and one on bog ground (when the sums follow
        // them as a played game's do), and a farm whose every level was cut with its carries zero, left out, or retained in fixed ticks.
        let good: Vec<(&str, LevelChange)> = vec![
            ("forest ground", |b| field_on(b, "forest")),
            ("bog ground", |b| field_on(b, "bog")),
            ("a farm with every level cut, carries as nothing", |b| {
                cut_farm(b);
                b.production_carries.iter_mut().for_each(|row| row.fill(0));
            }),
            ("a farm with every level cut, carries left out", |b| {
                cut_farm(b);
                b.production_carries.clear();
            }),
            ("a farm with every level cut, a carry retained", |b| {
                cut_farm(b);
                b.production_carries[0][0] = 1;
            }),
        ];
        for (label, change) in good {
            let mut save = source.simulation.save(source.identity.meta(42));
            let farm = uncut_target(&mut save);
            change(farm);
            fix_sums(&rules, farm);
            clear_cut_employment(&mut save);
            write(&save);
            let loaded = start_from().unwrap_or_else(|e| panic!("{label}: {e}"));
            assert_eq!(
                loaded.simulation.state().economy,
                save.state.economy,
                "{label}"
            );
            assert_quickload_installs(&mut core, &records, label, &save.state.economy);
        }
        // Daily work can cross the old 32-bit boundary, and a large saved account
        // remains valid through a daily step and both load paths.
        let mut boundary = ck_economy::bigint::Big::new(u128::from(u32::MAX));
        let mut basis = ck_economy::daily_rounding::MonthlyRound::default();
        ck_economy::daily_production::accrue_unpaid_daily(
            &mut boundary,
            &mut basis,
            &[1],
            1,
            false,
        )
        .unwrap();
        assert_eq!(boundary.to_u128(), Some(u128::from(u32::MAX) + 1));
        let mut large = source.simulation.save(source.identity.meta(42));
        let farm = target(&mut large);
        let record = farm
            .level_records
            .iter_mut()
            .find(|record| record.method == 0)
            .unwrap();
        let level_number = record.number;
        record.unpaid_work.insert(
            "oats".into(),
            ck_economy::bigint::Big::new(u128::from(u32::MAX)),
        );
        write(&large);
        let loaded = start_from().expect("a large unpaid account loads");
        assert_eq!(loaded.simulation.state().economy, large.state.economy);
        assert_quickload_installs(
            &mut core,
            &records,
            "a large unpaid account",
            &large.state.economy,
        );
        let daily = Date {
            year: 768,
            month: 10,
            day: 9,
            hour: 12,
        };
        ck_economy::run_noon_economy(&rules, &mut large.state.economy, daily).unwrap();
        for hour in 12..=18 {
            let date = Date { hour, ..daily };
            if hour == 18 {
                ck_economy::run_supper(&rules, &mut large.state.economy, date, &BTreeMap::new())
                    .unwrap();
            }
            ck_economy::run_trade_hour(&rules, &mut large.state.economy, date).unwrap();
        }
        // Save the actual post-supper boundary on the same calendar day.
        large.time = GameTime::from_date(Date { hour: 19, ..daily }).unwrap();
        let updated = target(&mut large)
            .level_records
            .iter()
            .find(|r| r.number == level_number)
            .unwrap()
            .unpaid_work["oats"]
            .to_u128()
            .unwrap();
        assert!(
            updated >= u128::from(u32::MAX),
            "the large account survives the daily step"
        );
        // Daily price-step orders are derived display state and are not saved.
        for place in &mut large.state.economy.places {
            place.last_market_orders = None;
        }
        write(&large);
        let loaded = start_from().expect("the updated account loads again");
        assert_eq!(loaded.simulation.state().economy, large.state.economy);
        assert_quickload_installs(
            &mut core,
            &records,
            "the updated unpaid account",
            &large.state.economy,
        );
        // The largest valid fixed-tick carry loads intact through both paths.
        let mut save = source.simulation.save(source.identity.meta(42));
        target(&mut save).production_carries[0][0] =
            ck_economy::daily_production::TICKS_PER_UNIT - 1;
        write(&save);
        let loaded = start_from().expect("a carry just below the fixed tick bound loads");
        assert_eq!(loaded.simulation.state().economy, save.state.economy);
        assert_quickload_installs(
            &mut core,
            &records,
            "fixed-tick boundary",
            &save.state.economy,
        );
    }

    #[test]
    fn real_wind_readback_uses_the_current_day() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
        let scenario = ck_map::load_scenario(root.join("scenarios/ireland-768")).unwrap();
        let weather = WeatherData::load(&root, &scenario).unwrap();
        for (year, month, day, hour, expected) in [
            (768, 10, 9, 0, (2, "SW")),
            (769, 1, 9, 13, (4, "SW")),
            (769, 1, 10, 6, (4, "S")),
            (769, 1, 10, 12, (4, "S")),
            (769, 1, 10, 13, (4, "S")),
        ] {
            let values = weather.hourly(
                &super::super::lows::Lows::default(),
                Date {
                    year,
                    month,
                    day,
                    hour,
                },
            );
            assert_eq!(
                values["birr"].1.as_ref().map(|(k, d)| (*k, d.as_str())),
                Some(expected)
            );
        }
        let values = weather.hourly(
            &super::super::lows::Lows::default(),
            Date {
                year: 1,
                month: 1,
                day: 1,
                hour: 0,
            },
        );
        assert!(values["birr"].1.is_some());
    }

    #[test]
    fn fuel_normal_year_one_stays_in_its_calendar_and_starts_empty() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
        let scenario = ck_map::load_scenario(root.join("scenarios/ireland-768")).unwrap();
        let weather = WeatherData::load(&root, &scenario).unwrap();
        let start = Date {
            year: 1,
            month: 1,
            day: 1,
            hour: 0,
        };
        let normal = weather.normal_fuel_climate(start, 140).unwrap();
        let (id, place, _) = &weather.places[0];
        let climate = &normal[id];
        assert_eq!(climate.year_days, 365);
        assert_eq!(climate.days_now, 0);
        assert_eq!(climate.month_now, 0);
        assert!(climate.months.iter().any(|value| *value > 0));
        let first = weather.daily_degree_hours(start, 140).unwrap()[id];
        assert_eq!(
            first,
            place.noon_degree_hours(&weather.rules, 0, 140).unwrap()
        );
    }

    #[test]
    fn normal_fuel_ring_starts_with_current_month() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
        let scenario = ck_map::load_scenario(root.join("scenarios/ireland-768")).unwrap();
        let weather = WeatherData::load(&root, &scenario).unwrap();
        let date = |month| Date {
            year: 768,
            month,
            day: 9,
            hour: 0,
        };
        let january = weather.normal_fuel_climate(date(1), 140).unwrap();
        let october = weather.normal_fuel_climate(date(10), 140).unwrap();
        for (id, jan) in &january {
            let oct = &october[id];
            let mut months = jan.months;
            let mut days = jan.month_days;
            months.rotate_left(9);
            days.rotate_left(9);
            assert_eq!(oct.months, months, "{id}");
            assert_eq!(oct.month_days, days, "{id}");
        }
    }

    #[test]
    fn shipped_fuel_normal_year_meets_calibration_and_storage_limits() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
        let scenario = ck_map::load_scenario(root.join("scenarios/ireland-768")).unwrap();
        let weather = WeatherData::load(&root, &scenario).unwrap();
        let rules = Rules::load(root.join("game/economy.toml")).unwrap();
        let start = Date {
            year: 768,
            month: 10,
            day: 9,
            hour: 12,
        };
        let normal = weather
            .normal_fuel_climate(start, rules.fuel_heat_base_tenths)
            .unwrap();
        let kind = rules
            .pop_types
            .iter()
            .find(|kind| kind.id == "peasant")
            .unwrap();
        let targets = |climate: &ck_economy::StartFuelClimate| {
            let dh: u64 = climate.months.iter().sum();
            let survival = kind.fuel_need_milli_day * climate.year_days
                + kind.fuel_heat_micro_per_degree_day * dh / 240_000;
            let comfort =
                kind.fuel_heat_micro_per_degree_day * dh * u64::from(rules.comfort_heat_pm)
                    / 240_000_000;
            (survival, comfort)
        };
        let lusk = targets(&normal["lusk"]).0;
        assert!((24_090..=25_550).contains(&lusk), "Lusk survival {lusk}");
        let maximum = normal
            .values()
            .map(|c| {
                let (s, c) = targets(c);
                s + c
            })
            .max()
            .unwrap();
        eprintln!("largest S+C: hardwood {maximum}/1000 loads, peat {maximum}/700 loads");
        assert!(maximum <= 45_000, "hardwood maximum {maximum}");
        assert!(maximum <= 60 * 700, "peat maximum {maximum}");
    }

    #[test]
    fn shipped_noon_passes_hourly_degree_hours_into_survival_need() {
        let dir = crate::testing::Dir::new();
        let mut game = shipped_start(&dir.0, None);
        let date = game.simulation.date().unwrap();
        let rules = game.economy_rules.clone().unwrap();
        let weather = game.weather.as_ref().unwrap();
        let place = &game.simulation.state().economy.places[0];
        let id = place.id.clone();
        let previous = place.dh_month_now;
        let daily = weather
            .daily_degree_hours(date, rules.fuel_heat_base_tenths)
            .unwrap()[&id];
        while game.simulation.date().unwrap().hour != 13 {
            assert!(game.simulation.step().unwrap().is_empty());
        }
        let place = &game.simulation.state().economy.places[0];
        assert_eq!(place.dh_month_now, previous + daily);
        let pop = &place.pops[0];
        let kind = rules
            .pop_types
            .iter()
            .find(|kind| kind.id == pop.kind)
            .unwrap();
        let people = u128::from(pop.workers) + u128::from(pop.dependents);
        let need = people * u128::from(kind.fuel_need_milli_day)
            + people * u128::from(kind.fuel_heat_micro_per_degree_day) * u128::from(daily)
                / 240_000;
        assert_eq!(u128::from(pop.consumption.fuel_need_month), need);
    }

    #[test]
    fn birr_wind_at_noon_survives_real_save_and_load() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
        let scenario = ck_map::load_scenario(root.join("scenarios/ireland-768")).unwrap();
        let actual = WeatherData::load(&root, &scenario).unwrap();
        let birr = scenario
            .locations
            .iter()
            .position(|p| p.id == "birr")
            .unwrap();
        let monthly = actual.winds[birr].unwrap();
        for (year, month, day, hour, expected) in [
            (768, 10, 9, 0, (2, "SW")),
            (769, 1, 9, 13, (4, "SW")),
            (769, 1, 10, 6, (4, "SW")),
            (769, 1, 10, 12, (4, "SW")),
            (769, 1, 10, 13, (4, "S")),
        ] {
            let dir = crate::testing::Dir::new();
            let (game, mut prepared) = fixture(&dir.0);
            let rules = ck_sim::weather::WeatherRules::parse(include_str!(
                "../../../../assets/game/weather.toml"
            ))
            .unwrap();
            let place = ck_sim::weather::WeatherPlace {
                latitude_e4: 531_000,
                longitude_e4: -79_000,
                mean: 94,
                half_range: 44,
                nearness: 170,
                phase: 650,
            };
            let expected_year = place.expected_year(&rules, 768).unwrap();
            let count = prepared.scenario.locations.len();
            let places = prepared
                .scenario
                .locations
                .iter()
                .map(|location| (location.id.clone(), place, expected_year))
                .collect();
            prepared.weather = Some(Arc::new(WeatherData {
                steering_cache: Arc::default(),
                backdrop: None,
                rules,
                places,
                winds: vec![Some(monthly); count],
                cells: vec![],
            }));
            let date = Date {
                year,
                month,
                day,
                hour,
            };
            prepared.simulation = Simulation::new(
                GameTime::from_date(date).unwrap(),
                42,
                prepared.simulation.state().clone(),
                Scheduler::new(),
                apply,
            );
            let mut core = test_core(
                prepared,
                game.saves,
                Outputs {
                    log: Box::new(|_, _| {}),
                    publish: Box::new(|_| {}),
                    fail: Box::new(|error| panic!("{error}")),
                },
            );
            let wind = |core: &Core<GameState, GameCommand>| {
                core.snapshot().economy.unwrap().places[0]
                    .wind
                    .clone()
                    .unwrap()
            };
            assert_eq!(wind(&core), (expected.0, expected.1.to_owned()));
            core.dispatch(Message::Control(Control::Quicksave), Duration::ZERO);
            core.dispatch(Message::Control(Control::Quickload), Duration::ZERO);
            assert_eq!(wind(&core), (expected.0, expected.1.to_owned()));
        }
    }

    #[test]
    fn hourly_weather_reads_the_current_hour() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
        let scenario = ck_map::load_scenario(root.join("scenarios/ireland-768")).unwrap();
        let weather = WeatherData::load(&root, &scenario).unwrap();
        let date = Date {
            year: 768,
            month: 10,
            day: 9,
            hour: 6,
        };
        let next = Date { hour: 7, ..date };
        let lows = super::super::lows::Lows::default();
        let first = weather.hourly(&lows, date);
        let second = weather.hourly(&lows, next);
        let birr = weather.places.iter().position(|p| p.0 == "birr").unwrap();
        let day = ck_sim::weather::julian_day(768, 10, 9) - ck_sim::weather::julian_day(1, 1, 1);
        assert_eq!(
            first["birr"].0,
            weather.places[birr].1.hour(&weather.rules, day, 6).unwrap()
        );
        assert_eq!(
            second["birr"].0,
            weather.places[birr].1.hour(&weather.rules, day, 7).unwrap()
        );
        assert_ne!(first["birr"].0, second["birr"].0);
    }

    #[test]
    fn hourly_temperature_keeps_the_latest_noon_month() {
        let rules = ck_sim::weather::WeatherRules::parse(include_str!(
            "../../../../assets/game/weather.toml"
        ))
        .unwrap();
        let coast = ck_sim::weather::WeatherPlace {
            latitude_e4: 519_000,
            longitude_e4: -103_000,
            mean: 109,
            half_range: 40,
            nearness: 1000,
            phase: 650,
        };
        let expected = coast.expected_year(&rules, 768).unwrap();
        let weather = WeatherData {
            steering_cache: Arc::default(),
            backdrop: None,
            rules,
            places: vec![("coast".to_owned(), coast, expected)],
            winds: vec![],
            cells: vec![],
        };
        for (hour, value) in [
            (0, (128, 9, 135)),
            (12, (128, 9, 135)),
            (13, (127, 10, 117)),
        ] {
            let mut view = view::EconomyView {
                places: vec![view::PlaceView::default()],
                ..Default::default()
            };
            weather.add_to_view(
                &mut view,
                Date {
                    year: 768,
                    month: 10,
                    day: 1,
                    hour,
                },
            );
            assert_eq!(view.places[0].temperature, Some(value));
            let date = Date {
                year: 768,
                month: 10,
                day: 1,
                hour,
            };
            let day =
                ck_sim::weather::julian_day(768, 10, 1) - ck_sim::weather::julian_day(1, 1, 1);
            assert_eq!(
                weather.hourly(&super::super::lows::Lows::default(), date)["coast"].0,
                coast.hour(&weather.rules, day, i64::from(hour)).unwrap()
            );
        }
    }

    #[test]
    #[expect(
        clippy::too_many_lines,
        reason = "Weather view test checks noon cutoff, save/load, and no-backdrop wind omission."
    )]
    fn weather_view_survives_save_load_at_the_noon_cutoff() {
        for (opening_hour, expected) in [
            (0, (128, 9, 135)),
            (12, (128, 9, 135)),
            (13, (127, 10, 117)),
        ] {
            let dir = crate::testing::Dir::new();
            let (game, mut prepared) = fixture(&dir.0);
            let rules = ck_sim::weather::WeatherRules::parse(include_str!(
                "../../../../assets/game/weather.toml"
            ))
            .unwrap();
            let place = ck_sim::weather::WeatherPlace {
                latitude_e4: 519_000,
                longitude_e4: -103_000,
                mean: 109,
                half_range: 40,
                nearness: 1000,
                phase: 650,
            };
            let year = place.expected_year(&rules, 768).unwrap();
            let places = prepared
                .scenario
                .locations
                .iter()
                .map(|location| (location.id.clone(), place, year))
                .collect();
            prepared.weather = Some(Arc::new(WeatherData {
                steering_cache: Arc::default(),
                backdrop: None,
                rules,
                places,
                winds: vec![Some([(100, 100, 101_000); 12]); prepared.scenario.locations.len()],
                cells: vec![],
            }));
            let date = Date {
                year: 768,
                month: 10,
                day: 1,
                hour: opening_hour,
            };
            prepared.simulation = Simulation::new(
                GameTime::from_date(date).unwrap(),
                42,
                prepared.simulation.state().clone(),
                Scheduler::new(),
                apply,
            );
            let mut core = test_core(
                prepared,
                game.saves,
                Outputs {
                    log: Box::new(|_, _| {}),
                    publish: Box::new(|_| {}),
                    fail: Box::new(|error| panic!("{error}")),
                },
            );
            let temp = |core: &Core<GameState, GameCommand>| {
                core.snapshot().economy.unwrap().places[0]
                    .temperature
                    .unwrap()
            };
            assert_eq!(temp(&core), expected);
            let wind = |core: &Core<GameState, GameCommand>| {
                core.snapshot().economy.unwrap().places[0].wind.clone()
            };
            assert_eq!(wind(&core), Some((3, "SW".to_owned())));
            // Without a backdrop and cell coordinates, hourly snapshot wind stays None even if
            // synthetic monthly winds are populated for the economy view.
            assert!(
                core.snapshot()
                    .weather
                    .values()
                    .all(|(_, hourly_wind)| hourly_wind.is_none())
            );
            core.dispatch(Message::Control(Control::Quicksave), Duration::ZERO);
            core.dispatch(Message::Control(Control::Quickload), Duration::ZERO);
            assert_eq!(temp(&core), expected);
            assert_eq!(wind(&core), Some((3, "SW".to_owned())));
            // Without a backdrop and cell coordinates, hourly snapshot wind stays None even if
            // synthetic monthly winds are populated for the economy view.
            assert!(
                core.snapshot()
                    .weather
                    .values()
                    .all(|(_, hourly_wind)| hourly_wind.is_none())
            );
            if opening_hour == 0 {
                core.dispatch(Message::Control(Control::TogglePause), Duration::ZERO);
                for hour in 1..=13 {
                    core.run_wake(Duration::from_secs(hour), &mut || None);
                    if hour >= 11 {
                        let expected = if hour <= 12 {
                            (128, 9, 135)
                        } else {
                            (127, 10, 117)
                        };
                        assert_eq!(temp(&core), expected);
                        core.dispatch(
                            Message::Control(Control::Quicksave),
                            Duration::from_secs(hour),
                        );
                        core.dispatch(
                            Message::Control(Control::Quickload),
                            Duration::from_secs(hour),
                        );
                        assert_eq!(temp(&core), expected);
                        core.dispatch(
                            Message::Control(Control::TogglePause),
                            Duration::from_secs(hour),
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn weather_first_view_and_later_load_keep_the_start_year() {
        let rules = ck_sim::weather::WeatherRules::parse(include_str!(
            "../../../../assets/game/weather.toml"
        ))
        .unwrap();
        let north = ck_sim::weather::WeatherPlace {
            latitude_e4: 700_000,
            longitude_e4: 250_000,
            mean: -20,
            half_range: 150,
            nearness: 600,
            phase: 650,
        };
        let expected = north.expected_year(&rules, 1).unwrap();
        let weather = WeatherData {
            steering_cache: Arc::default(),
            backdrop: None,
            rules,
            places: vec![("north".into(), north, expected)],
            winds: vec![],
            cells: vec![],
        };
        let mut view = view::EconomyView {
            places: vec![view::PlaceView::default()],
            ..Default::default()
        };
        weather.add_to_view(
            &mut view,
            Date {
                year: 1,
                month: 1,
                day: 1,
                hour: 0,
            },
        );
        assert_eq!(view.places[0].temperature, Some((-146, 12, -121)));

        let dir = crate::testing::Dir::new();
        let (game, mut prepared) = fixture(&dir.0);
        let rules = ck_sim::weather::WeatherRules::parse(include_str!(
            "../../../../assets/game/weather.toml"
        ))
        .unwrap();
        let coast = ck_sim::weather::WeatherPlace {
            latitude_e4: 519_000,
            longitude_e4: -103_000,
            mean: 109,
            half_range: 40,
            nearness: 1000,
            phase: 650,
        };
        let expected = coast.expected_year(&rules, 768).unwrap();
        let places = prepared
            .scenario
            .locations
            .iter()
            .map(|location| (location.id.clone(), coast, expected))
            .collect();
        prepared.weather = Some(Arc::new(WeatherData {
            steering_cache: Arc::default(),
            backdrop: None,
            rules,
            places,
            winds: vec![],
            cells: vec![],
        }));
        let date = Date {
            year: 769,
            month: 10,
            day: 1,
            hour: 13,
        };
        prepared.simulation = Simulation::new(
            GameTime::from_date(date).unwrap(),
            42,
            prepared.simulation.state().clone(),
            Scheduler::new(),
            apply,
        );
        let mut core = test_core(
            prepared,
            game.saves,
            Outputs {
                log: Box::new(|_, _| {}),
                publish: Box::new(|_| {}),
                fail: Box::new(|error| panic!("{error}")),
            },
        );
        let before = core.snapshot().economy.unwrap().places[0]
            .temperature
            .unwrap();
        assert_eq!((before.1, before.2), (10, 117));
        core.dispatch(Message::Control(Control::Quicksave), Duration::ZERO);
        core.dispatch(Message::Control(Control::Quickload), Duration::ZERO);
        assert_eq!(
            core.snapshot().economy.unwrap().places[0].temperature,
            Some(before)
        );
    }

    #[test]
    fn ireland_weather_expected_year_matches_the_climate() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
        let scenario = ck_map::load_scenario(root.join("scenarios/ireland-768")).unwrap();
        let weather = WeatherData::load(&root, &scenario).unwrap();
        assert_eq!(weather.places.len(), scenario.locations.len());
        for (id, place, year) in weather.places {
            let warmest = *year.iter().max().unwrap();
            let coldest = *year.iter().min().unwrap();
            assert!(year[6] == warmest || year[7] == warmest, "{id}: {year:?}");
            assert!(year[0] == coldest || year[1] == coldest, "{id}: {year:?}");
            assert!(
                (year.iter().sum::<i64>() - place.mean * 12).abs() <= 36,
                "{id}: {year:?}"
            );
        }
    }

    #[test]
    #[ignore = "year-scale: steps a fixture year twice; it runs only in the methods.year group, and only when the owner asks for it"]
    fn adding_daily_weather_keeps_a_year_of_economy_identical() {
        let dir = crate::testing::Dir::new();
        let (_, prepared) = fixture(&dir.0);
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
        let rules = Arc::new(Rules::load(root.join("game/economy.toml")).unwrap());
        let weather_rules = ck_sim::weather::WeatherRules::parse(
            &fs::read_to_string(root.join("game/weather.toml")).unwrap(),
        )
        .unwrap();
        let place = ck_sim::weather::WeatherPlace {
            latitude_e4: 531_000,
            longitude_e4: -79_000,
            mean: 94,
            half_range: 44,
            nearness: 170,
            phase: 650,
        };
        let expected = place.expected_year(&weather_rules, 768).unwrap();
        let weather = Arc::new(WeatherData {
            steering_cache: Arc::default(),
            backdrop: None,
            rules: weather_rules,
            places: vec![("fixture".into(), place, expected)],
            winds: vec![],
            cells: vec![],
        });
        let scheduler = |data| {
            gameplay_scheduler_with_rules(
                None,
                Some(Arc::clone(&rules)),
                BTreeMap::new(),
                BTreeMap::new(),
                BTreeMap::new(),
                BTreeMap::new(),
                BTreeMap::new(),
                BTreeMap::new(),
                BTreeMap::new(),
                data,
                None,
                None,
                None,
                &None,
            )
        };
        let mut baseline = Simulation::<GameState, GameCommand>::new(
            prepared.simulation.time(),
            42,
            prepared.simulation.state().clone(),
            scheduler(None),
            apply,
        );
        let mut with_weather = Simulation::<GameState, GameCommand>::new(
            prepared.simulation.time(),
            42,
            prepared.simulation.state().clone(),
            scheduler(Some(weather)),
            apply,
        );
        for _ in 0..(366 * 24) {
            assert!(baseline.step().unwrap().is_empty());
            assert!(with_weather.step().unwrap().is_empty());
        }
        assert_eq!(baseline.digest().unwrap(), with_weather.digest().unwrap());
        assert_eq!(baseline.state().economy, with_weather.state().economy);
    }

    #[test]
    #[ignore = "year-scale: steps a fixture year; it runs only in the methods.year group, and only when the owner asks for it"]
    fn fixture_stretches_remain_unchanged_through_the_real_daily_and_monthly_systems() {
        let dir = crate::testing::Dir::new();
        let (_, prepared) = fixture(&dir.0);
        let initial = prepared.simulation.state().clone();
        let stretches = initial.stretches.clone();
        assert!(!stretches.is_empty());
        let rules = Rules::load(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/game/economy.toml"),
        )
        .unwrap();
        let scheduler = gameplay_scheduler_with_rules(
            None,
            Some(Arc::new(rules)),
            BTreeMap::new(),
            BTreeMap::new(),
            BTreeMap::new(),
            BTreeMap::new(),
            BTreeMap::new(),
            BTreeMap::new(),
            BTreeMap::new(),
            None,
            prepared.storage.handle.clone(),
            None,
            None,
            &None,
        );
        let mut game = Simulation::<GameState, GameCommand>::new(
            prepared.simulation.time(),
            prepared.simulation.seed(),
            initial,
            scheduler,
            apply,
        );
        let start = game.date().unwrap();
        let mut crossed_month = false;
        while game.date().unwrap().year == start.year {
            let errors = game.step().unwrap();
            assert!(errors.is_empty(), "{errors:?}");
            if game.date().unwrap().month != start.month {
                crossed_month = true;
                assert_eq!(game.state().stretches, stretches);
            }
        }
        assert!(crossed_month);
        let target_year = game.date().unwrap().year;
        while game.date().unwrap().year == target_year
            && (
                game.date().unwrap().month,
                game.date().unwrap().day,
                game.date().unwrap().hour,
            ) != (start.month, start.day, start.hour)
        {
            let errors = game.step().unwrap();
            assert!(errors.is_empty(), "{errors:?}");
        }
        assert_eq!(game.date().unwrap().year, start.year + 1);
        assert_eq!(
            (
                game.date().unwrap().month,
                game.date().unwrap().day,
                game.date().unwrap().hour
            ),
            (start.month, start.day, start.hour)
        );
        assert_eq!(game.state().stretches, stretches);
    }

    #[test]
    fn mixed_stretches_round_trip_and_saves_bracket_noon() {
        let dir = crate::testing::Dir::new();
        let (game, mut prepared) = fixture(&dir.0);
        let path = super::super::saves::quicksave_path(&game.saves);
        let mut mixed = prepared.simulation.state().stretches.clone();
        let ids: Vec<_> = mixed.keys().copied().collect();
        for (id, category, level, condition) in [
            (ids[0], 1, 1, 0),
            (ids[1], 1, 1, 437),
            (ids[2], 0, 4, 1000),
            (ids[3], 0, 0, 600),
        ] {
            mixed.insert(
                id,
                StretchState {
                    category,
                    level,
                    condition,
                },
            );
        }
        let digest = save_with(&prepared, &path, mixed.clone());
        let load = || {
            prepare(
                &Request {
                    game: &game,
                    vms: &[],
                    load: Some(&path),
                    seed: None,
                },
                || Ok(42),
                &mut |_, _| {},
            )
            .unwrap()
        };
        let loaded = load();
        assert_eq!(loaded.simulation.state().stretches, mixed);
        assert_eq!(loaded.simulation.digest().unwrap(), digest);
        for hour in [11, 13] {
            while prepared.simulation.date().unwrap().hour != hour {
                crate::testing::assert_step_succeeds(&mut prepared.simulation);
            }
            let state = prepared.simulation.state().stretches.clone();
            let digest = save_with(&prepared, &path, state.clone());
            let mut loaded = load();
            assert_eq!(loaded.simulation.digest().unwrap(), digest);
            assert_eq!(loaded.simulation.state().stretches, state);
            for _ in 0..24 {
                crate::testing::assert_step_succeeds(&mut prepared.simulation);
                crate::testing::assert_step_succeeds(&mut loaded.simulation);
            }
            assert_eq!(
                loaded.simulation.digest().unwrap(),
                prepared.simulation.digest().unwrap()
            );
        }
    }

    /// A new game of the shipped scenario, as the game starts it.
    fn shipped_start(dir: &Path, load: Option<&Path>) -> Prepared {
        let game = GameConfig {
            scenario: Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../assets/scenarios/ireland-768"),
            saves: dir.join("saves"),
            events_fixture: None,
        };
        if load.is_none() {
            crate::testing::seed_shared_prepared(&game, (768, 10, 9, 0), 42);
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
        static OPENING: std::sync::LazyLock<Mutex<ShippedOpening>> =
            std::sync::LazyLock::new(|| {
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
            crate::testing::seed_shared_prepared(&game, (768, month, day, hour), 42);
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

    /// Replay the authored start with the real characters and weather in the islands and their observed recruitment sources.
    #[test]
    #[ignore = "year-scale: steps ten shipped years; it runs only in the methods.year group, and only when the owner asks for it"]
    #[expect(
        clippy::too_many_lines,
        reason = "The fixture keeps its real game setup, the reduced scheduler and all monthly observations together."
    )]
    fn ten_year_authored_islands_record_death_causes() {
        use std::collections::BTreeSet;
        let dir = crate::testing::Dir::new();
        let prepared = shipped_start(&dir.0, None);
        let included: BTreeSet<String> = [
            "skellig_michael",
            "inishmurray",
            "locha_lein",
            "devenish",
            "ardfert",
        ]
        .into_iter()
        .map(str::to_owned)
        .collect();
        let map = &prepared.scenario;
        let rules = Arc::clone(prepared.economy_rules.as_ref().unwrap());
        let mut state = prepared.simulation.state().clone();
        state
            .economy
            .places
            .retain(|place| included.contains(&place.id));
        let named_before = state
            .characters
            .iter()
            .filter(|c| included.contains(&c.pop.place))
            .count();
        assert!(
            named_before > 0,
            "the authored five places contain named characters"
        );
        // The real archive only accepts dead or abroad records. Supply one-step external relatives through its read-only lookup,
        // unchanged: none is added to a pop or run by the scheduler.
        let related_ids: BTreeSet<u64> = state
            .characters
            .iter()
            .filter(|c| included.contains(&c.pop.place))
            .flat_map(|c| {
                [c.father, c.mother]
                    .into_iter()
                    .chain(c.spouses.iter().copied())
                    .chain(c.children.iter().copied())
                    .chain(c.life.pregnant_by)
            })
            .filter(|id| *id != ck_characters::UNKNOWN)
            .collect();
        let references: BTreeMap<_, _> = state
            .characters
            .iter()
            .filter(|c| !included.contains(&c.pop.place) && related_ids.contains(&c.id))
            .map(|c| (c.id, c.clone()))
            .collect();
        assert!(
            references.contains_key(&634),
            "Muirenn's father of the expected baby is a reference"
        );
        let reference_ids: BTreeSet<_> = references.keys().copied().collect();
        TEST_ARCHIVE_REFERENCES.with(|rows| *rows.borrow_mut() = references);
        state.characters.retain_test_places(&included);
        assert_eq!(state.characters.iter().count(), named_before);
        assert!(
            state
                .characters
                .iter()
                .all(|c| !reference_ids.contains(&c.id))
        );
        assert_eq!(state.economy.places.len(), 5);
        let mut tables = DayTables::build(map, Some(&rules)).unwrap();
        let filter = |table: &mut BTreeMap<String, Vec<ck_economy::NearbyPlace>>| {
            table.retain(|id, _| included.contains(id));
            for neighbours in table.values_mut() {
                neighbours.retain(|n| included.contains(&n.id));
            }
        };
        filter(&mut tables.nearby_by_place);
        filter(&mut tables.trade_by_place);
        let mut reach = marriage_reach(map, rules.lifecycle.marriage.pool.far_m);
        filter(&mut reach);
        let mut maps = JointMaps::new(map);
        filter(&mut maps.roads);
        filter(&mut maps.seas);
        let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
        let mut weather = WeatherData::load(&assets, map).unwrap();
        let keep: Vec<_> = weather
            .places
            .iter()
            .enumerate()
            .filter_map(|(i, (id, _, _))| included.contains(id).then_some(i))
            .collect();
        weather.places = keep.iter().map(|&i| weather.places[i].clone()).collect();
        weather.winds = keep.iter().map(|&i| weather.winds[i]).collect();
        weather.cells = keep.iter().map(|&i| weather.cells[i]).collect();
        let scheduler = gameplay_scheduler_with_rules(
            None,
            Some(Arc::clone(&rules)),
            tables.quality_by_place,
            tables.land_by_place,
            tables.shelter_by_place,
            tables.nearby_by_place,
            reach,
            tables.trade_by_place,
            place_names(map),
            Some(Arc::new(weather)),
            Some(Arc::clone(&prepared.characters_io)),
            None,
            Some(Arc::new(maps)),
            &None,
        );
        let mut simulation = Simulation::new(
            prepared.simulation.time(),
            prepared.simulation.seed(),
            state,
            scheduler,
            apply,
        );
        let end = GameTime::from_date(Date {
            year: map.start.year + 10,
            month: map.start.month,
            day: map.start.day,
            hour: map.start.hour,
        })
        .unwrap();
        ck_economy::place_movement::test_trace::start();
        let mut island_events = Vec::new();
        let mut saw_death = false;
        while simulation.time() < end {
            let date = simulation.date().unwrap();
            let tick = simulation.time();
            let errors = simulation.step().unwrap();
            assert!(errors.is_empty(), "{date:?}: {errors:?}");
            if date.hour == 12 {
                let census = named_census_rows(simulation.state(), tick).unwrap();
                for place in &simulation.state().economy.places {
                    for (slot, (pop, named)) in
                        place.pops.iter().zip(&census[&place.id]).enumerate()
                    {
                        assert!(
                            pop.cells.without(named).is_some(),
                            "{date:?}: {} pop {slot} cannot hold its named census",
                            place.id
                        );
                    }
                }
            }
            if date.hour != 12 || date.day != 1 {
                continue;
            }
            let economy = &simulation.state().economy;
            for place in &economy.places {
                for pop in &place.pops {
                    let deaths = |month: &ck_economy::deaths::DemographyMonth| {
                        month.deaths.values().map(|v| v.men + v.women).sum::<u64>()
                    };
                    assert_eq!(
                        deaths(&pop.demography.current),
                        pop.counters.current.deaths,
                        "{date:?} {} {}",
                        place.id,
                        pop.kind
                    );
                    if let Some(previous) = pop.demography.months.first() {
                        assert_eq!(
                            deaths(previous),
                            pop.counters.last.deaths,
                            "{date:?} {} {}",
                            place.id,
                            pop.kind
                        );
                    }
                }
            }
            for id in ["inishmurray", "skellig_michael"] {
                let place = economy.places.iter().find(|p| p.id == id).unwrap();
                let people: u64 = place.pops.iter().map(|p| p.workers + p.dependents).sum();
                let causes: BTreeMap<String, u64> = place
                    .pops
                    .iter()
                    .flat_map(|p| {
                        p.demography
                            .months
                            .first()
                            .into_iter()
                            .flat_map(|m| m.deaths.iter())
                    })
                    .fold(BTreeMap::new(), |mut totals, (cause, count)| {
                        *totals.entry(cause.clone()).or_default() += count.men + count.women;
                        totals
                    });
                saw_death |= causes.values().any(|count| *count > 0);
                island_events.push(format!(
                    "{date:?} {id}: people={people}, previous-month deaths={causes:?}"
                ));
            }
        }
        let households = ck_economy::place_movement::test_trace::finish();
        assert!(
            !households.is_empty(),
            "the authored replay must move at least one household"
        );
        for movement in &households {
            let able = movement.original_adults.iter().copied().sum::<u64>();
            assert_eq!(
                movement.denominator, able,
                "the share uses original anonymous adults at home"
            );
            assert!(
                movement.primaries <= able && able > 0,
                "the moving share is at most one"
            );
            let free: u128 = movement.free.iter().map(|&n| u128::from(n)).sum();
            let moved: u128 = movement.moved.iter().map(|&n| u128::from(n)).sum();
            let expected =
                (free * u128::from(movement.primaries) + u128::from(able) / 2) / u128::from(able);
            assert_eq!(
                moved, expected,
                "the household is the exact total quota rounded half up"
            );
            assert!(moved <= free);
            assert!(
                movement
                    .moved
                    .iter()
                    .zip(movement.free)
                    .all(|(&n, available)| n <= available)
            );
        }
        eprintln!("CK456_AUTHORED_HOUSEHOLDS_CHECKED {}", households.len());
        assert!(
            simulation
                .state()
                .characters
                .iter()
                .all(|c| !reference_ids.contains(&c.id)),
            "reference-only people never enter the live scheduler"
        );
        let log = ck_characters::LifeLog::open(prepared.storage.path.join("LOGS")).unwrap();
        log.visit(|line| {
            assert!(
                !reference_ids.contains(&line.id) || line.date < prepared.simulation.time(),
                "reference-only person ran an event"
            );
            Ok(())
        })
        .unwrap();
        TEST_ARCHIVE_REFERENCES.with(|rows| rows.borrow_mut().clear());
        eprintln!("CK456_AUTHORED_ISLAND_EVENTS {island_events:#?}");
        assert!(saw_death, "the replay exercises at least one caused death");
    }

    #[test]
    fn ck456_a_quiet_named_hour_does_not_open_the_archive_or_log() {
        let dir = crate::testing::Dir::new();
        let prepared = shipped_opening();
        let mut state = prepared.state;
        let rules = &prepared.rules;
        let temperature = state
            .economy
            .places
            .iter()
            .map(|place| (place.id.clone(), 140))
            .collect();
        let names = place_names(&prepared.scenario);
        let empty = dir.0.join("quiet-hour");
        fs::create_dir_all(&empty).unwrap();
        let handle = Arc::new(Mutex::new(Some(empty.clone())));
        run_named_hour(
            rules,
            &mut state,
            prepared.time,
            42,
            &temperature,
            &names,
            Some(&handle),
            &None,
        )
        .unwrap();
        assert!(
            !empty.join("ARCH").exists(),
            "a quiet hour does not open the archive"
        );
        assert!(
            !empty.join("LOGS").exists(),
            "a quiet hour does not open the log"
        );
    }

    #[test]
    fn ck456_opening_without_figures_splits_the_population_cells() {
        let dir = crate::testing::Dir::new();
        fs::write(
            dir.0.join("scenario.toml"),
            "id='fixture'\nmap='ireland'\nlocations='locations.toml'\n",
        )
        .unwrap();
        let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
        let scenario_dir = assets.join("scenarios/ireland-768");
        let scenario = ck_map::load_scenario(&scenario_dir).unwrap();
        let rules = Rules::load(assets.join("game/economy.toml")).unwrap();
        let (mut economy, _) = economy::starting_structural_economy(
            &assets,
            &scenario_dir,
            &scenario,
            scenario.start_seed,
        )
        .unwrap();
        let start = GameTime::from_date(Date {
            year: scenario.start.year,
            month: scenario.start.month,
            day: scenario.start.day,
            hour: scenario.start.hour,
        })
        .unwrap();
        let (characters, _) = new_game_characters(
            &dir.0,
            &scenario,
            Some(&rules),
            &mut economy,
            &dir.0,
            scenario.start_seed,
            start,
            &mut |_, _| {},
        )
        .unwrap();
        assert_eq!(characters.iter().count(), 0);
        assert!(!economy.provisional_opening);
        for pop in economy.places.iter().flat_map(|place| &place.pops) {
            assert_eq!(
                (pop.workers, pop.dependents),
                (pop.cells.workers(), pop.cells.dependents())
            );
        }
    }

    #[test]
    fn ck467_play_seeds_diverge_and_save_replays_after_one_day() {
        struct TradeLooks;
        impl Drop for TradeLooks {
            fn drop(&mut self) {
                economy::TRADE_LOOKS.with(|flag| flag.set(false));
            }
        }
        economy::TRADE_LOOKS.with(|flag| flag.set(true));
        let _trade_looks = TradeLooks;
        let dir = crate::testing::Dir::new();
        let game = GameConfig {
            scenario: Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../assets/scenarios/ireland-768"),
            saves: dir.0.join("saves"),
            events_fixture: None,
        };
        let make = |seed| {
            prepare(
                &Request {
                    game: &game,
                    vms: &[],
                    load: None,
                    seed: Some(seed),
                },
                || Ok(seed),
                &mut |_, _| {},
            )
            .unwrap()
        };
        let mut a = make(42);
        let mut b = make(42);
        let mut c = make(100);
        let mut other_opening = c.simulation.state().economy.clone();
        assert_eq!(other_opening.waters.seed, 100);
        assert_eq!(a.simulation.state().economy.waters.seed, 42);
        other_opening.waters.seed = 42;
        assert_eq!(
            a.simulation.state().economy,
            other_opening,
            "opening disease and other starting economy details use the scenario seed"
        );
        let locks = fs::read_dir(game.saves.join("history/locks"))
            .unwrap()
            .count();
        assert_eq!(locks, 3, "each new game has a distinct campaign");
        for _ in 0..12 {
            for game in [&mut a, &mut b, &mut c] {
                assert!(game.simulation.step().unwrap().is_empty());
            }
        }
        let path = dir.0.join("saves/ck467.cksave");
        save_with(&a, &path, a.simulation.state().stretches.clone());
        let mut resumed = shipped_start(&dir.0, Some(&path));
        for _ in 0..12 {
            for game in [&mut a, &mut b, &mut c, &mut resumed] {
                assert!(game.simulation.step().unwrap().is_empty());
            }
        }
        let digest = a.simulation.digest().unwrap();
        assert_eq!(digest, b.simulation.digest().unwrap());
        assert_eq!(digest, resumed.simulation.digest().unwrap());
        assert_ne!(digest, c.simulation.digest().unwrap());
    }

    /// CK-433 (11c.8 rule 25): a save written under other travel rules is refused by the same build, though nothing but `game/travel.toml`
    /// differs: the rules hash it carries is the hash of the rules it was played under, and the travel rules are in it.
    #[test]
    fn a_same_build_save_under_other_travel_rules_is_refused_at_start() {
        let dir = crate::testing::Dir::new();
        let source = shipped_start(&dir.0, None);
        let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
        // The rules files the hash covers, with the travel rules edited.
        let other = dir.0.join("other-assets");
        fs::create_dir_all(other.join("map/ireland")).unwrap();
        copy_tree(&assets.join("game"), &other.join("game"));
        fs::copy(
            assets.join("map/ireland/terrain.toml"),
            other.join("map/ireland/terrain.toml"),
        )
        .unwrap();
        let travel = fs::read_to_string(other.join("game/travel.toml")).unwrap();
        fs::write(
            other.join("game/travel.toml"),
            format!("{travel}\n# slower\n"),
        )
        .unwrap();
        let mut meta = source.identity.meta(42);
        assert_eq!(
            hashes::rules_hash(&assets).unwrap(),
            meta.rules_hash,
            "the save's own rules are the shipped ones"
        );
        meta.rules_hash = hashes::rules_hash(&other).unwrap();
        assert_ne!(meta.rules_hash, source.identity.rules_hash);
        let save = source.simulation.save(meta);
        let path = super::super::saves::quicksave_path(&dir.0.join("saves"));
        write_save(&source, &save, &path);
        let game = GameConfig {
            scenario: assets.join("scenarios/ireland-768"),
            saves: dir.0.join("saves"),
            events_fixture: None,
        };
        let refused = prepare(
            &Request {
                game: &game,
                vms: &[],
                load: Some(&path),
                seed: None,
            },
            || Ok(42),
            &mut |_, _| {},
        );
        let message = refused.err().expect("the save is refused");
        assert!(message.contains("rules"), "{message}");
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

    #[test]
    fn recorder_copies_the_completed_month_without_changing_the_simulation() {
        let dir = crate::testing::Dir::new();
        let source = shipped_start_on_the_31st(&dir.0, None);
        let control = fork_shipped_opening(&dir.0, &source, shipped_start_on_the_31st);
        let rules = source.economy_rules.clone().unwrap();
        let outputs = || Outputs {
            log: Box::new(|_, _| {}),
            publish: Box::new(|_| {}),
            fail: Box::new(|e| panic!("{e}")),
        };
        let mut recorded = test_core_running(source, dir.0.join("saves"), outputs());
        let mut plain =
            test_core_running(control, dir.0.join("saves"), outputs()).without_history();
        while recorded.date()
            < (Date {
                year: 768,
                month: 11,
                day: 1,
                hour: 13,
            })
        {
            assert!(recorded.history_months().is_empty());
            recorded.step_for_tests();
            plain.step_for_tests();
        }
        assert_eq!(
            recorded.history_months(),
            &[super::super::history::MonthRecord::sample(
                &rules,
                &recorded.state().economy,
                768,
                10
            )]
        );
        let state = &recorded.state().economy;
        let place = state
            .places
            .iter()
            .find(|place| !place.pops.is_empty())
            .unwrap();
        let record = recorded.history_months()[0]
            .places
            .iter()
            .find(|item| item.id == place.id)
            .unwrap();
        assert_eq!(
            (record.births, record.deaths),
            (place.counters.last.births, place.counters.last.deaths)
        );
        assert_eq!(record.goods[0].id, rules.goods[0].id);
        assert_eq!(record.goods[0].price, place.prices_milli[0]);
        assert_eq!(record.goods[0].produced, place.counters.last.produced[0]);
        let pop = &place.pops[0];
        let pop_record = record.pops.iter().find(|item| item.id == pop.id).unwrap();
        assert_eq!(
            (
                pop_record.workers,
                pop_record.dependents,
                pop_record.births,
                pop_record.deaths
            ),
            (
                pop.workers,
                pop.dependents,
                pop.counters.last.births,
                pop.counters.last.deaths
            )
        );
        let mut reordered = state.clone();
        for place in &mut reordered.places {
            place.pops.reverse();
        }
        let resampled = super::super::history::MonthRecord::sample(&rules, &reordered, 768, 10);
        let reordered_place = resampled
            .places
            .iter()
            .find(|item| item.id == place.id)
            .unwrap();
        for pop in &place.pops {
            let row = reordered_place
                .pops
                .iter()
                .find(|row| row.id == pop.id)
                .unwrap();
            assert_eq!(
                (row.workers, row.dependents, row.births, row.deaths),
                (
                    pop.workers,
                    pop.dependents,
                    pop.counters.last.births,
                    pop.counters.last.deaths
                )
            );
        }
        assert_eq!(
            ck_sim::Canonical::to_bytes(recorded.state()).unwrap(),
            ck_sim::Canonical::to_bytes(plain.state()).unwrap()
        );
        recorded.step_for_tests();
        assert_eq!(recorded.history_months().len(), 1);
    }

    /// CK-441: the graph viewer reads what the core publishes. The history revision rises when a month is recorded and when a load replaces the
    /// history, the horizon follows the clock, and a graph asked of the host is answered from the recorded month.
    #[test]
    fn the_graph_viewer_reads_the_history_the_core_publishes_and_its_revision_rises_with_each_change()
     {
        use super::super::history_view::{Graph, Host, Outcome, Range, Request, Subject};
        let dir = crate::testing::Dir::new();
        let source = shipped_start_on_the_31st(&dir.0, None);
        let start = source.scenario.start;
        let outputs = || Outputs {
            log: Box::new(|_, _| {}),
            publish: Box::new(|_| {}),
            fail: Box::new(|e| panic!("{e}")),
        };
        let (ready, woken) = std::sync::mpsc::channel();
        let host = Host::new(Arc::new(move || {
            let _ = ready.send(());
        }));
        let mut core = test_core_running(source, dir.0.join("saves"), outputs())
            .with_history_host(host.clone(), start);
        let first = core.snapshot().history_revision;
        assert!(first > 0, "a game with history publishes it at once");
        // Nothing is recorded before the first 1st: no subjects beyond `global` and no chart.
        let request = |number| Request {
            subject: Subject::Global,
            graph: Graph::People,
            range: Range::All,
            budget: 250,
            serial: number,
        };
        host.request(request(1));
        woken.recv().unwrap();
        assert_eq!(host.take()[0].outcome, Outcome::NoRecords);
        while core.date()
            < (Date {
                year: 768,
                month: 11,
                day: 1,
                hour: 13,
            })
        {
            assert_eq!(
                core.snapshot().history_revision,
                first,
                "no change, no new revision"
            );
            core.step_for_tests();
        }
        let recorded = core.snapshot().history_revision;
        assert!(recorded > first, "a recorded month is a new revision");
        host.request(request(2));
        woken.recv().unwrap();
        let answer = host.take().remove(0);
        assert_eq!((answer.request, answer.revision), (2, recorded));
        let Outcome::Chart(chart) = answer.outcome else {
            panic!("a chart of the recorded month");
        };
        assert_eq!(chart.horizon, (768, 10));
        assert_eq!(
            chart.columns.len(),
            1,
            "all starts at the origin: one year, 768"
        );
        assert_eq!(chart.columns[0].months, 1);
        // A save and a quickload: the load replaces the history, so the revision rises again and the host serves it.
        core.dispatch(Message::Control(Control::Quicksave), Duration::ZERO);
        core.step_for_tests();
        core.dispatch(Message::Control(Control::Quickload), Duration::ZERO);
        let loaded = core.snapshot().history_revision;
        assert!(loaded > recorded, "a load is a new revision");
        host.request(request(3));
        woken.recv().unwrap();
        let after = host.take().remove(0);
        assert_eq!(after.revision, loaded);
        assert!(matches!(after.outcome, Outcome::Chart(_)));
    }

    /// CK-431: a same-build save is read by the same code, and trade state that names a vehicle kind the rules do not have is refused when
    /// the game starts from it, before it is installed.
    #[test]
    fn a_same_build_save_with_malformed_trade_state_is_refused_at_start() {
        let dir = crate::testing::Dir::new();
        let source = shipped_start(&dir.0, None);
        let mut save = source.simulation.save(source.identity.meta(42));
        let goods = save.state.economy.places[0].pops[0].stock.len();
        save.state.economy.trade.jobs = 1;
        save.state.economy.places[0]
            .trade
            .jobs
            .push(ck_economy::Job {
                number: 1,
                pop: 0,
                kind: ck_economy::JobKind::Build {
                    vehicle: 99,
                    trip: None,
                },
                made: 0,
                need_goods: vec![0; goods],
                need_animals: Vec::new(),
                stock: vec![0; goods],
                animals: Vec::new(),
                fleece: BTreeMap::default(),
                hands: None,
                given_up: None,
            });
        let path = super::super::saves::quicksave_path(&dir.0.join("saves"));
        write_save(&source, &save, &path);
        let game = GameConfig {
            scenario: Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../assets/scenarios/ireland-768"),
            saves: dir.0.join("saves"),
            events_fixture: None,
        };
        let refused = prepare(
            &Request {
                game: &game,
                vms: &[],
                load: Some(&path),
                seed: None,
            },
            || Ok(42),
            &mut |_, _| {},
        );
        let message = refused.err().expect("the save is refused").clone();
        assert!(message.contains("trade"), "{message}");
    }

    #[test]
    fn hourly_low_wind_survives_a_real_save_and_load() {
        let dir = crate::testing::Dir::new();
        let mut prepared = shipped_start(&dir.0, None);
        let weather = Arc::clone(prepared.weather.as_ref().unwrap());
        let field =
            super::super::wind::WindField::new(weather.backdrop.as_ref().unwrap(), &weather.rules)
                .unwrap();
        let mut state = prepared.simulation.state().clone();
        field
            .place(&mut state.lows, 22833 - 105, 15538 - 105, 300_000, 6000)
            .unwrap();
        let date = Date {
            year: 768,
            month: 10,
            day: 9,
            hour: 6,
        };
        let scheduler = move || {
            let mut scheduler = Scheduler::<GameState>::new();
            let weather = Arc::clone(&weather);
            scheduler
                .register("weather.hourly", Cadence::Hourly, move |state, tick| {
                    weather.step_lows(&mut state.lows, tick.date());
                    Ok(())
                })
                .unwrap();
            scheduler
        };
        prepared.simulation = Simulation::new(
            GameTime::from_date(date).unwrap(),
            42,
            state,
            scheduler(),
            apply,
        );
        let mut core = core_over(
            prepared,
            dir.0.join("saves"),
            Outputs {
                log: Box::new(|_, _| {}),
                publish: Box::new(|_| {}),
                fail: Box::new(|error| panic!("{error}")),
            },
            scheduler,
        );
        let first = core.snapshot();
        assert_eq!(first.weather["birr"].1, Some((18, "S".into())));
        core.dispatch(Message::Control(Control::Quicksave), Duration::ZERO);
        core.dispatch(Message::Control(Control::TogglePause), Duration::ZERO);
        core.run_wake(Duration::from_secs(1), &mut || None);
        let second = core.snapshot();
        assert_eq!(second.date.hour, 7);
        assert_eq!(second.economy_revision, first.economy_revision);
        assert_eq!(second.weather["birr"].1, Some((16, "SW".into())));
        core.dispatch(Message::Control(Control::Quickload), Duration::from_secs(1));
        let loaded = core.snapshot();
        assert_eq!(loaded.date.hour, 6);
        assert_eq!(loaded.weather["birr"], first.weather["birr"]);
    }

    #[test]
    fn a_root_without_backdrop_refuses_a_nonempty_weather_list() {
        let dir = crate::testing::Dir::new();
        let (game, source) = fixture(&dir.0);
        let path = super::super::saves::quicksave_path(&game.saves);
        let low = super::super::lows::Low {
            number: 1,
            x: 21_361_500,
            y: 15_777_500,
            radius: 500_000,
            depth: 3000,
            strongest: 4489,
        };
        let high = super::super::lows::High {
            number: 1,
            x: 21_228_500,
            y: 15_559_500,
            radius: 800_000,
            height: 2000,
            air: 5000,
            greatest: 2000,
            worn: 0,
            fed: 0,
        };
        for (entries, highs) in [(vec![low], vec![]), (vec![], vec![high])] {
            let mut save = source.simulation.save(source.identity.meta(42));
            save.state.lows = super::super::lows::Lows {
                next: 2,
                entries,
                highs,
            };
            write_save(&source, &save, &path);
            let result = prepare(
                &Request {
                    game: &game,
                    vms: &[],
                    load: Some(&path),
                    seed: None,
                },
                || Ok(42),
                &mut |_, _| {},
            );
            assert!(result.err().unwrap().contains("weather list"));
            let lines = Arc::new(Mutex::new(Vec::new()));
            let captured = Arc::clone(&lines);
            let (_, running) = fixture(&dir.0);
            let mut core = test_core(
                running,
                game.saves.clone(),
                Outputs {
                    log: Box::new(move |_, line| captured.lock().unwrap().push(line)),
                    publish: Box::new(|_| {}),
                    fail: Box::new(|e| panic!("{e}")),
                },
            );
            let before = core.digest();
            core.dispatch(Message::Control(Control::Quickload), Duration::ZERO);
            assert_eq!(core.digest(), before);
            assert!(
                lines
                    .lock()
                    .unwrap()
                    .iter()
                    .any(|line| line.contains("weather list"))
            );
        }
    }

    #[test]
    // Long run: selected by app.long.
    fn app_long_malformed_weather_lists_are_refused_by_both_load_paths() {
        let dir = crate::testing::Dir::new();
        let source = shipped_start(&dir.0, None);
        let game = GameConfig {
            scenario: Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../assets/scenarios/ireland-768"),
            saves: dir.0.join("saves"),
            events_fixture: None,
        };
        let weather = source.weather.as_ref().unwrap();
        let field =
            super::super::wind::WindField::new(weather.backdrop.as_ref().unwrap(), &weather.rules)
                .unwrap();
        let mut valid = super::super::lows::Lows::default();
        field
            .place(&mut valid, 21361, 15777, 500_000, 3000)
            .unwrap();
        field
            .place(&mut valid, 21892, 15336, 800_000, 2000)
            .unwrap();
        let mut cases = Vec::new();
        let mut order = valid.clone();
        order.entries.reverse();
        cases.push(order);
        let mut number = valid.clone();
        number.next = 2;
        cases.push(number);
        let mut radius = valid.clone();
        radius.entries[0].radius = 49_999;
        cases.push(radius);
        let mut shared = valid.clone();
        field
            .place_high(&mut shared, [21228, 15559], 800_000, 2000, 5000)
            .unwrap();
        shared.highs[0].number = 2;
        cases.push(shared);
        let mut centre = valid;
        centre.entries[0].y = 0;
        cases.push(centre);
        let path = super::super::saves::quicksave_path(&game.saves);
        for bad in cases {
            let mut save = source.simulation.save(source.identity.meta(42));
            save.state.lows = bad;
            write_save(&source, &save, &path);
            let result = prepare(
                &Request {
                    game: &game,
                    vms: &[],
                    load: Some(&path),
                    seed: None,
                },
                || Ok(42),
                &mut |_, _| {},
            );
            assert!(result.err().unwrap().contains("weather list"));
            let lines = Arc::new(Mutex::new(Vec::new()));
            let captured = Arc::clone(&lines);
            let mut core = test_core_running(
                shipped_start(&dir.0, None),
                game.saves.clone(),
                Outputs {
                    log: Box::new(move |_, line| captured.lock().unwrap().push(line)),
                    publish: Box::new(|_| {}),
                    fail: Box::new(|e| panic!("{e}")),
                },
            );
            let before = core.digest();
            core.dispatch(Message::Control(Control::Quickload), Duration::ZERO);
            assert_eq!(core.digest(), before);
            assert!(
                lines
                    .lock()
                    .unwrap()
                    .iter()
                    .any(|line| line.contains("weather list"))
            );
        }
    }

    #[test]
    fn trial_a_six_hour_save_resumes_the_same_low() {
        let dir = crate::testing::Dir::new();
        let source = shipped_start(&dir.0, None);
        let weather = source.weather.as_ref().unwrap();
        let field =
            super::super::wind::WindField::new(weather.backdrop.as_ref().unwrap(), &weather.rules)
                .unwrap();
        let mut save = source.simulation.save(source.identity.meta(42));
        field
            .place(&mut save.state.lows, 21361, 15777, 500_000, 3000)
            .unwrap();
        for _ in 0..6 {
            field.step(&mut save.state.lows, 769, 1, 7);
        }
        assert_eq!(
            (save.state.lows.entries[0].x, save.state.lows.entries[0].y),
            (21_769_841, 15_530_381)
        );
        save.time = GameTime::from_date(Date {
            year: 769,
            month: 1,
            day: 3,
            hour: 6,
        })
        .unwrap();
        // The weather trial constructs a new synthetic clock without running the economy.
        save.state.economy.supper = ck_economy::SupperState::default();
        ck_economy::initialize_supper(
            source.economy_rules.as_deref().unwrap(),
            &mut save.state.economy,
            save.time.hours(),
        )
        .unwrap();
        let mut expected = save.state.lows.clone();
        let path = super::super::saves::quicksave_path(&dir.0.join("saves"));
        write_save(&source, &save, &path);
        let mut loaded = shipped_start(&dir.0, Some(&path));
        assert_eq!(loaded.simulation.state().lows, expected);
        field.step(&mut expected, 769, 1, 7);
        // The fixture moves only the saved clock, leaving the population cells 86 days behind.
        // demography.hour refuses that census mismatch; this test exercises the low's resumed motion.
        let errors = loaded.simulation.step().unwrap();
        assert!(
            errors.iter().all(|error| error.system == "demography.hour"),
            "unexpected system errors on weather trial step: {errors:?}"
        );
        assert_eq!(loaded.simulation.state().lows, expected);
    }

    #[test]
    fn opening_security_uses_finalized_headcounts_including_home_strength_threshold() {
        let source = shipped_opening();
        let rules = &source.rules;
        let economy = &source.state.economy;
        for place in &economy.places {
            let final_people: u64 = place
                .pops
                .iter()
                .map(|pop| pop.workers + pop.dependents)
                .sum();
            assert_eq!(
                place.security.snapshot_people,
                Some(final_people),
                "opening security snapshot_people at {} must match finalized headcount",
                place.id
            );
        }
        let mut resampled = economy.clone();
        let start_date = source.time.date().unwrap();
        ck_economy::security::sample_world(
            rules,
            &mut resampled,
            (start_date.year, start_date.month),
            &BTreeMap::new(),
        )
        .unwrap();
        for (actual, expected) in economy.places.iter().zip(&resampled.places) {
            for (pop_a, pop_b) in actual.pops.iter().zip(&expected.pops) {
                assert_eq!(pop_a.consumption.security_pm, pop_b.consumption.security_pm);
                assert_eq!(pop_a.consumption.security, pop_b.consumption.security);
            }
        }

        // Cross the 1,000-person home-strength threshold during character setup (999 -> 1,005).
        let start = GameTime::from_date(Date {
            year: 768,
            month: 10,
            day: 9,
            hour: 0,
        })
        .unwrap();
        let mut state = economy.clone();
        state.places.truncate(1);
        let place_id = state.places[0].id.clone();
        let peasant_slot = state.places[0]
            .pops
            .iter()
            .position(|pop| pop.kind == "peasant")
            .unwrap();
        for (index, pop) in state.places[0].pops.iter_mut().enumerate() {
            (pop.workers, pop.dependents) = if index == peasant_slot {
                (600, 399)
            } else {
                (0, 0)
            };
            pop.employment.fill(ck_economy::Employment::default());
        }
        for building in &mut state.places[0].buildings {
            building.employment.fill(ck_economy::Employment::default());
        }
        ck_economy::security::sample_world(rules, &mut state, (768, 10), &BTreeMap::new()).unwrap();
        assert_eq!(state.places[0].security.snapshot_people, Some(999));
        assert_eq!(
            state.places[0].pops[peasant_slot].consumption.security_pm,
            500
        );

        // Provisional character setup adds 6 dependents (via the start safety net) -> 1,005 final people.
        state.begin_provisional_opening();
        for _ in 0..6 {
            state.add_start_dependent(&place_id, peasant_slot).unwrap();
        }
        let characters = ck_characters::CharacterStore::default();
        initialize_character_cells(rules, &mut state, &characters, start, &mut |_, _| {}).unwrap();
        assert_eq!(state.places[0].security.snapshot_people, Some(1005));
        assert_eq!(
            state.places[0].pops[peasant_slot].consumption.security_pm,
            550
        );
        assert_eq!(
            state.places[0].pops[peasant_slot]
                .consumption
                .security
                .as_ref()
                .unwrap()
                .modifiers,
            vec![ck_economy::security::Modifier {
                source: ck_economy::security::ModifierSource::HomeStrength,
                amount_pm: 50,
            }]
        );
        // A new pop arriving after opening also inherits the finalized 1,005-person snapshot.
        let mut arrival = state.places[0].pops[peasant_slot].clone();
        arrival.id = ck_sim::pop_id(999);
        arrival.consumption.security_pm = 0;
        arrival.consumption.security = None;
        state.places[0].pops.push(arrival);
        let new_index = state.places[0].pops.len() - 1;
        ck_economy::security::sample_new_pop(rules, &mut state.places[0], new_index).unwrap();
        assert_eq!(state.places[0].pops[new_index].consumption.security_pm, 550);
    }

    #[test]
    fn placed_low_follows_clock_and_both_load_paths() {
        let dir = crate::testing::Dir::new();
        let source = shipped_start(&dir.0, None);
        assert_eq!(
            hashes::rules_hash(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets"))
                .unwrap(),
            "941d8a863fbc6dc2"
        );
        let mut save = source.simulation.save(source.identity.meta(42));
        let weather = source.weather.as_ref().unwrap();
        let field =
            super::super::wind::WindField::new(weather.backdrop.as_ref().unwrap(), &weather.rules)
                .unwrap();
        field
            .place(&mut save.state.lows, 21361, 15777, 500_000, 3000)
            .unwrap();
        assert_eq!(
            super::super::wind::display(save.state.lows.entries[0].strongest, 0).0,
            45
        );
        let path = super::super::saves::quicksave_path(&dir.0.join("saves"));
        write_save(&source, &save, &path);
        let mut game = shipped_start(&dir.0, Some(&path));
        let game_config = GameConfig {
            scenario: Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../assets/scenarios/ireland-768"),
            saves: dir.0.join("saves"),
            events_fixture: None,
        };
        let mut loaded = None;
        for (hour, expected) in [
            (7, (21_731_229, 15_643_875)),
            (12, (21_997_712, 15_588_624)),
            (13, (22_052_089, 15_578_602)),
        ] {
            while game.simulation.date().unwrap().hour != hour {
                crate::testing::assert_step_succeeds(&mut game.simulation);
            }
            let low = &game.simulation.state().lows.entries[0];
            assert_eq!((low.x, low.y), expected);
            let view = view_builder(game.view_wiring())(
                game.simulation.state(),
                game.simulation.date().unwrap(),
            );
            assert_eq!(
                view.places
                    .iter()
                    .find(|p| p.id == "birr")
                    .unwrap()
                    .wind
                    .as_ref()
                    .unwrap(),
                &(2, "SW".to_owned())
            );
            if hour == 7 {
                loaded = Some(load_both_ways(
                    &dir.0,
                    &game_config,
                    &game,
                    "weather",
                    shipped_start,
                ));
            } else {
                follow_to(
                    loaded.as_mut().unwrap(),
                    &game,
                    game.simulation.date().unwrap(),
                );
            }
        }
        let end = Date {
            year: 768,
            month: 10,
            day: 10,
            hour: 0,
        };
        while game.simulation.date().unwrap() != end {
            crate::testing::assert_step_succeeds(&mut game.simulation);
        }
        follow_to(loaded.as_mut().unwrap(), &game, end);
        let low = &game.simulation.state().lows.entries[0];
        assert_eq!((low.x, low.y), (22_589_673, 15_510_428));
        let view = view_builder(game.view_wiring())(game.simulation.state(), end);
        assert_eq!(
            view.places
                .iter()
                .find(|p| p.id == "birr")
                .unwrap()
                .wind
                .as_ref()
                .unwrap(),
            &(2, "SW".to_owned())
        );
    }

    #[test]
    fn shipped_ninth_october_start_opens_with_october_crop_work() {
        let game = shipped_opening();
        let start = game.time.date().unwrap();
        assert_eq!((start.month, start.day, start.hour), (10, 9, 0));
        let (original, _) = crate::testing::shared_shipped_economy(game.scenario.start_seed);
        for (built, installed) in original.places.iter().zip(&game.state.economy.places) {
            for (built, installed) in built.buildings.iter().zip(&installed.buildings) {
                // Only the game has named people, who are not hired, so the hands a house or a seat gets last may differ (CK-707, CK-722).
                if matches!(built.kind.as_str(), "monastery" | "nunnery" | "demesne") {
                    continue;
                }
                for (built, installed) in built.level_records.iter().zip(&installed.level_records) {
                    assert_eq!(built.unpaid_work, installed.unpaid_work);
                }
            }
        }
        let mut positive = 0;
        for place in &original.places {
            for building in &place.buildings {
                for level in &building.level_records {
                    if let Some(account) = level.unpaid_work.get("oats") {
                        if level.paused {
                            assert_eq!(
                                account,
                                &ck_economy::bigint::Big::default(),
                                "paused level {}",
                                level.number
                            );
                        } else {
                            positive += usize::from(account != &ck_economy::bigint::Big::default());
                        }
                    }
                }
            }
        }
        assert!(positive > 0);
    }

    #[test]
    #[expect(
        clippy::too_many_lines,
        reason = "The witness keeps the six dated boundaries and their world totals together."
    )]
    fn ck519_shipped_five_day_stock_segments_reconcile() {
        fn advance_hours(
            inputs: &SchedulerInputs,
            state: &mut GameState,
            mut hour: GameTime,
            count: usize,
        ) {
            let rules = inputs.rules.as_deref().unwrap();
            for _ in 0..count {
                hour = hour.next();
                let date = hour.date().unwrap();
                if date.hour == 18 {
                    let (ledger, segments) = ck_economy::run_supper(
                        rules,
                        &mut state.economy,
                        date,
                        &inputs
                            .weather
                            .as_deref()
                            .map_or_else(BTreeMap::new, WeatherData::latitudes),
                    )
                    .unwrap();
                    assert!(
                        segments
                            .iter()
                            .all(ck_economy::daily_ledger::Segment::reconciles)
                    );
                    state
                        .characters
                        .run_supper_weights(
                            hour,
                            &rules.genetics,
                            &rules.lifecycle.nutrition,
                            &rules.food_energy,
                            &ledger.cell_energy,
                            &rules.body,
                            &state.economy,
                        )
                        .unwrap();
                }
                if date.hour == 0 {
                    let populations = ck_characters::Ledger::new(&mut state.economy);
                    state
                        .characters
                        .run_named_age_crossings(&populations, hour)
                        .unwrap();
                }
                let temperature = if let Some(weather) = inputs.weather.as_deref() {
                    weather.step_lows(&mut state.lows, date);
                    weather
                        .hourly(&state.lows, date)
                        .into_iter()
                        .map(|(id, (temperature, _))| (id, temperature))
                        .collect()
                } else {
                    state
                        .economy
                        .places
                        .iter()
                        .map(|p| (p.id.clone(), 140))
                        .collect()
                };
                run_named_hour(
                    rules,
                    state,
                    hour,
                    42,
                    &temperature,
                    &inputs.place_names,
                    Some(&inputs.characters_io),
                    &None,
                )
                .unwrap_or_else(|error| panic!("named hour {date:?}: {error}"));
                let named = named_census_rows(state, hour).unwrap();
                ck_economy::place_hour::apply(
                    rules,
                    &mut state.economy,
                    &ck_economy::place_hour::Inputs {
                        named: &named,
                        temperature: &temperature,
                        seed: 42,
                        when: hour,
                    },
                )
                .unwrap();
            }
        }
        let dir = crate::testing::Dir::new();
        let game = shipped_start_from(&dir.0, None, (10, 28, 0));
        let inputs = SchedulerInputs::new(&game);
        let rules = inputs.rules.as_deref().unwrap();
        let mut state = game.simulation.state().clone();
        let start = GameTime::from_date(Date {
            year: 768,
            month: 10,
            day: 28,
            hour: 0,
        })
        .unwrap();
        advance_hours(&inputs, &mut state, start, 12);
        let mut saw_exchange = false;
        let mut saw_consumption = false;
        let mut saw_wages = false;
        let mut saw_rent = false;
        let mut saw_fee = false;
        let mut archive_cache = ArchiveCache::default();
        for (month, day) in [(10, 28), (10, 29), (10, 30), (10, 31), (11, 1), (11, 2)] {
            let date = Date {
                year: 768,
                month,
                day,
                hour: 12,
            };
            let when = GameTime::from_date(date).unwrap();
            let census = named_census_rows(&state, when).unwrap();
            let degree = degree_hours_for(inputs.weather.as_deref(), rules, date).unwrap();
            let latitudes = inputs
                .weather
                .as_deref()
                .map_or_else(BTreeMap::new, WeatherData::latitudes);
            let ledger = ck_economy::run_joint_daily_economy(
                rules,
                &mut state.economy,
                date,
                &ck_economy::JointDailyInputs {
                    named: &census,
                    quality: &inputs.quality_by_place,
                    shelter: &inputs.shelter_by_place,
                    recruitment: &inputs.nearby_by_place,
                    disease_neighbours: &inputs.joint_maps.roads,
                    disease_sea_neighbours: &inputs.joint_maps.seas,
                    land: &inputs.land_by_place,
                    trade: &inputs.trade_by_place,
                    degree_hours: &degree,
                    seed: 42,
                    latitudes: &latitudes,
                    marriage_law: false,
                },
            )
            .unwrap_or_else(|error| panic!("daily pass {month}/{day}: {error}"));
            let mut world = vec![0_u64; rules.goods.len()];
            for place in &ledger.places {
                let daily = place
                    .daily
                    .as_ref()
                    .expect("each shipped place records its daily phases");
                assert!(
                    daily.reconciles(day == 1),
                    "{} {month}/{day}",
                    place.place_id
                );
                for (total, amount) in world.iter_mut().zip(&daily.closing) {
                    *total = total.checked_add(*amount).unwrap();
                }
                for segment in &daily.segments {
                    use ck_economy::daily_ledger::Phase;
                    match segment.phase {
                        Phase::Market => {
                            saw_exchange |= segment
                                .entered
                                .values()
                                .chain(segment.left.values())
                                .flatten()
                                .any(|amount| *amount > 0);
                        }
                        Phase::Consumption => {
                            saw_consumption |=
                                segment.left.values().flatten().any(|amount| *amount > 0);
                        }
                        Phase::Payday => {
                            saw_wages |= segment
                                .left
                                .get("wages allocated")
                                .is_some_and(|values| values.iter().any(|amount| *amount > 0));
                        }
                        Phase::Monthly => {
                            saw_rent |= segment
                                .left
                                .get("rent paid")
                                .is_some_and(|values| values.iter().any(|amount| *amount > 0));
                            saw_fee |= segment
                                .left
                                .get("fees paid")
                                .is_some_and(|values| values.iter().any(|amount| *amount > 0));
                        }
                        _ => {}
                    }
                }
            }
            assert_eq!(
                ledger.stock_after, world,
                "world closing stock on {month}/{day}"
            );
            if day != 1 {
                assert!(ledger.produced.iter().any(|amount| *amount > 0));
            }
            state
                .characters
                .run_noon_strength(&rules.genetics, &rules.body, &state.economy)
                .unwrap();
            state
                .characters
                .run_named_rickets(&state.economy, &rules.food_energy, 42, when)
                .unwrap();
            run_character_passes_cached(
                rules,
                &mut state,
                when,
                42,
                &inputs.reach_by_place,
                &inputs.place_names,
                Some(&inputs.characters_io),
                &mut archive_cache,
            )
            .unwrap();
            if (month, day) != (11, 2) {
                advance_hours(&inputs, &mut state, when, 24);
            }
        }
        assert!(saw_exchange && saw_consumption && saw_wages && saw_rent && saw_fee);
    }

    #[expect(
        clippy::too_many_lines,
        reason = "The shipped witness compares first-noon fuel and reports every place at first payday."
    )]
    pub(in crate::game) fn shipped_october_opening_reports_first_payday_wood_supply() {
        let dir = crate::testing::Dir::new();
        let mut game = shipped_start(&dir.0, None);
        let rules = game.economy_rules.as_ref().unwrap();
        let hardwood = rules
            .goods
            .iter()
            .position(|good| good.id == "hardwood")
            .unwrap();
        let armagh = game
            .simulation
            .state()
            .economy
            .places
            .iter()
            .find(|p| p.id == "armagh")
            .unwrap();
        let land = &game.view_wiring().land_by_place["armagh"];
        let supplied = land.land_cells.get("forest").copied().unwrap_or(0) > 0
            || land.land_cells.get("bog").copied().unwrap_or(0) > 0;
        let opening: Vec<_> = armagh
            .buildings
            .iter()
            .filter(|b| b.kind == "farm" || b.kind == "monastery")
            .map(|b| (b.kind.clone(), b.stock[hardwood]))
            .collect();
        let mut first_day_short = Vec::new();
        while {
            let now = game.simulation.date().unwrap();
            now.month == 10 || (now.month == 11 && now.day == 1 && now.hour < 11)
        } {
            let errors = game.simulation.step().unwrap();
            assert!(errors.is_empty(), "{errors:?}");
            let now = game.simulation.date().unwrap();
            if now.month == 10 && now.day == 9 && now.hour == 13 && supplied {
                let armagh = game
                    .simulation
                    .state()
                    .economy
                    .places
                    .iter()
                    .find(|p| p.id == "armagh")
                    .unwrap();
                for (kind, amount) in &opening {
                    let building = armagh.buildings.iter().find(|b| &b.kind == kind).unwrap();
                    let opened = building
                        .recipe_state
                        .pantry_milli
                        .get("hardwood")
                        .copied()
                        .unwrap_or(0);
                    if *amount > 0 && building.stock[hardwood] == 0 && opened == 0 {
                        first_day_short.push((kind.clone(), *amount, building.stock[hardwood]));
                    }
                }
            }
        }
        while {
            let now = game.simulation.date().unwrap();
            now.month == 11 && now.day == 1 && now.hour < 13
        } {
            let errors = game.simulation.step().unwrap();
            assert!(errors.is_empty(), "{errors:?}");
        }
        assert!(
            game.simulation.state().economy.places.iter().any(|place| {
                place
                    .counters
                    .current
                    .produced
                    .iter()
                    .any(|amount| *amount > 0)
            }),
            "daily production must be recorded after the first payday"
        );
        let rules = game.economy_rules.as_ref().unwrap();
        let hardwood = rules
            .goods
            .iter()
            .position(|good| good.id == "hardwood")
            .unwrap();
        let mut supplied = 0_usize;
        for place in &game.simulation.state().economy.places {
            let own_cutting = place.buildings.iter().any(|building| {
                let definition = rules
                    .buildings
                    .iter()
                    .find(|def| def.id == building.kind)
                    .unwrap();
                building.level_records.iter().any(|record| {
                    !record.paused
                        && definition
                            .methods
                            .get(record.method as usize)
                            .is_some_and(|method| method.id == "woodcutting")
                })
            });
            let market = place
                .last_market_orders
                .as_ref()
                .and_then(|orders| orders.sell_units.get(hardwood))
                .is_some_and(|units| *units > 0);
            let supply = if own_cutting {
                "cutting"
            } else if market {
                "market"
            } else {
                "none"
            };
            supplied += usize::from(own_cutting || market);
            println!("{} supply={}", place.id, supply);
        }
        println!(
            "total supplied={}/{}",
            supplied,
            game.simulation.state().economy.places.len()
        );
        assert!(
            first_day_short.is_empty(),
            "Armagh opening upkeep after the first noon: {first_day_short:?}"
        );
    }

    mod ck622_tests;
    mod ck623_tests;

    #[test]
    fn a_shipped_game_saved_at_11_and_13_on_payday_matches_the_unbroken_game() {
        // The two saves straddle a first-of-month noon, when seasonal production and unpaid work are updated. CK-514: one game, started at 09:00 on the 1st, makes both
        // saves, 11:00 and then 13:00, and each load follows to the same hour as the game that kept going.
        let dir = crate::testing::Dir::new();
        let saves = dir.0.join("saves");
        let mut unbroken = shipped_start_on_payday_morning(&dir.0, None);
        assert!(
            !unbroken.simulation.state().economy.places.is_empty(),
            "the start has populated the economy"
        );
        let mut paydays = Vec::new();
        for hour in [11, 13] {
            while {
                let date = unbroken.simulation.date().unwrap();
                date.day != 1 || date.hour != hour
            } {
                crate::testing::assert_step_succeeds(&mut unbroken.simulation);
            }
            assert_eq!(unbroken.simulation.date().unwrap().day, 1);
            let path = saves.join(format!("payday-{hour}.cksave"));
            let state = unbroken.simulation.state().stretches.clone();
            paydays.push((hour, save_with(&unbroken, &path, state), path));
        }
        // Through three hours past the payday noon: an exchange missed after the 11:00 load, or made twice after the 13:00 load, would differ.
        for _ in 0..3 {
            crate::testing::assert_step_succeeds(&mut unbroken.simulation);
        }
        for (hour, digest, path) in paydays {
            let mut loaded = shipped_start_on_payday_morning(&dir.0, Some(&path));
            assert_eq!(loaded.simulation.digest().unwrap(), digest);
            for _ in 0..(3 + 13 - hour) {
                crate::testing::assert_step_succeeds(&mut loaded.simulation);
            }
            assert_eq!(
                loaded.simulation.digest().unwrap(),
                unbroken.simulation.digest().unwrap(),
                "saved at {hour}:00"
            );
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
        let path = super::super::saves::quicksave_path(&dir.join("saves"));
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

    #[test]
    fn ck490_quickload_replaces_the_cached_storage_and_follows_each_day() {
        let dir = crate::testing::Dir::new();
        let mut unbroken = shipped_start(&dir.0, None);
        let mut old = fork_shipped_opening(&dir.0, &unbroken, shipped_start);
        // Prime the two pass caches before saving and before loading into the running core.
        for _ in 0..48 {
            assert!(unbroken.simulation.step().unwrap().is_empty());
        }
        let save_path = super::super::saves::quicksave_path(&dir.0.join("saves"));
        save_with(
            &unbroken,
            &save_path,
            unbroken.simulation.state().stretches.clone(),
        );
        for _ in 0..24 {
            assert!(old.simulation.step().unwrap().is_empty());
        }
        let handle = old.characters_io.clone();
        let old_path = handle.lock().unwrap().clone().unwrap();
        let mut playing = test_core_running(
            old,
            dir.0.join("saves"),
            Outputs {
                log: Box::new(|_, _| {}),
                publish: Box::new(|_| {}),
                fail: Box::new(|error| panic!("{error}")),
            },
        );
        playing.dispatch(Message::Control(Control::Quickload), Duration::ZERO);
        let restored_path = handle.lock().unwrap().clone().unwrap();
        assert_ne!(old_path, restored_path, "quickload replaces storage");
        for day in 1..=3 {
            for _ in 0..24 {
                assert!(unbroken.simulation.step().unwrap().is_empty());
                playing.step_for_tests();
            }
            assert_eq!(
                ck_sim::Canonical::to_bytes(playing.state()).unwrap(),
                ck_sim::Canonical::to_bytes(unbroken.simulation.state()).unwrap(),
                "state on day {day} after loading"
            );
            for name in ["ARCH", "LOGS"] {
                assert_eq!(
                    fs::read(restored_path.join(name)).unwrap(),
                    fs::read(unbroken.storage.path.join(name)).unwrap(),
                    "{name} on day {day} after loading"
                );
            }
        }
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
        let rules = Rules::load(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/game/economy.toml"),
        )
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
                farm.recipe_state.fleece.clear();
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
        let path = super::super::saves::quicksave_path(&dir.join("engineered"));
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

    #[test]
    // Long run: selected by app.long.
    fn app_long_a_shipped_game_saved_at_a_move_with_founders_loads_both_ways_and_follows_the_unbroken_game()
     {
        let dir = crate::testing::Dir::new();
        let game = GameConfig {
            scenario: Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../assets/scenarios/ireland-768"),
            saves: dir.0.join("saves"),
            events_fixture: None,
        };
        let mut unbroken = engineered_start(&dir.0, (12, 1, 9), None, true);
        // CK-514: started at 09:00 on 1 December with November's decision already made (see `engineered_start`), so the move and its
        // founders come at that noon, under a day from the start. Each farm has an empty herd and a milker ready, so the herding move
        // introduces cattle founders.
        step_to(&mut unbroken, 12, 1, 11);
        let mut checkpoints = vec![load_both_ways(
            &dir.0,
            &game,
            &unbroken,
            "11:00 on 1 December",
            shipped_start_on_december_morning,
        )];
        for _ in 0..2 {
            crate::testing::assert_step_succeeds(&mut unbroken.simulation);
        }
        let methods_now = level_methods(&unbroken);
        assert_ne!(
            methods_now,
            level_methods(&checkpoints[0].started),
            "a level moved at that noon"
        );
        let founders = founder_buildings(&checkpoints[0].started, &unbroken);
        assert!(
            !founders.is_empty(),
            "founders arrived in a level that moved"
        );
        checkpoints.push(load_both_ways(
            &dir.0,
            &game,
            &unbroken,
            "13:00 on 1 December",
            shipped_start_on_december_morning,
        ));
        // Both loads preserve the new method, founders, paydays and switch stamp.
        for loaded in &checkpoints[1..] {
            for (place, index) in &founders {
                let want = unbroken
                    .simulation
                    .state()
                    .economy
                    .places
                    .iter()
                    .find(|p| &p.id == place)
                    .unwrap();
                let original_method = checkpoints[0]
                    .started
                    .simulation
                    .state()
                    .economy
                    .places
                    .iter()
                    .find(|p| &p.id == place)
                    .unwrap()
                    .buildings[*index]
                    .level_records[0]
                    .method;
                for state in [loaded.started.simulation.state(), loaded.playing.state()] {
                    let got = state
                        .economy
                        .places
                        .iter()
                        .find(|p| &p.id == place)
                        .unwrap();
                    assert_eq!(got.buildings[*index], want.buildings[*index], "{place}");
                    assert!(got.buildings[*index].herds.iter().any(|h| *h > 0));
                    assert!(got.buildings[*index].level_records.iter().any(|r| {
                        r.method != original_method && r.last_switch == Some((768, 12))
                    }));
                }
            }
        }
        // Every loaded game, kept and stepped from its checkpoint through 16:00 that day, makes the unbroken game's moves. (The year end,
        // once the second half of this test, is the test below.)
        step_to(&mut unbroken, 12, 1, 16);
        let end = unbroken.simulation.date().unwrap();
        for loaded in &mut checkpoints {
            follow_to(loaded, &unbroken, end);
        }
    }

    /// CK-514: the turn of the year through both load paths, on a shipped game started at 22:00 on 31 December (under a day: 18 steps). The
    /// game keeps a level whose switch stamp is from 768; it is saved on the 31st, and at 11:00 and 13:00 on 1 January (the January payday
    /// and the monthly look), and each save is loaded by a start from it and by a load during play, then followed three hours past the
    /// payday noon. This is the year-end half of the founders test that CK-514 first dropped.
    #[test]
    // Long run: selected by app.long.
    fn app_long_a_shipped_game_saved_across_the_year_end_loads_both_ways_and_follows_the_unbroken_game()
     {
        let dir = crate::testing::Dir::new();
        let game = GameConfig {
            scenario: Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../assets/scenarios/ireland-768"),
            saves: dir.0.join("saves"),
            events_fixture: None,
        };
        let mut unbroken = engineered_start(&dir.0, (12, 31, 22), Some((768, 12)), false);
        assert!(
            level_methods(&unbroken)
                .iter()
                .any(|level| level.4.is_some_and(|(year, _)| year == 768)),
            "a level holds a switch stamp from 768"
        );
        let mut checkpoints = vec![load_both_ways(
            &dir.0,
            &game,
            &unbroken,
            "22:00 on 31 December",
            shipped_start_on_new_years_eve,
        )];
        step_to(&mut unbroken, 1, 1, 11);
        checkpoints.push(load_both_ways(
            &dir.0,
            &game,
            &unbroken,
            "11:00 on 1 January",
            shipped_start_on_new_years_eve,
        ));
        for _ in 0..2 {
            crate::testing::assert_step_succeeds(&mut unbroken.simulation);
        }
        checkpoints.push(load_both_ways(
            &dir.0,
            &game,
            &unbroken,
            "13:00 on 1 January",
            shipped_start_on_new_years_eve,
        ));
        step_to(&mut unbroken, 1, 1, 16);
        let end = unbroken.simulation.date().unwrap();
        for loaded in &mut checkpoints {
            follow_to(loaded, &unbroken, end);
        }
    }

    /// Each stamp is refused on both load paths (CK-514: one new game and one running game serve every stamp, since each start is the slow
    /// part): a start from a save carrying it names the building and the level, and a load during play refuses it and leaves the running
    /// game, its storage and its readers as they were.
    fn reject_switch_stamps_on_both_load_paths(stamps: &[(u16, u8)]) {
        let dir = crate::testing::Dir::new();
        let game = GameConfig {
            scenario: Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../assets/scenarios/ireland-768"),
            saves: dir.0.join("saves"),
            events_fixture: None,
        };
        let new_game = || shipped_start(&dir.0, None);
        let source = new_game();
        let path = super::super::saves::quicksave_path(&game.saves);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let running = new_game();
        let handle = Arc::clone(running.storage.handle.as_ref().unwrap());
        let archive = Arc::clone(running.storage.cell.as_ref().unwrap());
        let logs = Arc::clone(running.storage.log_cell.as_ref().unwrap());
        let before_path = handle.lock().unwrap().clone();
        let before_archive = archive.lock().unwrap().clone().unwrap();
        let before_logs = logs.lock().unwrap().clone().unwrap();
        let records = Arc::new(Mutex::new(Vec::new()));
        let output = Arc::clone(&records);
        let mut core = test_core(
            running,
            game.saves.clone(),
            Outputs {
                log: Box::new(move |_, line| output.lock().unwrap().push(line)),
                publish: Box::new(|_| {}),
                fail: Box::new(|e| panic!("{e}")),
            },
        );
        for &stamp in stamps {
            let mut save = source.simulation.save(source.identity.meta(42));
            let farm = target(&mut save);
            farm.level_records[0].last_switch = Some(stamp);
            let mut archive_file = fs::File::open(source.storage.path.join("ARCH")).unwrap();
            let mut logs_file = fs::File::open(source.storage.path.join("LOGS")).unwrap();
            let lengths = (
                archive_file.metadata().unwrap().len(),
                logs_file.metadata().unwrap().len(),
            );
            let mut file = fs::File::create(&path).unwrap();
            save.write_with_sections(
                &mut file,
                &mut [
                    (*b"ARCH", lengths.0, &mut archive_file),
                    (*b"LOGS", lengths.1, &mut logs_file),
                ],
            )
            .unwrap();
            // A start from the save names the building and the level.
            let message = prepare(
                &Request {
                    game: &game,
                    vms: &[],
                    load: Some(&path),
                    seed: None,
                },
                || Ok(42),
                &mut |_, _| {},
            )
            .err()
            .expect("a start from the save refuses it");
            assert!(
                message.contains("building farm")
                    && message.contains("level 0")
                    && message.contains(&stamp.0.to_string()),
                "{message}"
            );
            // A load during play refuses it too, and the running game, its storage and its readers are as they were.
            let before = core.digest();
            records.lock().unwrap().clear();
            core.dispatch(Message::Control(Control::Quickload), Duration::ZERO);
            assert!(
                records
                    .lock()
                    .unwrap()
                    .iter()
                    .any(|line| line.contains("building farm") && line.contains("level 0")),
                "{stamp:?}: {:?}",
                records.lock().unwrap()
            );
            assert_eq!(core.digest(), before, "the running game is as it was");
            assert_eq!(*handle.lock().unwrap(), before_path);
            assert!(Arc::ptr_eq(
                archive.lock().unwrap().as_ref().unwrap(),
                &before_archive
            ));
            assert!(Arc::ptr_eq(
                logs.lock().unwrap().as_ref().unwrap(),
                &before_logs
            ));
        }
    }

    #[test]
    fn both_load_paths_accept_current_and_previous_december_switch_stamps() {
        let dir = crate::testing::Dir::new();
        let game = GameConfig {
            scenario: Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../assets/scenarios/ireland-768"),
            saves: dir.0.join("saves"),
            events_fixture: None,
        };
        let source = shipped_start(&dir.0, None);
        let running = shipped_start(&dir.0, None);
        let mut core = test_core(
            running,
            game.saves.clone(),
            Outputs {
                log: Box::new(|_, _| {}),
                publish: Box::new(|_| {}),
                fail: Box::new(|e| panic!("{e}")),
            },
        );
        // Each stamp is loaded from a save made from the same unmodified world.
        for (date, stamp) in [
            (
                Date {
                    year: 768,
                    month: 10,
                    day: 9,
                    hour: 0,
                },
                (768, 10),
            ),
            (
                Date {
                    year: 769,
                    month: 1,
                    day: 1,
                    hour: 0,
                },
                (768, 12),
            ),
        ] {
            let mut save = source.simulation.save(source.identity.meta(42));
            save.time = GameTime::from_date(date).unwrap();
            // Switch-stamp fixtures construct an otherwise fresh world at the test clock.
            save.state.economy.supper = ck_economy::SupperState::default();
            ck_economy::initialize_supper(
                source.economy_rules.as_deref().unwrap(),
                &mut save.state.economy,
                save.time.hours(),
            )
            .unwrap();
            target(&mut save).level_records[0].last_switch = Some(stamp);
            let path = super::super::saves::quicksave_path(&game.saves);
            write_save(&source, &save, &path);
            let started = shipped_start(&dir.0, Some(&path));
            assert!(
                level_methods(&started)
                    .iter()
                    .any(|level| level.4 == Some(stamp))
            );
            core.dispatch(Message::Control(Control::Quickload), Duration::ZERO);
            assert!(
                core.state()
                    .economy
                    .places
                    .iter()
                    .flat_map(|p| &p.buildings)
                    .flat_map(|b| &b.level_records)
                    .any(|record| record.last_switch == Some(stamp))
            );
        }
    }

    #[test]
    fn both_load_paths_refuse_invalid_and_future_switch_months() {
        reject_switch_stamps_on_both_load_paths(&[(768, 12), (768, 0), (768, 13), (769, 1)]);
    }

    #[test]
    #[ignore = "the full shipped-year witness runs only in the methods.year group, and only when the owner asks for it"]
    fn shipped_yearly_monthly_looks_report_passing_moves() {
        let dir = crate::testing::Dir::new();
        let mut game = shipped_start(&dir.0, None);
        let land = game.view_wiring().land_by_place;
        let rules = Rules::load(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/game/economy.toml"),
        )
        .unwrap();
        for _ in 0..12 {
            while {
                let date = game.simulation.date().unwrap();
                date.day != 1 || date.hour != 11
            } {
                game.simulation.step().unwrap();
            }
            let prices: Vec<_> = game
                .simulation
                .state()
                .economy
                .places
                .iter()
                .map(|p| p.prices_milli.clone())
                .collect();
            game.simulation.step().unwrap();
            game.simulation.step().unwrap();
            let date = game.simulation.date().unwrap();
            let mut passing = BTreeMap::<(String, String), usize>::new();
            for (place_index, place) in game.simulation.state().economy.places.iter().enumerate() {
                for (index, building) in place.buildings.iter().enumerate() {
                    let def = rules
                        .buildings
                        .iter()
                        .find(|d| d.id == building.kind)
                        .unwrap();
                    if def.methods.len() < 2 {
                        continue;
                    }
                    let result = ck_economy::switching::look(
                        &rules,
                        place,
                        &land[&place.id],
                        index,
                        date.month,
                        &prices[place_index],
                        &BTreeMap::new(),
                    )
                    .unwrap();
                    for item in result.moves.iter().filter(|item| {
                        !item.surplus.negative
                            && item.surplus.magnitude.numerator
                                != ck_economy::bigint::Big::default()
                    }) {
                        let record = building
                            .level_records
                            .iter()
                            .find(|r| r.number == item.level)
                            .unwrap();
                        *passing
                            .entry((
                                def.methods[record.method as usize].id.clone(),
                                def.methods[item.method].id.clone(),
                            ))
                            .or_default() += 1;
                    }
                }
            }
            println!("{}-{:02}: {passing:?}", date.year, date.month);
            while game.simulation.date().unwrap().day == 1 {
                game.simulation.step().unwrap();
            }
        }
    }

    #[test]
    fn shipped_network_initializes_every_stretch_and_exactly_the_five_roads() {
        let prepared = shipped_opening();
        let network = prepared.scenario.network.as_ref().unwrap();
        let states = &prepared.state.stretches;
        assert_eq!(states.len(), network.stretches.len());
        let crossing_stretches: Vec<_> = network
            .stretches
            .iter()
            .filter(|s| s.crossings.is_some())
            .collect();
        assert_eq!(crossing_stretches.len(), 45);
        assert_eq!(
            crossing_stretches.iter().filter(|s| s.is_land()).count(),
            43
        );
        assert_eq!(
            crossing_stretches
                .iter()
                .map(|s| s.crossings.as_ref().unwrap().len())
                .sum::<usize>(),
            47
        );
        let roads: std::collections::BTreeSet<_> = network
            .roads
            .iter()
            .flat_map(|road| &road.links)
            .flat_map(|id| {
                network
                    .links
                    .iter()
                    .find(|link| &link.id == id)
                    .unwrap()
                    .stretches
                    .iter()
                    .map(|(id, _)| *id)
            })
            .collect();
        assert_eq!(network.roads.len(), 5);
        for stretch in &network.stretches {
            let state = &states[&stretch.id];
            assert_eq!(
                state.category,
                u8::from(stretch.category == ck_map::LandCategory::Road)
            );
            assert_eq!(state.level, stretch.level);
            assert_eq!(state.condition, 1000);
            assert_eq!(state.category == 1, roads.contains(&stretch.id));
            if roads.contains(&stretch.id) {
                assert_eq!(state.level, 1);
            }
        }
    }
}

/// CK-409: a small game of one place, five years of its daily system with levels that switch, saved at named points and loaded
/// both ways, each loaded game stepped in lockstep with the unbroken one.
#[cfg(test)]
mod switch_replay_tests {
    use super::*;
    use ck_economy::{
        ScenarioEconomy, StartDefaults, StartLocation, StartOverride, starting_state,
    };
    use ck_sim::GameTime;
    use std::{fs, time::Duration};

    use crate::game::{controls::Control, core::Message, tests::identity};

    fn rules() -> Rules {
        Rules::load(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/game/economy.toml"))
            .unwrap()
    }

    fn land() -> ck_economy::LandCounts {
        ck_economy::LandCounts {
            land_cells: BTreeMap::from([
                ("pasture".to_owned(), 40),
                ("forest".to_owned(), 12),
                ("bog".to_owned(), 6),
            ]),
            fertility_pm: BTreeMap::from([("pasture".to_owned(), 24_000)]),
            fertile_cells: 40,
            fertile_cells_by_terrain: BTreeMap::from([("pasture".to_owned(), 40)]),
            sea: 1,
            ..Default::default()
        }
    }

    /// One fort of 400 peasants and 20 monks, with a farm of fourteen levels and monastery of four, every level at sea and no animals:
    /// the place wants oats, so the farm can switch after its winter look while the monastery retains its authored methods.
    #[expect(
        clippy::too_many_lines,
        reason = "The authored fort is one literal of the scenario's data."
    )]
    fn fort(rules: &Rules) -> ck_economy::EconomyState {
        let data = ScenarioEconomy {
            building_forms: BTreeMap::new(),
            stone_built: Vec::new(),
            horses_always: Vec::new(),
            defaults: BTreeMap::from([(
                "ringfort".to_owned(),
                BTreeMap::from([(
                    "1".to_owned(),
                    StartDefaults {
                        peasants: 400,
                        clergy: 20,
                        labourers: 0,
                        farm_levels: 14,
                        monastery_levels: 4,
                        storehouse_levels: 1,
                        wright_levels: 0,
                    },
                )]),
            )]),
            places: BTreeMap::from([(
                "fort".to_owned(),
                StartOverride {
                    culture: Some("ulaid".to_owned()),
                    religion: Some("christianity".to_owned()),
                    clergy_culture: Some("ulaid".to_owned()),
                    clergy_religion: Some("christianity".to_owned()),
                    ..StartOverride::default()
                },
            )]),
            nobles: BTreeMap::new(),
            opening_contracts: Vec::new(),
        };
        let (mut state, _) = starting_state(
            rules,
            &data,
            &[StartLocation {
                id: "fort".to_owned(),
                kind: "ringfort".to_owned(),
                size: 1,
                latitude_e4: 530_000,
                land: land(),
            }],
            1,
        )
        .unwrap();
        for building in state.places[0].buildings.iter_mut().filter(|b| {
            ["farm", "monastery"].contains(&b.kind.as_str()) && !b.level_records.is_empty()
        }) {
            let definition = rules
                .buildings
                .iter()
                .find(|b| b.id == building.kind)
                .unwrap();
            for record in &mut building.level_records {
                record.method = 1;
                record.ground = None;
                record.paydays = ck_economy::MATURE_PAYDAYS;
                record.unpaid_work.clear();
            }
            building.method_levels = vec![0; definition.methods.len()];
            building.method_levels[1] = building.levels;
            building.units = building.levels * definition.methods[1].size_units;
            building.herds.fill(0);
            building.recipe_state.fleece.clear();
            (building.method_suitability, building.herd_grazing_sums) =
                ck_economy::derive_level_sums(rules, definition, &building.level_records).unwrap();
        }
        let place = &mut state.places[0];
        for index in 0..place.buildings.len() {
            if !["farm", "monastery"].contains(&place.buildings[index].kind.as_str()) {
                continue;
            }
            for pop in 0..place.pops.len() {
                let workers =
                    if place.buildings[index].kind == "farm" && place.pops[pop].kind == "peasant" {
                        place.pops[pop].workers.min(6)
                    } else {
                        0
                    };
                let employment = ck_economy::Employment {
                    sex_jobs: if workers == 0 {
                        BTreeMap::new()
                    } else {
                        BTreeMap::from([(
                            "peasant_labour".into(),
                            ck_economy::SexCounts {
                                men: workers,
                                women: 0,
                            },
                        )])
                    },
                    jobs: if workers == 0 {
                        BTreeMap::new()
                    } else {
                        BTreeMap::from([("peasant_labour".into(), workers)])
                    },
                    workers,
                    labour: BTreeMap::new(),
                };
                place.buildings[index].employment[pop] = employment.clone();
                place.pops[pop].employment[index] = employment;
            }
        }
        state
    }

    fn initialized_fort(rules: &Rules, start: GameTime) -> ck_economy::EconomyState {
        let mut state = fort(rules);
        initialize_fort(rules, &mut state, start);
        state
    }

    fn initialize_fort(rules: &Rules, state: &mut ck_economy::EconomyState, start: GameTime) {
        let characters = ck_characters::CharacterStore::default();
        initialize_character_cells(rules, state, &characters, start, &mut |_, _| {}).unwrap();
        seed_disease_with_ports(rules, &BTreeMap::new(), state, &characters, 42, start).unwrap();
        ck_economy::place_hour::opening(rules, state, start.date().unwrap().hour).unwrap();
        ck_economy::initialize_supper(rules, state, start.hours()).unwrap();
    }

    /// The scheduler the running game builds, for this one place.
    fn scheduler_source(rules: &Arc<Rules>) -> Arc<dyn Fn() -> Scheduler<GameState> + Send + Sync> {
        let rules = Arc::clone(rules);
        let land = BTreeMap::from([("fort".to_owned(), land())]);
        let quality = BTreeMap::from([(
            "fort".to_owned(),
            ck_economy::FarmlandQuality::of(&land["fort"]).unwrap(),
        )]);
        let shelter = BTreeMap::from([(
            "fort".to_owned(),
            ck_economy::natural_shelter(&rules, &land["fort"]).unwrap(),
        )]);
        let names = BTreeMap::from([("fort".to_owned(), "Fort".to_owned())]);
        Arc::new(move || {
            gameplay_scheduler_with_rules(
                None,
                Some(Arc::clone(&rules)),
                quality.clone(),
                land.clone(),
                shelter.clone(),
                BTreeMap::new(),
                BTreeMap::new(),
                BTreeMap::new(),
                names.clone(),
                None,
                None,
                None,
                None,
                &None,
            )
        })
    }

    fn new_game(
        rules: &Arc<Rules>,
        make: &Arc<dyn Fn() -> Scheduler<GameState> + Send + Sync>,
    ) -> Simulation<GameState, GameCommand> {
        let start = GameTime::from_date(Date {
            year: 768,
            month: 1,
            day: 2,
            hour: 0,
        })
        .unwrap();
        Simulation::new(
            start,
            42,
            GameState {
                economy: initialized_fort(rules, start),
                characters: ck_characters::CharacterStore::default(),
                stretches: BTreeMap::new(),
                lows: crate::game::lows::Lows::default(),
            },
            make(),
            apply,
        )
    }

    /// The load checks of both load paths, on a state and the date of its tick.
    fn level_checks(rules: &Rules, state: &GameState, date: Date) -> Result<(), String> {
        ck_economy::validate_level_records(rules, &state.economy)?;
        ck_economy::validate_switch_years(&state.economy, date.year, date.month)
    }

    /// A start from the saved bytes: the checks of a start, then the simulation.
    fn started(
        rules: &Arc<Rules>,
        make: &Arc<dyn Fn() -> Scheduler<GameState> + Send + Sync>,
        bytes: &[u8],
    ) -> Simulation<GameState, GameCommand> {
        let identity = identity("aa");
        let save = Save::<GameState>::from_bytes(bytes, &identity.expected()).unwrap();
        let date = save.time.date().unwrap();
        level_checks(rules, &save.state, date).unwrap();
        Simulation::from_save(save, make(), apply).unwrap()
    }

    /// A load during play of the saved bytes, into a core that runs the game's own systems.
    fn playing(
        rules: &Arc<Rules>,
        make: &Arc<dyn Fn() -> Scheduler<GameState> + Send + Sync>,
        bytes: &[u8],
    ) -> Core<GameState, GameCommand> {
        let dir = crate::testing::Dir::new();
        let saves = dir.0.join("saves");
        let path = super::super::saves::quicksave_path(&saves);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, bytes).unwrap();
        let (for_scheduler, for_checks) = (Arc::clone(make), Arc::clone(rules));
        let mut core = Core::new_with_views_and_layers(
            new_game(rules, make),
            identity("aa"),
            saves,
            Rebuild {
                scheduler: Box::new(move || for_scheduler()),
                reset: Box::new(|_| {}),
                apply,
            },
            Outputs {
                log: Box::new(|_, _| {}),
                publish: Box::new(|_| {}),
                fail: Box::new(|e| panic!("{e}")),
            },
            None,
            ck_sim::MapLayers::default(),
        )
        .with_state_validation(move |state: &mut GameState, date| {
            level_checks(&for_checks, state, date)
        });
        core.dispatch(Message::Control(Control::Quickload), Duration::ZERO);
        // The temporary directory outlives the load: the core has read the file.
        drop(dir);
        core
    }

    struct Branch {
        label: String,
        started: Simulation<GameState, GameCommand>,
        playing: Core<GameState, GameCommand>,
    }

    type MethodSnapshot = (usize, u32, u32, Option<(u16, u8)>);

    fn methods(state: &GameState) -> Vec<MethodSnapshot> {
        let mut all = Vec::new();
        for (index, building) in state.economy.places[0].buildings.iter().enumerate() {
            for record in &building.level_records {
                all.push((index, record.number, record.method, record.last_switch));
            }
        }
        all
    }

    #[test]
    #[ignore = "year-scale: steps five years of a ringfort fixture; it runs only in the methods.year group, and only when the owner asks for it"]
    #[expect(
        clippy::too_many_lines,
        reason = "One replay is saved at each named point, loaded both ways and compared tick by tick."
    )]
    fn app_long_five_years_of_switching_saved_at_the_named_points_follow_the_unbroken_game_by_both_load_paths()
     {
        let rules = Arc::new(rules());
        let make = scheduler_source(&rules);
        let mut unbroken = new_game(&rules, &make);
        let save = |game: &Simulation<GameState, GameCommand>| {
            game.save(identity("aa").meta(42)).to_bytes().unwrap()
        };
        let end = GameTime::from_date(Date {
            year: 773,
            month: 1,
            day: 2,
            hour: 13,
        })
        .unwrap();
        let mut branches: Vec<Branch> = Vec::new();
        let mut candidate: Option<Vec<u8>> = None;
        let mut found = false;
        let mut year_end_done = [false; 3];
        let mut moves: Vec<(Date, usize, u32, u32, u32)> = Vec::new();
        let mut snapshot = methods(unbroken.state());
        while unbroken.time() < end {
            let now = unbroken.date().unwrap();
            // The named points. Before the first move has been found, each 1st at 11:00 is kept in case that noon moves a level.
            if !found && now.day == 1 && now.hour == 11 {
                candidate = Some(save(&unbroken));
            }
            let errors = unbroken.step().unwrap();
            assert!(errors.is_empty(), "{errors:?}");
            let after = unbroken.date().unwrap();
            // Every loaded game taken so far steps with the unbroken one, and holds its state after every tick.
            for branch in &mut branches {
                let errors = branch.started.step().unwrap();
                assert!(errors.is_empty(), "{errors:?}");
                branch.playing.step_for_tests();
                let digest = unbroken.digest().unwrap();
                assert_eq!(
                    branch.started.digest().unwrap(),
                    digest,
                    "{}: a start from the save, at {after:?}",
                    branch.label
                );
                assert_eq!(
                    branch.playing.digest(),
                    digest,
                    "{}: a load during play, at {after:?}",
                    branch.label
                );
            }
            let current = methods(unbroken.state());
            if after.hour == 13 && after.day == 1 {
                for (was, is) in snapshot.iter().zip(&current) {
                    if was.2 != is.2 {
                        moves.push((after, is.0, is.1, was.2, is.2));
                    }
                }
                snapshot.clone_from(&current);
            }
            let take = |label: &str, bytes: Vec<u8>, branches: &mut Vec<Branch>| {
                branches.push(Branch {
                    label: label.to_owned(),
                    started: started(&rules, &make, &bytes),
                    playing: playing(&rules, &make, &bytes),
                });
            };
            if !found && after.day == 1 && after.hour == 13 && !moves.is_empty() {
                found = true;
                // The 11:00 save is stepped through the noon that moved the level, and holds the unbroken game's state after it.
                let at_eleven = candidate.take().unwrap();
                take(
                    "11:00 on the first 1st with a move",
                    at_eleven,
                    &mut branches,
                );
                let branch = branches.last_mut().unwrap();
                for _ in 0..2 {
                    branch.started.step().unwrap();
                    branch.playing.step_for_tests();
                }
                assert_eq!(branch.started.digest().unwrap(), unbroken.digest().unwrap());
                assert_eq!(branch.playing.digest(), unbroken.digest().unwrap());
                take(
                    "13:00 on the first 1st with a move",
                    save(&unbroken),
                    &mut branches,
                );
            }
            if found {
                let years_end = (after.month, after.day, after.hour) == (12, 31, 13);
                let jan_eleven = (after.month, after.day, after.hour) == (1, 1, 11);
                let jan_thirteen = (after.month, after.day, after.hour) == (1, 1, 13);
                if years_end && !year_end_done[0] {
                    year_end_done[0] = true;
                    assert!(
                        current
                            .iter()
                            .any(|level| level.3.is_some_and(|(year, _)| year == after.year)),
                        "a level retains a switch stamp from this year"
                    );
                    take("31 December", save(&unbroken), &mut branches);
                } else if jan_eleven && year_end_done[0] && !year_end_done[1] {
                    year_end_done[1] = true;
                    take("11:00 on 1 January", save(&unbroken), &mut branches);
                } else if jan_thirteen && year_end_done[1] && !year_end_done[2] {
                    year_end_done[2] = true;
                    take("13:00 on 1 January", save(&unbroken), &mut branches);
                }
            }
        }
        // The branches took their saves at the named points, each one on a different tick: no branch is the unbroken game.
        let labels: Vec<_> = branches.iter().map(|b| b.label.as_str()).collect();
        assert_eq!(
            labels,
            [
                "11:00 on the first 1st with a move",
                "13:00 on the first 1st with a move",
                "31 December",
                "11:00 on 1 January",
                "13:00 on 1 January"
            ]
        );
        // The replay moved levels in more than one year.
        assert!(moves.len() >= 5, "{moves:?}");
        let years: std::collections::BTreeSet<_> = moves.iter().map(|m| m.0.year).collect();
        assert!(years.len() >= 2, "{years:?}");
        // Monasteries do not look until the church system exists; only the farm moves.
        let buildings: std::collections::BTreeSet<_> = moves.iter().map(|m| m.1).collect();
        let place = &unbroken.state().economy.places[0];
        let farm = place
            .buildings
            .iter()
            .position(|building| building.kind == "farm")
            .unwrap();
        let monastery = place
            .buildings
            .iter()
            .find(|building| building.kind == "monastery")
            .unwrap();
        assert_eq!(
            buildings,
            std::collections::BTreeSet::from([farm]),
            "{moves:?}"
        );
        assert!(
            monastery
                .level_records
                .iter()
                .all(|record| record.method == 1)
        );
        // Each loaded game holds the unbroken game's levels (method and lock) at the end, as the compare each tick implies.
        for branch in &branches {
            assert_eq!(methods(branch.started.state()), methods(unbroken.state()));
            assert_eq!(methods(branch.playing.state()), methods(unbroken.state()));
        }
        // No level moved twice in a calendar month.
        let mut seen = std::collections::BTreeSet::new();
        for (date, building, level, _, _) in &moves {
            assert!(seen.insert((date.year, date.month, *building, *level)));
        }
    }

    /// CK-431: a simple barge ordered by the peasants at 08:00 on 31 January, built by their own three hands in the twelve hours to 20:00,
    /// across the day's noon and then the payday of 1 February: saved before the noon, after it and the next morning, and each loaded
    /// both ways in lockstep with the unbroken game.
    #[test]
    #[expect(
        clippy::too_many_lines,
        reason = "One replay is saved at three named points, each loaded both ways and compared tick by tick."
    )]
    fn a_build_under_way_saved_and_loaded_follows_the_unbroken_game_through_noon_and_payday() {
        let rules = Arc::new(rules());
        let make = scheduler_source(&rules);
        let start = Date {
            year: 768,
            month: 1,
            day: 31,
            hour: 8,
        };
        let start_hour = GameTime::from_date(start).unwrap();
        let mut economy = fort(&rules);
        // This witness counts lost paid person-days, so its available
        // peasants hold jobs before the three build hands are chosen.
        economy.places[0].pops[0].workers = economy.places[0].pops[0]
            .employment
            .iter()
            .map(|employment| employment.workers)
            .sum();
        initialize_fort(&rules, &mut economy, start_hour);
        // Keep every available worker in the shared farm pool so the build's three hands
        // carry paid absences instead of being drawn from the unemployed.
        let place = &mut economy.places[0];
        let farm = place
            .buildings
            .iter()
            .position(|building| building.kind == "farm")
            .unwrap();
        assert_eq!(place.pops[0].workers, 8);
        let employment = ck_economy::Employment {
            sex_jobs: BTreeMap::from([(
                "peasant_labour".into(),
                ck_economy::SexCounts { men: 4, women: 4 },
            )]),
            jobs: BTreeMap::from([("peasant_labour".into(), 8)]),
            workers: 8,
            labour: BTreeMap::new(),
        };
        place.buildings[farm].employment[0] = employment.clone();
        place.pops[0].employment[farm] = employment;
        let good = |id: &str| rules.goods.iter().position(|g| g.id == id).unwrap();
        assert_eq!(economy.places[0].pops[0].kind, "peasant");
        economy.places[0].pops[0].stock[good("hardwood")] += 8;
        economy.places[0].pops[0].stock[good("hides")] += 1;
        economy
            .order_build(&rules, 0, 0, "simple_barge", start_hour.hours())
            .unwrap();
        assert_eq!(economy.places[0].trade.jobs[0].need_goods[good("hides")], 1);
        let mut unbroken = Simulation::new(
            start_hour,
            42,
            GameState {
                economy,
                characters: ck_characters::CharacterStore::default(),
                stretches: BTreeMap::new(),
                lows: crate::game::lows::Lows::default(),
            },
            make(),
            apply,
        );
        let save = |game: &Simulation<GameState, GameCommand>| {
            game.save(identity("aa").meta(42)).to_bytes().unwrap()
        };
        let end = GameTime::from_date(Date {
            year: 768,
            month: 2,
            day: 2,
            hour: 0,
        })
        .unwrap();
        let mut branches: Vec<Branch> = Vec::new();
        let (mut saw_hands, mut saw_away, mut saw_vehicle) = (false, false, false);
        while unbroken.time() < end {
            let now = unbroken.date().unwrap();
            let named = match (now.month, now.day, now.hour) {
                (1, 31, 11) => Some("11:00, before the noon"),
                (1, 31, 13) => Some("13:00, after the noon"),
                (2, 1, 9) => Some("09:00 the next morning, the build done"),
                _ => None,
            };
            if let Some(label) = named {
                let bytes = save(&unbroken);
                branches.push(Branch {
                    label: label.to_owned(),
                    started: started(&rules, &make, &bytes),
                    playing: playing(&rules, &make, &bytes),
                });
            }
            let errors = unbroken.step().unwrap();
            assert!(errors.is_empty(), "{errors:?}");
            let after = unbroken.date().unwrap();
            for branch in &mut branches {
                let errors = branch.started.step().unwrap();
                assert!(errors.is_empty(), "{errors:?}");
                branch.playing.step_for_tests();
                let digest = unbroken.digest().unwrap();
                assert_eq!(
                    branch.started.digest().unwrap(),
                    digest,
                    "{}: a start from the save, at {after:?}",
                    branch.label
                );
                assert_eq!(
                    branch.playing.digest(),
                    digest,
                    "{}: a load during play, at {after:?}",
                    branch.label
                );
            }
            let trade = &unbroken.state().economy.places[0].trade;
            saw_hands |= trade.jobs.iter().any(|job| job.hands.is_some());
            saw_away |= trade.days_away.values().sum::<u64>() == 3;
            saw_vehicle |= !trade.vehicles.is_empty();
        }
        assert!(saw_hands, "the build started");
        assert!(
            saw_away,
            "the noon counted a day away for each of its three hands"
        );
        assert!(saw_vehicle, "and it ended in a vehicle for the peasants");
        let trade = &unbroken.state().economy.places[0].trade;
        assert!(
            trade.days_away.is_empty(),
            "the payday counted the days and cleared them"
        );
        assert_eq!(trade.vehicles.len(), 1);
        assert_eq!(branches.len(), 3);
        for branch in &branches {
            assert_eq!(
                branch.started.state().economy.places[0].trade,
                *trade,
                "{}",
                branch.label
            );
        }
    }

    /// CK-432 (trade spec 11b.9 rule 35): an expedition of the peasants' ox-cart leaves at 08:00 on 31 January with its goods, is away at that
    /// noon, waits at its destination, trades at the noon of the payday of 1 February, starts back and comes home. It is saved before the
    /// first noon, after it, at the destination and after the trade, and each save is loaded both ways in lockstep with the unbroken game,
    /// through the next noon and the payday.
    #[test]
    #[expect(
        clippy::too_many_lines,
        reason = "One replay is saved at named points, each loaded both ways and compared tick by tick."
    )]
    fn an_expedition_under_way_saved_and_loaded_follows_the_unbroken_game_through_noon_and_payday()
    {
        let rules = Arc::new(rules());
        let make = scheduler_source(&rules);
        let start = Date {
            year: 768,
            month: 1,
            day: 31,
            hour: 8,
        };
        let start_hour = GameTime::from_date(start).unwrap();
        let mut economy = initialized_fort(&rules, start_hour);
        let good = |id: &str| rules.goods.iter().position(|g| g.id == id).unwrap();
        // A second place for the trip to go to, of the same make, and an ox-cart of the peasants' own.
        let mut destination = economy.places[0].clone();
        destination.id = "elsewhere".to_owned();
        destination.trade = ck_economy::PlaceTrade::default();
        for pop in &mut destination.pops {
            let fresh = ck_sim::pop_id(economy.next_pop_serial);
            economy.next_pop_serial += 1;
            let credit = economy
                .contracts
                .credit
                .get(&pop.id)
                .copied()
                .unwrap_or_else(|| ck_economy::contracts::Credit::new(500).unwrap());
            pop.id = fresh;
            economy.contracts.credit.insert(fresh, credit);
        }
        economy.places.push(destination);
        economy.trade.vehicles = 1;
        economy.places[0].trade.vehicles.push(ck_economy::Vehicle {
            number: 1,
            kind: u32::try_from(
                rules
                    .vehicles
                    .iter()
                    .position(|v| v.id == "ox_cart")
                    .unwrap(),
            )
            .unwrap(),
            pop: 0,
            free: true,
            materials: None,
        });
        economy.places[0].pops[0].stock[good("oats")] += 20;
        economy.places[0].pops[0].stock[good("barley")] += 10;
        let leg = |hours: u128| ck_economy::Leg {
            tide: None,
            mode: ck_economy::Mode::Land,
            terms: Vec::new(),
            fixed: ck_economy::Hours::new(hours.into(), 1u8.into()),
            delays: ck_economy::Delays::Along,
            key: [0; 4],
            along: Vec::new(),
            path: Vec::new(),
        };
        let goods = rules.goods.len();
        let mut plan = ck_economy::Plan {
            market_days: 1,
            back_load: None,
            planning_food: ck_economy::food_expedition::FoodRoster::default(),
            planned_food_kcal: 0,
            destination: 1,
            out: vec![leg(20)],
            back: vec![leg(5)],
            vehicles: vec![1],
            people: vec![(0, 2)],
            cargo: vec![0; goods],
            wanted: vec![0; goods],
            supplies: vec![0; goods],
            arrival: None,
        };
        plan.cargo[good("barley")] = 10;
        plan.supplies[good("oats")] = 8;
        economy
            .order_trade(&rules, 0, 0, plan, start_hour.hours())
            .unwrap();
        let gathering = crate::game::trade_panel::build(&economy, &rules, start_hour.hours());
        let pop = gathering
            .iter()
            .find(|p| p.place == economy.places[0].id && p.pop == 0)
            .unwrap();
        assert!(
            pop.jobs
                .iter()
                .any(|job| job.label == "trip to elsewhere" && job.state == "gathering")
        );
        assert_eq!(pop.vehicles.len(), 1);
        let mut building = economy.clone();
        building.places[0].pops[0].stock[good("hardwood")] = 0;
        building
            .order_build(&rules, 0, 0, "hand_cart", start_hour.hours())
            .unwrap();
        let views = crate::game::trade_panel::build(&building, &rules, start_hour.hours());
        let pop = views
            .iter()
            .find(|p| p.place == building.places[0].id && p.pop == 0)
            .unwrap();
        assert!(pop.jobs.iter().any(|job| job.label == "building hand_cart"
            && job.state == "gathering"
            && !job.lacks.is_empty()));
        let mut unbroken = Simulation::new(
            start_hour,
            42,
            GameState {
                economy,
                characters: ck_characters::CharacterStore::default(),
                stretches: BTreeMap::new(),
                lows: crate::game::lows::Lows::default(),
            },
            make(),
            apply,
        );
        let save = |game: &Simulation<GameState, GameCommand>| {
            let mut meta = identity("aa").meta(42);
            meta.layers.expeditions = true;
            game.save(meta).to_bytes().unwrap()
        };
        let end = GameTime::from_date(Date {
            year: 768,
            month: 2,
            day: 2,
            hour: 0,
        })
        .unwrap();
        let mut branches: Vec<Branch> = Vec::new();
        let (mut saw_out, mut saw_waiting, mut saw_home) = (false, false, false);
        while unbroken.time() < end {
            let now = unbroken.date().unwrap();
            let named = match (now.month, now.day, now.hour) {
                (1, 31, 11) => Some("11:00 on the 31st, before the first noon"),
                (1, 31, 13) => Some("13:00 on the 31st, after the first noon"),
                (2, 1, 9) => Some("09:00 on the 1st, waiting at the destination"),
                (2, 1, 13) => Some("13:00 on the 1st, after the trade and the payday"),
                _ => None,
            };
            if let Some(label) = named {
                let bytes = save(&unbroken);
                branches.push(Branch {
                    label: label.to_owned(),
                    started: started(&rules, &make, &bytes),
                    playing: playing(&rules, &make, &bytes),
                });
            }
            let errors = unbroken.step().unwrap();
            assert!(errors.is_empty(), "{errors:?}");
            let after = unbroken.date().unwrap();
            for branch in &mut branches {
                let errors = branch.started.step().unwrap();
                assert!(errors.is_empty(), "{errors:?}");
                branch.playing.step_for_tests();
                assert!(
                    branch.playing.snapshot().layers.expeditions,
                    "{}",
                    branch.label
                );
                let digest = unbroken.digest().unwrap();
                assert_eq!(
                    branch.started.digest().unwrap(),
                    digest,
                    "{}: a start from the save, at {after:?}",
                    branch.label
                );
                assert_eq!(
                    branch.playing.digest(),
                    digest,
                    "{}: a load during play, at {after:?}",
                    branch.label
                );
            }
            let trade = &unbroken.state().economy.places[0].trade;
            if let Some(expedition) = trade.expeditions.first() {
                let panel = crate::game::expedition_panel::build(
                    &unbroken.state().economy,
                    0,
                    expedition,
                    &rules,
                    unbroken.time().hours(),
                )
                .expect("a live expedition has a panel assignment");
                assert_eq!(panel.destination, "elsewhere");
                assert_eq!(panel.people.iter().map(|group| group.count).sum::<u64>(), 2);
                assert_eq!(panel.vehicles[0].number, 1);
                assert_eq!(panel.people[0].roles.iter().map(|(_, n)| n).sum::<u64>(), 2);
                if expedition.phase == ck_economy::Phase::Waiting {
                    assert_eq!(panel.remaining, 0);
                }
                let views = crate::game::trade_panel::build(
                    &unbroken.state().economy,
                    &rules,
                    unbroken.time().hours(),
                );
                let pop = views
                    .iter()
                    .find(|p| p.place == panel.home && p.pop == 0)
                    .unwrap();
                assert_eq!(pop.vehicles[0].expedition, Some(expedition.number));
                assert!(pop.jobs.iter().any(|job| job.label == "trip to elsewhere"));
                assert!(panel.cargo.iter().any(|good| good.id == "barley") || expedition.traded);
                saw_out |= expedition.phase == ck_economy::Phase::Outbound;
                saw_waiting |= expedition.phase == ck_economy::Phase::Waiting;
            } else if saw_waiting {
                saw_home = true;
            }
        }
        assert!(saw_out && saw_waiting, "it travelled out and waited");
        assert!(saw_home, "and came home, unloaded");
        let economy = &unbroken.state().economy;
        assert!(economy.places[0].trade.expeditions.is_empty());
        assert!(economy.places[0].trade.vehicles[0].free);
        assert_eq!(branches.len(), 4);
        for branch in &branches {
            // The saved trade state is the same; what the economy derives for display is not saved, so it is not compared.
            let loaded = &branch.started.state().economy;
            assert_eq!(loaded.trade, economy.trade, "{}", branch.label);
            for (place, expected) in loaded.places.iter().zip(&economy.places) {
                assert_eq!(place.trade, expected.trade, "{}", branch.label);
            }
        }
    }

    /// CK-432 (review 3): a head on offer is slaughtered at the due hour's tick, and a saved state's clock is the hour whose systems have
    /// not yet run. A save made at the clock before the due hour and at the due hour itself still holds the head; one made after the
    /// slaughter ran holds its result. Each loads both ways and follows the unbroken game tick by tick.
    #[test]
    fn a_head_on_offer_saved_either_side_of_its_due_hour_loads_both_ways() {
        let mut shipped = rules();
        shipped.held_animal_hours = 3;
        let rules = Arc::new(shipped);
        let make = scheduler_source(&rules);
        let start = Date {
            year: 768,
            month: 1,
            day: 10,
            hour: 8,
        };
        let start_hour = GameTime::from_date(start).unwrap();
        let mut economy = fort(&rules);
        let goods = rules.goods.len();
        let species = rules.herd_species.len();
        let mut origin = vec![0; species];
        origin[0] = 1;
        let mut animals = vec![0; species];
        animals[0] = 1;
        economy.trade.jobs = 1;
        economy.places[0].trade.jobs.push(ck_economy::Job {
            number: 1,
            pop: 0,
            kind: ck_economy::JobKind::Held { origin },
            made: start_hour.hours(),
            need_goods: vec![0; goods],
            need_animals: vec![0; species],
            stock: vec![0; goods],
            animals,
            fleece: BTreeMap::default(),
            hands: None,
            given_up: Some(start_hour.hours()),
        });
        let mut unbroken = Simulation::new(
            start_hour,
            42,
            GameState {
                economy,
                characters: ck_characters::CharacterStore::default(),
                stretches: BTreeMap::new(),
                lows: crate::game::lows::Lows::default(),
            },
            make(),
            apply,
        );
        let due = start_hour.hours() + rules.held_animal_hours;
        let mut branches: Vec<Branch> = Vec::new();
        while unbroken.time().hours() < due + 3 {
            let clock = unbroken.time().hours();
            let label = if clock == due - 1 {
                Some("the clock before the due hour")
            } else if clock == due {
                Some("the due hour's clock, its work still to run")
            } else if clock == due + 1 {
                Some("the clock after the slaughter ran")
            } else {
                None
            };
            if let Some(label) = label {
                let bytes = unbroken.save(identity("aa").meta(42)).to_bytes().unwrap();
                branches.push(Branch {
                    label: label.to_owned(),
                    started: started(&rules, &make, &bytes),
                    playing: playing(&rules, &make, &bytes),
                });
                let on_offer = !unbroken.state().economy.places[0]
                    .trade
                    .jobs
                    .iter()
                    .all(|job| job.animals.iter().all(|head| *head == 0));
                assert_eq!(on_offer, clock <= due, "{label}");
            }
            let errors = unbroken.step().unwrap();
            assert!(errors.is_empty(), "{errors:?}");
            for branch in &mut branches {
                let errors = branch.started.step().unwrap();
                assert!(errors.is_empty(), "{errors:?}");
                branch.playing.step_for_tests();
                let digest = unbroken.digest().unwrap();
                assert_eq!(branch.started.digest().unwrap(), digest, "{}", branch.label);
                assert_eq!(branch.playing.digest(), digest, "{}", branch.label);
            }
        }
        assert_eq!(branches.len(), 3);
    }
}

#[cfg(test)]
#[path = "setup_archive_cache_tests.rs"]
mod archive_cache_tests;
