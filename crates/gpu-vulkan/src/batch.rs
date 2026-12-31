//! Building a scene frame's instances and batches (milestone 5.5, issue 2a; design §8.1, §13.1).
//!
//! Everything here is plain data and plain Rust, so it is tested without a device: [`build_scene`] asks a
//! [`VulkanSceneSource`] for its quads in painter order, validates each, resolves its key to the revision's [`Binding`] (its
//! descriptor set, or its native slot in the bindless tables) through a caller-supplied function (the frame ticket in
//! production), writes one [`InstanceRecord`] per drawn quad and groups **adjacent** instances with the same binding into one
//! [`Batch`]. Nothing is sorted by texture (a textured alpha scene cannot generally be sorted by texture), and the cost is one
//! validation, one map lookup and one record write per quad: O(drawn quads), with no scan of the loaded textures. A binding
//! belongs to one revision while the frame lives, so equal bindings are equal revisions.
//!
//! **The bindless mode draws through the table in one draw** (milestone 5.5, issue 6; design §13.1): the record carries the
//! instance's native slot, so differing texture identity no longer splits a draw, and a batch starts only where the pipeline, the
//! blend or the clip changes. In milestone 5.5 every scene instance and the compatibility instance share all three, so a frame is
//! one batch. **No chunks** (design §11.3: chunks only where "justified by actual buffer/device limits"): core Vulkan sets no limit
//! on `instanceCount` of a direct draw, the instance buffer holds `max_quads` instances (the bound of a frame) and `max_quads` fits
//! `u32` (configuration), so no chunking exists. Per-revision batches carry destination, source and tint.

use std::collections::HashMap;
use std::hash::{BuildHasher, Hash};

use ash::vk;

use crate::frame::{InstanceRole, VulkanInstance, VulkanSceneSource};
use crate::quad::DestinationRect;

/// The data of a per-revision instance: destination, visible source and tint, 36 bytes.
pub(crate) const REVISION_RECORD_BYTES: usize = 36;
/// Destination, visible source, premultiplied RGBA8 tint, and the bindless native slot.
pub(crate) const BINDLESS_RECORD_BYTES: usize = 40;

/// `data` rounded up, with checked arithmetic, to a multiple of `alignment` (0 and 1 impose none): the stride of a vertex binding
/// on a device that reports `minVertexInputBindingStrideAlignment` (the portability subset's).
pub(crate) fn padded_stride(data: usize, alignment: u32) -> Option<usize> {
    let alignment = usize::try_from(alignment.max(1)).ok()?;
    data.checked_add(alignment - 1)
        .map(|sum| sum / alignment * alignment)
}

/// How an instance is laid out in the instance buffer: the bytes of data and the stride between instances (the data, padded).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct InstanceLayout {
    /// Bytes of data in a record: 36, or 40 with the slot.
    pub(crate) data: usize,
    /// Bytes between two records: what the vertex binding, the buffer size and every write use. At least `data`.
    pub(crate) stride: usize,
}

impl InstanceLayout {
    /// The per-revision mode's destination, source and tint.
    pub(crate) const PER_REVISION: Self = Self {
        data: REVISION_RECORD_BYTES,
        stride: REVISION_RECORD_BYTES,
    };

    /// The bindless mode's on a device whose queried stride alignment is `alignment` (1 where there is none), or `None` when the
    /// padded stride does not fit.
    pub(crate) fn bindless(alignment: u32) -> Option<Self> {
        Some(Self {
            data: BINDLESS_RECORD_BYTES,
            stride: padded_stride(BINDLESS_RECORD_BYTES, alignment)?,
        })
    }

    /// Whether a record carries the slot.
    pub(crate) fn has_slot(self) -> bool {
        self.data == BINDLESS_RECORD_BYTES
    }
}

