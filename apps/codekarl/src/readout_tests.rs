//! The UI script (`scripts/ui/main.lua`) and its widget library (`scripts/ui/lib/`), run for real over the shipped pixel font and a
//! scene that only records what it is asked to do: the text helpers, the date readout, the hover tooltip and the idle rule.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

pub(crate) const PLACE_TOOLTIP_TEST_FIXTURE: &str = r#"
require("lib.classes").set_revision(0)
game.places = function() return {{id = "town", name = "Alpha", kind = "town", size = 1}} end
game.place = function(id, revision)
  if id ~= "town" or revision ~= 0 then return nil end
  return {id = id, workers = 0, dependents = 0, pops = {},
    land = {usable = {}, land = {}, sea = 0},
    last_month = {closed = true, produced = {}, used_by_pops = {}, lost = {}}}
end
"#;

const TWO_PLACE_TOOLTIP_TEST_FIXTURE: &str = r#"
require("lib.classes").set_revision(0)
game.places = function()
  return {
    {id = "town", name = "Alpha", kind = "town", size = 1},
    {id = "beta", name = "Beta", kind = "town", size = 1},
  }
end
game.place = function(id, revision)
  if (id ~= "town" and id ~= "beta") or revision ~= 0 then return nil end
  return {id = id, workers = 0, dependents = 0, pops = {},
    land = {usable = {}, land = {}, sea = 0},
    last_month = {closed = true, produced = {}, used_by_pops = {}, lost = {}}}
end
"#;

use ck_lua::{CallOutcome, ConfigValue, Extension, HostFunction, Modules, VmOwner, VmSettings};
use ck_render_2d::{Filter, QuadSink, SceneBridge, Snapshot};
use ck_resources::{Assets, Mode, ResourceLimits, ResourceService, ServiceWakes};
use ck_window::PixelSize;
use ck_window::{Notifier, Requests, WindowDesc};

use crate::config::TooltipsConfig;
use crate::frame_api::{self, FrameBackend, FrameRegistration};
use crate::game::core::Message;
use crate::game::slot::{PauseReason, SimSnapshot};
use crate::testing::{Dir, VM_WAIT, start_vm};
use crate::window_api::FRAME_UPDATE;
use crate::{font, game_api, window_api};

type Log = Arc<Mutex<Vec<String>>>;
type SceneCalls = Arc<Mutex<Vec<ObservedHostCall>>>;

#[derive(Clone, Debug, PartialEq)]
struct ObservedHostCall {
    name: String,
    arguments: Vec<Option<ConfigValue>>,
    result: Vec<ConfigValue>,
}

fn show(value: &ConfigValue) -> String {
    match value {
        ConfigValue::Integer(number) => number.to_string(),
        ConfigValue::Float(number) => number.to_string(),
        ConfigValue::String(text) => text.clone(),
        ConfigValue::Bool(flag) => flag.to_string(),
        other => format!("{other:?}"),
    }
}

fn field(table: &ConfigValue, name: &str) -> String {
    match table {
        ConfigValue::Table(fields) => fields.get(name).map(show).unwrap_or_default(),
        _ => String::new(),
    }
}

pub(crate) fn push(log: &Log, line: String) {
    log.lock()
        .unwrap_or_else(PoisonError::into_inner)
        .push(line);
}

/// A function that records `<name> <arguments>` and returns nothing.
pub(crate) fn recording(log: &Log, name: &'static str) -> HostFunction {
    let log = Arc::clone(log);
    Arc::new(move |arguments| {
        let arguments: Vec<String> = arguments.iter().flatten().map(show).collect();
        push(
            &log,
            format!("{name} {}", arguments.join(" "))
                .trim_end()
                .to_owned(),
        );
        Ok(Vec::new())
    })
}

/// The shipped UI scripts' directory: the root of the UI VM's `require`.
fn ui_scripts() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/ui")
}

/// A UI VM over a recording scene with the real pixel font, the `game` and `frame` extensions and `require` rooted at the
/// shipped `scripts/ui`: the script is the shipped `main.lua` followed by a tail (`new`), or just a script (`script`).
pub(crate) struct Readout {
    owner: VmOwner,
    log: Log,
    tints: Log,
    scene_calls: SceneCalls,
    registered: Arc<AtomicBool>,
    hover_registered: Arc<AtomicBool>,
    frame: FrameRegistration,
    controls: std::sync::mpsc::Receiver<Message>,
    sequence: u32,
    _dir: Dir,
}

