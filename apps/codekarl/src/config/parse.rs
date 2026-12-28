//! Loading, parsing and validating configuration files into [`Config`].

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use ck_lua::ConfigValue;
use ck_render_2d::{Filter as ImageFilter, SceneLimits};
use ck_window::Bindings;

use super::{
    BindingsTable, Config, DEFAULT_ASSETS, DEFAULT_SAVES, DEFAULT_UPDATES_PER_SECOND, DebugFields,
    DebugSettings, File, FilterName, FrameConfig, GAME_BINDINGS, GameConfig, GameTable,
    GraphicsSettings, MapConfig, MapSettings, MapTable, RenderConfig, RenderFields, ResourceConfig,
    SettingsOverrides, TooltipsConfig, UiFields, Vm, VmConfig, bindless_slots, load_settings,
};

/// The value of `value` as a [`ConfigValue`]. A TOML date or time becomes its TOML string form.
pub(super) fn to_config_value(value: &toml::Value) -> ConfigValue {
    match value {
        toml::Value::String(text) => ConfigValue::String(text.clone()),
        toml::Value::Integer(number) => ConfigValue::Integer(*number),
        toml::Value::Float(number) => ConfigValue::Float(*number),
        toml::Value::Boolean(flag) => ConfigValue::Bool(*flag),
        toml::Value::Datetime(moment) => ConfigValue::String(moment.to_string()),
        toml::Value::Array(items) => {
            ConfigValue::Array(items.iter().map(to_config_value).collect())
        }
        toml::Value::Table(table) => ConfigValue::Table(
            table
                .iter()
                .map(|(key, item)| (key.clone(), to_config_value(item)))
                .collect(),
        ),
    }
}

/// Reads and parses the file at `path`. The error is the message of the `config` record: it names the
/// path, and for a problem in the text, the 1-based line and the offending key or value.
pub(crate) fn load(path: &Path) -> Result<Config, String> {
    let text = fs::read_to_string(path)
        .map_err(|error| format!("cannot read {}: {error}", path.display()))?;
    let mut config = parse(path, &text)?;
    load_settings(path, &mut config);
    Ok(config)
}

/// The shipped-config test keeps its fixture independent of a player's `settings.toml` in the copy root.
#[cfg(test)]
pub(super) fn load_without_settings(path: &Path) -> Result<Config, String> {
    let text = fs::read_to_string(path)
        .map_err(|error| format!("cannot read {}: {error}", path.display()))?;
    parse(path, &text)
}

/// The message for a TOML error in `text`, with its 1-based line when it has a span.
fn describe(path: &Path, text: &str, error: &toml::de::Error) -> String {
    let message = error.message().replace('\n', " ");
    match error.span() {
        Some(span) => {
            let line = text[..span.start.min(text.len())].matches('\n').count() + 1;
            format!("{}: line {line}: {message}", path.display())
        }
        None => format!("{}: {message}", path.display()),
    }
}

/// The configuration `text` says, for another module's test.
#[cfg(test)]
pub(crate) fn load_text_for_test(text: &str) -> Config {
    parse(Path::new("/tmp/codekarl-test/config.toml"), text).expect("a valid configuration")
}

/// The `k` of a `[ui] scale` (TOML integer or float: 1, 1.5 or 2), or the refusal naming the accepted values.
pub(super) fn ui_scale_k(path: &Path, value: &toml::Value) -> Result<u32, String> {
    #[expect(
        clippy::cast_precision_loss,
        reason = "only 1 and 2 are accepted: any other integer is refused below whatever its rounding"
    )]
    let number = match value {
        toml::Value::Integer(integer) => Some(*integer as f64),
        toml::Value::Float(float) => Some(*float),
        _ => None,
    };
    number
        .and_then(ck_render_2d::ui_scale::k_of_scale)
        .ok_or_else(|| {
            format!(
                "{}: [ui]: scale = {value} is not accepted: use 1, 1.5 or 2",
                path.display()
            )
        })
}

