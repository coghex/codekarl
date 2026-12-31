//! [`TopLayerWriter`] and [`SceneWriter`] scene-editing and publication methods.

use std::sync::Arc;

use ck_resources::{ResourceState, TextureRef};

use crate::group::{GroupError, GroupKey, PointRect};
use crate::hit::HitError;
use crate::quad::{Quad, QuadError};
use crate::scene::{FrameQuad, QuadKey, SceneFrame};

#[cfg(test)]
use super::BuildProbe;
use super::{Displaced, Phase, SceneWriter, TopLayerWriter};

impl TopLayerWriter {
    /// Creates a quad on top of the current top-layer quads.
    ///
    /// # Errors
    ///
    /// Returns `QuadError` if geometry is invalid, the top layer is full, or the texture reference is invalid.
    pub fn create_quad(
        &mut self,
        texture: TextureRef<ResourceState>,
        x: f64,
        y: f64,
        width: f64,
        height: f64,
    ) -> Result<QuadKey, QuadError> {
        self.inner.create_quad(texture, x, y, width, height)
    }
    /// Creates a quad in the requested top-layer group.
    ///
    /// # Errors
    ///
    /// Returns `QuadError` if geometry is invalid, the group is unusable, or the top layer is full.
    pub fn create_quad_in(
        &mut self,
        group: Option<GroupKey>,
        texture: TextureRef<ResourceState>,
        x: f64,
        y: f64,
        width: f64,
        height: f64,
    ) -> Result<QuadKey, QuadError> {
        self.inner
            .create_quad_in(group, texture, x, y, width, height)
    }
    /// Creates an empty visible group above the current groups.
    ///
    /// # Errors
    ///
    /// Returns [`GroupError::Full`] when all 16 top-layer groups are in use.
    pub fn create_group(&mut self) -> Result<GroupKey, GroupError> {
        self.inner.create_group()
    }
    /// Raises a group above the other groups.
    ///
    /// # Errors
    ///
    /// Returns `GroupError` for a stale or foreign group key.
    pub fn raise_group(&mut self, key: GroupKey) -> Result<(), GroupError> {
        self.inner.raise_group(key)
    }
    /// Lowers a group directly above the base group.
    ///
    /// # Errors
    ///
    /// Returns `GroupError` for a stale or foreign group key.
    pub fn lower_group(&mut self, key: GroupKey) -> Result<(), GroupError> {
        self.inner.lower_group(key)
    }
    /// Raises the listed groups in the given order.
    ///
    /// # Errors
    ///
    /// Returns `GroupError` if the list is invalid or names a group that is not live.
    pub fn raise_groups(&mut self, keys: &[GroupKey]) -> Result<(), GroupError> {
        self.inner.raise_groups(keys)
    }
    /// Shows or hides a group.
    ///
    /// # Errors
    ///
    /// Returns `GroupError` for a stale or foreign group key.
    pub fn set_group_visible(&mut self, key: GroupKey, visible: bool) -> Result<(), GroupError> {
        self.inner.set_group_visible(key, visible)
    }
    /// Sets a group offset in window points.
    ///
    /// # Errors
    ///
    /// Returns `GroupError` for an invalid key or offset.
    pub fn set_group_offset(&mut self, key: GroupKey, x: f64, y: f64) -> Result<(), GroupError> {
        self.inner.set_group_offset(key, x, y)
    }
    /// Sets or clears a group clip in window points.
    ///
    /// # Errors
    ///
    /// Returns `GroupError` for a stale key or invalid clip.
    pub fn set_group_clip(
        &mut self,
        key: GroupKey,
        clip: Option<PointRect>,
    ) -> Result<(), GroupError> {
        self.inner.set_group_clip(key, clip)
    }
    /// Destroys a group and its quads.
    ///
    /// # Errors
    ///
    /// Returns `GroupError` for a stale or foreign group key.
    pub fn destroy_group(&mut self, key: GroupKey) -> Result<(), GroupError> {
        self.inner.destroy_group(key)
    }
    /// Returns the number of non-base groups.
    pub fn group_count(&self) -> u32 {
        self.inner.group_count()
    }
    /// Moves a quad without changing its order or texture.
    ///
    /// # Errors
    ///
    /// Returns `QuadError` for an invalid key or non-finite coordinates.
    pub fn set_position(&mut self, key: QuadKey, x: f64, y: f64) -> Result<(), QuadError> {
        self.inner.set_position(key, x, y)
    }
    /// Sets a quad tint.
    ///
    /// # Errors
    ///
    /// Returns `QuadError` for a foreign or stale quad key.
    pub fn set_tint(&mut self, key: QuadKey, tint: crate::Tint) -> Result<(), QuadError> {
        self.inner.set_tint(key, tint)
    }
    /// Changes a quad rectangle.
    ///
    /// # Errors
    ///
    /// Returns `QuadError` for an invalid key or invalid geometry.
    pub fn set_rect(
        &mut self,
        key: QuadKey,
        x: f64,
        y: f64,
        width: f64,
        height: f64,
    ) -> Result<(), QuadError> {
        self.inner.set_rect(key, x, y, width, height)
    }
    /// Destroys a quad.
    ///
    /// # Errors
    ///
    /// Returns `QuadError` if the key is foreign or stale.
    pub fn destroy_quad(&mut self, key: QuadKey) -> Result<(), QuadError> {
        self.inner.destroy_quad(key)
    }
    /// Returns the number of live quads.
    pub fn quad_count(&self) -> u32 {
        self.inner.quad_count()
    }
    /// Publishes one frame if the top layer changed.
    pub fn publish(&mut self) -> bool {
        self.inner.publish()
    }
    /// Returns whether writes are now discarded.
    pub fn is_ended(&self) -> bool {
        self.inner.is_ended()
    }
}

