//! The configuration file: TOML, read only from `--config`.
//!
//! ```toml
//! [log]
//! level = "info"          # error | warn | info | debug | trace   (default info)
//! timestamps = true       # default true
//! colour = "auto"         # auto | always | never                 (default auto)
//!
//! [log.categories]        # optional per-category levels
//! runtime = "debug"
//!
//! [runtime]               # optional owner deadlines, each in seconds, greater than 0 and at most 60
//! start_timeout = 5       # default 5
//! stop_timeout = 5        # default 5
//! cleanup_timeout = 1     # default 1
//!
//! [window]                # optional; without a `backend` (or without the table) the run is headless
//! backend = "native-metal"   # native-metal | glfw-vulkan; `--headless` and `--backend` override it

//! [map]                   # optional; adds the map camera and six map input actions
//! directory = "../maps/fixture"
//! pan_pixels_per_frame = 4 # 1..=32, default 4
//! zoom_steps_per_second = 20 # 1..=60, default 20
//! scroll_points_per_step = 24 # 1..=256, default 24
//!
//! [game]                  # optional; without it there is no simulation. Adds the time and save input actions
//! scenario = "../scenarios/ireland-768"   # a scenario directory: its map replaces `[map] directory` (both is an error)
//! saves = "saves"         # the quicksave directory, default `saves` beside this file
//!
//! [input.bindings]        # optional; action name = the physical-key bindings that hold it (design §7.1)
//! close = ["Escape"]      # the default; an explicit empty list unbinds an action
//! move_left = ["KeyA", "ArrowLeft"]
//! reload_texture = ["Control+KeyR"]
//!
//! [frame]                 # optional; the paced UI update of the native-metal loop (design §7.1)
//! updates_per_second = 60 # an integer, 1 to 240 (default 60)
//! max_delta_seconds = 0.1 # a number from 0.000000001 (one nanosecond, the timer resolution) to 1.0 (default 0.1)
//! fps_limit = "none"      # the most frames drawn per second: an integer, 30 to 240, or "none" (default; a frame per display refresh)
//!
//! [ui.tooltips]          # optional tooltip behavior, read at startup
//! delay = 0.3            # 0..=2 seconds in 0.1-second steps
//! lock = "timer"         # timer | middle_mouse | disabled
//! lock_timer = 1.0       # 0.3..=3 seconds in 0.1-second steps
//!
//! [lua.ui]                # one table per Lua VM; the name is lowercase letters, digits and `_`
//! entry = "../scripts/ui/main.lua"   # relative to the directory of this file
//! ```
//!
//! The built-in defaults equal an empty file, which runs no VMs and no window. Every table and key is
//! optional (a `lua.<name>` table needs its `entry`), and an unknown key at any level is an error, not
//! ignored. `[input]` has one sub-table, `bindings`; what an entry may say is `ck-input`'s grammar, and its refusal
//! fails the load with its message naming the action and the entry. Both backends' loops use the bindings.
//! `[map].scroll_points_per_step` applies to precise Cocoa point deltas. GLFW exposes fractional line offsets on
//! both platforms; on macOS it scales precise trackpad deltas by 0.1 and drops the precision flag, so this setting
//! does not apply to GLFW.
//! `[frame]` has three keys, each optional with its default; a value outside its range fails the load naming the key, the
//! value and the range. Both backends' loops pace the `frame_update` callback by the first two (and post nothing until a script
//! registers one). `fps_limit` limits only the drawing, on the native Metal path: the script's updates and the game's clock keep their
//! rates, and a limit above the display's refresh changes nothing that is seen. Whether a configured backend can be opened is not checked here:
//! only a windowed run checks it (see [`crate::mode`]).
//! The whole file, not only the `lua` tables, is also copied to every VM as its `config`.

use std::collections::BTreeMap;
use std::fmt;
use std::marker::PhantomData;
use std::path::PathBuf;

use ck_lua::ConfigValue;
use ck_window::{Bindings, WindowMode};
use serde::de::value::MapAccessDeserializer;
use serde::de::{MapAccess, Visitor};
use serde::{Deserialize, Deserializer};