/// The pixel font's and the UI scale's checks: the old `[ui] font_points_per_pixel` key is refused, naming `[ui] scale`, even beside the refused
/// `[ui] points_per_pixel`; `[ui] points_per_pixel` is retired and refused, naming `[ui] scale`; `[ui] scale` is 1, 1.5 or 2; and with a game the scene's one sampling filter is
/// `nearest` (the glyphs need it, and the scene has no per-quad filter).
fn check_pixel_font(
    path: &Path,
    ui: &UiFields,
    has_game: bool,
    filter: Option<FilterName>,
) -> Result<(), String> {
    if ui.font_points_per_pixel.is_some() {
        return Err(format!(
            "{}: [ui]: font_points_per_pixel was renamed: use scale (1, 1.5 or 2)",
            path.display()
        ));
    }
    if ui.points_per_pixel.is_some() {
        return Err(format!(
            "{}: [ui]: points_per_pixel is retired: the UI scale follows the window; use scale (1, 1.5 or 2) to limit it",
            path.display()
        ));
    }
    if let Some(scale) = &ui.scale {
        ui_scale_k(path, scale)?;
    }
    if has_game && filter.is_some_and(|name| name.0 == ImageFilter::Linear) {
        return Err(format!(
            "{}: [render] filter = \"linear\" cannot be used with [game] scenario: the pixel font needs nearest sampling",
            path.display()
        ));
    }
    Ok(())
}

/// The scene's two capacities from `[render]`: `max_quads` (1 to 1,048,576) and `max_groups` (1 to 65,536), each with its default.
fn scene_capacities(path: &Path, render: &RenderFields) -> Result<(u32, u32), String> {
    let max_quads = render
        .max_quads
        .unwrap_or(u64::from(SceneLimits::DEFAULT.max_quads));
    if !(1..=1_048_576).contains(&max_quads) {
        return Err(format!(
            "{}: [render]: max_quads={max_quads} is outside 1..=1048576",
            path.display()
        ));
    }
    let max_quads = u32::try_from(max_quads)
        .map_err(|_| format!("{}: [render]: max_quads does not fit u32", path.display()))?;
    let max_groups = render
        .max_groups
        .unwrap_or(u64::from(SceneLimits::DEFAULT.max_groups));
    if !(1..=65_536).contains(&max_groups) {
        return Err(format!(
            "{}: [render]: max_groups={max_groups} is outside 1..=65536",
            path.display()
        ));
    }
    let max_groups = u32::try_from(max_groups)
        .map_err(|_| format!("{}: [render]: max_groups does not fit u32", path.display()))?;
    Ok((max_quads, max_groups))
}

