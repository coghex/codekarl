//! Editable scene operations on [`EditScene`]: quads, groups, hit regions, and frame publishing.

use std::collections::{HashMap, VecDeque};

use ck_resources::{RegistryId, ResourceState, TextureRef};

use crate::Tint;
use crate::group::{GroupError, GroupKey, PointRect, in_domain};
use crate::hit::{
    HIT_RECTS_PER_KEY, HIT_RECTS_PER_SCENE, HitError, HitRect, HitRegions, valid_key, valid_tag,
};
use crate::quad::{QuadError, validate_rect};

use super::{
    EditScene, EditableQuad, FrameQuad, GroupSlot, QuadKey, Slot, VisibleQuad, VisibleQuads,
};

impl EditScene {
    pub(crate) fn new(registry: RegistryId, capacity: u32, group_capacity: u32) -> Self {
        Self {
            registry,
            capacity,
            group_capacity,
            slots: Vec::new(),
            free: VecDeque::new(),
            live: 0,
            groups: vec![GroupSlot::fresh(1)],
            group_free: VecDeque::new(),
            order: vec![0],
            live_groups: 0,
            hit_owner: HashMap::new(),
            hit_count: 0,
            hit_tags: HashMap::new(),
        }
    }

    pub(crate) fn len(&self) -> u32 {
        self.live
    }

    /// The live groups, the base group not counted.
    pub(crate) fn group_count(&self) -> u32 {
        self.live_groups
    }

    fn validate_key(&self, key: QuadKey) -> Result<usize, QuadError> {
        if key.registry != self.registry {
            return Err(QuadError::Foreign(key));
        }
        let index = usize::try_from(key.slot).unwrap_or(usize::MAX);
        match self.slots.get(index) {
            Some(slot) if slot.generation == key.generation && slot.quad.is_some() => Ok(index),
            _ => Err(QuadError::Stale(key)),
        }
    }

    /// The index of a live group named by `key`. The base group has no key, so slot 0 is never live to a caller.
    fn validate_group(&self, key: GroupKey) -> Result<usize, GroupError> {
        if key.registry() != self.registry {
            return Err(GroupError::Foreign(key));
        }
        let index = usize::try_from(key.slot()).unwrap_or(usize::MAX);
        match self.groups.get(index) {
            Some(group) if index != 0 && group.live && group.generation == key.generation() => {
                Ok(index)
            }
            _ => Err(GroupError::Stale(key)),
        }
    }

    pub(crate) fn create(
        &mut self,
        texture: TextureRef<ResourceState>,
        x: f64,
        y: f64,
        width: f64,
        height: f64,
        group: Option<GroupKey>,
    ) -> Result<QuadKey, QuadError> {
        validate_rect(x, y, width, height)?;
        let group = match group {
            Some(key) => self.validate_group(key).map_err(QuadError::Group)?,
            None => 0,
        };
        if self.live >= self.capacity {
            return Err(QuadError::Full {
                capacity: self.capacity,
            });
        }
        let index = if let Some(index) = self.free.pop_front() {
            usize::try_from(index).unwrap_or(usize::MAX)
        } else {
            self.slots.try_reserve(1).map_err(|_| QuadError::Full {
                capacity: self.capacity,
            })?;
            self.slots.push(Slot {
                generation: 1,
                quad: None,
                previous: None,
                next: None,
                group: 0,
            });
            self.slots.len() - 1
        };
        let slot_id = u32::try_from(index).expect("scene capacity fits the key slot");
        let previous = self.groups[group].tail;
        self.slots[index].quad = Some(EditableQuad {
            texture,
            x,
            y,
            width,
            height,
            tint: Tint::WHITE,
        });
        self.slots[index].previous = previous;
        self.slots[index].next = None;
        self.slots[index].group = u32::try_from(group).expect("the group table fits u32");
        if let Some(previous) = previous {
            self.slots[usize::try_from(previous).unwrap_or(usize::MAX)].next = Some(slot_id);
        } else {
            self.groups[group].head = Some(slot_id);
        }
        self.groups[group].tail = Some(slot_id);
        self.live += 1;
        Ok(QuadKey::new(
            self.registry,
            slot_id,
            self.slots[index].generation,
        ))
    }

