//! `codekarl` with a real native window and Metal, end to end, run **in process** behind a test-only keyboard filter
//! (builds with the `metal` feature on macOS).
//!
//! The windowed cases need a desktop session and a GPU: they **fail rather than skip** without them (owner).
//!
//! **The program under test is the library's `main_entry`, not the shipped binary.** `AppKit` needs the process's
//! main thread, so this executable is a **supervisor and a worker** (`harness = false`), like `ck-render-2d`'s
//! `metal_window`. The supervisor starts this executable again as the worker for each case, with a whole-process
//! deadline, kills and reaps it on every path (also when a case panics), and checks its output and exit status as
//! the cases always did. The worker recognises its own flag (`--ck-windowed-test-worker`) in **its** `main`, takes the
//! arguments after its own, and calls `codekarl::main_entry` with them: the application never sees the worker flag,
//! and the worker process **is** the application plus the filter.
//!
//! **The worker's order matters.** The application installs its signal mask on the main thread before any other thread
//! exists, so every later thread inherits blocked SIGINT and SIGTERM. A thread created earlier would not, and a
//! signal delivered to it would take the default action instead of reaching the application's `sigwait` thread. The
//! typing helper (a global dispatch task) and the framework can create threads, so the worker does, in order:
//! 1. block SIGINT and SIGTERM on the main thread (`pthread_sigmask`), before any framework call, filter, typist or
//!    other thread;
//! 2. install the keyboard filter;
//! 3. in a typing run, start the typist;
//! 4. start a reporter thread (it writes what the filter dropped and what the helper threads' signal masks are to the
//!    report file the supervisor reads), then call `main_entry`.
//!
//! **The owner may be typing while this runs, Escape included.** The filter (`tests/native/testing.m`, linked only
//! into the integration tests) drops every unmarked keyboard event before it reaches a window, its key equivalents or
//! a responder, so the cases need no quiet keyboard and none can be closed, or beeped at, by the owner's keys. Every
//! case runs twice: on a quiet keyboard and with a thread typing without stopping (Escape, repeats, key-ups, modifier
//! changes). A case fails if a close request from a key reached the application, and (in the typing run) a case that
//! opened a window waits until the filter has dropped keys. The fixture `ui` scripts still register an
//! `on_close_request` that **declines** and logs the source, and records are looked for in order with such records
//! allowed between them, as before.
//!
//! The supervisor also proves the filter's symbols are in the test-only archive and in neither the `codekarl` binary
//! nor the library's artifact, and that a worker and the binary give byte-identical output for the same arguments.
//! `-- --controls` runs the two negative controls once (they are not part of the suite: one lets typing reach the
//! application on purpose).
//!
//! The production binary has no test hook: the scripts leave files with Lua's standard `io.open`.

#![cfg(all(feature = "metal", target_os = "macos"))]

use std::{
    env,
    ffi::{OsStr, OsString},
    fs,
    mem::MaybeUninit,
    panic::{self, AssertUnwindSafe},
    path::{Path, PathBuf},
    process::{Command, ExitCode},
    sync::atomic::{AtomicBool, AtomicU8, Ordering},
    thread,
    time::{Duration, Instant},
};

#[expect(
    dead_code,
    reason = "this file uses the scratch directory and the binary path, not the runner or the full pipe"
)]
mod common;

use common::{BINARY, Scratch};

#[path = "supervisor/mod.rs"]
mod supervisor;
use supervisor::{Seen, Split, Supervised};
#[path = "../../../crates/window/tests/support/activation_watch.rs"]
mod activation_watch;
#[path = "held_pipe/mod.rs"]
mod held_pipe;
#[path = "support/map_modes.rs"]
mod map_modes_witness;
#[path = "support/map_selection_body.rs"]
mod map_selection_fixture;
#[path = "support/places_list.rs"]
mod places_list_witness;
#[path = "supervisor/signal.rs"]
mod signal;
#[path = "support/time_bar.rs"]
mod time_bar_witness;
#[path = "support/ui_pointer_streams.rs"]
mod ui_pointer_streams;

/// The longest a window child may run.
const DEADLINE: Duration = Duration::from_secs(60);
/// How long a process that should end at once is given.
const PROMPT: Duration = Duration::from_secs(10);

/// The worker's own flag: the first argument of a worker, followed by the mode, the report file and then the
/// application's arguments.
const WORKER_FLAG: &str = "--ck-windowed-test-worker";
const EXTERNAL_FORWARDING_FIXTURE_FLAG: &str = "--ck-activation-forwarding-fixture";
/// Internal worker argument, consumed here rather than passed to the application.
const ALLOW_UNFOCUSED_UPDATES_FLAG: &str = "--ck-windowed-test-allow-unfocused-updates";
const QUEUE_FOCUS_LOST_FOR_CK163_FLAG: &str = "--ck-windowed-test-queue-focus-lost-for-ck163";
const MAP_INPUT_ENV: &str = "CK_WINDOWED_TEST_MAP_INPUT";
const MAP_HOVER_ENV: &str = "CK_WINDOWED_TEST_MAP_HOVER";
const MAP_SELECT_ENV: &str = "CK_WINDOWED_TEST_MAP_SELECT";
const SIM_INPUT_ENV: &str = "CK_WINDOWED_TEST_SIM_INPUT";
const KEY_FILES_ENV: &str = "CK_WINDOWED_TEST_KEY_FILES";
const UI_POINTER_ENV: &str = "CK_WINDOWED_TEST_UI_POINTER";
const TIME_BAR_ENV: &str = "CK_WINDOWED_TEST_TIME_BAR";
const CHECKER_PRESENTATION_ENV: &str = "CK_WINDOWED_TEST_CHECKER_PRESENTATION";
const MAP_CAMERA_ENV: &str = "CK_MAP_TEST_CAMERA_OBSERVATION";
const REAL_FOCUS_GATE_CASES: [&str; 1] =
    ["synthetic_focus_loss_without_worker_opt_in_keeps_the_pause"];

unsafe extern "C" {
    fn ck_app_t_install_input_filter();
    fn ck_app_t_dropped_keys() -> u64;
    fn ck_app_t_start_typist();
    fn ck_app_t_typist_mask() -> i32;
}

/// What a worker runs with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    /// The filter, no typing.
    Quiet,
    /// The filter, and a thread typing without stopping.
    Typing,
    /// Control: typing with the filter **not** installed.
    TypingWithoutFilter,
    /// Control: the signal block (step 1) after the typist starts.
    TypingBlockLate,
}

impl Mode {
    const fn word(self) -> &'static str {
        match self {
            Self::Quiet => "quiet",
            Self::Typing => "typing",
            Self::TypingWithoutFilter => "typing-without-filter",
            Self::TypingBlockLate => "typing-block-late",
        }
    }

    fn parse(word: &str) -> Option<Self> {
        [
            Self::Quiet,
            Self::Typing,
            Self::TypingWithoutFilter,
            Self::TypingBlockLate,
        ]
        .into_iter()
        .find(|mode| mode.word() == word)
    }

    const fn typing(self) -> bool {
        !matches!(self, Self::Quiet)
    }

    const fn code(self) -> u8 {
        self as u8
    }

    fn from_code(code: u8) -> Self {
        [
            Self::Quiet,
            Self::Typing,
            Self::TypingWithoutFilter,
            Self::TypingBlockLate,
        ][usize::from(code)]
    }
}

/// The mode the supervisor is running its cases in.
static MODE: AtomicU8 = AtomicU8::new(0);
static ALLOW_UNFOCUSED_UPDATES: AtomicBool = AtomicBool::new(false);
static QUEUE_FOCUS_LOST_FOR_CK163: AtomicBool = AtomicBool::new(false);
static MAP_INPUT_CASE: AtomicBool = AtomicBool::new(false);
static MAP_HOVER_CASE: AtomicBool = AtomicBool::new(false);
static MAP_SELECT_CASE: AtomicBool = AtomicBool::new(false);
/// The places-list cases (they also set `MAP_SELECT_CASE`, whose markers directory and observation files they share).
static PLACES_CASE: AtomicBool = AtomicBool::new(false);
/// Tells the native driver to run the places-list scenario instead of the map-selection one.
const PLACES_LIST_ENV: &str = "CK_TEST_PLACES_LIST";
static UI_POINTER_CASE: AtomicBool = AtomicBool::new(false);
static TIME_BAR_CASE: AtomicBool = AtomicBool::new(false);
static SIM_INPUT_CASE: AtomicBool = AtomicBool::new(false);
static KEYS_CASE: AtomicBool = AtomicBool::new(false);
static HELD_UI_CASE: AtomicBool = AtomicBool::new(false);

fn mode() -> Mode {
    Mode::from_code(MODE.load(Ordering::SeqCst))
}

// ---------------------------------------------------------------------------------------------
// The worker
// ---------------------------------------------------------------------------------------------

/// What the worker's reporter thread publishes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Report {
    /// Keys the filter dropped.
    dropped: u64,
    /// What the typist's helper thread saw of its own signal mask (0: not run; see [`MASK_BLOCKED`]).
    typist: i32,
    /// The same for the reporter thread itself.
    helper: i32,
}

/// The bits of a mask report: 1 for "reported", 2 if SIGINT was blocked and 4 if SIGTERM was.
const MASK_BLOCKED: i32 = 1 | 2 | 4;

/// The calling thread's signal mask as a report (1, 3, 5 or 7), or -1 if it cannot be read.
fn mask_bits() -> i32 {
    let mut current = MaybeUninit::<libc::sigset_t>::uninit();
    // SAFETY: a null new set only reads the calling thread's mask into `current`.
    let read =
        unsafe { libc::pthread_sigmask(libc::SIG_BLOCK, std::ptr::null(), current.as_mut_ptr()) };
    if read != 0 {
        return -1;
    }
    // SAFETY: the successful `pthread_sigmask` initialised `current`.
    let current = unsafe { current.assume_init() };
    let mut bits = 1;
    // SAFETY: `current` is an initialised set and SIGINT a valid signal number.
    if unsafe { libc::sigismember(&raw const current, libc::SIGINT) } == 1 {
        bits |= 2;
    }
    // SAFETY: `current` is an initialised set and SIGTERM a valid signal number.
    if unsafe { libc::sigismember(&raw const current, libc::SIGTERM) } == 1 {
        bits |= 4;
    }
    bits
}

/// Step 1: blocks SIGINT and SIGTERM on the calling (main) thread, so every thread created afterwards inherits them.
fn block_signals() {
    let mut set = MaybeUninit::<libc::sigset_t>::uninit();
    // SAFETY: `sigemptyset` initialises the set it is given.
    let emptied = unsafe { libc::sigemptyset(set.as_mut_ptr()) };
    assert_eq!(emptied, 0, "sigemptyset failed");
    // SAFETY: `set` was initialised above and SIGINT is a valid signal number.
    let added = unsafe { libc::sigaddset(set.as_mut_ptr(), libc::SIGINT) };
    assert_eq!(added, 0, "sigaddset failed");
    // SAFETY: `set` was initialised above and SIGTERM is a valid signal number.
    let added = unsafe { libc::sigaddset(set.as_mut_ptr(), libc::SIGTERM) };
    assert_eq!(added, 0, "sigaddset failed");
    // SAFETY: blocks the signals of `set` on this thread only; the old mask is not wanted.
    let blocked =
        unsafe { libc::pthread_sigmask(libc::SIG_BLOCK, set.as_ptr(), std::ptr::null_mut()) };
    assert_eq!(blocked, 0, "pthread_sigmask failed");
}

/// The reporter thread: publishes the filter's drop count and the masks of the typist's helper and of itself to
/// `path` (written whole and renamed, so a reader never sees half a line), every 20 ms, until the process ends.
fn spawn_reporter(path: PathBuf) {
    thread::spawn(move || {
        let helper = mask_bits();
        let temporary = path.with_extension("tmp");
        loop {
            // SAFETY: reads an atomic counter.
            let dropped = unsafe { ck_app_t_dropped_keys() };
            // SAFETY: reads an atomic.
            let typist = unsafe { ck_app_t_typist_mask() };
            let line = format!("dropped={dropped} typist={typist} helper={helper}\n");
            if fs::write(&temporary, line).is_ok() {
                let _ = fs::rename(&temporary, &path);
            }
            thread::sleep(Duration::from_millis(20));
        }
    });
}

/// The reporter's latest report, if it has written one.
fn read_report(path: &Path) -> Option<Report> {
    let text = fs::read_to_string(path).ok()?;
    let field = |name: &str| -> Option<i64> {
        text.split_whitespace()
            .find_map(|part| part.strip_prefix(name)?.strip_prefix('='))?
            .parse()
            .ok()
    };
    Some(Report {
        dropped: u64::try_from(field("dropped")?).ok()?,
        typist: i32::try_from(field("typist")?).ok()?,
        helper: i32::try_from(field("helper")?).ok()?,
    })
}

/// The worker: the application plus the keyboard filter. `arguments` are the mode, the report file and then the
/// application's own arguments.
fn worker(arguments: Vec<OsString>) -> ExitCode {
    let mut arguments = arguments.into_iter();
    let (Some(mode), Some(report)) = (arguments.next(), arguments.next()) else {
        eprintln!("the worker needs a mode and a report file");
        return ExitCode::FAILURE;
    };
    let Some(mode) = mode.to_str().and_then(Mode::parse) else {
        eprintln!("unknown worker mode {}", mode.display());
        return ExitCode::FAILURE;
    };
    ck_window::test_support::open_windows_ignoring_mouse();
    ck_window::test_support::open_windows_without_activation();
    let report = PathBuf::from(report);
    if mode == Mode::TypingBlockLate {
        // Control: a helper thread that exists before the block does not inherit it.
        spawn_reporter(report.clone());
    } else {
        // Step 1, before anything that can create a thread.
        block_signals();
    }
    if mode != Mode::TypingWithoutFilter {
        // Step 2, before the application's first event dispatch (inside `main_entry`).
        // SAFETY: main thread; installs one local event monitor, once, before the first window.
        // SAFETY: main thread; installs one local event monitor before the first window.
        unsafe { ck_app_t_install_input_filter() };
    }
    let activation_report = report.with_extension("activation");
    activation_watch::install_report(&activation_report, false);
    if mode.typing() {
        // Step 3.
        // SAFETY: main thread, after the filter; starts one thread that only posts events.
        unsafe { ck_app_t_start_typist() };
    }
    if mode == Mode::TypingBlockLate {
        block_signals();
    } else {
        // Step 4: created after step 1, so it inherits the block, like the typist's helper.
        spawn_reporter(report);
    }
    let mut application_arguments = arguments.collect::<Vec<_>>();
    let mut allow_unfocused_updates = false;
    let mut queue_focus_lost_for_ck163 = false;
    while let Some(argument) = application_arguments.first() {
        if argument == OsStr::new(ALLOW_UNFOCUSED_UPDATES_FLAG) {
            allow_unfocused_updates = true;
            application_arguments.remove(0);
        } else if argument == OsStr::new(QUEUE_FOCUS_LOST_FOR_CK163_FLAG) {
            queue_focus_lost_for_ck163 = true;
            application_arguments.remove(0);
        } else {
            break;
        }
    }
    if application_arguments
        .first()
        .is_some_and(|argument| argument == OsStr::new(EXTERNAL_FORWARDING_FIXTURE_FLAG))
    {
        let lines = format!(
            "installed=1\npid={}\noutcome=becameActive\nend_active=0 end_key=0 end_frontmost=1\n",
            std::process::id()
        );
        fs::write(&activation_report, lines).expect("write the synthetic activation report");
        return ExitCode::SUCCESS;
    }
    let _unfocused_updates =
        allow_unfocused_updates.then(ck_window::test_support::allow_updates_while_unfocused);
    if queue_focus_lost_for_ck163 {
        ck_window::test_support::queue_focus_lost_on_next_pump();
    }
    let result = codekarl::main_entry(application_arguments);
    activation_watch::assert_clean();
    result
}

