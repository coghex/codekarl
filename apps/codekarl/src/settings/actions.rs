//! Settings mutation, binding replacement, graphics/resize handlers, and persistence for [`Runtime`].

use std::sync::PoisonError;

use ck_log::Level;
use ck_lua::ConfigValue;
use ck_window::Bindings;

use crate::config::{DebugSettings, MapSettings, SettingsOverrides};
use crate::lifecycle::emit;
use crate::map_app;

use super::Runtime;
use super::codec::{expect_no_arguments, settings_text};

impl Runtime {
    #[expect(
        clippy::too_many_lines,
        reason = "validate, persist and publish a binding replacement as one operation"
    )]
    pub(super) fn set_bindings(
        &self,
        args: &[Option<ConfigValue>],
    ) -> Result<Vec<ConfigValue>, String> {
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

    pub(super) fn capture_key(
        &self,
        args: &[Option<ConfigValue>],
    ) -> Result<Vec<ConfigValue>, String> {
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

    pub(super) fn cancel_capture(
        &self,
        args: &[Option<ConfigValue>],
    ) -> Result<Vec<ConfigValue>, String> {
        expect_no_arguments("settings.cancel_capture", args)?;
        let requests = self
            .requests
            .as_ref()
            .ok_or("settings.cancel_capture: input requests are unavailable")?;
        requests.cancel_key_capture();
        Ok(Vec::new())
    }

    pub(super) fn reset(&self, args: &[Option<ConfigValue>]) -> Result<Vec<ConfigValue>, String> {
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

    pub(super) fn apply_map(&self, settings: MapSettings) {
        if let Some(map) = &self.map {
            map_app::lock(map).set_controls(
                settings.pan_pixels_per_frame,
                settings.zoom_steps_per_second,
                settings.scroll_points_per_step,
            );
        }
    }

    pub(super) fn apply_scale(&self, limit: Option<u32>) {
        if let Some(bridge) = &self.bridge {
            bridge.set_ui_scale_limit(limit);
        }
        if let Some(updates) = &self.updates {
            updates.wake();
        }
    }

    /// Gives the frame-rate limit to the presenter's thread, at once and from its next frame.
    pub(super) fn apply_fps_limit(&self, limit: Option<u32>) {
        if let Some(relay) = &self.relay {
            relay.set_frame_limit(limit);
        }
    }

    /// Gives the display-sync setting to the native presenter through the render-thread relay.
    pub(super) fn apply_vsync(&self, enabled: bool) {
        if let Some(relay) = &self.relay {
            relay.set_vsync(enabled);
        }
    }

    pub(super) fn apply_debug(&self, settings: DebugSettings) {
        if let Some(requests) = &self.requests {
            requests.set_draw_every_refresh(settings.level > 0 && settings.rate == "frames");
        }
    }

    pub(super) fn graphics(
        &self,
        args: &[Option<ConfigValue>],
    ) -> Result<Vec<ConfigValue>, String> {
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

    pub(super) fn resize(&self, args: &[Option<ConfigValue>]) -> Result<Vec<ConfigValue>, String> {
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

    pub(super) fn persist(&self, overrides: &SettingsOverrides) {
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
