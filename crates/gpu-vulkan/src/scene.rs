//! The texture scene of a presenter: the render thread's ledger, the driver that owns the logical side, and the frame
//! tickets the presenter ends according to each frame's fate (milestone 5.5, issue 2a). Its contract is the Metal
//! scene's (`ck-gpu-metal`'s `scene.rs`, CK-114/116), with the differences the specification names.
//!
//! The presenter (`render/scene.rs`) knows none of the key type: everything it needs of a scene is the private
//! [`Scene`] trait, which [`SceneSetup`] builds on the render thread, during setup, from the caller's context, limits
//! and [`TextureDriver`].

use std::hash::Hash;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use ash::vk;

use crate::Error;
use crate::batch::{Batch, Binding, CompatDecision, FrameCounters, InstanceLayout, build_scene};
use crate::context::{RenderQueue, VulkanContext};
use crate::frame::VulkanFrame;
use crate::hash::FrameMap;
use crate::hooks::CompatKind;
use crate::metrics::MetricsClock;
use crate::quad::{PixelSource, VulkanFilter, VulkanQuad};
use crate::revisions::{
    BindingNotice, CheckerProgress, FrameSubmission, FrameTicket, LedgerError, LedgerEvent,
    TextureLedger,
};
use crate::scene_draw::InstanceBuffer;
use crate::slot::SlotWake;
use crate::textures::TextureWakes;

/// The side of the checker texture, in pixels.
pub const CHECKER_SIDE: u32 = 64;
/// The side of one checker cell, in pixels.
pub const CHECKER_CELL: u32 = 8;

/// The checker's pixels (RGBA8, rows top first): 8 x 8-pixel cells of opaque magenta `(255, 0, 255, 255)` and opaque black
/// `(0, 0, 0, 255)`, the top-left cell magenta (design §5.2). Opaque, so premultiplication changes nothing.
#[must_use]
pub fn checker_pixels() -> Vec<u8> {
    let side = CHECKER_SIDE as usize;
    let cell = CHECKER_CELL as usize;
    let mut pixels = Vec::with_capacity(side * side * 4);
    for row in 0..side {
        for column in 0..side {
            let magenta = (row / cell + column / cell).is_multiple_of(2);
            pixels.extend_from_slice(if magenta {
                &[255, 0, 255, 255]
            } else {
                &[0, 0, 0, 255]
            });
        }
    }
    pixels
}

/// The checker as a pixel source.
struct CheckerSource(Vec<u8>);

impl PixelSource for CheckerSource {
    fn pixels(&self) -> &[u8] {
        &self.0
    }
}

/// The bounds of a scene presenter's instance buffer: the most quads a frame draws, and the budget its allocation is
/// charged to (`[render] max_quads` and `binding_geometry_bytes` of the configuration).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SceneLimits {
    /// Instances the buffer holds; a source emitting more draws the first `max_quads` in painter order and the rest are
    /// counted as dropped.
    pub max_quads: usize,
    /// The budget for the instance buffer: its queried allocation must fit it, or the presenter's setup is refused.
    pub binding_geometry_bytes: u64,
}

/// Where a driver pass happens.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Boundary {
    /// An ordinary pass: texture work woke the render thread (an upload completed, room appeared, the driver's
    /// owner asked for a pass).
    Pass,
    /// The frame boundary: immediately before a frame is built. Adoption (`TextureLedger::adopt`) happens here and
    /// only here.
    Frame,
    /// The last pass, at the start of the presenter's teardown: the driver detaches whatever feeds it. No pass
    /// follows it.
    Ending,
}

/// What a driver pass reports.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PassOutcome {
    /// The pass stopped at a per-pass bound with **runnable** work left (more retirements or events to relay): the
    /// presenter runs another ordinary pass without waiting for a wake. Work blocked on room or a completion is not
    /// runnable: report `false`, and the store's `room` wake or the next poll resumes it.
    pub more: bool,
}

/// The logical side of the textures, called on the render thread with the ledger: offering uploads, relaying
/// commit and reject, calling `adopt` at a boundary and acknowledging adoptions, relaying retirements.
///
/// A pass **must not block** (no waiting for a lock another thread may hold across a wait, a completion or the
/// presenter), and is never called with a lock of the presenter held.
pub trait TextureDriver<K: Copy + Eq + Hash + Send + 'static>: Send {
    /// One pass. `events` are the ledger's logical events (prepared, upload failed, key retired) that
    /// [`TextureLedger::pump`] produced just before this pass, handed over by value: the presenter takes every
    /// `GpuFailure` itself first, so none is in `events`, and no event has two consumers.
    fn pass(
        &mut self,
        ledger: &mut TextureLedger<K>,
        boundary: Boundary,
        events: Vec<LedgerEvent<K>>,
    ) -> PassOutcome;
}

