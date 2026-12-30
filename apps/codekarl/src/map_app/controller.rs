use std::sync::Arc;
use std::time::Duration;

use ck_map::{
    Camera, FixedPoint, LoadedMap, Location, LocationKinds, PreparedLocations, PreparedMarkers,
    RiverNetworkView, STEP_SIZE, ViewSize,
};
use ck_render_2d::{MapCamera, MapInput, MapPublication, SceneBridge};
use ck_window::{InputTick, PointerEvent, PointerPosition, ScrollUnit, WindowDesc};

use super::{
    Drag, GO_TO_STEP, Hover, LocationNames, MAP_INPUT_GENERATION, MapController, MapControls,
    PAN_DOWN, PAN_LEFT, PAN_RIGHT, PAN_UP, RiverViewSelector, RoutedMapEvent, Selection, ZOOM_IN,
    ZOOM_OUT, action, change_step, drag_delta, flatten, held, hover_at, initial_camera,
    map_pointer_in_view, rules, zoom_at,
};

impl<R: RiverViewSelector> MapController<R> {
    pub(crate) fn set_ui_units(&mut self, units: Option<ck_render_2d::ui_scale::UnitMap>) {
        self.ui_units = units;
    }

    /// Projects a frozen fixed-point map coordinate into the UI's units.
    pub(crate) fn project_ui(&self, point: [i64; 2]) -> Option<[f64; 2]> {
        let camera = self.camera?;
        let top = camera.top_left();
        let size = i64::from(STEP_SIZE[usize::from(camera.step)]);
        let x = (point[0].div_euclid(size) - i64::from(top.x)) * 4;
        let y = (point[1].div_euclid(size) - i64::from(top.y)) * 4;
        Some(match self.ui_units {
            Some(units) => [
                f64::from(units.x_fixed(x)) / 256.0,
                f64::from(units.y_fixed(y)) / 256.0,
            ],
            None => [
                f64::from(i32::try_from(x).ok()?),
                f64::from(i32::try_from(y).ok()?),
            ],
        })
    }

    /// Republish the current camera as soon as the ordered layer state changes.
    pub(crate) fn set_layers(&mut self, layers: ck_sim::MapLayers) -> Result<(), String> {
        if self.layers != layers {
            self.layers = layers;
            if let Some(camera) = self.camera {
                self.publish_for_generation(camera, self.bridge.metrics_generation())?;
            }
        }
        Ok(())
    }

    /// Gives the controller the shared choice of place names: a hover or a selection afterwards carries the name that choice shows.
    pub(crate) fn set_place_names(&mut self, names: crate::place_names::PlaceNameSetting) {
        self.location_names.setting = names;
    }

    /// Changes all three input rates together; the next tick observes the new values.
    pub(crate) fn set_controls(
        &mut self,
        pan_pixels_per_frame: u32,
        zoom_steps_per_second: u32,
        scroll_points_per_step: u32,
    ) {
        self.pan_pixels_per_frame =
            i32::try_from(pan_pixels_per_frame).expect("validated map pan range fits i32");
        self.zoom_steps_per_second = zoom_steps_per_second;
        self.scroll_points_per_step = scroll_points_per_step;
    }

    #[cfg(test)]
    pub(super) fn with_rivers(
        loaded: &LoadedMap,
        bridge: Arc<SceneBridge>,
        pan_pixels_per_frame: u32,
        zoom_steps_per_second: u32,
        scroll_points_per_step: u32,
        rivers: R,
    ) -> Result<Self, String> {
        Self::with_scenario_parts(
            loaded,
            bridge,
            MapControls {
                pan_pixels_per_frame,
                zoom_steps_per_second,
                scroll_points_per_step,
            },
            rivers,
            Vec::new(),
            LocationKinds::default(),
            &[],
        )
    }

