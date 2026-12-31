//! Immutable [`FrameQuad`], [`PlacedFrameQuad`], and [`SceneFrame`] snapshot types.

#[cfg(test)]
use std::sync::Arc;
#[cfg(test)]
use std::sync::atomic::AtomicUsize;

use ck_resources::{ResourceState, TextureRef};

use crate::Tint;
use crate::group::PointRect;
use crate::quad::{Metrics, PixelRect, SourceRect, edges_at, trimmed};

use super::Placement;
#[cfg(test)]
use super::{FrameDropHook, FrameTracker};

/// A quad in immutable painter order. It owns a retained texture reference and a point-space rectangle.
#[derive(Debug, Clone)]
pub struct FrameQuad {
    /// The retained texture reference. It is independent of the public texture token.
    pub texture: TextureRef<ResourceState>,
    /// Left edge in window points.
    pub x: f64,
    /// Top edge in window points.
    pub y: f64,
    /// Width in window points.
    pub width: f64,
    /// Height in window points.
    pub height: f64,
    /// The clip of the quad's group, in absolute window points (the group's offset does not move it), or `None`. The visible part of
    /// the quad is its destination intersected with the window and with this rectangle, both in pixels.
    pub clip: Option<PointRect>,
    /// Premultiplied per-quad tint, RGBA8.
    pub tint: Tint,
}

/// A placed frame quad. Source coordinates are normalized fractions of the active texture.
#[derive(Debug, Clone)]
pub struct PlacedFrameQuad {
    /// The retained texture reference.
    pub texture: TextureRef<ResourceState>,
    /// Visible destination rectangle in pixels.
    pub destination: PixelRect,
    /// Visible source rectangle as fractions of the texture (each edge is in 0.0..=1.0).
    pub source: SourceRect,
}

impl FrameQuad {
    /// Places the quad using the same rounded edges and clipping as [`crate::Quad::place`]. Source coordinates
    /// remain normalized because a later texture revision may have different pixel dimensions.
    #[must_use]
    pub fn place(&self, metrics: &Metrics) -> Option<PlacedFrameQuad> {
        let Placement {
            destination,
            source,
        } = self.placement(metrics)?;
        Some(PlacedFrameQuad {
            texture: self.texture.clone(),
            destination,
            source,
        })
    }

    /// The same placement as [`FrameQuad::place`], without the texture reference: the frame already holds the reference for as long as
    /// the packet needs it, and a clone and drop of it per instance would be atomic traffic on the registry's shared count.
    #[must_use]
    pub(crate) fn placement(&self, metrics: &Metrics) -> Option<Placement> {
        let (scale_x, scale_y) = metrics.scene_scale();
        let (left, right) = edges_at(self.x, self.width, scale_x);
        let (top, bottom) = edges_at(self.y, self.height, scale_y);
        if right == left || bottom == top {
            return None;
        }
        let window_width = i32::try_from(metrics.pixels.width).unwrap_or(i32::MAX);
        let window_height = i32::try_from(metrics.pixels.height).unwrap_or(i32::MAX);
        let (mut visible_left, mut visible_right) = (left.max(0), right.min(window_width));
        let (mut visible_top, mut visible_bottom) = (top.max(0), bottom.min(window_height));
        if let Some(clip) = &self.clip {
            // The clip's pixel edges are rounded by the same rule as the quad's.
            let (clip_left, clip_right) = edges_at(clip.x, clip.width, scale_x);
            let (clip_top, clip_bottom) = edges_at(clip.y, clip.height, scale_y);
            visible_left = visible_left.max(clip_left);
            visible_right = visible_right.min(clip_right);
            visible_top = visible_top.max(clip_top);
            visible_bottom = visible_bottom.min(clip_bottom);
        }
        if visible_left >= visible_right || visible_top >= visible_bottom {
            return None;
        }
        let (source_left, source_right) = trimmed(1, left, right, visible_left, visible_right);
        let (source_top, source_bottom) = trimmed(1, top, bottom, visible_top, visible_bottom);
        if !(source_left.is_finite()
            && source_top.is_finite()
            && source_right.is_finite()
            && source_bottom.is_finite()
            && source_left >= 0.0
            && source_top >= 0.0
            && source_right <= 1.0
            && source_bottom <= 1.0
            && source_right > source_left
            && source_bottom > source_top)
        {
            return None;
        }
        Some(Placement {
            destination: PixelRect {
                left: visible_left,
                top: visible_top,
                right: visible_right,
                bottom: visible_bottom,
            },
            source: SourceRect {
                left: source_left,
                top: source_top,
                right: source_right,
                bottom: source_bottom,
            },
        })
    }
}

/// An immutable publication of all live quads, in painter order.
///
/// The compatibility [`crate::Snapshot::quad`] lane is drawn below every quad in this frame. Updating that legacy
/// quad never reorders this frame.
#[derive(Debug)]
pub struct SceneFrame {
    number: u64,
    compat: Option<FrameQuad>,
    quads: Vec<FrameQuad>,
    #[cfg(test)]
    _tracker: FrameTracker,
}

impl SceneFrame {
    pub(crate) fn new(
        number: u64,
        compat: Option<FrameQuad>,
        quads: Vec<FrameQuad>,
        #[cfg(test)] frame_counter: Arc<AtomicUsize>,
        #[cfg(test)] drop_hook: Option<FrameDropHook>,
    ) -> Self {
        Self {
            number,
            compat,
            quads,
            #[cfg(test)]
            _tracker: FrameTracker::new(frame_counter, drop_hook),
        }
    }

    /// The monotonically increasing publication number.
    #[must_use]
    pub fn number(&self) -> u64 {
        self.number
    }

    /// The quads, in stable painter order.
    #[must_use]
    pub fn quads(&self) -> &[FrameQuad] {
        &self.quads
    }

    /// The compatibility quad, drawn below every persistent quad in this frame.
    #[must_use]
    pub fn compat(&self) -> Option<&FrameQuad> {
        self.compat.as_ref()
    }

    pub(crate) fn into_parts(self) -> (Option<FrameQuad>, Vec<FrameQuad>) {
        (self.compat, self.quads)
    }
}
