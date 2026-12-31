//! [`MapError`] refusal type and formatting for map inputs, cameras, and modes.

use super::{MODE_UNCOLOURED, MODE_UNOWNED, MODE_VALUE_MAX, SIDE_MAX, STEP_COUNT};

/// Why a map input or a camera was refused: a named, first problem.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MapError {
    /// A crop or a view with a zero or a too long side.
    Size {
        /// What was sized: `crop` or `view`.
        what: &'static str,
        /// The width.
        width: u32,
        /// The height.
        height: u32,
    },
    /// A grid whose byte length is not `width * height * 4`.
    GridLength {
        /// `A` or `B`.
        grid: char,
        /// The length the crop needs.
        expected: usize,
        /// The length given.
        actual: usize,
    },
    /// A grid cell that breaks the layout: alpha not 255, or a byte that must be zero.
    GridCell {
        /// `A` or `B`.
        grid: char,
        /// The cell's column within the crop.
        x: u32,
        /// The cell's row within the crop.
        y: u32,
        /// What is wrong with it.
        problem: &'static str,
    },
    /// A rule table that breaks its layout: the terrain index it concerns (`None` for the table as a whole) and the problem. Colours
    /// must be opaque (the map target is opaque, and the enlarged map is blended as premultiplied).
    Rules {
        /// The terrain index the problem concerns, or `None` for the table as a whole (its length, the water colours, the step table).
        terrain: Option<usize>,
        /// What is wrong.
        problem: &'static str,
    },
    /// A crop outside the usable world: origin not in the non-negative projected world, or no room past the far edge for a map pixel.
    Crop {
        /// The crop's global origin cell.
        origin: [i32; 2],
        /// Its size in cells.
        size: [u32; 2],
    },
    /// A terrain index that the rule table does not have.
    TerrainIndex {
        /// The cell's column within the crop.
        x: u32,
        /// The cell's row within the crop.
        y: u32,
        /// The index.
        index: u8,
        /// The rule table's length.
        terrains: usize,
    },
    /// A zoom step past the last one.
    Step {
        /// The step.
        step: u8,
    },
    /// A river pixel outside the view.
    RiverOutsideView {
        /// Its position in the list.
        position: usize,
        /// Its column.
        x: u32,
        /// Its row.
        y: u32,
    },
    /// More river pixels than the view has pixels.
    TooManyRivers {
        /// The limit: the view's pixel count.
        limit: u64,
        /// How many were given.
        count: usize,
    },
    /// A location pixel outside the view.
    LocationOutsideView {
        /// Its position in the list.
        position: usize,
        /// Its column.
        x: u32,
        /// Its row.
        y: u32,
    },
    /// More location pixels than the view can contain.
    TooManyLocations {
        /// The view's pixel count.
        limit: u64,
        /// How many were given.
        count: usize,
    },
    /// A location references a palette entry that does not exist.
    LocationPaletteIndex {
        /// Its position in the list.
        position: usize,
        /// The palette index supplied.
        index: u32,
        /// Number of available colours.
        colours: usize,
    },
    /// An owner grid whose length is not the crop's `width x height`.
    OwnerGridLength {
        /// The length the crop needs.
        expected: usize,
        /// The length given.
        actual: usize,
    },
    /// An owner index that is neither below the place count nor `0xFFFF`.
    OwnerIndex {
        /// The cell's column within the crop.
        x: u32,
        /// The cell's row within the crop.
        y: u32,
        /// The index.
        index: u16,
        /// The place count.
        places: usize,
    },
    /// A place count that cannot be indexed without meeting the `0xFFFF` marker.
    OwnerPlaces {
        /// The place count.
        places: usize,
    },
    /// A mode table whose length is not the place count.
    ModeTableLength {
        /// The place count.
        expected: usize,
        /// The table's length.
        actual: usize,
    },
    /// A mode value that is neither at most 1000 nor `0xFFFF`.
    ModeValue {
        /// The place the value belongs to.
        place: usize,
        /// The value.
        value: u16,
    },
    /// A mode table for a map with no owner grid.
    ModeWithoutOwners,
}

impl std::fmt::Display for MapError {
    #[expect(clippy::too_many_lines, reason = "one arm per named refusal")]
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Size {
                what,
                width,
                height,
            } => write!(
                formatter,
                "the {what} is {width} x {height}: each side must be from 1 to {SIDE_MAX}"
            ),
            Self::GridLength {
                grid,
                expected,
                actual,
            } => write!(
                formatter,
                "grid {grid} has {actual} bytes; the crop needs {expected} (width x height x 4)"
            ),
            Self::GridCell {
                grid,
                x,
                y,
                problem,
            } => write!(formatter, "grid {grid} cell ({x}, {y}): {problem}"),
            Self::Rules {
                terrain: Some(terrain),
                problem,
            } => write!(formatter, "the rules of terrain {terrain}: {problem}"),
            Self::Rules {
                terrain: None,
                problem,
            } => write!(formatter, "the map rules: {problem}"),
            Self::Crop { origin, size } => write!(
                formatter,
                "the crop at {origin:?} of {size:?} cells must lie in the non-negative world with room for a map pixel past its far edge"
            ),
            Self::TerrainIndex {
                x,
                y,
                index,
                terrains,
            } => write!(
                formatter,
                "grid A cell ({x}, {y}) has terrain index {index}; the rules have {terrains} terrain types"
            ),
            Self::Step { step } => write!(
                formatter,
                "zoom step {step} is past the last ({})",
                STEP_COUNT - 1
            ),
            Self::RiverOutsideView { position, x, y } => write!(
                formatter,
                "river pixel {position} ({x}, {y}) is outside the view"
            ),
            Self::TooManyRivers { limit, count } => write!(
                formatter,
                "{count} river pixels; the view holds at most {limit}"
            ),
            Self::LocationOutsideView { position, x, y } => write!(
                formatter,
                "location pixel {position} ({x}, {y}) is outside the view"
            ),
            Self::TooManyLocations { limit, count } => write!(
                formatter,
                "{count} location pixels; the view holds at most {limit}"
            ),
            Self::LocationPaletteIndex {
                position,
                index,
                colours,
            } => write!(
                formatter,
                "location pixel {position} uses palette index {index}; the palette has {colours} colours"
            ),
            Self::OwnerGridLength { expected, actual } => write!(
                formatter,
                "the owner grid has {actual} entries; the crop needs {expected} (width x height)"
            ),
            Self::OwnerIndex {
                x,
                y,
                index,
                places,
            } => write!(
                formatter,
                "the owner grid cell ({x}, {y}) names place {index}; there are {places} places and {MODE_UNOWNED:#06x} means none"
            ),
            Self::OwnerPlaces { places } => write!(
                formatter,
                "{places} places cannot be indexed below the {MODE_UNOWNED:#06x} marker"
            ),
            Self::ModeTableLength { expected, actual } => write!(
                formatter,
                "the mode table has {actual} values; the map has {expected} places"
            ),
            Self::ModeValue { place, value } => write!(
                formatter,
                "the mode value of place {place} is {value}; it must be at most {MODE_VALUE_MAX} or {MODE_UNCOLOURED:#06x}"
            ),
            Self::ModeWithoutOwners => {
                formatter.write_str("a mode table needs a map with an owner grid")
            }
        }
    }
}

impl std::error::Error for MapError {}