    pub(crate) fn set_position(&mut self, key: QuadKey, x: f64, y: f64) -> Result<(), QuadError> {
        validate_rect(x, y, 1.0, 1.0)?;
        let index = self.validate_key(key)?;
        let quad = self.slots[index]
            .quad
            .as_mut()
            .expect("validated live quad");
        quad.x = x;
        quad.y = y;
        Ok(())
    }

    pub(crate) fn set_tint(&mut self, key: QuadKey, tint: Tint) -> Result<(), QuadError> {
        let index = self.validate_key(key)?;
        self.slots[index]
            .quad
            .as_mut()
            .expect("validated live quad")
            .tint = tint;
        Ok(())
    }

    pub(crate) fn set_rect(
        &mut self,
        key: QuadKey,
        x: f64,
        y: f64,
        width: f64,
        height: f64,
    ) -> Result<(), QuadError> {
        validate_rect(x, y, width, height)?;
        let index = self.validate_key(key)?;
        let quad = self.slots[index]
            .quad
            .as_mut()
            .expect("validated live quad");
        quad.x = x;
        quad.y = y;
        quad.width = width;
        quad.height = height;
        Ok(())
    }

    /// Takes the quad in slot `index` out of its group's order and frees the slot.
    fn remove_quad(&mut self, index: usize, slot_id: u32) -> EditableQuad {
        let group = usize::try_from(self.slots[index].group).unwrap_or(usize::MAX);
        let previous = self.slots[index].previous;
        let next = self.slots[index].next;
        if let Some(previous) = previous {
            self.slots[usize::try_from(previous).unwrap_or(usize::MAX)].next = next;
        } else {
            self.groups[group].head = next;
        }
        if let Some(next) = next {
            self.slots[usize::try_from(next).unwrap_or(usize::MAX)].previous = previous;
        } else {
            self.groups[group].tail = previous;
        }
        let slot = &mut self.slots[index];
        slot.previous = None;
        slot.next = None;
        let removed = slot.quad.take().expect("a live quad");
        self.live -= 1;
        if slot.generation != u64::MAX {
            slot.generation += 1;
            self.free.push_back(slot_id);
        }
        removed
    }

    pub(crate) fn destroy(&mut self, key: QuadKey) -> Result<EditableQuad, QuadError> {
        let index = self.validate_key(key)?;
        Ok(self.remove_quad(index, key.slot))
    }

    // ----- groups -----

    /// Creates an empty, visible group with offset (0, 0) and no clip, on top of all groups.
    pub(crate) fn create_group(&mut self) -> Result<GroupKey, GroupError> {
        if self.live_groups >= self.group_capacity {
            return Err(GroupError::Full {
                capacity: self.group_capacity,
            });
        }
        let index = if let Some(index) = self.group_free.pop_front() {
            let index = usize::try_from(index).unwrap_or(usize::MAX);
            let generation = self.groups[index].generation;
            self.groups[index] = GroupSlot::fresh(generation);
            index
        } else {
            self.groups.try_reserve(1).map_err(|_| GroupError::Full {
                capacity: self.group_capacity,
            })?;
            self.groups.push(GroupSlot::fresh(1));
            self.groups.len() - 1
        };
        let slot = u32::try_from(index).expect("the group capacity fits the key slot");
        self.order.push(slot);
        self.live_groups += 1;
        Ok(GroupKey::new(
            self.registry,
            slot,
            self.groups[index].generation,
        ))
    }

    fn position_of(&self, index: usize) -> usize {
        self.order
            .iter()
            .position(|&entry| usize::try_from(entry).unwrap_or(usize::MAX) == index)
            .expect("a live group is in the order")
    }

    fn slot_of(index: usize) -> u32 {
        u32::try_from(index).expect("the group table fits u32")
    }

    pub(crate) fn raise_group(&mut self, key: GroupKey) -> Result<(), GroupError> {
        let index = self.validate_group(key)?;
        let position = self.position_of(index);
        let entry = self.order.remove(position);
        self.order.push(entry);
        Ok(())
    }

    /// Puts the group just above the base group.
    pub(crate) fn lower_group(&mut self, key: GroupKey) -> Result<(), GroupError> {
        let index = self.validate_group(key)?;
        let position = self.position_of(index);
        let entry = self.order.remove(position);
        self.order.insert(1, entry);
        Ok(())
    }