#[expect(
    clippy::too_many_lines,
    reason = "one strict parse pass validates the source tables before building the effective config"
)]
pub(super) fn parse(path: &Path, text: &str) -> Result<Config, String> {
    let file = toml::from_str::<File>(text).map_err(|error| describe(path, text, &error))?;
    let whole = text
        .parse::<toml::Table>()
        .map_err(|error| describe(path, text, &error))?;
    let base = path.parent().unwrap_or_else(|| Path::new(""));
    // The entries go to `ck-input`, whose refusal fails the load with its message naming the action and the entry.
    let game = parse_game(path, base, file.game)?;
    let map = parse_map(path, base, file.map, game.as_ref())?;
    let bindings = if map.is_some() {
        let mut entries = BTreeMap::from([
            ("map_pan_left".to_owned(), vec!["ArrowLeft".to_owned()]),
            ("map_pan_right".to_owned(), vec!["ArrowRight".to_owned()]),
            ("map_pan_up".to_owned(), vec!["ArrowUp".to_owned()]),
            ("map_pan_down".to_owned(), vec!["ArrowDown".to_owned()]),
            (
                "map_zoom_in".to_owned(),
                vec!["Equal".to_owned(), "Shift+Equal".to_owned()],
            ),
            ("map_zoom_out".to_owned(), vec!["Minus".to_owned()]),
        ]);
        if game.is_some() {
            entries.extend(
                GAME_BINDINGS
                    .iter()
                    .map(|(action, key)| ((*action).to_owned(), vec![(*key).to_owned()])),
            );
        }
        if let Some(BindingsTable(custom)) = file.input.0.bindings {
            entries.extend(custom);
        }
        Bindings::from_entries(entries)
            .map_err(|error| format!("{}: [input.bindings]: {error}", path.display()))?
    } else {
        match file.input.0.bindings {
            None => ck_window::LoopSettings::default().bindings().clone(),
            Some(BindingsTable(entries)) => Bindings::from_entries(entries)
                .map_err(|error| format!("{}: [input.bindings]: {error}", path.display()))?,
        }
    };
    check_pixel_font(path, &file.ui.0, game.is_some(), file.render.0.filter)?;
    let debug = parse_debug(path, &file.debug.0)?;
    let tooltips = parse_tooltips(path, file.ui.0.tooltips.as_ref())?;
    let map_settings = map
        .as_ref()
        .map_or_else(MapSettings::default, |map| MapSettings {
            pan_pixels_per_frame: map.pan_pixels_per_frame,
            zoom_steps_per_second: map.zoom_steps_per_second,
            scroll_points_per_step: map.scroll_points_per_step,
        });
    let ui_scale_limit_k = file
        .ui
        .0
        .scale
        .as_ref()
        .map(|scale| ui_scale_k(path, scale))
        .transpose()?;
    let list_look = match file.ui.0.list_look.as_deref().unwrap_or("cards") {
        "cards" => "cards",
        "rows" => "rows",
        other => {
            return Err(format!(
                "{}: [ui]: list_look = {other:?} is not accepted: use cards or rows",
                path.display()
            ));
        }
    };
    let place_names = match file.ui.0.place_names.as_deref() {
        None | Some(crate::place_names::ENGLISH) => crate::place_names::ENGLISH,
        Some(crate::place_names::LOCAL) => crate::place_names::LOCAL,
        Some(other) => {
            return Err(format!(
                "{}: [ui]: place_names = {other:?} is not accepted: use english or local",
                path.display()
            ));
        }
    };
    let window_width = checked_dimension(path, "width", file.window.0.width.unwrap_or(1280), 1280)?;
    let window_height =
        checked_dimension(path, "height", file.window.0.height.unwrap_or(800), 800)?;
    let window_mode = file
        .window
        .0
        .mode
        .as_deref()
        .unwrap_or("windowed")
        .try_into()
        .map_err(|error: String| format!("{}: [window]: {error}", path.display()))?;
    let graphics = GraphicsSettings {
        scale_limit_k: ui_scale_limit_k,
        list_look,
        place_names,
        width: window_width,
        height: window_height,
        mode: window_mode,
        fps_limit: file.frame.0.fps_limit.and_then(|limit| limit.0),
        vsync: file.frame.0.vsync.is_none_or(|value| value.0),
    };
    let resources = ResourceConfig::parse(file.resources.0)
        .map_err(|error| format!("{}: {error}", path.display()))?;
    let (max_quads, max_groups) = scene_capacities(path, &file.render.0)?;
    let bindless_texture_slots =
        bindless_slots(path, file.render.0.bindless_texture_slots, &resources)?;
    let vms = file
        .lua
        .into_iter()
        .map(|(name, Vm(fields))| VmConfig {
            name: name.0,
            entry: base.join(fields.entry),
        })
        .collect();
    Ok(Config {
        ui_scale_limit_k,
        settings_base_graphics: graphics,
        graphics,
        tooltips,
        map_settings,
        settings_file: None,
        settings_overrides: SettingsOverrides::default(),
        settings_base_tooltips: tooltips,
        settings_base_map: map_settings,
        settings_base_bindings: bindings.clone(),
        settings_warnings: Vec::new(),
        log: file.log.into(),
        deadlines: file.runtime.into(),
        vms,
        window_backend: file.window.0.backend.map(|name| name.0),
        map,
        game,
        resources,
        render: RenderConfig {
            filter: file
                .render
                .0
                .filter
                .map_or(ImageFilter::Nearest, |name| name.0),
            assets: Some(base.join(file.render.0.assets.as_deref().unwrap_or(DEFAULT_ASSETS))),
            max_quads,
            max_groups,
            bindless_texture_slots,
        },
        frame: FrameConfig {
            updates_per_second: file
                .frame
                .0
                .updates_per_second
                .map_or(DEFAULT_UPDATES_PER_SECOND, |rate| rate.0),
            max_delta: file
                .frame
                .0
                .max_delta_seconds
                .map_or_else(|| FrameConfig::default().max_delta, |delta| delta.0),
        },
        debug,
        settings_base_debug: debug,
        bindings,
        whole: to_config_value(&toml::Value::Table(whole)),
    })
}

