use std::sync::{Arc, Mutex, PoisonError};

use ck_map::look::TerrainShades;
use ck_map::{
    Camera, Crop, FixedPoint, LoadedMap, PreparedMarkers, STEP_SIZE, TerrainKind, ViewSize,
    WorldPixel,
};
use ck_render_2d::{MapRules, MapTerrainKind, MapTerrainRule};
use ck_window::{ActionSnapshot, PointerPosition};

use super::{Hover, MapController, SharedController};

pub(super) fn map_pointer_in_view(
    position: PointerPosition,
    mode: ck_window::WindowMode,
    points: (u32, u32),
) -> bool {
    mode != ck_window::WindowMode::Fullscreen || pointer_in_view(position, points)
}

pub(super) fn pointer_in_view(position: PointerPosition, points: (u32, u32)) -> bool {
    position.x >= 0
        && position.y >= 0
        && i64::from(position.x) < i64::from(points.0) * 256
        && i64::from(position.y) < i64::from(points.1) * 256
}

/// The names of the scenario's locations in marker order, and the choice of which one a hover or a selection carries (CK-423).
pub(super) struct LocationNames {
    /// Each location's id, local name and English name, if it has one.
    pub(super) rows: Vec<(String, String, Option<String>)>,
    pub(super) setting: crate::place_names::PlaceNameSetting,
}

impl LocationNames {
    pub(super) fn new(rows: Vec<(String, String, Option<String>)>) -> Self {
        Self {
            rows,
            setting: crate::place_names::PlaceNameSetting::default(),
        }
    }

    /// The id and the name shown for the location at `index`.
    fn get(&self, index: usize) -> Option<(&str, &str)> {
        let (id, local, english) = self.rows.get(index)?;
        Some((id, self.setting.shown(local, english.as_deref())))
    }
}

pub(super) fn hover_at(
    markers: &mut PreparedMarkers,
    names: &LocationNames,
    camera: Camera,
    position: PointerPosition,
) -> Option<Hover> {
    let map_x = i64::from(position.x).div_euclid(4 * 256);
    let map_y = i64::from(position.y).div_euclid(4 * 256);
    let top_left = camera.top_left();
    let pixel = WorldPixel {
        x: i32::try_from(i64::from(top_left.x) + map_x).ok()?,
        y: i32::try_from(i64::from(top_left.y) + map_y).ok()?,
    };
    let index = markers.hit(camera.step, pixel)?;
    let (id, name) = names.get(index)?;
    let (marker_top_left, marker_bottom_right) = markers.hit_bounds(camera.step, index)?;
    let left = (i64::from(marker_top_left.x) - i64::from(top_left.x)) * 4;
    let right = (i64::from(marker_bottom_right.x) + 1 - i64::from(top_left.x)) * 4;
    let y = (i64::from(marker_top_left.y) + i64::from(marker_bottom_right.y) + 1
        - 2 * i64::from(top_left.y))
        * 2;
    Some(Hover {
        location_index: index,
        id: id.to_owned(),
        name: name.to_owned(),
        left,
        right,
        y,
    })
}

pub(crate) fn shared(controller: MapController) -> SharedController {
    Arc::new(Mutex::new(controller))
}

pub(crate) fn lock(controller: &SharedController) -> std::sync::MutexGuard<'_, MapController> {
    controller.lock().unwrap_or_else(PoisonError::into_inner)
}

pub(super) fn action<'a>(actions: &'a [ActionSnapshot], name: &str) -> Option<&'a ActionSnapshot> {
    actions.iter().find(|item| item.name == name)
}

pub(super) fn held(actions: &[ActionSnapshot], name: &str) -> bool {
    action(actions, name).is_some_and(|item| item.held)
}

pub(super) fn change_step(camera: &mut Camera, direction: i16) -> bool {
    let step = (i16::from(camera.step) + direction).clamp(0, 75);
    let step = u8::try_from(step).expect("step is clamped to the u8 range");
    step != camera.step && camera.set_step(step)
}

pub(super) fn drag_delta(anchor: PointerPosition, position: PointerPosition) -> (i32, i32) {
    let divisor = 4 * 256;
    let dx = (i64::from(position.x) - i64::from(anchor.x)) / divisor;
    let dy = (i64::from(position.y) - i64::from(anchor.y)) / divisor;
    (
        i32::try_from(-dx).unwrap_or(i32::MIN),
        i32::try_from(-dy).unwrap_or(i32::MIN),
    )
}