/// One instance as the instance-rate vertex input reads it: the destination rectangle in drawable pixels and the
/// visible part of the texture as fractions of it, each `[left, top, right, bottom]`, and the native slot the bindless mode's
/// fragment stage samples (not written by the per-revision mode).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct InstanceRecord {
    pub(crate) destination: [f32; 4],
    pub(crate) source: [f32; 4],
    pub(crate) tint: [u8; 4],
    pub(crate) slot: u32,
}

impl InstanceRecord {
    /// Writes the record into `out` (exactly one stride): the data in the order the vertex input reads it (native endianness), then
    /// zero in every padding byte.
    pub(crate) fn write_to(self, layout: InstanceLayout, out: &mut [u8]) {
        debug_assert_eq!(out.len(), layout.stride);
        out.fill(0);
        for (chunk, value) in out[..32]
            .chunks_exact_mut(4)
            .zip(self.destination.iter().chain(self.source.iter()))
        {
            chunk.copy_from_slice(&value.to_ne_bytes());
        }
        out[32..36].copy_from_slice(&self.tint);
        if layout.has_slot() {
            out[36..40].copy_from_slice(&self.slot.to_ne_bytes());
        }
    }
}

/// What an instance samples: the checker, a revision's own descriptor set (the per-revision mode, set 1 of the pipeline layout),
/// or a native slot of the bindless table (slot 0 is the checker's; the slot is in the instance's record). A bindless batch's
/// binding is [`Binding::Table`]: every instance of the draw names its own slot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Binding {
    Checker,
    Set(vk::DescriptorSet),
    Slot(u32),
    /// A bindless batch: the table version bound once, each instance carrying its slot.
    Table,
}

/// One instanced draw: the instances `first..first + count` of the buffer, all with the same binding. Equal bindings are equal
/// revisions while the frame lives. In the per-revision mode the checker's draw is the one that samples nearest.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Batch {
    pub(crate) binding: Binding,
    pub(crate) first: u32,
    pub(crate) count: u32,
}

impl Batch {
    /// Whether this batch draws the checker.
    pub(crate) fn is_checker(&self) -> bool {
        self.binding == Binding::Checker
    }
}

/// What building one frame did (the test hooks observe it; it is not an engine counter).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FrameCounters {
    /// Instances written, and drawn: the quads of the frame, in painter order.
    pub instances: u64,
    /// Instanced draw calls (one per batch).
    pub batches: u64,
    /// Instances whose key resolved to a shown revision.
    pub resolved: u64,
    /// Instances drawn with the checker (their key has nothing shown yet).
    pub checker: u64,
    /// Instances the presenter rejected as invalid (not finite, outside 0 to 1, or empty); they took no slot.
    pub skipped: u64,
    /// Instances beyond `max_quads`, which are not drawn.
    pub dropped: u64,
    /// Distinct revisions this frame pinned: always 0 in the bindless mode, whose frame pins its table version alone.
    pub pinned: u64,
}

/// What the compatibility quad (the first instance of role [`InstanceRole::Compat`]) is drawn with, decided by the caller
/// that can resolve textures through the frame's ticket.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum CompatDecision {
    /// Draw it with this binding, at this rectangle and source: the current image, or the held one with the rectangle it was
    /// drawn at.
    Draw {
        binding: Binding,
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

/// The instances and batches a frame build writes: one slot per drawn instance, runs of adjacent equal bindings sharing a batch.
struct Output<'a> {
    write: &'a mut dyn FnMut(usize, InstanceRecord),
    batches: &'a mut Vec<Batch>,
    capacity: usize,
    /// The slots of the bindless table (0: the per-revision mode, which has no slots to bound).
    slots: u32,
    written: usize,
    counters: FrameCounters,
}

