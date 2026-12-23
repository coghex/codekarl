//! The player's untracked UI settings file and the calls the UI VM uses to read and change it.

use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};

use ck_log::Level;
use ck_lua::{ConfigValue, Extension};
use ck_window::RequestWriter;
use ck_window::{Bindings, WindowMode};

use crate::config::{
    Config, DebugSettings, GraphicsSettings, MAX_FPS_LIMIT, MIN_FPS_LIMIT, MapSettings,
    SettingsOverrides, TooltipsConfig,
};
use crate::lifecycle::emit;
use crate::map_app::{self, SharedController};
use crate::place_names::PlaceNameSetting;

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

    #[expect(
        clippy::too_many_lines,
        reason = "validate, persist and publish a binding replacement as one operation"
    )]
    fn set_bindings(&self, args: &[Option<ConfigValue>]) -> Result<Vec<ConfigValue>, String> {
        if args.len() != 1 {
            return Err(
                "settings.set_bindings: expected one table of complete action binding lists"
                    .to_owned(),
            );
        }
        let Some(ConfigValue::Table(changes)) = args[0].as_ref() else {
            return Err("settings.set_bindings: expected a table".to_owned());
        };
        if changes.is_empty() {
            return Err(
                "settings.set_bindings: the table must change at least one action".to_owned(),
            );
        }
        let mut bindings = self.bindings.lock().unwrap_or_else(PoisonError::into_inner);
        let mut entries = bindings
            .actions()
            .iter()
            .map(|action| {
                (
                    action.name().to_owned(),
                    action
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
                            parts.join("+")
                        })
                        .collect::<Vec<_>>(),
                )
            })
            .collect::<std::collections::BTreeMap<_, _>>();
        for (action, value) in changes {
            if !crate::config::REBINDABLE_ACTIONS.contains(&action.as_str())
                || bindings.action(action).is_none()
            {
                return Err(format!(
                    "settings.set_bindings: `{action}` is not a rebindable player action in this run"
                ));
            }
            if bindings
                .action(action)
                .is_some_and(|current| current.bindings().len() > 2)
            {
                return Err(format!(
                    "settings.set_bindings: `{action}` has more than two current bindings and is read-only"
                ));
            }
            let values = match value {
                ConfigValue::Array(values) => values.as_slice(),
                ConfigValue::Table(values) if values.is_empty() => &[],
                _ => {
                    return Err(format!(
                        "settings.set_bindings: `{action}` must be an array"
                    ));
                }
            };
            if values.len() > 2 {
                return Err(format!(
                    "settings.set_bindings: `{action}` accepts at most two bindings"
                ));
            }
            let strings = values
                .iter()
                .map(|value| match value {
                    ConfigValue::String(value) => Ok(value.clone()),
                    _ => Err(format!(
                        "settings.set_bindings: `{action}` entries must be strings"
                    )),
                })
                .collect::<Result<Vec<_>, _>>()?;
            entries.insert(action.clone(), strings);
        }
        let next = Bindings::from_entries(entries)
            .map_err(|error| format!("settings.set_bindings: {error}"))?;
        let mut overrides = self
            .overrides
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        for action in changes.keys() {
            let current = next.action(action).expect("validated player action");
            let value = current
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
                    parts.join("+")
                })
                .collect::<Vec<_>>();
            let default = self
                .base_bindings
                .action(action)
                .expect("same action set")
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
                    parts.join("+")
                })
                .collect::<Vec<_>>();
            if value == default {
                overrides.bindings.remove(action);
            } else {
                overrides.bindings.insert(action.clone(), value);
            }
        }
        *bindings = next.clone();
        if let Some(requests) = &self.requests {
            requests.set_bindings(next);
        }
        self.persist(&overrides);
        Ok(Vec::new())
    }

    fn capture_key(&self, args: &[Option<ConfigValue>]) -> Result<Vec<ConfigValue>, String> {
        if args.len() != 1 {
            return Err("settings.capture_key: expected a request id".to_owned());
        }
        let Some(ConfigValue::String(id)) = args[0].as_ref() else {
            return Err("settings.capture_key: request id must be a string".to_owned());
        };
        if id.is_empty() || id.len() > 64 {
            return Err("settings.capture_key: request id must contain 1 to 64 bytes".to_owned());
        }
        let requests = self
            .requests
            .as_ref()
            .ok_or("settings.capture_key: input requests are unavailable")?;
        requests.capture_key(id.clone());
        Ok(Vec::new())
    }

    fn cancel_capture(&self, args: &[Option<ConfigValue>]) -> Result<Vec<ConfigValue>, String> {
        expect_no_arguments("settings.cancel_capture", args)?;
        let requests = self
            .requests
            .as_ref()
            .ok_or("settings.cancel_capture: input requests are unavailable")?;
        requests.cancel_key_capture();
        Ok(Vec::new())
    }

    fn reset(&self, args: &[Option<ConfigValue>]) -> Result<Vec<ConfigValue>, String> {
        if args.len() != 1 {
            return Err(
                "settings.reset: expected `tooltips`, `places`, `map`, `graphics`, `debug` or `bindings`"
                    .to_owned(),
            );
        }
        let Some(ConfigValue::String(tab)) = args[0].as_ref() else {
            return Err("settings.reset: tab must be a string".to_owned());
        };
        let mut values = self.values.lock().unwrap_or_else(PoisonError::into_inner);
        let mut overrides = self
            .overrides
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        match tab.as_str() {
            "colours" => overrides.ui_colours.clear(),
            "tooltips" => {
                values.tooltips = self.base.tooltips;
                overrides.tooltip_delay = None;
                overrides.tooltip_lock = None;
                overrides.tooltip_lock_timer = None;
            }
            "map" => {
                values.map = self.base.map;
                overrides.map_pan_pixels_per_frame = None;
                overrides.map_zoom_steps_per_second = None;
                overrides.map_scroll_points_per_step = None;
                self.apply_map(values.map);
            }
            "graphics" => {
                let base = self.base.graphics;
                // Keep graphics reset atomic if the live window cannot accept the reset size.
                self.resize
                    .as_ref()
                    .ok_or_else(|| "settings.reset: graphics resize is unavailable".to_owned())?
                    .resize((base.width, base.height), values.graphics.mode)?;
                // The place names are on the general tab, which resets them separately.
                let place_names = values.graphics.place_names;
                values.graphics = base;
                values.graphics.place_names = place_names;
                overrides.ui_scale_limit_k = None;
                overrides.ui_list_look = None;
                overrides.window_width = None;
                overrides.window_height = None;
                overrides.window_mode = None;
                self.resize
                    .as_ref()
                    .ok_or_else(|| "settings.reset: window mode is unavailable".to_owned())?
                    .set_mode(base.mode, (base.width, base.height))?;
                overrides.frame_fps_limit = None;
                overrides.frame_vsync = None;
                self.apply_scale(values.graphics.scale_limit_k);
                self.apply_fps_limit(values.graphics.fps_limit);
                self.apply_vsync(values.graphics.vsync);
            }
            "places" => {
                values.graphics.place_names = self.base.graphics.place_names;
                overrides.ui_place_names = None;
                self.names.set(values.graphics.place_names);
            }
            "debug" => {
                values.debug = self.base_debug;
                overrides.debug_level = None;
                overrides.debug_rate = None;
                overrides.show_proposed_glossary_entries = None;
                self.apply_debug(values.debug);
            }
            "bindings" | "defaults" => {
                *self.bindings.lock().unwrap_or_else(PoisonError::into_inner) =
                    self.base_bindings.clone();
                overrides.bindings.clear();
                if let Some(requests) = &self.requests {
                    requests.set_bindings(self.base_bindings.clone());
                }
            }
            _ => {
                return Err(format!(
                    "settings.reset: unknown tab `{tab}`; use tooltips, places, map, graphics, debug or bindings"
                ));
            }
        }
        self.persist(&overrides);
        Ok(Vec::new())
    }

    fn apply_map(&self, settings: MapSettings) {
        if let Some(map) = &self.map {
            map_app::lock(map).set_controls(
                settings.pan_pixels_per_frame,
                settings.zoom_steps_per_second,
                settings.scroll_points_per_step,
            );
        }
    }

    fn apply_scale(&self, limit: Option<u32>) {
        if let Some(bridge) = &self.bridge {
            bridge.set_ui_scale_limit(limit);
        }
        if let Some(updates) = &self.updates {
            updates.wake();
        }
    }

    /// Gives the frame-rate limit to the presenter's thread, at once and from its next frame.
    fn apply_fps_limit(&self, limit: Option<u32>) {
        if let Some(relay) = &self.relay {
            relay.set_frame_limit(limit);
        }
    }

    /// Gives the display-sync setting to the native presenter through the render-thread relay.
    fn apply_vsync(&self, enabled: bool) {
        if let Some(relay) = &self.relay {
            relay.set_vsync(enabled);
        }
    }

    fn apply_debug(&self, settings: DebugSettings) {
        if let Some(requests) = &self.requests {
            requests.set_draw_every_refresh(settings.level > 0 && settings.rate == "frames");
        }
    }

    fn graphics(&self, args: &[Option<ConfigValue>]) -> Result<Vec<ConfigValue>, String> {
        expect_no_arguments("settings.graphics", args)?;
        let values = *self.values.lock().unwrap_or_else(PoisonError::into_inner);
        let mut entries = std::collections::BTreeMap::from([
            (
                "list_look".into(),
                ConfigValue::String(values.graphics.list_look.into()),
            ),
            (
                "place_names".into(),
                ConfigValue::String(values.graphics.place_names.into()),
            ),
            (
                "width".into(),
                ConfigValue::Integer(i64::from(values.graphics.width)),
            ),
            (
                "height".into(),
                ConfigValue::Integer(i64::from(values.graphics.height)),
            ),
            (
                "mode".into(),
                ConfigValue::String(values.graphics.mode.as_str().into()),
            ),
            ("vsync".into(), ConfigValue::Bool(values.graphics.vsync)),
        ]);
        if let Some(k) = values.graphics.scale_limit_k {
            entries.insert("scale".into(), ConfigValue::Float(f64::from(k) / 2.0));
        }
        if let Some(limit) = values.graphics.fps_limit {
            entries.insert("fps_limit".into(), ConfigValue::Integer(i64::from(limit)));
        }
        Ok(vec![ConfigValue::Table(entries)])
    }

    fn resize(&self, args: &[Option<ConfigValue>]) -> Result<Vec<ConfigValue>, String> {
        if args.len() != 2 {
            return Err("settings.resize: expected width and height".into());
        }
        let dimension = |index: usize, name: &str| -> Result<u32, String> {
            let Some(ConfigValue::Integer(value)) = args[index].as_ref() else {
                return Err(format!("settings.resize: `{name}` must be an integer"));
            };
            u32::try_from(*value).map_err(|_| {
                format!("settings.resize: `{name}` must be a nonnegative integer that fits u32")
            })
        };
        let width = dimension(0, "width")?;
        let height = dimension(1, "height")?;
        let mode = self
            .values
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .graphics
            .mode;
        let result = self
            .resize
            .as_ref()
            .ok_or_else(|| "settings.resize: window resize is unavailable".to_owned())?
            .resize((width, height), mode)?;
        let mut values = self.values.lock().unwrap_or_else(PoisonError::into_inner);
        let mut overrides = self
            .overrides
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        values.graphics.width = result.kept.0;
        values.graphics.height = result.kept.1;
        overrides.window_width = Some(result.kept.0);
        overrides.window_height = Some(result.kept.1);
        self.persist(&overrides);
        Ok(vec![
            ConfigValue::Integer(i64::from(result.used.0)),
            ConfigValue::Integer(i64::from(result.used.1)),
        ])
    }

    fn persist(&self, overrides: &SettingsOverrides) {
        if let Err(error) =
            crate::game::saves::write_atomically(&self.path, &settings_text(overrides))
        {
            emit(
                Level::Warn,
                "config",
                format_args!("{}: could not write settings: {error}", self.path.display()),
            );
        }
    }
}

