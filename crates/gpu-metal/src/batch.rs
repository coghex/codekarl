//! Building a scene frame's instances and batches (milestone 5, issue 5b-1; design §8.1, §13.1).
//!
//! Everything here is plain data and plain Rust, so it is tested without a device: [`build_scene`] asks a
//! [`MetalSceneSource`] for its quads in painter order, validates each, resolves its key to a texture handle through
//! a caller-supplied function (the frame ticket in production), writes one [`InstanceRecord`] per drawn quad and groups
//! **adjacent** instances with the same texture into one [`Batch`]. Nothing is sorted by texture (a textured alpha scene
//! cannot generally be sorted by texture), and the cost is one validation, one map lookup and one 48-byte write per
//! quad: O(drawn quads), with no scan of the loaded textures.

use std::collections::HashMap;
use std::ffi::c_void;
use std::hash::{BuildHasher, Hash};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::frame::{InstanceRole, MetalInstance, MetalSceneSource};
use crate::quad::DestinationRect;

/// The bytes of one instance in the instance buffer (`InstanceData` in `quad.metal`).
pub(crate) const INSTANCE_STRIDE: usize = size_of::<InstanceRecord>();

/// One instance as the instanced vertex function reads it: the destination rectangle in drawable pixels and the visible
/// part of the texture as fractions of it, each `[left, top, right, bottom]`, then the backend-private texture index (the
/// native slot of the image in the bindless table, slot 0 being the checker), its tint in the first former padding word, and two
/// words of padding. The record remains **48 bytes**: `InstanceData` in `quad.metal` has two `float4` and a `uint4`, so the
/// shader's stride is the `float4` alignment.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct InstanceRecord {
    pub(crate) destination: [f32; 4],
    pub(crate) source: [f32; 4],
    /// The index into the bindless table (ignored by the ordinary path).
    pub(crate) slot: u32,
    /// Premultiplied RGBA8 tint in the first word of the existing uint4.
    pub(crate) tint: [u8; 4],
    pub(crate) padding: [u32; 2],
}

/// One instanced draw: the instances `first..first + count` of the buffer, all with `texture`. A null `texture` is the
/// checker (`CKPrBatch` in `presenter.h`). In the bindless path a batch is a **run** of instances that share the pipeline,
/// the clip and the filter (all of a scene's): its `texture` is null and each instance selects its own image by its slot.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Batch {
    pub(crate) texture: *mut c_void,
    pub(crate) first: u32,
    pub(crate) count: u32,
}

/// What building one frame did, as the latest value and (in [`SceneStats`](crate::SceneStats)) the peak.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FrameCounters {
    /// Instances written, and drawn: the quads of the frame, in painter order.
    pub instances: u64,
    /// Instanced draw calls (one per batch).
    pub batches: u64,
    /// Texture binds (one per batch).
    pub texture_binds: u64,
    /// Instances whose key resolved to a shown revision.
    pub resolved: u64,
    /// Instances drawn with the checker (their key has nothing shown yet).
    pub checker: u64,
    /// Instances the presenter rejected as invalid (not finite, outside 0 to 1, or empty); they took no slot.
    pub skipped: u64,
    /// Valid scene or top-layer instances beyond their respective limits, plus any instances beyond buffer capacity.
    pub dropped: u64,
    /// Instances whose native slot was outside the pinned table (bindless path): never written, never drawn, counted here.
    pub slot_skipped: u64,
    /// Distinct revisions this frame pinned.
    pub pinned: u64,
    /// Microseconds spent building the frame's draw list (placing, resolving and writing the instances).
    pub build_micros: u64,
    /// Microseconds spent building and encoding the frame (the draw list included).
    pub micros: u64,
}

impl FrameCounters {
    /// Each counter's larger value.
    #[must_use]
    pub fn max(self, other: Self) -> Self {
        Self {
            instances: self.instances.max(other.instances),
            batches: self.batches.max(other.batches),
            texture_binds: self.texture_binds.max(other.texture_binds),
            resolved: self.resolved.max(other.resolved),
            checker: self.checker.max(other.checker),
            skipped: self.skipped.max(other.skipped),
            dropped: self.dropped.max(other.dropped),
            slot_skipped: self.slot_skipped.max(other.slot_skipped),
            pinned: self.pinned.max(other.pinned),
            build_micros: self.build_micros.max(other.build_micros),
            micros: self.micros.max(other.micros),
        }
    }
}

/// A key resolved for a frame: the texture handle (the ordinary path binds it; null in the bindless path, which pins no
/// revision) and its native slot in the pinned table (the bindless path writes it into the instance).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Resolved {
    pub(crate) handle: *mut c_void,
    pub(crate) slot: u32,
}

