//! Scratch fixtures, worker process supervision, validation checks, and output assertions.

use std::{
    env,
    ffi::{OsStr, OsString},
    fs,
    path::{Path, PathBuf},
    process::Command,
    sync::atomic::Ordering,
    thread,
    time::{Duration, Instant},
};

use super::common::Scratch;
use super::map_cases::lat_lon_for_fixture_cell;
use super::worker::read_dropped;
use super::{
    ALLOW_UNFOCUSED_UPDATES, ALLOW_UNFOCUSED_UPDATES_FLAG, DEADLINE, DRIVER_DIR_ENV, DRIVER_ENV,
    EXTERNAL_FORWARDING_FIXTURE_FLAG, HELD_UI_CASE, KEY_FILES_ENV, KEYS_CASE, MAP_CAMERA_ENV,
    MAP_HOVER_CASE, MAP_HOVER_ENV, MAP_INPUT_CASE, MAP_INPUT_ENV, MAP_SELECT_CASE, MAP_SELECT_ENV,
    PLACES_CASE, PLACES_LIST_ENV, QUEUE_FOCUS_LOST_FOR_CK163, QUEUE_FOCUS_LOST_FOR_CK163_FLAG,
    SIM_INPUT_CASE, SIM_INPUT_ENV, TIME_BAR_CASE, TIME_BAR_ENV, UI_POINTER_CASE, UI_POINTER_ENV,
    WORKER_FLAG, activation_watch, mode, signal as sig_mod,
    supervisor::{Seen, Supervised},
    time_bar_witness, validation_rule,
};

// ---------------------------------------------------------------------------------------------
// The fixtures
// ---------------------------------------------------------------------------------------------

/// Lua helpers for the fixture scripts: `touch(path)` leaves a marker file, `exists(path)` tests for one and `wait_for(path)`
/// polls for one in a loop that fails the script after 5 seconds of CPU time.
pub(super) const LUA_HELPERS: &str = r"
local function touch(path)
  local file = assert(io.open(path, 'w'))
  file:write('x')
  file:close()
end
local function exists(path)
  local file = io.open(path, 'r')
  if file then
    file:close()
    return true
  end
  return false
end
local function wait_for(path)
  local started = os.clock()
  while true do
    if exists(path) then
      return
    end
    if os.clock() - started > 5 then
      error('timed out waiting for ' .. path)
    end
  end
end
";

/// The close callback every windowed fixture registers: a real Escape or close-button press, from an owner who is typing, is
/// declined and logged, so it changes nothing.
pub(super) const DECLINE: &str = "window.on_close_request(function(source)\n  log.info('declined close request from ' .. source)\n  return false\nend)\n";

/// A scratch directory with a configuration and scripts.
pub(super) struct Fixture {
    pub(super) scratch: Scratch,
}

pub(super) fn lua_path(path: &Path) -> String {
    format!("[==[{}]==]", path.to_str().expect("a UTF-8 path"))
}

impl Fixture {
    pub(super) fn new() -> Self {
        Self {
            scratch: Scratch::new(),
        }
    }

    pub(super) fn path(&self, name: &str) -> PathBuf {
        self.scratch.0.join(name)
    }

    /// Copies the app's accepted 4 x 4 fixture into this test's scratch directory.
    pub(super) fn map_fixture(&self) -> PathBuf {
        let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/map");
        let destination = self.path("map");
        fs::create_dir_all(&destination).expect("the fixture map directory");
        for name in [
            "map.toml",
            "terrain.toml",
            "rivers.toml",
            "terrain.png",
            "fertility.png",
            "elevation.png",
            "climate_temperature.png",
            "climate_half_range.png",
            "climate_sea_nearness.png",
            "climate_gdd.png",
            "climate_rainfall.png",
            "climate_glacier.png",
        ] {
            fs::copy(source.join(name), destination.join(name))
                .expect("copy the valid map fixture");
        }
        destination
    }

