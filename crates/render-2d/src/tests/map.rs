//! The map lane (milestone 6, slices 1 and 6), windowless: the input's and the camera's validation, where the enlarged map lands, and the
//! bridge's publication rules (a stale input never overwrites a newer one, a camera is for one metrics generation only, nothing is
//! published to a detached bridge, and with no map input the frame is the frame without one).

use std::sync::Arc;

use ck_window::PixelSize;

use super::support::{RecordingSink, desc, pixels};
use crate::map::{
    MapCamera, MapError, MapInput, MapPublication, MapRules, MapTerrainKind, MapTerrainRule,
    SIDE_MAX, STEP_COUNT, TERRAIN_MAX, place_map,
};
use crate::{Filter, Metrics, PixelRect, QuadSink, SceneBridge, SourceRect};

/// A grid of `width x height` cells, every one `cell`.
pub(super) fn grid(width: u32, height: u32, cell: [u8; 4]) -> Vec<u8> {
    cell.repeat(usize::try_from(width * height).unwrap())
}

/// One land type's rules: valid in every field.
fn land() -> MapTerrainRule {
    MapTerrainRule {
        kind: MapTerrainKind::Land,
        tone: [
            [7, 8, 9, 255],
            [4, 5, 6, 255],
            [3, 4, 5, 255],
            [1, 2, 3, 255],
        ],
        shadow: [[10, 11, 12, 255], [13, 14, 15, 255], [16, 17, 18, 255]],
        lit: [[19, 20, 21, 255], [22, 23, 24, 255], [25, 26, 27, 255]],
    }
}

/// A valid rule table of `count` land types (the step table is a plain descending ramp, not `ck-map`'s).
pub(super) fn rules(count: usize) -> MapRules {
    MapRules {
        terrains: vec![land(); count],
        sea: [5, 8, 14, 255],
        shallow_sea: [11, 20, 34, 255],
        lake: [11, 20, 34, 255],
        river: [58, 120, 194, 255],
        ice: [232, 233, 237, 255],
        ice_second: [185, 188, 198, 255],
        overlay_palette: Vec::new(),
        shallow_threshold: 40,
        steps: std::array::from_fn(|step| 196_608 - 2_000 * i32::try_from(step).unwrap()),
    }
}

/// A valid input of `width x height` cells: terrain 1 everywhere, elevation zero.
pub(super) fn input(generation: u64, width: u32, height: u32) -> Arc<MapInput> {
    Arc::new(
        MapInput::new(
            generation,
            [100, 200],
            [width, height],
            grid(width, height, [1, 1, 128, 255]),
            grid(width, height, [42, 24, 0, 255]),
            rules(3),
        )
        .expect("a valid input"),
    )
}

pub(super) fn camera(view: [u32; 2], metrics_generation: u64) -> Arc<MapCamera> {
    Arc::new(
        MapCamera::new(40, [5, -6], view, Vec::new(), metrics_generation).expect("a valid camera"),
    )
}

fn metrics(points: (u32, u32), pixel_size: PixelSize) -> Metrics {
    Metrics {
        points_width: points.0,
        points_height: points.1,
        pixels: pixel_size,
        ui_scale_k: None,
    }
}

pub(super) fn attached() -> (Arc<SceneBridge>, Arc<RecordingSink>) {
    let bridge = SceneBridge::new(Filter::Nearest);
    let sink = RecordingSink::new();
    bridge
        .attach(
            &desc(100, 60),
            pixels(100, 60),
            Arc::clone(&sink) as Arc<dyn QuadSink>,
        )
        .expect("attached");
    (bridge, sink)
}

mod publication_and_backends;
mod validation;
