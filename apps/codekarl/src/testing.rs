//! Test support for the executable's unit tests: a scratch directory, a gate, and a harness that runs a
//! real UI VM with the `window` extension over a real request slot (test builds only).

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::{Duration, Instant};

use ck_lua::{CallOutcome, ConfigValue, Extension, HostFunction, VmError, VmOwner, VmSettings};
use ck_window::{LoopSettings, Notifier, Requests};

use crate::render_api;
use crate::ui_link::{CodekarlUi, UiSlot, UiVm};
use crate::window_api::{self, HeadlessNotes};
use crate::windowed::{RunEnv, RunNotes};

/// Run one game hour and report every system that failed on that hour.
#[track_caller]
pub(crate) fn assert_step_succeeds(
    simulation: &mut ck_sim::Simulation<crate::game::GameState, crate::game::GameCommand>,
) {
    let errors = simulation.step().unwrap();
    assert!(
        errors.is_empty(),
        "simulation step failed:\n{}",
        errors
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join("\n")
    );
}

/// How long the UI test rigs wait for a VM to be ready, to start or to answer. Much of a test's own Lua runs inside such a wait, so it only
/// stops a hung VM from hanging the run; it is no measure of speed (CK-693).
pub(crate) const VM_WAIT: Duration = Duration::from_secs(120);

/// Waits until `vm` is ready and starts it, both within one bound.
pub(crate) fn start_vm(vm: &mut VmOwner, within: Duration) -> Result<(), VmError> {
    let give_up = Instant::now() + within;
    vm.wait_ready(within)?;
    vm.start(give_up.saturating_duration_since(Instant::now()))
}

/// A scratch directory for scripts: a new, empty folder this process created, removed on drop.
pub(crate) struct Dir(pub(crate) PathBuf);