use crate::mode::Backend;

mod frame_and_render;
mod logging_and_runtime;
mod parse;
mod settings_overrides;

use frame_and_render::{
    DEFAULT_ASSETS, DEFAULT_UPDATES_PER_SECOND, FilterName, FpsLimit, FrameTable, RenderFields,
    RenderTable, ResourceTable, UiFields, UiTable, Vm, VmName, bindless_slots,
};
pub(crate) use frame_and_render::{
    FrameConfig, MAX_FPS_LIMIT, MIN_FPS_LIMIT, RenderConfig, ResourceConfig, VmConfig,
};
#[cfg(test)]
use logging_and_runtime::Seconds;
use logging_and_runtime::{BindingsTable, InputTable, Log, Runtime, Window};
pub(crate) use logging_and_runtime::{LogConfig, OwnerDeadlines};
#[cfg(test)]
pub(crate) use parse::load_text_for_test;
pub(crate) use parse::{checked_tooltip_tenths, load};
#[cfg(test)]
use parse::{load_without_settings, parse, to_config_value};
use parse::{parse_tooltips, ui_scale_k};
pub(crate) use settings_overrides::REBINDABLE_ACTIONS;
use settings_overrides::load_settings;

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    #[serde(default)]
    input: InputTable,
    #[serde(default)]
    log: Log,
    #[serde(default)]
    runtime: Runtime,
    #[serde(default)]
    resources: ResourceTable,
    #[serde(default)]
    window: Window,
    #[serde(default)]
    map: Option<MapTable>,
    #[serde(default)]
    game: Option<GameTable>,
    #[serde(default)]
    render: RenderTable,
    #[serde(default)]
    ui: UiTable,
    #[serde(default)]
    frame: FrameTable,
    #[serde(default)]
    debug: DebugTable,
    #[serde(default)]
    lua: BTreeMap<VmName, Vm>,
}

/// The persisted settings on the development tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct DebugSettings {
    pub(crate) level: u32,
    pub(crate) rate: &'static str,
    pub(crate) show_proposed_glossary_entries: bool,
}

impl Default for DebugSettings {
    fn default() -> Self {
        Self {
            level: 0,
            rate: "frames",
            show_proposed_glossary_entries: false,
        }
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
struct DebugFields {
    level: Option<toml::Value>,
    rate: Option<String>,
    show_proposed_glossary_entries: Option<toml::Value>,
}

#[derive(Debug, Default)]
struct DebugTable(DebugFields);

impl<'de> Deserialize<'de> for DebugTable {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        table_only(deserializer, "a table for `debug`").map(DebugTable)
    }
}

/// `[map]`: the map directory and the paced camera control rates.
#[derive(Debug, Default)]
struct MapFields {
    directory: Option<PathBuf>,
    pan_pixels_per_frame: Option<i64>,
    zoom_steps_per_second: Option<i64>,
    scroll_points_per_step: Option<i64>,
}

impl<'de> Deserialize<'de> for MapFields {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize, Default)]
        #[serde(deny_unknown_fields, default)]
        struct Fields {
            directory: Option<PathBuf>,
            pan_pixels_per_frame: Option<i64>,
            zoom_steps_per_second: Option<i64>,
            scroll_points_per_step: Option<i64>,
        }

        let fields: Fields = table_only(deserializer, "a table for `map`")?;
        Ok(Self {
            directory: fields.directory,
            pan_pixels_per_frame: fields.pan_pixels_per_frame,
            zoom_steps_per_second: fields.zoom_steps_per_second,
            scroll_points_per_step: fields.scroll_points_per_step,
        })
    }
}

#[derive(Debug, Default)]
struct MapTable(MapFields);

impl<'de> Deserialize<'de> for MapTable {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        table_only(deserializer, "a table for `map`").map(Self)
    }
}

/// `[game]`: the scenario the simulation runs and the quicksave directory.
#[derive(Debug, Default)]
struct GameFields {
    scenario: Option<PathBuf>,
    saves: Option<PathBuf>,
    events_fixture: Option<PathBuf>,
}