    /// Puts the listed groups on top in that order (the last topmost), as one edit. Refused, changing nothing, if the list is
    /// empty, names a group twice or names a group that is not live.
    pub(crate) fn raise_groups(&mut self, keys: &[GroupKey]) -> Result<(), GroupError> {
        if keys.is_empty() {
            return Err(GroupError::BadList { reason: "is empty" });
        }
        let mut indices = Vec::with_capacity(keys.len());
        for key in keys {
            indices.push(self.validate_group(*key)?);
        }
        let mut seen = indices.clone();
        seen.sort_unstable();
        if seen.windows(2).any(|pair| pair[0] == pair[1]) {
            return Err(GroupError::BadList {
                reason: "names a group twice",
            });
        }
        self.order
            .retain(|&entry| !indices.contains(&usize::try_from(entry).unwrap_or(usize::MAX)));
        self.order.extend(indices.into_iter().map(Self::slot_of));
        Ok(())
    }

    pub(crate) fn set_group_visible(
        &mut self,
        key: GroupKey,
        visible: bool,
    ) -> Result<(), GroupError> {
        let index = self.validate_group(key)?;
        self.groups[index].visible = visible;
        Ok(())
    }

    /// Sets the group's offset, in whole points inside the point domain. Refused, changing nothing, if a hit rectangle of the group
    /// would leave the domain under it.
    pub(crate) fn set_group_offset(
        &mut self,
        key: GroupKey,
        x: f64,
        y: f64,
    ) -> Result<(), GroupError> {
        let index = self.validate_group(key)?;
        for (field, value) in [("x", x), ("y", y)] {
            if !value.is_finite() {
                return Err(GroupError::NotFinite { field });
            }
            if value.fract() != 0.0 {
                return Err(GroupError::NotIntegral { field });
            }
            in_domain(field, value)?;
        }
        self.groups[index].hits.check_offset(x, y)?;
        self.groups[index].offset = (x, y);
        Ok(())
    }

    /// Sets or removes the group's clip, in absolute window points.
    pub(crate) fn set_group_clip(
        &mut self,
        key: GroupKey,
        clip: Option<PointRect>,
    ) -> Result<(), GroupError> {
        let index = self.validate_group(key)?;
        if let Some(clip) = clip {
            clip.check()?;
        }
        self.groups[index].clip = clip;
        Ok(())
    }

    /// Destroys the group, its quads (returned, to be dropped by the caller) and its hit keys.
    pub(crate) fn destroy_group(&mut self, key: GroupKey) -> Result<Vec<EditableQuad>, GroupError> {
        let index = self.validate_group(key)?;
        let mut removed = Vec::new();
        while let Some(head) = self.groups[index].head {
            removed.push(self.remove_quad(usize::try_from(head).unwrap_or(usize::MAX), head));
        }
        self.hit_count -= self.groups[index].hits.rect_count();
        for name in self.groups[index].hits.names() {
            self.hit_owner.remove(name);
            self.hit_tags.remove(name);
        }
        let generation = self.groups[index].generation;
        self.groups[index] = GroupSlot::fresh(generation);
        self.groups[index].live = false;
        if generation != u64::MAX {
            self.groups[index].generation = generation + 1;
            self.group_free.push_back(key.slot());
        }
        let position = self.position_of(index);
        self.order.remove(position);
        self.live_groups -= 1;
        Ok(removed)
    }

    // ----- hit regions -----

