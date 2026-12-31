//! The plain quad types the Metal presenter draws, and the latest-value slot that carries them.
//!
//! Everything here is plain data: no Metal object, no dependency on a renderer crate. A renderer adapter
//! (issue 4) implements [`PixelSource`] over its own image, builds a [`MetalQuad`] from its snapshot and
//! publishes it to a [`MetalQuadSlot`]; the presenter's render thread reads the slot.
//!
//! - [`PixelSource`] is where the pixels come from: premultiplied RGBA8, rows top first. The render thread
//!   copies them into a texture once, when a quad with a different source arrives, and then **drops its
//!   reference to the source**, so the CPU copy of an uploaded image is not kept alive by the GPU side.
//! - [`MetalQuad`] is a validated quad: the source, its size, the destination rectangle in whole drawable
//!   pixels, the part of the image to draw and the filter. An image is at most [`MAX_IMAGE_BYTES`] (64 MiB).
//! - [`MetalScene`] is what is published: a generation, and a quad or none. The generation travels **with or
//!   without a quad**, so a scene that shows nothing (cleared, or clipped away entirely) is observed with its
//!   own generation.
//! - [`MetalQuadSlot`] is the latest-value slot of the design (§4.2): [`publish`](MetalQuadSlot::publish)
//!   swaps the scene in under a lock held only for the swap, drops the scene it replaced **after** the lock
//!   is released, and wakes the render thread once one is registered. It never waits for a frame, an upload or
//!   a stalled thread, and it holds no GPU object, so publishing after the presenter ended touches nothing on
//!   the GPU.

use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use crate::map::MetalMap;

/// The largest width or height of a quad's image, in pixels (a Metal 2D texture limit on the GPUs in use).
pub const MAX_IMAGE_SIDE: u32 = 16_384;

/// The most bytes of RGBA8 one quad texture may take: 64 MiB (for example 4096 × 4096). It is the per-texture
/// cap of the presenter's GPU bound (at most two textures are alive), enforced when a quad is made.
pub const MAX_IMAGE_BYTES: u64 = 64 * 1024 * 1024;

/// Where a quad's pixels come from.
///
/// An implementation owns the image (typically behind an `Arc`, shared with the renderer that decoded it), so
/// handing the presenter a source copies no pixels.
pub trait PixelSource: Send + Sync {
    /// The pixels: premultiplied RGBA8, rows top first, exactly `width × height × 4` bytes for the quad this
    /// source belongs to.
    fn pixels(&self) -> &[u8];
}

/// How a quad's image is sampled.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MetalFilter {
    /// Each destination pixel takes the nearest image pixel.
    Nearest,
    /// Each destination pixel blends the four nearest image pixels.
    Linear,
}

/// A rectangle in whole drawable pixels, from the drawable's top-left corner.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DestinationRect {
    /// The left edge.
    pub left: i32,
    /// The top edge.
    pub top: i32,
    /// The right edge (exclusive); greater than `left`.
    pub right: i32,
    /// The bottom edge (exclusive); greater than `top`.
    pub bottom: i32,
}

/// The part of the image to draw, in image pixels from its top-left corner.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SourceRect {
    /// The left edge.
    pub left: f32,
    /// The top edge.
    pub top: f32,
    /// The right edge.
    pub right: f32,
    /// The bottom edge.
    pub bottom: f32,
}

/// Why a quad is not valid. An invalid quad never reaches the GPU.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MetalQuadError {
    /// A width or height is zero or over [`MAX_IMAGE_SIDE`].
    ImageSize {
        /// The width given.
        width: u32,
        /// The height given.
        height: u32,
    },
    /// The image would take more than [`MAX_IMAGE_BYTES`] as RGBA8.
    ImageTooLarge {
        /// The bytes `width × height × 4` come to.
        bytes: u64,
    },
    /// The source did not hold exactly `width × height × 4` bytes.
    PixelLength {
        /// The bytes the size needs.
        expected: usize,
        /// The bytes the source held.
        actual: usize,
    },
    /// The destination rectangle is empty or inside out.
    Destination,
    /// The source rectangle is not finite, not inside the image, or empty.
    Source,
}