    /// `owners` is the scenario's catchment owner of every crop cell (a place's index in `locations`, or none), empty for a map with
    /// no places: the owner grid the map modes read goes to the lane with the map.
    pub(super) fn with_scenario_parts(
        loaded: &LoadedMap,
        bridge: Arc<SceneBridge>,
        controls: MapControls,
        rivers: R,
        locations: Vec<Location>,
        kinds: LocationKinds,
        owners: &[Option<usize>],
    ) -> Result<Self, String> {
        let crop = loaded.data.crop;
        let locations_count = locations.len();
        let mut overlay_palette = kinds.overlay_palette();
        let location_palette_len = overlay_palette.len();
        if loaded.river_network.is_some() {
            overlay_palette.push(loaded.data.lake);
            overlay_palette.extend(loaded.data.terrains.iter().map(|terrain| terrain.solid));
        }
        let markers = PreparedMarkers::new(locations.clone(), kinds.clone());
        let location_names = LocationNames::new(
            locations
                .iter()
                .map(|location| {
                    (
                        location.id.clone(),
                        location.name.clone(),
                        location.name_en.clone(),
                    )
                })
                .collect(),
        );
        let location_details = locations
            .iter()
            .map(|location| {
                (
                    kinds.kinds[location.kind_index].id.clone(),
                    location.size,
                    location.abandoned,
                )
            })
            .collect();
        let location_cache = PreparedLocations::new(locations, kinds.clone(), crop);
        let rules = rules(loaded, &overlay_palette);
        let input = MapInput::new(
            MAP_INPUT_GENERATION,
            [crop.origin.x, crop.origin.y],
            [crop.width, crop.height],
            flatten(&loaded.grid_a.pixels),
            flatten(&loaded.grid_b.pixels),
            rules,
        )
        .map_err(|error| format!("map lane refused the loaded map: {error}"))?;
        let places = locations_count;
        let input = if owners.is_empty() {
            input
        } else {
            let owners = owners
                .iter()
                .map(|owner| {
                    owner.map_or(Ok(ck_render_2d::MODE_UNOWNED), |index| {
                        u16::try_from(index)
                            .map_err(|_| format!("place index {index} does not fit the owner grid"))
                    })
                })
                .collect::<Result<Vec<u16>, String>>()?;
            input
                .with_owners(owners, places)
                .map_err(|error| format!("map lane refused the owner grid: {error}"))?
        };
        let input = Arc::new(input);
        match bridge.publish_map(Arc::clone(&input)) {
            MapPublication::Published => {}
            outcome => return Err(format!("map lane refused the loaded map: {outcome:?}")),
        }
        Ok(Self {
            bridge,
            crop,
            rivers,
            locations: location_cache,
            markers,
            location_names,
            location_details,
            selection: None,
            empty_clicks: Vec::new(),
            pointer_position: None,
            hover: None,
            overlay_palette,
            location_palette_len,
            location_kinds: kinds,
            pan_pixels_per_frame: i32::try_from(controls.pan_pixels_per_frame)
                .map_err(|_| "map pan_pixels_per_frame does not fit i32".to_owned())?,
            zoom_steps_per_second: controls.zoom_steps_per_second,
            scroll_points_per_step: controls.scroll_points_per_step,
            drag: None,
            scroll_remainder: [0; 2],
            scroll_direction: [0; 2],
            camera: None,
            manual_generation: 0,
            ui_units: None,
            layers: ck_sim::MapLayers::default(),
            published_generation: 0,
            zoom_in_elapsed: Duration::ZERO,
            zoom_out_elapsed: Duration::ZERO,
        })
    }

    /// Set up the initial view from the exact window description before the request reaches the backend.
    pub(crate) fn open(&mut self, desc: &WindowDesc) -> Result<(), String> {
        let view = ViewSize::from_points(desc.width, desc.height);
        let camera = initial_camera(self.crop, view)?;
        let generation = self.bridge.metrics_generation().saturating_add(1);
        let snapshot = self.snapshot(camera, generation)?;
        self.camera = Some(camera);
        self.published_generation = generation;
        #[cfg(feature = "test-support")]
        Self::observe_test_camera(camera)?;
        match self.bridge.stage_initial_camera(Arc::new(snapshot)) {
            MapPublication::Published => Ok(()),
            outcome => Err(format!("map lane refused the initial camera: {outcome:?}")),
        }
    }

    /// Apply one paced input snapshot, publishing only when the camera or metrics changed.
    #[cfg(test)]
    pub(crate) fn update(&mut self, update: &InputTick) -> Result<bool, String> {
        let events = update
            .input
            .pointer_events
            .iter()
            .copied()
            .map(RoutedMapEvent::Pointer)
            .collect::<Vec<_>>();
        self.update_routed(
            update,
            &events,
            update.input.pointer_position,
            update.input.reset,
            update.input.pointer_overflow,
        )
    }

