//! Constructors and accessors for [`VulkanMapInput`] and [`VulkanMap`].

use std::sync::Arc;

use crate::quad::{DestinationRect, SourceRect};

use super::{
    CROP_MARGIN, FIXED_PER_CELL, MapRefusalSink, VulkanMap, VulkanMapError, VulkanMapInput,
    VulkanMapRules, side_ok,
};

impl VulkanMapInput {
    /// An input of `generation`: the crop's global origin cell, its size in cells, the two RGBA8 grids (`size.0 * size.1 * 4` bytes
    /// each) and the rule table. The renderer validates the layout; the presenter checks only what it needs to size and pack its
    /// images, and that the shader's 32-bit fixed-point arithmetic holds.
    ///
    /// # Errors
    ///
    /// A [`VulkanMapError`] for a size, a grid length, a crop outside the usable world, or a rule table that cannot be packed.
    pub fn new(
        generation: u64,
        origin: [i32; 2],
        size: [u32; 2],
        grid_a: Arc<[u8]>,
        grid_b: Arc<[u8]>,
        rules: &VulkanMapRules,
    ) -> Result<Self, VulkanMapError> {
        if !side_ok(size[0]) || !side_ok(size[1]) {
            return Err(VulkanMapError::Size);
        }
        let far = |axis: usize| (i64::from(origin[axis]) + i64::from(size[axis])) * FIXED_PER_CELL;
        if origin[0] < 0
            || origin[1] < 0
            || far(0) > i64::from(i32::MAX) - CROP_MARGIN
            || far(1) > i64::from(i32::MAX) - CROP_MARGIN
        {
            return Err(VulkanMapError::Crop);
        }
        let image = rules.image()?;
        let overlay_palette = rules
            .overlay_palette
            .iter()
            .flatten()
            .copied()
            .collect::<Vec<_>>();
        let expected = usize::try_from(u64::from(size[0]) * u64::from(size[1]) * 4)
            .map_err(|_| VulkanMapError::Size)?;
        for grid in [&grid_a, &grid_b] {
            if grid.len() != expected {
                return Err(VulkanMapError::GridLength {
                    expected,
                    actual: grid.len(),
                });
            }
        }
        Ok(Self {
            generation,
            origin,
            size,
            grid_a,
            grid_b,
            rules: image.into(),
            overlay_palette: overlay_palette.into(),
            steps: rules.steps,
            owners: None,
        })
    }

    /// This input with the owner grid the map modes read (`docs/economy-design.md` section 3.22): an RGBA8 image of the crop's size
    /// (`size.0 * size.1 * 4` bytes; R and G the high and low bytes of the index of the place that owns the cell, `0xFFFF` for none;
    /// B zero, A 255) and the number of places. The renderer validates the indices; the presenter checks the length it must size
    /// the image by.
    ///
    /// # Errors
    ///
    /// [`VulkanMapError::OwnerGridLength`] for a grid that is not the crop's size.
    pub fn with_owners(mut self, grid: Arc<[u8]>, places: usize) -> Result<Self, VulkanMapError> {
        let expected = usize::try_from(u64::from(self.size[0]) * u64::from(self.size[1]) * 4)
            .map_err(|_| VulkanMapError::Size)?;
        if grid.len() != expected {
            return Err(VulkanMapError::OwnerGridLength {
                expected,
                actual: grid.len(),
            });
        }
        self.owners = Some((grid, places));
        Ok(self)
    }

    /// The number of places the owner grid indexes (zero with no owner grid).
    #[must_use]
    pub fn places(&self) -> usize {
        self.owners.as_ref().map_or(0, |(_, places)| *places)
    }

    /// The owner grid image, when the input has one.
    pub(crate) fn owner_grid(&self) -> Option<&[u8]> {
        self.owners.as_ref().map(|(grid, _)| &**grid)
    }

    /// The generation that identifies the input: the presenter uploads a generation once.
    #[must_use]
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Packed RGBA8 location palette carried by this map input.
    #[must_use]
    pub fn overlay_palette(&self) -> &Arc<[u8]> {
        &self.overlay_palette
    }

    /// The crop's global origin cell.
    pub(crate) fn origin(&self) -> [i32; 2] {
        self.origin
    }