impl<'de> Deserialize<'de> for GameFields {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize, Default)]
        #[serde(deny_unknown_fields, default)]
        struct Fields {
            scenario: Option<PathBuf>,
            saves: Option<PathBuf>,
            events_fixture: Option<PathBuf>,
        }

        let fields: Fields = table_only(deserializer, "a table for `game`")?;
        Ok(Self {
            scenario: fields.scenario,
            saves: fields.saves,
            events_fixture: fields.events_fixture,
        })
    }
}

#[derive(Debug, Default)]
struct GameTable(GameFields);

impl<'de> Deserialize<'de> for GameTable {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        table_only(deserializer, "a table for `game`").map(Self)
    }
}

/// Deserializes a `T` from a table (`[name]` or an inline table) and from nothing else. Serde's derived
/// struct deserialization would also accept an array, reading its members positionally.
fn table_only<'de, T, D>(deserializer: D, expecting: &'static str) -> Result<T, D::Error>
where
    T: Deserialize<'de>,
    D: Deserializer<'de>,
{
    struct TableOnly<T>(&'static str, PhantomData<T>);

    impl<'de, T: Deserialize<'de>> Visitor<'de> for TableOnly<T> {
        type Value = T;

        fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
            formatter.write_str(self.0)
        }

        fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<T, A::Error> {
            T::deserialize(MapAccessDeserializer::new(map))
        }
    }

    deserializer.deserialize_map(TableOnly(expecting, PhantomData))
}

/// Everything the file says: logging, the owner deadlines, the VMs and the whole file as a value.
#[derive(Debug, PartialEq)]
pub(crate) struct Config {
    /// `[ui] scale` as `k` (2, 3 or 4), the limit on the UI scale of a window opened in screen pixels, if the file sets one.
    pub(crate) ui_scale_limit_k: Option<u32>,
    pub(crate) settings_base_graphics: GraphicsSettings,
    pub(crate) graphics: GraphicsSettings,
    /// Startup-only tooltip settings.
    pub(crate) tooltips: TooltipsConfig,
    /// Effective `[map]` controls, including settings-file overrides even when no map is present.
    pub(crate) map_settings: MapSettings,
    /// The settings file is anchored to the configured saves directory; `None` means this run had no `--config`.
    pub(crate) settings_file: Option<PathBuf>,
    /// Values the settings file overrides, retained so a later set/reset writes only those overrides.
    pub(crate) settings_overrides: SettingsOverrides,
    /// The configuration-file values to which a tab reset returns.
    pub(crate) settings_base_tooltips: TooltipsConfig,
    pub(crate) settings_base_map: MapSettings,
    /// Configuration-file bindings before the player settings overlay.
    pub(crate) settings_base_bindings: Bindings,
    /// Startup settings-file warnings, emitted after the configured logger is installed.
    pub(crate) settings_warnings: Vec<String>,
    pub(crate) log: LogConfig,
    pub(crate) deadlines: OwnerDeadlines,
    /// The VMs in name order (they start in this order and stop in reverse).
    pub(crate) vms: Vec<VmConfig>,
    /// The `[window]` table's backend, if the file names one: none means a headless run.
    pub(crate) window_backend: Option<Backend>,
    /// Optional map input and camera controls. The path is relative to the configuration file. With `[game] scenario` the
    /// map is the scenario's, and the directory is the scenario directory.
    pub(crate) map: Option<MapConfig>,
    /// The `[game]` table: the simulation's scenario and quicksave directory. Without it there is no simulation.
    pub(crate) game: Option<GameConfig>,
    /// Resource-service and backend limits, with defaults filled in.
    pub(crate) resources: ResourceConfig,
    /// The `[render]` table, with its defaults.
    pub(crate) render: RenderConfig,
    /// The `[frame]` table, with its defaults.
    pub(crate) frame: FrameConfig,
    /// The effective debug layer settings, including settings-file overrides.
    pub(crate) debug: DebugSettings,
    /// Configuration-file debug values restored by `settings.reset("debug")`.
    pub(crate) settings_base_debug: DebugSettings,
    /// The `[input.bindings]` table, validated, with the defaults of design §7.1 filling every action the file does
    /// not name (an explicit empty list unbinds). Read-only after load, like the other settings.
    pub(crate) bindings: Bindings,
    /// The whole file, which every VM sees as its `config`.
    pub(crate) whole: ConfigValue,
}