/// Lua helpers for the fixture scripts: `touch(path)` leaves a marker file, `wait_for(path)` polls for one
/// in a loop that fails the script after 5 seconds of CPU time.
const LUA_HELPERS: &str = r"
local function touch(path)
  local file = assert(io.open(path, 'w'))
  file:write('x')
  file:close()
end
local function wait_for(path)
  local started = os.clock()
  while true do
    local file = io.open(path, 'r')
    if file then
      file:close()
      return
    end
    if os.clock() - started > 5 then
      error('timed out waiting for ' .. path)
    end
  end
end
";

/// The close callback every windowed fixture registers: a real Escape or close-button press, from an owner
/// who is typing, is declined and logged, so it changes nothing.
const DECLINE: &str = "window.on_close_request(function(source)\n  log.info('declined close request from ' .. source)\n  return false\nend)\n";

/// A scratch directory with a configuration and scripts.
struct Fixture {
    scratch: Scratch,
}

fn lua_path(path: &Path) -> String {
    format!("[==[{}]==]", path.to_str().expect("a UTF-8 path"))
}

impl Fixture {
    fn new() -> Self {
        Self {
            scratch: Scratch::new(),
        }
    }

    fn path(&self, name: &str) -> PathBuf {
        self.scratch.0.join(name)
    }