/// The value of `frame.fps_limit` a script sets: an integer from 30 to 240, or the text `"none"`.
fn fps_limit_value(name: &str, value: &ConfigValue) -> Result<Option<u32>, String> {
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

fn expect_no_arguments(name: &str, args: &[Option<ConfigValue>]) -> Result<(), String> {
    if args.is_empty() {
        Ok(())
    } else {
        Err(format!("{name}: expected no arguments"))
    }
}

fn tooltip_value(settings: TooltipsConfig) -> ConfigValue {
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

fn map_value(settings: MapSettings) -> ConfigValue {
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

fn debug_value(settings: DebugSettings) -> ConfigValue {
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

fn bindings_value(bindings: &Bindings, defaults: &Bindings) -> ConfigValue {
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

fn tooltip_number(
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

fn map_integer(name: &str, value: &ConfigValue, minimum: u32, maximum: u32) -> Result<u32, String> {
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

fn settings_text(overrides: &SettingsOverrides) -> Vec<u8> {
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

#[cfg(test)]
mod tests {
    use super::*;
    use ck_lua::HostFunction;
    use std::fs;
    use std::sync::OnceLock;

    #[test]
    fn colour_overrides_are_validated_persisted_and_reset_independently() {
        let rig = LiveRig::with_saved_settings(
            "",
            Some(
                "[ui]\nplace_names = 'local'\n[ui.colours]\ngeneral = '#AbCdEf'\nlocation = 'bad'\n",
            ),
            None,
            false,
        );
        assert_eq!(
            rig.config
                .settings_overrides
                .ui_colours
                .get("general")
                .map(String::as_str),
            Some("#abcdef")
        );
        assert!(
            !rig.config
                .settings_overrides
                .ui_colours
                .contains_key("location")
        );
        assert!(
            rig.config
                .settings_warnings
                .iter()
                .any(|w| w.contains("location"))
        );
        let call = |name: &str, value: &str| {
            rig.runtime.set(&[
                Some(ConfigValue::String(name.into())),
                Some(ConfigValue::String(value.into())),
            ])
        };
        assert!(
            call("ui.colours.social", "invalid")
                .unwrap_err()
                .contains("ui.colours.social")
        );
        call("ui.colours.social", "#123ABC").unwrap();
        let saved: toml::Value =
            toml::from_str(&fs::read_to_string(&rig.settings_path).unwrap()).unwrap();
        assert_eq!(saved["ui"]["colours"]["social"].as_str(), Some("#123abc"));
        rig.runtime
            .reset(&[Some(ConfigValue::String("colours".into()))])
            .unwrap();
        let saved: toml::Value =
            toml::from_str(&fs::read_to_string(&rig.settings_path).unwrap()).unwrap();
        assert!(saved["ui"].get("colours").is_none());
        assert_eq!(saved["ui"]["place_names"].as_str(), Some("local"));
        let restarted = crate::config::load(&rig.config_path).expect("reload settings");
        assert!(restarted.settings_overrides.ui_colours.is_empty());
        assert_eq!(restarted.graphics.place_names, "local");
    }

    #[test]
    fn restart_combines_theme_defaults_with_independent_saved_overrides() {
        let rig = LiveRig::with_saved_settings(
            "",
            Some(
                "[ui]\nplace_names = 'local'\n[ui.colours]\ngeneral = '#123456'\nlocation = 'invalid'\n",
            ),
            None,
            false,
        );
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let source = fs::read_to_string(root.join("assets/ui/theme.toml"))
            .unwrap()
            .replace("location = \"#4fb3c8\"", "location = \"#2468ac\"");
        let theme = Arc::new(crate::theme::parse(&source).unwrap());
        let script = "local c = require('lib.theme').bases(); assert(c.general == '#123456' and c.location == '#2468ac' and c.social == '#6e130f'); settings.reset('colours')";
        let _first = crate::testing::Harness::new(
            script,
            crate::testing::Extras {
                modules: Some(root.join("scripts/ui")),
                extensions: vec![
                    rig.runtime.extension(),
                    crate::theme::extension(Arc::clone(&theme)),
                ],
                ..Default::default()
            },
        );
        let config = crate::config::load(&rig.config_path).unwrap();
        assert_eq!(config.graphics.place_names, "local");
        let runtime = Runtime::new(&config, None).unwrap();
        let _second = crate::testing::Harness::new(
            "local c = require('lib.theme').bases(); assert(c.general == '#6e130f' and c.location == '#2468ac' and c.social == '#6e130f' and c.expedition == '#c9932e')",
            crate::testing::Extras {
                modules: Some(root.join("scripts/ui")),
                extensions: vec![runtime.extension(), crate::theme::extension(theme)],
                ..Default::default()
            },
        );
    }

    struct LiveRig {
        _dir: crate::testing::Dir,
        config_path: PathBuf,
        settings_path: PathBuf,
        config: Config,
        requests: ck_window::Requests,
        notifier: Arc<ck_window::Notifier>,
        screen: crate::window_api::ScreenCell,
        bridge: Arc<ck_render_2d::SceneBridge>,
        headless: Option<Arc<crate::window_api::HeadlessNotes>>,
        update_control: ck_window::UpdateControl,
        relay: ck_render_2d::WakeRelay,
        runtime: Arc<Runtime>,
    }

    #[derive(Default)]
    struct ScaleSink(Mutex<usize>);

    impl ck_render_2d::QuadSink for ScaleSink {
        fn publish(&self, _snapshot: ck_render_2d::Snapshot) -> Option<ck_render_2d::Snapshot> {
            *self.0.lock().unwrap_or_else(PoisonError::into_inner) += 1;
            None
        }
    }

    impl LiveRig {
        fn new(
            config_text: &str,
            screen_snapshot: Option<ck_window::ScreenSnapshot>,
            headless: bool,
        ) -> Self {
            Self::with_saved_settings(config_text, None, screen_snapshot, headless)
        }

        fn with_saved_settings(
            config_text: &str,
            saved_settings: Option<&str>,
            screen_snapshot: Option<ck_window::ScreenSnapshot>,
            headless: bool,
        ) -> Self {
            let dir = crate::testing::Dir::new();
            let config_path = dir.0.join("config.toml");
            fs::write(&config_path, config_text).expect("write config");
            let initial_config = crate::config::load(&config_path).expect("load config");
            let settings_path = initial_config.settings_file.clone().expect("settings path");
            if let Some(saved_settings) = saved_settings {
                fs::write(&settings_path, saved_settings).expect("write saved settings");
            }
            let config = crate::config::load(&config_path).expect("load effective config");
            let settings_path = config.settings_file.clone().expect("settings path");
            let screen = Arc::new(OnceLock::new());
            if let Some(snapshot) = screen_snapshot {
                screen.set(snapshot).expect("set screen snapshot");
            }
            let requests = ck_window::Requests::new();
            let notifier = ck_window::Notifier::new();
            let bridge = ck_render_2d::SceneBridge::new(ck_render_2d::Filter::Nearest);
            let headless = headless.then(|| Arc::new(crate::window_api::HeadlessNotes::logging()));
            let update_control = ck_window::UpdateControl::new();
            let request_writer = requests.writer(Arc::clone(&notifier));
            let resize = crate::window_api::ResizeSession::new(
                request_writer.clone(),
                Arc::clone(&screen),
                headless.clone(),
            );
            let relay = ck_render_2d::WakeRelay::default();
            relay.set_frame_limit(config.graphics.fps_limit);
            let runtime = Runtime::new_live(
                &config,
                None,
                request_writer,
                Arc::clone(&bridge),
                Some(update_control.clone()),
                resize,
                relay.clone(),
                PlaceNameSetting::new(config.graphics.place_names),
            )
            .expect("live settings runtime");
            Self {
                _dir: dir,
                config_path,
                settings_path,
                config,
                requests,
                notifier,
                screen,
                bridge,
                headless,
                update_control,
                relay,
                runtime,
            }
        }

        fn run(&self, script: &str) -> crate::testing::Harness {
            crate::testing::Harness::new(
                script,
                crate::testing::Extras {
                    extensions: vec![self.runtime.extension()],
                    requests: Some(self.requests.clone()),
                    notifier: Some(Arc::clone(&self.notifier)),
                    screen: Some(Arc::clone(&self.screen)),
                    ui_scale_limit_k: self.config.ui_scale_limit_k,
                    headless: self.headless.clone(),
                    ..Default::default()
                },
            )
        }

        fn run_with_bridge(&self, script: &str) -> crate::testing::Harness {
            crate::testing::Harness::new(
                script,
                crate::testing::Extras {
                    extensions: vec![self.runtime.extension()],
                    requests: Some(self.requests.clone()),
                    notifier: Some(Arc::clone(&self.notifier)),
                    bridge: Some(Arc::clone(&self.bridge)),
                    screen: Some(Arc::clone(&self.screen)),
                    ui_scale_limit_k: self.config.ui_scale_limit_k,
                    headless: self.headless.clone(),
                    ..Default::default()
                },
            )
        }

        fn attach_scale_bridge(&self, pixels: (u32, u32)) -> Arc<ScaleSink> {
            self.bridge.set_ui_scale_limit(self.config.ui_scale_limit_k);
            let sink = Arc::new(ScaleSink::default());
            self.bridge
                .attach(
                    &ck_window::WindowDesc {
                        title: "settings scale".into(),
                        width: pixels.0 / 2,
                        height: pixels.1 / 2,
                        clear: [0.0; 3],
                        unit: ck_window::SizeUnit::Points,
                        resizable: true,
                        min: None,
                        pixel_request: Some(ck_window::PixelRequest {
                            size: (1280, 800),
                            min: Some((1280, 800)),
                        }),
                    },
                    ck_window::PixelSize {
                        width: pixels.0,
                        height: pixels.1,
                    },
                    Arc::clone(&sink) as Arc<dyn ck_render_2d::QuadSink>,
                )
                .expect("attach settings scale bridge");
            sink
        }
    }

    #[test]
    fn debug_settings_are_live_validated_persisted_and_reset_to_config_values() {
        let rig = LiveRig::new("[debug]\nlevel = 1\nrate = 'updates'\n", None, false);
        let _harness = rig.run(
            r"
local d = settings.debug()
assert(d.level == 1 and d.rate == 'updates')
settings.set('debug.level', 0)
settings.set('debug.rate', 'frames')
d = settings.debug()
assert(d.level == 0 and d.rate == 'frames')
for _, pair in ipairs({{'debug.level', 2}, {'debug.level', -1}, {'debug.level', 0.5}, {'debug.rate', 'seconds'}, {'debug.rate', 'other'}}) do
  local before = settings.debug()
  local ok, message = pcall(function() settings.set(pair[1], pair[2]) end)
  assert(not ok and string.find(tostring(message), pair[1], 1, true))
  local after = settings.debug()
  assert(before.level == after.level and before.rate == after.rate)
end
settings.reset('debug')
d = settings.debug()
assert(d.level == 1 and d.rate == 'updates')
",
        );
        let written = fs::read_to_string(&rig.settings_path).expect("settings persisted");
        assert!(
            !written.contains("[debug]"),
            "reset removes both debug overrides"
        );
        let serialized = settings_text(&SettingsOverrides {
            debug_level: Some(1),
            debug_rate: Some("updates"),
            ..Default::default()
        });
        assert!(
            String::from_utf8(serialized)
                .unwrap()
                .contains("[debug]\nlevel = 1\nrate = \"updates\"")
        );
    }

    #[test]
    fn debug_settings_defaults_reset_cleanly_and_control_continuous_draw_requests() {
        let rig = LiveRig::new("", None, false);
        let requests = rig.requests.reader();
        assert_eq!(requests.take().draw_every_refresh, Some(false));
        {
            let _harness =
                rig.run("settings.set('debug.level', 1); settings.set('debug.rate', 'frames')");
        }
        assert_eq!(requests.take().draw_every_refresh, Some(true));
        let written = fs::read_to_string(&rig.settings_path).expect("debug settings are written");
        assert!(written.contains("[debug]\nlevel = 1\nrate = \"frames\""));

        {
            let _harness = rig.run("settings.set('debug.rate', 'updates')");
        }
        assert_eq!(requests.take().draw_every_refresh, Some(false));
        {
            let _harness = rig.run("settings.set('debug.level', 0)");
        }
        assert_eq!(requests.take().draw_every_refresh, Some(false));
        {
            let _harness = rig.run("settings.set('debug.rate', 'frames')");
        }
        assert_eq!(requests.take().draw_every_refresh, Some(false));

        {
            let _harness = rig.run("settings.reset('debug')");
        }
        assert_eq!(requests.take().draw_every_refresh, Some(false));
        let written = fs::read_to_string(&rig.settings_path).expect("settings file remains");
        assert!(!written.contains("[debug]"));
        {
            let _harness =
                rig.run("local d = settings.debug(); assert(d.level == 0 and d.rate == 'frames')");
        }
    }

    #[test]
    fn the_place_name_choice_defaults_to_english_persists_reloads_and_resets_without_touching_graphics()
     {
        let dir = crate::testing::Dir::new();
        let config_path = dir.0.join("config.toml");
        fs::write(&config_path, "[game]\nscenario = 'scenario'\n").expect("write config");
        let config = crate::config::load(&config_path).expect("load config and settings");
        let path = config.settings_file.clone().expect("settings path");
        assert_eq!(config.graphics.place_names, "english");
        let runtime = Runtime::new(&config, None).expect("runtime settings");
        assert_eq!(runtime.names.choice(), "english");
        let script = r#"
assert(settings.graphics().place_names == "english")
settings.set("ui.place_names", "local")
assert(settings.graphics().place_names == "local")
local ok, message = pcall(function() settings.set("ui.place_names", "french") end)
assert(not ok and string.find(tostring(message), "english or local", 1, true))
assert(settings.graphics().place_names == "local")
"#;
        let harness = crate::testing::Harness::new(
            script,
            crate::testing::Extras {
                extensions: vec![runtime.extension()],
                ..Default::default()
            },
        );
        drop(harness);
        assert_eq!(
            runtime.names.choice(),
            "local",
            "the shared handle the views read follows the setting at once"
        );
        let written: toml::Value =
            toml::from_str(&fs::read_to_string(&path).expect("settings were written"))
                .expect("written TOML parses");
        assert_eq!(written["ui"]["place_names"].as_str(), Some("local"));
        // A later start reads it back, and the choice is not in the game's own configuration.
        let reloaded = crate::config::load(&config_path).expect("reload");
        assert_eq!(reloaded.graphics.place_names, "local");
        assert_eq!(reloaded.settings_base_graphics.place_names, "english");
        let runtime = Runtime::new(&reloaded, None).expect("runtime settings");
        assert_eq!(runtime.names.choice(), "local");
        let harness = crate::testing::Harness::new(
            "settings.reset('places'); assert(settings.graphics().place_names == 'english')",
            crate::testing::Extras {
                extensions: vec![runtime.extension()],
                ..Default::default()
            },
        );
        drop(harness);
        assert_eq!(runtime.names.choice(), "english");
        assert!(
            !fs::read_to_string(&path)
                .expect("settings file")
                .contains("place_names"),
            "a reset removes the kept choice"
        );
    }

    #[test]
    fn the_graphics_defaults_leave_the_place_name_choice_alone() {
        let rig = LiveRig::with_saved_settings(
            "[frame]\nvsync = true\n",
            Some("[ui]\nplace_names = 'local'\nlist_look = 'rows'\n"),
            Some(ck_window::ScreenSnapshot {
                backing: 1.0,
                screen_points: (2560, 1600),
                visible_points: (2560, 1600),
            }),
            false,
        );
        assert_eq!(rig.runtime.names.choice(), "local");
        {
            let _harness = rig.run(
                "window.open{title='places', width=1280, height=800, clear={0,0,0}, resizable=true}\nsettings.reset('graphics')\nlocal g = settings.graphics()\nassert(g.list_look == 'cards' and g.place_names == 'local')",
            );
        }
        assert_eq!(rig.runtime.names.choice(), "local");
        let written = fs::read_to_string(&rig.settings_path).expect("settings file");
        assert!(written.contains("place_names = \"local\""), "{written}");
        assert!(!written.contains("list_look"), "{written}");
    }

    #[test]
    fn ui_calls_set_read_reset_and_persist_without_changing_other_tab_values() {
        let dir = crate::testing::Dir::new();
        let config_path = dir.0.join("config.toml");
        fs::write(
            &config_path,
            "[game]\nscenario = 'scenario'\n\n[ui.tooltips]\ndelay = 0.3\n\n[input.bindings]\ntime_pause = ['Control+KeyP']\ngame_quickload = []\n",
        )
        .expect("write config");
        let config = crate::config::load(&config_path).expect("load config and settings");
        let path = config.settings_file.clone().expect("settings path");
        let runtime = Runtime::new(&config, None).expect("runtime settings");
        let script = r#"
assert(settings.tooltips().delay == 0.3)
assert(settings.map().pan_pixels_per_frame == 4)
settings.set("ui.tooltips.delay", 3 * 0.1)
assert(math.abs(settings.tooltips().delay - 0.3) < 1e-9)
settings.set("ui.tooltips.delay", 0.8)
settings.set("map.pan_pixels_per_frame", 9)
assert(settings.tooltips().delay == 0.8)
assert(settings.map().pan_pixels_per_frame == 9)
local ok, message = pcall(function() settings.set("ui.tooltips.delay", 0.25) end)
assert(not ok and string.find(tostring(message), "ui.tooltips.delay", 1, true))
assert(settings.tooltips().delay == 0.8)
local actions = settings.bindings()
assert(#actions == 20)
assert(actions[1].name == "close" and actions[1].bindings[1] == "Escape")
local pause, quickload
for _, action in ipairs(actions) do
  if action.name == "time_pause" then pause = action end
  if action.name == "game_quickload" then quickload = action end
end
assert(pause.bindings[1] == "Control+KeyP")
assert(#quickload.bindings == 0)
settings.reset("tooltips")
assert(settings.tooltips().delay == 0.3)
assert(settings.map().pan_pixels_per_frame == 9)
"#;
        let harness = crate::testing::Harness::new(
            script,
            crate::testing::Extras {
                extensions: vec![runtime.extension()],
                ..Default::default()
            },
        );

        let written = fs::read_to_string(&path).expect("settings were written synchronously");
        let written: toml::Value = toml::from_str(&written).expect("written TOML parses");
        assert_eq!(written["map"]["pan_pixels_per_frame"].as_integer(), Some(9));
        assert!(
            written.get("ui").is_none(),
            "tooltips reset removes only its table"
        );
        assert!(!path.with_extension("toml.tmp").exists());
        drop(harness);

        let second_start = crate::config::load(&config_path).expect("second start reads settings");
        assert!(second_start.settings_warnings.is_empty());
        assert!((second_start.tooltips.delay - 0.3).abs() < 1.0e-9);
        assert_eq!(second_start.map_settings.pan_pixels_per_frame, 9);
    }

    #[test]
    fn rejected_sets_name_the_setting_and_write_nothing() {
        let dir = crate::testing::Dir::new();
        let config_path = dir.0.join("config.toml");
        fs::write(&config_path, "[ui.tooltips]\ndelay = 0.3\n").expect("write config");
        let config = crate::config::load(&config_path).expect("load config and settings");
        let path = config.settings_file.clone().expect("settings path");
        let runtime = Runtime::new(&config, None).expect("runtime settings");
        let script = r#"
for _, item in ipairs({
  {"ui.tooltips.delay", 0.25},
  {"ui.tooltips.lock", "never"},
  {"map.pan_pixels_per_frame", 0},
  {"map.directory", "other"},
  {"not.a.setting", 1},
}) do
  local ok, message = pcall(function() settings.set(item[1], item[2]) end)
  assert(not ok and string.find(tostring(message), item[1], 1, true))
end
assert(settings.tooltips().delay == 0.3)
assert(settings.map().pan_pixels_per_frame == 4)
"#;
        let _harness = crate::testing::Harness::new(
            script,
            crate::testing::Extras {
                extensions: vec![runtime.extension()],
                ..Default::default()
            },
        );
        assert!(!path.exists(), "a refused setting does not create the file");
        assert!(!path.with_extension("toml.tmp").exists());
    }

    #[test]
    fn binding_change_is_validated_as_a_whole_and_defaults_preserve_other_settings() {
        let dir = crate::testing::Dir::new();
        let config_path = dir.0.join("config.toml");
        fs::write(&config_path, "[game]\nscenario = '.'\n").expect("write config");
        fs::write(
            dir.0.join("settings.toml"),
            "[map]\npan_pixels_per_frame = 9\n",
        )
        .expect("write existing settings");
        let config = crate::config::load(&config_path).expect("load config");
        let requests = ck_window::Requests::new();
        let reader = requests.reader();
        let runtime = Runtime::new_with_requests(
            &config,
            None,
            Some(requests.writer(ck_window::Notifier::new())),
        )
        .expect("runtime settings");
        let rejected = r"
local before = settings.bindings()
assert(#before == 20)
local ok, message = pcall(function()
  settings.set_bindings({time_pause={'Control+KeyQ'}, close={'KeyQ'}})
end)
assert(not ok and string.find(tostring(message), 'close', 1, true))
assert(settings.bindings()[1].name == before[1].name)
";
        let rejected_harness = crate::testing::Harness::new(
            rejected,
            crate::testing::Extras {
                extensions: vec![runtime.extension()],
                ..Default::default()
            },
        );
        let unchanged = fs::read(config.settings_file.as_ref().unwrap())
            .expect("refused binding change leaves the settings file untouched");
        assert_eq!(unchanged, b"[map]\npan_pixels_per_frame = 9\n");
        assert!(
            reader.take().bindings.is_none(),
            "refusal queues no mapper change"
        );
        drop(rejected_harness);
        let script = r"
local before = settings.bindings()
settings.set_bindings({time_pause={'Control+KeyQ'}, map_pan_left={}})
local current = settings.bindings()
local pause, left, close
for _, action in ipairs(current) do
  if action.name == 'time_pause' then pause = action end
  if action.name == 'map_pan_left' then left = action end
  if action.name == 'close' then close = action end
end
assert(pause.bindings[1] == 'Control+KeyQ' and pause.default[1] == 'Space')
assert(#left.bindings == 0 and close.fixed)
settings.reset('defaults')
assert(settings.bindings()[1].name == before[1].name)
";
        let _harness = crate::testing::Harness::new(
            script,
            crate::testing::Extras {
                extensions: vec![runtime.extension()],
                ..Default::default()
            },
        );
        let changed = reader
            .take()
            .bindings
            .expect("binding replacement was queued");
        assert_eq!(
            changed, config.bindings,
            "defaults restored configuration bindings"
        );
        let written =
            fs::read_to_string(config.settings_file.as_ref().unwrap()).expect("settings persist");
        assert!(!written.contains("[input.bindings]"));
        assert!(written.contains("pan_pixels_per_frame = 9"));
    }

    #[test]
    fn every_rebindable_action_the_find_key_included_can_be_rebound_and_cleared() {
        let dir = crate::testing::Dir::new();
        let config_path = dir.0.join("config.toml");
        fs::write(&config_path, "[game]\nscenario = '.'\n").expect("write config");
        let config = crate::config::load(&config_path).expect("load config");
        let requests = ck_window::Requests::new();
        let reader = requests.reader();
        let runtime = Runtime::new_with_requests(
            &config,
            None,
            Some(requests.writer(ck_window::Notifier::new())),
        )
        .expect("runtime settings");
        let run = |script: &str| {
            let _harness = crate::testing::Harness::new(
                &format!(
                    r"
local function keys(name)
  for _, action in ipairs(settings.bindings()) do
    if action.name == name then return table.concat(action.bindings, ' ') end
  end
  error('the run has no action ' .. name)
end
{script}"
                ),
                crate::testing::Extras {
                    extensions: vec![runtime.extension()],
                    ..Default::default()
                },
            );
        };
        run(r"
assert(keys('game_find') == 'KeyF')
settings.set_bindings({game_find={'KeyG'}})
assert(keys('game_find') == 'KeyG')
settings.set_bindings({game_find={'Control+KeyG'}, time_pause={'KeyF'}})
assert(keys('game_find') == 'Control+KeyG' and keys('time_pause') == 'KeyF')
");
        let published = reader.take().bindings.expect("binding change was queued");
        let saved = crate::config::load(&config_path).expect("second start reads settings");
        assert!(saved.settings_warnings.is_empty());
        for bindings in [&published, &saved.bindings] {
            let find = bindings.action("game_find").unwrap().bindings();
            assert_eq!(find.len(), 1);
            assert_eq!(find[0].key().name(), "KeyG");
            assert!(find[0].requires_control());
            let pause = bindings.action("time_pause").unwrap().bindings();
            assert_eq!(pause.len(), 1);
            assert_eq!(pause[0].key().name(), "KeyF");
        }
        // The setter once kept its own list, which missed an action the settings window offered.
        for action in crate::config::REBINDABLE_ACTIONS {
            run(&format!(
                r"
settings.set_bindings({{{action}={{'Control+KeyJ'}}}})
assert(keys('{action}') == 'Control+KeyJ')
settings.set_bindings({{{action}={{}}}})
assert(keys('{action}') == '')"
            ));
        }
    }

    #[test]
    fn binding_lists_follow_the_actions_available_in_each_run() {
        let dir = crate::testing::Dir::new();
        for (name, config_text, expected) in [
            ("game", "[game]\nscenario = '.'\n", "game_quicksave"),
            ("map", "[map]\ndirectory = '.'\n", "map_pan_left"),
            ("neither", "", "close"),
        ] {
            let config_path = dir.0.join(format!("{name}.toml"));
            fs::write(&config_path, config_text).expect("write run config");
            let config = crate::config::load(&config_path).expect("load run config");
            let runtime = Runtime::new(&config, None).expect("settings runtime");
            let script = format!(
                r#"
local actions = settings.bindings()
local names = {{}}
for _, item in ipairs(actions) do names[item.name] = true end
assert(names.close and names["{expected}"])
if "{name}" == "game" then assert(names.debug_layer) end
assert(not names.move_left and not names.custom_action)
local ok = pcall(function() settings.set_bindings({{move_left={{"KeyZ"}}}}) end)
assert(not ok)
settings.reset("bindings")
for _, item in ipairs(settings.bindings()) do
  assert(item.name == "close" or item.name:match("^time_") or item.name:match("^game_") or item.name:match("^window_") or item.name:match("^map_") or item.name == "debug_layer")
end
"#
            );
            let _harness = crate::testing::Harness::new(
                &script,
                crate::testing::Extras {
                    extensions: vec![runtime.extension()],
                    ..Default::default()
                },
            );
        }
    }

    #[test]
    fn configured_close_and_non_player_bindings_survive_player_changes_and_reset() {
        let dir = crate::testing::Dir::new();
        let config_path = dir.0.join("config.toml");
        fs::write(
            &config_path,
            "[game]\nscenario = '.'\n\n[input.bindings]\nclose = ['KeyQ']\nmove_left = ['KeyZ']\n",
        )
        .expect("write config");
        let settings_path = dir.0.join("settings.toml");
        fs::write(
            &settings_path,
            "[input.bindings]\nclose = ['KeyQ']\nmove_left = ['KeyZ']\n",
        )
        .expect("write configured bindings");
        let config = crate::config::load(&config_path).expect("load config and settings");
        let runtime = Runtime::new(&config, None).expect("settings runtime");
        let script = r#"
local actions = settings.bindings()
local close, move_left
for _, item in ipairs(actions) do
  if item.name == "close" then close = item end
  if item.name == "move_left" then move_left = item end
end
assert(close and close.bindings[1] == "KeyQ" and close.fixed)
assert(move_left == nil)
settings.set_bindings({time_pause={"KeyP"}})
settings.reset("bindings")
local after = settings.bindings()
assert(after[1].name == "close" and after[1].bindings[1] == "KeyQ")
local ok = pcall(function() settings.set_bindings({move_left={"KeyX"}}) end)
assert(not ok)
"#;
        let _harness = crate::testing::Harness::new(
            script,
            crate::testing::Extras {
                extensions: vec![runtime.extension()],
                ..Default::default()
            },
        );
        let written = fs::read_to_string(&settings_path).expect("settings persist");
        assert!(!written.contains("[input.bindings]"));
        let current = runtime
            .bindings
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        assert_eq!(
            current.action("close").unwrap().bindings()[0].key().name(),
            "KeyQ"
        );
        assert_eq!(
            current.action("move_left").unwrap().bindings()[0]
                .key()
                .name(),
            "KeyZ",
            "reset restores the non-player config action"
        );
    }

    #[test]
    fn failed_settings_write_does_not_raise_or_roll_back_the_live_mapper_change() {
        let dir = crate::testing::Dir::new();
        let config_path = dir.0.join("config.toml");
        fs::write(&config_path, "[game]\nscenario = '.'\n").expect("write config");
        let config = crate::config::load(&config_path).expect("load config");
        let settings_path = config.settings_file.clone().expect("settings path");
        fs::create_dir(&settings_path).expect("make settings path unwritable as a file");
        let requests = ck_window::Requests::new();
        let reader = requests.reader();
        let runtime = Runtime::new_with_requests(
            &config,
            None,
            Some(requests.writer(ck_window::Notifier::new())),
        )
        .expect("settings runtime");
        let _harness = crate::testing::Harness::new(
            "settings.set_bindings({time_pause={'KeyP'}})",
            crate::testing::Extras {
                extensions: vec![runtime.extension()],
                ..Default::default()
            },
        );
        assert_eq!(
            runtime
                .bindings
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .action("time_pause")
                .unwrap()
                .bindings()[0]
                .key()
                .name(),
            "KeyP"
        );
        let queued = reader.take().bindings.expect("live mapper change queued");
        assert_eq!(
            queued.action("time_pause").unwrap().bindings()[0]
                .key()
                .name(),
            "KeyP"
        );
        assert!(
            settings_path.is_dir(),
            "the failed write leaves the blocking path alone"
        );
    }

    #[test]
    fn capture_call_disables_typed_input_and_writes_a_request_id() {
        let dir = crate::testing::Dir::new();
        let config_path = dir.0.join("config.toml");
        fs::write(&config_path, "[map]\ndirectory = '.'\n").expect("write config");
        let config = crate::config::load(&config_path).expect("load config");
        let requests = ck_window::Requests::new();
        let reader = requests.reader();
        let runtime = Runtime::new_with_requests(
            &config,
            None,
            Some(requests.writer(ck_window::Notifier::new())),
        )
        .expect("runtime settings");
        let harness = crate::testing::Harness::new(
            "settings.capture_key('map-left')",
            crate::testing::Extras {
                extensions: vec![runtime.extension()],
                ..Default::default()
            },
        );
        let change = reader.take();
        assert!(
            change.text_input.is_none(),
            "the loop, not the settings extension, disables native text input when it arms capture"
        );
        assert_eq!(
            change.capture,
            Some(ck_window::CaptureRequest::Arm("map-left".to_owned()))
        );
        drop(harness);
    }

    #[test]
    #[expect(
        clippy::too_many_lines,
        reason = "one integration case covers settings resize persistence, reload, reset and reopen"
    )]
    fn graphics_resize_persists_the_kept_pair_and_reset_removes_only_graphics_keys() {
        let rig = LiveRig::new(
            "[window]\nwidth = 1600\nheight = 900\n",
            Some(ck_window::ScreenSnapshot {
                backing: 1.0,
                screen_points: (1024, 768),
                visible_points: (1024, 768),
            }),
            false,
        );
        {
            let _first = rig.run(
                "window.open{title='settings test', width=1280, height=800, clear={0,0,0}, resizable=true}\nlocal width, height = settings.resize(1920, 1200)\nassert(width == 1024 and height == 768)\nlocal g = settings.graphics()\nassert(g.width == 1280 and g.height == 800 and g.list_look == 'cards')",
            );
        }
        let first = rig.requests.reader().take();
        let opened = first
            .open
            .expect("first start opens at the small screen size");
        assert_eq!(
            (opened.width, opened.height),
            (1280, 800),
            "window.open keeps its requested point size; settings.resize then asks for the screen-limited pair"
        );
        assert_eq!(first.resize, Some((1024, 768)));
        let written: toml::Value = toml::from_str(
            &fs::read_to_string(&rig.settings_path).expect("resize writes settings"),
        )
        .expect("settings TOML parses");
        assert_eq!(written["window"]["width"].as_integer(), Some(1280));
        assert_eq!(written["window"]["height"].as_integer(), Some(800));

        let before_bad_call = fs::read_to_string(&rig.settings_path).expect("settings file exists");
        {
            let _bad = rig.run(
                "local ok, message = pcall(function() settings.resize(1280.5, 800) end)\nassert(not ok and string.find(tostring(message), 'width', 1, true))",
            );
        }
        assert_eq!(
            fs::read_to_string(&rig.settings_path).unwrap(),
            before_bad_call
        );
        assert_eq!(rig.requests.reader().take().resize, None);

        let second = crate::config::load(&rig.config_path).expect("second start reads settings");
        assert!(second.settings_warnings.is_empty());
        assert_eq!((second.graphics.width, second.graphics.height), (1280, 800));
        let second_requests = ck_window::Requests::new();
        let second_notifier = ck_window::Notifier::new();
        let second_script = format!(
            "local width, height = window.open{{title='second start', unit='pixels', width={}, height={}, clear={{0,0,0}}, resizable=true}}\nassert(width == 1024 and height == 768)",
            second.graphics.width, second.graphics.height
        );
        {
            let _second_start = crate::testing::Harness::new(
                &second_script,
                crate::testing::Extras {
                    requests: Some(second_requests.clone()),
                    notifier: Some(Arc::clone(&second_notifier)),
                    screen: Some(Arc::clone(&rig.screen)),
                    ui_scale_limit_k: second.ui_scale_limit_k,
                    ..Default::default()
                },
            );
        }
        let second_open = second_requests
            .reader()
            .take()
            .open
            .expect("second start opens");
        assert_eq!((second_open.width, second_open.height), (1024, 768));

        {
            let _below_minimum = rig.run(
                "local width, height = settings.resize(900, 600)\nassert(width == 1024 and height == 768)",
            );
        }
        assert_eq!(rig.requests.reader().take().resize, Some((1024, 768)));
        let written: toml::Value = toml::from_str(
            &fs::read_to_string(&rig.settings_path).expect("low resize writes settings"),
        )
        .expect("settings TOML parses");
        assert_eq!(written["window"]["width"].as_integer(), Some(1280));
        assert_eq!(written["window"]["height"].as_integer(), Some(800));

        {
            let _reset = rig.run(
                "settings.reset('graphics')\nlocal g = settings.graphics()\nassert(g.width == 1600 and g.height == 900)",
            );
        }
        assert_eq!(rig.requests.reader().take().resize, Some((1024, 768)));
        let text =
            fs::read_to_string(&rig.settings_path).expect("reset writes preserved overrides");
        let written: toml::Value = toml::from_str(&text).expect("reset TOML parses");
        assert!(
            written.get("window").is_none(),
            "graphics reset removes resolution keys: {text}"
        );
        let third = crate::config::load(&rig.config_path).expect("third start reads reset file");
        assert!(third.settings_warnings.is_empty());
        assert_eq!((third.graphics.width, third.graphics.height), (1600, 900));
        let third_requests = ck_window::Requests::new();
        let third_notifier = ck_window::Notifier::new();
        let third_script = format!(
            "local width, height = window.open{{title='third start', unit='pixels', width={}, height={}, clear={{0,0,0}}, resizable=true}}\nassert(width == 1024 and height == 768)",
            third.graphics.width, third.graphics.height
        );
        {
            let _third_start = crate::testing::Harness::new(
                &third_script,
                crate::testing::Extras {
                    requests: Some(third_requests.clone()),
                    notifier: Some(Arc::clone(&third_notifier)),
                    screen: Some(Arc::clone(&rig.screen)),
                    ui_scale_limit_k: third.ui_scale_limit_k,
                    ..Default::default()
                },
            );
        }
        let third_open = third_requests
            .reader()
            .take()
            .open
            .expect("third start opens");
        assert_eq!((third_open.width, third_open.height), (1024, 768));
    }

    #[test]
    fn window_mode_is_checked_queued_persisted_and_reset_with_graphics_defaults() {
        let rig = LiveRig::new(
            "[window]\nwidth = 1600\nheight = 900\n",
            Some(ck_window::ScreenSnapshot {
                backing: 1.0,
                screen_points: (1920, 1200),
                visible_points: (1920, 1080),
            }),
            false,
        );
        {
            let _start = rig.run(
                "window.open{title='mode test', width=1280, height=800, clear={0,0,0}, resizable=true}\nlocal w, h = settings.resize(1600, 900)\nassert(w == 1600 and h == 900)\nsettings.set('window.mode', 'fullscreen')\nlocal g = settings.graphics()\nassert(g.mode == 'fullscreen' and g.width == 1600 and g.height == 900)",
            );
        }
        let first = rig.requests.reader().take();
        assert!(first.open.is_some());
        assert_eq!(first.resize, Some((1600, 900)));
        let layout = first.mode.expect("fullscreen request");
        assert_eq!(layout.mode, WindowMode::Fullscreen);
        assert_eq!(
            layout.picture,
            ck_window::ModeRect {
                x: 0,
                y: 60,
                width: 1920,
                height: 1080
            }
        );
        assert_eq!(layout.pixels, (1600, 900));
        assert_eq!(layout.resolution_kept, (1600, 900));
        let written: toml::Value =
            toml::from_str(&fs::read_to_string(&rig.settings_path).expect("mode persists"))
                .expect("settings TOML parses");
        assert_eq!(written["window"]["mode"].as_str(), Some("fullscreen"));

        {
            let _invalid = rig.run(
                "local ok, message = pcall(function() settings.set('window.mode', 'exclusive') end)\nassert(not ok and string.find(tostring(message), 'exclusive', 1, true))\nassert(settings.graphics().mode == 'fullscreen')",
            );
        }
        assert!(rig.requests.reader().take().mode.is_none());

        {
            let _borderless = rig.run("settings.set('window.mode', 'windowed_fullscreen')");
        }
        let borderless = rig.requests.reader().take();
        let layout = borderless.mode.expect("windowed fullscreen request");
        assert_eq!(layout.mode, WindowMode::WindowedFullscreen);
        assert_eq!(layout.outer_points, (1920, 1200));
        assert_eq!(layout.pixels, (1920, 1200));
        assert_eq!(layout.resolution_kept, (1600, 900));
        assert_eq!(borderless.resize, None, "a mode change does not resize");
        let written: toml::Value =
            toml::from_str(&fs::read_to_string(&rig.settings_path).expect("mode persists"))
                .expect("settings TOML parses");
        assert_eq!(written["window"]["width"].as_integer(), Some(1600));
        assert_eq!(written["window"]["height"].as_integer(), Some(900));
        assert_eq!(
            written["window"]["mode"].as_str(),
            Some("windowed_fullscreen")
        );

        {
            let _reset = rig
                .run("settings.reset('graphics')\nassert(settings.graphics().mode == 'windowed')");
        }
        let reset = rig.requests.reader().take();
        assert_eq!(reset.resize, Some((1600, 900)));
        assert_eq!(
            reset.mode.expect("default mode request").mode,
            WindowMode::Windowed
        );
        let reset_text = fs::read_to_string(&rig.settings_path).expect("reset persists");
        let reset_settings: toml::Value =
            toml::from_str(&reset_text).expect("settings TOML parses");
        assert!(reset_settings.get("window").is_none(), "{reset_text}");
        let second = crate::config::load(&rig.config_path).expect("restart uses config default");
        assert_eq!(second.graphics.mode, WindowMode::Windowed);
        assert!(second.settings_warnings.is_empty());
    }

    #[test]
    fn settings_resize_clamps_above_maximum_through_the_lua_call() {
        let rig = LiveRig::new(
            "",
            Some(ck_window::ScreenSnapshot {
                backing: 1.0,
                screen_points: (20_000, 12_000),
                visible_points: (20_000, 12_000),
            }),
            false,
        );
        {
            let _inside = rig.run(
                "window.open{title='settings test', width=1280, height=800, clear={0,0,0}, resizable=true}\nlocal width, height = settings.resize(1400, 850)\nassert(width == 1400 and height == 850)",
            );
        }
        assert_eq!(rig.requests.reader().take().resize, Some((1400, 850)));
        {
            let _above = rig.run(
                "local width, height = settings.resize(20000, 12000)\nassert(width == 16384 and height == 12000)",
            );
        }
        assert_eq!(rig.requests.reader().take().resize, Some((16_384, 12_000)));
        let written: toml::Value = toml::from_str(
            &fs::read_to_string(&rig.settings_path).expect("resize writes settings"),
        )
        .expect("settings TOML parses");
        assert_eq!(written["window"]["width"].as_integer(), Some(16_384));
        assert_eq!(written["window"]["height"].as_integer(), Some(12_000));
    }

    #[test]
    fn mode_round_trips_preserve_resolution_on_small_and_over_limit_screens() {
        for (screen_points, requested, expected_kept, expected_used) in [
            ((1024, 768), (1920, 1200), (1280, 800), (1024, 768)),
            (
                (20_000, 12_000),
                (20_000, 12_000),
                (16_384, 12_000),
                (16_384, 12_000),
            ),
        ] {
            let rig = LiveRig::new(
                "",
                Some(ck_window::ScreenSnapshot {
                    backing: 1.0,
                    screen_points,
                    visible_points: screen_points,
                }),
                false,
            );
            let start = format!(
                "window.open{{title='mode clamp', width=1280, height=800, clear={{0,0,0}}, resizable=true}}\nlocal w, h = settings.resize({}, {})\nassert(w == {} and h == {}){}",
                requested.0,
                requested.1,
                expected_used.0,
                expected_used.1,
                if screen_points == (1024, 768) {
                    "\nlocal low_w, low_h = settings.resize(900, 600)\nassert(low_w == 1024 and low_h == 768)"
                } else {
                    ""
                }
            );
            let _start = rig.run(&start);
            let changes = rig.requests.reader().take();
            assert_eq!(changes.resize, Some(expected_used));
            assert_eq!(
                changes.resize_pixels,
                Some(ck_window::PixelSize {
                    width: expected_kept.0,
                    height: expected_kept.1,
                })
            );
            let written: toml::Value = toml::from_str(
                &fs::read_to_string(&rig.settings_path).expect("resize persists the kept size"),
            )
            .expect("settings TOML parses");
            assert_eq!(
                written["window"]["width"].as_integer(),
                Some(i64::from(expected_kept.0))
            );
            assert_eq!(
                written["window"]["height"].as_integer(),
                Some(i64::from(expected_kept.1))
            );

            for (name, mode) in [
                ("windowed_fullscreen", WindowMode::WindowedFullscreen),
                ("windowed", WindowMode::Windowed),
                ("fullscreen", WindowMode::Fullscreen),
            ] {
                let script = format!(
                    "settings.set('window.mode', '{name}')\nlocal g = settings.graphics()\nassert(g.width == {} and g.height == {} and g.mode == '{name}')",
                    expected_kept.0, expected_kept.1
                );
                let _mode = rig.run(&script);
                let changes = rig.requests.reader().take();
                let layout = changes.mode.expect("mode change is queued");
                assert_eq!(layout.mode, mode);
                assert_eq!(layout.resolution_kept, expected_kept);
                assert_eq!(layout.pixels, expected_used);
                if mode == WindowMode::WindowedFullscreen {
                    assert_eq!(layout.outer_points, screen_points);
                }
                assert_eq!(changes.resize, None, "changing a mode never resizes");
                let written: toml::Value =
                    toml::from_str(&fs::read_to_string(&rig.settings_path).expect("mode persists"))
                        .expect("settings TOML parses");
                assert_eq!(
                    written["window"]["width"].as_integer(),
                    Some(i64::from(expected_kept.0))
                );
                assert_eq!(
                    written["window"]["height"].as_integer(),
                    Some(i64::from(expected_kept.1))
                );
            }
            let second = crate::config::load(&rig.config_path).expect("second start");
            assert!(second.settings_warnings.is_empty());
            assert_eq!(second.graphics.mode, WindowMode::Fullscreen);
            assert_eq!(
                (second.graphics.width, second.graphics.height),
                expected_kept
            );
            assert_eq!(
                WindowMode::Fullscreen
                    .layout(screen_points, screen_points, expected_kept)
                    .pixels,
                expected_used
            );
        }
    }

    #[test]
    fn fullscreen_resize_uses_the_screen_pixels_while_windowed_uses_visible_pixels() {
        for (mode_setting, mode, expected) in [
            ("", WindowMode::Windowed, (1920, 1080)),
            (
                "settings.set('window.mode', 'fullscreen')\n",
                WindowMode::Fullscreen,
                (1920, 1200),
            ),
        ] {
            let rig = LiveRig::new(
                "",
                Some(ck_window::ScreenSnapshot {
                    backing: 1.0,
                    screen_points: (1920, 1200),
                    visible_points: (1920, 1080),
                }),
                false,
            );
            let _run = rig.run(&format!(
                "window.open{{title='mode-aware resize', width=1280, height=800, clear={{0,0,0}}, resizable=true}}\n{mode_setting}local width, height = settings.resize(1920, 1200)\nassert(width == {} and height == {})\nlocal g = settings.graphics()\nassert(g.width == {} and g.height == {})",
                expected.0, expected.1, expected.0, expected.1
            ));

            let changes = rig.requests.reader().take();
            assert_eq!(changes.resize, Some(expected), "{mode:?}");
            assert_eq!(
                changes.resize_pixels,
                Some(ck_window::PixelSize {
                    width: expected.0,
                    height: expected.1,
                }),
                "{mode:?}"
            );
            if mode == WindowMode::Fullscreen {
                assert_eq!(changes.mode.expect("fullscreen mode request").mode, mode);
            }
            let written: toml::Value =
                toml::from_str(&fs::read_to_string(&rig.settings_path).expect("resize persists"))
                    .expect("settings TOML parses");
            assert_eq!(
                written["window"]["width"].as_integer(),
                Some(i64::from(expected.0))
            );
            assert_eq!(
                written["window"]["height"].as_integer(),
                Some(i64::from(expected.1))
            );
        }
    }

    #[test]
    fn headless_settings_resize_is_kept_and_counted_without_a_backend() {
        let rig = LiveRig::new("", None, true);
        {
            let _headless = rig.run(
                "window.open{title='settings test', width=1280, height=800, clear={0,0,0}, resizable=true}\nlocal width, height = settings.resize(20000, 1200)\nassert(width == 16384 and height == 1200)",
            );
        }
        let changes = rig.requests.reader().take();
        assert!(changes.open.is_some());
        assert_eq!(changes.resize, Some((16_384, 1_200)));
        assert_eq!(
            rig.headless.as_ref().and_then(|notes| notes.final_count()),
            Some("1 further window request(s) ignored: headless run".to_owned())
        );
        let second = crate::config::load(&rig.config_path).expect("second headless start");
        assert!(second.settings_warnings.is_empty());
        assert_eq!(
            (second.graphics.width, second.graphics.height),
            (16_384, 1_200)
        );
    }

    #[test]
    fn settings_scale_set_and_graphics_reset_update_the_live_bridge() {
        for (config_text, wanted) in [("[ui]\nscale = 2.0\n", [4, 3, 4]), ("", [4, 3, 4])] {
            let rig = LiveRig::new(
                config_text,
                Some(ck_window::ScreenSnapshot {
                    backing: 2.0,
                    screen_points: (1280, 800),
                    visible_points: (1280, 800),
                }),
                false,
            );
            let _sink = rig.attach_scale_bridge((2560, 1600));
            let control_before = format!("{:?}", rig.update_control);
            let observed: Arc<Mutex<Vec<Option<u32>>>> = Arc::default();
            let observe: HostFunction = {
                let observed = Arc::clone(&observed);
                let bridge = Arc::clone(&rig.bridge);
                Arc::new(move |_| {
                    observed
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .push(bridge.ui_scale(ck_window::PixelSize {
                            width: 2560,
                            height: 1600,
                        }));
                    Ok(Vec::new())
                })
            };
            {
                let _harness = crate::testing::Harness::new(
                    "window.open{title='scale settings', width=640, height=400, clear={0,0,0}, resizable=true}\nwindow.observe()\nsettings.set('ui.scale', 1.5)\nwindow.observe()\nsettings.reset('graphics')\nwindow.observe()",
                    crate::testing::Extras {
                        functions: vec![("observe", observe)],
                        extensions: vec![rig.runtime.extension()],
                        requests: Some(rig.requests.clone()),
                        notifier: Some(Arc::clone(&rig.notifier)),
                        bridge: Some(Arc::clone(&rig.bridge)),
                        screen: Some(Arc::clone(&rig.screen)),
                        ui_scale_limit_k: rig.config.ui_scale_limit_k,
                        ..Default::default()
                    },
                );
            }
            assert_eq!(*observed.lock().unwrap(), wanted.map(Some));
            assert_ne!(format!("{:?}", rig.update_control), control_before);
        }
    }

    #[test]
    fn settings_set_to_an_unreachable_scale_keeps_the_visible_layout() {
        let rig = LiveRig::new(
            "",
            Some(ck_window::ScreenSnapshot {
                backing: 1.0,
                screen_points: (1280, 800),
                visible_points: (1280, 800),
            }),
            false,
        );
        let sink = rig.attach_scale_bridge((1280, 800));
        let generation = rig.bridge.metrics_generation();
        {
            let _harness = rig.run_with_bridge(
                "window.open{title='small settings scale', width=1280, height=800, clear={0,0,0}, resizable=true}\nrender.set_hit('probe', {{x=0,y=0,width=20,height=20}})\nsettings.set('ui.scale', 2)",
            );
        }
        assert_eq!(rig.bridge.metrics_generation(), generation);
        assert!(rig.bridge.hit_regions().is_some());
        assert_eq!(
            *sink.0.lock().unwrap(),
            2,
            "only attach and hit layout publish"
        );
        assert_eq!(
            rig.bridge.ui_scale(ck_window::PixelSize {
                width: 1280,
                height: 800
            }),
            Some(2)
        );
    }

    #[test]
    fn vsync_is_set_persisted_validated_and_reset_with_the_graphics_tab() {
        let rig = LiveRig::with_saved_settings(
            "[frame]\nvsync = true\nfps_limit = 120\n",
            Some("[frame]\nvsync = false\n"),
            Some(ck_window::ScreenSnapshot {
                backing: 1.0,
                screen_points: (2560, 1600),
                visible_points: (2560, 1600),
            }),
            false,
        );
        assert!(
            !rig.relay.vsync(),
            "the live runtime primes its relay from the effective configured setting"
        );
        {
            let _harness = rig.run(
                "window.open{title='vsync', width=1280, height=800, clear={0,0,0}, resizable=true}\nassert(settings.graphics().vsync == false)\nsettings.set('frame.vsync', true)\nsettings.set('frame.fps_limit', 60)\nassert(settings.graphics().vsync == true)",
            );
        }
        assert!(rig.relay.vsync(), "a valid set reaches the presenter relay");
        let read = || -> toml::Value {
            toml::from_str(&fs::read_to_string(&rig.settings_path).expect("settings file"))
                .expect("settings TOML parses")
        };
        assert_eq!(read()["frame"]["vsync"].as_bool(), Some(true));
        assert_eq!(read()["frame"]["fps_limit"].as_integer(), Some(60));
        let reloaded = crate::config::load(&rig.config_path).expect("reload persisted settings");
        assert!(reloaded.graphics.vsync, "the saved value loads back");
        assert_eq!(reloaded.graphics.fps_limit, Some(60));
        let text = fs::read_to_string(&rig.settings_path).expect("settings file");
        assert_eq!(text.matches("[frame]").count(), 1);
        let before = fs::read_to_string(&rig.settings_path).expect("settings file");
        {
            let _harness = rig.run(
                "for _, bad in ipairs({'off', 0, 1}) do local ok, message = pcall(function() settings.set('frame.vsync', bad) end); assert(not ok and string.find(tostring(message), 'frame.vsync', 1, true)) end",
            );
        }
        assert!(
            rig.relay.vsync(),
            "refused values do not change relay state"
        );
        assert_eq!(fs::read_to_string(&rig.settings_path).unwrap(), before);
        let reset = LiveRig::with_saved_settings(
            "[frame]\nvsync = true\nfps_limit = 120\n",
            Some("[frame]\nvsync = false\n"),
            Some(ck_window::ScreenSnapshot {
                backing: 1.0,
                screen_points: (2560, 1600),
                visible_points: (2560, 1600),
            }),
            false,
        );
        {
            let _harness = reset.run(
                "window.open{title='vsync reset', width=1280, height=800, clear={0,0,0}, resizable=true}\nsettings.set('frame.vsync', false)\nsettings.set('frame.fps_limit', 60)\nsettings.reset('graphics')\nassert(settings.graphics().vsync == true)",
            );
        }
        assert!(
            reset.relay.vsync(),
            "graphics reset reapplies the configured value"
        );
        let written = fs::read_to_string(&reset.settings_path).expect("settings file");
        assert!(
            !written.contains("[frame]"),
            "reset removes both frame overrides"
        );
    }

    #[test]
    fn the_frame_rate_limit_is_set_kept_reset_and_given_to_the_presenter_at_once() {
        // Limits of 30 and 60 only, and nothing is drawn: the relay stands for the render thread.
        let rig = LiveRig::new(
            "[frame]\nfps_limit = 120\n",
            Some(ck_window::ScreenSnapshot {
                backing: 1.0,
                screen_points: (2560, 1600),
                visible_points: (2560, 1600),
            }),
            false,
        );
        let read = || -> toml::Value {
            toml::from_str(&fs::read_to_string(&rig.settings_path).expect("settings file"))
                .expect("settings TOML parses")
        };
        assert_eq!(
            rig.relay.frame_limit(),
            Some(120),
            "the configured limit is in force first"
        );
        {
            let _harness = rig.run(
                "window.open{title='frame rate', width=1280, height=800, clear={0,0,0}, resizable=true}\nassert(settings.graphics().fps_limit == 120)\nsettings.set('frame.fps_limit', 30)\nassert(settings.graphics().fps_limit == 30)",
            );
        }
        assert_eq!(rig.relay.frame_limit(), Some(30), "a set acts at once");
        assert_eq!(read()["frame"]["fps_limit"].as_integer(), Some(30));
        {
            let _harness = rig.run("settings.set('frame.fps_limit', 60)");
        }
        assert_eq!(rig.relay.frame_limit(), Some(60));
        assert_eq!(read()["frame"]["fps_limit"].as_integer(), Some(60));
        {
            let _harness = rig.run(
                "settings.set('frame.fps_limit', 'none')\nassert(settings.graphics().fps_limit == nil)",
            );
        }
        assert_eq!(rig.relay.frame_limit(), None);
        assert_eq!(
            read()["frame"]["fps_limit"].as_str(),
            Some("none"),
            "a kept none is written, since the configuration says 120"
        );
        let before = fs::read_to_string(&rig.settings_path).expect("settings file");
        {
            let _harness = rig.run(
                "for _, bad in ipairs({29, 241, 30.5, 'fast', true, 0}) do\n  local ok, message = pcall(function() settings.set('frame.fps_limit', bad) end)\n  assert(not ok and string.find(tostring(message), 'frame.fps_limit', 1, true), tostring(bad))\nend",
            );
        }
        assert_eq!(
            rig.relay.frame_limit(),
            None,
            "a refused value changes nothing"
        );
        assert_eq!(fs::read_to_string(&rig.settings_path).unwrap(), before);
        // The graphics reset (it needs its own run: a run opens its window once).
        let reset = LiveRig::new(
            "[frame]\nfps_limit = 120\n",
            Some(ck_window::ScreenSnapshot {
                backing: 1.0,
                screen_points: (2560, 1600),
                visible_points: (2560, 1600),
            }),
            false,
        );
        {
            let _harness = reset.run(
                "window.open{title='frame rate', width=1280, height=800, clear={0,0,0}, resizable=true}\nsettings.set('frame.fps_limit', 60)\nassert(settings.graphics().fps_limit == 60)\nsettings.reset('graphics')\nassert(settings.graphics().fps_limit == 120)",
            );
        }
        assert_eq!(
            reset.relay.frame_limit(),
            Some(120),
            "the graphics reset puts the configured limit back"
        );
        let written: toml::Value =
            toml::from_str(&fs::read_to_string(&reset.settings_path).expect("settings file"))
                .expect("settings TOML parses");
        assert!(
            written.get("frame").is_none(),
            "and takes the key out of the settings file"
        );
    }

    #[test]
    fn graphics_reset_without_a_resizable_open_keeps_all_overrides() {
        let rig = LiveRig::new("[ui]\nscale = 2.0\n", None, false);
        {
            let _harness = rig.run(
                "settings.set('ui.scale', 1.5)\nlocal before = settings.graphics()\nlocal ok, message = pcall(function() settings.reset('graphics') end)\nassert(not ok and string.find(tostring(message), 'window.resize', 1, true))\nlocal after = settings.graphics()\nassert(before.scale == 1.5 and after.scale == 1.5)",
            );
        }
        let text = fs::read_to_string(&rig.settings_path).expect("the scale override was written");
        let written: toml::Value = toml::from_str(&text).expect("settings TOML parses");
        assert_eq!(written["ui"]["scale"].as_float(), Some(1.5));
        assert_eq!(rig.requests.reader().take().resize, None);
    }
}