/// How a frame's ticket ended (test evidence; see `SceneHooks::ticket_log`).
#[doc(hidden)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TicketEnding {
    /// The frame was submitted; the ticket waits for its proof.
    Submitted,
    /// The frame was abandoned before its submit.
    Discarded,
    /// The ledger refused an operation of the ticket (never expected).
    Refused(String),
}

/// The upload store's cumulative counters, as the presenter publishes them in its scene stats.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct UploadCounts {
    pub(crate) textures_created: u64,
    pub(crate) uploads_submitted: u64,
    pub(crate) uploads_completed: u64,
    pub(crate) texture_bytes_peak: u64,
    pub(crate) staging_bytes_peak: u64,
    /// Revisions the render thread adopted (became ready) and when the first and the latest adopting boundary ran.
    pub(crate) adopted: u64,
    pub(crate) first_adopted_ns: u64,
    pub(crate) last_adopted_ns: u64,
}

/// What the ordinary pump found.
pub(crate) struct Pumped {
    /// The first `GpuFailure` message the ledger produced; the presenter publishes it **before** the driver runs.
    pub(crate) failure: Option<String>,
    /// Runnable work remains in the ledger's own release backlog.
    pub(crate) more: bool,
    /// Something completed or was reported in this pass (an upload, a frame's proof): the thread looks again at once.
    pub(crate) progressed: bool,
}

/// How a frame's instances were built.
pub(crate) struct BuiltFrame {
    pub(crate) counters: FrameCounters,
    /// The frame's filter.
    pub(crate) filter: VulkanFilter,
    /// The initial gate: the compatibility quad had no image and none was held, so the frame must not be drawn.
    pub(crate) gated: bool,
    /// What the frame did with the compatibility quad.
    pub(crate) compat: CompatKind,
}

/// What the render thread reads of the latest frame.
pub(crate) struct FrameRead {
    pub(crate) generation: u64,
    /// The legacy quad (a pixel source shared by the clone, not copied).
    pub(crate) quad: Option<VulkanQuad>,
    /// The frame has a compatibility key: the compatibility instance draws the quad through the ledger, so the legacy quad
    /// is not drawn.
    pub(crate) has_compat: bool,
    /// The GPU-written map (milestone 6, slice 1), shared by the clone.
    pub(crate) map: Option<crate::map::VulkanMap>,
}

/// The compatibility image a frame drew, with the rectangle and source it was drawn at. The ledger holds its revision for as
/// long as the presenter keeps it (see `TextureLedger::hold_compat`).
#[doc(hidden)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HeldCompat<K> {
    /// The compatibility key.
    pub key: K,
    /// The revision drawn.
    pub revision: u64,
    /// Where it was drawn.
    pub destination: crate::quad::DestinationRect,
    /// The visible part of it, as fractions.
    pub source: [f32; 4],
}

/// What a frame did with the compatibility quad.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum CompatOutcome<K> {
    Absent,
    Drew(HeldCompat<K>),
    DrewHeld,
    Gated(K),
}

impl<K> CompatOutcome<K> {
    fn kind(&self) -> CompatKind {
        match self {
            Self::Absent => CompatKind::Absent,
            Self::Drew(_) => CompatKind::Drew,
            Self::DrewHeld => CompatKind::DrewHeld,
            Self::Gated(_) => CompatKind::Gated,
        }
    }
}

/// The ticket of the frame in progress, as the render thread's frame step reaches it.
pub(crate) trait FrameSeam {
    /// Builds the scene's draw list into the instance buffer, resolving every key through this frame's ticket (which pins
    /// what it reads). `None` when the frame has no scene source. The batches are then readable with
    /// [`batches`](Self::batches) until the seam ends.
    fn build(
        &mut self,
        size: (u32, u32),
        buffer: &InstanceBuffer,
        max_quads: usize,
    ) -> Option<BuiltFrame>;
    /// The batches the last build produced.
    fn batches(&self) -> &[Batch];
    /// The checker's permanent set (the per-revision mode).
    fn checker_set(&self) -> vk::DescriptorSet;
    /// The set of the table version this frame's ticket pinned (set 1 of the bindless mode); null in the per-revision mode.
    fn table(&self) -> vk::DescriptorSet;
    /// Whether the proof of an earlier frame submission (by number) is recorded (the texture ledger's latched record).
    fn proven(&self, number: u64) -> bool;
    /// Submits the frame through the ticket and `queue`: the frame's number.
    fn submit(
        &mut self,
        queue: &mut RenderQueue,
        command_buffer: vk::CommandBuffer,
        waits: &[(vk::Semaphore, vk::PipelineStageFlags)],
        signals: &[vk::Semaphore],
    ) -> Result<FrameSubmission, LedgerError>;
}

