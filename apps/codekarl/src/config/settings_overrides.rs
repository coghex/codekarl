//! Loading tolerant player `settings.toml` overrides on top of strict [`Config`] defaults.

use std::fs;
use std::path::Path;

use ck_window::{Bindings, WindowMode};
use serde::Deserialize;

use super::{Config, DEFAULT_SAVES, FpsLimit, parse_tooltips, ui_scale_k};

/// Loads the optional, tolerant player settings file without changing `Config::whole` or the strict config parser.
pub(super) fn load_settings(config_path: &Path, config: &mut Config) {
    let base = config_path.parent().unwrap_or_else(|| Path::new("."));
    let saves = config
        .game
        .as_ref()
        .map_or_else(|| base.join(DEFAULT_SAVES), |game| game.saves.clone());
    let path = saves.parent().unwrap_or(base).join("settings.toml");
    config.settings_file = Some(path.clone());
    let text = match fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return,
        Err(error) => {
            config.settings_warnings.push(format!(
                "{}: cannot read settings file: {error}; ignoring it",
                path.display()
            ));
            return;
        }
    };
    let value = match toml::from_str::<toml::Value>(&text) {
        Ok(value) => value,
        Err(error) => {
            config.settings_warnings.push(format!(
                "{}: invalid settings TOML ({error}); ignoring it",
                path.display()
            ));
            return;
        }
    };
    let Some(root) = value.as_table() else {
        config.settings_warnings.push(format!(
            "{}: settings file must contain a table; ignoring it",
            path.display()
        ));
        return;
    };
    for (table, contents) in root {
        match table.as_str() {
            "ui" => load_ui_settings(&path, contents, config),
            "window" => load_window_settings(&path, contents, config),
            "frame" => load_frame_settings(&path, contents, config),
            "debug" => load_debug_settings(&path, contents, config),
            "map" => load_map_settings(&path, contents, config),
            "input" => load_input_settings(&path, contents, config),
            _ => config.settings_warnings.push(format!(
                "{}: unknown settings table [{table}]; ignoring it",
                path.display()
            )),
        }
    }
    if let Some(map) = &mut config.map {
        map.pan_pixels_per_frame = config.map_settings.pan_pixels_per_frame;
        map.zoom_steps_per_second = config.map_settings.zoom_steps_per_second;
        map.scroll_points_per_step = config.map_settings.scroll_points_per_step;
    }
}

fn load_debug_settings(path: &Path, value: &toml::Value, config: &mut Config) {
    let Some(entries) = value.as_table() else {
        config.settings_warnings.push(format!(
            "{}: [debug] must be a table; ignoring it",
            path.display()
        ));
        return;
    };
    for (key, entry) in entries {
        match key.as_str() {
            "level" => match entry
                .as_integer()
                .and_then(|number| u32::try_from(number).ok())
                .filter(|level| *level <= 1)
            {
                Some(level) => {
                    config.debug.level = level;
                    config.settings_overrides.debug_level = Some(level);
                }
                None => config.settings_warnings.push(format!(
                    "{}: [debug] level = {entry} is not accepted: use integer 0 or 1; ignoring it",
                    path.display()
                )),
            },
            "rate" => match entry.as_str() {
                Some("frames") => {
                    config.debug.rate = "frames";
                    config.settings_overrides.debug_rate = Some("frames");
                }
                Some("updates") => {
                    config.debug.rate = "updates";
                    config.settings_overrides.debug_rate = Some("updates");
                }
                _ => config.settings_warnings.push(format!(
                    "{}: [debug] rate = {entry} is not accepted: use \"frames\" or \"updates\"; ignoring it",
                    path.display()
                )),
            },
            "show_proposed_glossary_entries" => {
                if let Some(enabled) = entry.as_bool() {
                    config.debug.show_proposed_glossary_entries = enabled;
                    config.settings_overrides.show_proposed_glossary_entries = Some(enabled);
                } else {
                    config.settings_warnings.push(format!(
                        "{}: [debug] {key} = {entry} is not accepted: use true or false; ignoring it",
                        path.display()
                    ));
                }
            }
            _ => config.settings_warnings.push(format!(
                "{}: [debug] unknown key `{key}`; accepted keys are level, rate and show_proposed_glossary_entries",
                path.display()
            )),
        }
    }
}