impl fmt::Display for MetalQuadError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ImageSize { width, height } => write!(
                formatter,
                "the image is {width} x {height} pixels; each side must be from 1 to {MAX_IMAGE_SIDE}"
            ),
            Self::ImageTooLarge { bytes } => write!(
                formatter,
                "the image would take {bytes} bytes as RGBA8, over the {MAX_IMAGE_BYTES} a quad texture may take"
            ),
            Self::PixelLength { expected, actual } => {
                write!(formatter, "the pixel source holds {actual} bytes, not {expected}")
            }
            Self::Destination => formatter.write_str(
                "the destination rectangle needs right greater than left and bottom greater than top",
            ),
            Self::Source => formatter.write_str(
                "the source rectangle must be finite, non-empty and inside the image",
            ),
        }
    }
}

impl std::error::Error for MetalQuadError {}

/// A validated quad: an image and where, and how, to draw it.
#[derive(Clone)]
pub struct MetalQuad {
    pixels: Arc<dyn PixelSource>,
    width: u32,
    height: u32,
    destination: DestinationRect,
    source: SourceRect,
    filter: MetalFilter,
}

impl fmt::Debug for MetalQuad {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("MetalQuad")
            .field("width", &self.width)
            .field("height", &self.height)
            .field("destination", &self.destination)
            .field("source", &self.source)
            .field("filter", &self.filter)
            .finish_non_exhaustive()
    }
}

impl MetalQuad {
    /// A quad of the `width × height` image `pixels` holds.
    ///
    /// # Errors
    ///
    /// [`MetalQuadError`] unless:
    /// - each side is from 1 to [`MAX_IMAGE_SIDE`];
    /// - the image takes at most [`MAX_IMAGE_BYTES`] as RGBA8 (checked before the source is looked at);
    /// - `pixels` holds exactly `width × height × 4` bytes;
    /// - `destination` has right greater than left and bottom greater than top;
    /// - `source` is finite, non-empty and inside the image.
    pub fn new(
        pixels: Arc<dyn PixelSource>,
        width: u32,
        height: u32,
        destination: DestinationRect,
        source: SourceRect,
        filter: MetalFilter,
    ) -> Result<Self, MetalQuadError> {
        if !(1..=MAX_IMAGE_SIDE).contains(&width) || !(1..=MAX_IMAGE_SIDE).contains(&height) {
            return Err(MetalQuadError::ImageSize { width, height });
        }
        // Checked arithmetic, in u64 so that nothing overflows on any target: at most 2^14 × 2^14 × 4 = 2^30.
        let bytes = u64::from(width)
            .checked_mul(u64::from(height))
            .and_then(|pixels| pixels.checked_mul(4))
            .ok_or(MetalQuadError::ImageTooLarge { bytes: u64::MAX })?;
        if bytes > MAX_IMAGE_BYTES {
            return Err(MetalQuadError::ImageTooLarge { bytes });
        }
        let expected = (width as usize) * (height as usize) * 4;
        let actual = pixels.pixels().len();
        if actual != expected {
            return Err(MetalQuadError::PixelLength { expected, actual });
        }
        if destination.right <= destination.left || destination.bottom <= destination.top {
            return Err(MetalQuadError::Destination);
        }
        let (image_width, image_height) = (to_f32(width), to_f32(height));
        let finite = [source.left, source.top, source.right, source.bottom]
            .iter()
            .all(|value| value.is_finite());
        let inside = source.left >= 0.0
            && source.top >= 0.0
            && source.right <= image_width
            && source.bottom <= image_height;
        if !finite || !inside || source.right <= source.left || source.bottom <= source.top {
            return Err(MetalQuadError::Source);
        }
        Ok(Self {
            pixels,
            width,
            height,
            destination,
            source,
            filter,
        })
    }

    /// The image's width in pixels.
    #[must_use]
    pub fn width(&self) -> u32 {
        self.width
    }

    /// The image's height in pixels.
    #[must_use]
    pub fn height(&self) -> u32 {
        self.height
    }

    /// The destination rectangle in drawable pixels.
    #[must_use]
    pub fn destination(&self) -> DestinationRect {
        self.destination
    }

    /// The part of the image drawn, in image pixels.
    #[must_use]
    pub fn source(&self) -> SourceRect {
        self.source
    }

    /// How the image is sampled.
    #[must_use]
    pub fn filter(&self) -> MetalFilter {
        self.filter
    }

