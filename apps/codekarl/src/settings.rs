//! The player's untracked UI settings file and the calls the UI VM uses to read and change it.

use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};

use ck_lua::{ConfigValue, Extension};
use ck_window::RequestWriter;
use ck_window::{Bindings, WindowMode};

use crate::config::{
    Config, DebugSettings, GraphicsSettings, MapSettings, SettingsOverrides, TooltipsConfig,
};
use crate::map_app::SharedController;
use crate::place_names::PlaceNameSetting;

mod actions;
mod codec;
#[cfg(test)]
mod tests;

use self::codec::{
    bindings_value, debug_value, expect_no_arguments, fps_limit_value, map_integer, map_value,
    tooltip_number, tooltip_value,
};

#[derive(Clone, Copy)]
struct Values {
    tooltips: TooltipsConfig,
    map: MapSettings,
    graphics: GraphicsSettings,
    debug: DebugSettings,
}

/// Thread-safe live settings state shared by UI host calls and the map controller.
pub(crate) struct Runtime {
    path: PathBuf,
    base: Values,
    base_debug: DebugSettings,
    values: Mutex<Values>,
    overrides: Mutex<SettingsOverrides>,
    bindings: Mutex<Bindings>,
    base_bindings: Bindings,
    requests: Option<RequestWriter>,
    map: Option<SharedController>,
    bridge: Option<Arc<ck_render_2d::SceneBridge>>,
    updates: Option<ck_window::UpdateControl>,
    resize: Option<crate::window_api::ResizeSession>,
    relay: Option<ck_render_2d::WakeRelay>,
    /// The place-name choice every view of a place reads (CK-423).
    names: PlaceNameSetting,
}

impl Runtime {
    pub(crate) fn debug(&self) -> DebugSettings {
        self.values
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .debug
    }

    pub(crate) fn step_debug_level(&self) {
        let mut values = self.values.lock().unwrap_or_else(PoisonError::into_inner);
        let mut overrides = self
            .overrides
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        values.debug.level = u32::from(values.debug.level == 0);
        overrides.debug_level = Some(values.debug.level);
        self.apply_debug(values.debug);
        self.persist(&overrides);
    }

    #[cfg(test)]
    pub(crate) fn new(config: &Config, map: Option<SharedController>) -> Option<Arc<Self>> {
        Self::new_with_requests(config, map, None)
    }

