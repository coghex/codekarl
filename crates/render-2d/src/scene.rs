//! Persistent, ordered quads and immutable scene frames.
//!
//! The editable scene belongs to the single [`SceneWriter`]. Edits touch one slot and the order links; publication
//! alone walks the live scene. It builds a frame before taking the bridge lock, then exchanges one `Arc` while the
//! lock is held. A frame pins its textures independently of the public tokens.

use std::collections::{HashMap, VecDeque};
use std::fmt;
#[cfg(test)]
use std::sync::Arc;
#[cfg(test)]
use std::sync::atomic::{AtomicUsize, Ordering};

use ck_resources::{HandleError, RegistryId, ResourceState, TextureRef, Token, TokenKind};

use crate::Tint;
use crate::group::PointRect;
use crate::hit::GroupHits;
use crate::quad::{PixelRect, SourceRect};

/// A generational handle for one persistent quad in one bridge's scene.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct QuadKey {
    registry: RegistryId,
    slot: u32,
    generation: u64,
}

impl QuadKey {
    fn new(registry: RegistryId, slot: u32, generation: u64) -> Self {
        Self {
            registry,
            slot,
            generation,
        }
    }

    /// The registry this quad belongs to.
    #[must_use]
    pub fn registry(self) -> RegistryId {
        self.registry
    }

    /// The slot within the bridge's scene registry.
    #[must_use]
    pub fn slot(self) -> u32 {
        self.slot
    }

    /// The slot generation.
    #[must_use]
    pub fn generation(self) -> u64 {
        self.generation
    }

    /// Parses a quad token. Texture tokens are refused with [`HandleError::WrongKind`].
    ///
    /// # Errors
    ///
    /// Returns the token parse error for malformed input or `WrongKind` for a non-quad token.
    pub fn from_token(text: &str) -> Result<Self, HandleError> {
        let token: Token = text.parse().map_err(HandleError::Token)?;
        if token.kind != TokenKind::Quad {
            return Err(HandleError::WrongKind {
                expected: TokenKind::Quad,
                found: token.kind,
            });
        }
        Ok(Self::new(token.registry, token.slot, token.generation))
    }

    /// The process-local token for this quad.
    #[must_use]
    pub fn token(self) -> Token {
        Token {
            kind: TokenKind::Quad,
            registry: self.registry,
            slot: self.slot,
            generation: self.generation,
        }
    }
}

impl fmt::Display for QuadKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.token().fmt(f)
    }
}

/// The capacities of one scene: live quads and live groups.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SceneLimits {
    /// Maximum live quads, in every group together. Valid from 1 through 1,048,576.
    pub max_quads: u32,
    /// Maximum live groups, the base group not counted. Valid from 1 through 65,536.
    pub max_groups: u32,
}

impl SceneLimits {
    /// The default scene capacity.
    pub const DEFAULT: Self = Self {
        max_quads: 131_072,
        max_groups: 4_096,
    };
    const MAX: u32 = 1_048_576;
    const MAX_GROUPS: u32 = 65_536;

    /// Validates the configured capacities.
    ///
    /// # Errors
    ///
    /// Returns a [`SceneLimitsError`] naming `max_quads` when it is outside 1..=1,048,576, or `max_groups` when it is outside
    /// 1..=65,536.
    pub fn validate(self) -> Result<Self, SceneLimitsError> {
        if !(1..=Self::MAX).contains(&self.max_quads) {
            return Err(SceneLimitsError {
                field: "max_quads",
                value: u64::from(self.max_quads),
                min: 1,
                max: u64::from(Self::MAX),
            });
        }
        if !(1..=Self::MAX_GROUPS).contains(&self.max_groups) {
            return Err(SceneLimitsError {
                field: "max_groups",
                value: u64::from(self.max_groups),
                min: 1,
                max: u64::from(Self::MAX_GROUPS),
            });
        }
        Ok(self)
    }
}

impl Default for SceneLimits {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// A scene capacity is outside its supported range.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SceneLimitsError {
    /// The invalid field.
    pub field: &'static str,
    /// The supplied value.
    pub value: u64,
    /// The inclusive minimum.
    pub min: u64,
    /// The inclusive maximum.
    pub max: u64,
}

impl fmt::Display for SceneLimitsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "render.{} is {}, outside {} to {}",
            self.field, self.value, self.min, self.max
        )
    }
}
impl std::error::Error for SceneLimitsError {}

