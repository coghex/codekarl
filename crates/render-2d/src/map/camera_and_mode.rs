//! Map camera, colour mode, screen placement, frame snapshots, and refusal accounting.

use std::sync::Arc;

use crate::quad::{Metrics, PixelRect, SourceRect, drawable, edges, trimmed};

use super::{
    MODE_UNCOLOURED, MODE_VALUE_MAX, MapError, MapInput, POINTS_PER_PIXEL, STEP_COUNT, side_ok,
};

/// The camera as the map pass reads it: immutable, one per change of the view.
#[derive(Debug)]
pub struct MapCamera {
    step: u8,
    top_left: [i32; 2],
    view: [u32; 2],
    rivers: Arc<[[u32; 2]]>,
    locations: Arc<[[u32; 3]]>,
    metrics_generation: u64,
}

impl MapCamera {
    /// A camera at zoom `step` (0 through 75) and world pixel `top_left` showing a `view` of map pixels, computed for the bridge's
    /// metrics of `metrics_generation` ([`SceneBridge::metrics_generation`](crate::SceneBridge::metrics_generation)).
    ///
    /// `rivers` are the visible river pixels in view coordinates; the list is empty until slice 8 and bounded by the view's pixel
    /// count.
    ///
    /// # Errors
    ///
    /// [`MapError::Step`] for a step past the last, [`MapError::Size`] for a view with a zero or too long side,
    /// [`MapError::TooManyRivers`], or [`MapError::RiverOutsideView`].
    pub fn new(
        step: u8,
        top_left: [i32; 2],
        view: [u32; 2],
        rivers: Vec<[u32; 2]>,
        metrics_generation: u64,
    ) -> Result<Self, MapError> {
        Self::new_with_locations(
            step,
            top_left,
            view,
            rivers,
            Vec::new(),
            0,
            metrics_generation,
        )
    }

    /// Construct a camera with view-relative `[x, y, palette_index]` locations.
    ///
    /// # Errors
    ///
    /// Returns [`MapError::Step`] or [`MapError::Size`] for an invalid step/view, the river errors
    /// documented on [`Self::new`], [`MapError::TooManyLocations`] when the list exceeds the view
    /// pixel count, [`MapError::LocationOutsideView`] for an out-of-view pixel, or
    /// [`MapError::LocationPaletteIndex`] for an unavailable palette index.
    pub fn new_with_locations(
        step: u8,
        top_left: [i32; 2],
        view: [u32; 2],
        rivers: Vec<[u32; 2]>,
        locations: Vec<[u32; 3]>,
        palette_colours: usize,
        metrics_generation: u64,
    ) -> Result<Self, MapError> {
        let [width, height] = view;
        if usize::from(step) >= STEP_COUNT {
            return Err(MapError::Step { step });
        }
        if !side_ok(width) || !side_ok(height) {
            return Err(MapError::Size {
                what: "view",
                width,
                height,
            });
        }
        let limit = u64::from(width) * u64::from(height);
        if rivers.len() as u64 > limit {
            return Err(MapError::TooManyRivers {
                limit,
                count: rivers.len(),
            });
        }
        if let Some((position, pixel)) = rivers
            .iter()
            .enumerate()
            .find(|(_, pixel)| pixel[0] >= width || pixel[1] >= height)
        {
            return Err(MapError::RiverOutsideView {
                position,
                x: pixel[0],
                y: pixel[1],
            });
        }
        if locations.len() as u64 > limit {
            return Err(MapError::TooManyLocations {
                limit,
                count: locations.len(),
            });
        }
        for (position, pixel) in locations.iter().enumerate() {
            if pixel[0] >= width || pixel[1] >= height {
                return Err(MapError::LocationOutsideView {
                    position,
                    x: pixel[0],
                    y: pixel[1],
                });
            }
            let index = pixel[2];
            if usize::try_from(index).unwrap_or(usize::MAX) >= palette_colours {
                return Err(MapError::LocationPaletteIndex {
                    position,
                    index,
                    colours: palette_colours,
                });
            }
        }
        Ok(Self {
            step,
            top_left,
            view,
            rivers: rivers.into(),
            locations: locations.into(),
            metrics_generation,
        })
    }

    /// The zoom step `s`, 0 through 75.
    #[must_use]
    pub fn step(&self) -> u8 {
        self.step
    }