impl SceneWriter {
    /// Replaces or removes one ordered pointer hit key in the next scene publication.
    ///
    /// `group` is the group the key belongs to, or the base group when `None`; a key keeps the group it was first set in, and
    /// removing it needs no group (a group that is named must be the key's own). The rectangles are in window points: each must be
    /// finite, have a positive size and keep an extent in pointer units, and every edge, as set and as translated by the group's
    /// current offset, must lie in the point domain ([`crate::POINT_DOMAIN`]). Nothing changes on a refusal.
    ///
    /// # Errors
    ///
    /// Returns a [`HitError`] if the key, the group, a rectangle, the rectangle count or the resulting scene cap is invalid.
    pub fn set_hit(
        &mut self,
        key: &str,
        rects: Option<Vec<PointRect>>,
        group: Option<GroupKey>,
    ) -> Result<(), HitError> {
        if self.edits.set_hit(key, rects, group)? {
            self.dirty.set(true);
        }
        Ok(())
    }

    /// Gives the hit key `key` a tag (or none with `None`), published with its regions and copied by the pointer router into the button
    /// events it routes to them. The key must have rectangles and the tag is 1 to 128 ASCII graphic characters (0x21-0x7e, so no spaces),
    /// the rule [`valid_tag`](crate::valid_tag) enforces; nothing changes on a refusal.
    ///
    /// # Errors
    ///
    /// Returns a [`HitError`] if the tag is invalid or the key has no rectangles.
    pub fn set_hit_tag(&mut self, key: &str, tag: Option<&str>) -> Result<(), HitError> {
        if self.edits.set_hit_tag(key, tag)? {
            self.dirty.set(true);
        }
        Ok(())
    }

    /// Sets the one quad, replacing any earlier one.
    pub fn set_quad(&self, quad: Quad) {
        self.bridge.write(Some(quad));
    }

    /// Removes the quad. With none, it changes nothing (and is counted like any write).
    pub fn clear_quad(&self) {
        self.bridge.write(None);
    }