impl Readout {
    /// The UI script (`scripts/ui/main.lua`, as shipped) followed by `tail`.
    pub(crate) fn new(tail: &str) -> Self {
        Self::new_with_graphics(tail, 1280, 800)
    }

    fn new_with_graphics(tail: &str, width: u32, height: u32) -> Self {
        let shipped =
            fs::read_to_string(ui_scripts().join("main.lua")).expect("the shipped UI script");
        Self::script(&format!(
            "settings.graphics = function() return {{width={width}, height={height}, list_look='cards'}} end\n\
             local real_open = window.open\n\
             window.open = function(spec) window.test_open_spec = spec return real_open(spec) end\n\
             {shipped}\n{tail}\n"
        ))
    }

    /// `script` as the UI script.
    pub(crate) fn script(script: &str) -> Self {
        Self::with_options(script, TooltipsConfig::default(), None)
    }

    pub(crate) fn script_with_tooltips(script: &str, tooltips: TooltipsConfig) -> Self {
        Self::with_options(script, tooltips, None)
    }

    pub(crate) fn script_with_tooltips_and_initial_serial(
        script: &str,
        tooltips: TooltipsConfig,
        initial_serial: u64,
    ) -> Self {
        Self::with_initial_serial(script, tooltips, initial_serial)
    }

    pub(crate) fn script_with_glossary(script: &str, glossary: &str) -> Self {
        Self::with_options(script, TooltipsConfig::default(), Some(glossary))
    }

    pub(crate) fn script_with_glossary_and_tooltips(
        script: &str,
        glossary: &str,
        tooltips: TooltipsConfig,
    ) -> Self {
        Self::with_options(script, tooltips, Some(glossary))
    }

    fn with_options(script: &str, tooltips: TooltipsConfig, glossary_text: Option<&str>) -> Self {
        Self::with_optional_serial(script, tooltips, glossary_text, None)
    }

    fn with_initial_serial(script: &str, tooltips: TooltipsConfig, initial_serial: u64) -> Self {
        Self::with_optional_serial(script, tooltips, None, Some(initial_serial))
    }

    fn with_optional_serial(
        script: &str,
        tooltips: TooltipsConfig,
        glossary_text: Option<&str>,
        initial_serial: Option<u64>,
    ) -> Self {
        let dir = Dir::new();
        let entry = dir.0.join("main.lua");
        fs::write(&entry, script).expect("the script");
        let modules_root = if let Some(initial_serial) = initial_serial {
            let root = dir.0.join("modules");
            Self::copy_directory(&ui_scripts(), &root);
            let tooltip = root.join("lib/tooltip.lua");
            let source = fs::read_to_string(&tooltip).expect("the tooltip library");
            let source = source.replacen(
                "local serial = 0",
                &format!("local serial = {initial_serial}"),
                1,
            );
            fs::write(tooltip, source).expect("the test tooltip library");
            root
        } else {
            ui_scripts()
        };
        let log = Log::default();
        let tints = Log::default();
        let scene_calls = SceneCalls::default();
        let notifier = Notifier::new();
        let requests = Requests::new();
        let mut window = window_api::extension(requests.writer(Arc::clone(&notifier)), None, None);
        // A record goes to both logs, so that the tints can be read between the script's marks too.
        let (record_geometry, record_tints) =
            (recording(&log, "record"), recording(&tints, "record"));
        window = window.function(
            "record",
            Arc::new(move |arguments| {
                record_tints(arguments)?;
                record_geometry(arguments)
            }),
        );
        let registered = Arc::new(AtomicBool::new(false));
        let hover_registered = Arc::new(AtomicBool::new(false));
        let (control_sender, controls) = std::sync::mpsc::channel();
        let assets = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
        let shipped_font = Arc::new(font::load_all(&assets).expect("the shipped fonts"));
        let config = ConfigValue::Table(BTreeMap::new());
        let frame = FrameRegistration::default();
        let mut settings = VmSettings::new("ui", entry, config);
        settings.modules = Modules::Rooted(modules_root);
        settings.extensions = vec![window];
        settings.extensions.extend(observed_scene(
            &log,
            &tints,
            &assets,
            Arc::clone(&scene_calls),
        ));
        settings
            .extensions
            .push(font::extension(Arc::clone(&shipped_font)));
        settings.extensions.push(crate::theme::extension(Arc::new(
            crate::theme::load(&assets).expect("the shipped theme"),
        )));
        settings.extensions.push(frame_api::extension(
            false,
            FrameBackend::Headless,
            frame.clone(),
        ));
        settings.extensions.push(game_api::extension(
            Arc::clone(&registered),
            Arc::clone(&hover_registered),
            Arc::new(|| {}),
            crate::game::controls::SimControls::new(control_sender),
        ));
        settings.extensions.push(tooltips.extension());
        let glossary = match glossary_text {
            Some(text) => crate::glossary::parse(text, &shipped_font).expect("fixture glossary"),
            None => crate::glossary::load(&assets, &shipped_font).expect("the shipped glossary"),
        };
        settings
            .extensions
            .push(crate::glossary::extension(Arc::new(glossary), || false));
        settings.call_limit = 4;
        let mut owner = VmOwner::spawn(settings).expect("the UI VM spawns");
        start_vm(&mut owner, VM_WAIT).expect("started");
        Self {
            owner,
            log,
            tints,
            scene_calls,
            registered,
            hover_registered,
            frame,
            controls,
            sequence: 0,
            _dir: dir,
        }
    }