    /// A scenario in this test's scratch directory, in the assets layout the loader resolves maps by: the scenario in
    /// `assets/scenarios/fixture_768` names the map `fixture`, which is the app's accepted 4 x 4 fixture in `assets/map/fixture`.
    /// The scenario starts on 768-01-01 and has no locations. Returns the scenario directory.
    pub(super) fn scenario_fixture(&self) -> PathBuf {
        let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/map");
        let root = self.path("assets");
        let scenario = root.join("scenarios/fixture_768");
        let map = root.join("map/fixture");
        fs::create_dir_all(&scenario).expect("the fixture scenario directory");
        fs::create_dir_all(&map).expect("the fixture map directory");
        for entry in fs::read_dir(source).expect("the fixture map directory") {
            let entry = entry.expect("a fixture map file");
            fs::copy(entry.path(), map.join(entry.file_name()))
                .expect("copy the valid map fixture");
        }
        fs::write(
            scenario.join("scenario.toml"),
            "id = \"fixture_768\"\nstart_seed = 768\nmap = \"fixture\"\nlocations = \"locations.toml\"\n[start]\nyear = 768\nmonth = 1\nday = 1\nhour = 0\n",
        )
        .expect("the scenario file");
        fs::write(scenario.join("locations.toml"), "").expect("the locations file");
        // A run with a scenario reads the pixel font from the assets root at start-up.
        let font = root.join("ui/font");
        fs::create_dir_all(font.join("glyphs")).expect("the font directory");
        let shipped = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/ui/font");
        for name in ["font.toml", "small.toml", "tiny.toml", "panel.png"] {
            fs::copy(shipped.join(name), font.join(name)).expect("copy the shipped font");
        }
        for folder in ["glyphs", "small", "tiny"] {
            let destination = font.join(folder);
            fs::create_dir_all(&destination).expect("the font glyph directory");
            for entry in fs::read_dir(shipped.join(folder)).expect("the shipped glyphs") {
                let entry = entry.expect("a glyph file");
                fs::copy(entry.path(), destination.join(entry.file_name())).expect("copy a glyph");
            }
        }
        time_bar_witness::install_theme(&root);
        scenario
    }

    /// Adds one named place to the small map fixture. The scenario uses the shipped font copied by
    /// [`scenario_fixture`](Self::scenario_fixture), but does not copy the large Ireland dataset.
    pub(super) fn location_scenario_fixture(&self) -> PathBuf {
        let scenario = self.scenario_fixture();
        let map = self.path("assets/map/fixture");
        fs::write(
            map.join("location_kinds.toml"),
            "[[kind]]\nid = \"town\"\nsizes = [1, 1]\ncatchment_m = [839]\nhouses = { count = [0], radius_cells_x256 = [0] }\nglyph = [\"#\"]\nlight = \"#ffffff\"\ndark = \"#000000\"\n\n[house]\nroof = \"#a9563b\"\nlight = \"#ece3cb\"\ndark = \"#2a2119\"\n",
        )
        .expect("write the fixture location kind");
        // The expanded fixture crop has a lake at (1, 1); keep the marker on the plains cell (2, 1).
        let (latitude, longitude) = lat_lon_for_fixture_cell(23_884, 23_883);
        fs::write(
            scenario.join("locations.toml"),
            format!(
                "[[location]]\nid = \"fixture_town\"\nname = \"Fixture Town\"\nlat = {latitude}\nlon = {longitude}\nkind = \"town\"\nsize = 1\nbuildings = []\nsource = \"fixture\"\nconfidence = \"high\"\n"
            ),
        )
        .expect("write the fixture location");
        scenario
    }

    pub(super) fn has(&self, name: &str) -> bool {
        self.path(name).exists()
    }

    /// Lets a script that waits on `HOLD` go on. A windowed case holds its window open (the script waits for this file) until
    /// the supervisor has seen the window open and, in a typing run, the filter drop keys.
    pub(super) fn release(&self) {
        fs::write(self.path("hold"), "x").expect("the hold file");
    }

    /// The `ui` script `body` after the helpers and the declining callback, with the shutdown logs. `HOLD` names the file
    /// [`release`](Self::release) writes, `DIR` the fixture's directory (with a trailing separator).
    pub(super) fn windowed(&self, extra_config: &str, body: &str) -> PathBuf {
        let directory = format!(
            "[==[{}/]==]",
            self.scratch.0.to_str().expect("a UTF-8 path")
        );
        let ui = format!(
            "{LUA_HELPERS}\nlocal HOLD = {}\nlocal DIR = {directory}\n{DECLINE}\n{body}\nfunction shutdown()\n  log.info('ui shutdown')\n  touch({})\nend\n",
            lua_path(&self.path("hold")),
            lua_path(&self.path("ui_shutdown"))
        );
        // With a game the gameplay VM runs the deterministic profile, which has no `io`: it cannot leave a marker file.
        let gameplay = if extra_config.contains("[game]") {
            "function shutdown()\n  log.info('gameplay shutdown')\nend\n".to_owned()
        } else {
            format!(
                "{LUA_HELPERS}\nfunction shutdown()\n  log.info('gameplay shutdown')\n  touch({})\nend\n",
                lua_path(&self.path("gameplay_shutdown"))
            )
        };
        let ui = self.scratch.file("ui.lua", &ui);
        let gameplay = self.scratch.file("gameplay.lua", &gameplay);
        self.scratch.file(
            "config.toml",
            &format!(
                "[log]\ntimestamps = false\ncolour = \"never\"\n\n{extra_config}\n[lua.gameplay]\nentry = '{}'\n\n[lua.ui]\nentry = '{}'\n",
                gameplay.display(),
                ui.display()
            ),
        )
    }