    /// The crop's size in cells.
    pub(crate) fn size(&self) -> [u32; 2] {
        self.size
    }

    pub(crate) fn grid_a(&self) -> &[u8] {
        &self.grid_a
    }

    pub(crate) fn grid_b(&self) -> &[u8] {
        &self.grid_b
    }

    /// The rules image: `RULES_WIDTH x RULES_HEIGHT` RGBA8 texels, rows top first.
    pub(crate) fn rules_image(&self) -> &[u8] {
        &self.rules
    }
}

impl VulkanMap {
    /// A map frame: `input` seen at zoom `step` from world pixel `top_left` through a `view` of map pixels, drawn enlarged at
    /// `destination` (whole drawable pixels) from `source` (map pixels, a non-empty part of the view: the partial right or bottom map
    /// pixel is cropped, never stretched).
    ///
    /// # Errors
    ///
    /// A [`VulkanMapError`] for the step, the view's size, a camera whose sample points do not fit the 32-bit fixed-point world, a
    /// destination with no area, or a source outside the view.
    pub fn new(
        input: Arc<VulkanMapInput>,
        step: u8,
        top_left: [i32; 2],
        view: [u32; 2],
        destination: DestinationRect,
        source: SourceRect,
    ) -> Result<Self, VulkanMapError> {
        Self::new_with_rivers(input, step, top_left, view, destination, source, Vec::new())
    }

    /// A map frame with visible river pixels in view coordinates. The list is
    /// validated and retained for the map pass's overlay draw.
    ///
    /// # Errors
    ///
    /// Returns [`VulkanMapError::RiverOutsideView`] for an out-of-view pixel or
    /// [`VulkanMapError::TooManyRivers`] when the list exceeds the view area.
    pub fn new_with_rivers(
        input: Arc<VulkanMapInput>,
        step: u8,
        top_left: [i32; 2],
        view: [u32; 2],
        destination: DestinationRect,
        source: SourceRect,
        rivers: Vec<[u32; 2]>,
    ) -> Result<Self, VulkanMapError> {
        Self::new_with_overlays(
            input,
            step,
            top_left,
            view,
            destination,
            source,
            rivers,
            Vec::new(),
        )
    }