fn parse_debug(path: &Path, fields: &DebugFields) -> Result<DebugSettings, String> {
    let level = match fields.level.as_ref() {
        None => 0,
        Some(toml::Value::Integer(level)) if (0..=1).contains(level) => {
            u32::try_from(*level).expect("validated debug level fits u32")
        }
        Some(value) => {
            return Err(format!(
                "{}: [debug]: level = {value} is not accepted: use integer 0 or 1",
                path.display()
            ));
        }
    };
    let rate = match fields.rate.as_deref().unwrap_or("frames") {
        "frames" => "frames",
        "updates" => "updates",
        value => {
            return Err(format!(
                "{}: [debug]: rate = {value:?} is not accepted: use \"frames\" or \"updates\"",
                path.display()
            ));
        }
    };
    let show_proposed_glossary_entries = match fields.show_proposed_glossary_entries.as_ref() {
        None => false,
        Some(toml::Value::Boolean(enabled)) => *enabled,
        Some(value) => {
            return Err(format!(
                "{}: [debug]: show_proposed_glossary_entries = {value} is not accepted: use true or false",
                path.display()
            ));
        }
    };
    Ok(DebugSettings {
        level,
        rate,
        show_proposed_glossary_entries,
    })
}

fn checked_dimension(path: &Path, name: &str, value: u32, minimum: u32) -> Result<u32, String> {
    if (minimum..=ck_window::MAX_DIMENSION).contains(&value) {
        Ok(value)
    } else {
        Err(format!(
            "{}: [window]: {name}={value} is outside {minimum}..={}",
            path.display(),
            ck_window::MAX_DIMENSION
        ))
    }
}

/// Validates `[ui.tooltips]`; integer tenths avoid binary-float step errors in the TOML values.
pub(super) fn parse_tooltips(
    path: &Path,
    raw: Option<&toml::Value>,
) -> Result<TooltipsConfig, String> {
    let mut result = TooltipsConfig::default();
    let Some(raw) = raw else { return Ok(result) };
    let Some(table) = raw.as_table() else {
        return Err(format!("{}: [ui.tooltips] must be a table", path.display()));
    };
    for (key, value) in table {
        match key.as_str() {
            "delay" => result.delay = tooltip_seconds(path, key, value, 0, 20)?,
            "lock_timer" => result.lock_timer = tooltip_seconds(path, key, value, 3, 30)?,
            "lock" => match value.as_str() {
                Some("timer") => result.lock = "timer",
                Some("middle_mouse") => result.lock = "middle_mouse",
                Some("disabled") => result.lock = "disabled",
                _ => {
                    return Err(format!(
                        "{}: [ui.tooltips] lock = {value} is not accepted: use \"timer\", \"middle_mouse\" or \"disabled\"",
                        path.display()
                    ));
                }
            },
            _ => {
                return Err(format!(
                    "{}: [ui.tooltips] unknown key `{key}`; accepted keys are delay, lock and lock_timer",
                    path.display()
                ));
            }
        }
    }
    Ok(result)
}