    /// Sets the one compatibility quad below every persistent scene quad, replacing the previous compatibility entry.
    ///
    /// # Errors
    ///
    /// Returns `QuadError` when the rectangle is invalid. The existing compatibility entry is unchanged on error.
    pub fn set_compat(
        &self,
        texture: TextureRef<ResourceState>,
        x: f64,
        y: f64,
        width: f64,
        height: f64,
    ) -> Result<(), QuadError> {
        crate::quad::validate_rect(x, y, width, height)?;
        let replacement = FrameQuad {
            texture,
            x,
            y,
            width,
            height,
            clip: None,
            tint: crate::Tint::WHITE,
        };
        let displaced;
        {
            let mut state = self.bridge.lock();
            state.counts.accepted += 1;
            if state.phase == Phase::Ended {
                state.counts.discarded += 1;
                displaced = Some(replacement);
            } else {
                displaced = self.compat.replace(Some(replacement));
                self.dirty.set(true);
            }
        }
        drop(displaced);
        Ok(())
    }

    /// Removes only the compatibility quad. Persistent frame quads keep their order and contents.
    pub fn clear_compat(&self) {
        let displaced;
        {
            let mut state = self.bridge.lock();
            state.counts.accepted += 1;
            if state.phase == Phase::Ended {
                state.counts.discarded += 1;
                displaced = None;
            } else {
                displaced = self.compat.replace(None);
                if displaced.is_some() {
                    self.dirty.set(true);
                }
            }
        }
        drop(displaced);
    }

    /// Whether the bridge has ended: a write is then discarded and counted. A caller that does slow work before it writes
    /// (the legacy lane's synchronous decode) reads this to skip admitting what would be discarded; the writer checks again
    /// when it installs.
    #[must_use]
    pub fn is_ended(&self) -> bool {
        self.bridge.phase() == Phase::Ended
    }

    /// Counts a legacy call that was validated and discarded after the bridge or service ended.
    pub(crate) fn count_discarded_compat_write(&self) {
        let mut state = self.bridge.lock();
        state.counts.accepted += 1;
        state.counts.discarded += 1;
    }

    /// Creates a persistent quad on top of all currently live quads.
    ///
    /// # Errors
    ///
    /// Returns `QuadError` if geometry is invalid, the scene is full, or the texture reference is invalid.
    pub fn create_quad(
        &mut self,
        texture: TextureRef<ResourceState>,
        x: f64,
        y: f64,
        width: f64,
        height: f64,
    ) -> Result<QuadKey, QuadError> {
        let key = self.edits.create(texture, x, y, width, height, None)?;
        self.dirty.set(true);
        Ok(key)
    }

    /// Creates a persistent quad on top of the quads of `group` (the base group when `None`), in that group's own order.
    ///
    /// # Errors
    ///
    /// Returns `QuadError` if geometry is invalid, the group is not usable or the scene is full.
    pub fn create_quad_in(
        &mut self,
        group: Option<GroupKey>,
        texture: TextureRef<ResourceState>,
        x: f64,
        y: f64,
        width: f64,
        height: f64,
    ) -> Result<QuadKey, QuadError> {
        let key = self.edits.create(texture, x, y, width, height, group)?;
        self.dirty.set(true);
        Ok(key)
    }

    /// Creates an empty, visible group with offset (0, 0) and no clip, on top of all groups.
    ///
    /// # Errors
    ///
    /// [`GroupError::Full`] when the scene already has `max_groups` groups.
    pub fn create_group(&mut self) -> Result<GroupKey, GroupError> {
        let key = self.edits.create_group()?;
        self.dirty.set(true);
        Ok(key)
    }

    /// Puts the group on top of all groups.
    ///
    /// # Errors
    ///
    /// [`GroupError`] for a stale or foreign key.
    pub fn raise_group(&mut self, key: GroupKey) -> Result<(), GroupError> {
        self.edits.raise_group(key)?;
        self.dirty.set(true);
        Ok(())
    }