    fn copy_directory(source: &std::path::Path, destination: &std::path::Path) {
        fs::create_dir_all(destination).expect("the test module directory");
        for entry in fs::read_dir(source).expect("the shipped UI scripts") {
            let entry = entry.expect("a UI script entry");
            let target = destination.join(entry.file_name());
            if entry.file_type().expect("the UI script type").is_dir() {
                Self::copy_directory(&entry.path(), &target);
            } else {
                fs::copy(entry.path(), target).expect("the UI script copy");
            }
        }
    }

    /// Whether the script has a `frame_update` callback registered.
    pub(crate) fn frame_registered(&self) -> bool {
        self.frame.state().1
    }

    /// The tints, in order: `create <quad> <colour>` for a quad created with one, and `set_tint <quad> <colour>`.
    pub(crate) fn tints(&self) -> Vec<String> {
        self.tints
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    pub(crate) fn entries(&self) -> Vec<String> {
        self.log
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    fn observed_calls(&self) -> Vec<ObservedHostCall> {
        self.scene_calls
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    fn clear_observed_calls(&self) {
        self.scene_calls
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clear();
    }

    pub(crate) fn controls(&self) -> Vec<crate::game::controls::Control> {
        self.controls
            .try_iter()
            .filter_map(|message| match message {
                Message::Control(control) => Some(control),
                _ => None,
            })
            .collect()
    }

    /// The entries after the `n`th `record mark` entry, up to the next one.
    pub(crate) fn after_mark(&self, n: usize) -> Vec<String> {
        let entries = self.entries();
        let marks: Vec<usize> = entries
            .iter()
            .enumerate()
            .filter(|(_, entry)| entry.as_str() == "record mark")
            .map(|(index, _)| index)
            .collect();
        let start = marks[n - 1] + 1;
        let end = marks.get(n).copied().unwrap_or(entries.len());
        entries[start..end].to_vec()
    }

    /// The tints after the `n`th `record mark`, up to the next one (see [`tints`](Self::tints)).
    pub(crate) fn tints_after_mark(&self, n: usize) -> Vec<String> {
        let entries = self.tints();
        let marks: Vec<usize> = entries
            .iter()
            .enumerate()
            .filter(|(_, entry)| entry.as_str() == "record mark")
            .map(|(index, _)| index)
            .collect();
        let start = marks[n - 1] + 1;
        let end = marks.get(n).copied().unwrap_or(entries.len());
        entries[start..end].to_vec()
    }

    /// Posts `game_time` with `snapshot` and waits for the call to end.
    pub(crate) fn deliver(&mut self, snapshot: &SimSnapshot) {
        let id = self
            .owner
            .post(game_api::GAME_TIME, vec![game_api::time_table(snapshot)])
            .expect("posted");
        let deadline = Instant::now() + VM_WAIT;
        loop {
            if let Some(result) = self.owner.take_result() {
                assert_eq!(result.id, id);
                assert!(
                    matches!(result.outcome, CallOutcome::Returned(_)),
                    "{:?}",
                    result.outcome
                );
                return;
            }
            assert!(Instant::now() < deadline, "the callback did not return");
            std::thread::yield_now();
        }
    }

    fn deliver_select(&mut self, id: &str, name: &str, kind: &str, size: u8) {
        let arguments = game_api::select_arguments(&crate::map_app::Selection {
            seq: 1,
            id: id.to_owned(),
            name: name.to_owned(),
            kind: kind.to_owned(),
            size,
            abandoned: false,
        });
        let id = self
            .owner
            .post(game_api::GAME_SELECT, arguments)
            .expect("posted");
        let deadline = Instant::now() + VM_WAIT;
        loop {
            if let Some(result) = self.owner.take_result() {
                assert_eq!(result.id, id);
                assert!(
                    matches!(result.outcome, CallOutcome::Returned(_)),
                    "{:?}",
                    result.outcome
                );
                return;
            }
            assert!(Instant::now() < deadline, "the callback did not return");
            std::thread::yield_now();
        }
    }

    pub(crate) fn deliver_hover(&mut self, hover: Option<(&str, &str, i64, i64, i64)>) {
        let arguments = hover.map_or_else(Vec::new, |(id, name, left, right, y)| {
            vec![ConfigValue::Table(BTreeMap::from([
                ("id".to_owned(), ConfigValue::String(id.to_owned())),
                ("name".to_owned(), ConfigValue::String(name.to_owned())),
                ("left".to_owned(), ConfigValue::Integer(left)),
                ("right".to_owned(), ConfigValue::Integer(right)),
                ("y".to_owned(), ConfigValue::Integer(y)),
            ]))]
        });
        let id = self
            .owner
            .post(game_api::GAME_HOVER, arguments)
            .expect("posted");
        let deadline = Instant::now() + VM_WAIT;
        loop {
            if let Some(result) = self.owner.take_result() {
                assert_eq!(result.id, id);
                assert!(
                    matches!(result.outcome, CallOutcome::Returned(_)),
                    "{:?}",
                    result.outcome
                );
                return;
            }
            assert!(Instant::now() < deadline, "the callback did not return");
            std::thread::yield_now();
        }
    }

    /// Posts a `frame_update` for a window of `width` by `height` points (with `pointer`, if any) and waits for the call to end.
    pub(crate) fn update(&mut self, width: i64, height: i64, pointer: Option<ConfigValue>) {
        self.sequence += 1;
        let mut fields = BTreeMap::from([
            ("dt".to_owned(), ConfigValue::Float(0.016)),
            ("elapsed".to_owned(), ConfigValue::Float(0.016)),
            (
                "sequence".to_owned(),
                ConfigValue::Integer(i64::from(self.sequence)),
            ),
            ("width".to_owned(), ConfigValue::Integer(width)),
            ("height".to_owned(), ConfigValue::Integer(height)),
            ("actions".to_owned(), ConfigValue::Table(BTreeMap::new())),
            ("transitions".to_owned(), ConfigValue::Array(Vec::new())),
            ("overflow".to_owned(), ConfigValue::Bool(false)),
            ("reset".to_owned(), ConfigValue::Bool(false)),
        ]);
        if let Some(pointer) = pointer {
            fields.insert("pointer".to_owned(), pointer);
        }
        let id = self
            .owner
            .post(FRAME_UPDATE, vec![ConfigValue::Table(fields)])
            .expect("posted");
        let deadline = Instant::now() + VM_WAIT;
        loop {
            if let Some(result) = self.owner.take_result() {
                assert_eq!(result.id, id);
                assert!(
                    matches!(result.outcome, CallOutcome::Returned(_)),
                    "{:?}",
                    result.outcome
                );
                return;
            }
            assert!(Instant::now() < deadline, "the callback did not return");
            std::thread::yield_now();
        }
    }
}

impl Drop for Readout {
    fn drop(&mut self) {
        self.owner.cancel();
        let _ = self.owner.wait_finished(Duration::from_secs(5));
    }
}

pub(crate) fn snapshot(hour: u8, speed: u8, paused: Option<PauseReason>) -> SimSnapshot {
    let date = ck_sim::Date {
        year: 768,
        month: 10,
        day: 9,
        hour,
    };
    SimSnapshot {
        tick: ck_sim::GameTime::from_date(date).expect("a valid date"),
        date,
        speed: ck_sim::Speed::new(speed).expect("a speed"),
        paused,
        unsaved: false,
        layers: ck_sim::MapLayers::default(),
        log_choices: ck_sim::LogChoices::default(),
        economy_revision: 0,
        history_revision: 0,
        economy: None,
        expeditions: Arc::new(Vec::new()),
        pop_trade: Arc::new(Vec::new()),
        weather: Arc::new(BTreeMap::new()),
        events: Arc::new(Vec::new()),
        events_revision: 0,
        world: 0,
    }
}

mod standin_refusals;
mod strict_scene;
mod text_and_time_bar;
mod tooltips;

use self::strict_scene::observed_scene;