    /// Applies the map's ordered share of a tick. `EndDrag` is an ownership boundary and is replayed
    /// at its event position, before any later retained pointer event.
    #[expect(
        clippy::too_many_lines,
        reason = "routed pointer replay, keyboard control, and one publication form one ordered update"
    )]
    pub(crate) fn update_routed(
        &mut self,
        update: &InputTick,
        events: &[RoutedMapEvent],
        hover_position: Option<PointerPosition>,
        suppress_hover: bool,
        raw_overflow: bool,
    ) -> Result<bool, String> {
        self.empty_clicks.clear();
        let Some(mut camera) = self.camera else {
            return Ok(false);
        };
        #[cfg(feature = "test-support")]
        let camera_before_input = camera;
        let view = if update.metrics.points.0 == 0 || update.metrics.points.1 == 0 {
            camera.view
        } else {
            ViewSize::from_points(update.metrics.points.0, update.metrics.points.1)
        };
        let mut changed = false;
        let mut manual = false;
        if camera.view != view {
            camera.resize(view);
            changed = true;
        }

        // Pointer gestures are replayed before keyboard state, preserving the input contract.
        if raw_overflow && let Some(drag) = &mut self.drag {
            drag.eligible = false;
        }
        for routed in events {
            let RoutedMapEvent::Pointer(event) = routed else {
                self.end_drag();
                continue;
            };
            #[cfg(feature = "test-support")]
            Self::observe_test_pointer(*event)?;
            match *event {
                PointerEvent::Down(position) => {
                    self.drag = map_pointer_in_view(position, update.mode, update.metrics.points)
                        .then_some(Drag {
                            anchor: position,
                            applied: (0, 0),
                            dragged: false,
                            eligible: !raw_overflow,
                        });
                }
                PointerEvent::ButtonDown { .. } | PointerEvent::ButtonUp { .. } => {}
                PointerEvent::Move(position) | PointerEvent::Up(position) => {
                    let mut empty_click = false;
                    let inside = map_pointer_in_view(position, update.mode, update.metrics.points);
                    if !inside && self.drag.is_none() {
                        if matches!(*event, PointerEvent::Up(_)) {
                            self.empty_clicks.push(false);
                        }
                        continue;
                    }
                    if let Some(drag) = &mut self.drag {
                        let total = drag_delta(drag.anchor, position);
                        drag.dragged |= total != (0, 0);
                        let delta = (total.0 - drag.applied.0, total.1 - drag.applied.1);
                        if delta != (0, 0) {
                            manual = true;
                            let before = camera;
                            camera.pan(delta.0, delta.1, self.crop);
                            changed |= camera != before;
                        }
                        drag.applied = total;
                        if matches!(*event, PointerEvent::Up(_)) {
                            let click = drag.eligible && !drag.dragged;
                            if click && inside {
                                if let Some(selected) = self.selected_at(
                                    camera,
                                    position,
                                    update.mode,
                                    update.metrics.points,
                                ) {
                                    self.selection = Some(selected);
                                } else {
                                    empty_click = true;
                                }
                            }
                        }
                    }
                    if matches!(*event, PointerEvent::Up(_)) {
                        self.empty_clicks.push(empty_click);
                        self.drag = None;
                    }
                }
                PointerEvent::Scroll {
                    position,
                    amount,
                    unit,
                } => {
                    if !map_pointer_in_view(position, update.mode, update.metrics.points) {
                        continue;
                    }
                    manual |= amount != 0;
                    let index = usize::from(unit == ScrollUnit::Points);
                    let direction = amount.signum() as i8;
                    if direction != 0
                        && self.scroll_direction[index] != 0
                        && direction != self.scroll_direction[index]
                    {
                        self.scroll_remainder[index] = 0;
                    }
                    if direction != 0 {
                        self.scroll_direction[index] = direction;
                    }
                    let threshold = match unit {
                        ScrollUnit::Lines => 256_i32,
                        ScrollUnit::Points => {
                            i32::try_from(self.scroll_points_per_step.saturating_mul(256))
                                .unwrap_or(i32::MAX)
                        }
                    };
                    let total = self.scroll_remainder[index].saturating_add(amount);
                    let steps = total / threshold;
                    self.scroll_remainder[index] = total % threshold;
                    for _ in 0..steps.unsigned_abs().min(75) {
                        changed |= zoom_at(&mut camera, steps.signum() as i16, position, self.crop);
                    }
                }
            }
        }
        if update.input.pointer_overflow {
            if let (Some(drag), Some(position)) = (&mut self.drag, update.input.pointer_position) {
                let total = drag_delta(drag.anchor, position);
                let delta = (total.0 - drag.applied.0, total.1 - drag.applied.1);
                if delta != (0, 0) {
                    manual = true;
                    camera.pan(delta.0, delta.1, self.crop);
                    changed = true;
                }
                drag.applied = total;
            }
            if !update.input.pointer_held {
                self.drag = None;
            }
        }

        let actions = &update.input.actions;
        let left = held(actions, PAN_LEFT);
        let right = held(actions, PAN_RIGHT);
        let up = held(actions, PAN_UP);
        let down = held(actions, PAN_DOWN);
        let dx = i32::from(right) - i32::from(left);
        let dy = i32::from(down) - i32::from(up);
        if dx != 0 || dy != 0 {
            manual = true;
            let before = camera;
            camera.pan(
                dx * self.pan_pixels_per_frame,
                dy * self.pan_pixels_per_frame,
                self.crop,
            );
            changed |= before != camera;
        }

        let zoom_in = action(actions, ZOOM_IN);
        let zoom_out = action(actions, ZOOM_OUT);
        let direction = match (
            zoom_in.is_some_and(|item| item.held),
            zoom_out.is_some_and(|item| item.held),
        ) {
            (true, false) => Some((1_i16, zoom_in.expect("held action exists"))),
            (false, true) => Some((-1_i16, zoom_out.expect("held action exists"))),
            _ => None,
        };
        if let Some((direction, state)) = direction {
            manual = true;
            let elapsed = if direction > 0 {
                &mut self.zoom_in_elapsed
            } else {
                &mut self.zoom_out_elapsed
            };
            if state.pressed {
                changed |= change_step(&mut camera, direction);
                *elapsed = Duration::ZERO;
            } else {
                *elapsed = elapsed.saturating_add(update.dt);
                let interval = Duration::from_secs_f64(1.0 / f64::from(self.zoom_steps_per_second));
                while *elapsed >= interval {
                    *elapsed -= interval;
                    changed |= change_step(&mut camera, direction);
                }
            }
        } else {
            self.zoom_in_elapsed = Duration::ZERO;
            self.zoom_out_elapsed = Duration::ZERO;
        }

        if manual {
            self.manual_generation = self.manual_generation.wrapping_add(1);
        }
        self.pointer_position = update.input.pointer_position;
        self.hover = if update.input.reset || update.input.pointer_held || suppress_hover {
            None
        } else {
            hover_position
                .filter(|position| {
                    map_pointer_in_view(*position, update.mode, update.metrics.points)
                })
                .and_then(|position| {
                    hover_at(&mut self.markers, &self.location_names, camera, position)
                })
        };

        // The bridge's metrics are a newer generation than the camera's last publication: the camera is published again for it, even
        // when nothing about the view changed.
        let generation = self.bridge.metrics_generation();
        if changed || generation > self.published_generation {
            #[cfg(feature = "test-support")]
            if camera != camera_before_input {
                Self::observe_test_camera(camera)?;
            }
            self.camera = Some(camera);
            self.publish_for_generation(camera, generation)?;
            return Ok(true);
        }
        Ok(false)
    }

    /// Moves the camera so that `point` is the centre of the view, in one step (no animation), and publishes it. The centre is clamped
    /// to the crop as panning is. With `zoom` the step becomes [`GO_TO_STEP`] unless the camera is already closer than that (going to a
    /// thing never zooms out); without it the step is kept. A map that is not open is an error and nothing changes.
    pub(crate) fn go_to(&mut self, point: FixedPoint, zoom: bool) -> Result<(), String> {
        let current = self
            .camera
            .ok_or_else(|| "the map is not open".to_owned())?;
        let step = if zoom {
            current.step.max(GO_TO_STEP)
        } else {
            current.step
        };
        let camera = Camera::new(step, point, current.view, self.crop)
            .ok_or_else(|| "map camera refused the go-to".to_owned())?;
        #[cfg(feature = "test-support")]
        if camera != current {
            Self::observe_test_camera(camera)?;
        }
        self.camera = Some(camera);
        self.publish_for_generation(camera, self.bridge.metrics_generation())
    }

    pub(crate) fn manual_generation(&self) -> u64 {
        self.manual_generation
    }

    /// Ends a map-owned gesture without applying any movement to the next pointer position.
    pub(crate) fn end_drag(&mut self) {
        self.drag = None;
    }

    #[cfg(feature = "test-support")]
    fn observe_test_camera(camera: Camera) -> Result<(), String> {
        Self::append_test_observation(&format!(
            "camera {} {} {}",
            camera.step, camera.center.x, camera.center.y
        ))
    }

    #[cfg(feature = "test-support")]
    fn observe_test_pointer(event: PointerEvent) -> Result<(), String> {
        let kind = match event {
            PointerEvent::Down(_) => "down",
            PointerEvent::Move(_) => "move",
            PointerEvent::Up(_) => "up",
            PointerEvent::ButtonDown {
                button: ck_window::PointerButton::Middle,
                ..
            } => "button-down-middle",
            PointerEvent::ButtonDown {
                button: ck_window::PointerButton::Right,
                ..
            } => "button-down-right",
            PointerEvent::ButtonUp {
                button: ck_window::PointerButton::Middle,
                ..
            } => "button-up-middle",
            PointerEvent::ButtonUp {
                button: ck_window::PointerButton::Right,
                ..
            } => "button-up-right",
            PointerEvent::Scroll {
                unit: ScrollUnit::Lines,
                ..
            } => "scroll-lines",
            PointerEvent::Scroll {
                unit: ScrollUnit::Points,
                ..
            } => "scroll-points",
        };
        Self::append_test_observation(&format!("pointer {kind}"))
    }

    #[cfg(feature = "test-support")]
    fn append_test_observation(line: &str) -> Result<(), String> {
        use std::io::Write as _;

        let Some(path) = std::env::var_os("CK_MAP_TEST_CAMERA_OBSERVATION") else {
            return Ok(());
        };
        let mut file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .map_err(|error| format!("cannot open map test observation: {error}"))?;
        writeln!(file, "{line}")
            .map_err(|error| format!("cannot write map test observation: {error}"))
    }

    pub(super) fn snapshot(
        &mut self,
        camera: Camera,
        generation: u64,
    ) -> Result<MapCamera, String> {
        let top_left = camera.top_left();
        let locations = self
            .locations
            .select_view(camera.step, top_left, camera.view)
            .ok_or_else(|| format!("map location pixels are invalid for step {}", camera.step))?
            .into_iter()
            .map(|(xy, index)| [xy[0], xy[1], u32::from(index)])
            .collect::<Vec<_>>();
        let mut overlays = if self.layers.rivers {
            self.rivers
                .select_map_view(
                    camera.step,
                    top_left,
                    camera.view,
                    &locations,
                    self.location_palette_len,
                )
                .ok_or_else(|| format!("map river coverage is invalid for step {}", camera.step))?
        } else {
            RiverNetworkView {
                rivers: Vec::new(),
                indexed: locations.clone(),
            }
        };
        overlays.lift_markers(&locations, &self.location_kinds);
        MapCamera::new_with_locations(
            camera.step,
            [top_left.x, top_left.y],
            [camera.view.width, camera.view.height],
            overlays.rivers,
            overlays.indexed,
            self.overlay_palette.len(),
            generation,
        )
        .map_err(|error| format!("map camera is invalid: {error}"))
    }

    pub(super) fn publish_for_generation(
        &mut self,
        camera: Camera,
        generation: u64,
    ) -> Result<(), String> {
        let snapshot = self.snapshot(camera, generation)?;
        match self.bridge.publish_camera(Arc::new(snapshot)) {
            MapPublication::Published => {
                self.published_generation = generation;
                Ok(())
            }
            outcome => Err(format!("map lane refused the camera snapshot: {outcome:?}")),
        }
    }

    #[cfg(test)]
    pub(crate) fn camera(&self) -> Option<Camera> {
        self.camera
    }

    pub(crate) fn hover(&self) -> Option<Hover> {
        self.hover.clone()
    }

    pub(crate) fn selection(&self) -> Option<Selection> {
        self.selection.clone()
    }

    /// The empty-map click decision for each routed map release in the latest update.
    pub(crate) fn take_empty_clicks(&mut self) -> Vec<bool> {
        std::mem::take(&mut self.empty_clicks)
    }

    pub(super) fn selected_at(
        &mut self,
        camera: Camera,
        position: PointerPosition,
        mode: ck_window::WindowMode,
        points: (u32, u32),
    ) -> Option<Selection> {
        if !map_pointer_in_view(position, mode, points) {
            return None;
        }
        let hover = hover_at(&mut self.markers, &self.location_names, camera, position)?;
        if camera.step < 15 {
            return None;
        }
        let (kind, size, abandoned) = self.location_details.get(hover.location_index)?.clone();
        let seq = self
            .selection
            .as_ref()
            .map_or(1, |selection| selection.seq.saturating_add(1));
        Some(Selection {
            seq,
            id: hover.id,
            name: hover.name,
            kind,
            size,
            abandoned,
        })
    }

    pub(crate) fn hit_regions(&self) -> Option<Arc<ck_render_2d::HitRegions>> {
        self.bridge.hit_regions()
    }
}