    /// The top-left world pixel `(I_left, J_top)`.
    #[must_use]
    pub fn top_left(&self) -> [i32; 2] {
        self.top_left
    }

    /// The view's width and height in map pixels.
    #[must_use]
    pub fn view(&self) -> [u32; 2] {
        self.view
    }

    /// The visible river pixels in view coordinates (not drawn until slice 8).
    #[must_use]
    pub fn rivers(&self) -> &Arc<[[u32; 2]]> {
        &self.rivers
    }

    /// The visible location pixels in view coordinates and their palette indices.
    #[must_use]
    pub fn locations(&self) -> &Arc<[[u32; 3]]> {
        &self.locations
    }

    /// The metrics generation this camera was computed for.
    #[must_use]
    pub fn metrics_generation(&self) -> u64 {
        self.metrics_generation
    }
}

/// A map mode as the map pass reads it: immutable, one per change of the values or of the mode, ordered by its revision (a newer one has
/// a larger one). With no table it is **off**, or the **elevation** mode ([`MapMode::elevation`]).
#[derive(Debug)]
pub struct MapMode {
    revision: u64,
    values: Option<Arc<[u16]>>,
    /// The elevation mode: black to white by height, with no table and no owner grid (milestone 9, slice 10b).
    elevation: bool,
    fertility: bool,
}

impl MapMode {
    /// A mode showing `values`, one per place (a position on the ramp from 0 through 1000, or [`MODE_UNCOLOURED`]), at `revision`.
    ///
    /// # Errors
    ///
    /// [`MapError::ModeValue`] for the first value that is neither at most 1000 nor `0xFFFF`. The table's length is checked against
    /// the map's places when it is published ([`SceneBridge::publish_mode`](crate::SceneBridge::publish_mode)).
    pub fn new(revision: u64, values: Vec<u16>) -> Result<Self, MapError> {
        if let Some((place, &value)) = values
            .iter()
            .enumerate()
            .find(|&(_, &value)| value > MODE_VALUE_MAX && value != MODE_UNCOLOURED)
        {
            return Err(MapError::ModeValue { place, value });
        }
        Ok(Self {
            revision,
            values: Some(values.into()),
            elevation: false,
            fertility: false,
        })
    }

    /// The mode that shows nothing: the frame without a map mode.
    #[must_use]
    pub fn off(revision: u64) -> Self {
        Self {
            revision,
            values: None,
            elevation: false,
            fertility: false,
        }
    }

    /// The elevation mode at `revision` (milestone 9, slice 10b): every land pixel off the coast outline is the grey of its cell's
    /// height, by `ck-map`'s `elevation_grey`. It reads the map's own elevations: no table, and it needs no owner grid.
    #[must_use]
    pub fn elevation(revision: u64) -> Self {
        Self {
            revision,
            values: None,
            elevation: true,
            fertility: false,
        }
    }

    /// The fertility mode reads the map's own fertility without a table.
    #[must_use]
    pub fn fertility(revision: u64) -> Self {
        Self {
            revision,
            values: None,
            elevation: false,
            fertility: true,
        }
    }

    /// Whether this is the fertility mode.
    #[must_use]
    pub fn is_fertility(&self) -> bool {
        self.fertility
    }

    /// Whether this is the elevation mode.
    #[must_use]
    pub fn is_elevation(&self) -> bool {
        self.elevation
    }

    /// The revision that orders modes.
    #[must_use]
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// The value of each place, or `None` when the mode is off or is the elevation mode (which has no table).
    #[must_use]
    pub fn values(&self) -> Option<&Arc<[u16]>> {
        self.values.as_ref()
    }
}

/// Where the enlarged map lands: the destination in whole drawable pixels (clipped to the window) and the part of the map image drawn
/// there, in **map pixels**.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MapPlacement {
    /// Where it is drawn, after clipping to the window.
    pub destination: PixelRect,
    /// The part of the `view` image drawn there, trimmed in proportion to the clipping (the partial right or bottom map pixel is
    /// cropped, never stretched).
    pub source: SourceRect,
}