    pub(crate) fn new_with_requests(
        config: &Config,
        map: Option<SharedController>,
        requests: Option<RequestWriter>,
    ) -> Option<Arc<Self>> {
        Some(Arc::new(Self {
            path: config.settings_file.clone()?,
            base: Values {
                tooltips: config.settings_base_tooltips,
                map: config.settings_base_map,
                graphics: config.settings_base_graphics,
                debug: config.settings_base_debug,
            },
            values: Mutex::new(Values {
                tooltips: config.tooltips,
                map: config.map_settings,
                graphics: config.graphics,
                debug: config.debug,
            }),
            base_debug: config.settings_base_debug,
            overrides: Mutex::new(config.settings_overrides.clone()),
            bindings: Mutex::new(config.bindings.clone()),
            base_bindings: config.settings_base_bindings.clone(),
            requests,
            map,
            bridge: None,
            updates: None,
            resize: None,
            relay: None,
            names: PlaceNameSetting::new(config.graphics.place_names),
        }))
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "the live runtime is wired once, from the application's parts"
    )]
    pub(crate) fn new_live(
        config: &Config,
        map: Option<SharedController>,
        requests: RequestWriter,
        bridge: Arc<ck_render_2d::SceneBridge>,
        updates: Option<ck_window::UpdateControl>,
        resize: crate::window_api::ResizeSession,
        relay: ck_render_2d::WakeRelay,
        names: PlaceNameSetting,
    ) -> Option<Arc<Self>> {
        let mut runtime = Self::new_with_requests(config, map, Some(requests))?;
        let fields = Arc::get_mut(&mut runtime).expect("new runtime is uniquely owned");
        fields.bridge = Some(bridge);
        fields.updates = updates;
        fields.resize = Some(resize);
        fields.relay = Some(relay);
        fields.names = names;
        fields.apply_vsync(config.graphics.vsync);
        fields.apply_debug(config.debug);
        Some(runtime)
    }

    pub(crate) fn extension(self: &Arc<Self>) -> Extension {
        let colours = Arc::clone(self);
        let tooltips = Arc::clone(self);
        let map = Arc::clone(self);
        let debug = Arc::clone(self);
        let set = Arc::clone(self);
        let reset = Arc::clone(self);
        let bindings = Arc::clone(self);
        let graphics = Arc::clone(self);
        let resize = Arc::clone(self);
        let set_bindings = Arc::clone(self);
        let capture = Arc::clone(self);
        let cancel_capture = Arc::clone(self);
        Extension::new("settings")
            .function(
                "colours",
                Arc::new(move |args| {
                    expect_no_arguments("settings.colours", args)?;
                    let overrides = colours
                        .overrides
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner);
                    Ok(vec![ConfigValue::Table(
                        overrides
                            .ui_colours
                            .iter()
                            .map(|(k, v)| (k.clone(), ConfigValue::String(v.clone())))
                            .collect(),
                    )])
                }),
            )
            .function(
                "tooltips",
                Arc::new(move |args| {
                    expect_no_arguments("settings.tooltips", args)?;
                    let values = *tooltips
                        .values
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner);
                    Ok(vec![tooltip_value(values.tooltips)])
                }),
            )
            .function(
                "map",
                Arc::new(move |args| {
                    expect_no_arguments("settings.map", args)?;
                    let values = *map.values.lock().unwrap_or_else(PoisonError::into_inner);
                    Ok(vec![map_value(values.map)])
                }),
            )
            .function(
                "debug",
                Arc::new(move |args| {
                    expect_no_arguments("settings.debug", args)?;
                    let values = debug.values.lock().unwrap_or_else(PoisonError::into_inner);
                    Ok(vec![debug_value(values.debug)])
                }),
            )
            .function("set", Arc::new(move |args| set.set(args)))
            .function("reset", Arc::new(move |args| reset.reset(args)))
            .function("graphics", Arc::new(move |args| graphics.graphics(args)))
            .function("resize", Arc::new(move |args| resize.resize(args)))
            .function(
                "bindings",
                Arc::new(move |args| {
                    expect_no_arguments("settings.bindings", args)?;
                    let current = bindings
                        .bindings
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner);
                    Ok(vec![bindings_value(&current, &bindings.base_bindings)])
                }),
            )
            .function(
                "set_bindings",
                Arc::new(move |args| set_bindings.set_bindings(args)),
            )
            .function(
                "capture_key",
                Arc::new(move |args| capture.capture_key(args)),
            )
            .function(
                "cancel_capture",
                Arc::new(move |args| cancel_capture.cancel_capture(args)),
            )
    }

    #[expect(
        clippy::too_many_lines,
        reason = "setting validation, request, state update and persistence are one transaction"
    )]
    fn set(&self, args: &[Option<ConfigValue>]) -> Result<Vec<ConfigValue>, String> {
        if args.len() != 2 {
            return Err("settings.set: expected a setting name and value".to_owned());
        }
        let Some(ConfigValue::String(name)) = args[0].as_ref() else {
            return Err("settings.set: setting name must be a string".to_owned());
        };
        let value = args[1]
            .as_ref()
            .ok_or_else(|| format!("settings.set: `{name}` requires a value"))?;
        let mut values = self.values.lock().unwrap_or_else(PoisonError::into_inner);
        let mut overrides = self
            .overrides
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        match name.as_str() {
            name if name.starts_with("ui.colours.") => {
                let key = &name["ui.colours.".len()..];
                let ConfigValue::String(colour) = value else {
                    return Err(format!("settings.set: `{name}` must be #rrggbb"));
                };
                if !["general", "location", "social", "expedition"].contains(&key)
                    || !crate::theme::valid_base(colour)
                {
                    return Err(format!("settings.set: `{name}` must be #rrggbb"));
                }
                overrides
                    .ui_colours
                    .insert(key.to_owned(), colour.to_ascii_lowercase());
            }
            "ui.tooltips.delay" => {
                let tenths = tooltip_number(name, value, 0, 20)?;
                values.tooltips.delay = f64::from(tenths) / 10.0;
                overrides.tooltip_delay = Some(values.tooltips.delay);
            }
            "ui.tooltips.lock_timer" => {
                let tenths = tooltip_number(name, value, 3, 30)?;
                values.tooltips.lock_timer = f64::from(tenths) / 10.0;
                overrides.tooltip_lock_timer = Some(values.tooltips.lock_timer);
            }
            "ui.tooltips.lock" => {
                let ConfigValue::String(value) = value else {
                    return Err(format!("settings.set: `{name}` must be a string"));
                };
                values.tooltips.lock = match value.as_str() {
                    "timer" => "timer",
                    "middle_mouse" => "middle_mouse",
                    "disabled" => "disabled",
                    _ => {
                        return Err(format!(
                            "settings.set: `{name}` value {value:?} is not accepted: use timer, middle_mouse or disabled"
                        ));
                    }
                };
                overrides.tooltip_lock = Some(values.tooltips.lock);
            }
            "map.pan_pixels_per_frame" => {
                values.map.pan_pixels_per_frame = map_integer(name, value, 1, 32)?;
                overrides.map_pan_pixels_per_frame = Some(values.map.pan_pixels_per_frame);
            }
            "map.zoom_steps_per_second" => {
                values.map.zoom_steps_per_second = map_integer(name, value, 1, 60)?;
                overrides.map_zoom_steps_per_second = Some(values.map.zoom_steps_per_second);
            }
            "map.scroll_points_per_step" => {
                values.map.scroll_points_per_step = map_integer(name, value, 1, 256)?;
                overrides.map_scroll_points_per_step = Some(values.map.scroll_points_per_step);
            }
            "ui.scale" => {
                let number = match value {
                    ConfigValue::Integer(1) => Some(1.0),
                    ConfigValue::Integer(2) => Some(2.0),
                    ConfigValue::Float(number) => Some(*number),
                    _ => None,
                };
                let k = number
                    .and_then(ck_render_2d::ui_scale::k_of_scale)
                    .ok_or_else(|| format!("settings.set: `{name}` must be 1, 1.5 or 2"))?;
                values.graphics.scale_limit_k = Some(k);
                overrides.ui_scale_limit_k = Some(k);
                self.apply_scale(Some(k));
            }
            "ui.list_look" => {
                let ConfigValue::String(look) = value else {
                    return Err(format!("settings.set: `{name}` must be a string"));
                };
                values.graphics.list_look = match look.as_str() {
                    "cards" => "cards",
                    "rows" => "rows",
                    _ => return Err(format!("settings.set: `{name}` must be cards or rows")),
                };
                overrides.ui_list_look = Some(values.graphics.list_look);
            }
            "ui.place_names" => {
                let ConfigValue::String(choice) = value else {
                    return Err(format!("settings.set: `{name}` must be a string"));
                };
                values.graphics.place_names = match choice.as_str() {
                    crate::place_names::ENGLISH => crate::place_names::ENGLISH,
                    crate::place_names::LOCAL => crate::place_names::LOCAL,
                    _ => return Err(format!("settings.set: `{name}` must be english or local")),
                };
                overrides.ui_place_names = Some(values.graphics.place_names);
                self.names.set(values.graphics.place_names);
            }
            "window.mode" => {
                let ConfigValue::String(mode) = value else {
                    return Err(format!("settings.set: `{name}` must be a string"));
                };
                let mode = WindowMode::try_from(mode.as_str())
                    .map_err(|error| format!("settings.set: `{name}` {error}"))?;
                self.resize
                    .as_ref()
                    .ok_or_else(|| "settings.set: window mode is unavailable".to_owned())?
                    .set_mode(mode, (values.graphics.width, values.graphics.height))?;
                values.graphics.mode = mode;
                overrides.window_mode = Some(mode);
            }
            "frame.fps_limit" => {
                let limit = fps_limit_value(name, value)?;
                values.graphics.fps_limit = limit;
                overrides.frame_fps_limit = Some(limit);
                self.apply_fps_limit(limit);
            }
            "frame.vsync" => {
                let ConfigValue::Bool(enabled) = value else {
                    return Err(format!("settings.set: `{name}` must be true or false"));
                };
                values.graphics.vsync = *enabled;
                overrides.frame_vsync = Some(*enabled);
                self.apply_vsync(*enabled);
            }
            "debug.level" => {
                let level = match value {
                    ConfigValue::Integer(0) => 0,
                    ConfigValue::Integer(1) => 1,
                    _ => return Err(format!("settings.set: `{name}` must be integer 0 or 1")),
                };
                values.debug.level = level;
                overrides.debug_level = Some(level);
                self.apply_debug(values.debug);
            }
            "debug.rate" => {
                let ConfigValue::String(rate) = value else {
                    return Err(format!(
                        "settings.set: `{name}` must be a string: `frames` or `updates`"
                    ));
                };
                values.debug.rate = match rate.as_str() {
                    "frames" => "frames",
                    "updates" => "updates",
                    _ => {
                        return Err(format!(
                            "settings.set: `{name}` must be `frames` or `updates`"
                        ));
                    }
                };
                overrides.debug_rate = Some(values.debug.rate);
                self.apply_debug(values.debug);
            }
            "debug.show_proposed_glossary_entries" => {
                let ConfigValue::Bool(enabled) = value else {
                    return Err(format!("settings.set: `{name}` must be true or false"));
                };
                values.debug.show_proposed_glossary_entries = *enabled;
                overrides.show_proposed_glossary_entries = Some(*enabled);
            }
            _ => return Err(format!("settings.set: unknown setting `{name}`")),
        }
        self.apply_map(values.map);
        self.persist(&overrides);
        Ok(Vec::new())
    }
}