/// How a frame's instances become draws.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Layout {
    /// CK-116's ordinary path: adjacent instances with the same texture share a batch, each batch binds its texture.
    Ordinary,
    /// The bindless path: one run for every instance (texture identity never splits a draw), each instance carrying its slot.
    Bindless {
        /// The entry count of the pinned table: a slot at or beyond it is never written (counted, skipped).
        texture_slots: u32,
        /// The most instances one draw takes. A run is split only where this requires it, in order, so painter order holds.
        /// Named limits are the instance buffer's capacity (which `capacity` already bounds) and, in tests, an injected
        /// smaller value; Metal documents no smaller `instanceCount` limit than `u32` for this device family.
        chunk: u32,
        /// Tests only: the `n`-th drawn instance's slot is replaced by one past the table (a forced out-of-range slot).
        force_out_of_range_at: Option<usize>,
    },
}

/// What the compatibility quad (the first instance of role [`InstanceRole::Compat`]) is drawn with, decided by the caller
/// that can resolve textures through the frame's ticket.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum CompatDecision {
    /// Draw it with this texture, at this rectangle and source: the current image, or the held one with the rectangle it was
    /// drawn at.
    Draw {
        texture: *mut c_void,
        destination: DestinationRect,
        source: [f32; 4],
    },
    /// [`Draw`](Self::Draw) in the bindless path: the image is named by its slot in the pinned table, not by a handle.
    DrawSlot {
        slot: u32,
        destination: DestinationRect,
        source: [f32; 4],
    },
    /// Draw nothing for it: the current image resolved and is placed to nothing, or there is no image and none was drawn.
    Skip,
    /// Neither the current image nor a held one resolves: the frame is not drawn (the initial gate).
    Gate,
}

/// The checker's source rectangle: the whole texture.
const WHOLE: [f32; 4] = [0.0, 0.0, 1.0, 1.0];

/// A drawable pixel coordinate as the shader reads it.
#[expect(
    clippy::cast_precision_loss,
    reason = "drawable pixel coordinates are far below 2^24, where i32 to f32 is exact"
)]
fn pixel(value: i32) -> f32 {
    value as f32
}

/// What building one frame came to.
pub(crate) struct Built {
    pub(crate) counters: FrameCounters,
    /// The initial gate: the compatibility quad had no image to draw and no earlier one was held, so the frame must not be
    /// drawn (what was written is abandoned).
    pub(crate) gated: bool,
}

/// The instances and batches a frame build writes: one slot per drawn instance, runs of adjacent equal textures sharing a
/// batch.
struct Output<'a> {
    write: &'a mut dyn FnMut(usize, InstanceRecord),
    batches: &'a mut Vec<Batch>,
    capacity: usize,
    written: usize,
    counters: FrameCounters,
    layout: Layout,
    /// The drawn instances so far (the forced out-of-range hook counts them).
    drawn: usize,
}

impl Output<'_> {
    /// Stores one drawn instance (the caller checked the capacity). In the bindless path the slot is bounds-checked first:
    /// one at or beyond the table's entry count is never written (it takes no capacity), is counted in `slot_skipped`, and
    /// is a debug assertion unless a test forced it.
    fn push(
        &mut self,
        handle: *mut c_void,
        slot: u32,
        visible: [f32; 4],
        destination: DestinationRect,
        tint: [u8; 4],
    ) {
        let mut slot = slot;
        if let Layout::Bindless {
            texture_slots,
            force_out_of_range_at,
            ..
        } = self.layout
        {
            let forced = force_out_of_range_at == Some(self.drawn);
            self.drawn += 1;
            if forced {
                slot = texture_slots;
            }
            if slot >= texture_slots {
                debug_assert!(
                    forced,
                    "the slot {slot} is outside the table of {texture_slots}"
                );
                self.counters.slot_skipped += 1;
                return;
            }
        }
        (self.write)(
            self.written,
            InstanceRecord {
                destination: [
                    pixel(destination.left),
                    pixel(destination.top),
                    pixel(destination.right),
                    pixel(destination.bottom),
                ],
                source: visible,
                slot,
                tint,
                padding: [0; 2],
            },
        );
        let index = u32::try_from(self.written).unwrap_or(u32::MAX);
        match (self.layout, self.batches.last_mut()) {
            // The bindless run grows until the named limit, then a new run starts right after it.
            (Layout::Bindless { chunk, .. }, Some(last)) if last.count < chunk.max(1) => {
                last.count += 1;
            }
            (Layout::Ordinary, Some(last)) if last.texture == handle => last.count += 1,
            _ => self.batches.push(Batch {
                texture: if matches!(self.layout, Layout::Ordinary) {
                    handle
                } else {
                    std::ptr::null_mut()
                },
                first: index,
                count: 1,
            }),
        }
        self.written += 1;
    }

    /// Applies the compatibility decision. `true` when the frame is gated. A drawn compatibility image counts as resolved and
    /// pinned; it takes a slot like any instance.
    fn compat(&mut self, decision: CompatDecision) -> bool {
        match decision {
            CompatDecision::Draw {
                texture,
                destination,
                source,
            } => {
                if self.written >= self.capacity {
                    self.counters.dropped += 1;
                } else {
                    self.counters.resolved += 1;
                    self.counters.pinned += 1;
                    self.push(texture, 0, source, destination, [255; 4]);
                }
                false
            }
            CompatDecision::DrawSlot {
                slot,
                destination,
                source,
            } => {
                // The bindless path pins no revision: the table epoch alone keeps the image alive.
                if self.written >= self.capacity {
                    self.counters.dropped += 1;
                } else {
                    self.counters.resolved += 1;
                    self.push(std::ptr::null_mut(), slot, source, destination, [255; 4]);
                }
                false
            }
            CompatDecision::Skip => false,
            CompatDecision::Gate => true,
        }
    }
}