    /// Puts the group just above the base group.
    ///
    /// # Errors
    ///
    /// [`GroupError`] for a stale or foreign key.
    pub fn lower_group(&mut self, key: GroupKey) -> Result<(), GroupError> {
        self.edits.lower_group(key)?;
        self.dirty.set(true);
        Ok(())
    }

    /// Puts the listed groups on top in that order (the last topmost), as one edit.
    ///
    /// # Errors
    ///
    /// [`GroupError`] if the list is empty, names a group twice or names a group that is not live; nothing changes.
    pub fn raise_groups(&mut self, keys: &[GroupKey]) -> Result<(), GroupError> {
        self.edits.raise_groups(keys)?;
        self.dirty.set(true);
        Ok(())
    }

    /// Shows or hides a group. A hidden group's quads keep their order, offset and clip but are left out of the frame.
    ///
    /// # Errors
    ///
    /// [`GroupError`] for a stale or foreign key.
    pub fn set_group_visible(&mut self, key: GroupKey, visible: bool) -> Result<(), GroupError> {
        self.edits.set_group_visible(key, visible)?;
        self.dirty.set(true);
        Ok(())
    }

    /// Moves a group by a whole number of points: every quad of the group is translated by it when a frame is built.
    ///
    /// # Errors
    ///
    /// [`GroupError`] for a stale key, an offset that is not finite, whole and inside the point domain, or an offset that would move
    /// a hit rectangle of the group outside it.
    pub fn set_group_offset(&mut self, key: GroupKey, x: f64, y: f64) -> Result<(), GroupError> {
        self.edits.set_group_offset(key, x, y)?;
        self.dirty.set(true);
        Ok(())
    }

    /// Sets or removes a group's clip, a rectangle in absolute window points (the offset does not move it).
    ///
    /// # Errors
    ///
    /// [`GroupError`] for a stale key or a rectangle that is not finite, positive in size and inside the point domain.
    pub fn set_group_clip(
        &mut self,
        key: GroupKey,
        clip: Option<PointRect>,
    ) -> Result<(), GroupError> {
        self.edits.set_group_clip(key, clip)?;
        self.dirty.set(true);
        Ok(())
    }

    /// Destroys a group, all its quads (their texture references are dropped on this writer thread) and all its hit keys.
    ///
    /// # Errors
    ///
    /// [`GroupError`] for a stale or foreign key.
    pub fn destroy_group(&mut self, key: GroupKey) -> Result<(), GroupError> {
        let removed = self.edits.destroy_group(key)?;
        self.dirty.set(true);
        drop(removed);
        Ok(())
    }

    /// The number of live groups, the base group not counted.
    #[must_use]
    pub fn group_count(&self) -> u32 {
        self.edits.group_count()
    }

    /// Moves a live quad without changing its painter order or texture.
    ///
    /// # Errors
    ///
    /// Returns `QuadError` for an invalid key or non-finite coordinates.
    pub fn set_position(&mut self, key: QuadKey, x: f64, y: f64) -> Result<(), QuadError> {
        self.edits.set_position(key, x, y)?;
        self.dirty.set(true);
        Ok(())
    }

    /// Sets a live quad's premultiplied RGBA8 tint without changing its order, texture or geometry.
    ///
    /// # Errors
    ///
    /// Returns `QuadError` for a foreign or stale key.
    pub fn set_tint(&mut self, key: QuadKey, tint: crate::Tint) -> Result<(), QuadError> {
        self.edits.set_tint(key, tint)?;
        self.dirty.set(true);
        Ok(())
    }

    /// Changes a live quad's rectangle atomically without changing its order or texture.
    ///
    /// # Errors
    ///
    /// Returns `QuadError` for an invalid key or invalid geometry.
    pub fn set_rect(
        &mut self,
        key: QuadKey,
        x: f64,
        y: f64,
        width: f64,
        height: f64,
    ) -> Result<(), QuadError> {
        self.edits.set_rect(key, x, y, width, height)?;
        self.dirty.set(true);
        Ok(())
    }