/// Startup-only tooltip delay and lock policy.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct TooltipsConfig {
    pub(crate) delay: f64,
    pub(crate) lock: &'static str,
    pub(crate) lock_timer: f64,
}

/// The three settings that control map input, whether or not a map is loaded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct MapSettings {
    pub(crate) pan_pixels_per_frame: u32,
    pub(crate) zoom_steps_per_second: u32,
    pub(crate) scroll_points_per_step: u32,
}

impl Default for MapSettings {
    fn default() -> Self {
        Self {
            pan_pixels_per_frame: 4,
            zoom_steps_per_second: 20,
            scroll_points_per_step: 24,
        }
    }
}

/// Validated values present in `settings.toml`; absent keys inherit their config/default values.
#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) struct SettingsOverrides {
    pub(crate) tooltip_delay: Option<f64>,
    pub(crate) tooltip_lock: Option<&'static str>,
    pub(crate) tooltip_lock_timer: Option<f64>,
    pub(crate) map_pan_pixels_per_frame: Option<u32>,
    pub(crate) map_zoom_steps_per_second: Option<u32>,
    pub(crate) map_scroll_points_per_step: Option<u32>,
    pub(crate) ui_scale_limit_k: Option<u32>,
    pub(crate) ui_list_look: Option<&'static str>,
    pub(crate) ui_colours: BTreeMap<String, String>,
    /// The kept `[ui] place_names`: which name of a place the player sees (CK-423).
    pub(crate) ui_place_names: Option<&'static str>,
    pub(crate) window_width: Option<u32>,
    pub(crate) window_height: Option<u32>,
    pub(crate) window_mode: Option<WindowMode>,
    /// The kept `[frame] fps_limit`: `Some(None)` is a kept `"none"`, which differs from the configuration's value.
    #[expect(
        clippy::option_option,
        reason = "absent, kept `none` and a kept number are three different overrides"
    )]
    pub(crate) frame_fps_limit: Option<Option<u32>>,
    pub(crate) frame_vsync: Option<bool>,
    pub(crate) debug_level: Option<u32>,
    pub(crate) debug_rate: Option<&'static str>,
    pub(crate) show_proposed_glossary_entries: Option<bool>,
    pub(crate) bindings: BTreeMap<String, Vec<String>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct GraphicsSettings {
    pub(crate) scale_limit_k: Option<u32>,
    pub(crate) list_look: &'static str,
    /// Which name of a place is shown, `"english"` (the default, falling back to the local name) or `"local"` (CK-423).
    pub(crate) place_names: &'static str,
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) mode: WindowMode,
    /// The most frames drawn per second, 30 to 240 (`None`: no limit, a frame per display refresh; CK-313).
    pub(crate) fps_limit: Option<u32>,
    /// Whether native presentation waits for the display refresh (default on; CK-344).
    pub(crate) vsync: bool,
}

impl Default for GraphicsSettings {
    fn default() -> Self {
        Self {
            scale_limit_k: None,
            list_look: "cards",
            place_names: crate::place_names::ENGLISH,
            width: 1280,
            height: 800,
            mode: WindowMode::Windowed,
            fps_limit: None,
            vsync: true,
        }
    }
}

impl Default for TooltipsConfig {
    fn default() -> Self {
        Self {
            delay: 0.3,
            lock: "timer",
            lock_timer: 1.0,
        }
    }
}

impl TooltipsConfig {
    fn value(self) -> ConfigValue {
        ConfigValue::Table(BTreeMap::from([
            ("delay".to_owned(), ConfigValue::Float(self.delay)),
            ("lock".to_owned(), ConfigValue::String(self.lock.to_owned())),
            ("lock_timer".to_owned(), ConfigValue::Float(self.lock_timer)),
        ]))
    }