pub(crate) const REBINDABLE_ACTIONS: [&str; 19] = [
    "time_pause",
    "time_speed_1",
    "time_speed_2",
    "time_speed_3",
    "time_speed_4",
    "time_speed_5",
    "time_faster",
    "time_slower",
    "game_quicksave",
    "game_quickload",
    "game_find",
    "window_fullscreen",
    "map_pan_left",
    "map_pan_right",
    "map_pan_up",
    "map_pan_down",
    "map_zoom_in",
    "map_zoom_out",
    "debug_layer",
];

#[expect(
    clippy::too_many_lines,
    reason = "tolerant per-entry validation keeps unrelated settings entries usable"
)]
fn load_input_settings(path: &Path, value: &toml::Value, config: &mut Config) {
    let Some(input) = value.as_table() else {
        config.settings_warnings.push(format!(
            "{}: [input] must be a table; ignoring it",
            path.display()
        ));
        return;
    };
    for (key, entries) in input {
        if key != "bindings" {
            config.settings_warnings.push(format!(
                "{}: unknown settings table [input.{key}]; ignoring it",
                path.display()
            ));
            continue;
        }
        let Some(entries) = entries.as_table() else {
            config.settings_warnings.push(format!(
                "{}: [input.bindings] must be a table; ignoring it",
                path.display()
            ));
            continue;
        };
        for (action, value) in entries {
            if !REBINDABLE_ACTIONS.contains(&action.as_str())
                || config.bindings.action(action).is_none()
            {
                config.settings_warnings.push(format!("{}: [input.bindings] {action} is not a rebindable player action in this run; ignoring it", path.display()));
                continue;
            }
            let Some(values) = value.as_array() else {
                config.settings_warnings.push(format!(
                    "{}: [input.bindings] {action} must be an array; ignoring it",
                    path.display()
                ));
                continue;
            };
            if values.len() > 2 {
                config.settings_warnings.push(format!(
                    "{}: [input.bindings] {action} has more than two bindings; ignoring it",
                    path.display()
                ));
                continue;
            }
            let Some(values) = values
                .iter()
                .map(toml::Value::as_str)
                .collect::<Option<Vec<_>>>()
            else {
                config.settings_warnings.push(format!(
                    "{}: [input.bindings] {action} entries must be strings; ignoring it",
                    path.display()
                ));
                continue;
            };
            let values = values.into_iter().map(str::to_owned).collect::<Vec<_>>();
            let mut complete = config
                .bindings
                .actions()
                .iter()
                .map(|item| {
                    (
                        item.name().to_owned(),
                        if item.name() == action {
                            values.clone()
                        } else {
                            item.bindings()
                                .iter()
                                .map(|binding| {
                                    let mut parts = Vec::new();
                                    if binding.requires_control() {
                                        parts.push("Control");
                                    }
                                    if binding.requires_alt() {
                                        parts.push("Alt");
                                    }
                                    if binding.requires_shift() {
                                        parts.push("Shift");
                                    }
                                    if binding.requires_meta() {
                                        parts.push("Meta");
                                    }
                                    parts.push(binding.key().name());
                                    parts.join("+")
                                })
                                .collect()
                        },
                    )
                })
                .collect::<Vec<_>>();
            match Bindings::from_entries(std::mem::take(&mut complete)) {
                Ok(bindings) => {
                    config.bindings = bindings;
                    config
                        .settings_overrides
                        .bindings
                        .insert(action.clone(), values);
                }
                Err(error) => config.settings_warnings.push(format!(
                    "{}: [input.bindings] {error}; ignoring this entry",
                    path.display()
                )),
            }
        }
    }
}

