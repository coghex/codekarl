//! The map lane (milestone 6, slices 1 and 6): the inputs the application publishes beside the scene so that the GPU owners can write
//! the map image, and where that image lands in the window.
//!
//! Two immutable inputs, both plain data (no GPU object, no `ck-map` type):
//!
//! - [`MapInput`], published once per loaded map: the crop's global origin cell and size, the two packed grids, the rule table
//!   ([`MapRules`]) and a generation number;
//! - [`MapCamera`]: the zoom step, the top-left world pixel, the view size in map pixels, the river pixels (empty until slice 8) and the
//!   metrics generation it was computed for.
//!
//! # The packed grids
//!
//! Both grids are RGBA8 images of the crop's dimensions: `size.0 * size.1 * 4` bytes, rows running south (row 0 is the crop's
//! northernmost row, global cell row `j0`), columns running east (column 0 is global cell column `i0`), and **alpha always 255**.
//! A GPU owner reads them with exact integer reads and never filters them.
//!
//! | Grid | R | G | B |
//! | --- | --- | --- | --- |
//! | A | the terrain index (an index into the palette) | fertility ÷ 4 (0 to 250), or 255 for a glacier | the hillside strength + 128 (113 to 143) |
//! | B | the high byte of `elevation + 11000` | its low byte | zero |
//!
//! `elevation + 11000` is an unsigned 16-bit value in metres, so a sea depth down to 11 km fits. Slice 3 (the loader) produces this layout
//! and cites this section; slice 6 reads grid B.
//!
//! # The rule table and the colour rules (slices 6 and 10a)
//!
//! [`MapRules`] carries, **for each terrain index** (grid A's red byte): its kind ([`MapTerrainKind`]: land, sea, lake or mountain)
//! and, for land, its ten tones (computed once at load by `ck-map` from the terrain's four colours): the four shades from dark to the full
//! colour (which is also the coast outline's), the three shadow-side tones of shades 1 to 3 and the three lit-side tones of shades 0 to 2.
//! It also carries the sea, shallow-sea, lake, river and ice colours (and the
//! ice's second tone), the shallow-sea threshold and the 76-entry step table (`ck-map`'s `STEP_SIZE`, which the GPU reads from here and
//! not from a copy of its own). Every colour is opaque.
//!
//! Map pixel `(x, y)` of the view at zoom step `s` is world pixel `(I_left + x, J_top + y)`. Its colour is the one `ck-map`'s
//! reference colour function gives (`docs/map-design.md` sections 9.4 and 12, every one in integer arithmetic): the sample point of the
//! pixel's centre, moved by the frozen sub-cell jitter, the cell under it, the water tones with their Bayer dither, and on land the
//! fertility as the shades of a blue-noise tile, the hillside dither of the cell's strength, a glacier's ice, and the
//! four-neighbour coast outline. The patterns are pinned to the world pixel. A pixel outside the crop is sea. The camera's river list
//! is carried and not drawn (rule 7 is slice 8's).
//!
//! The crop must lie in the non-negative projected world and leave room for a map pixel and the sub-cell detail past its far edge
//! (`(origin + size) * 32768` at most `i32::MAX - 2^20`), and the camera's sample points must fit 32 bits; both are checked.
//!
//! # Where the map image lands
//!
//! The view is `view.0 x view.1` map pixels; the enlarged map is **one quad of `(view x 4)` window points** at the window's top-left,
//! placed by the points-to-pixels rule the legacy quad uses (each edge lands at the rounded product of its position in points and the
//! axis scale). A partial map pixel at the right or bottom edge is cropped, never stretched ([`place_map`]).
//!
//! # Map modes (milestone 9, slice 8; `docs/economy-design.md` section 3.22)
//!
//! A map may carry an **owner grid** ([`MapInput::with_owners`]): one `u16` per crop cell, row-major, the index of the place that owns the
//! cell or [`MODE_UNOWNED`] (`0xFFFF`) for none, uploaded once per loaded map with its [`MapInput`]. A **mode** ([`MapMode`]) is a table
//! of one `u16` per place: a position on the colour ramp from 0 through [`MODE_VALUE_MAX`] (1000), or [`MODE_UNCOLOURED`] (`0xFFFF`) for a
//! place with nothing to show; red (0) and uncoloured never collide. It is published with a revision, as an immutable value, beside the
//! camera ([`SceneBridge::publish_mode`](crate::SceneBridge::publish_mode)); a mode with no table (and not the elevation mode) is **off**, and the frame is then the
//! frame without a mode, byte for byte. The **elevation** mode ([`MapMode::elevation`], slice 10b) has no table and needs no owner grid: the map
//! pass reads the map's own elevations. `ck-map`'s reference rule (`mode` module) gives the colours: each cell shows the floored mean of
//! the values of the counted cells of its 5 x 5 box, from red through yellow to green, over the terrain and under the rivers and the
//! locations.
//!
//! **Validation at this lane.** The owner grid's length is the crop's `width x height`, each index is below the place count or
//! `0xFFFF`, and the place count is below `0xFFFF`; a mode's table length is the place count and each value is at most 1000 or `0xFFFF`.
//! A violation is refused with a named [`MapError`]; the lane keeps what it accepted before.
//!
//! # Publication
//!
//! [`SceneBridge::publish_map`](crate::SceneBridge::publish_map) and
//! [`SceneBridge::publish_camera`](crate::SceneBridge::publish_camera) follow the scene lane's rules: under the bridge's lock, in generation
//! order, nothing freed under the lock, a stale input never overwrites a newer one, nothing published to a detached bridge, and with no map
//! input the snapshot carries no map, so the frame is exactly the frame without a map.