#[derive(Debug)]
pub(crate) struct EditScene {
    registry: RegistryId,
    capacity: u32,
    group_capacity: u32,
    slots: Vec<Slot>,
    free: VecDeque<u32>,
    live: u32,
    /// The group table. Index 0 is the base group: always live, always at the bottom, with no key.
    groups: Vec<GroupSlot>,
    group_free: VecDeque<u32>,
    /// The live group indices in painter order, bottom first; `order[0]` is the base group.
    order: Vec<u32>,
    live_groups: u32,
    /// The group each hit key was first set in.
    hit_owner: HashMap<String, u32>,
    /// Hit rectangles in the scene, as set.
    hit_count: usize,
    /// The tag of each hit key that has one (`set_hit_tag`): published with the key's regions.
    hit_tags: HashMap<String, String>,
}

#[derive(Debug)]
struct Slot {
    generation: u64,
    quad: Option<EditableQuad>,
    previous: Option<u32>,
    next: Option<u32>,
    /// The group the quad is in (an index into the group table).
    group: u32,
}

#[derive(Debug)]
struct GroupSlot {
    generation: u64,
    live: bool,
    visible: bool,
    offset: (f64, f64),
    clip: Option<PointRect>,
    /// The group's own quad order, bottom first.
    head: Option<u32>,
    tail: Option<u32>,
    hits: GroupHits,
}

impl GroupSlot {
    fn fresh(generation: u64) -> Self {
        Self {
            generation,
            live: true,
            visible: true,
            offset: (0.0, 0.0),
            clip: None,
            head: None,
            tail: None,
            hits: GroupHits::default(),
        }
    }
}

#[derive(Debug)]
pub(crate) struct EditableQuad {
    texture: TextureRef<ResourceState>,
    x: f64,
    y: f64,
    width: f64,
    height: f64,
    tint: Tint,
}

/// One quad of a frame being built, with what its group applies to it.
pub(crate) struct VisibleQuad<'a> {
    quad: &'a EditableQuad,
    offset: (f64, f64),
    clip: Option<PointRect>,
}

/// The quads that go into a frame, in painter order: group by group, bottom first, skipping hidden groups; within a group, in the
/// group's own creation order.
pub(crate) struct VisibleQuads<'a> {
    scene: &'a EditScene,
    next_group: usize,
    group: usize,
    current: Option<u32>,
}

impl<'a> Iterator for VisibleQuads<'a> {
    type Item = VisibleQuad<'a>;

    fn next(&mut self) -> Option<Self::Item> {
        loop {
            if let Some(index) = self.current {
                let slot = &self.scene.slots[usize::try_from(index).unwrap_or(usize::MAX)];
                self.current = slot.next;
                let group = &self.scene.groups[self.group];
                return Some(VisibleQuad {
                    quad: slot.quad.as_ref().expect("order links name live slots"),
                    offset: group.offset,
                    clip: group.clip,
                });
            }
            let index =
                usize::try_from(*self.scene.order.get(self.next_group)?).unwrap_or(usize::MAX);
            self.next_group += 1;
            let group = &self.scene.groups[index];
            if group.visible {
                self.group = index;
                self.current = group.head;
            }
        }
    }
}

/// Where a frame quad lands: the visible destination in pixels and the visible source as fractions of the texture. It holds no texture
/// reference, so computing one takes and drops none.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Placement {
    /// Visible destination rectangle in pixels.
    pub(crate) destination: PixelRect,
    /// Visible source rectangle as fractions of the texture.
    pub(crate) source: SourceRect,
}

/// What a test's frame observer runs when a `SceneFrame` is dropped (to ask, for instance, whether the bridge lock is held).
#[cfg(test)]
#[derive(Clone)]
pub(crate) struct FrameDropHook(pub(crate) Arc<dyn Fn() + Send + Sync>);

#[cfg(test)]
impl fmt::Debug for FrameDropHook {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("FrameDropHook(..)")
    }
}

#[cfg(test)]
pub(crate) struct FrameTracker(Arc<AtomicUsize>, Option<FrameDropHook>);

#[cfg(test)]
impl fmt::Debug for FrameTracker {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("FrameTracker")
    }
}

#[cfg(test)]
impl FrameTracker {
    fn new(counter: Arc<AtomicUsize>, hook: Option<FrameDropHook>) -> Self {
        counter.fetch_add(1, Ordering::SeqCst);
        Self(counter, hook)
    }
}

#[cfg(test)]
impl Drop for FrameTracker {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
        if let Some(hook) = &self.1 {
            (hook.0)();
        }
    }
}

mod edit;
mod frame;

pub use frame::{FrameQuad, PlacedFrameQuad, SceneFrame};