/// Where the enlarged map of a `view` lands with these metrics, or `None` if nothing of it shows: one quad of `view x 4` points at
/// the window's top-left through the accepted points-to-pixels rule.
#[must_use]
pub fn place_map(view: [u32; 2], metrics: &Metrics) -> Option<MapPlacement> {
    let [view_width, view_height] = view;
    let (left, right) = edges(
        0.0,
        f64::from(view_width) * f64::from(POINTS_PER_PIXEL),
        metrics.points_width,
        metrics.pixels.width,
    );
    let (top, bottom) = edges(
        0.0,
        f64::from(view_height) * f64::from(POINTS_PER_PIXEL),
        metrics.points_height,
        metrics.pixels.height,
    );
    if right == left || bottom == top {
        return None;
    }
    let window_width = i32::try_from(metrics.pixels.width).unwrap_or(i32::MAX);
    let window_height = i32::try_from(metrics.pixels.height).unwrap_or(i32::MAX);
    let (visible_left, visible_right) = (left.max(0), right.min(window_width));
    let (visible_top, visible_bottom) = (top.max(0), bottom.min(window_height));
    if visible_left >= visible_right || visible_top >= visible_bottom {
        return None;
    }
    let (source_left, source_right) = trimmed(view_width, left, right, visible_left, visible_right);
    let (source_top, source_bottom) =
        trimmed(view_height, top, bottom, visible_top, visible_bottom);
    let source = SourceRect {
        left: source_left,
        top: source_top,
        right: source_right,
        bottom: source_bottom,
    };
    if !drawable(&source, view_width, view_height) {
        return None;
    }
    Some(MapPlacement {
        destination: PixelRect {
            left: visible_left,
            top: visible_top,
            right: visible_right,
            bottom: visible_bottom,
        },
        source,
    })
}

/// What a snapshot carries for the map: the input, the camera that was computed for the snapshot's own metrics, and where the
/// enlarged map lands. Present only when all three exist; otherwise the snapshot has no map and the frame is the frame without one.
#[derive(Debug, Clone)]
pub struct MapFrame {
    /// The loaded map.
    pub input: Arc<MapInput>,
    /// The camera, computed for the metrics of the snapshot that carries it.
    pub camera: Arc<MapCamera>,
    /// Where the enlarged map lands, or `None` when nothing of it shows (a zero-size window, a view clipped away).
    pub placement: Option<MapPlacement>,
    /// The map mode showing, or `None` for the plain map: the elevation mode, or a mode with a table that fits the input's owner grid.
    pub mode: Option<Arc<MapMode>>,
    /// Where a backend's presenter says it refused to make a map image, and that it later could
    /// ([`SceneBridge::take_map_refusal`](crate::SceneBridge::take_map_refusal) reads it).
    pub refusals: Arc<MapRefusals>,
}

/// The publisher's view of the presenter's refusals to make a map image (milestone 6, slice 1): not a failure of the run. A native
/// allocation of the map's grid images or target can be refused (out of device memory, say); the presenter then draws the frame
/// without the map, never with a stale target, and tries again on its next frame, one attempt per frame.
///
/// A refusal is reported **once per episode**: the first refusal of a run of refusals is kept for
/// [`SceneBridge::take_map_refusal`](crate::SceneBridge::take_map_refusal), the others in the same episode are not, and an attempt
/// that succeeds ends the episode (and drops a message nobody read), so the next refusal is a new episode and a new message.
#[derive(Debug, Default)]
pub struct MapRefusals {
    state: std::sync::Mutex<RefusalEpisode>,
}

#[derive(Debug, Default)]
struct RefusalEpisode {
    /// A refusal is in progress: the presenter's attempts keep failing.
    open: bool,
    /// The episode's message, until it is taken.
    message: Option<String>,
}

impl MapRefusals {
    fn state(&self) -> std::sync::MutexGuard<'_, RefusalEpisode> {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// The presenter's attempt was refused. The first of an episode keeps its message; the rest of the episode keep nothing.
    pub fn refused(&self, message: &str) {
        let mut state = self.state();
        if !state.open {
            state.open = true;
            state.message = Some(message.to_owned());
        }
    }

    /// The presenter's attempt succeeded: the episode is over.
    pub fn cleared(&self) {
        let mut state = self.state();
        state.open = false;
        state.message = None;
    }

    /// The episode's message, once.
    pub fn take(&self) -> Option<String> {
        self.state().message.take()
    }
}

/// What a map-lane publication did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MapPublication {
    /// Accepted: it replaced what the lane held and, with a sink attached, went to it.
    Published,
    /// Refused: an input that is not newer than the lane's, or a camera computed for other metrics than the bridge's.
    Stale,
    /// Refused: the bridge was detached.
    Detached,
}