    /// Copies the app's accepted 4 x 4 fixture into this test's scratch directory.
    fn map_fixture(&self) -> PathBuf {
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
    fn scenario_fixture(&self) -> PathBuf {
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
    fn location_scenario_fixture(&self) -> PathBuf {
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

    fn has(&self, name: &str) -> bool {
        self.path(name).exists()
    }

    /// Lets a script that waits on `HOLD` go on. A windowed case holds its window open (the script waits for this
    /// file) until the supervisor has seen the window open and, in a typing run, the filter drop keys.
    fn release(&self) {
        fs::write(self.path("hold"), "x").expect("the hold file");
    }

    /// The `ui` script `body` after the helpers and the declining callback, with the shutdown logs. `HOLD` names the
    /// file [`release`](Self::release) writes.
    fn windowed(&self, extra_config: &str, body: &str) -> PathBuf {
        self.windowed_inner(extra_config, body, None)
    }

    /// A windowed test with a test-support request marker available to its UI script.
    fn windowed_with_presentation_request(
        &self,
        extra_config: &str,
        body: &str,
        request: &Path,
    ) -> PathBuf {
        self.windowed_inner(extra_config, body, Some(request))
    }

    fn windowed_inner(
        &self,
        extra_config: &str,
        body: &str,
        presentation_request: Option<&Path>,
    ) -> PathBuf {
        let presentation_request = presentation_request.map_or_else(String::new, |path| {
            format!("local PRESENTATION_REQUEST = {}\n", lua_path(path))
        });
        let ui = format!(
            "{LUA_HELPERS}\nlocal HOLD = {}\n{presentation_request}{DECLINE}\n{body}\nfunction shutdown()\n  log.info('ui shutdown')\n  touch({})\nend\n",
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

    /// A windowed configuration (native-metal) running `body`.
    fn native(&self, body: &str) -> PathBuf {
        self.windowed("[window]\nbackend = \"native-metal\"\n", body)
    }
}

// ---------------------------------------------------------------------------------------------
// Supervision (the shared bounded supervisor: `tests/supervisor`)
// ---------------------------------------------------------------------------------------------

/// A worker under supervision, with the report file its reporter thread writes.
struct Worker {
    live: Supervised,
    report: PathBuf,
    map_camera_observation: Option<PathBuf>,
    map_select_observation: Option<PathBuf>,
    /// Keeps the report's directory until the case is over.
    _scratch: Scratch,
}

impl Worker {
    fn report(&self) -> Option<Report> {
        read_report(&self.report)
    }
}

/// Starts a worker (in the current mode) running the application with `args` under the supervisor.
fn start(args: &[&OsStr]) -> Worker {
    start_inner(args, None)
}

/// Starts a worker that asks the Metal test observer to write a settled checker-frame marker after the UI fixture requests it.
fn start_with_checker_presentation(args: &[&OsStr], request: &Path) -> Worker {
    start_inner(args, Some(request))
}

fn start_inner(args: &[&OsStr], checker_presentation: Option<&Path>) -> Worker {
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
    if let Some(request) = checker_presentation {
        command.env(CHECKER_PRESENTATION_ENV, request);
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
    command.args(args);
    let live = Supervised::spawn(command, DEADLINE).unwrap_or_else(|error| panic!("{error}"));
    Worker {
        live,
        report,
        map_camera_observation,
        map_select_observation,
        _scratch: scratch,
    }
}

/// Waits until the child's output contains `needle`.
fn wait_for(worker: &mut Worker, needle: &str, within: Duration) {
    worker
        .live
        .wait_for(needle, within)
        .unwrap_or_else(|error| panic!("{error}"));
}

/// Polls a fixture marker without relying on a sleep or a log line emitted before a callback has returned.
fn wait_for_marker(path: &Path, within: Duration) {
    let deadline = Instant::now() + within;
    while !path.exists() {
        assert!(
            Instant::now() < deadline,
            "{} never appeared",
            path.display()
        );
        thread::sleep(Duration::from_millis(5));
    }
}

/// In a typing run, waits until the filter has dropped keys, so the case proves something about typing (a quiet
/// run needs nothing). Bounded.
fn wait_for_drops(worker: &Worker) {
    if !mode().typing() {
        return;
    }
    let give_up = Instant::now() + Duration::from_secs(30);
    while worker.report().is_none_or(|report| report.dropped == 0) {
        assert!(
            Instant::now() < give_up,
            "the filter dropped no key in 30 s of typing"
        );
        thread::sleep(Duration::from_millis(10));
    }
}

/// Sends `signal` to the worker.
fn signal(worker: &mut Worker, kind: i32) {
    let pid = worker.live.id();
    let pid = signal::live_pid(worker.live.process.as_mut(), pid)
        .unwrap_or_else(|error| panic!("{error}"));
    // SAFETY: the shared guard confirmed a positive pid for this supervisor's live direct child.
    let sent = unsafe { libc::kill(pid.get(), kind) };
    assert_eq!(sent, 0, "kill of the live child failed");
}

fn signal_target_refuses_zero_pid_or_unowned_child() {
    assert!(signal::target(0).is_err());
    assert!(signal::live_pid(None, 1).is_err());
}

/// Waits for the worker to end and reads everything it wrote; a deadline, a failed poll, kill or reap and a read
/// error fail the case. A close request from a key that reached the application fails it too: the filter drops
/// every unmarked key, so none may.
fn finish(worker: Worker) -> Seen {
    let activation = worker.report.with_extension("activation");
    let report_path = worker.report.clone();
    let observation_path = worker.map_camera_observation.clone();
    let map_select_observation_path = worker.map_select_observation.clone();
    let mut seen = match worker.live.finish() {
        Ok(seen) => seen,
        Err(error) => {
            if let Some(path) = &observation_path
                && let Ok(observation) = fs::read_to_string(path)
            {
                eprintln!("map camera observation before worker failure:\n{observation}");
            }
            if let Some(path) = &map_select_observation_path
                && let Ok(observation) = fs::read_to_string(path)
            {
                eprintln!("map selection driver observation before worker failure:\n{observation}");
            }
            eprintln!(
                "window worker input report before failure: {:?}",
                read_report(&report_path)
            );
            panic!("{error}");
        }
    };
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
        "native.window",
        thread::current().name().unwrap_or("windowed-worker"),
        mode().word(),
    );
    assert!(
        !seen.stdout.contains("declined close request from key"),
        "a key reached the application:\n{}",
        seen.stdout
    );
    seen
}

/// Runs a successful no-window child whose report classifies as external, exercising this target's real report path.
fn external_forwarding_fixture() -> Result<(), String> {
    let args = [OsStr::new(EXTERNAL_FORWARDING_FIXTURE_FLAG)];
    let seen = finish(start(&args));
    if seen.code == Some(0) {
        Ok(())
    } else {
        Err(format!("fixture exited {:?}: {}", seen.code, seen.stdout))
    }
}

/// Runs the application on `config` (and `extra` arguments) to its end.
fn run(config: &Path, extra: &[&str]) -> Seen {
    let mut args: Vec<&OsStr> = vec![OsStr::new("--config"), config.as_os_str()];
    args.extend(extra.iter().map(OsStr::new));
    finish(start(&args))
}

/// Runs a windowed `config`, holding its window open (the script waits for `fixture.release()`) until the window
/// is open and, in a typing run, the filter has dropped keys, then lets it go on to its end.
fn run_windowed(fixture: &Fixture, config: &Path, extra: &[&str]) -> Seen {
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

/// Asserts that each needle occurs in `text` after the previous one (other records, such as declined
/// close requests, may sit between them).
fn assert_in_order(text: &str, needles: &[&str]) {
    let mut from = 0;
    for needle in needles {
        match text[from..].find(needle) {
            Some(at) => from += at + needle.len(),
            None => panic!("{needle:?} not found in order after offset {from} in:\n{text}"),
        }
    }
}

/// Asserts that every needle occurs after `after` and before `before` (in any order among themselves: the
/// VMs' stop requests are sent together, so their records may come in either order).
fn assert_between(text: &str, after: &str, before: &str, needles: &[&str]) {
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
fn count(text: &str, needle: &str) -> usize {
    text.matches(needle).count()
}

// ---------------------------------------------------------------------------------------------
// The cases
// ---------------------------------------------------------------------------------------------

/// The repository's committed `assets` directory (it holds the demonstration's placeholder image).
fn shipped_assets() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../assets")
        .canonicalize()
        .expect("the shipped assets directory")
}

fn the_demo_placeholder_is_drawn_with_the_quads_generation_in_the_first_frame_and_the_run_closes_cleanly()
 {
    let fixture = Fixture::new();
    let go = fixture.path("go");
    // The quad is placed before the window opens (scene generation 1; the attach makes generation 2, which
    // carries it), then the window stays open until the test has seen the first frame's record and says go.
    let ui = format!(
        "render.quad{{image='demo-quad.png', x=10, y=10, width=128, height=128}}\n\
         window.open{{title='quad', width=200, height=150, clear={{0.1, 0.2, 0.3}}}}\n\
         window.on_opened(function()\n  wait_for({})\n  window.close()\nend)",
        lua_path(&go)
    );
    let config = fixture.windowed(
        &format!(
            "[window]\nbackend = \"native-metal\"\n\n[render]\nfilter = \"nearest\"\nassets = '{}'\n\n\
             [log.categories]\nrender = \"debug\"\n",
            shipped_assets().display()
        ),
        &ui,
    );
    let mut live = start(&[OsStr::new("--config"), config.as_os_str()]);
    wait_for(
        &mut live,
        "render: first frame drawn, generation 2",
        Duration::from_secs(30),
    );
    wait_for_drops(&live);
    fs::write(&go, "x").expect("the go file");
    let seen = finish(live);
    assert_eq!(seen.code, Some(0), "{}", seen.stdout);
    // The first frame is reported to the loop before the UI is told the window opened; the scene counts are
    // written once the stop phase is over.
    assert_in_order(
        &seen.stdout,
        &[
            "runtime: start-up complete",
            "render: first frame drawn, generation 2",
            "window: window closed",
            "runtime: shutdown complete",
            "render: 1 scene write(s) accepted, 0 discarded after the run ended",
        ],
    );
    assert_eq!(
        count(&seen.stdout, "window: window opened"),
        1,
        "{}",
        seen.stdout
    );
    assert_eq!(
        count(&seen.stdout, "render: first frame drawn"),
        1,
        "{}",
        seen.stdout
    );
    assert!(!seen.stdout.contains("ERROR"), "{}", seen.stdout);
}

fn a_fixture_map_opens_pans_and_zooms_from_marked_pointer_events_and_closes_normally() {
    let fixture = Fixture::new();
    let map = fixture.map_fixture();
    let config_text = format!(
        "[window]\nbackend = \"native-metal\"\n\n[map]\ndirectory = '{}'\n\n[frame]\nupdates_per_second = 60\n",
        map.display()
    );
    let body = r"
function startup()
  local updates = 0
  frame.on_update(function()
    updates = updates + 1
    if updates >= 30 then window.close() end
  end)
  window.on_opened(function() wait_for(HOLD) end)
  window.open{title = 'map controls', width = 400, height = 240, clear = {0, 0, 0}}
end
";
    let config = fixture.windowed(&config_text, body);
    let seen = run_windowed(&fixture, &config, &[]);
    assert_eq!(seen.code, Some(0), "{}", seen.stdout);
    assert_in_order(
        &seen.stdout,
        &[
            "runtime: window: native-metal",
            "window: window opened",
            "window: window closed",
            "runtime: shutdown complete",
        ],
    );
    assert!(
        !seen.stdout.contains("ERROR") && !seen.stdout.contains("incomplete"),
        "{}",
        seen.stdout
    );
    for event in [
        "pointer down",
        "pointer move",
        "pointer up",
        "pointer scroll-lines",
        "pointer scroll-points",
        "unmarked dropped 1",
    ] {
        assert!(
            seen.stdout.lines().any(|line| line == event),
            "{event}: {}",
            seen.stdout
        );
    }
    assert!(seen.stdout.lines().any(|line| line.starts_with("camera ")));
}

fn colour_settings_picker_interaction_persists_only_the_selected_colour() {
    colour_settings_picker(false, false);
}

fn colour_settings_focus_loss_reports_cancelled_click() {
    colour_settings_picker(true, false);
}

fn colour_settings_click_works_after_resigning_key() {
    colour_settings_picker(false, true);
}

#[expect(
    clippy::too_many_lines,
    reason = "the colour editing scenario and its cancellation share one fixture"
)]
fn colour_settings_picker(inject_focus_loss: bool, resign_before_click: bool) {
    fn input(markers: &Path, order: u32, value: &str) {
        let target = markers.join(format!("{order:03}.key"));
        let temporary = markers.join(format!("{order:03}.tmp"));
        fs::write(&temporary, value).expect("the complete input");
        fs::rename(temporary, target).expect("publish the input");
    }
    fn mouse(markers: &Path, order: &mut u32, action: &str, position: &str) {
        input(markers, *order, &format!("M{action}:{position}"));
        *order += 1;
    }
    fn point(markers: &Path, name: &str) -> String {
        wait_for_marker(&markers.join(name), Duration::from_secs(30));
        fs::read_to_string(markers.join(name)).expect("the UI point")
    }
    fn click(markers: &Path, order: &mut u32, position: &str) {
        mouse(markers, order, "D", position);
        mouse(markers, order, "U", position);
    }
    fn opener_point(markers: &Path, name: &str) -> Result<String, &'static str> {
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            if markers.join("opener-cancelled").exists() {
                return Err("focus lost during the click");
            }
            if let Ok(value) = fs::read_to_string(markers.join(name)) {
                return Ok(value);
            }
            if Instant::now() >= deadline {
                return Err("colour picker marker never appeared");
            }
            thread::sleep(Duration::from_millis(5));
        }
    }
    fn replace(markers: &Path, order: &mut u32, value: &str, enter: bool) {
        for _ in 0..7 {
            input(markers, *order, "33:\u{7f}");
            *order += 1;
        }
        for character in value.chars() {
            input(markers, *order, &format!("0:{character}"));
            *order += 1;
        }
        if enter {
            input(markers, *order, "24:\r");
            *order += 1;
        }
    }
    let fixture = Fixture::new();
    time_bar_witness::install_fixture_assets(&fixture.path(""), &fixture.path("assets"));
    let config_text = format!(
        "[window]\nbackend = \"native-metal\"\n\n[render]\nassets = '{}'\n",
        shipped_assets().display()
    );
    let config = fixture.windowed(&config_text, include_str!("support/colour_settings.lua"));
    let args: Vec<&OsStr> = vec![OsStr::new("--config"), config.as_os_str()];
    let mut worker = start(&args);
    let markers = worker
        .report
        .parent()
        .expect("worker markers")
        .to_path_buf();
    wait_for(
        &mut worker,
        "window: window opened",
        Duration::from_secs(30),
    );
    wait_for_drops(&worker);
    fixture.release();
    let mut order = 1;
    let field = point(&markers, "field-ready");
    if resign_before_click {
        mouse(&markers, &mut order, "R", "0 0");
        wait_for_marker(&markers.join("resigned-key"), Duration::from_secs(30));
        assert!(!markers.join("still-key").exists());
    }
    click(&markers, &mut order, &field);
    wait_for_marker(&markers.join("field-focused"), Duration::from_secs(30));
    replace(&markers, &mut order, "#111111", false);
    let opener = point(&markers, "draft-ready");
    let saved = || fs::read_to_string(fixture.path("settings.toml")).unwrap_or_default();
    mouse(&markers, &mut order, "D", &opener);
    opener_point(&markers, "opener-down").unwrap_or_else(|error| panic!("{error}"));
    assert!(!saved().contains("#111111"));
    mouse(
        &markers,
        &mut order,
        if inject_focus_loss { "UF" } else { "U" },
        &opener,
    );
    let result = opener_point(&markers, "palette-ready");
    if inject_focus_loss {
        assert_eq!(result, Err("focus lost during the click"));
        return;
    }
    let palette = result.unwrap_or_else(|error| panic!("{error}"));
    assert!(!saved().contains("#111111"));
    mouse(&markers, &mut order, "D", &palette);
    wait_for_marker(&markers.join("palette-down"), Duration::from_secs(30));
    assert!(!saved().contains("#111111") && !saved().contains("#ece3cb"));
    mouse(&markers, &mut order, "U", &palette);
    let field = point(&markers, "picked");
    assert!(!saved().contains("#111111") && saved().contains("#ece3cb"));
    click(&markers, &mut order, &field);
    wait_for_marker(&markers.join("second-focused"), Duration::from_secs(30));
    replace(&markers, &mut order, "#AbCdEf", true);
    let field = point(&markers, "mixed-applied");
    assert!(saved().contains("#abcdef"));
    click(&markers, &mut order, &field);
    wait_for_marker(&markers.join("third-focused"), Duration::from_secs(30));
    replace(&markers, &mut order, "invalid", true);
    let field = point(&markers, "invalid-refused");
    assert!(saved().contains("#abcdef"));
    click(&markers, &mut order, &field);
    wait_for_marker(&markers.join("fourth-focused"), Duration::from_secs(30));
    replace(&markers, &mut order, "#111111", false);
    wait_for_marker(&markers.join("map-draft"), Duration::from_secs(30));
    click(&markers, &mut order, "5 5");
    let defaults = point(&markers, "map-applied");
    assert!(saved().contains("#111111"));
    click(&markers, &mut order, &defaults);
    wait_for_marker(&markers.join("defaults-applied"), Duration::from_secs(30));
    assert!(!saved().contains("[ui.colours]"));
    let seen = finish(worker);
    assert_eq!(seen.code, Some(0), "{}", seen.stdout);
    assert!(
        seen.stdout.contains("native colour interactions complete"),
        "{}",
        seen.stdout
    );
    assert!(!seen.stdout.contains("ERROR"), "{}", seen.stdout);
}

fn a_fixture_scenario_time_bar_changes_speed_pause_and_captures_a_gap_drag() {
    let fixture = Fixture::new();
    let scenario = fixture.scenario_fixture();
    time_bar_witness::install_fixture_assets(&fixture.path(""), &fixture.path("assets"));
    let config_text = format!(
        "[window]\nbackend = \"native-metal\"\n\n[game]\nscenario = '{}'\nsaves = '{}'\n\n[frame]\nupdates_per_second = 60\n",
        scenario.display(),
        fixture.path("saves").display()
    );
    let script = format!(
        "{}\nwindow.on_opened(function() wait_for(HOLD) end)\n",
        time_bar_witness::script()
    );
    let config = fixture.windowed(&config_text, &script);
    TIME_BAR_CASE.store(true, Ordering::SeqCst);
    let args: Vec<&OsStr> = vec![OsStr::new("--config"), config.as_os_str()];
    let mut worker = start(&args);
    let markers = worker
        .report
        .parent()
        .expect("the worker marker directory")
        .to_path_buf();
    wait_for(
        &mut worker,
        "window: window opened",
        Duration::from_secs(30),
    );
    wait_for_drops(&worker);
    fixture.release();
    let within = Duration::from_secs(30);
    wait_for(&mut worker, "lua.ui: time-bar speed 3 load boxes 3", within);
    wait_for_marker(&markers.join("time-bar-speed3-paused"), within);
    fs::write(markers.join("time-bar-go"), "x").expect("release the fast-forward click");
    wait_for(&mut worker, "lua.ui: time-bar speed 4 load boxes 4", within);
    wait_for(
        &mut worker,
        "lua.ui: time-bar speed 4 running boxes 4",
        within,
    );
    wait_for(&mut worker, "lua.ui: time-bar box up", within);
    wait_for(&mut worker, "window: window closed", within);
    let seen = finish(worker);
    TIME_BAR_CASE.store(false, Ordering::SeqCst);
    assert_eq!(seen.code, Some(0), "{}", seen.stdout);
    time_bar_witness::validate(&seen.stdout)
        .unwrap_or_else(|error| panic!("{error}: {}", seen.stdout));
}

fn time_bar_output_assertion_rejects_the_capture_and_accepts_a_doctored_drag_offline() {
    time_bar_witness::captured_failure_and_doctored_output_are_checked_offline();
}

fn a_ui_hit_captures_a_click_while_an_outside_drag_pans_the_map() {
    let fixture = Fixture::new();
    let map = fixture.map_fixture();
    let config_text = format!(
        "[window]\nbackend = \"native-metal\"\n\n[map]\ndirectory = '{}'\n\n[frame]\nupdates_per_second = 60\n",
        map.display()
    );
    let body = r#"
local directory = assert(os.getenv('CK_WINDOWED_TEST_UI_POINTER'))
function startup()
render.set_hit("fixture_panel", {{x=0, y=0, width=40, height=40}})
local down, up, published = false, false, false
frame.on_update(function(update)
  if not published then
    published = true
    log.info("ui-hit-published")
  end
  for _, event in ipairs((update.pointer and update.pointer.events) or {}) do
    log.info("ui-pointer " .. event.kind .. " " .. (event.key or "false"))
    if event.kind == "down" and event.key == "fixture_panel" then down = true end
    if event.kind == "up" and event.key == "fixture_panel" then up = true end
  end
  if down and up then
    local marker = io.open(directory .. "/ui-click-received", "w")
    if marker then marker:write("x"); marker:close() end
  end
  local sidecar = io.open(assert(os.getenv('CK_MAP_TEST_CAMERA_OBSERVATION')), "r")
  if sidecar then
    local records = sidecar:read("*a")
    sidecar:close()
    local before = records:match("(camera [^\n]+)\n")
    local after = records:match("map%-drag%-dispatched\n.-(camera [^\n]+)\n")
    if before and after and before ~= after then window.close() end
  end
end)
window.on_opened(function() wait_for(HOLD) end)
window.open{title='UI pointer routing', width=400, height=240, clear={0,0,0}}
end
"#;
    let config = fixture.windowed(&config_text, body);
    UI_POINTER_CASE.store(true, Ordering::SeqCst);
    let args: Vec<&OsStr> = vec![OsStr::new("--config"), config.as_os_str()];
    let mut worker = start(&args);
    wait_for(
        &mut worker,
        "window: window opened",
        Duration::from_secs(30),
    );
    wait_for_drops(&worker);
    fixture.release();
    wait_for(
        &mut worker,
        "lua.ui: ui-hit-published",
        Duration::from_secs(30),
    );
    let markers = worker.report.parent().expect("worker scratch directory");
    fs::write(markers.join("ui-hit-go"), "x").expect("release the observed UI click");
    let seen = finish(worker);
    UI_POINTER_CASE.store(false, Ordering::SeqCst);
    assert_eq!(seen.code, Some(0), "{}", seen.stdout);
    assert_ui_pointer_streams(&seen, "native");
}

fn assert_ui_pointer_streams(seen: &Seen, backend: &str) {
    // The helper's sidecar is appended after process stdout. Its marker handshake guarantees the cross-stream order:
    // it injects the drag only after Lua observed down+up and wrote ui-click-received.
    ui_pointer_streams::validate_combined_output(&seen.stdout, backend)
        .unwrap_or_else(|error| panic!("{error}: {}", seen.stdout));
}

fn lat_lon_for_fixture_cell(x: i32, y: i32) -> (f64, f64) {
    let radius = 6_378_137.0_f64;
    let half = std::f64::consts::PI * radius;
    let x_metres = (f64::from(x) + 0.5) * 839.0;
    let y_metres = (f64::from(y) + 0.5) * 839.0;
    let longitude = ((x_metres - half) / radius).to_degrees();
    let latitude = 2.0 * ((half - y_metres) / radius).exp().atan() - std::f64::consts::FRAC_PI_2;
    (latitude.to_degrees(), longitude)
}

fn a_fixture_scenario_hover_delivers_a_place_name_and_nil_after_moving_away() {
    let fixture = Fixture::new();
    let scenario = fixture.location_scenario_fixture();
    let config_text = format!(
        "[window]\nbackend = \"native-metal\"\n\n[game]\nscenario = '{}'\nsaves = '{}'\n\n[map]\nscroll_points_per_step = 1\n\n[frame]\nupdates_per_second = 60\n",
        scenario.display(),
        fixture.path("saves").display()
    );
    let body = r"
local hovered, left = false, false
local hover_dir = os.getenv('CK_WINDOWED_TEST_MAP_HOVER')
game.on_hover(function(value)
  if value == nil then
    if hovered then left = true; log.info('hover nil') end
  else
    hovered = true
    log.info('hover-name ' .. value.id)
    local marker = io.open(hover_dir .. '/hover-received', 'w')
    if marker then marker:write('x'); marker:close() end
  end
end)
frame.on_update(function()
  if hovered and left then window.close() end
end)
window.on_opened(function() wait_for(HOLD) end)
window.open{title = 'map hover', width = 400, height = 240, clear = {0, 0, 0}}
";
    let config = fixture.windowed(&config_text, body);
    let seen = run_windowed(&fixture, &config, &[]);
    assert_eq!(seen.code, Some(0), "{}", seen.stdout);
    assert_in_order(
        &seen.stdout,
        &[
            "hover-name fixture_town",
            "hover nil",
            "window: window closed",
        ],
    );
}

fn a_fixture_marker_click_opens_a_place_window() {
    let fixture = Fixture::new();
    let config = map_selection_fixture(&fixture);
    let seen = run_windowed(&fixture, &config, &[]);
    assert_map_selection_output(&seen);
}

fn map_selection_fixture(fixture: &Fixture) -> PathBuf {
    time_bar_witness::install_fixture_assets(&fixture.path(""), &fixture.path("assets"));
    let scenario = fixture.location_scenario_fixture();
    let config_text = format!(
        "[window]\nbackend = \"native-metal\"\n\n[game]\nscenario = '{}'\nsaves = '{}'\n\n[map]\nscroll_points_per_step = 1\n\n[frame]\nupdates_per_second = 60\n",
        scenario.display(),
        fixture.path("saves").display()
    );
    fixture.windowed(&config_text, map_selection_fixture::body())
}

/// The Places window on a real window over the shipped map and places, without the economy: an injected click on `places` opens the
/// list of 125 places, an injected wheel over it scrolls it (the UI logs the scroll) and leaves the map camera alone, and an injected
/// click on a row opens the place window of the place under it.
fn a_places_click_opens_the_list_a_wheel_scrolls_it_and_a_row_click_opens_the_place_window() {
    let fixture = Fixture::new();
    let config = places_list_fixture(&fixture);
    let seen = run_windowed(&fixture, &config, &[]);
    assert_eq!(seen.code, Some(0), "{}", seen.stdout);
    places_list_witness::validate(&seen.stdout)
        .unwrap_or_else(|error| panic!("{error}: {}", seen.stdout));
}

fn places_list_fixture(fixture: &Fixture) -> PathBuf {
    time_bar_witness::install_fixture_assets(&fixture.path(""), &fixture.path("assets"));
    let scenario = places_list_witness::scenario(&fixture.path("assets"));
    let config_text =
        places_list_witness::config_text("native-metal", &scenario, &fixture.path("saves"));
    fixture.windowed(&config_text, &places_list_witness::script())
}

/// The judgment accepts the output a good run leaves (what the log and the driver's sidecar print, in that order).
fn places_list_output_assertion_accepts_a_captured_run_offline() {
    let output = "INFO  lua.ui: places window opened\nINFO  lua.ui: places list opened 95 items 13 rows\nINFO  lua.ui: places list geometry y=0 row_height=26 click_y=45\nINFO  lua.ui: places list s=16\nINFO  lua.ui: places list click row 3 visible 2\nINFO  lua.ui: place window expected Cluain Mhic Nóis\nINFO  lua.ui: place window opened Cluain Mhic Nóis\nINFO  lua.ui: location tab people: 1280\nINFO  lua.ui: place window closed\nINFO  lua.ui: places title clicked\nINFO  lua.ui: places window closed\nINFO  lua.ui: close requested by key\nINFO  window: window closed\ncamera 0 782598144 782598144\nbefore-list-scroll\nafter-list-scroll\n";
    places_list_witness::validate(output).unwrap_or_else(|error| panic!("{error}"));
    assert!(places_list_witness::validate("").is_err());
    let stale_row = output.replace("click row 3 visible 2", "click row 2 visible 2");
    assert!(places_list_witness::validate(&stale_row).is_err());
    let hidden_click = output.replace("13 rows", "1 rows");
    assert!(places_list_witness::validate(&hidden_click).is_err());
}

/// The map modes on a real window over the shipped map and places, without the economy: the shipped UI's two mode buttons' handlers are
/// pressed in turn (stockpile, yield, off, stockpile) a number of frames apart, each one reaching the host and the map lane and drawn
/// by the real presenter over the real map (no place is coloured), and the run closes normally.
fn switching_the_map_modes_draws_each_and_the_run_closes_normally() {
    let fixture = Fixture::new();
    let config = map_modes_fixture(&fixture);
    let seen = run_windowed(&fixture, &config, &[]);
    assert_eq!(seen.code, Some(0), "{}", seen.stdout);
    map_modes_witness::validate(&seen.stdout)
        .unwrap_or_else(|error| panic!("{error}: {}", seen.stdout));
}

fn map_modes_fixture(fixture: &Fixture) -> PathBuf {
    time_bar_witness::install_fixture_assets(&fixture.path(""), &fixture.path("assets"));
    let scenario = places_list_witness::scenario(&fixture.path("assets"));
    let config_text =
        places_list_witness::config_text("native-metal", &scenario, &fixture.path("saves"));
    fixture.windowed(&config_text, &map_modes_witness::script())
}

/// The judgment accepts the output a good run leaves, and refuses a run with a press missing or a refusal in it.
fn map_modes_output_assertion_accepts_a_captured_run_offline() {
    map_modes_witness::validate(map_modes_witness::CAPTURED)
        .unwrap_or_else(|error| panic!("{error}"));
    assert!(map_modes_witness::validate("").is_err());
    let refused = map_modes_witness::CAPTURED
        .replace("set_map_mode yield ok", "set_map_mode yield refused boom");
    assert!(map_modes_witness::validate(&refused).is_err());
    let unfinished = map_modes_witness::CAPTURED.replace("map modes done\n", "");
    assert!(map_modes_witness::validate(&unfinished).is_err());
}

/// The two witnesses' scenario has no economy: working out its opening takes most of the window tests' time limit in the test build.
fn assert_no_economy_opening(output: &str) {
    for line in ["economy start:", "opening readiness"] {
        assert!(
            !output.contains(line),
            "the start worked out an economy opening ({line:?})"
        );
    }
}

fn map_modes_fixture_starts_windowlessly_with_its_rooted_ui_library() {
    let fixture = Fixture::new();
    let config = map_modes_fixture(&fixture);
    let seen = run(&config, &["--headless"]);
    assert_eq!(seen.code, Some(0), "{}", seen.stdout);
    assert_no_economy_opening(&seen.stdout);
}

fn places_list_fixture_starts_windowlessly_with_its_rooted_ui_library() {
    let fixture = Fixture::new();
    let config = places_list_fixture(&fixture);
    let seen = run(&config, &["--headless"]);
    assert_eq!(seen.code, Some(0), "{}", seen.stdout);
    assert_no_economy_opening(&seen.stdout);
}

fn map_selection_fixture_starts_windowlessly_with_its_rooted_ui_library() {
    let fixture = Fixture::new();
    let config = map_selection_fixture(&fixture);
    let seen = run(&config, &["--headless"]);
    assert_eq!(seen.code, Some(0), "{}", seen.stdout);
}

fn assert_map_selection_output(seen: &Seen) {
    assert_eq!(seen.code, Some(0), "{}", seen.stdout);
    assert_in_order(
        &seen.stdout,
        &[
            "game_select fixture_town",
            // The panel's Location tab was given the clicked place's view: nobody lives in a fixture place.
            "location tab people: 0",
            "place window opened",
            "map marker drag opened nothing",
            "help window opened",
            "place window raised",
            "place window moved",
            "place window closed",
            "help window closed",
            "window: close requested",
            "window: window closed",
        ],
    );
    let observations: Vec<_> = seen.stdout.lines().collect();
    let before = observations
        .iter()
        .position(|line| *line == "before-title-drag")
        .expect("the driver recorded the start of the title drag");
    let after = observations
        .iter()
        .position(|line| *line == "after-title-drag")
        .expect("the driver recorded the end of the title drag");
    assert!(
        before < after,
        "title drag markers bracket the observation: {observations:?}"
    );
    assert!(
        !observations[before + 1..after]
            .iter()
            .any(|line| line.starts_with("camera ")),
        "a UI title drag does not change the map camera: {observations:?}"
    );
}

fn map_selection_output_assertion_accepts_the_captured_order_offline() {
    assert_map_selection_output(&Seen {
        code: Some(0),
        stdout: "game_select fixture_town\nlocation tab people: 0\nplace window opened\nmap marker drag opened nothing\nhelp window opened\nplace window raised\nplace window moved\nbefore-title-drag\nafter-title-drag\nplace window closed\nhelp window closed\nwindow: close requested\nwindow: window closed\n".into(),
    });
}

/// The simulation on a real window: the injected keys resume the game, pick speed 5, pan the map and then pause and quicksave
/// it, in that order (each batch is posted when the log shows the game has progressed, not after a delay). The daily records show the game ran, then stopped:
/// none follows the quicksave record, however long the window stays open afterwards.
fn a_fixture_scenario_resumes_picks_a_speed_pans_pauses_and_saves_from_marked_keys_and_closes_normally()
 {
    let fixture = Fixture::new();
    let scenario = fixture.scenario_fixture();
    let config_text = format!(
        "[window]\nbackend = \"native-metal\"\n\n[game]\nscenario = '{}'\nsaves = '{}'\n\n[frame]\nupdates_per_second = 60\n\n[log.categories]\nmetrics = \"debug\"\nsim = \"debug\"\n",
        scenario.display(),
        fixture.path("saves").display()
    );
    // After the test has seen the quicksave it writes `settled`; the window then runs 120 more updates (about two seconds,
    // a day and more at speed 5 each 140 ms) and closes. A game that had not paused would log more days in that time.
    let body = format!(
        r"
local SETTLED = {}
local function exists(path)
  local file = io.open(path, 'r')
  if file then file:close() return true end
  return false
end
function startup()
  local after = 0
  frame.on_update(function()
    if exists(SETTLED) then
      after = after + 1
      if after >= 120 then window.close() end
    end
  end)
  window.on_opened(function() wait_for(HOLD) end)
  window.open{{title = 'time controls', width = 400, height = 240, clear = {{0, 0, 0}}}}
end
",
        lua_path(&fixture.path("settled"))
    );
    let config = fixture.windowed(&config_text, &body);
    let mut args: Vec<&OsStr> = vec![OsStr::new("--config"), config.as_os_str()];
    args.extend(["--seed", "42"].map(OsStr::new));
    let mut worker = start(&args);
    let markers = worker
        .report
        .parent()
        .expect("the report's directory")
        .to_path_buf();
    wait_for(
        &mut worker,
        "window: window opened",
        Duration::from_secs(30),
    );
    wait_for_drops(&worker);
    fixture.release();
    // The keys are posted in batches as the log shows the game progress: Space and Digit5 first, then (after two whole days)
    // a pan, then (after another day) Space and F5.
    wait_for(&mut worker, "sim: 0768-01-03", Duration::from_secs(60));
    fs::write(markers.join("pan"), "x").expect("the pan marker");
    wait_for(&mut worker, "sim: 0768-01-04", Duration::from_secs(60));
    fs::write(markers.join("pause"), "x").expect("the pause marker");
    wait_for(&mut worker, "sim: saved", Duration::from_secs(60));
    fs::write(fixture.path("settled"), "x").expect("the settled marker");
    let seen = finish(worker);
    assert_eq!(seen.code, Some(0), "{}", seen.stdout);
    assert_in_order(
        &seen.stdout,
        &[
            "runtime: window: native-metal",
            "sim: new game, seed 000000000000002a, start seed 0000000000000300",
            "sim: snapshot 0768-01-01 00:00 speed 1 paused (load)",
            "window: window opened",
            "sim: snapshot 0768-01-01 00:00 speed 1 running",
            "sim: snapshot 0768-01-01 00:00 speed 5 running",
            "sim: 0768-01-01",
            "sim: snapshot 0768-01-04",
            "speed 5 paused (player)",
            "sim: saved",
            "window: window closed",
            "runtime: shutdown complete",
        ],
    );
    // The game ran for at least a day and a half, and no day record follows the quicksave.
    let (before_save, after_save) = seen
        .stdout
        .split_once("sim: saved")
        .expect("the quicksave record");
    assert!(count(before_save, "sim: 0768-01-") >= 2, "{}", seen.stdout);
    assert_eq!(count(after_save, "sim: 0768-01-"), 0, "{}", seen.stdout);
    assert!(fixture.has("saves/quicksave.cksave"), "{}", seen.stdout);
    // The held pan changed the camera, as the map controller observed it.
    assert!(
        seen.stdout.lines().any(|line| line.starts_with("camera ")),
        "{}",
        seen.stdout
    );
    // The run's frame timing, from the existing per-frame records: recorded in the test output, not gated.
    let timing = seen
        .stdout
        .lines()
        .find(|line| line.contains("metrics: run: frames="))
        .unwrap_or_else(|| panic!("no run timing record:\n{}", seen.stdout));
    println!("native-metal 60 fps record: {timing}");
    assert!(
        !seen.stdout.contains("ERROR") && !seen.stdout.contains("incomplete"),
        "{}",
        seen.stdout
    );
}

/// Writes the next key file (`<order>.key`, `<hex code>:<characters>`) the worker's key poll taps.
fn press(markers: &Path, order: u32, code: u16, characters: &str) {
    fs::write(
        markers.join(format!("{order:03}.key")),
        format!("{code:x}:{characters}"),
    )
    .expect("a key file");
}

/// Presses a key and leaves it down (`D<hex>:<characters>`), as the worker's key poll reads it.
fn hold(markers: &Path, order: u32, code: u16, characters: &str) {
    fs::write(
        markers.join(format!("{order:03}.key")),
        format!("D{code:x}:{characters}"),
    )
    .expect("a key file");
}

/// Lets a held key up (`U<hex>:`).
fn release_key(markers: &Path, order: u32, code: u16) {
    fs::write(
        markers.join(format!("{order:03}.key")),
        format!("U{code:x}:"),
    )
    .expect("a key file");
}

/// The camera records the worker's observation file holds now.
fn camera_records(worker: &Worker) -> usize {
    let path = worker
        .map_camera_observation
        .clone()
        .expect("the case observes the map camera");
    held_pipe::cameras(&fs::read_to_string(path).unwrap_or_default()).len()
}

/// Waits until the camera records written **after** the first `baseline` ones satisfy `ready`. The observation file is the worker's
/// own and starts empty; a camera record is appended only when a tick's input changed the camera. The baseline is taken once the log
/// shows the UI is held (a delivery has happened, and the tick that precedes every update in a pass has already run), so only the
/// keys this case injects can add records after it.
fn wait_for_camera(
    worker: &Worker,
    within: Duration,
    baseline: usize,
    what: &str,
    ready: impl Fn(&[(i64, i64, i64)]) -> bool,
) {
    let path = worker
        .map_camera_observation
        .clone()
        .expect("the case observes the map camera");
    let give_up = Instant::now() + within;
    loop {
        let text = fs::read_to_string(&path).unwrap_or_default();
        let cameras = held_pipe::cameras(&text);
        if ready(&cameras[baseline.min(cameras.len())..]) {
            return;
        }
        assert!(Instant::now() < give_up, "{what}; observed:\n{text}");
        thread::sleep(Duration::from_millis(5));
    }
}

/// A UI VM held in its `frame_update` callback does not stop the map: the camera moves under held pan keys while the callback is
/// blocked reading a named pipe, a further key with a known transition is injected, and after the supervisor's release the UI logs
/// every transition injected during the hold, exactly once and in order. The pipe never blocks the supervisor (`tests/held_pipe`).
#[expect(
    clippy::too_many_lines,
    reason = "the script, the keys in the order the camera releases them and the checks read best in one run"
)]
fn a_held_ui_does_not_stop_the_map_and_gets_every_transition_after_the_release() {
    let fixture = Fixture::new();
    let map = fixture.map_fixture();
    let pipe = held_pipe::HeldPipe::create(fixture.path("held.fifo")).expect("the held pipe");
    let config_text = format!(
        "[window]\nbackend = \"native-metal\"\n\n[map]\ndirectory = '{}'\n\n[frame]\nupdates_per_second = 60\n\n[input.bindings]\nui_marker = [\"KeyM\"]\n",
        map.display()
    );
    let body = format!(
        r"
local START = {}
local SETTLED = {}
local FIFO = {}
local function exists(path)
  local file = io.open(path, 'r')
  if file then file:close() return true end
  return false
end
function startup()
  local holding = false
  local after = 0
  frame.on_update(function(f)
    for _, t in ipairs(f.transitions) do log.info('transition ' .. t.action .. ' ' .. t.kind) end
    if not holding and exists(START) then
      holding = true
      log.info('holding')
      local pipe = io.open(FIFO, 'r')
      local line = pipe:read('l')
      pipe:close()
      log.info('released ' .. tostring(line))
    end
    if exists(SETTLED) then
      after = after + 1
      if after >= 30 then window.close() end
    end
  end)
  window.on_opened(function() wait_for(HOLD) end)
  window.open{{title = 'held ui', width = 400, height = 240, clear = {{0, 0, 0}}}}
end
",
        lua_path(&fixture.path("start")),
        lua_path(&fixture.path("settled")),
        lua_path(pipe.path())
    );
    let config = fixture.windowed(&config_text, &body);
    let args: Vec<&OsStr> = vec![OsStr::new("--config"), config.as_os_str()];
    let worker = start(&args);
    let markers = worker
        .report
        .parent()
        .expect("the report's directory")
        .to_path_buf();
    let mut case = held_pipe::HeldCase::new(pipe, worker);
    let within = Duration::from_secs(60);
    wait_for(
        case.worker(),
        "window: window opened",
        Duration::from_secs(30),
    );
    wait_for_drops(case.worker());
    fixture.release();
    // The start marker: the next delivery holds the UI VM on the pipe.
    fs::write(fixture.path("start"), "x").expect("the start marker");
    wait_for(case.worker(), "lua.ui: holding", within);
    // Only camera records written from here on count: the baseline is the records already in the file.
    let baseline = camera_records(case.worker());
    // While the UI is held: a pan key goes down, and the camera must move.
    hold(&markers, 1, 0x7B, ""); // ArrowLeft down
    wait_for_camera(
        case.worker(),
        within,
        baseline,
        "the camera did not move under the held pan while the UI was held",
        |cameras| !cameras.is_empty(),
    );
    release_key(&markers, 2, 0x7B);
    // A further key with a known transition, then a pan the other way: the camera moving back proves that the tick took the earlier
    // keys of the same ordered stream, with the UI still held.
    press(&markers, 3, 0x2e, "m"); // KeyM: the bound `ui_marker` press and release
    hold(&markers, 4, 0x7C, ""); // ArrowRight down
    wait_for_camera(
        case.worker(),
        within,
        baseline,
        "the camera did not move back under the second pan while the UI was held",
        |cameras| cameras.windows(2).any(|pair| pair[1].1 > pair[0].1),
    );
    release_key(&markers, 5, 0x7C);
    // The release: one line into the pipe. The callback returns, and the later deliveries log what the hold stashed.
    assert!(case.pipe().release(), "the release line was written");
    wait_for(case.worker(), "lua.ui: released go", within);
    wait_for(
        case.worker(),
        "lua.ui: transition move_right release",
        within,
    );
    fs::write(fixture.path("settled"), "x").expect("the settled marker");
    let seen = finish(case.take_worker());
    assert_eq!(seen.code, Some(0), "{}", seen.stdout);
    let held_at = seen.stdout.find("lua.ui: holding").expect("holding");
    let released_at = seen.stdout.find("lua.ui: released go").expect("released");
    assert!(held_at < released_at, "{}", seen.stdout);
    let transitions: Vec<(usize, &str)> = seen
        .stdout
        .match_indices("lua.ui: transition ")
        .map(|(at, found)| {
            let rest = &seen.stdout[at + found.len()..];
            (at, rest.lines().next().unwrap_or(""))
        })
        .collect();
    assert_eq!(
        transitions
            .iter()
            .map(|(_, text)| *text)
            .collect::<Vec<_>>(),
        [
            "map_pan_left press",
            "move_left press",
            "map_pan_left release",
            "move_left release",
            "ui_marker press",
            "ui_marker release",
            "map_pan_right press",
            "move_right press",
            "map_pan_right release",
            "move_right release",
        ],
        "every transition injected during the hold, once and in order: {}",
        seen.stdout
    );
    assert!(
        transitions.iter().all(|(at, _)| *at > released_at),
        "none was delivered before the release: {}",
        seen.stdout
    );
    assert!(
        !seen.stdout.contains("ERROR") && !seen.stdout.contains("incomplete"),
        "{}",
        seen.stdout
    );
}