pub(super) fn zoom_at(
    camera: &mut Camera,
    direction: i16,
    position: PointerPosition,
    crop: Crop,
) -> bool {
    let next = u8::try_from((i16::from(camera.step) + direction).clamp(0, 75))
        .expect("zoom step is clamped to u8 range");
    if next == camera.step {
        return false;
    }
    let old_size = i64::from(STEP_SIZE[usize::from(camera.step)]);
    let new_size = i64::from(STEP_SIZE[usize::from(next)]);
    let cursor_x = i64::from(position.x).div_euclid(4 * 256);
    let cursor_y = i64::from(position.y).div_euclid(4 * 256);
    let top = camera.top_left();
    let world_x = (i64::from(top.x) + cursor_x) * old_size + old_size / 2;
    let world_y = (i64::from(top.y) + cursor_y) * old_size + old_size / 2;
    let left = world_x.div_euclid(new_size) - cursor_x;
    let upper = world_y.div_euclid(new_size) - cursor_y;
    let center = FixedPoint {
        x: i32::try_from((left + i64::from(camera.view.width / 2)) * new_size + new_size / 2)
            .unwrap_or(i32::MAX),
        y: i32::try_from((upper + i64::from(camera.view.height / 2)) * new_size + new_size / 2)
            .unwrap_or(i32::MAX),
    };
    let Some(anchored) = Camera::new(next, center, camera.view, crop) else {
        return false;
    };
    *camera = anchored;
    true
}

pub(super) fn initial_step(crop: Crop, view: ViewSize) -> u8 {
    let fits = |step: u8| {
        let pixel_size = i64::from(STEP_SIZE[usize::from(step)]);
        i64::from(crop.width) * ck_map::FIXED_PER_CELL <= i64::from(view.width) * pixel_size
            && i64::from(crop.height) * ck_map::FIXED_PER_CELL
                <= i64::from(view.height) * pixel_size
    };
    (0..=75).find(|step| fits(*step)).unwrap_or(0)
}

pub(super) fn initial_camera(crop: Crop, view: ViewSize) -> Result<Camera, String> {
    let center = FixedPoint {
        x: i32::try_from(
            i64::from(crop.origin.x) * ck_map::FIXED_PER_CELL
                + i64::from(crop.width) * ck_map::FIXED_PER_CELL / 2,
        )
        .map_err(|_| "map crop centre is outside fixed-point coordinates".to_owned())?,
        y: i32::try_from(
            i64::from(crop.origin.y) * ck_map::FIXED_PER_CELL
                + i64::from(crop.height) * ck_map::FIXED_PER_CELL / 2,
        )
        .map_err(|_| "map crop centre is outside fixed-point coordinates".to_owned())?,
    };
    Camera::new(initial_step(crop, view), center, view, crop)
        .ok_or_else(|| "map camera refused the initial view".to_owned())
}

pub(super) fn flatten(pixels: &[[u8; 4]]) -> Vec<u8> {
    pixels
        .iter()
        .flat_map(|pixel| pixel.iter().copied())
        .collect()
}

pub(super) fn rgba(colour: ck_map::Rgba8) -> [u8; 4] {
    colour.0
}

pub(super) fn rules(loaded: &LoadedMap, overlay_palette: &[ck_map::Rgba8]) -> MapRules {
    let terrains = loaded
        .terrain_types
        .iter()
        .map(|terrain| {
            let palette = rgba(terrain.palette_colour);
            let style = terrain
                .style_index
                .map(|index| &loaded.data.terrains[usize::from(index)]);
            // The ten tones of a land type's four colours (computed here, once per load, by the reference's own function); a type with no
            // style shows its palette colour in every tone.
            let (tone, shadow, lit) =
                style.map_or(([palette; 4], [palette; 3], [palette; 3]), |style| {
                    let shades = TerrainShades::of(style);
                    (
                        shades.tone.map(rgba),
                        shades.shadow.map(rgba),
                        shades.lit.map(rgba),
                    )
                });
            let kind = match terrain.kind {
                TerrainKind::Land => MapTerrainKind::Land,
                TerrainKind::Sea => MapTerrainKind::Sea,
                TerrainKind::Lake => MapTerrainKind::Lake,
                TerrainKind::Mountain => MapTerrainKind::Mountain,
            };
            MapTerrainRule {
                kind,
                tone,
                shadow,
                lit,
            }
        })
        .collect();
    MapRules {
        terrains,
        sea: rgba(loaded.data.sea),
        shallow_sea: rgba(loaded.data.shallow_sea),
        lake: rgba(loaded.data.lake),
        river: rgba(loaded.data.river),
        ice: rgba(loaded.data.ice),
        ice_second: rgba(loaded.data.ice_second),
        overlay_palette: overlay_palette.iter().map(|colour| rgba(*colour)).collect(),
        shallow_threshold: loaded.data.shallow_threshold,
        steps: STEP_SIZE,
    }
}