use std::sync::Arc;

/// The most terrain types a rule table holds: grid A's terrain index is a byte.
pub const TERRAIN_MAX: usize = 256;

/// The number of zoom steps (0 through 75) and so of entries in the step table.
pub const STEP_COUNT: usize = 76;

/// Fixed-point units in one cell.
const FIXED_PER_CELL: i64 = 32_768;

/// What the far edge of the crop must leave below `i32::MAX`: room for one map pixel and the sub-cell detail past the edge.
const CROP_MARGIN: i64 = 1 << 20;

/// The longest side of a crop or a view: a size every GPU image supports.
pub const SIDE_MAX: u32 = 16_384;

/// How many window points one map pixel covers on each axis.
pub const POINTS_PER_PIXEL: u32 = 4;

/// An owner-grid entry for a cell no place owns.
pub const MODE_UNOWNED: u16 = 0xFFFF;

/// A mode value for a place that is not coloured (no capacity, say).
pub const MODE_UNCOLOURED: u16 = 0xFFFF;

/// The largest mode value: green.
pub const MODE_VALUE_MAX: u16 = 1000;

/// The width, in texels, of the image a GPU owner makes of a mode table: place `i` is texel `(i % MODE_TABLE_WIDTH, i / MODE_TABLE_WIDTH)`.
pub const MODE_TABLE_WIDTH: u32 = 256;

fn side_ok(side: u32) -> bool {
    (1..=SIDE_MAX).contains(&side)
}

/// What a terrain index is: ordinary land, the sea, a lake or a mountain (the table's sea, lake and mountain flags).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MapTerrainKind {
    /// Ordinary land: fertility as shades, the hillside dither.
    Land,
    /// The sea: the sea colour, or the shallow-sea colour where the depth is under the threshold.
    Sea,
    /// A lake: the lake colour.
    Lake,
    /// A mountain: land, drawn as ordinary land (the look no longer sets mountains apart by elevation).
    Mountain,
}

/// One terrain type's rules (`docs/map-design.md` section 12). A water kind ignores every field but its kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MapTerrainRule {
    /// Land, sea, lake or mountain.
    pub kind: MapTerrainKind,
    /// The four shades from the dark colour (`tone[0]`) to the full colour (`tone[3]`, also the coast outline's).
    pub tone: [[u8; 4]; 4],
    /// The shadow side of a hillside, for shades 1 through 3 (`shadow[k - 1]`).
    pub shadow: [[u8; 4]; 3],
    /// The lit side of a hillside, for shades 0 through 2 (`lit[0]` is the lit-dark tone).
    pub lit: [[u8; 4]; 3],
}

/// The rule table a map input carries (see the module documentation).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MapRules {
    /// One rule per terrain index, 1 to [`TERRAIN_MAX`].
    pub terrains: Vec<MapTerrainRule>,
    /// The sea.
    pub sea: [u8; 4],
    /// The shallow sea.
    pub shallow_sea: [u8; 4],
    /// The lakes.
    pub lake: [u8; 4],
    /// The rivers (carried; drawn from slice 8).
    pub river: [u8; 4],
    /// The glaciers.
    pub ice: [u8; 4],
    /// A glacier's second tone, on the shadow side of a hillside.
    pub ice_second: [u8; 4],
    /// Opaque RGBA8 colours for the location overlay, indexed by camera pixels.
    pub overlay_palette: Vec<[u8; 4]>,
    /// A sea depth, in metres, under which the shallow sea dithers in; at least 1.
    pub shallow_threshold: u16,
    /// The map pixel size at each zoom step, in 1/32768 cell (`ck-map`'s frozen `STEP_SIZE`).
    pub steps: [i32; STEP_COUNT],
}