/// The early-failure witness (supervisor side only): a worker whose UI script fails at load exits before it ever opens the pipe.
/// The supervisor's release returns at once, the worker is reaped with its failure reported, both descriptors close, the FIFO is
/// removed, and the case ends well within its deadline.
fn a_worker_that_fails_before_opening_the_pipe_is_released_reaped_and_removed_at_once() {
    let started = Instant::now();
    let fixture = Fixture::new();
    let pipe = held_pipe::HeldPipe::create(fixture.path("held.fifo")).expect("the held pipe");
    let path = pipe.path().to_path_buf();
    let config = fixture.windowed(
        "[window]\nbackend = \"native-metal\"\n",
        "error('the held-ui fixture fails at load')\n",
    );
    let args: Vec<&OsStr> = vec![OsStr::new("--config"), config.as_os_str()];
    let mut case = held_pipe::HeldCase::new(pipe, start(&args));
    let asked = Instant::now();
    assert!(case.pipe().release(), "the first release writes the line");
    assert!(
        asked.elapsed() < Duration::from_secs(1),
        "the release returned at once, though the worker never opened the pipe"
    );
    assert!(
        !case.pipe().release(),
        "the release is written at most once"
    );
    assert!(case.pipe().was_released());
    let seen = case
        .take_worker()
        .live
        .finish()
        .unwrap_or_else(|error| panic!("{error}"));
    assert_ne!(seen.code, Some(0), "{}", seen.stdout);
    assert!(
        seen.stdout.contains("the held-ui fixture fails at load"),
        "the failure is reported: {}",
        seen.stdout
    );
    assert!(path.exists(), "the FIFO is still there until the case ends");
    drop(case);
    assert!(!path.exists(), "the FIFO was removed");
    assert!(
        started.elapsed() < DEADLINE / 2,
        "the case ended well within its deadline: {:?}",
        started.elapsed()
    );
}