    /// A map frame with river pixels and palette-indexed location pixels.
    ///
    /// # Errors
    ///
    /// Returns a [`VulkanMapError`] when a location is outside the view, the list exceeds the view area,
    /// or a palette index is unavailable.
    #[expect(
        clippy::too_many_arguments,
        reason = "matches the existing map-frame constructor layout"
    )]
    pub fn new_with_overlays(
        input: Arc<VulkanMapInput>,
        step: u8,
        top_left: [i32; 2],
        view: [u32; 2],
        destination: DestinationRect,
        source: SourceRect,
        rivers: Vec<[u32; 2]>,
        locations: Vec<[u32; 3]>,
    ) -> Result<Self, VulkanMapError> {
        if !side_ok(view[0]) || !side_ok(view[1]) {
            return Err(VulkanMapError::Size);
        }
        let Some(&size) = input.steps.get(usize::from(step)) else {
            return Err(VulkanMapError::Step(step));
        };
        // Every sample point the pass computes (the view and the pixels next to it) must fit, or the shader's 32-bit arithmetic wraps.
        let fits = |axis: usize| {
            let (low, high) = (
                i64::from(top_left[axis]) - 1,
                i64::from(top_left[axis]) + i64::from(view[axis]),
            );
            let size = i64::from(size);
            low * size >= i64::from(i32::MIN) && high * size + size / 2 <= i64::from(i32::MAX)
        };
        if !fits(0) || !fits(1) {
            return Err(VulkanMapError::Camera);
        }
        if destination.right <= destination.left || destination.bottom <= destination.top {
            return Err(VulkanMapError::Destination);
        }
        #[expect(
            clippy::cast_precision_loss,
            reason = "a view side is at most 16384, exactly representable as f32"
        )]
        let (width, height) = (view[0] as f32, view[1] as f32);
        let finite = [source.left, source.top, source.right, source.bottom]
            .iter()
            .all(|value| value.is_finite());
        if !(finite
            && source.left >= 0.0
            && source.top >= 0.0
            && source.right <= width
            && source.bottom <= height
            && source.right > source.left
            && source.bottom > source.top)
        {
            return Err(VulkanMapError::Source);
        }
        let limit = u64::from(view[0]) * u64::from(view[1]);
        if rivers.len() as u64 > limit {
            return Err(VulkanMapError::TooManyRivers {
                limit,
                count: rivers.len(),
            });
        }
        if let Some((position, pixel)) = rivers
            .iter()
            .enumerate()
            .find(|(_, pixel)| pixel[0] >= view[0] || pixel[1] >= view[1])
        {
            return Err(VulkanMapError::RiverOutsideView {
                position,
                x: pixel[0],
                y: pixel[1],
            });
        }
        if locations.len() as u64 > limit {
            return Err(VulkanMapError::TooManyLocations {
                limit,
                count: locations.len(),
            });
        }
        for (position, pixel) in locations.iter().enumerate() {
            if pixel[0] >= view[0] || pixel[1] >= view[1] {
                return Err(VulkanMapError::LocationOutsideView {
                    position,
                    x: pixel[0],
                    y: pixel[1],
                });
            }
            let index = usize::try_from(pixel[2]).unwrap_or(usize::MAX);
            if index >= input.overlay_palette.len() / 4 {
                return Err(VulkanMapError::LocationPaletteIndex {
                    position,
                    index: pixel[2],
                    colours: input.overlay_palette.len() / 4,
                });
            }
        }
        Ok(Self {
            input,
            step,
            top_left,
            view,
            destination,
            source,
            rivers: rivers.into(),
            locations: locations.into(),
            refusals: None,
            mode: None,
        })
    }

    /// This map showing a map mode: `values` is one position on the colour ramp per place (0 through 1000, or `0xFFFF` for a place
    /// with nothing to show), published at `revision`. The pass blends them over the terrain by the rule of `ck-map`'s `mode` module.
    ///
    /// # Errors
    ///
    /// [`VulkanMapError::ModeTable`] when the input has no owner grid or `values` is not one per place.
    pub fn with_mode(mut self, revision: u64, values: Arc<[u16]>) -> Result<Self, VulkanMapError> {
        let expected = self.input.places();
        if self.input.owner_grid().is_none() || values.len() != expected {
            return Err(VulkanMapError::ModeTable {
                expected,
                actual: values.len(),
            });
        }
        self.mode = Some((revision, values));
        Ok(self)
    }

    /// The mode's revision and values, when a mode shows.
    pub(crate) fn mode(&self) -> Option<(u64, &Arc<[u16]>)> {
        self.mode
            .as_ref()
            .map(|(revision, values)| (*revision, values))
    }

    /// River pixels in view coordinates, sorted and deduplicated by `ck-map`.
    #[must_use]
    pub fn rivers(&self) -> &Arc<[[u32; 2]]> {
        &self.rivers
    }

    /// View-relative palette-indexed location pixels.
    #[must_use]
    pub fn locations(&self) -> &Arc<[[u32; 3]]> {
        &self.locations
    }

    /// This map with the place the presenter tells a refused allocation to.
    #[must_use]
    pub fn with_refusals(mut self, refusals: Arc<dyn MapRefusalSink>) -> Self {
        self.refusals = Some(refusals);
        self
    }

    /// Where a refused allocation is told, if the renderer gave a place.
    #[must_use]
    pub fn refusals(&self) -> Option<&Arc<dyn MapRefusalSink>> {
        self.refusals.as_ref()
    }

    /// The input's generation.
    #[must_use]
    pub fn generation(&self) -> u64 {
        self.input.generation
    }

    /// The view's size in map pixels: the target's size.
    #[must_use]
    pub fn view(&self) -> [u32; 2] {
        self.view
    }

    pub(crate) fn input(&self) -> &Arc<VulkanMapInput> {
        &self.input
    }

    pub(crate) fn top_left(&self) -> [i32; 2] {
        self.top_left
    }

    pub(crate) fn step(&self) -> u8 {
        self.step
    }

    pub(crate) fn destination(&self) -> DestinationRect {
        self.destination
    }

    pub(crate) fn source(&self) -> SourceRect {
        self.source
    }
}