#[expect(
    clippy::too_many_lines,
    reason = "the UI settings table validates each independent entry in one pass"
)]
fn load_ui_settings(path: &Path, value: &toml::Value, config: &mut Config) {
    let Some(ui) = value.as_table() else {
        config.settings_warnings.push(format!(
            "{}: [ui] must be a table; ignoring it",
            path.display()
        ));
        return;
    };
    for (key, value) in ui {
        if key == "colours" {
            if let Some(entries) = value.as_table() {
                for (name, value) in entries {
                    if ["general", "location", "social", "expedition"].contains(&name.as_str())
                        && let Some(colour) = value.as_str().filter(|v| crate::theme::valid_base(v))
                    {
                        config
                            .settings_overrides
                            .ui_colours
                            .insert(name.clone(), colour.to_ascii_lowercase());
                        continue;
                    }
                    config.settings_warnings.push(format!(
                        "{}: [ui.colours] {name} = {value} is not accepted; ignoring it",
                        path.display()
                    ));
                }
            } else {
                config.settings_warnings.push(format!(
                    "{}: [ui.colours] must be a table; ignoring it",
                    path.display()
                ));
            }
            continue;
        }
        if key == "scale" {
            match ui_scale_k(path, value) {
                Ok(k) => {
                    config.ui_scale_limit_k = Some(k);
                    config.graphics.scale_limit_k = Some(k);
                    config.settings_overrides.ui_scale_limit_k = Some(k);
                }
                Err(message) => config.settings_warnings.push(message),
            }
            continue;
        }
        if key == "list_look" {
            match value.as_str() {
                Some("cards") => {
                    config.graphics.list_look = "cards";
                    config.settings_overrides.ui_list_look = Some("cards");
                }
                Some("rows") => {
                    config.graphics.list_look = "rows";
                    config.settings_overrides.ui_list_look = Some("rows");
                }
                _ => config.settings_warnings.push(format!(
                    "{}: [ui] list_look = {value} is not accepted: use cards or rows",
                    path.display()
                )),
            }
            continue;
        }
        if key == "place_names" {
            match value.as_str() {
                Some(crate::place_names::ENGLISH) => {
                    config.graphics.place_names = crate::place_names::ENGLISH;
                    config.settings_overrides.ui_place_names = Some(crate::place_names::ENGLISH);
                }
                Some(crate::place_names::LOCAL) => {
                    config.graphics.place_names = crate::place_names::LOCAL;
                    config.settings_overrides.ui_place_names = Some(crate::place_names::LOCAL);
                }
                _ => config.settings_warnings.push(format!(
                    "{}: [ui] place_names = {value} is not accepted: use english or local",
                    path.display()
                )),
            }
            continue;
        }
        if key != "tooltips" {
            config.settings_warnings.push(format!(
                "{}: unknown settings table [ui.{key}]; ignoring it",
                path.display()
            ));
            continue;
        }
        let Some(entries) = value.as_table() else {
            config.settings_warnings.push(format!(
                "{}: [ui.tooltips] must be a table; ignoring it",
                path.display()
            ));
            continue;
        };
        for (key, entry) in entries {
            let mut singleton = toml::Table::new();
            singleton.insert(key.clone(), entry.clone());
            let singleton = toml::Value::Table(singleton);
            match parse_tooltips(path, Some(&singleton)) {
                Ok(validated) => match key.as_str() {
                    "delay" => {
                        config.tooltips.delay = validated.delay;
                        config.settings_overrides.tooltip_delay = Some(validated.delay);
                    }
                    "lock" => {
                        config.tooltips.lock = validated.lock;
                        config.settings_overrides.tooltip_lock = Some(validated.lock);
                    }
                    "lock_timer" => {
                        config.tooltips.lock_timer = validated.lock_timer;
                        config.settings_overrides.tooltip_lock_timer = Some(validated.lock_timer);
                    }
                    _ => config.settings_warnings.push(format!(
                        "{}: [ui.tooltips] unknown key `{key}`; accepted keys are delay, lock and lock_timer",
                        path.display()
                    )),
                },
                Err(message) => config.settings_warnings.push(message),
            }
        }
    }
}

/// The settings file's `[frame]` table: only player-changeable frame settings. A value a key does not accept is named and ignored
/// (the configuration refuses it instead).
fn load_frame_settings(path: &Path, value: &toml::Value, config: &mut Config) {
    let Some(entries) = value.as_table() else {
        config.settings_warnings.push(format!(
            "{}: [frame] must be a table; ignoring it",
            path.display()
        ));
        return;
    };
    for (key, entry) in entries {
        if key == "vsync" {
            if let Some(enabled) = entry.as_bool() {
                config.graphics.vsync = enabled;
                config.settings_overrides.frame_vsync = Some(enabled);
            } else {
                config.settings_warnings.push(format!(
                    "{}: [frame] vsync must be a boolean; ignoring it",
                    path.display()
                ));
            }
            continue;
        }
        if key != "fps_limit" {
            config.settings_warnings.push(format!(
                "{}: [frame] unknown key `{key}`; accepted keys are fps_limit and vsync",
                path.display()
            ));
            continue;
        }
        match FpsLimit::deserialize(entry.clone()) {
            Ok(FpsLimit(limit)) => {
                config.graphics.fps_limit = limit;
                config.settings_overrides.frame_fps_limit = Some(limit);
            }
            Err(error) => config
                .settings_warnings
                .push(format!("{}: [frame] {error}; ignoring it", path.display())),
        }
    }
}