    /// Destroys a live quad and drops its editable texture reference on this writer thread.
    ///
    /// # Errors
    ///
    /// Returns `QuadError` if the key is foreign or stale.
    pub fn destroy_quad(&mut self, key: QuadKey) -> Result<(), QuadError> {
        let removed = self.edits.destroy(key)?;
        self.dirty.set(true);
        drop(removed);
        Ok(())
    }

    /// The number of live editable quads.
    #[must_use]
    pub fn quad_count(&self) -> u32 {
        self.edits.len()
    }

    /// Publishes one immutable frame when the scene changed; returns false when unchanged or ended.
    pub fn publish(&mut self) -> bool {
        if !self.dirty.get() {
            return false;
        }
        {
            let mut state = self.bridge.lock();
            if state.phase == Phase::Ended {
                state.counts.publication_discarded += 1;
                return false;
            }
        }

        self.edits.build(&mut self.spare);
        let hit_regions = (!self.top).then(|| Arc::new(self.edits.publish_hits()));
        let next_number = self.frame_number.saturating_add(1);
        let frame = Arc::new(SceneFrame::new(
            next_number,
            if self.top {
                None
            } else {
                self.compat.borrow().clone()
            },
            std::mem::take(&mut self.spare),
            #[cfg(test)]
            Arc::clone(&self.frame_counter),
            #[cfg(test)]
            self.frame_drop_hook.clone(),
        ));
        #[cfg(test)]
        if let Some(probe) = &self.build_probe {
            (probe.0)();
        }
        let mut displaced = Displaced::default();
        let accepted = {
            let mut state = self.bridge.lock();
            if state.phase == Phase::Ended {
                state.counts.publication_discarded += 1;
                displaced.frame = Some(frame);
                false
            } else {
                displaced.frame = if self.top {
                    state.top_frame.replace(Arc::clone(&frame))
                } else {
                    state.frame.replace(Arc::clone(&frame))
                };
                if let Some(hit_regions) = hit_regions {
                    displaced.hit_regions = state.hit_regions.replace(hit_regions);
                }
                state.generation += 1;
                state.counts.published += 1;
                displaced.snapshot = state.publish();
                true
            }
        };

        // Drop replaced snapshots and frames after releasing the bridge lock. If this was the last frame holder,
        // reclaim its vector for the next build; clearing it drops texture pins on the writer thread.
        drop(displaced.snapshot.take());
        drop(displaced.hit_regions.take());
        if let Some(old) = displaced.frame.take() {
            match Arc::try_unwrap(old) {
                Ok(old) => {
                    let (compat, mut quads) = old.into_parts();
                    drop(compat);
                    quads.clear();
                    self.spare = quads;
                }
                Err(shared) => drop(shared),
            }
        }
        if accepted {
            self.frame_number = next_number;
            self.dirty.set(false);
        }
        accepted
    }
}

#[cfg(test)]
impl SceneWriter {
    pub(crate) fn set_build_probe(&mut self, probe: impl Fn() + Send + Sync + 'static) {
        self.build_probe = Some(BuildProbe(Arc::new(probe)));
    }

    /// Runs `hook` whenever a frame this writer builds is dropped (tests only).
    pub(crate) fn set_frame_drop_hook(&mut self, hook: impl Fn() + Send + Sync + 'static) {
        self.frame_drop_hook = Some(crate::scene::FrameDropHook(Arc::new(hook)));
    }

    pub(crate) fn spare_capacity(&self) -> usize {
        self.spare.capacity()
    }

    pub(crate) fn force_generation(&mut self, key: QuadKey, generation: u64) -> QuadKey {
        self.edits.force_generation(key.slot(), generation)
    }
}