/// The time the UI VM hears of on a real window, with each key posted once the log shows the one before took effect: the first
/// `game_time` is the start state, Digit3 while paused delivers the new speed with no tick advanced, Space runs and delivers each
/// hour, Space again pauses, a quicksave delivers the cleared unsaved flag, and a quickload at the same hour delivers one more
/// time (the reason `load`). The script logs every `game_time`; after the load, once paused or idle nothing more arrives.
#[expect(
    clippy::too_many_lines,
    reason = "the script, the keys in the order the log releases them and the checks read best in one run"
)]
fn a_fixture_scenarios_time_callback_follows_speed_pause_and_load_one_delivery_each() {
    let fixture = Fixture::new();
    let scenario = fixture.scenario_fixture();
    let config_text = format!(
        "[window]\nbackend = \"native-metal\"\n\n[game]\nscenario = '{}'\nsaves = '{}'\n\n[frame]\nupdates_per_second = 60\n",
        scenario.display(),
        fixture.path("saves").display()
    );
    let body = format!(
        r"
local SETTLED = {}
local function exists(path)
  local file = io.open(path, 'r')
  if file then file:close() return true end
  return false
end
function startup()
  local after = 0
  frame.on_update(function()
    if exists(SETTLED) then
      after = after + 1
      if after >= 60 then window.close() end
    end
  end)
  local past_three = false
  game.on_time(function(t)
    log.info(string.format('time %d %02d speed %d paused %s unsaved %s', t.day, t.hour, t.speed, tostring(t.paused), tostring(t.unsaved)))
    -- Latest wins, so a slow pass may skip an hour: the test waits for this, not for one exact hour.
    if not t.paused and (t.day > 1 or t.hour >= 3) and not past_three then
      past_three = true
      log.info('running past hour three')
    end
  end)
  window.on_opened(function() wait_for(HOLD) end)
  window.open{{title = 'time', width = 400, height = 240, clear = {{0, 0, 0}}}}
end
",
        lua_path(&fixture.path("settled"))
    );
    let config = fixture.windowed(&config_text, &body);
    let mut args: Vec<&OsStr> = vec![OsStr::new("--config"), config.as_os_str()];
    args.extend(["--seed", "42"].map(OsStr::new));
    let mut worker = start(&args);
    let markers = worker
        .report
        .parent()
        .expect("the report's directory")
        .to_path_buf();
    wait_for(
        &mut worker,
        "window: window opened",
        Duration::from_secs(30),
    );
    wait_for_drops(&worker);
    fixture.release();
    let within = Duration::from_secs(60);
    // The start state, paused with the reason `load`.
    wait_for(
        &mut worker,
        "lua.ui: time 1 00 speed 1 paused load unsaved false",
        within,
    );
    // Digit3 while paused: a new delivery, the same hour.
    press(&markers, 1, 0x14, "3");
    wait_for(
        &mut worker,
        "lua.ui: time 1 00 speed 3 paused load unsaved false",
        within,
    );
    // Space runs the game. Latest wins, so no particular running hour is waited for: the script says when the game has run past
    // hour three.
    press(&markers, 2, 0x31, " ");
    wait_for(&mut worker, "lua.ui: running past hour three", within);
    // Space pauses and marks the game unsaved. The paused callback is observed before the quicksave.
    press(&markers, 3, 0x31, " ");
    wait_for(&mut worker, "speed 3 paused player unsaved true", within);
    press(&markers, 4, 0x60, "");
    wait_for(&mut worker, "sim: saved", within);
    // Wait for the actual saved-state callback before quickload; the save log precedes its publication.
    wait_for(&mut worker, "speed 3 paused player unsaved false", within);
    press(&markers, 5, 0x65, "");
    wait_for(&mut worker, "sim: loaded", within);
    wait_for(&mut worker, "speed 1 paused load unsaved false\n", within);
    fs::write(fixture.path("settled"), "x").expect("the settled marker");
    let seen = finish(worker);
    assert_eq!(seen.code, Some(0), "{}", seen.stdout);
    let times: Vec<&str> = seen
        .stdout
        .lines()
        .filter_map(|line| line.split_once("lua.ui: time ").map(|(_, rest)| rest))
        .collect();
    assert!(times.len() >= 6, "{times:?}");
    assert_eq!(
        times[..2],
        [
            "1 00 speed 1 paused load unsaved false",
            "1 00 speed 3 paused load unsaved false"
        ]
    );
    // Latest wins: a slow pass may skip hours, and at speed 3 a game day is one real second, so a delayed pass may even cross
    // midnight. The running lines are checked to be running at speed 3 and to go forward by the whole date, `day * 24 + hour`.
    let running = &times[2..times.len() - 3];
    assert!(!running.is_empty(), "{times:?}");
    let stamp = |line: &str| -> u32 {
        let mut fields = line.split(' ');
        let mut number = || -> u32 { fields.next().expect("a field").parse().expect("a number") };
        let day = number();
        let hour = number();
        day * 24 + hour
    };
    let stamps: Vec<u32> = running
        .iter()
        .map(|line| {
            assert!(
                line.ends_with("speed 3 paused false unsaved true")
                    || line.ends_with("speed 3 paused false unsaved false"),
                "{line}"
            );
            stamp(line)
        })
        .collect();
    assert!(
        stamps.windows(2).all(|pair| pair[0] < pair[1]),
        "{stamps:?}"
    );
    assert!(
        stamps.last().is_some_and(|last| *last >= 24 + 3),
        "{stamps:?}"
    );
    // Then exactly three deliveries more and no continuous delivery after them: pause, save and load. They share the actual
    // paused timestamp, not a day or hour fixed in advance; only the save clears unsaved, and load resets speed and reason.
    let load = times[times.len() - 1];
    let saved = times[times.len() - 2];
    let paused = times[times.len() - 3];
    let (date, _) = paused.split_once(" speed ").expect("a speed");
    assert_eq!(paused, format!("{date} speed 3 paused player unsaved true"));
    assert_eq!(saved, format!("{date} speed 3 paused player unsaved false"));
    assert_eq!(load, format!("{date} speed 1 paused load unsaved false"));
    assert!(
        stamps.last().is_some_and(|last| *last <= stamp(paused)),
        "{stamps:?} then {paused}"
    );
    assert!(
        !seen.stdout.contains("ERROR") && !seen.stdout.contains("incomplete"),
        "{}",
        seen.stdout
    );
}

fn a_window_opened_and_closed_by_the_script_exits_0_and_both_shutdowns_follow_the_close() {
    let fixture = Fixture::new();
    let config = fixture.native(
        "window.open{title='close me', width=200, height=150, clear={0.2, 0.3, 0.4}}\nwindow.on_opened(function() wait_for(HOLD) window.close() end)",
    );
    let seen = run_windowed(&fixture, &config, &[]);
    assert_eq!(seen.code, Some(0), "{}", seen.stdout);
    assert_in_order(
        &seen.stdout,
        &[
            "runtime: window: native-metal",
            "runtime: start-up complete",
            "window: window opened",
            "window: window closed",
            "runtime: shutdown complete",
        ],
    );
    assert_between(
        &seen.stdout,
        "window: window closed",
        "runtime: shutdown complete",
        &["ui shutdown", "gameplay shutdown"],
    );
    assert!(
        fixture.has("ui_shutdown") && fixture.has("gameplay_shutdown"),
        "both shutdown() ran"
    );
    assert_eq!(count(&seen.stdout, "window: window opened"), 1);
    assert!(!seen.stdout.contains("ERROR"), "{}", seen.stdout);
}

fn sigterm_after_window_opened_shuts_down_cleanly_and_exits_143() {
    let fixture = Fixture::new();
    let config =
        fixture.native("window.open{title='wait', width=200, height=150, clear={0, 0, 0}}");
    let mut live = start(&[OsStr::new("--config"), config.as_os_str()]);
    wait_for(&mut live, "window: window opened", Duration::from_secs(30));
    wait_for_drops(&live);
    signal(&mut live, libc::SIGTERM);
    let seen = finish(live);
    assert_eq!(seen.code, Some(143), "{}", seen.stdout);
    assert_in_order(
        &seen.stdout,
        &[
            "window: window opened",
            "received SIGTERM, quitting",
            "window: window closed",
            "runtime: shutdown complete",
        ],
    );
    assert!(fixture.has("ui_shutdown") && fixture.has("gameplay_shutdown"));
}

/// The ui body of the late-failure cases: closes the window, waits on the gate file, then raises.
fn late_failure_body(gate: &Path) -> String {
    format!(
        "window.open{{title='late', width=200, height=150, clear={{0, 0, 0}}}}\n\
         window.on_opened(function()\n  wait_for(HOLD)\n  window.close()\n  wait_for({})\n  error('late callback failure')\nend)",
        lua_path(gate)
    )
}

fn a_callback_failing_within_the_drain_after_the_close_exits_1_with_its_traceback() {
    let fixture = Fixture::new();
    let gate = fixture.path("gate");
    let config = fixture.native(&late_failure_body(&gate));
    let mut live = start(&[OsStr::new("--config"), config.as_os_str()]);
    wait_for(&mut live, "window: window opened", Duration::from_secs(30));
    wait_for_drops(&live);
    fixture.release();
    wait_for(&mut live, "window: window closed", Duration::from_secs(30));
    // Released well within the 1 s drain.
    fs::write(&gate, "x").expect("the gate file");
    let seen = finish(live);
    assert_eq!(seen.code, Some(1), "{}", seen.stdout);
    assert_in_order(
        &seen.stdout,
        &[
            "window: window closed",
            "run failed: ui callback opened failed: ",
            "late callback failure",
            "stack traceback",
            "runtime: shutdown complete",
        ],
    );
    // The fixture's own callback ended within the drain. A close request the owner's Escape queued behind
    // it (declined by the fixture) is not this test's business: only the fixture's own warning is looked for.
    assert!(
        !seen
            .stdout
            .contains("ui callback opened still running at shutdown"),
        "{}",
        seen.stdout
    );
    assert_eq!(count(&seen.stdout, "run failed:"), 1, "{}", seen.stdout);
}

fn a_callback_held_beyond_the_drain_and_failing_in_the_stop_phase_still_exits_1_with_its_traceback()
{
    let fixture = Fixture::new();
    let gate = fixture.path("gate");
    let config = fixture.native(&late_failure_body(&gate));
    let mut live = start(&[OsStr::new("--config"), config.as_os_str()]);
    wait_for(&mut live, "window: window opened", Duration::from_secs(30));
    wait_for_drops(&live);
    fixture.release();
    // The drain gives up after 1 s and warns; only then is the callback released, in the stop phase.
    wait_for(
        &mut live,
        "ui callback opened still running at shutdown",
        Duration::from_secs(30),
    );
    fs::write(&gate, "x").expect("the gate file");
    let seen = finish(live);
    assert_eq!(seen.code, Some(1), "{}", seen.stdout);
    assert_in_order(
        &seen.stdout,
        &[
            "window: window closed",
            "ui callback opened still running at shutdown",
            "run failed: ui callback opened failed: ",
            "late callback failure",
            "stack traceback",
        ],
    );
    assert_eq!(
        count(&seen.stdout, "run failed:"),
        1,
        "one record: {}",
        seen.stdout
    );
    // Exactly the fixture's own warning. A real Escape queued behind the held callback adds a legitimate
    // `close_request` warning of its own (declined by the fixture), which is tolerated, not counted.
    assert_eq!(
        count(&seen.stdout, "ui callback opened still running at shutdown"),
        1,
        "{}",
        seen.stdout
    );
    assert!(
        count(&seen.stdout, "still running at shutdown") >= 1,
        "{}",
        seen.stdout
    );
}

fn an_error_in_on_opened_logs_its_traceback_closes_the_window_and_exits_1() {
    let fixture = Fixture::new();
    let config = fixture.native(
        "window.open{title='boom', width=200, height=150, clear={0, 0, 0}}\nwindow.on_opened(function() wait_for(HOLD) error('opened exploded') end)",
    );
    let seen = run_windowed(&fixture, &config, &[]);
    assert_eq!(seen.code, Some(1), "{}", seen.stdout);
    assert_eq!(count(&seen.stdout, "run failed:"), 1, "{}", seen.stdout);
    assert_in_order(
        &seen.stdout,
        &[
            "window: window closed",
            "run failed: ui callback opened failed: ",
            "opened exploded",
            "stack traceback",
            "runtime: shutdown complete",
        ],
    );
    assert_between(
        &seen.stdout,
        "window: window closed",
        "runtime: shutdown complete",
        &["ui shutdown", "gameplay shutdown"],
    );
    assert!(fixture.has("ui_shutdown") && fixture.has("gameplay_shutdown"));
}

/// A script that exercises the window API's errors and logs each message, then closes a window if there
/// is one. The same file runs windowed and headless.
const CHECKS: &str = r"
local function check(name, call)
  local ok, err = pcall(call)
  if ok then
    log.info('check ' .. name .. ': ok')
  else
    log.info('check ' .. name .. ': ' .. (tostring(err):match('^[^\n]*')))
  end
end
check('size', function() window.open{title='t', width=0, height=10, clear={0, 0, 0}} end)
check('colour', function() window.open{title='t', width=10, height=10, clear={0, 0, 1/0}} end)
check('first', function() window.open{title='t', width=200, height=150, clear={0, 0, 0}} end)
check('second', function() window.open{title='t', width=200, height=150, clear={0, 0, 0}} end)
window.on_opened(function() wait_for(HOLD) window.close() end)
";

/// The `check` records of a run.
fn checks(text: &str) -> Vec<String> {
    text.lines()
        .filter_map(|line| line.split_once("check ").map(|(_, rest)| rest.to_owned()))
        .collect()
}

fn the_same_script_gives_the_same_errors_headless_and_windowed_and_headless_logs_one_ignored_record()
 {
    let headless = Fixture::new();
    let config = headless.windowed("", CHECKS);
    let seen = run(&config, &[]);
    assert_eq!(seen.code, Some(0), "{}", seen.stdout);
    assert!(
        seen.stdout.contains("runtime: window: none (headless)"),
        "{}",
        seen.stdout
    );
    assert_eq!(
        count(&seen.stdout, "window: window.open ignored: headless run"),
        1,
        "one record: {}",
        seen.stdout
    );
    assert!(
        !seen.stdout.contains("window opened"),
        "no window: {}",
        seen.stdout
    );
    let headless_checks = checks(&seen.stdout);
    assert_eq!(headless_checks.len(), 4, "{headless_checks:?}");

    let windowed = Fixture::new();
    let config = windowed.native(CHECKS);
    let seen = run_windowed(&windowed, &config, &[]);
    assert_eq!(seen.code, Some(0), "{}", seen.stdout);
    assert_eq!(
        checks(&seen.stdout),
        headless_checks,
        "the same Lua errors, windowed and headless"
    );
    assert!(
        headless_checks[0].contains("width 0 is not from 1 to 16384"),
        "{headless_checks:?}"
    );
    assert!(
        headless_checks[1].contains("colour component 2 is not finite"),
        "{headless_checks:?}"
    );
    assert_eq!(headless_checks[2], "first: ok");
    assert!(
        headless_checks[3].contains("the window was already opened"),
        "{headless_checks:?}"
    );
}