    /// A windowed configuration (glfw-vulkan) running `body`.
    pub(super) fn vulkan(&self, body: &str) -> PathBuf {
        self.windowed("[window]\nbackend = \"glfw-vulkan\"\n", body)
    }
}

// ---------------------------------------------------------------------------------------------
// Supervision (the shared bounded supervisor: `tests/supervisor`)
// ---------------------------------------------------------------------------------------------

/// A worker under supervision, with the report file its reporter thread writes.
pub(super) struct Worker {
    pub(super) live: Supervised,
    pub(super) report: PathBuf,
    pub(super) map_camera_observation: Option<PathBuf>,
    pub(super) map_select_observation: Option<PathBuf>,
    /// Where the window driver, if there is one, leaves `driver_failed`.
    pub(super) driver_dir: Option<PathBuf>,
    /// Keeps the report's directory until the case is over.
    pub(super) _scratch: Scratch,
}

impl Worker {
    /// The keys the filter has dropped, as the reporter last said.
    pub(super) fn dropped(&self) -> Option<u64> {
        read_dropped(&self.report)
    }
}

/// The names of the dynamic-loader variables in this process's environment.
pub(super) fn dynamic_loader_variables() -> Vec<OsString> {
    env::vars_os()
        .map(|(name, _)| name)
        .filter(|name| {
            let name = name.to_string_lossy();
            name.starts_with("DYLD_") || name == "LD_LIBRARY_PATH"
        })
        .collect()
}

/// Starts a worker (in the current mode) running the application with `args` under the supervisor, with no dynamic-loader
/// variable and the validation layer on; `driver` names the window driver and its directory.
pub(super) fn start_with(args: &[&OsStr], driver: Option<(&str, &Path)>) -> Worker {
    let scratch = Scratch::new();
    let report = scratch.0.join("report");
    let exe = env::current_exe().expect("this executable's path");
    let mut command = Command::new(exe);
    command.arg(WORKER_FLAG).arg(mode().word()).arg(&report);
    if ALLOW_UNFOCUSED_UPDATES.load(Ordering::SeqCst) {
        command.arg(ALLOW_UNFOCUSED_UPDATES_FLAG);
    }
    if QUEUE_FOCUS_LOST_FOR_CK163.load(Ordering::SeqCst) {
        command.arg(QUEUE_FOCUS_LOST_FOR_CK163_FLAG);
    }
    command.args(args);
    for name in dynamic_loader_variables() {
        command.env_remove(name);
    }
    command.env("VK_INSTANCE_LAYERS", "VK_LAYER_KHRONOS_validation");
    if let Some((kind, dir)) = driver {
        command.env(DRIVER_ENV, kind).env(DRIVER_DIR_ENV, dir);
    }
    if MAP_INPUT_CASE.load(Ordering::SeqCst) {
        command.env(MAP_INPUT_ENV, "1");
    }
    if MAP_HOVER_CASE.load(Ordering::SeqCst) {
        // The case writes this marker only after the hover callback receives the fixture place name.
        command.env(MAP_HOVER_ENV, &scratch.0);
    }
    if MAP_SELECT_CASE.load(Ordering::SeqCst) {
        command.env(MAP_SELECT_ENV, &scratch.0);
    }
    if PLACES_CASE.load(Ordering::SeqCst) {
        command.env(PLACES_LIST_ENV, "1");
    }
    if UI_POINTER_CASE.load(Ordering::SeqCst) {
        command.env(UI_POINTER_ENV, &scratch.0);
    }
    if TIME_BAR_CASE.load(Ordering::SeqCst) {
        command.env(TIME_BAR_ENV, &scratch.0);
    }
    if SIM_INPUT_CASE.load(Ordering::SeqCst) {
        // The directory the case writes its markers in: the worker's own scratch directory.
        command.env(SIM_INPUT_ENV, &scratch.0);
    }
    if KEYS_CASE.load(Ordering::SeqCst) || HELD_UI_CASE.load(Ordering::SeqCst) {
        // The directory the case writes its key files in: the worker's own scratch directory.
        command.env(KEY_FILES_ENV, &scratch.0);
    }
    let map_camera_observation = (MAP_INPUT_CASE.load(Ordering::SeqCst)
        || MAP_HOVER_CASE.load(Ordering::SeqCst)
        || MAP_SELECT_CASE.load(Ordering::SeqCst)
        || UI_POINTER_CASE.load(Ordering::SeqCst)
        || TIME_BAR_CASE.load(Ordering::SeqCst)
        || SIM_INPUT_CASE.load(Ordering::SeqCst)
        || HELD_UI_CASE.load(Ordering::SeqCst))
    .then(|| report.with_extension("map-camera"));
    let map_select_observation = MAP_SELECT_CASE
        .load(Ordering::SeqCst)
        .then(|| scratch.0.join("map-selection-observation.log"));
    if let Some(path) = &map_camera_observation {
        command.env(MAP_CAMERA_ENV, path);
    }
    let live = Supervised::spawn(command, DEADLINE).unwrap_or_else(|error| panic!("{error}"));
    Worker {
        live,
        report,
        map_camera_observation,
        map_select_observation,
        driver_dir: driver.map(|(_, dir)| dir.to_path_buf()),
        _scratch: scratch,
    }
}