impl MapRules {
    /// The first problem with the table, or `Ok`.
    fn check(&self) -> Result<(), MapError> {
        let table = |problem| MapError::Rules {
            terrain: None,
            problem,
        };
        let terrain = |index, problem| MapError::Rules {
            terrain: Some(index),
            problem,
        };
        if self.terrains.is_empty() || self.terrains.len() > TERRAIN_MAX {
            return Err(table("it needs from 1 to 256 terrain types"));
        }
        if self.shallow_threshold == 0 {
            return Err(table("the shallow-sea threshold must be at least 1"));
        }
        if self.overlay_palette.len() > 256 {
            return Err(table("the overlay palette has more than 256 colours"));
        }
        if self.overlay_palette.iter().any(|colour| colour[3] != 255) {
            return Err(table("an overlay palette colour is not opaque"));
        }
        for (name, colour) in [
            ("the sea colour is not opaque", self.sea),
            ("the shallow-sea colour is not opaque", self.shallow_sea),
            ("the lake colour is not opaque", self.lake),
            ("the river colour is not opaque", self.river),
            ("the ice colour is not opaque", self.ice),
            ("the ice second tone is not opaque", self.ice_second),
        ] {
            if colour[3] != 255 {
                return Err(table(name));
            }
        }
        if self.steps.iter().any(|size| !(1..1 << 24).contains(size)) {
            return Err(table("a step size must be from 1 to 2^24 - 1"));
        }
        for (index, rule) in self.terrains.iter().enumerate() {
            let land = matches!(rule.kind, MapTerrainKind::Land | MapTerrainKind::Mountain);
            if !land {
                continue;
            }
            if rule
                .tone
                .iter()
                .chain(&rule.shadow)
                .chain(&rule.lit)
                .any(|colour| colour[3] != 255)
            {
                return Err(terrain(index, "a land colour is not opaque"));
            }
        }
        Ok(())
    }
}

/// A loaded map as the GPU reads it: immutable, published once, replaced as a whole by a newer generation.
#[derive(Debug)]
pub struct MapInput {
    generation: u64,
    origin: [i32; 2],
    size: [u32; 2],
    grid_a: Arc<[u8]>,
    grid_b: Arc<[u8]>,
    rules: Arc<MapRules>,
    owners: Option<MapOwners>,
}

/// The owner grid of a loaded map and its place count: validated, immutable, shared.
#[derive(Debug, Clone)]
pub struct MapOwners {
    places: usize,
    indices: Arc<[u16]>,
    image: Arc<[u8]>,
}

impl MapOwners {
    /// The number of places the grid indexes.
    #[must_use]
    pub fn places(&self) -> usize {
        self.places
    }

    /// The owner of each crop cell, row-major: a place index below [`places`](Self::places) or [`MODE_UNOWNED`].
    #[must_use]
    pub fn indices(&self) -> &Arc<[u16]> {
        &self.indices
    }

    /// The grid as an RGBA8 image of the crop's size, as the GPU reads it: R the high byte of the index, G its low byte, B zero and
    /// A 255 (so an unowned cell is `255, 255, 0, 255`).
    #[must_use]
    pub fn image(&self) -> &Arc<[u8]> {
        &self.image
    }
}