fn tooltip_seconds(
    path: &Path,
    key: &str,
    value: &toml::Value,
    min_tenths: u32,
    max_tenths: u32,
) -> Result<f64, String> {
    let number = match value {
        toml::Value::Integer(value) => u32::try_from(*value)
            .ok()
            .filter(|value| *value <= 3)
            .map_or(f64::NAN, f64::from),
        toml::Value::Float(value) => *value,
        _ => f64::NAN,
    };
    checked_tooltip_tenths(number, min_tenths, max_tenths)
        .map(|tenths| f64::from(tenths) / 10.0)
        .ok_or_else(|| {
            let accepted = if key == "delay" {
                "0..=2 in 0.1-second steps"
            } else {
                "0.3..=3 in 0.1-second steps"
            };
            format!(
                "{}: [ui.tooltips] {key} = {value} is not accepted: use {accepted}",
                path.display()
            )
        })
}

/// Applies the shared tooltip range and tenth-step rule, returning the canonical rounded value.
pub(crate) fn checked_tooltip_tenths(number: f64, min_tenths: u32, max_tenths: u32) -> Option<u32> {
    let tenths = (number * 10.0).round();
    if number.is_finite()
        && (number * 10.0 - tenths).abs() < 1.0e-9
        && (f64::from(min_tenths)..=f64::from(max_tenths)).contains(&tenths)
    {
        #[expect(
            clippy::cast_possible_truncation,
            reason = "the checked range is an integral number of tenths within u32"
        )]
        #[expect(
            clippy::cast_sign_loss,
            reason = "the checked tooltip range starts at zero and remains nonnegative"
        )]
        let tenths = tenths as u32;
        Some(tenths)
    } else {
        None
    }
}

/// `[game]`: the scenario directory and the quicksave directory, both joined to the configuration file's directory.
fn parse_game(
    path: &Path,
    base: &Path,
    game: Option<GameTable>,
) -> Result<Option<GameConfig>, String> {
    let Some(GameTable(fields)) = game else {
        return Ok(None);
    };
    let scenario = fields
        .scenario
        .ok_or_else(|| format!("{}: [game]: scenario is required", path.display()))?;
    Ok(Some(GameConfig {
        scenario: base.join(scenario),
        saves: base.join(fields.saves.unwrap_or_else(|| PathBuf::from(DEFAULT_SAVES))),
        events_fixture: fields.events_fixture.map(|p| base.join(p)),
    }))
}

fn parse_map(
    path: &Path,
    base: &Path,
    map: Option<MapTable>,
    game: Option<&GameConfig>,
) -> Result<Option<MapConfig>, String> {
    // With `[game] scenario` the map is the scenario's. `[map]` may still set the camera rates, but not a second map source.
    let (fields, directory) = match (map, game) {
        (None, None) => return Ok(None),
        (Some(MapTable(fields)), None) => {
            let directory = fields
                .directory
                .clone()
                .ok_or_else(|| format!("{}: [map]: directory is required", path.display()))?;
            (fields, base.join(directory))
        }
        (map, Some(game)) => {
            let fields = map.map(|MapTable(fields)| fields).unwrap_or_default();
            if fields.directory.is_some() {
                return Err(format!(
                    "{}: [game] scenario and [map] directory cannot both be set",
                    path.display()
                ));
            }
            (fields, game.scenario.clone())
        }
    };
    let pan = fields.pan_pixels_per_frame.unwrap_or(4);
    if !(1..=32).contains(&pan) {
        return Err(format!(
            "{}: [map]: pan_pixels_per_frame={pan} is outside 1..=32",
            path.display()
        ));
    }
    let zoom = fields.zoom_steps_per_second.unwrap_or(20);
    if !(1..=60).contains(&zoom) {
        return Err(format!(
            "{}: [map]: zoom_steps_per_second={zoom} is outside 1..=60",
            path.display()
        ));
    }
    let scroll = fields.scroll_points_per_step.unwrap_or(24);
    if !(1..=256).contains(&scroll) {
        return Err(format!(
            "{}: [map]: scroll_points_per_step={scroll} is outside 1..=256",
            path.display()
        ));
    }
    Ok(Some(MapConfig {
        directory,
        pan_pixels_per_frame: u32::try_from(pan).expect("validated map pan range fits u32"),
        zoom_steps_per_second: u32::try_from(zoom).expect("validated map zoom range fits u32"),
        scroll_points_per_step: u32::try_from(scroll)
            .expect("validated scroll point range fits u32"),
    }))
}