pub(super) fn start(args: &[&OsStr]) -> Worker {
    start_with(args, None)
}

/// Waits until the worker's output contains `needle`.
pub(super) fn wait_for(worker: &mut Worker, needle: &str, within: Duration) {
    worker
        .live
        .wait_for(needle, within)
        .unwrap_or_else(|error| panic!("{error}"));
}

/// In a typing run, waits until the filter has dropped keys, so the case proves something about typing (a quiet run needs
/// nothing). Bounded.
pub(super) fn wait_for_drops(worker: &Worker) {
    if !mode().typing() {
        return;
    }
    let give_up = Instant::now() + Duration::from_secs(30);
    while worker.dropped().is_none_or(|dropped| dropped == 0) {
        assert!(
            Instant::now() < give_up,
            "the filter dropped no key in 30 s of typing"
        );
        thread::sleep(Duration::from_millis(10));
    }
}

/// Sends `signal` to the worker.
pub(super) fn signal(worker: &mut Worker, kind: i32) {
    let pid = worker.live.id();
    let pid = sig_mod::live_pid(worker.live.process.as_mut(), pid)
        .unwrap_or_else(|error| panic!("{error}"));
    // SAFETY: the shared guard confirmed a positive pid for this supervisor's live direct child.
    let sent = unsafe { libc::kill(pid.get(), kind) };
    assert_eq!(sent, 0, "kill of the live child failed");
}

/// A validation message anywhere in the output fails the case, unless it is the one tolerated record: marked by the in-process scope
/// that decided it, and naming the tolerated VUID (see [`validation_rule`]). The rule never compares counts.
pub(super) fn assert_no_validation(seen: &Seen) {
    if let Err(message) = validation_rule::check(&seen.stdout) {
        panic!("{message}\nfull output:\n{}", seen.stdout);
    }
}

/// Waits for the worker to end and reads everything it wrote; a deadline, a failed poll, kill or reap and a read error fail
/// the case. A close request from a key that reached the application fails it too (the filter drops every unmarked key, so
/// none may; the demo case, whose close **is** a marked key, uses [`finish_allowing_keys`]), and so does a validation message
/// or a window driver that gave up.
pub(super) fn finish(worker: Worker) -> Seen {
    let seen = finish_allowing_keys(worker);
    assert!(
        !seen.stdout.contains("declined close request from key"),
        "a key reached the application:\n{}",
        seen.stdout
    );
    seen
}