/// What the draws bind besides a batch's own set.
#[derive(Debug, Clone, Copy)]
pub(crate) struct SceneBindings {
    pub(crate) layout: vk::PipelineLayout,
    pub(crate) samplers: [vk::DescriptorSet; 2],
    /// The textures are bound through the bindless table (one set per frame, the slot pushed per batch).
    pub(crate) bindless: bool,
}

/// The per-frame working storage a seam borrows and gives back, so a frame allocates nothing once warm.
pub(crate) struct Scratch<K> {
    resolved: FrameMap<K, Option<Binding>>,
    batches: Vec<Batch>,
}

impl<K> Scratch<K> {
    /// The batches the last build produced.
    pub(crate) fn batches(&self) -> &[Batch] {
        &self.batches
    }
}

impl<K> Default for Scratch<K> {
    fn default() -> Self {
        Self {
            resolved: FrameMap::default(),
            batches: Vec::new(),
        }
    }
}

/// Builds one frame's draw list through `ticket`: the one function the presenter's frames and the off-screen readback
/// share. The instances go to `buffer` in painter order, adjacent equal revisions share a batch, and a key that resolves
/// to nothing draws the checker. The compatibility quad is never drawn with the checker: it is drawn with its current image
/// if that resolves, else with the held one (`held`, at the rectangle it was drawn at), else the frame is gated.
pub(crate) fn build_frame<K: Copy + Eq + Hash + Send + 'static>(
    ticket: &FrameTicket<'_, K>,
    frame: &VulkanFrame<K>,
    size: (u32, u32),
    buffer: &InstanceBuffer,
    max_quads: usize,
    scratch: &mut Scratch<K>,
    held: Option<HeldCompat<K>>,
) -> Option<(BuiltFrame, CompatOutcome<K>)> {
    let source = frame.scene()?;
    let capacity = buffer.capacity.min(max_quads);
    let compat_key = frame.compat_key().copied();
    let Scratch { resolved, batches } = scratch;
    let mut outcome = CompatOutcome::Absent;
    let built = build_scene(
        &**source,
        size,
        capacity,
        ticket.bindless_slots(),
        &mut |slot, record| buffer.write(slot, record),
        &mut |key| ticket.resolve(key).map(|texture| texture.binding()),
        compat_key.is_some(),
        &mut |instance| {
            let Some(instance) = instance else {
                // The compatibility entry placed to nothing (clipped away). While its image is pending the last image drawn
                // stays where it was drawn; once it resolves its own placement rules, which is to draw nothing.
                let Some(key) = compat_key else {
                    return CompatDecision::Skip;
                };
                if ticket.resolve(key).is_some() {
                    return CompatDecision::Skip;
                }
                if let Some(held) = held
                    && let Some(texture) = ticket.resolve_revision(held.key, held.revision)
                {
                    outcome = CompatOutcome::DrewHeld;
                    return CompatDecision::Draw {
                        binding: texture.binding(),
                        destination: held.destination,
                        source: held.source,
                    };
                }
                return CompatDecision::Skip;
            };
            if let Some(texture) = ticket.resolve(instance.key) {
                outcome = CompatOutcome::Drew(HeldCompat {
                    key: instance.key,
                    revision: texture.revision(),
                    destination: instance.destination,
                    source: instance.source,
                });
                return CompatDecision::Draw {
                    binding: texture.binding(),
                    destination: instance.destination,
                    source: instance.source,
                };
            }
            if let Some(held) = held
                && let Some(texture) = ticket.resolve_revision(held.key, held.revision)
            {
                outcome = CompatOutcome::DrewHeld;
                return CompatDecision::Draw {
                    binding: texture.binding(),
                    destination: held.destination,
                    source: held.source,
                };
            }
            outcome = CompatOutcome::Gated(instance.key);
            CompatDecision::Gate
        },
        resolved,
        batches,
    );
    let kind = outcome.kind();
    Some((
        BuiltFrame {
            counters: built.counters,
            filter: frame.filter(),
            gated: built.gated,
            compat: kind,
        },
        outcome,
    ))
}

/// Builds a scene on the render thread.
pub(crate) trait SceneStart: Send + Sync {
    fn context(&self) -> Arc<VulkanContext>;
    fn start(
        &self,
        wakes: TextureWakes,
        log: Option<Arc<Mutex<Vec<TicketEnding>>>>,
    ) -> Result<Box<dyn SceneObject>, Error>;
    /// The instance buffer's bounds.
    fn limits(&self) -> SceneLimits;
    /// How an instance is laid out in the buffer, decided before the buffer is made: the bindless mode's padded 40 bytes when the
    /// gate will pass, else the per-revision mode's 36. The same pure rows the ledger evaluates at its start, which the presenter
    /// checks against what the ledger then did.
    ///
    /// # Errors
    ///
    /// The slot count's refusal (the ledger refuses the same one at its start).
    fn instance_layout(&self) -> Result<InstanceLayout, Error>;
    /// Registers the presenter's wake on the frame slot; a published frame wants a frame.
    fn register_wake(&self, wake: SlotWake);
    /// Forgets the wake (the presenter ended).
    fn clear_wake(&self);
}