impl Output<'_> {
    /// Stores one drawn instance (the caller checked the capacity). A slot outside the table (never produced by the ledger)
    /// is skipped and counted, never written: an out-of-range index does not reach the GPU.
    fn push(
        &mut self,
        binding: Binding,
        visible: [f32; 4],
        destination: DestinationRect,
        tint: [u8; 4],
    ) {
        let slot = match binding {
            Binding::Slot(slot) => {
                if slot >= self.slots {
                    self.counters.skipped += 1;
                    return;
                }
                slot
            }
            Binding::Checker | Binding::Set(_) | Binding::Table => 0,
        };
        // The bindless mode splits nowhere: pipeline, blend and clip are the frame's for every instance (milestone 5.5).
        let binding = if self.slots == 0 {
            binding
        } else {
            Binding::Table
        };
        (self.write)(
            self.written,
            InstanceRecord {
                slot,
                destination: [
                    pixel(destination.left),
                    pixel(destination.top),
                    pixel(destination.right),
                    pixel(destination.bottom),
                ],
                source: visible,
                tint,
            },
        );
        let index = u32::try_from(self.written).unwrap_or(u32::MAX);
        match self.batches.last_mut() {
            Some(last) if last.binding == binding => last.count += 1,
            _ => self.batches.push(Batch {
                binding,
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
                binding,
                destination,
                source,
            } => {
                if self.written >= self.capacity {
                    self.counters.dropped += 1;
                } else {
                    self.counters.resolved += 1;
                    self.counters.pinned += u64::from(self.slots == 0);
                    self.push(binding, source, destination, [255; 4]);
                }
                false
            }
            CompatDecision::Skip => false,
            CompatDecision::Gate => true,
        }
    }
}

/// Builds one frame: `write(slot, record)` stores each drawn instance (slots `0..capacity`), `batches` receives the draws,
/// and the counters are returned. `resolve` maps a key to its revision's binding, or `None` for the checker; `slots` is the
/// bindless table's size (0 in the per-revision mode);
/// `resolved` is the per-frame cache (cleared here, its allocation reused). The compatibility quad is never drawn with the
/// checker: `compat` decides what it is drawn with. It is asked for the compatibility instance (emitted first, below every
/// scene quad), and once with `None` when the frame has a compatibility entry (`compat_expected`) that placed to nothing,
/// before the first scene quad, so a held image is still drawn while the replacement is pending.
#[expect(
    clippy::too_many_arguments,
    reason = "the source, the size and capacity, the writer, the two resolvers, the cache and the batches the frame needs"
)]
pub(crate) fn build_scene<K: Copy + Eq + Hash, S: BuildHasher>(
    source: &dyn VulkanSceneSource<K>,
    size: (u32, u32),
    capacity: usize,
    slots: u32,
    write: &mut dyn FnMut(usize, InstanceRecord),
    resolve: &mut dyn FnMut(K) -> Option<Binding>,
    compat_expected: bool,
    compat: &mut dyn FnMut(Option<&VulkanInstance<K>>) -> CompatDecision,
    resolved: &mut HashMap<K, Option<Binding>, S>,
    batches: &mut Vec<Batch>,
) -> Built {
    resolved.clear();
    batches.clear();
    let mut output = Output {
        write,
        batches,
        capacity,
        slots,
        written: 0,
        counters: FrameCounters::default(),
    };
    let mut gated = false;
    let mut first = true;
    source.place(size.0, size.1, &mut |instance: VulkanInstance<K>| {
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
        let bindless = output.slots != 0;
        let binding = *resolved.entry(instance.key).or_insert_with(|| {
            let found = resolve(instance.key);
            // The bindless frame pins its table version alone, not each revision.
            output.counters.pinned += u64::from(found.is_some() && !bindless);
            found
        });
        if let Some(binding) = binding {
            output.counters.resolved += 1;
            output.push(
                binding,
                instance.source,
                instance.destination,
                instance.tint,
            );
        } else {
            output.counters.checker += 1;
            output.push(Binding::Checker, WHOLE, instance.destination, [255; 4]);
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
    Built { counters, gated }
}

#[cfg(test)]
mod tests;