/// [`finish`] for a case whose close is a marked key.
pub(super) fn finish_allowing_keys(worker: Worker) -> Seen {
    let activation = worker.report.with_extension("activation");
    let observation_path = worker.map_camera_observation.clone();
    let map_select_observation_path = worker.map_select_observation.clone();
    let driver_failed = worker.driver_dir.map(|dir| dir.join("driver_failed"));
    let driver_stage = driver_failed
        .as_ref()
        .map(|path| path.with_file_name("driver_stage"));
    let mut seen = worker.live.finish().unwrap_or_else(|error| {
        let stage = driver_stage
            .as_ref()
            .and_then(|path| fs::read_to_string(path).ok())
            .unwrap_or_else(|| "no driver stage recorded".to_owned());
        let observation = observation_path
            .as_ref()
            .and_then(|path| fs::read_to_string(path).ok())
            .unwrap_or_else(|| "no map camera observation recorded".to_owned());
        let map_select_observation = map_select_observation_path
            .as_ref()
            .and_then(|path| fs::read_to_string(path).ok())
            .unwrap_or_else(|| "no map selection driver observation recorded".to_owned());
        panic!("{error}; window driver last stage: {stage}\nmap camera observation before worker failure:\n{observation}\nmap selection driver observation before worker failure:\n{map_select_observation}");
    });
    if let Some(path) = observation_path {
        seen.stdout
            .push_str(&fs::read_to_string(path).unwrap_or_else(|error| {
                panic!("cannot read map camera test observation: {error}")
            }));
    }
    if let Some(path) = map_select_observation_path
        && let Ok(observation) = fs::read_to_string(path)
    {
        seen.stdout.push_str(&observation);
    }
    activation_watch::assert_report(
        &activation,
        "vulkan.app",
        thread::current().name().unwrap_or("vulkan-app-worker"),
        mode().word(),
    );
    assert_no_validation(&seen);
    if let Some(failed) = driver_failed {
        assert!(
            !failed.exists(),
            "the window driver gave up: {}\n{}",
            fs::read_to_string(&failed).unwrap_or_default(),
            seen.stdout
        );
    }
    seen
}

/// Runs a successful no-window child whose report classifies as external, exercising this target's real report path.
pub(super) fn external_forwarding_fixture() -> Result<(), String> {
    let args = [OsStr::new(EXTERNAL_FORWARDING_FIXTURE_FLAG)];
    let seen = finish_allowing_keys(start(&args));
    if seen.code == Some(0) {
        Ok(())
    } else {
        Err(format!("fixture exited {:?}: {}", seen.code, seen.stdout))
    }
}

/// Runs the application on `config` (and `extra` arguments) to its end.
pub(super) fn run(config: &Path, extra: &[&str]) -> Seen {
    let mut args: Vec<&OsStr> = vec![OsStr::new("--config"), config.as_os_str()];
    args.extend(extra.iter().map(OsStr::new));
    finish(start(&args))
}

/// Runs a windowed `config`, holding its window open (the script waits for `fixture.release()`) until the window is open and,
/// in a typing run, the filter has dropped keys, then lets it go on to its end.
pub(super) fn run_windowed(fixture: &Fixture, config: &Path, extra: &[&str]) -> Seen {
    let mut args: Vec<&OsStr> = vec![OsStr::new("--config"), config.as_os_str()];
    args.extend(extra.iter().map(OsStr::new));
    let mut worker = start(&args);
    wait_for(
        &mut worker,
        "window: window opened",
        Duration::from_secs(30),
    );
    wait_for_drops(&worker);
    fixture.release();
    finish(worker)
}

/// Asserts that each needle occurs in `text` after the previous one (other records, such as declined close requests, may sit
/// between them).
pub(super) fn assert_in_order(text: &str, needles: &[&str]) {
    let mut from = 0;
    for needle in needles {
        match text[from..].find(needle) {
            Some(at) => from += at + needle.len(),
            None => panic!("{needle:?} not found in order after offset {from} in:\n{text}"),
        }
    }
}

/// Asserts that every needle occurs after `after` and before `before` (in any order among themselves: the VMs' stop requests
/// are sent together, so their records may come in either order).
pub(super) fn assert_between(text: &str, after: &str, before: &str, needles: &[&str]) {
    let start = text
        .find(after)
        .unwrap_or_else(|| panic!("{after:?} not found in:\n{text}"));
    let end = text
        .rfind(before)
        .unwrap_or_else(|| panic!("{before:?} not found in:\n{text}"));
    for needle in needles {
        let at = text[start..].find(needle).map(|at| start + at);
        assert!(
            at.is_some_and(|at| at < end),
            "{needle:?} is not between {after:?} and {before:?} in:\n{text}"
        );
    }
}

/// How many times `needle` occurs.
pub(super) fn count(text: &str, needle: &str) -> usize {
    text.matches(needle).count()
}