    /// The read-only `settings.tooltips()` extension.
    pub(crate) fn extension(self) -> ck_lua::Extension {
        use std::sync::Arc;
        ck_lua::Extension::new("settings").function(
            "tooltips",
            Arc::new(move |arguments| {
                if !arguments.is_empty() {
                    return Err("settings.tooltips: expected no arguments".to_owned());
                }
                Ok(vec![self.value()])
            }),
        )
    }
}

/// Validated map configuration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct MapConfig {
    pub(crate) directory: PathBuf,
    pub(crate) pan_pixels_per_frame: u32,
    pub(crate) zoom_steps_per_second: u32,
    pub(crate) scroll_points_per_step: u32,
}

/// Validated `[game]` configuration. Both paths are relative to the configuration file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct GameConfig {
    /// The scenario directory.
    pub(crate) scenario: PathBuf,
    /// The quicksave directory.
    pub(crate) saves: PathBuf,
    /// Optional event-log fixture, relative to the configuration.
    pub(crate) events_fixture: Option<PathBuf>,
}

/// The default `[resources] max_textures` of the application: the milestone 7 application uses about a hundred textures (the pixel
/// font's glyphs, the panel, the checker and the map), so 2,048 is about twenty times what it needs. The resource service's own
/// default (65,536) is for the scale runs, which set their limits explicitly.
pub(crate) const DEFAULT_MAX_TEXTURES: u32 = 2_048;

/// The default `[resources] max_extra_revisions` (design §7.1).
pub(crate) const DEFAULT_MAX_EXTRA_REVISIONS: usize = 1_024;

/// The default `bindless_texture_slots` (design §7.1): it covers `max_textures + max_extra_revisions + 1` (3,073) with room to
/// spare. The size is a cost, not only a capacity: `MoltenVK` walks the whole table at every scene draw (about 20 ns a slot), so the
/// former 131,072-slot default cost 2.8 ms of encode a frame on `glfw-vulkan` against 0.28 ms for 4,096 (CK-201). A larger table
/// is configured with `[render] bindless_texture_slots` and the `[resources]` limits it must cover.
pub(crate) const DEFAULT_BINDLESS_TEXTURE_SLOTS: u32 = 4_096;

/// The default quicksave directory, beside the configuration file.
const DEFAULT_SAVES: &str = "saves";

/// The time and save actions with their default keys, added only when `[game] scenario` is set.
const GAME_BINDINGS: [(&str, &str); 13] = [
    ("time_pause", "Space"),
    ("time_speed_1", "Digit1"),
    ("time_speed_2", "Digit2"),
    ("time_speed_3", "Digit3"),
    ("time_speed_4", "Digit4"),
    ("time_speed_5", "Digit5"),
    ("time_faster", "BracketRight"),
    ("time_slower", "BracketLeft"),
    ("game_quicksave", "F5"),
    ("game_quickload", "F9"),
    ("game_find", "KeyF"),
    ("window_fullscreen", "F11"),
    ("debug_layer", "F3"),
];

impl Default for Config {
    /// The built-in defaults: the same as an empty file, so no VMs.
    fn default() -> Self {
        Self {
            ui_scale_limit_k: None,
            settings_base_graphics: GraphicsSettings::default(),
            graphics: GraphicsSettings::default(),
            tooltips: TooltipsConfig::default(),
            map_settings: MapSettings::default(),
            settings_file: None,
            settings_overrides: SettingsOverrides::default(),
            settings_base_tooltips: TooltipsConfig::default(),
            settings_base_map: MapSettings::default(),
            settings_base_bindings: ck_window::LoopSettings::default().bindings().clone(),
            settings_warnings: Vec::new(),
            log: LogConfig::default(),
            deadlines: OwnerDeadlines::default(),
            vms: Vec::new(),
            window_backend: None,
            map: None,
            game: None,
            resources: ResourceConfig::default(),
            render: RenderConfig::default(),
            frame: FrameConfig::default(),
            debug: DebugSettings::default(),
            settings_base_debug: DebugSettings::default(),
            bindings: ck_window::LoopSettings::default().bindings().clone(),
            whole: ConfigValue::Table(BTreeMap::new()),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::ffi::OsStr;
    use std::fs;
    use std::path::Path;
    use std::time::Duration;

    use ck_log::{ColourMode, Level};
    use ck_render_2d::Filter as ImageFilter;
    use ck_resources::ResourceLimits;

    use super::*;

    const PATH: &str = "/tmp/codekarl-test/config.toml";

    fn input_action<'a>(
        snapshot: &'a ck_input::InputSnapshot,
        name: &str,
    ) -> &'a ck_input::ActionSnapshot {
        snapshot
            .actions
            .iter()
            .find(|state| state.name == name)
            .unwrap_or_else(|| panic!("missing action {name}"))
    }