impl Dir {
    pub(crate) fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        Self::fresh(&std::env::temp_dir(), &NEXT)
    }

    /// Creates the first folder of this process's names in `parent` that nothing holds yet. A process id comes round again, and an
    /// earlier process, or a child it lent a folder to, may still own the folder of a name: a taken name is left alone and skipped.
    fn fresh(parent: &Path, next: &AtomicUsize) -> Self {
        fs::create_dir_all(parent)
            .unwrap_or_else(|error| panic!("scratch parent {}: {error}", parent.display()));
        loop {
            let path = parent.join(format!(
                "codekarl-windowed-{}-{}",
                std::process::id(),
                next.fetch_add(1, Ordering::SeqCst)
            ));
            match fs::create_dir(&path) {
                Ok(()) => return Self(path),
                Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
                Err(error) => panic!("scratch directory {}: {error}", path.display()),
            }
        }
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// One immutable prepared-start pair shared only by the unmodified shipped test fixtures.
pub(crate) struct SharedPreparedParts {
    people: Vec<u8>,
    opening: Vec<u8>,
}

/// The start's date and hour, the scenario's own start seed and whether the economy looks at its trade.
type ShippedStartKey = ((u16, u8, u8, u8), u64, bool);
type SharedParts = Arc<std::sync::OnceLock<SharedPreparedParts>>;

/// CK-840: the start seed of the shipped Ireland, if `config` is that scenario or an exact copy whose start alone is moved to `date`. Only
/// such a start may share its prepared parts. An edited rule, map or scenario has to build its own. The rules are compared with all their
/// folders; the folders under the maps and the scenario hold sources that the game does not read.
pub(crate) fn shipped_start_seed(
    config: &crate::config::GameConfig,
    date: (u16, u8, u8, u8),
) -> Result<u64, String> {
    fn files_in(directory: &Path, nested: bool) -> Result<BTreeMap<PathBuf, Vec<u8>>, String> {
        let fail = |error| format!("{}: {error}", directory.display());
        let mut files = BTreeMap::new();
        for entry in fs::read_dir(directory).map_err(fail)? {
            let entry = entry.map_err(fail)?;
            let (name, path) = (PathBuf::from(entry.file_name()), entry.path());
            if path.is_file() {
                files.insert(name, fs::read(path).map_err(fail)?);
            } else if nested {
                let inner = files_in(&path, true)?;
                files.extend(
                    inner
                        .into_iter()
                        .map(|(file, bytes)| (name.join(file), bytes)),
                );
            }
        }
        Ok(files)
    }
    let shipped = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let own = config.scenario.join("scenario.toml");
    let text = fs::read_to_string(&own).map_err(|error| format!("{}: {error}", own.display()))?;
    let header: toml::Table = toml::from_str(&text).map_err(|error| error.to_string())?;
    let number = |value: Option<&toml::Value>| value.and_then(toml::Value::as_integer);
    let start = header.get("start");
    let clock = ["year", "month", "day", "hour"]
        .map(|part| number(start.and_then(|start| start.get(part))).unwrap_or(-1));
    let (year, month, day, hour) = date;
    if clock != [year, month.into(), day.into(), hour.into()].map(i64::from) {
        return Err(format!("the scenario starts at {clock:?}, not at {date:?}"));
    }
    let id = header.get("id").and_then(toml::Value::as_str);
    if (id, number(header.get("start_seed"))) != (Some("ireland_768"), Some(768)) {
        return Err(format!("{id:?} is not the shipped Ireland"));
    }
    let root = config.scenario.parent().and_then(Path::parent);
    let root = root.ok_or("the scenario lies outside an assets folder")?;
    if root.canonicalize().ok() == shipped.canonicalize().ok() {
        return Ok(768);
    }
    for (part, nested) in [
        ("game", true),
        ("map/ireland", false),
        ("map/backdrop", false),
    ] {
        if files_in(&root.join(part), nested)? != files_in(&shipped.join(part), nested)? {
            return Err(format!("{part} is not the shipped one"));
        }
    }
    let mut expected = files_in(&shipped.join("scenarios/ireland-768"), false)?;
    let header = expected.get_mut(Path::new("scenario.toml"));
    let header = header.ok_or("the shipped scenario has a header")?;
    *header = String::from_utf8_lossy(header)
        .replace(
            "month = 10, day = 9, hour = 0",
            &format!("month = {month}, day = {day}, hour = {hour}"),
        )
        .into_bytes();
    if files_in(&config.scenario, false)? != expected {
        return Err("the scenario differs from the shipped one in more than its start".into());
    }
    Ok(768)
}

/// The two prepared parts of the shipped start at `date`, with trade looks as they are set now, built once for all play seeds: setup
/// writes both parts with the scenario's start seed and brings in the play seed after them (CK-840).
pub(crate) fn shared_prepared_parts(
    config: &crate::config::GameConfig,
    date: (u16, u8, u8, u8),
) -> SharedParts {
    use std::sync::LazyLock;
    static PARTS: LazyLock<Mutex<BTreeMap<ShippedStartKey, SharedParts>>> =
        LazyLock::new(|| Mutex::new(BTreeMap::new()));
    let seed = shipped_start_seed(config, date)
        .unwrap_or_else(|error| panic!("only the shipped start is shared: {error}"));
    let looks = crate::game::economy::TRADE_LOOKS.with(std::cell::Cell::get);
    let entry = Arc::clone(
        PARTS
            .lock()
            .unwrap()
            .entry((date, seed, looks))
            .or_default(),
    );
    entry.get_or_init(|| {
        let dir = Dir::new();
        let mut build = config.clone();
        build.saves = dir.0.join("saves");
        let game = crate::game::setup::prepare(
            &crate::game::setup::Request {
                game: &build,
                vms: &[],
                load: None,
                seed: Some(seed),
            },
            || Ok(seed),
            &mut |_, _| {},
        )
        .expect("build shared opening with the ordinary loader");
        drop(game);
        let parts = dir.0.join("prepared/ireland_768");
        SharedPreparedParts {
            people: fs::read(parts.join("people")).expect("shared people part"),
            opening: fs::read(parts.join("opening")).expect("shared opening part"),
        }
    });
    entry
}

impl SharedPreparedParts {
    pub(crate) fn files(&self) -> [&[u8]; 2] {
        [&self.people, &self.opening]
    }
}

/// Populate a test directory once. A subsequent start (including one after a
/// deliberate deletion or corruption) uses its own files exactly as a player does.
pub(crate) fn seed_shared_prepared(config: &crate::config::GameConfig, date: (u16, u8, u8, u8)) {
    use std::collections::BTreeSet;
    use std::sync::LazyLock;
    static FILLED: LazyLock<Mutex<BTreeSet<PathBuf>>> =
        LazyLock::new(|| Mutex::new(BTreeSet::new()));
    let parent = config
        .saves
        .parent()
        .expect("test save parent")
        .to_path_buf();
    let path = parent.join("prepared/ireland_768");
    if !FILLED.lock().unwrap().insert(parent) || path.exists() {
        return;
    }
    let entry = shared_prepared_parts(config, date);
    let parts = entry.get().expect("shared opening ready");
    fs::create_dir_all(&path).unwrap();
    for (name, bytes) in ["people", "opening"].into_iter().zip(parts.files()) {
        fs::write(path.join(name), bytes).unwrap();
    }
}

/// Clone a reused state with private supply caches and the original derived prices.
pub(crate) fn private_economy_clone(state: &ck_economy::EconomyState) -> ck_economy::EconomyState {
    let mut result = state.clone();
    for place in &mut result.places {
        place.supply_cache = ck_economy::supply::Cache::default();
    }
    result
}

type EconomyFixture = (ck_economy::EconomyState, Vec<String>);
type SharedEconomy = Arc<std::sync::OnceLock<EconomyFixture>>;

/// The exact shipped date, files and normal climate, with the named seed.
/// Callers with edited inputs or a startup witness use the ordinary entry.
pub(crate) fn shared_shipped_economy(seed: u64) -> EconomyFixture {
    use std::sync::LazyLock;
    static STATES: LazyLock<Mutex<BTreeMap<u64, SharedEconomy>>> =
        LazyLock::new(|| Mutex::new(BTreeMap::new()));
    let entry = Arc::clone(STATES.lock().unwrap().entry(seed).or_default());
    let (state, report) = entry.get_or_init(|| {
        let assets = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets");
        let directory = assets.join("scenarios/ireland-768");
        let scenario = ck_map::load_scenario(&directory).unwrap();
        crate::game::economy::starting_economy_seeded(&assets, &directory, &scenario, seed).unwrap()
    });
    (private_economy_clone(state), report.clone())
}

/// A gate a test opens: threads wait on it with a bound, so a bug fails a test instead of hanging it.
pub(crate) struct Gate {
    open: Mutex<bool>,
    changed: Condvar,
}

impl Gate {
    pub(crate) fn new() -> Arc<Self> {
        Arc::new(Self {
            open: Mutex::new(false),
            changed: Condvar::new(),
        })
    }

    pub(crate) fn open(&self) {
        *self.open.lock().unwrap_or_else(PoisonError::into_inner) = true;
        self.changed.notify_all();
    }

    pub(crate) fn wait(&self) {
        let give_up = Instant::now() + Duration::from_secs(20);
        let mut open = self.open.lock().unwrap_or_else(PoisonError::into_inner);
        while !*open && Instant::now() < give_up {
            open = self
                .changed
                .wait_timeout(open, Duration::from_millis(20))
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
    }
}

pub(crate) const WINDOW: &str =
    "window.open{title='t', width=100, height=80, clear={0.1, 0.2, 0.3}}";

/// The pieces of a run, with a real UI VM running `script`.
pub(crate) struct Harness {
    _dir: Dir,
    pub(crate) requests: Requests,
    pub(crate) notifier: Arc<Notifier>,
    pub(crate) quit: Arc<AtomicBool>,
    pub(crate) ui: CodekarlUi,
    pub(crate) vm: UiVm,
    pub(crate) notes: Rc<RunNotes>,
    pub(crate) bridge: Arc<ck_render_2d::SceneBridge>,
}

/// What a test adds to the UI VM.
#[derive(Default)]
pub(crate) struct Extras {
    /// Optional UI VM configuration for tests that exercise scale-dependent layout.
    pub(crate) config: Option<ConfigValue>,
    pub(crate) functions: Vec<(&'static str, HostFunction)>,
    /// Called on the VM's owner thread after the notifier's wake, on every report wake.
    pub(crate) after_wake: Option<Arc<dyn Fn() + Send + Sync>>,
    /// The assets directory the `render` extension is configured with (none: as with no configuration file).
    pub(crate) assets: Option<PathBuf>,
    /// Headless notes: the run is headless, so `render` writes nothing and counts into them.
    pub(crate) headless: Option<Arc<HeadlessNotes>>,
    /// Shared window request state for tests that exercise cooperating extensions.
    pub(crate) requests: Option<Requests>,
    /// Shared notifier for tests that exercise cooperating extensions.
    pub(crate) notifier: Option<Arc<Notifier>>,
    /// Shared scene bridge for extensions and the UI link under test.
    pub(crate) bridge: Option<Arc<ck_render_2d::SceneBridge>>,
    /// The screen snapshot used by `window.open` in tests with a constrained display.
    pub(crate) screen: Option<window_api::ScreenCell>,
    /// UI scale limit passed to `window.open` in tests with a live graphics setting.
    pub(crate) ui_scale_limit_k: Option<u32>,
    /// More extensions for the UI VM (for example [`frame_extension`]).
    pub(crate) extensions: Vec<Extension>,
    /// A resource service: the UI VM then also gets the `texture` extension and the new scene calls work, as in a real
    /// run (`None`: as on `glfw-vulkan`).
    pub(crate) service: Option<ck_resources::ResourceService>,
    /// The directory the UI VM's `require` is rooted at (none: Lua's default `require`).
    pub(crate) modules: Option<PathBuf>,
}

/// A test-only extension that registers a `frame_update` callback, as `window.on_close_request` registers
/// `close_request` (the Lua `frame.on_update` of milestone 5-8 is not built yet): `frame.on_update(fn)` sets it and
/// `frame.on_update(nil)` clears it.
pub(crate) fn frame_extension() -> Extension {
    Extension::new("frame").callback("on_update", window_api::FRAME_UPDATE)
}

impl Harness {
    pub(crate) fn new(script: &str, extras: Extras) -> Self {
        let dir = Dir::new();
        let entry = dir.0.join("main.lua");
        fs::write(&entry, script).expect("a script");
        let notifier = extras.notifier.clone().unwrap_or_else(Notifier::new);
        let requests = extras.requests.clone().unwrap_or_default();
        let screen = extras.screen.clone().unwrap_or_default();
        let mut extension = window_api::extension_with_screen(
            requests.writer(Arc::clone(&notifier)),
            extras.headless.clone(),
            None,
            screen,
            extras.ui_scale_limit_k,
        );
        for (name, function) in extras.functions {
            extension = extension.function(name, function);
        }
        let bridge = extras
            .bridge
            .clone()
            .unwrap_or_else(|| ck_render_2d::SceneBridge::new(ck_render_2d::Filter::Nearest));
        let writer = bridge.take_writer().expect("the one writer");
        let (render, render_end) = render_api::extension_with_end(
            extras.assets,
            writer,
            extras.headless,
            extras.service.clone(),
            false,
        );
        let mut settings = VmSettings::new(
            "ui",
            entry,
            extras
                .config
                .unwrap_or_else(|| ConfigValue::Table(BTreeMap::new())),
        );
        // The completion hook the real UI VM has: the scene is published after startup and after every posted callback.
        settings.on_complete = Some(render_end.completion_hook());
        settings.extensions = vec![extension, render];
        if let Some(root) = extras.modules {
            settings.modules = ck_lua::Modules::Rooted(root);
        }
        if extras.service.is_some() {
            settings
                .extensions
                .push(crate::texture_api::extension(extras.service));
        }
        settings.extensions.extend(extras.extensions);
        settings.call_limit = 4;
        let wake_notifier = Arc::clone(&notifier);
        let after = extras.after_wake;
        settings.on_report = Some(Arc::new(move || {
            wake_notifier.wake();
            if let Some(after) = &after {
                after();
            }
        }));
        let mut owner = VmOwner::spawn(settings).expect("the UI VM spawns");
        start_vm(&mut owner, VM_WAIT).expect("started");
        let vm: UiVm = Rc::new(RefCell::new(owner));
        let slot = UiSlot::default();
        *slot.borrow_mut() = Some(Rc::clone(&vm));
        Self {
            _dir: dir,
            requests,
            notifier,
            quit: Arc::new(AtomicBool::new(false)),
            ui: CodekarlUi::new(slot),
            vm,
            notes: Rc::new(RunNotes::default()),
            bridge,
        }
    }

    pub(crate) fn env(&self) -> RunEnv {
        RunEnv {
            ui: self.ui.clone(),
            reader: self.requests.reader(),
            notifier: Arc::clone(&self.notifier),
            quit: Arc::clone(&self.quit),
            settings: LoopSettings::new(
                64,
                16,
                Duration::from_millis(200),
                Duration::from_millis(100),
            )
            .expect("settings"),
            metrics: None,
            notes: Rc::clone(&self.notes),
            bridge: Arc::clone(&self.bridge),
            wake_relay: ck_render_2d::WakeRelay::default(),
            resources: None,
            resource_config: crate::config::ResourceConfig::default(),
            max_quads: 1024,
            bindless_texture_slots: crate::config::DEFAULT_BINDLESS_TEXTURE_SLOTS,
        }
    }
}

impl Drop for Harness {
    fn drop(&mut self) {
        let mut vm = self.vm.borrow_mut();
        vm.cancel();
        let _ = vm.wait_finished(Duration::from_secs(5));
    }
}

/// A PNG of `width` x `height` RGBA8 pixels (`rgba` holds them, rows top first), written with stored (not
/// compressed) deflate blocks: enough for the application's tests to give `render.quad` a real file without a
/// PNG encoder.
pub(crate) fn png(width: u32, height: u32, rgba: &[u8]) -> Vec<u8> {
    fn crc32(bytes: &[u8]) -> u32 {
        let mut crc = u32::MAX;
        for byte in bytes {
            crc ^= u32::from(*byte);
            for _ in 0..8 {
                crc = if crc & 1 == 1 {
                    (crc >> 1) ^ 0xEDB8_8320
                } else {
                    crc >> 1
                };
            }
        }
        !crc
    }
    fn chunk(out: &mut Vec<u8>, kind: [u8; 4], data: &[u8]) {
        out.extend_from_slice(
            &u32::try_from(data.len())
                .expect("a small chunk")
                .to_be_bytes(),
        );
        let mut body = kind.to_vec();
        body.extend_from_slice(data);
        out.extend_from_slice(&body);
        out.extend_from_slice(&crc32(&body).to_be_bytes());
    }
    let mut raw = Vec::new();
    for row in rgba.chunks(width as usize * 4) {
        raw.push(0); // the filter type: none
        raw.extend_from_slice(row);
    }
    assert_eq!(
        rgba.len(),
        width as usize * height as usize * 4,
        "pixels for the size"
    );
    let (mut a, mut b) = (1_u32, 0_u32);
    for byte in &raw {
        a = (a + u32::from(*byte)) % 65_521;
        b = (b + a) % 65_521;
    }
    let mut zlib = vec![0x78, 0x01];
    let mut blocks = raw.chunks(65_535).peekable();
    while let Some(block) = blocks.next() {
        zlib.push(u8::from(blocks.peek().is_none()));
        let length = u16::try_from(block.len()).expect("a stored block");
        zlib.extend_from_slice(&length.to_le_bytes());
        zlib.extend_from_slice(&(!length).to_le_bytes());
        zlib.extend_from_slice(block);
    }
    zlib.extend_from_slice(&((b << 16) | a).to_be_bytes());
    let mut header = Vec::new();
    header.extend_from_slice(&width.to_be_bytes());
    header.extend_from_slice(&height.to_be_bytes());
    header.extend_from_slice(&[8, 6, 0, 0, 0]);
    let mut out = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    chunk(&mut out, *b"IHDR", &header);
    chunk(&mut out, *b"IDAT", &zlib);
    chunk(&mut out, *b"IEND", &[]);
    out
}

/// Runs `body` (Lua statements returning values) inside the `opened` callback of a VM named `ui` with
/// `extensions` (which must include `window`, for `window.on_opened`) and returns what it returned.
pub(crate) fn run_in_ui(extensions: &[Extension], body: &str) -> Vec<Option<ConfigValue>> {
    let dir = Dir::new();
    let entry = dir.0.join("main.lua");
    fs::write(
        &entry,
        format!("window.on_opened(function()\n{body}\nend)\n"),
    )
    .expect("a script");
    let mut settings = VmSettings::new("ui", entry, ConfigValue::Table(BTreeMap::new()));
    settings.extensions = extensions.to_vec();
    settings.call_limit = 4;
    let mut vm = VmOwner::spawn(settings).expect("the VM spawns");
    start_vm(&mut vm, VM_WAIT).expect("started");
    vm.post(window_api::OPENED, Vec::new()).expect("posted");
    let give_up = Instant::now() + VM_WAIT;
    let result = loop {
        if let Some(result) = vm.take_result() {
            break result;
        }
        assert!(Instant::now() < give_up, "the callback never answered");
        std::thread::sleep(Duration::from_millis(1));
    };
    let CallOutcome::Returned(values) = result.outcome else {
        panic!("the callback did not return: {:?}", result.outcome);
    };
    let _ = vm.stop(Duration::from_secs(5));
    values
}

/// The error text of `pcall(function() <call> end)` run by [`run_in_ui`], or `ok`. The traceback (which names
/// the scratch directory) is cut off.
pub(crate) fn error_in_ui(extensions: &[Extension], call: &str) -> String {
    let values = run_in_ui(
        extensions,
        &format!(
            "local ok, err = pcall(function() {call} end)\nif ok then return 'ok' end\nreturn tostring(err)"
        ),
    );
    let Some(Some(ConfigValue::String(full))) = values.first() else {
        panic!("not a string: {values:?}");
    };
    full.split("\nstack traceback")
        .next()
        .unwrap_or_default()
        .to_owned()
}

// ---------------------------------------------------------------------------------------------
// The headless driver (CK-126)
// ---------------------------------------------------------------------------------------------

/// One reading of a texture as the probe reported it: the name it was loaded with, the state `texture.status` gave and the
/// error text it gave (empty: none) and the revision requested so far.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Reading {
    pub(crate) name: String,
    pub(crate) state: String,
    pub(crate) error: String,
    pub(crate) requested: i64,
}

/// Lua prepended to a script the driver runs: it remembers the token of every `texture.load` by name, and after each
/// `frame_update` callback reports every texture's status to the test through `window.probe`. A script needs no change.
pub(crate) const PROBE_PRELUDE: &str = r"
local tokens, order = {}, {}
local real_load = texture.load
texture.load = function(name)
  local token = real_load(name)
  if tokens[name] == nil then order[#order + 1] = name end
  tokens[name] = token
  return token
end
local function probe_all()
  for _, name in ipairs(order) do
    local ok, status = pcall(texture.status, tokens[name])
    if ok then window.probe(name, status.state, status.error or '', status.requested) end
  end
end
local real_on_update = frame.on_update
frame.on_update = function(callback)
  if callback == nil then return real_on_update(nil) end
  return real_on_update(function(f)
    callback(f)
    probe_all()
  end)
end
";

/// The whole-case deadline of a driven run: a bug fails the case instead of hanging it.
const CASE_DEADLINE: Duration = Duration::from_secs(10);

/// The actions of the default bindings, every one reported with nothing held (the real update reports every action name).
const DEFAULT_ACTIONS: [&str; 6] = [
    "close",
    "move_down",
    "move_left",
    "move_right",
    "move_up",
    "reload_texture",
];

/// What the driver's closure may do while the run is between its start-up and its stop phase.
pub(crate) struct Drive {
    ui: CodekarlUi,
    /// The run's resource service (the observable state the driver waits on).
    pub(crate) service: ck_resources::ResourceService,
    readings: Arc<Mutex<Vec<Reading>>>,
    started: Instant,
    sequence: u64,
}

impl Drive {
    /// Posts the UI's `frame_update` callback through the same posting path the window loop uses, with a fixed `dt` and
    /// every default action idle, and waits for its answer (which must be a normal return).
    pub(crate) fn post_update(&mut self) {
        self.post_update_with(&[]);
    }

    /// [`post_update`](Self::post_update) with the named actions pressed (and held) in the snapshot, as a bound key would give.
    pub(crate) fn post_update_with(&mut self, pressed: &[&str]) {
        use ck_window::{
            ActionSnapshot, Answer, InputSnapshot, InputTick, PixelSize, UiEvent, UiLink,
            UpdateEvent, WindowMetrics,
        };
        self.sequence += 1;
        let step = Duration::from_millis(16);
        let update = UpdateEvent {
            sequence: self.sequence,
            elapsed: step,
            dt: step,
            metrics: WindowMetrics {
                points: (800, 600),
                pixels: PixelSize {
                    width: 1600,
                    height: 1200,
                },
            },
        };
        // The loop's order: the input tick first (the time controls and the stash take it), then the update.
        self.ui
            .input(&InputTick {
                dt: step,
                mode: ck_window::WindowMode::Windowed,
                metrics: update.metrics,
                input: InputSnapshot {
                    sequence: u128::from(self.sequence),
                    actions: DEFAULT_ACTIONS
                        .iter()
                        .map(|name| ActionSnapshot {
                            name: (*name).to_owned(),
                            held: pressed.contains(name),
                            pressed: pressed.contains(name),
                            released: false,
                        })
                        .collect(),
                    transitions: Vec::new(),
                    overflow: false,
                    reset: false,
                    overflow_count: 0,
                    pointer_events: Vec::new(),
                    pointer_position: None,
                    pointer_held: false,
                    pointer_overflow: false,
                    typed: Vec::new(),
                    typed_lost: false,
                    typed_epoch: 0,
                    capture: None,
                },
            })
            .expect("the tick is consumed");
        self.ui
            .post(UiEvent::Update(update))
            .expect("the update is posted");
        loop {
            if let Some(answer) = self.ui.take_answer() {
                assert_eq!(
                    answer.answer,
                    Answer::Returned,
                    "the frame_update callback returned"
                );
                return;
            }
            self.check_deadline("the frame_update answer");
            std::thread::yield_now();
        }
    }

    /// Waits until `condition` holds on the service's own state, failing the case at its deadline.
    pub(crate) fn wait_until(&mut self, what: &str, mut condition: impl FnMut(&Self) -> bool) {
        while !condition(self) {
            self.check_deadline(what);
            std::thread::yield_now();
        }
    }

    fn check_deadline(&self, what: &str) {
        assert!(
            self.started.elapsed() < CASE_DEADLINE,
            "gave up waiting for {what} after {CASE_DEADLINE:?}"
        );
    }

    /// The latest reading of every texture, by name.
    pub(crate) fn latest(&self) -> BTreeMap<String, Reading> {
        latest_readings(&self.readings.lock().unwrap_or_else(PoisonError::into_inner))
    }
}

fn latest_readings(readings: &[Reading]) -> BTreeMap<String, Reading> {
    readings
        .iter()
        .map(|reading| (reading.name.clone(), reading.clone()))
        .collect()
}

/// What a driven run left behind.
pub(crate) struct DrivenRun {
    pub(crate) status: crate::Status,
    /// The run's resource service, after the run.
    pub(crate) service: ck_resources::ResourceService,
    /// Every reading the probe reported, in order.
    pub(crate) readings: Vec<Reading>,
}

impl DrivenRun {
    /// The latest reading of every texture, by name.
    pub(crate) fn latest(&self) -> BTreeMap<String, Reading> {
        latest_readings(&self.readings)
    }
}

/// The headless composition of milestone 5-8a (service, loader pool, bridge, both VMs) run with a given configuration and
/// UI script, with a closure that runs between start-up and the stop phase and may post the UI's `frame_update` itself: the
/// production headless run posts none (no window loop exists), so this is how the incremental workloads are exercised.
pub(crate) struct HeadlessDriver {
    /// The assets directory the run reads textures from.
    pub(crate) assets: PathBuf,
    /// The UI script (the probe prelude is added to it).
    pub(crate) script: String,
    /// Extra configuration text (for example a `[runtime]` table).
    pub(crate) config: String,
}

impl HeadlessDriver {
    /// Runs the composition: `drive` runs on the run thread after the VMs started; the run then ends normally (admission
    /// closes, the VMs' `shutdown()` runs, the pool stops, the service reconciles).
    pub(crate) fn run(self, drive: impl FnOnce(&mut Drive) + 'static) -> DrivenRun {
        let dir = Dir::new();
        let ui = dir.0.join("ui.lua");
        fs::write(&ui, format!("{PROBE_PRELUDE}\n{}", self.script)).expect("the ui script");
        let config = crate::config::load_text_for_test(&format!(
            "{}\n[render]\nassets = {:?}\n\n[lua.ui]\nentry = {ui:?}\n",
            self.config, self.assets
        ));
        let readings: Arc<Mutex<Vec<Reading>>> = Arc::new(Mutex::new(Vec::new()));
        let service_out: Arc<Mutex<Option<ck_resources::ResourceService>>> =
            Arc::new(Mutex::new(None));
        let probe_into = Arc::clone(&readings);
        let probe: HostFunction = Arc::new(move |arguments| {
            let text = |index: usize| match arguments.get(index) {
                Some(Some(ConfigValue::String(text))) => text.clone(),
                _ => String::new(),
            };
            probe_into
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(Reading {
                    name: text(0),
                    state: text(1),
                    error: text(2),
                    requested: match arguments.get(3) {
                        Some(Some(ConfigValue::Integer(revision))) => *revision,
                        _ => -1,
                    },
                });
            Ok(Vec::new())
        });
        let service_slot = Arc::clone(&service_out);
        let readings_for_drive = Arc::clone(&readings);
        let status = crate::supervise_with_owner_factory(
            &config,
            crate::mode::Mode::Headless,
            crate::Shared {
                quit: Arc::new(AtomicBool::new(false)),
                notifier: Notifier::new(),
            },
            crate::Content::default(),
            |_| panic!("a headless run has no window plan"),
            move |setup| {
                let extension = setup.extension.function("probe", probe);
                let env = setup.env;
                let service = env.resources.clone().expect("a headless run has a service");
                *service_slot.lock().unwrap_or_else(PoisonError::into_inner) =
                    Some(service.clone());
                crate::Plan {
                    extension,
                    run: Some(Box::new(move |_| {
                        let mut driving = Drive {
                            ui: env.ui.clone(),
                            service,
                            readings: readings_for_drive,
                            started: Instant::now(),
                            sequence: 0,
                        };
                        drive(&mut driving);
                        env.reader.end();
                        ck_runtime::RunEnd::Finished
                    })),

                    screen: None,
                }
            },
            |wiring, _, _| crate::vm::spawns(&config.vms, &config.whole, Some(wiring)),
        );
        let service = service_out
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
            .expect("the driver saw the service");
        let readings = readings
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        DrivenRun {
            status,
            service,
            readings,
        }
    }
}

mod tests {
    use super::*;

    #[test]
    fn a_vm_that_hangs_still_ends_its_wait() {
        let dir = Dir::new();
        let entry = dir.0.join("main.lua");
        fs::write(&entry, "while true do end\n").expect("a script");
        let settings = VmSettings::new("hung", entry, ConfigValue::Table(BTreeMap::new()));
        let mut vm = VmOwner::spawn(settings).expect("the VM spawns");
        assert!(matches!(
            start_vm(&mut vm, Duration::from_millis(200)),
            Err(VmError::Deadline { .. })
        ));
        vm.cancel();
        assert!(vm.wait_finished(VM_WAIT), "a cancelled VM leaves its loop");
    }

    /// CK-643: a folder an earlier process left under this process's id kept its settings, and a test started from them.
    #[test]
    fn a_new_scratch_folder_skips_a_name_that_is_taken_and_leaves_what_is_there() {
        let parent = Dir::new();
        let planted = parent
            .0
            .join(format!("codekarl-windowed-{}-0", std::process::id()));
        let settings = planted.join("settings.toml");
        let bytes = b"[ui]\nplace_names = \"local\"\n";
        fs::create_dir(&planted).expect("plant the folder");
        fs::write(&settings, bytes).expect("plant the settings");

        let fresh = Dir::fresh(&parent.0, &AtomicUsize::new(0));
        let path = fresh.0.clone();
        assert_ne!(path, planted, "a taken name is not used");
        assert_eq!(
            fs::read_dir(&path).expect("the new folder exists").count(),
            0,
            "the new folder is empty"
        );
        assert_eq!(fs::read(&settings).expect("the planted file"), bytes);
        drop(fresh);
        assert!(!path.exists(), "the new folder is removed on drop");
        assert_eq!(fs::read(&settings).expect("the planted file"), bytes);
    }
}