/// Builds one frame: `write(slot, record)` stores each drawn instance (slots `0..capacity`), `batches` receives the draws,
/// and the counters are returned. `resolve` maps a key to its texture handle, or `None` for the checker; `resolved` is the
/// per-frame cache (cleared here, its allocation reused). The compatibility quad is never drawn with the checker: `compat`
/// decides what it is drawn with. It is asked for the compatibility instance (emitted first, below every scene quad), and
/// once with `None` when the frame has a compatibility entry (`compat_expected`) that placed to nothing, before the first
/// scene quad, so a held image is still drawn while the replacement is pending.
#[cfg(test)]
#[expect(
    clippy::too_many_arguments,
    reason = "the source, the size and capacity, the writer, the two resolvers, the cache and the batches the frame needs"
)]
pub(crate) fn build_scene<K: Copy + Eq + Hash>(
    source: &dyn MetalSceneSource<K>,
    size: (u32, u32),
    capacity: usize,
    write: &mut dyn FnMut(usize, InstanceRecord),
    resolve: &mut dyn FnMut(K) -> Option<*mut c_void>,
    compat_expected: bool,
    compat: &mut dyn FnMut(Option<&MetalInstance<K>>) -> CompatDecision,
    resolved: &mut HashMap<K, Option<*mut c_void>>,
    batches: &mut Vec<Batch>,
) -> Built {
    let mut cache = HashMap::new();
    let built = build_scene_in(
        Layout::Ordinary,
        source,
        size,
        capacity,
        write,
        &mut |key| resolve(key).map(|handle| Resolved { handle, slot: 0 }),
        compat_expected,
        compat,
        &mut cache,
        batches,
    );
    resolved.clear();
    resolved.extend(
        cache
            .into_iter()
            .map(|(key, found)| (key, found.map(|found| found.handle))),
    );
    built
}