    fn parse_config(text: &str) -> Result<Config, String> {
        parse(Path::new(PATH), text)
    }

    fn parse_text(text: &str) -> Result<LogConfig, String> {
        parse_config(text).map(|config| config.log)
    }

    #[test]
    fn the_defaults_equal_an_empty_file_and_an_empty_log_table() {
        let defaults = LogConfig::default();
        assert_eq!(defaults.level, Level::Info);
        assert!(defaults.timestamps);
        assert_eq!(defaults.colour, ColourMode::Auto);
        assert!(defaults.categories.is_empty());
        assert_eq!(parse_text(""), Ok(LogConfig::default()));
        assert_eq!(parse_text("[log]\n"), Ok(LogConfig::default()));
        assert_eq!(parse_text("# only a comment\n"), Ok(LogConfig::default()));
    }

    #[test]
    fn shipped_game_config_loads_existing_game_inputs_and_selects_the_default_binary() {
        #[derive(Default)]
        struct Sink(std::sync::Mutex<Option<ck_render_2d::Snapshot>>);
        impl ck_render_2d::QuadSink for Sink {
            fn publish(&self, snapshot: ck_render_2d::Snapshot) -> Option<ck_render_2d::Snapshot> {
                self.0.lock().unwrap().replace(snapshot)
            }
        }
        let app = Path::new(env!("CARGO_MANIFEST_DIR"));
        let root = app.join("../..");
        let config_path = root.join("config/game.toml");
        let config =
            load_without_settings(&config_path).expect("the shipped game configuration loads");

        assert_eq!(config.render.filter, ImageFilter::Nearest);
        let sink = std::sync::Arc::new(Sink::default());
        crate::scene_bridge(&config)
            .attach(
                &ck_window::WindowDesc {
                    title: "filter witness".into(),
                    width: 200,
                    height: 100,
                    clear: [0.0; 3],
                    ..Default::default()
                },
                ck_window::PixelSize {
                    width: 200,
                    height: 100,
                },
                sink.clone(),
            )
            .unwrap();
        assert_eq!(
            sink.0.lock().unwrap().as_ref().unwrap().filter,
            ck_render_2d::Filter::Nearest
        );

        let assets = config.render.assets.expect("render assets are configured");
        assert!(
            assets.is_dir(),
            "missing assets directory: {}",
            assets.display()
        );
        let game = config.game.expect("the game is configured");
        assert!(
            game.scenario.is_dir(),
            "missing scenario: {}",
            game.scenario.display()
        );
        assert_eq!(game.saves, config_path.parent().unwrap().join("../saves"));
        for name in ["ui", "gameplay"] {
            let vm = config
                .vms
                .iter()
                .find(|vm| vm.name == name)
                .expect("configured VM");
            assert!(
                vm.entry.is_file(),
                "missing {} entry: {}",
                name,
                vm.entry.display()
            );
        }

        let manifest: toml::Value =
            toml::from_str(&fs::read_to_string(app.join("Cargo.toml")).expect("read app manifest"))
                .expect("the app manifest is valid TOML");
        assert_eq!(
            manifest["package"]["default-run"].as_str(),
            Some("codekarl")
        );
    }

    mod resources_and_map_tests;
    mod runtime_frame_and_lua_tests;
    mod settings_overrides_tests;
    mod window_input_render_game_tests;
}