/// A copy of the shipped `config/` and `scripts/` in a scratch directory.
fn shipped(fixture: &Fixture) -> PathBuf {
    fn copy_tree(from: &Path, to: &Path) {
        fs::create_dir_all(to).expect("a directory");
        for entry in fs::read_dir(from).expect("a readable directory") {
            let entry = entry.expect("an entry");
            let target = to.join(entry.file_name());
            if entry.file_type().expect("a file type").is_dir() {
                copy_tree(&entry.path(), &target);
            } else {
                fs::copy(entry.path(), &target).expect("a copied file");
            }
        }
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let tree = fixture.path("tree");
    copy_tree(&root.join("config"), &tree.join("config"));
    copy_tree(&root.join("scripts"), &tree.join("scripts"));
    tree.join("config/codekarl.toml")
}

fn the_shipped_configuration_runs_headless_with_the_window_call_ignored() {
    let fixture = Fixture::new();
    let config = shipped(&fixture);
    let seen = run(&config, &["--headless"]);
    assert_eq!(seen.code, Some(0), "{}", seen.stdout);
    assert!(
        seen.stdout.contains("runtime: window: none (headless)"),
        "{}",
        seen.stdout
    );
    assert_eq!(
        count(&seen.stdout, "window.open ignored: headless run"),
        1,
        "{}",
        seen.stdout
    );
    assert!(!seen.stdout.contains("ERROR"), "{}", seen.stdout);
}

fn the_demonstration_configurations_load_and_run_headless() {
    for name in ["demo-decline", "demo-callback-error", "demo-scene"] {
        let fixture = Fixture::new();
        let root = shipped(&fixture);
        let config = root.with_file_name(format!("{name}.toml"));
        let seen = run(&config, &["--headless"]);
        assert_eq!(seen.code, Some(0), "{name}: {}", seen.stdout);
        assert!(
            seen.stdout.contains("window.open ignored: headless run"),
            "{name}: {}",
            seen.stdout
        );
    }
}

/// The reverse override (builds with both features): `--backend native-metal` over a configuration that
/// names `glfw-vulkan` opens the **native** window, so this case is native coverage, run by the native
/// window group and never by a Vulkan-only plan.
#[cfg(feature = "vulkan")]
fn backend_native_metal_over_a_glfw_vulkan_configuration_opens_the_native_window() {
    let fixture = Fixture::new();
    let config = fixture.windowed(
        "[window]\nbackend = \"glfw-vulkan\"\n",
        "window.open{title='native over vulkan', width=200, height=150, clear={0.2, 0.3, 0.4}}\nwindow.on_opened(function() wait_for(HOLD) window.close() end)",
    );
    let seen = run_windowed(&fixture, &config, &["--backend", "native-metal"]);
    assert_eq!(seen.code, Some(0), "{}", seen.stdout);
    assert_in_order(
        &seen.stdout,
        &[
            "runtime: window: native-metal",
            "window: window opened",
            "window: window closed",
            "runtime: shutdown complete",
        ],
    );
    assert!(
        !seen.stdout.contains("glfw-vulkan"),
        "the GLFW path was not opened: {}",
        seen.stdout
    );
    assert!(!seen.stdout.contains("ERROR"), "{}", seen.stdout);
}

// ---------------------------------------------------------------------------------------------
// Worker and binary equivalence, signals in typing workers
// ---------------------------------------------------------------------------------------------

/// Runs a (non-window) command to its end under the supervisor ([`Supervised::spawn_split`]): a whole-process
/// deadline, one cleanup on every path (the process killed and reaped with a bounded poll, both readers visited
/// against one grace, a reader that does not end reported and kept in the leak registry) and the two streams as
/// separate raw bytes.
fn captured(command: &mut Command) -> Split {
    Supervised::spawn_split(command, Duration::from_secs(30))
        .and_then(Supervised::finish_split)
        .unwrap_or_else(|error| panic!("{error}"))
}

/// The supervisor's raw split capture keeps the streams apart and byte for byte (a non-UTF-8 byte included). The
/// error paths (a deadline with a separately held pipe, kill and poll failures, read errors, partial spawns,
/// unwinds) are the supervisor tests' (`src/boundary.rs`), which run without a window.
fn the_split_capture_keeps_the_streams_apart_and_byte_for_byte() {
    let mut both = Command::new("sh");
    both.args(["-c", "printf 'out\\377'; printf 'err' >&2; exit 3"]);
    let seen = captured(&mut both);
    assert_eq!(seen.stdout, [b'o', b'u', b't', 0xff]);
    assert_eq!(seen.stderr, b"err");
    assert_eq!(seen.code, Some(3));
}

/// For `--help`, `--version`, an unknown option, a missing configuration and an application argument equal to the
/// worker's own flag, the worker and the shipped binary give byte-identical stdout and stderr and the same exit
/// status: the library never sees the worker's prefix, and it is the same code.
fn the_worker_and_the_binary_give_byte_identical_output() {
    let missing = "/nonexistent/ck131/missing.toml";
    let argument_lists: [&[&str]; 5] = [
        &["--help"],
        &["--version"],
        &["--bogus-option"],
        &["--config", missing],
        // A case argument equal to the worker's flag text, after the worker's own prefix, is an ordinary
        // (unknown-option) argument to the application.
        &[WORKER_FLAG],
    ];
    let exe = env::current_exe().expect("this executable's path");
    for arguments in argument_lists {
        let scratch = Scratch::new();
        let binary = captured(Command::new(BINARY).args(arguments));
        let worker = captured(
            Command::new(&exe)
                .arg(WORKER_FLAG)
                .arg(mode().word())
                .arg(scratch.0.join("report"))
                .args(arguments),
        );
        assert_eq!(
            worker.stdout,
            binary.stdout,
            "{arguments:?}: stdout differs:\nworker: {}\nbinary: {}",
            String::from_utf8_lossy(&worker.stdout),
            String::from_utf8_lossy(&binary.stdout)
        );
        assert_eq!(
            worker.stderr, binary.stderr,
            "{arguments:?}: stderr differs"
        );
        assert_eq!(
            worker.code, binary.code,
            "{arguments:?}: exit status differs"
        );
    }
    // The flag text really is an unknown-option failure, in both.
    let flag = captured(Command::new(BINARY).arg(WORKER_FLAG));
    assert_eq!(flag.code, Some(1));
    assert!(String::from_utf8_lossy(&flag.stdout).contains("unknown arguments"));
}

/// A second `SIGTERM` while the first one's shutdown is still running ends the worker at once with status 3
/// (the existing immediate exit), also in a typing run.
fn two_sigterms_end_the_worker_at_once_with_3() {
    let fixture = Fixture::new();
    let gate = fixture.path("never");
    let ui = format!(
        "{LUA_HELPERS}\n{DECLINE}\nwindow.open{{title='second', width=200, height=150, clear={{0, 0, 0}}}}\nfunction shutdown()\n  log.info('ui shutdown waiting')\n  wait_for({})\nend\n",
        lua_path(&gate)
    );
    let ui = fixture.scratch.file("ui.lua", &ui);
    let config = fixture.scratch.file(
        "config.toml",
        &format!(
            "[log]\ntimestamps = false\ncolour = \"never\"\n\n[window]\nbackend = \"native-metal\"\n\n[lua.ui]\nentry = '{}'\n",
            ui.display()
        ),
    );
    let mut worker = start(&[OsStr::new("--config"), config.as_os_str()]);
    wait_for(
        &mut worker,
        "window: window opened",
        Duration::from_secs(30),
    );
    wait_for_drops(&worker);
    signal(&mut worker, libc::SIGTERM);
    wait_for(&mut worker, "received SIGTERM, quitting", PROMPT);
    wait_for(&mut worker, "ui shutdown waiting", PROMPT);
    signal(&mut worker, libc::SIGTERM);
    let seen = finish(worker);
    assert_eq!(seen.code, Some(3), "{}", seen.stdout);
}

/// The typist's helper thread (reporting from inside its dispatch task) and the reporter thread run with SIGINT
/// and SIGTERM blocked, so a signal stays pending until the application's `sigwait` thread takes it; then the first
/// `SIGTERM` gives the graceful outcome.
fn helper_threads_run_with_sigint_and_sigterm_blocked() {
    let fixture = Fixture::new();
    let config =
        fixture.native("window.open{title='mask', width=200, height=150, clear={0, 0, 0}}");
    let mut worker = start(&[OsStr::new("--config"), config.as_os_str()]);
    wait_for(
        &mut worker,
        "window: window opened",
        Duration::from_secs(30),
    );
    wait_for_drops(&worker);
    let give_up = Instant::now() + Duration::from_secs(30);
    let report = loop {
        if let Some(report) = worker.report()
            && report.helper != 0
            && (!mode().typing() || report.typist != 0)
        {
            break report;
        }
        assert!(Instant::now() < give_up, "no mask report arrived");
        thread::sleep(Duration::from_millis(10));
    };
    assert_eq!(
        report.helper, MASK_BLOCKED,
        "the reporter thread: {report:?}"
    );
    if mode().typing() {
        assert_eq!(
            report.typist, MASK_BLOCKED,
            "the typist's helper: {report:?}"
        );
    }
    signal(&mut worker, libc::SIGTERM);
    let seen = finish(worker);
    assert_eq!(seen.code, Some(143), "{}", seen.stdout);
    assert_in_order(
        &seen.stdout,
        &["received SIGTERM, quitting", "runtime: shutdown complete"],
    );
}

// ---------------------------------------------------------------------------------------------
// The guards: the filter's symbols are in the test-only archive and in no production artifact
// ---------------------------------------------------------------------------------------------

/// The names the filter exports.
const FILTER_SYMBOLS: [&str; 12] = [
    "ck_app_t_install_input_filter",
    "ck_app_t_dropped_keys",
    "ck_app_t_start_typist",
    "ck_app_t_typist_mask",
    "ck_app_t_post_key",
    "ck_app_t_schedule_map_keys",
    "ck_app_t_schedule_sim_keys",
    "ck_app_t_schedule_key_files",
    "ck_app_t_schedule_map_pointer",
    "ck_app_t_schedule_map_select",
    "ck_app_t_schedule_places_list",
    "ck_app_t_schedule_ui_pointer",
];

fn contains(haystack: &[u8], needle: &str) -> bool {
    haystack
        .windows(needle.len())
        .any(|window| window == needle.as_bytes())
}

/// The filter lives in this test's archive and in neither the `codekarl` binary nor any `libcodekarl` artifact built
/// beside this executable.
fn input_filter_isolation() -> Result<(), String> {
    let archive = fs::read(env!("CK_CODEKARL_TESTING_ARCHIVE"))
        .map_err(|error| format!("isolation: the test support archive cannot be read: {error}"))?;
    for name in FILTER_SYMBOLS {
        if !contains(&archive, name) {
            return Err(format!("isolation: the test support archive lacks {name}"));
        }
    }
    let binary = fs::read(BINARY).map_err(|error| format!("isolation: {BINARY}: {error}"))?;
    if contains(&binary, "ck_app_t_") {
        return Err("isolation: the codekarl binary contains test support (ck_app_t_)".to_owned());
    }
    let exe = env::current_exe().map_err(|error| format!("isolation: {error}"))?;
    let directory = exe
        .parent()
        .ok_or("isolation: the test executable has no directory")?;
    let mut libraries = 0;
    for entry in fs::read_dir(directory).map_err(|error| format!("isolation: {error}"))? {
        let path = entry.map_err(|error| format!("isolation: {error}"))?.path();
        let name = path.file_name().and_then(OsStr::to_str).unwrap_or_default();
        if name.starts_with("libcodekarl-")
            && Path::new(name).extension().is_some_and(|e| e == "rlib")
        {
            libraries += 1;
            let bytes = fs::read(&path).map_err(|error| format!("isolation: {name}: {error}"))?;
            if contains(&bytes, "ck_app_t_") {
                return Err(format!(
                    "isolation: {name} contains test support (ck_app_t_)"
                ));
            }
        }
    }
    if libraries == 0 {
        return Err("isolation: no libcodekarl artifact was found to check".to_owned());
    }
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// The negative controls (run once, with `-- --controls`; not part of the suite)
// ---------------------------------------------------------------------------------------------

/// Control 1: with the filter **not** installed, a typing run reaches the application (a close request from a key
/// is logged), so the clean typing runs of the suite prove the filter does the work.
fn control_without_the_filter() -> Result<String, String> {
    MODE.store(Mode::TypingWithoutFilter.code(), Ordering::SeqCst);
    let fixture = Fixture::new();
    let config =
        fixture.native("window.open{title='control', width=200, height=150, clear={0, 0, 0}}");
    let mut worker = start(&[OsStr::new("--config"), config.as_os_str()]);
    worker
        .live
        .wait_for("window: window opened", Duration::from_secs(30))?;
    let reached = worker
        .live
        .wait_for("declined close request from key", Duration::from_secs(30));
    signal(&mut worker, libc::SIGTERM);
    let seen = worker.live.finish()?;
    reached.map_err(|error| format!("control 1: typing did not reach the application: {error}"))?;
    Ok(format!(
        "control 1 (no filter): a close request from a key reached the application ({} such record(s)), exit {:?}",
        count(&seen.stdout, "declined close request from key"),
        seen.code
    ))
}

/// Control 2: with step 1 (the signal block) moved after the typist starts, a helper thread created before it runs
/// **unblocked**, while the same thread created after step 1 (the suite's order) is blocked.
fn control_block_after_the_typist() -> Result<String, String> {
    let mut lines = Vec::new();
    for mode in [Mode::Typing, Mode::TypingBlockLate] {
        MODE.store(mode.code(), Ordering::SeqCst);
        let fixture = Fixture::new();
        let config = fixture
            .native("window.open{title='mask control', width=200, height=150, clear={0, 0, 0}}");
        let mut worker = start(&[OsStr::new("--config"), config.as_os_str()]);
        worker
            .live
            .wait_for("window: window opened", Duration::from_secs(30))?;
        let give_up = Instant::now() + Duration::from_secs(30);
        let report = loop {
            if let Some(report) = worker.report()
                && report.helper != 0
                && report.typist != 0
            {
                break report;
            }
            if Instant::now() >= give_up {
                return Err("control 2: no mask report arrived".to_owned());
            }
            thread::sleep(Duration::from_millis(10));
        };
        signal(&mut worker, libc::SIGTERM);
        let seen = worker.live.finish()?;
        lines.push(format!(
            "control 2 ({}): typist helper mask {} (7 = reported, SIGINT and SIGTERM blocked), reporter thread mask {}, exit {:?}",
            mode.word(),
            report.typist,
            report.helper,
            seen.code
        ));
        if mode == Mode::Typing && report.helper != MASK_BLOCKED {
            return Err(format!(
                "control 2: the suite's order left a thread unblocked: {report:?}"
            ));
        }
        if mode == Mode::TypingBlockLate && report.helper == MASK_BLOCKED {
            return Err(format!(
                "control 2: blocking late did not matter: {report:?}"
            ));
        }
    }
    Ok(lines.join("\n"))
}

fn controls() -> ExitCode {
    let mut failed = false;
    for result in [
        control_without_the_filter(),
        control_block_after_the_typist(),
    ] {
        match result {
            Ok(text) => println!("{text}"),
            Err(error) => {
                println!("CONTROL FAILED: {error}");
                failed = true;
            }
        }
    }
    if failed {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}

// ---------------------------------------------------------------------------------------------
// The supervisor
// ---------------------------------------------------------------------------------------------

// ---------------------------------------------------------------------------------------------
// The texture lifecycle on a real window (milestone 5-8c)
// ---------------------------------------------------------------------------------------------
//
// The scripts drive everything themselves from their frame callback and log what they observe; the window is closed by
// the script (`window.close()`), never by a key: the fixtures keep the default bindings and the filter drops the owner's
// keys. A script closes only after the supervisor released it (`HOLD`), so a typing run proves its keys were dropped. No
// case asserts an order between `Opened`, the first-frame record and a first `ready`: a startup load may finish before the
// window opens and the first-frame report is consumed asynchronously. The no-wait and pending-checker requirements are
// owned by the component evidence (CK-116/CK-117 gated tests); the application-level checker evidence is the missing-file
// quad, whose checker-instance total in the final record is non-zero.

/// Lua helpers of the lifecycle scripts: whether the supervisor released the window, and the close once a script is done.
const LIFECYCLE_HELPERS: &str = r"
local function released()
  local file = io.open(HOLD, 'r')
  if file then
    file:close()
    return true
  end
  return false
end
local updates = 0
local MAX_UPDATES = 3000
-- Counts an update and closes the window once `done` holds and the supervisor released it (or gives up).
local function close_when(done)
  updates = updates + 1
  if (done and released()) or updates > MAX_UPDATES then
    if updates > MAX_UPDATES then log.info('gave up') end
    window.close()
  end
end
";

/// Three textures, loaded in `startup()` with a quad each: every one must become `ready`.
const PENDING_THEN_READY: &str = r"
local names = {'demo-quad.png', 'demo-scene/tile-02-stripes-v.png', 'demo-scene/tile-03-diagonal.png'}
local tokens, ready, settled = {}, {}, 0
function startup()
  for index, name in ipairs(names) do
    tokens[index] = texture.load(name)
    render.create_quad{texture = tokens[index], x = 20 + (index - 1) * 80, y = 20, width = 64, height = 64}
  end
  frame.on_update(function(f)
    for index, name in ipairs(names) do
      if not ready[index] then
        local status = texture.status(tokens[index])
        if status.state == 'ready' then
          ready[index] = true
          settled = settled + 1
          log.info('ready: ' .. name .. ' shown ' .. tostring(status.shown))
        end
      end
    end
    close_when(settled == #names)
  end)
  window.open{title = 'pending then ready', width = 400, height = 160, clear = {0.1, 0.2, 0.3}}
end
";

/// A quad of a file that does not exist keeps drawing: its status becomes `failed` with the error, and the run ends normally.
const FAILED_INITIAL_LOAD: &str = r"
local good, missing
local checker_presentation_requested = false
local seen = {}
function startup()
  good = texture.load('demo-quad.png')
  missing = texture.load('demo-scene/no-such-tile.png')
  render.create_quad{texture = good, x = 20, y = 20, width = 64, height = 64}
  render.create_quad{texture = missing, x = 120, y = 20, width = 64, height = 64}
  frame.on_update(function(f)
    local status = texture.status(missing)
    if status.state == 'failed' and not seen.failed then
      seen.failed = true
      log.info('failed: ' .. tostring(status.error))
    end
    if texture.status(good).state == 'ready' and not seen.ready then
      seen.ready = true
      log.info('ready: good')
    end
    if seen.failed and seen.ready and not checker_presentation_requested then
      checker_presentation_requested = true
      log.info('checker presentation requested')
      touch(PRESENTATION_REQUEST)
    end
    close_when(seen.failed and seen.ready)
  end)
  window.open{title = 'failed load', width = 400, height = 160, clear = {0.1, 0.2, 0.3}}
end
";

/// A quad moved on every update for many updates: no texture beyond the one loaded is ever created.
const MOVEMENT: &str = r"
local token, quad
local x, ready = 20, false
function startup()
  token = texture.load('demo-quad.png')
  quad = render.create_quad{texture = token, x = x, y = 20, width = 64, height = 64}
  frame.on_update(function(f)
    x = 20 + (updates % 200)
    render.set_position(quad, x, 20)
    if not ready and texture.status(token).state == 'ready' then
      ready = true
      log.info('ready: gem')
    end
    close_when(ready and updates > 150)
  end)
  window.open{title = 'movement', width = 400, height = 160, clear = {0.1, 0.2, 0.3}}
end
";

/// `texture.reload`: a new revision becomes shown and the quad is unchanged.
const RELOAD: &str = r"
local token
local reloaded, shown_again = false, false
function startup()
  token = texture.load('demo-quad.png')
  render.create_quad{texture = token, x = 20, y = 20, width = 64, height = 64}
  frame.on_update(function(f)
    local status = texture.status(token)
    if not reloaded and status.state == 'ready' and status.shown == 1 then
      reloaded = true
      log.info('reload requested: revision ' .. tostring(texture.reload(token)))
    elseif reloaded and not shown_again and status.shown == 2 then
      shown_again = true
      log.info('reloaded: shown 2')
    end
    close_when(shown_again)
  end)
  window.open{title = 'reload', width = 400, height = 160, clear = {0.1, 0.2, 0.3}}
end
";

/// `render.destroy_quad` then `texture.release`: the texture retires before the run ends.
const RELEASE: &str = r"
local token, quad
local released_texture = false
function startup()
  token = texture.load('demo-quad.png')
  quad = render.create_quad{texture = token, x = 20, y = 20, width = 64, height = 64}
  frame.on_update(function(f)
    if not released_texture and texture.status(token).state == 'ready' then
      released_texture = true
      render.destroy_quad(quad)
      texture.release(token)
      log.info('released')
    end
    close_when(released_texture and updates > 60)
  end)
  window.open{title = 'release', width = 400, height = 160, clear = {0.1, 0.2, 0.3}}
end
";

/// Runs a lifecycle `script` on a real window and returns what the run wrote. The run must end `Closed`, exit 0, with both
/// shutdowns after the close and no error or incomplete record.
fn lifecycle(script: &str) -> Seen {
    lifecycle_with(&lifecycle_config(), script)
}

/// [`lifecycle`] with the configuration text given (the same checks).
fn lifecycle_with(config_text: &str, script: &str) -> Seen {
    let fixture = Fixture::new();
    let config = fixture.windowed(config_text, &format!("{LIFECYCLE_HELPERS}\n{script}"));
    let seen = run_windowed(&fixture, &config, &[]);
    assert_eq!(seen.code, Some(0), "{}", seen.stdout);
    assert_in_order(
        &seen.stdout,
        &[
            "runtime: window: native-metal",
            "window: window opened",
            "window: window closed",
            "runtime: shutdown complete",
        ],
    );
    assert!(
        !seen.stdout.contains("ERROR")
            && !seen.stdout.contains("incomplete")
            && !seen.stdout.contains("gave up"),
        "{}",
        seen.stdout
    );
    assert!(
        fixture.has("ui_shutdown") && fixture.has("gameplay_shutdown"),
        "both shutdown() ran"
    );
    seen
}

/// A windowed configuration for the lifecycle scripts: the shipped assets, nearest filtering, a paced update source and the
/// resource records at `debug`.
fn lifecycle_config() -> String {
    format!(
        "[window]\nbackend = \"native-metal\"\n\n[render]\nfilter = \"nearest\"\nassets = '{}'\n\n\
         [frame]\nupdates_per_second = 60\n\n[log.categories]\nresources = \"debug\"\n",
        shipped_assets().display()
    )
}

/// The run's final resource record (one line), asserting there is exactly one and that it is written once the VMs have
/// stopped and before the resources' own stop completes (the reconciliation is the stop's last step).
fn final_record(text: &str) -> String {
    assert_eq!(
        count(text, "resources: final resources: "),
        1,
        "exactly one final resource record:\n{text}"
    );
    assert_in_order(
        text,
        &[
            "runtime: stopped ui",
            "resources: final resources: ",
            "runtime: stopped resources",
        ],
    );
    text.lines()
        .find(|line| line.contains("resources: final resources: "))
        .expect("the final record")
        .to_owned()
}

/// The number that follows `key` in `record`.
fn number_after(record: &str, key: &str) -> u64 {
    let at = record
        .find(key)
        .unwrap_or_else(|| panic!("{key:?} not in {record}"));
    record[at + key.len()..]
        .split(|c: char| !c.is_ascii_digit())
        .next()
        .and_then(|digits| digits.parse().ok())
        .unwrap_or_else(|| panic!("no number after {key:?} in {record}"))
}

/// A reconciled run: nothing live or referenced after `finish_teardown`, and a complete run.
fn assert_reconciled(record: &str) {
    assert!(
        record.contains(" 0 live,") && record.contains(" 0 referenced at finish_teardown"),
        "{record}"
    );
    assert!(record.ends_with("complete"), "{record}");
}

fn pending_textures_become_ready_and_the_run_reconciles_to_zero() {
    let seen = lifecycle(PENDING_THEN_READY);
    // Independent textures settle in whatever order the loaders and the upload batches give: each exact ready/shown record is
    // required once, in no particular order relative to the others.
    for record in [
        "ready: demo-quad.png shown 1",
        "ready: demo-scene/tile-02-stripes-v.png shown 1",
        "ready: demo-scene/tile-03-diagonal.png shown 1",
    ] {
        assert_eq!(count(&seen.stdout, record), 1, "{record}: {}", seen.stdout);
    }
    let record = final_record(&seen.stdout);
    assert_eq!(number_after(&record, "textures created "), 3, "{record}");
    assert_reconciled(&record);
}

fn a_missing_file_stays_a_failed_checker_quad_and_the_run_ends_normally() {
    let fixture = Fixture::new();
    let request = fixture.path("checker-presentation.request");
    let settled = request.with_extension("settled");
    let config = failed_initial_load_fixture(&fixture, &request);
    let args = [OsStr::new("--config"), config.as_os_str()];
    let mut worker = start_with_checker_presentation(&args, &request);
    wait_for(
        &mut worker,
        "window: window opened",
        Duration::from_secs(30),
    );
    wait_for_drops(&worker);
    wait_for(&mut worker, "failed: ", Duration::from_secs(30));
    wait_for(&mut worker, "ready: good", Duration::from_secs(30));
    wait_for_marker(&settled, Duration::from_secs(30));
    fixture.release();
    let seen = finish(worker);
    assert!(seen.stdout.contains("failed: "), "{}", seen.stdout);
    assert!(seen.stdout.contains("no-such-tile.png"), "{}", seen.stdout);
    assert!(
        fs::read_to_string(&settled).is_ok_and(|text| text.starts_with("frame=")),
        "the post-ready checker-frame presentation witness was not recorded"
    );
    assert_eq!(seen.code, Some(0), "{}", seen.stdout);
    assert_in_order(
        &seen.stdout,
        &[
            "window: window opened",
            "failed: ",
            "ready: good",
            "checker presentation requested",
            "window: window closed",
            "runtime: shutdown complete",
        ],
    );
    let record = final_record(&seen.stdout);
    // One texture was created (the good one); the missing file's quad drew the checker, the application-level evidence of
    // the pending appearance.
    assert_eq!(number_after(&record, "textures created "), 1, "{record}");
    assert!(
        number_after(&record, "checker instances (most in one frame) ") >= 1,
        "{record}"
    );
    assert_reconciled(&record);
}

/// Builds the same lifecycle fixture used by the window case, including the helpers its frame callback calls.
fn failed_initial_load_fixture(fixture: &Fixture, request: &Path) -> PathBuf {
    fixture.windowed_with_presentation_request(
        &format!("{}render = \"debug\"\n", lifecycle_config()),
        &format!("{LIFECYCLE_HELPERS}\n{FAILED_INITIAL_LOAD}"),
        request,
    )
}

fn a_missing_file_fixture_loads_windowlessly_with_its_lifecycle_helpers() {
    let fixture = Fixture::new();
    let request = fixture.path("checker-presentation.request");
    let config = failed_initial_load_fixture(&fixture, &request);
    let seen = run(&config, &["--headless"]);
    assert_eq!(seen.code, Some(0), "{}", seen.stdout);
    assert!(
        seen.stdout.contains("window.open ignored: headless run"),
        "{}",
        seen.stdout
    );
    assert!(!seen.stdout.contains("lua.ui: failed:"), "{}", seen.stdout);
}

fn moving_a_quad_for_many_updates_uploads_nothing_but_a_reload_does() {
    // The movement case: 150+ updates move the quad; the upload store created exactly the one texture loaded.
    let moved = lifecycle(MOVEMENT);
    let record = final_record(&moved.stdout);
    assert_eq!(number_after(&record, "textures created "), 1, "{record}");
    // The record carries the upload store's measured high-water bytes: one 32 x 32 RGBA image (4096 bytes of pixels) was
    // charged, and its staging with it.
    let single = number_after(&record, "upload texture peak ");
    assert!(single >= 4096, "{record}");
    assert!(
        number_after(&record, "upload staging peak ") >= 4096,
        "{record}"
    );
    assert_reconciled(&record);
    // The negative control: the same counter does move when something does upload (a reload creates a second texture).
    let reloaded = lifecycle(RELOAD);
    assert!(
        reloaded.stdout.contains("reload requested: revision 2"),
        "{}",
        reloaded.stdout
    );
    assert!(
        reloaded.stdout.contains("reloaded: shown 2"),
        "{}",
        reloaded.stdout
    );
    let record = final_record(&reloaded.stdout);
    assert_eq!(number_after(&record, "textures created "), 2, "{record}");
    // A reload holds the old and the new storage together: the store's peak exceeds the single-texture run's.
    assert!(
        number_after(&record, "upload texture peak ") > single,
        "the reload's peak is above the movement run's {single} bytes: {record}"
    );
    assert_reconciled(&record);
}

/// The setting reaches the presenter (CK-128): a fixture with `max_textures = 8`, `max_extra_revisions = 8` and
/// `bindless_texture_slots = 17` (the rule's exact minimum) ends with `bindless_slots=17` in the final record, the observed
/// capacity of the tables the presenter allocated; the default configuration shows 4096 (the negative control: a hard-coded
/// count would show the same number twice). Native exhaustion is not claimed: a valid configuration cannot reach it.
fn the_configured_bindless_slot_count_reaches_the_presenter_and_the_final_record() {
    let small = format!(
        "{}\n[resources]\nmax_textures = 8\nmax_extra_revisions = 8\n",
        lifecycle_config().replace("[render]\n", "[render]\nbindless_texture_slots = 17\n")
    );
    let seen = lifecycle_with(&small, MOVEMENT);
    let record = final_record(&seen.stdout);
    assert_eq!(number_after(&record, "bindless_slots="), 17, "{record}");
    assert_eq!(number_after(&record, "textures created "), 1, "{record}");
    assert_reconciled(&record);
    let default = lifecycle(MOVEMENT);
    let record = final_record(&default.stdout);
    assert_eq!(number_after(&record, "bindless_slots="), 4_096, "{record}");
}

fn destroying_the_quad_and_releasing_the_texture_retires_it_before_the_run_ends() {
    let seen = lifecycle(RELEASE);
    assert!(seen.stdout.contains("released"), "{}", seen.stdout);
    let record = final_record(&seen.stdout);
    assert_eq!(number_after(&record, "textures created "), 1, "{record}");
    assert_reconciled(&record);
}

fn update_driven_worker_continues_after_synthetic_focus_loss() {
    let seen = lifecycle(MOVEMENT);
    assert!(
        seen.stdout
            .contains("test-support: synthetic FocusLost consumed by the shared window loop"),
        "{}",
        seen.stdout
    );
    assert!(
        seen.stdout.contains("runtime: shutdown complete"),
        "{}",
        seen.stdout
    );
}

fn synthetic_focus_loss_without_worker_opt_in_keeps_the_pause() {
    let fixture = Fixture::new();
    let config = fixture.windowed(
        &lifecycle_config(),
        &format!("{LIFECYCLE_HELPERS}\n{MOVEMENT}"),
    );
    let args = [OsStr::new("--config"), config.as_os_str()];
    let mut worker = start(&args);
    wait_for(
        &mut worker,
        "test-support: synthetic FocusLost consumed by the shared window loop",
        Duration::from_secs(10),
    );
    // With the opt-in, MOVEMENT closes in under 3 seconds on this host; this longer observation
    // makes an accidental opt-in or a resumed update observable in this negative control.
    // On the expected timeout, wait_for kills and reaps its child as part of the failed wait.
    let result = worker
        .live
        .wait_for("runtime: shutdown complete", Duration::from_secs(4));
    assert!(
        result
            .as_ref()
            .is_err_and(|error| { error.contains("no \"runtime: shutdown complete\" in time") }),
        "without the update opt-in, injected FocusLost must retain the normal update pause: {result:?}"
    );
    activation_watch::assert_report(
        &worker.report.with_extension("activation"),
        "native.window",
        thread::current().name().unwrap_or("windowed-worker"),
        mode().word(),
    );
}

// ---------------------------------------------------------------------------------------------
// Frame timing on a real window (milestone 5, issue 10b-1): the one `metrics` record
// ---------------------------------------------------------------------------------------------

/// A moving quad, as `MOVEMENT`, whose script marks the measured window once its texture is ready (twice: the second call changes
/// nothing) and closes after many more updates.
const MARKED: &str = r"
local token, quad
local x, ready, marked = 20, false, false
function startup()
  token = texture.load('demo-quad.png')
  quad = render.create_quad{texture = token, x = x, y = 20, width = 64, height = 64}
  frame.on_update(function(f)
    x = 20 + (updates % 200)
    render.set_position(quad, x, 20)
    if not ready and texture.status(token).state == 'ready' then
      ready = true
      log.info('ready: gem')
    end
    if ready and not marked then
      marked = true
      diagnostics.metrics_mark()
      diagnostics.metrics_mark()
      log.info('marked')
    end
    close_when(marked and updates > 300)
  end)
  window.open{title = 'marked', width = 400, height = 160, clear = {0.1, 0.2, 0.3}}
end
";

/// The configuration of the lifecycle scripts with the `metrics` record shown.
fn metrics_config() -> String {
    format!("{}metrics = \"debug\"\n", lifecycle_config())
}

/// The run's one `metrics` record, asserting there is exactly one record in the category (nothing is written per frame) and that it
/// comes while the run is up, before the shutdown completes.
fn metrics_record(text: &str) -> String {
    assert_eq!(
        count(text, "metrics: "),
        1,
        "exactly one record in the category:\n{text}"
    );
    assert_in_order(
        text,
        &[
            "runtime: window: native-metal",
            "metrics: run: frames=",
            "runtime: shutdown complete",
        ],
    );
    text.lines()
        .find(|line| line.contains("metrics: "))
        .expect("the metrics record")
        .to_owned()
}

/// The number after `key` at or after `from` in `record`.
fn number_in(record: &str, from: &str, key: &str) -> u64 {
    let at = record
        .find(from)
        .unwrap_or_else(|| panic!("{from:?} not in {record}"));
    number_after(&record[at..], key)
}

/// A marked run writes exactly one record with every field, the measured window beside the whole-run totals, both owners on the same
/// window, and the second mark counted.
fn a_marked_run_writes_one_metrics_record_with_the_window_beside_the_totals() {
    let seen = lifecycle_with(&metrics_config(), MARKED);
    let record = metrics_record(&seen.stdout);
    for field in [
        "run: frames=",
        " skipped=",
        " invalid_marks=",
        " invalid_gpu=",
        " presented=",
        " not_presented=",
        " excluded_intervals=",
        " outstanding=",
        " draw_calls_max=",
        " instances_max=",
        "cpu_total[n=",
        "build[n=",
        "encode[n=",
        "ledger[n=",
        "acquire[n=",
        "gpu[n=",
        "presentation_interval[n=",
        "run updates delivered=",
        " missed=",
        "timing_lost=",
        "uploads: files_decoded=",
        " decoded_bytes=",
        " queue_depth_peak=",
        " batches_completed=",
        " textures_created(native)=",
        " textures_ready=",
        " time_to_last_ready=",
        " files_per_s=",
        " decoded_mib_per_s=",
        " uploads_per_s=",
        "; window id=1 start=",
        " end=",
        " duration=",
        " marks_after_the_first=1",
        "; presenter window adopted=",
        " late_adopted=false end_overrun=false",
        "; window: frames=",
        "; loop window adopted=",
        " window updates delivered=",
    ] {
        assert!(record.contains(field), "{field:?} missing from {record}");
    }
    // One file was loaded, decoded and made ready: the pipeline's figures come from their own sources and the rates are numbers.
    assert_eq!(number_after(&record, "files_decoded="), 1, "{record}");
    assert!(number_after(&record, "decoded_bytes=") > 0, "{record}");
    assert!(number_after(&record, "queue_depth_peak=") >= 1, "{record}");
    assert_eq!(number_after(&record, "textures_ready="), 1, "{record}");
    assert!(!record.contains("time_to_last_ready=none"), "{record}");
    assert!(!record.contains("files_per_s=none"), "{record}");
    let frames = number_after(&record, "run: frames=");
    let window_frames = number_in(&record, "; window: frames=", "frames=");
    assert!(
        frames > 0 && window_frames > 0 && window_frames <= frames,
        "{record}"
    );
    assert_eq!(
        number_in(&record, "; window: frames=", "cpu_total[n="),
        window_frames,
        "one CPU total per frame in the window: {record}"
    );
    assert!(
        number_in(&record, "; window id=1", "duration=") > 0,
        "{record}"
    );
    assert!(
        number_in(&record, "; loop window", "window updates delivered=") > 0,
        "{record}"
    );
    assert_eq!(
        record.matches("complete=true").count(),
        2,
        "both owners' readings are final: {record}"
    );
}

/// A run that never marks reports the whole-run totals only.
fn a_run_without_a_mark_reports_the_totals_only() {
    let seen = lifecycle_with(&metrics_config(), MOVEMENT);
    let record = metrics_record(&seen.stdout);
    assert!(
        record.contains("window: none (no metrics_mark)"),
        "{record}"
    );
    assert!(!record.contains("presenter window"), "{record}");
    assert!(number_after(&record, "run: frames=") > 0, "{record}");
}

macro_rules! case {
    ($name:ident) => {
        (stringify!($name), $name as fn())
    };
}

/// The cases that need the `vulkan` feature as well (the reverse override of a configuration naming `glfw-vulkan`).
#[cfg(feature = "vulkan")]
fn feature_cases() -> Vec<(&'static str, fn())> {
    vec![case!(
        backend_native_metal_over_a_glfw_vulkan_configuration_opens_the_native_window
    )]
}

#[cfg(not(feature = "vulkan"))]
fn feature_cases() -> Vec<(&'static str, fn())> {
    Vec::new()
}

/// The cases, in the order they run.
fn cases() -> Vec<(&'static str, fn())> {
    let mut cases = vec![
        case!(a_fixture_scenario_resumes_picks_a_speed_pans_pauses_and_saves_from_marked_keys_and_closes_normally),
        case!(a_fixture_scenarios_time_callback_follows_speed_pause_and_load_one_delivery_each),
        case!(a_fixture_scenario_time_bar_changes_speed_pause_and_captures_a_gap_drag),
        case!(colour_settings_picker_interaction_persists_only_the_selected_colour),
        case!(colour_settings_focus_loss_reports_cancelled_click),
        case!(colour_settings_click_works_after_resigning_key),
        case!(time_bar_output_assertion_rejects_the_capture_and_accepts_a_doctored_drag_offline),
        case!(a_held_ui_does_not_stop_the_map_and_gets_every_transition_after_the_release),
        case!(a_worker_that_fails_before_opening_the_pipe_is_released_reaped_and_removed_at_once),
        case!(a_fixture_map_opens_pans_and_zooms_from_marked_pointer_events_and_closes_normally),
        case!(a_ui_hit_captures_a_click_while_an_outside_drag_pans_the_map),
        case!(a_fixture_scenario_hover_delivers_a_place_name_and_nil_after_moving_away),
        case!(a_fixture_marker_click_opens_a_place_window),
        case!(map_selection_fixture_starts_windowlessly_with_its_rooted_ui_library),
        case!(a_places_click_opens_the_list_a_wheel_scrolls_it_and_a_row_click_opens_the_place_window),
        case!(places_list_fixture_starts_windowlessly_with_its_rooted_ui_library),
        case!(switching_the_map_modes_draws_each_and_the_run_closes_normally),
        case!(map_modes_output_assertion_accepts_a_captured_run_offline),
        case!(map_modes_fixture_starts_windowlessly_with_its_rooted_ui_library),
        case!(places_list_output_assertion_accepts_a_captured_run_offline),
        case!(map_selection_output_assertion_accepts_the_captured_order_offline),
        case!(the_demo_placeholder_is_drawn_with_the_quads_generation_in_the_first_frame_and_the_run_closes_cleanly),
        case!(a_window_opened_and_closed_by_the_script_exits_0_and_both_shutdowns_follow_the_close),
        case!(sigterm_after_window_opened_shuts_down_cleanly_and_exits_143),
        case!(a_callback_failing_within_the_drain_after_the_close_exits_1_with_its_traceback),
        case!(a_callback_held_beyond_the_drain_and_failing_in_the_stop_phase_still_exits_1_with_its_traceback),
        case!(an_error_in_on_opened_logs_its_traceback_closes_the_window_and_exits_1),
        case!(the_same_script_gives_the_same_errors_headless_and_windowed_and_headless_logs_one_ignored_record),
        case!(the_shipped_configuration_runs_headless_with_the_window_call_ignored),
        case!(the_demonstration_configurations_load_and_run_headless),
        case!(pending_textures_become_ready_and_the_run_reconciles_to_zero),
        case!(a_missing_file_fixture_loads_windowlessly_with_its_lifecycle_helpers),
        case!(a_missing_file_stays_a_failed_checker_quad_and_the_run_ends_normally),
        case!(moving_a_quad_for_many_updates_uploads_nothing_but_a_reload_does),
        case!(destroying_the_quad_and_releasing_the_texture_retires_it_before_the_run_ends),
        case!(update_driven_worker_continues_after_synthetic_focus_loss),
        case!(synthetic_focus_loss_without_worker_opt_in_keeps_the_pause),
        case!(signal_target_refuses_zero_pid_or_unowned_child),
        case!(the_configured_bindless_slot_count_reaches_the_presenter_and_the_final_record),
        case!(a_marked_run_writes_one_metrics_record_with_the_window_beside_the_totals),
        case!(a_run_without_a_mark_reports_the_totals_only),
        case!(the_split_capture_keeps_the_streams_apart_and_byte_for_byte),
        case!(the_worker_and_the_binary_give_byte_identical_output),
        case!(two_sigterms_end_the_worker_at_once_with_3),
        case!(helper_threads_run_with_sigint_and_sigterm_blocked),
    ];
    cases.extend(feature_cases());
    cases
}

/// Runs one case, catching its panic; returns whether it passed.
fn run_case(name: &str, case: fn()) -> bool {
    assert!(
        REAL_FOCUS_GATE_CASES
            .iter()
            .all(|name| cases().iter().any(|(case, _)| *case == *name)),
        "every named real-focus case must exist"
    );
    ALLOW_UNFOCUSED_UPDATES.store(!REAL_FOCUS_GATE_CASES.contains(&name), Ordering::SeqCst);
    QUEUE_FOCUS_LOST_FOR_CK163.store(
        matches!(
            name,
            "update_driven_worker_continues_after_synthetic_focus_loss"
                | "synthetic_focus_loss_without_worker_opt_in_keeps_the_pause"
        ),
        Ordering::SeqCst,
    );
    MAP_INPUT_CASE.store(
        name == "a_fixture_map_opens_pans_and_zooms_from_marked_pointer_events_and_closes_normally",
        Ordering::SeqCst,
    );
    MAP_HOVER_CASE.store(
        name == "a_fixture_scenario_hover_delivers_a_place_name_and_nil_after_moving_away",
        Ordering::SeqCst,
    );
    MAP_SELECT_CASE.store(
        name == "a_fixture_marker_click_opens_a_place_window"
            || name == "a_places_click_opens_the_list_a_wheel_scrolls_it_and_a_row_click_opens_the_place_window"
            || name == "places_list_fixture_starts_windowlessly_with_its_rooted_ui_library"
            || name == "map_selection_fixture_starts_windowlessly_with_its_rooted_ui_library",
        Ordering::SeqCst,
    );
    PLACES_CASE.store(
        name == "a_places_click_opens_the_list_a_wheel_scrolls_it_and_a_row_click_opens_the_place_window",
        Ordering::SeqCst,
    );
    UI_POINTER_CASE.store(
        name == "a_ui_hit_captures_a_click_while_an_outside_drag_pans_the_map",
        Ordering::SeqCst,
    );
    TIME_BAR_CASE.store(
        name == "a_fixture_scenario_time_bar_changes_speed_pause_and_captures_a_gap_drag",
        Ordering::SeqCst,
    );
    SIM_INPUT_CASE.store(name == "a_fixture_scenario_resumes_picks_a_speed_pans_pauses_and_saves_from_marked_keys_and_closes_normally", Ordering::SeqCst);
    KEYS_CASE.store(
        name == "a_fixture_scenarios_time_callback_follows_speed_pause_and_load_one_delivery_each"
            || name == "colour_settings_picker_interaction_persists_only_the_selected_colour"
            || name == "colour_settings_focus_loss_reports_cancelled_click"
            || name == "colour_settings_click_works_after_resigning_key",
        Ordering::SeqCst,
    );
    HELD_UI_CASE.store(
        name == "a_held_ui_does_not_stop_the_map_and_gets_every_transition_after_the_release",
        Ordering::SeqCst,
    );
    let started = Instant::now();
    let passed = panic::catch_unwind(AssertUnwindSafe(case)).is_ok();
    ALLOW_UNFOCUSED_UPDATES.store(false, Ordering::SeqCst);
    QUEUE_FOCUS_LOST_FOR_CK163.store(false, Ordering::SeqCst);
    MAP_INPUT_CASE.store(false, Ordering::SeqCst);
    MAP_HOVER_CASE.store(false, Ordering::SeqCst);
    MAP_SELECT_CASE.store(false, Ordering::SeqCst);
    PLACES_CASE.store(false, Ordering::SeqCst);
    UI_POINTER_CASE.store(false, Ordering::SeqCst);
    TIME_BAR_CASE.store(false, Ordering::SeqCst);
    SIM_INPUT_CASE.store(false, Ordering::SeqCst);
    KEYS_CASE.store(false, Ordering::SeqCst);
    HELD_UI_CASE.store(false, Ordering::SeqCst);
    println!(
        "test {name} [{}] ... {} ({:.1}s)",
        mode().word(),
        if passed { "ok" } else { "FAILED" },
        started.elapsed().as_secs_f64()
    );
    passed
}

fn supervisor(arguments: &[String]) -> ExitCode {
    if arguments.iter().any(|argument| argument == "--controls") {
        return controls();
    }
    let all = cases();
    if arguments.iter().any(|argument| argument == "--list") {
        for (name, _) in &all {
            println!("{name}: test");
        }
        return ExitCode::SUCCESS;
    }
    // Plain words select cases by substring, as the default harness does.
    let filters: Vec<&str> = arguments
        .iter()
        .map(String::as_str)
        .filter(|argument| !argument.starts_with("--"))
        .collect();
    let selected: Vec<_> = all
        .into_iter()
        .filter(|(name, _)| {
            filters.is_empty() || filters.iter().any(|filter| name.contains(filter))
        })
        .collect();
    let mut failures = Vec::new();
    let forwarding = external_forwarding_fixture();
    println!(
        "test passing report fixture's external summary reaches supervisor output ... {}",
        if forwarding.is_ok() { "ok" } else { "FAILED" }
    );
    if let Err(error) = forwarding {
        failures.push(format!("external forwarding fixture: {error}"));
    }
    if let Err(error) = input_filter_isolation() {
        println!("test input_filter_isolation ... FAILED\n{error}");
        failures.push("input_filter_isolation".to_owned());
    } else {
        println!("test input_filter_isolation ... ok");
    }
    let mut passed = 0;
    println!(
        "running {} cases, each on a quiet keyboard and with typing",
        selected.len()
    );
    let modes = [Mode::Quiet, Mode::Typing];
    for typing in modes.iter().copied() {
        MODE.store(typing.code(), Ordering::SeqCst);
        for (name, case) in &selected {
            if run_case(name, *case) {
                passed += 1;
            } else {
                failures.push(format!("{name} [{}]", typing.word()));
            }
        }
    }
    println!(
        "\ntest result: {}. {passed} passed; {} failed",
        if failures.is_empty() { "ok" } else { "FAILED" },
        failures.len()
    );
    for failure in &failures {
        println!("  failed: {failure}");
    }
    if failures.is_empty() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

fn main() -> ExitCode {
    let mut arguments = env::args_os().skip(1);
    let first = arguments.next();
    if first.as_deref() == Some(OsStr::new(WORKER_FLAG)) {
        return worker(arguments.collect());
    }
    let arguments: Vec<String> = first
        .into_iter()
        .chain(arguments)
        .map(|argument| argument.to_string_lossy().into_owned())
        .collect();
    supervisor(&arguments)
}