/// A scene as the render thread holds it: the object-safe face of [`Scene`] (the generic `frame` is replaced by a
/// boxed form).
pub(crate) trait SceneObject {
    fn read_frame(&mut self) -> FrameRead;
    /// Whether a frame may be attempted as far as the compatibility gate goes: no frame is held back, or the held one can
    /// make progress (its key has a revision to adopt or draw), or the frame published since has another compat key.
    fn frame_gate_open(&self) -> bool;
    fn checker(&mut self) -> CheckerProgress;
    fn baseline_bytes(&self) -> u64;
    fn pump(&mut self, queue: &mut RenderQueue) -> Pumped;
    fn drive(&mut self, boundary: Boundary) -> PassOutcome;
    fn observe(&mut self) -> Option<String>;
    fn has_committed(&self) -> bool;
    fn uploads(&self) -> UploadCounts;
    fn has_release_work(&self) -> bool;
    fn envelope_ready(&self) -> bool;
    fn gpu_outstanding(&self) -> bool;
    fn frame_proven(&self, number: u64) -> bool;
    fn bindings(&self) -> SceneBindings;
    /// The ledger's once-per-run binding notice, taken (a fallback or the bindless table's).
    fn binding_notice(&mut self) -> Option<BindingNotice>;
    /// The bindless table's slots (0 in the per-revision mode).
    fn bindless_slots(&self) -> u32;
    /// Runs `run` inside a frame ticket and ends the ticket by its fate: it returns the submission when the frame was
    /// submitted (the submit ended the ticket) and `None` when it was not (the ticket is ended not-submitted). Returns
    /// `false` without running `run` when no ticket could begin.
    fn frame_dyn(
        &mut self,
        run: &mut dyn FnMut(&mut dyn FrameSeam) -> Option<FrameSubmission>,
    ) -> bool;
    fn prove(&mut self, deadline: Instant) -> Option<String>;
    fn release(&mut self) -> Result<(), String>;
}

/// What a scene presenter is started with: the caller's context, the store's and ledger's limits, the texture
/// driver, the frame slot the renderer publishes to and the instance buffer's bounds, and (tests only) the store's
/// fault hooks. The render thread starts the store and ledger on the context during setup and uploads the checker.
#[doc(hidden)]
#[derive(Clone)]
pub struct SceneSetup(
    pub(crate) Arc<dyn SceneStart>,
    pub(crate) Option<MetricsClock>,
);

impl std::fmt::Debug for SceneSetup {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("SceneSetup")
    }
}

mod setup;

/// The wakes a presenter gives its store: each marks "texture work pending" and signals the render thread.
pub(crate) fn wakes_of(mark: &Arc<dyn Fn() + Send + Sync>) -> TextureWakes {
    TextureWakes {
        ready_to_submit: Some(Arc::clone(mark)),
        room: Some(Arc::clone(mark)),
    }
}

#[cfg(test)]
mod tests {
    use super::{CHECKER_CELL, CHECKER_SIDE, checker_pixels};

    #[test]
    fn the_checker_is_64_by_64_of_8_pixel_cells_with_a_magenta_top_left() {
        let pixels = checker_pixels();
        let side = CHECKER_SIDE as usize;
        let cell = CHECKER_CELL as usize;
        assert_eq!(pixels.len(), side * side * 4);
        let at = |x: usize, y: usize| pixels[(y * side + x) * 4..][..4].to_vec();
        let magenta = vec![255, 0, 255, 255];
        let black = vec![0, 0, 0, 255];
        assert_eq!(at(0, 0), magenta, "the top-left cell is magenta");
        assert_eq!(
            at(cell - 1, cell - 1),
            magenta,
            "and fills its 8 x 8 pixels"
        );
        assert_eq!(at(cell, 0), black, "the next cell to the right is black");
        assert_eq!(at(0, cell), black, "and the next one down");
        assert_eq!(at(cell, cell), magenta);
        assert_eq!(
            at(side - 1, side - 1),
            magenta,
            "8 x 8 cells: the corners agree"
        );
        assert!(
            pixels.chunks_exact(4).all(|pixel| pixel[3] == 255),
            "opaque, so premultiplication changes nothing"
        );
    }
}