impl MapInput {
    /// A map input, checked against the layout in the module documentation.
    ///
    /// `origin` is the crop's global origin cell `(i0, j0)`; `size` its width and height in cells; `grid_a` and `grid_b` the packed
    /// grids; `rules` the rule table; `generation` the number that orders inputs (a newer input has a larger one).
    ///
    /// # Errors
    ///
    /// The first [`MapError`] found: a size, a crop outside the usable world, a rule that breaks its layout, a grid length, a cell that
    /// breaks the layout, or a terrain index the rule table lacks.
    pub fn new(
        generation: u64,
        origin: [i32; 2],
        size: [u32; 2],
        grid_a: Vec<u8>,
        grid_b: Vec<u8>,
        rules: MapRules,
    ) -> Result<Self, MapError> {
        let [width, height] = size;
        if !side_ok(width) || !side_ok(height) {
            return Err(MapError::Size {
                what: "crop",
                width,
                height,
            });
        }
        let far = |axis: usize| (i64::from(origin[axis]) + i64::from(size[axis])) * FIXED_PER_CELL;
        if origin[0] < 0
            || origin[1] < 0
            || far(0) > i64::from(i32::MAX) - CROP_MARGIN
            || far(1) > i64::from(i32::MAX) - CROP_MARGIN
        {
            return Err(MapError::Crop { origin, size });
        }
        rules.check()?;
        let expected = usize::try_from(u64::from(width) * u64::from(height) * 4).map_err(|_| {
            MapError::Size {
                what: "crop",
                width,
                height,
            }
        })?;
        for (grid, bytes) in [('A', &grid_a), ('B', &grid_b)] {
            if bytes.len() != expected {
                return Err(MapError::GridLength {
                    grid,
                    expected,
                    actual: bytes.len(),
                });
            }
        }
        let cell = |position: usize| {
            let cell = u32::try_from(position / 4).unwrap_or(u32::MAX);
            (cell % width, cell / width)
        };
        for (position, pixel) in grid_a.chunks_exact(4).enumerate() {
            let problem = if pixel[3] != 255 {
                Some("alpha is not 255")
            } else if pixel[1] > 250 && pixel[1] != 255 {
                Some("G is neither fertility / 4 (0 to 250) nor the glacier marker 255")
            } else if !(113..=143).contains(&pixel[2]) {
                Some("B is not a hillside strength + 128 (113 to 143)")
            } else {
                None
            };
            let (x, y) = cell(position * 4);
            if let Some(problem) = problem {
                return Err(MapError::GridCell {
                    grid: 'A',
                    x,
                    y,
                    problem,
                });
            }
            if usize::from(pixel[0]) >= rules.terrains.len() {
                return Err(MapError::TerrainIndex {
                    x,
                    y,
                    index: pixel[0],
                    terrains: rules.terrains.len(),
                });
            }
        }
        for (position, pixel) in grid_b.chunks_exact(4).enumerate() {
            let problem = if pixel[3] != 255 {
                Some("alpha is not 255")
            } else if pixel[2] != 0 {
                Some("B is not zero")
            } else {
                None
            };
            if let Some(problem) = problem {
                let (x, y) = cell(position * 4);
                return Err(MapError::GridCell {
                    grid: 'B',
                    x,
                    y,
                    problem,
                });
            }
        }
        Ok(Self {
            generation,
            origin,
            size,
            grid_a: grid_a.into(),
            grid_b: grid_b.into(),
            rules: Arc::new(rules),
            owners: None,
        })
    }

    /// This input with the owner grid of its crop: `owners` has one entry per crop cell, row-major (the place index that owns the cell,
    /// or [`MODE_UNOWNED`]), and `places` is the number of places.
    ///
    /// # Errors
    ///
    /// [`MapError::OwnerPlaces`] for a place count that reaches `0xFFFF`, [`MapError::OwnerGridLength`] for a grid that is not
    /// `width x height` entries, and [`MapError::OwnerIndex`] for the first entry that is neither below `places` nor `0xFFFF`.
    pub fn with_owners(mut self, owners: Vec<u16>, places: usize) -> Result<Self, MapError> {
        if places >= usize::from(MODE_UNOWNED) {
            return Err(MapError::OwnerPlaces { places });
        }
        let [width, height] = self.size;
        let expected =
            usize::try_from(u64::from(width) * u64::from(height)).map_err(|_| MapError::Size {
                what: "crop",
                width,
                height,
            })?;
        if owners.len() != expected {
            return Err(MapError::OwnerGridLength {
                expected,
                actual: owners.len(),
            });
        }
        if let Some(position) = owners
            .iter()
            .position(|&index| index != MODE_UNOWNED && usize::from(index) >= places)
        {
            let cell = u32::try_from(position).unwrap_or(u32::MAX);
            return Err(MapError::OwnerIndex {
                x: cell % width,
                y: cell / width,
                index: owners[position],
                places,
            });
        }
        let image: Vec<u8> = owners
            .iter()
            .flat_map(|index| {
                let [high, low] = index.to_be_bytes();
                [high, low, 0, 255]
            })
            .collect();
        self.owners = Some(MapOwners {
            places,
            indices: owners.into(),
            image: image.into(),
        });
        Ok(self)
    }

    /// The owner grid, when the map has one.
    #[must_use]
    pub fn owners(&self) -> Option<&MapOwners> {
        self.owners.as_ref()
    }

    /// The generation that orders inputs.
    #[must_use]
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// The crop's global origin cell `(i0, j0)`.
    #[must_use]
    pub fn origin(&self) -> [i32; 2] {
        self.origin
    }

    /// The crop's width and height in cells.
    #[must_use]
    pub fn size(&self) -> [u32; 2] {
        self.size
    }

    /// Grid A (terrain), shared: `size.0 * size.1 * 4` bytes.
    #[must_use]
    pub fn grid_a(&self) -> &Arc<[u8]> {
        &self.grid_a
    }

    /// Grid B (elevation), shared.
    #[must_use]
    pub fn grid_b(&self) -> &Arc<[u8]> {
        &self.grid_b
    }

    /// The rule table, shared.
    #[must_use]
    pub fn rules(&self) -> &Arc<MapRules> {
        &self.rules
    }
}

mod camera_and_mode;
mod error;

pub use camera_and_mode::{
    MapCamera, MapFrame, MapMode, MapPlacement, MapPublication, MapRefusals, place_map,
};
pub use error::MapError;
