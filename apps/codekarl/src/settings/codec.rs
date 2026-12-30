//! Conversion between live settings structs, Lua [`ConfigValue`] tables, and TOML overrides.

use ck_lua::ConfigValue;
use ck_window::Bindings;

use crate::config::{
    DebugSettings, MAX_FPS_LIMIT, MIN_FPS_LIMIT, MapSettings, SettingsOverrides, TooltipsConfig,
};

/// The value of `frame.fps_limit` a script sets: an integer from 30 to 240, or the text `"none"`.
pub(super) fn fps_limit_value(name: &str, value: &ConfigValue) -> Result<Option<u32>, String> {
    match value {
        ConfigValue::String(text) if text == "none" => Ok(None),
        ConfigValue::Integer(number) => u32::try_from(*number)
            .ok()
            .filter(|limit| (MIN_FPS_LIMIT..=MAX_FPS_LIMIT).contains(limit))
            .map(Some)
            .ok_or_else(|| {
                format!(
                    "settings.set: `{name}` must be from {MIN_FPS_LIMIT} to {MAX_FPS_LIMIT} or \"none\""
                )
            }),
        _ => Err(format!(
            "settings.set: `{name}` must be an integer from {MIN_FPS_LIMIT} to {MAX_FPS_LIMIT} or \"none\""
        )),
    }
}

pub(super) fn expect_no_arguments(name: &str, args: &[Option<ConfigValue>]) -> Result<(), String> {
    if args.is_empty() {
        Ok(())
    } else {
        Err(format!("{name}: expected no arguments"))
    }
}

pub(super) fn tooltip_value(settings: TooltipsConfig) -> ConfigValue {
    ConfigValue::Table(std::collections::BTreeMap::from([
        ("delay".to_owned(), ConfigValue::Float(settings.delay)),
        (
            "lock".to_owned(),
            ConfigValue::String(settings.lock.to_owned()),
        ),
        (
            "lock_timer".to_owned(),
            ConfigValue::Float(settings.lock_timer),
        ),
    ]))
}

pub(super) fn map_value(settings: MapSettings) -> ConfigValue {
    ConfigValue::Table(std::collections::BTreeMap::from([
        (
            "pan_pixels_per_frame".to_owned(),
            ConfigValue::Integer(i64::from(settings.pan_pixels_per_frame)),
        ),
        (
            "zoom_steps_per_second".to_owned(),
            ConfigValue::Integer(i64::from(settings.zoom_steps_per_second)),
        ),
        (
            "scroll_points_per_step".to_owned(),
            ConfigValue::Integer(i64::from(settings.scroll_points_per_step)),
        ),
    ]))
}

pub(super) fn debug_value(settings: DebugSettings) -> ConfigValue {
    ConfigValue::Table(std::collections::BTreeMap::from([
        (
            "level".to_owned(),
            ConfigValue::Integer(i64::from(settings.level)),
        ),
        (
            "rate".to_owned(),
            ConfigValue::String(settings.rate.to_owned()),
        ),
        (
            "show_proposed_glossary_entries".to_owned(),
            ConfigValue::Bool(settings.show_proposed_glossary_entries),
        ),
    ]))
}

pub(super) fn bindings_value(bindings: &Bindings, defaults: &Bindings) -> ConfigValue {
    ConfigValue::Array(
        bindings
            .actions()
            .iter()
            .filter(|action| {
                action.name() == "close"
                    || crate::config::REBINDABLE_ACTIONS.contains(&action.name())
            })
            .map(|action| {
                let entries = action
                    .bindings()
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
                        ConfigValue::String(parts.join("+"))
                    })
                    .collect();
                ConfigValue::Table(std::collections::BTreeMap::from([
                    (
                        "name".to_owned(),
                        ConfigValue::String(action.name().to_owned()),
                    ),
                    ("bindings".to_owned(), ConfigValue::Array(entries)),
                    (
                        "default".to_owned(),
                        ConfigValue::Array(
                            defaults
                                .action(action.name())
                                .into_iter()
                                .flat_map(|item| item.bindings().iter())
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
                                    ConfigValue::String(parts.join("+"))
                                })
                                .collect(),
                        ),
                    ),
                    (
                        "fixed".to_owned(),
                        ConfigValue::Bool(action.name() == "close"),
                    ),
                ]))
            })
            .collect(),
    )
}

pub(super) fn tooltip_number(
    name: &str,
    value: &ConfigValue,
    minimum: u32,
    maximum: u32,
) -> Result<u32, String> {
    let number = match value {
        ConfigValue::Integer(number) => u32::try_from(*number)
            .ok()
            .filter(|number| *number <= 3)
            .map(f64::from),
        ConfigValue::Float(number) => Some(*number),
        _ => None,
    };
    number
        .and_then(|number| crate::config::checked_tooltip_tenths(number, minimum, maximum))
        .ok_or_else(|| {
            format!(
                "settings.set: `{name}` must be in {}..={} in 0.1-second steps",
                f64::from(minimum) / 10.0,
                f64::from(maximum) / 10.0
            )
        })
}