/// [`build_scene`] in either [`Layout`]: `resolve` maps a key to its [`Resolved`] texture (handle and native slot), or
/// `None` for the checker (slot 0 in the bindless path).
#[expect(
    clippy::too_many_arguments,
    reason = "the layout, the source, the size and capacity, the writer, the two resolvers, the cache and the batches the frame needs"
)]
pub(crate) fn build_scene_in<K: Copy + Eq + Hash, S: BuildHasher>(
    layout: Layout,
    source: &dyn MetalSceneSource<K>,
    size: (u32, u32),
    capacity: usize,
    write: &mut dyn FnMut(usize, InstanceRecord),
    resolve: &mut dyn FnMut(K) -> Option<Resolved>,
    compat_expected: bool,
    compat: &mut dyn FnMut(Option<&MetalInstance<K>>) -> CompatDecision,
    resolved: &mut HashMap<K, Option<Resolved>, S>,
    batches: &mut Vec<Batch>,
) -> Built {
    resolved.clear();
    batches.clear();
    let mut output = Output {
        write,
        batches,
        capacity,
        written: 0,
        counters: FrameCounters::default(),
        layout,
        drawn: 0,
    };
    let mut gated = false;
    let mut first = true;
    source.place(size.0, size.1, &mut |instance: MetalInstance<K>| {
        if gated {
            return;
        }
        // The compatibility entry placed to nothing: the first instance is a scene quad (or there is none, below).
        if std::mem::take(&mut first) && compat_expected && instance.role != InstanceRole::Compat {
            gated = output.compat(compat(None));
            if gated {
                return;
            }
        }
        if !instance.is_valid() {
            output.counters.skipped += 1;
            return;
        }
        if instance.role == InstanceRole::Compat {
            gated = output.compat(compat(Some(&instance)));
            return;
        }
        if output.written >= output.capacity {
            output.counters.dropped += 1;
            return;
        }
        let texture = *resolved.entry(instance.key).or_insert_with(|| {
            let found = resolve(instance.key);
            // Only the ordinary path pins a revision per distinct image; the bindless path pins the table epoch alone.
            output.counters.pinned +=
                u64::from(found.is_some() && matches!(layout, Layout::Ordinary));
            found
        });
        if let Some(texture) = texture {
            output.counters.resolved += 1;
            output.push(
                texture.handle,
                texture.slot,
                instance.source,
                instance.destination,
                instance.tint,
            );
        } else {
            output.counters.checker += 1;
            output.push(
                std::ptr::null_mut(),
                0,
                WHOLE,
                instance.destination,
                [255; 4],
            );
        }
    });
    if first && compat_expected && !gated {
        // Nothing was placed at all, the compatibility entry included.
        gated = output.compat(compat(None));
    }
    let Output {
        mut counters,
        written,
        batches,
        ..
    } = output;
    counters.instances = written as u64;
    counters.batches = batches.len() as u64;
    // The ordinary path binds a texture per batch; the bindless path binds the table once for the frame.
    counters.texture_binds = if matches!(layout, Layout::Ordinary) {
        counters.batches
    } else {
        u64::from(!batches.is_empty())
    };
    Built { counters, gated }
}

/// Builds a scene followed by its independent top layer. The top source cannot emit the compatibility role.
#[expect(
    clippy::too_many_arguments,
    reason = "same frame scratch and callbacks as build_scene_in, with two independent sources"
)]
pub(crate) fn build_scene_layers_in<K: Copy + Eq + Hash, S: BuildHasher>(
    layout: Layout,
    scene: Option<&dyn MetalSceneSource<K>>,
    top_layer: Option<&dyn MetalSceneSource<K>>,
    size: (u32, u32),
    scene_capacity: usize,
    top_capacity: usize,
    capacity: usize,
    write: &mut dyn FnMut(usize, InstanceRecord),
    resolve: &mut dyn FnMut(K) -> Option<Resolved>,
    compat_expected: bool,
    compat: &mut dyn FnMut(Option<&MetalInstance<K>>) -> CompatDecision,
    resolved: &mut HashMap<K, Option<Resolved>, S>,
    batches: &mut Vec<Batch>,
) -> Built {
    struct Layers<'a, K> {
        scene: Option<&'a dyn MetalSceneSource<K>>,
        top: Option<&'a dyn MetalSceneSource<K>>,
        scene_capacity: usize,
        top_capacity: usize,
        dropped: AtomicU64,
    }
    impl<K> MetalSceneSource<K> for Layers<'_, K> {
        fn place(&self, width: u32, height: u32, out: &mut dyn FnMut(MetalInstance<K>)) {
            let mut scene_drawn = 0;
            if let Some(scene) = self.scene {
                scene.place(width, height, &mut |instance| {
                    if instance.role != InstanceRole::Compat && instance.is_valid() {
                        if scene_drawn >= self.scene_capacity {
                            self.dropped.fetch_add(1, Ordering::Relaxed);
                            return;
                        }
                        scene_drawn += 1;
                    }
                    out(instance);
                });
            }
            let mut top_drawn = 0;
            if let Some(top) = self.top {
                top.place(width, height, &mut |mut instance| {
                    instance.role = InstanceRole::Scene;
                    if instance.is_valid() {
                        if top_drawn >= self.top_capacity {
                            self.dropped.fetch_add(1, Ordering::Relaxed);
                            return;
                        }
                        top_drawn += 1;
                    }
                    out(instance);
                });
            }
        }
    }
    let layers = Layers {
        scene,
        top: top_layer,
        scene_capacity,
        top_capacity,
        dropped: AtomicU64::new(0),
    };
    let mut built = build_scene_in(
        layout,
        &layers,
        size,
        capacity,
        write,
        resolve,
        compat_expected,
        compat,
        resolved,
        batches,
    );
    if !built.gated {
        built.counters.dropped += layers.dropped.load(Ordering::Relaxed);
    }
    built
}

#[cfg(test)]
mod tests;