fn load_window_settings(path: &Path, value: &toml::Value, config: &mut Config) {
    let Some(entries) = value.as_table() else {
        config.settings_warnings.push(format!(
            "{}: [window] must be a table; ignoring it",
            path.display()
        ));
        return;
    };
    for (key, entry) in entries {
        if key == "mode" {
            match entry.as_str().and_then(|text| WindowMode::try_from(text).ok()) {
                Some(mode) => {
                    config.graphics.mode = mode;
                    config.settings_overrides.window_mode = Some(mode);
                }
                None => config.settings_warnings.push(format!(
                    "{}: [window] mode = {entry} is not accepted: use windowed, windowed_fullscreen or fullscreen; ignoring it",
                    path.display(),
                )),
            }
            continue;
        }
        let minimum = match key.as_str() {
            "width" => 1280,
            "height" => 800,
            _ => {
                config.settings_warnings.push(format!(
                    "{}: [window] unknown key `{key}`; accepted keys are width, height and mode",
                    path.display()
                ));
                continue;
            }
        };
        let parsed = entry
            .as_integer()
            .and_then(|n| u32::try_from(n).ok())
            .filter(|n| (minimum..=ck_window::MAX_DIMENSION).contains(n));
        let Some(number) = parsed else {
            config.settings_warnings.push(format!(
                "{}: [window] {key} is not an integer in {minimum}..={}",
                path.display(),
                ck_window::MAX_DIMENSION
            ));
            continue;
        };
        if key == "width" {
            config.graphics.width = number;
            config.settings_overrides.window_width = Some(number);
        } else {
            config.graphics.height = number;
            config.settings_overrides.window_height = Some(number);
        }
    }
}

fn load_map_settings(path: &Path, value: &toml::Value, config: &mut Config) {
    let Some(entries) = value.as_table() else {
        config.settings_warnings.push(format!(
            "{}: [map] must be a table; ignoring it",
            path.display()
        ));
        return;
    };
    for (key, entry) in entries {
        let parsed = match key.as_str() {
            "pan_pixels_per_frame" => setting_integer(path, key, entry, 1, 32),
            "zoom_steps_per_second" => setting_integer(path, key, entry, 1, 60),
            "scroll_points_per_step" => setting_integer(path, key, entry, 1, 256),
            _ => Err(format!(
                "{}: [map] {key} is not an allowed settings key; accepted keys are pan_pixels_per_frame, zoom_steps_per_second and scroll_points_per_step",
                path.display()
            )),
        };
        match parsed {
            Ok(number) => match key.as_str() {
                "pan_pixels_per_frame" => {
                    config.map_settings.pan_pixels_per_frame = number;
                    config.settings_overrides.map_pan_pixels_per_frame = Some(number);
                }
                "zoom_steps_per_second" => {
                    config.map_settings.zoom_steps_per_second = number;
                    config.settings_overrides.map_zoom_steps_per_second = Some(number);
                }
                "scroll_points_per_step" => {
                    config.map_settings.scroll_points_per_step = number;
                    config.settings_overrides.map_scroll_points_per_step = Some(number);
                }
                _ => unreachable!("unknown settings keys are errors"),
            },
            Err(message) => config.settings_warnings.push(message),
        }
    }
}

fn setting_integer(
    path: &Path,
    key: &str,
    value: &toml::Value,
    minimum: u32,
    maximum: u32,
) -> Result<u32, String> {
    value
        .as_integer()
        .and_then(|number| u32::try_from(number).ok())
        .filter(|number| (*number >= minimum) && (*number <= maximum))
        .ok_or_else(|| {
            format!(
                "{}: [map] {key} = {value} is not accepted: use an integer in {minimum}..={maximum}",
                path.display()
            )
        })
}