pub(super) fn map_integer(
    name: &str,
    value: &ConfigValue,
    minimum: u32,
    maximum: u32,
) -> Result<u32, String> {
    match value {
        ConfigValue::Integer(number) => u32::try_from(*number)
            .ok()
            .filter(|n| (minimum..=maximum).contains(n)),
        _ => None,
    }
    .ok_or_else(|| format!("settings.set: `{name}` must be an integer in {minimum}..={maximum}"))
}

/// The `[ui]` table of the settings file: the scale, the list look and the place names, when any is kept.
fn push_ui_table(text: &mut String, overrides: &SettingsOverrides) {
    use std::fmt::Write as _;
    if overrides.ui_scale_limit_k.is_none()
        && overrides.ui_list_look.is_none()
        && overrides.ui_place_names.is_none()
    {
        return;
    }
    text.push_str("[ui]\n");
    if let Some(k) = overrides.ui_scale_limit_k {
        let _ = writeln!(text, "scale = {}", f64::from(k) / 2.0);
    }
    if let Some(value) = overrides.ui_list_look {
        let _ = writeln!(text, "list_look = \"{value}\"");
    }
    if let Some(value) = overrides.ui_place_names {
        let _ = writeln!(text, "place_names = \"{value}\"");
    }
    text.push('\n');
}

pub(super) fn settings_text(overrides: &SettingsOverrides) -> Vec<u8> {
    use std::fmt::Write as _;
    let mut text = String::new();
    push_ui_table(&mut text, overrides);
    if !overrides.ui_colours.is_empty() {
        text.push_str("[ui.colours]\n");
        for (key, value) in &overrides.ui_colours {
            let _ = writeln!(text, "{key} = \"{value}\"");
        }
        text.push('\n');
    }
    if overrides.frame_fps_limit.is_some() || overrides.frame_vsync.is_some() {
        text.push_str("[frame]\n");
        if let Some(limit) = overrides.frame_fps_limit {
            match limit {
                Some(limit) => {
                    let _ = writeln!(text, "fps_limit = {limit}");
                }
                None => text.push_str("fps_limit = \"none\"\n"),
            }
        }
        if let Some(enabled) = overrides.frame_vsync {
            let _ = writeln!(text, "vsync = {enabled}");
        }
        text.push('\n');
    }
    if overrides.debug_level.is_some()
        || overrides.debug_rate.is_some()
        || overrides.show_proposed_glossary_entries.is_some()
    {
        text.push_str("[debug]\n");
        if let Some(level) = overrides.debug_level {
            let _ = writeln!(text, "level = {level}");
        }
        if let Some(rate) = overrides.debug_rate {
            let _ = writeln!(text, "rate = \"{rate}\"");
        }
        if let Some(enabled) = overrides.show_proposed_glossary_entries {
            let _ = writeln!(text, "show_proposed_glossary_entries = {enabled}");
        }
        text.push('\n');
    }
    if overrides.window_width.is_some()
        || overrides.window_height.is_some()
        || overrides.window_mode.is_some()
    {
        text.push_str("[window]\n");
        if let Some(value) = overrides.window_width {
            let _ = writeln!(text, "width = {value}");
        }
        if let Some(value) = overrides.window_height {
            let _ = writeln!(text, "height = {value}");
        }
        if let Some(value) = overrides.window_mode {
            let _ = writeln!(text, "mode = \"{}\"", value.as_str());
        }
        text.push('\n');
    }
    if overrides.tooltip_delay.is_some()
        || overrides.tooltip_lock.is_some()
        || overrides.tooltip_lock_timer.is_some()
    {
        text.push_str("[ui.tooltips]\n");
        if let Some(value) = overrides.tooltip_delay {
            let _ = writeln!(text, "delay = {value:.1}");
        }
        if let Some(value) = overrides.tooltip_lock {
            let _ = writeln!(text, "lock = \"{value}\"");
        }
        if let Some(value) = overrides.tooltip_lock_timer {
            let _ = writeln!(text, "lock_timer = {value:.1}");
        }
        text.push('\n');
    }
    if overrides.map_pan_pixels_per_frame.is_some()
        || overrides.map_zoom_steps_per_second.is_some()
        || overrides.map_scroll_points_per_step.is_some()
    {
        text.push_str("[map]\n");
        if let Some(value) = overrides.map_pan_pixels_per_frame {
            let _ = writeln!(text, "pan_pixels_per_frame = {value}");
        }
        if let Some(value) = overrides.map_zoom_steps_per_second {
            let _ = writeln!(text, "zoom_steps_per_second = {value}");
        }
        if let Some(value) = overrides.map_scroll_points_per_step {
            let _ = writeln!(text, "scroll_points_per_step = {value}");
        }
    }
    if !overrides.bindings.is_empty() {
        text.push_str("\n[input.bindings]\n");
        for (action, bindings) in &overrides.bindings {
            let values = bindings
                .iter()
                .map(|value| format!("\"{value}\""))
                .collect::<Vec<_>>()
                .join(", ");
            let _ = writeln!(text, "{action} = [{values}]");
        }
    }
    text.into_bytes()
}