    /// The pixel source.
    #[must_use]
    pub fn pixels(&self) -> &Arc<dyn PixelSource> {
        &self.pixels
    }
}

/// A side of at most 16384 is exactly representable as `f32`.
#[expect(
    clippy::cast_precision_loss,
    reason = "the value is at most 16384, which f32 holds exactly"
)]
fn to_f32(side: u32) -> f32 {
    side as f32
}

/// What is published to a slot: the generation of the change that made it, and a quad or none.
///
/// The generation travels with or without a quad, so a scene that shows nothing (cleared, or clipped away
/// entirely) is told apart from the one before it, and a frame drawn from it reports its generation.
#[derive(Debug, Clone)]
pub struct MetalScene {
    generation: u64,
    quad: Option<MetalQuad>,
    map: Option<MetalMap>,
}

impl MetalScene {
    /// A scene of this `generation` showing `quad`, or nothing.
    #[must_use]
    pub fn new(generation: u64, quad: Option<MetalQuad>) -> Self {
        Self {
            generation,
            quad,
            map: None,
        }
    }

    /// This scene with the GPU-written map (`None`: no map).
    #[must_use]
    pub fn with_map(mut self, map: Option<MetalMap>) -> Self {
        self.map = map;
        self
    }

    /// The map, if the scene shows one.
    #[must_use]
    pub fn map(&self) -> Option<&MetalMap> {
        self.map.as_ref()
    }

    /// The generation of the change that made this scene.
    #[must_use]
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// The quad, if the scene shows one.
    #[must_use]
    pub fn quad(&self) -> Option<&MetalQuad> {
        self.quad.as_ref()
    }
}

/// The callback that asks the render thread for a frame.
pub(crate) type SlotWake = Arc<dyn Fn() + Send + Sync>;

struct SlotState {
    scene: MetalScene,
    wake: Option<SlotWake>,
}

/// The latest-value slot a renderer publishes scenes to and the presenter's render thread reads.
///
/// It can be created and published to **before** the presenter starts; the presenter registers its wake at
/// start and its render thread reads the slot before its first frame, so a scene published first is in the
/// first frame. A new slot holds the scene of generation 0 with no quad.
pub struct MetalQuadSlot {
    state: Mutex<SlotState>,
}

impl fmt::Debug for MetalQuadSlot {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("MetalQuadSlot")
    }
}

impl MetalQuadSlot {
    /// A slot holding the scene of generation 0 with no quad.
    #[must_use]
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            state: Mutex::new(SlotState {
                scene: MetalScene::new(0, None),
                wake: None,
            }),
        })
    }

    fn lock(&self) -> MutexGuard<'_, SlotState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Replaces the scene and wakes the render thread.
    ///
    /// The lock is held only to swap the scene in; the replaced scene is dropped after it is released (so
    /// freeing the last reference to an image never happens under it); nothing waits for a frame, an upload or
    /// a stalled thread.
    pub fn publish(&self, scene: MetalScene) {
        let (replaced, wake) = {
            let mut state = self.lock();
            (
                std::mem::replace(&mut state.scene, scene),
                state.wake.clone(),
            )
        };
        // After the lock: the replaced scene may be the last holder of an image, and the wake takes the
        // presenter's own lock.
        drop(replaced);
        if let Some(wake) = wake {
            wake();
        }
    }

    /// Registers the presenter's wake (one presenter at a time; a later registration replaces an earlier one).
    pub(crate) fn register_wake(&self, wake: SlotWake) {
        let replaced = self.lock().wake.replace(wake);
        drop(replaced);
    }

    /// Forgets the wake (the presenter ended).
    pub(crate) fn clear_wake(&self) {
        let replaced = self.lock().wake.take();
        drop(replaced);
    }

    /// The latest scene, cloned (a quad's source is shared, not copied).
    pub(crate) fn latest(&self) -> MetalScene {
        self.lock().scene.clone()
    }
}

#[cfg(test)]
impl MetalQuadSlot {
    /// Whether another holder has the slot's lock right now (tests only: a drop probe).
    fn lock_is_held(&self) -> bool {
        matches!(
            self.state.try_lock(),
            Err(std::sync::TryLockError::WouldBlock)
        )
    }
}

#[cfg(test)]
mod tests;
