//! The application's single owner of the map camera and its paced keyboard controls.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use ck_map::{
    Camera, Crop, LoadedMap, LocationKinds, PreparedLocations, PreparedMarkers, PreparedRivers,
    RiverNetworkView, Scenario, ViewSize, WorldPixel,
};
use ck_render_2d::SceneBridge;
use ck_window::{PointerEvent, PointerPosition};

const MAP_INPUT_GENERATION: u64 = 1;
const PAN_LEFT: &str = "map_pan_left";
const PAN_RIGHT: &str = "map_pan_right";
const PAN_UP: &str = "map_pan_up";
const PAN_DOWN: &str = "map_pan_down";
const ZOOM_IN: &str = "map_zoom_in";
const ZOOM_OUT: &str = "map_zoom_out";

#[derive(Clone, Copy)]
struct MapControls {
    pan_pixels_per_frame: u32,
    zoom_steps_per_second: u32,
    scroll_points_per_step: u32,
}

pub(crate) type SharedController = Arc<Mutex<MapController>>;

/// The current marker hover and its outer horizontal bounds in window points.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Hover {
    pub(crate) location_index: usize,
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) left: i64,
    pub(crate) right: i64,
    pub(crate) y: i64,
}

/// A selected place, delivered to the UI once per selecting click.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Selection {
    pub(crate) seq: u64,
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) kind: String,
    pub(crate) size: u8,
    pub(crate) abandoned: bool,
}

pub(crate) trait RiverViewSelector {
    fn select_view(
        &mut self,
        step: u8,
        top_left: WorldPixel,
        view: ViewSize,
    ) -> Option<Vec<[u32; 2]>>;

    fn select_map_view(
        &mut self,
        step: u8,
        top_left: WorldPixel,
        view: ViewSize,
        locations: &[[u32; 3]],
        _location_palette_len: usize,
    ) -> Option<RiverNetworkView> {
        Some(RiverNetworkView {
            rivers: self.select_view(step, top_left, view)?,
            indexed: locations.to_vec(),
        })
    }
}

impl RiverViewSelector for PreparedRivers {
    fn select_view(
        &mut self,
        step: u8,
        top_left: WorldPixel,
        view: ViewSize,
    ) -> Option<Vec<[u32; 2]>> {
        PreparedRivers::select_view(self, step, top_left, view)
    }

    fn select_map_view(
        &mut self,
        step: u8,
        top_left: WorldPixel,
        view: ViewSize,
        locations: &[[u32; 3]],
        location_palette_len: usize,
    ) -> Option<RiverNetworkView> {
        PreparedRivers::select_map_view(self, step, top_left, view, locations, location_palette_len)
    }
}

/// The zoom step a go-to with zoom sets (CK-381): the map pixel is about a third of a cell, so a place, its icon and the places around it
/// (the view spans on the order of eighty kilometres) are clearly seen. A camera already closer than this stays where it is.
pub(crate) const GO_TO_STEP: u8 = 45;

/// A map, its packed GPU input, and the one camera controlled by the application.
pub(crate) struct MapController<R: RiverViewSelector = PreparedRivers> {
    bridge: Arc<SceneBridge>,
    crop: Crop,
    rivers: R,
    layers: ck_sim::MapLayers,
    locations: PreparedLocations,
    markers: PreparedMarkers,
    location_names: LocationNames,
    location_details: Vec<(String, u8, bool)>,
    selection: Option<Selection>,
    empty_clicks: Vec<bool>,
    pointer_position: Option<PointerPosition>,
    hover: Option<Hover>,
    overlay_palette: Vec<ck_map::Rgba8>,
    location_palette_len: usize,
    location_kinds: LocationKinds,
    pan_pixels_per_frame: i32,
    zoom_steps_per_second: u32,
    scroll_points_per_step: u32,
    drag: Option<Drag>,
    scroll_remainder: [i32; 2],
    scroll_direction: [i8; 2],
    camera: Option<Camera>,
    manual_generation: u64,
    ui_units: Option<ck_render_2d::ui_scale::UnitMap>,
    /// The scene bridge's metrics generation the camera was last published (or staged) for. A newer generation (the window's points
    /// or pixels changed, even when the view, pan and zoom did not: a change of display scale moves only the pixels) means the
    /// bridge refuses the camera as stale, so it is published again for the current one.
    published_generation: u64,
    zoom_in_elapsed: Duration,
    zoom_out_elapsed: Duration,
}

pub(crate) enum RoutedMapEvent {
    Pointer(PointerEvent),
    EndDrag,
}

#[derive(Clone, Copy)]
struct Drag {
    anchor: PointerPosition,
    applied: (i32, i32),
    dragged: bool,
    eligible: bool,
}

impl MapController<PreparedRivers> {
    pub(crate) fn new(
        loaded: &LoadedMap,
        bridge: Arc<SceneBridge>,
        pan_pixels_per_frame: u32,
        zoom_steps_per_second: u32,
        scroll_points_per_step: u32,
    ) -> Result<Self, String> {
        Self::with_scenario_parts(
            loaded,
            bridge,
            MapControls {
                pan_pixels_per_frame,
                zoom_steps_per_second,
                scroll_points_per_step,
            },
            PreparedRivers::for_map(loaded),
            Vec::new(),
            LocationKinds::default(),
            &[],
        )
    }

    pub(crate) fn from_scenario(
        scenario: &Scenario,
        bridge: Arc<SceneBridge>,
        pan_pixels_per_frame: u32,
        zoom_steps_per_second: u32,
        scroll_points_per_step: u32,
    ) -> Result<Self, String> {
        Self::with_scenario_parts(
            &scenario.map,
            bridge,
            MapControls {
                pan_pixels_per_frame,
                zoom_steps_per_second,
                scroll_points_per_step,
            },
            PreparedRivers::for_map(&scenario.map),
            scenario.locations.clone(),
            scenario.location_kinds.clone(),
            &scenario.catchment_owners,
        )
    }
}

mod controller;
mod helpers;

use helpers::{
    LocationNames, action, change_step, drag_delta, flatten, held, hover_at, initial_camera,
    map_pointer_in_view, rules, zoom_at,
};
pub(crate) use helpers::{lock, shared};

#[cfg(test)]
pub(crate) mod tests;