    /// Replaces or removes one hit key. `group` is the group the key belongs to (the base group if none); a key keeps the group it was
    /// first set in. Everything is validated before anything changes; `Ok(true)` when something changed.
    pub(crate) fn set_hit(
        &mut self,
        key: &str,
        rects: Option<Vec<PointRect>>,
        group: Option<GroupKey>,
    ) -> Result<bool, HitError> {
        if !valid_key(key) {
            return Err(HitError::BadKey);
        }
        let named = match group {
            Some(group) => Some(self.validate_group(group).map_err(HitError::Group)?),
            None => None,
        };
        let owner = self.hit_owner.get(key).copied();
        let owner = owner.map(|owner| usize::try_from(owner).unwrap_or(usize::MAX));
        let Some(rects) = rects else {
            // Removing needs no group; a group that is named must be the key's own.
            let Some(owner) = owner else {
                return Ok(false);
            };
            if named.is_some_and(|named| named != owner) {
                return Err(HitError::GroupMismatch);
            }
            self.hit_count -= self.groups[owner].hits.remove(key);
            self.hit_owner.remove(key);
            self.hit_tags.remove(key);
            return Ok(true);
        };
        let target = named.unwrap_or(0);
        if owner.is_some_and(|owner| owner != target) {
            return Err(HitError::GroupMismatch);
        }
        if !(1..=HIT_RECTS_PER_KEY).contains(&rects.len()) {
            return Err(HitError::BadRectCount { count: rects.len() });
        }
        let (dx, dy) = self.groups[target].offset;
        for rect in &rects {
            rect.check().map_err(HitError::Group)?;
            // The rectangle must keep an extent in pointer units as set, as before groups existed.
            HitRect::from_points(rect.x, rect.y, rect.width, rect.height)?;
            rect.translated(dx, dy)
                .check_edges()
                .map_err(HitError::Group)?;
        }
        let prior = self.groups[target]
            .hits
            .rects(key)
            .map_or(0, <[PointRect]>::len);
        let count = self.hit_count - prior + rects.len();
        if count > HIT_RECTS_PER_SCENE {
            return Err(HitError::SceneFull { count });
        }
        self.hit_count = count;
        self.groups[target].hits.replace(key, rects);
        self.hit_owner.insert(key.to_owned(), Self::slot_of(target));
        Ok(true)
    }

    /// Gives the hit key `key` a tag, or takes its tag away with `None`: an opaque label published with the key's regions, which the pointer
    /// router copies into the button events it routes to them. The key must have rectangles. `Ok(true)` when something changed.
    pub(crate) fn set_hit_tag(&mut self, key: &str, tag: Option<&str>) -> Result<bool, HitError> {
        if let Some(tag) = tag
            && !valid_tag(tag)
        {
            return Err(HitError::BadTag);
        }
        if !self.hit_owner.contains_key(key) {
            return Err(HitError::UnknownKey);
        }
        let changed = match tag {
            Some(tag) => {
                self.hit_tags
                    .insert(key.to_owned(), tag.to_owned())
                    .as_deref()
                    != Some(tag)
            }
            None => self.hit_tags.remove(key).is_some(),
        };
        Ok(changed)
    }

    /// The hit regions to publish: group by group in painter order, a hidden group publishing none.
    pub(crate) fn publish_hits(&self) -> HitRegions {
        let mut regions = Vec::with_capacity(self.hit_count);
        for &index in &self.order {
            let group = &self.groups[usize::try_from(index).unwrap_or(usize::MAX)];
            if group.visible {
                group.hits.publish_into(
                    &mut regions,
                    &self.hit_tags,
                    group.offset.0,
                    group.offset.1,
                    group.clip,
                );
            }
        }
        HitRegions::from_regions(regions)
    }

    // ----- frames -----

    /// The quads of the next frame, in painter order.
    pub(crate) fn visible_quads(&self) -> VisibleQuads<'_> {
        VisibleQuads {
            scene: self,
            next_group: 0,
            group: 0,
            current: None,
        }
    }

    pub(crate) fn build(&self, target: &mut Vec<FrameQuad>) {
        self.build_from(self.visible_quads(), target);
    }

    /// Builds the frame from `quads` (the walk of [`EditScene::visible_quads`], or a test's wrapper around it): each quad is
    /// translated by its group's offset and keeps its group's clip.
    pub(crate) fn build_from<'a>(
        &self,
        quads: impl Iterator<Item = VisibleQuad<'a>>,
        target: &mut Vec<FrameQuad>,
    ) {
        target.clear();
        target.reserve(usize::try_from(self.live).unwrap_or(usize::MAX));
        for visible in quads {
            target.push(FrameQuad {
                texture: visible.quad.texture.clone(),
                x: visible.quad.x + visible.offset.0,
                y: visible.quad.y + visible.offset.1,
                width: visible.quad.width,
                height: visible.quad.height,
                clip: visible.clip,
                tint: visible.quad.tint,
            });
        }
    }
}

#[cfg(test)]
impl EditScene {
    pub(crate) fn force_generation(&mut self, slot: u32, generation: u64) -> QuadKey {
        let entry = &mut self.slots[usize::try_from(slot).unwrap_or(usize::MAX)];
        entry.generation = generation;
        QuadKey::new(self.registry, slot, generation)
    }
}
