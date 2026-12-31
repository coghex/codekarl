//! The scene bridge: a compatibility quad plus persistent scene frames, written from the UI VM's thread.
//!
//! One small lock covers the compatibility quad, latest immutable scene frame, [`Metrics`], [`Filter`], a
//! generation, the attached [`QuadSink`] and the phase. Scene edits stay in the one writer; publication builds
//! their frame outside this lock and exchanges its `Arc` inside it. Every bridge change goes through the lock:
//!
//! - a scene write ([`SceneWriter::set_quad`], [`SceneWriter::clear_quad`]) from the UI VM's thread;
//! - [`SceneBridge::attach`] from the renderer's `start`, which publishes the current scene under the same
//!   lock, so a write made between `start` and attach cannot be stranded;
//! - [`SceneBridge::set_metrics`], a metrics update (points and pixels together);
//! - [`SceneBridge::detach`], which removes the sink and ends the bridge.
//!
//! **The map lane** (milestone 6, slice 1) sits beside the scene: [`SceneBridge::publish_map`] stores the loaded map once and
//! [`SceneBridge::publish_camera`] the view, each under the same lock and published to the sink with the same rules. An input
//! that is not newer than the stored one, and a camera computed for other metrics than the bridge's
//! ([`SceneBridge::metrics_generation`]), are refused as stale and change nothing; a detached bridge refuses both. The snapshot
//! carries a map only while the input, a camera for its own metrics and a placement exist, so with no map input the frame is
//! exactly the frame without one.
//!
//! A change that alters either lane or the metrics increments the generation and, when attached, publishes the
//! snapshot to the sink **while the lock is held**. Snapshots therefore reach the sink in generation order, and
//! a publication made with old metrics can never overwrite a newer one.
//!
//! **One producer.** The bridge hands out exactly one [`SceneWriter`] ([`SceneBridge::take_writer`]; taking it
//! twice is an error). The writer is `Send` but neither `Sync` nor `Clone`, so all scene writes come from one
//! thread at a time: the UI VM's thread, the only writer in the design.
//!
//! **Nothing is freed under the lock, and nothing outlives the write.** A quad (and so an image) that a write
//! replaces or removes, the snapshot the sink hands back for the one it replaced, a write that arrives after
//! the end, and a detached sink are all dropped after the lock is released, before the call returns. Nothing
//! decodes or allocates image data under the lock. With one writer that bounds the decoded images the renderer
//! owns at once: the scene, the sink's latest snapshot, the one the render thread holds while it uploads (a
//! backend drops its CPU reference once the upload is done), and the writer's own, which is either the image
//! it is decoding or the one it swapped out and is about to drop. That is at most four.
//!
//! **Writes after the end.** After [`SceneBridge::detach`] the phase is [`Phase::Ended`]. A scene write is
//! still accepted and counted, changes nothing, publishes nothing and is also counted as discarded, so the
//! run's `debug` record can show it. The scene survives until the bridge is dropped.

use std::cell::{Cell, RefCell};
use std::marker::PhantomData;
#[cfg(test)]
use std::sync::atomic::AtomicUsize;
use std::sync::{Arc, Mutex};

use ck_resources::RegistryId;

use crate::filter::Filter;
use crate::hit::HitRegions;
use crate::map::{MapCamera, MapFrame, MapInput, MapMode, MapRefusals, place_map};
use crate::quad::{Metrics, Quad, Snapshot};
use crate::scene::{EditScene, FrameQuad, SceneFrame, SceneLimits};

/// Where the backend receives snapshots: its latest-value slot.
///
/// A sink holds plain data and no GPU object, so one kept alive after teardown can touch nothing on the
/// GPU. The bridge calls [`publish`](Self::publish) with its lock held, so an implementation:
///
/// - never waits (not for a frame, an upload or a stalled render thread): it swaps the value in and wakes the
///   consumer;
/// - never calls back into the bridge;
/// - never frees an image inside `publish`: it hands back the snapshot it replaced, if there was one, and the
///   bridge drops it after releasing its lock. An image buffer must not be freed while the lock is held, and a
///   replaced snapshot kept for later would let images pile up behind a stalled consumer.
pub trait QuadSink: Send + Sync {
    /// Replaces the sink's value with `snapshot`, returning the value it replaced.
    fn publish(&self, snapshot: Snapshot) -> Option<Snapshot>;
}

/// Where the bridge is in its life.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    /// No sink yet: writes change the scene and publish nothing.
    Before,
    /// A sink is attached: every change is published.
    Attached,
    /// The sink was detached: writes are discarded.
    Ended,
}

/// How many scene writes were made.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct WriteCounts {
    /// Every scene write, whatever became of it.
    pub accepted: u64,
    /// The writes that arrived after the end (a subset of `accepted`).
    pub discarded: u64,
    /// Scene-frame publications accepted before or while attached.
    pub published: u64,
    /// Scene-frame publication attempts after the bridge ended, including calls racing detach.
    pub publication_discarded: u64,
}

/// Why a sink could not be attached.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AttachRefused {
    /// The phase the bridge was in; a sink attaches only in [`Phase::Before`].
    pub phase: Phase,
}

impl std::fmt::Display for AttachRefused {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            formatter,
            "the scene bridge cannot attach in phase {:?}",
            self.phase
        )
    }
}

impl std::error::Error for AttachRefused {}

struct State {
    scene: Option<Quad>,
    frame: Option<Arc<SceneFrame>>,
    top_frame: Option<Arc<SceneFrame>>,
    hit_regions: Option<Arc<HitRegions>>,
    map: Option<Arc<MapInput>>,
    camera: Option<Arc<MapCamera>>,
    mode: Option<Arc<MapMode>>,
    /// What the presenter reports of refusing to make a map image (shared with every snapshot's map).
    map_refusals: Arc<MapRefusals>,
    /// Counts the metrics the bridge has had (attach and every change of the window's metrics); a camera is for exactly one of them.
    metrics_generation: u64,
    metrics: Option<Metrics>,
    /// The configured UI scale limit as `k` (2, 3 or 4), if there is one: the UI scale of a window opened in pixels is the cap of its drawable
    /// or this, whichever is lower.
    ui_scale_limit: Option<u32>,
    /// The window was opened in screen pixels (its description carries a pixel request): its UI scene is in UI units.
    ui_units: bool,
    filter: Filter,
    generation: u64,
    sink: Option<Arc<dyn QuadSink>>,
    phase: Phase,
    counts: WriteCounts,
    writer_taken: bool,
    top_writer_taken: bool,
}

/// What a change displaced: dropped by the caller after the lock is released.
#[derive(Default)]
#[must_use = "the displaced values are to be dropped after the lock is released"]
struct Displaced {
    quad: Option<Quad>,
    snapshot: Option<Snapshot>,
    sink: Option<Arc<dyn QuadSink>>,
    frame: Option<Arc<SceneFrame>>,
    top_frame: Option<Arc<SceneFrame>>,
    hit_regions: Option<Arc<HitRegions>>,
    map: Option<Arc<MapInput>>,
    camera: Option<Arc<MapCamera>>,
    mode: Option<Arc<MapMode>>,
}

impl State {
    /// `metrics` with the UI scale this window's drawable allows: `Some` for a window opened in pixels, `None` for one opened in points.
    fn with_ui_scale(&self, metrics: Metrics) -> Metrics {
        Metrics {
            ui_scale_k: self
                .ui_units
                .then(|| crate::ui_scale::scale_k(metrics.pixels, self.ui_scale_limit)),
            ..metrics
        }
    }

    /// Publishes the current snapshot, when a sink is attached, and returns the one the sink replaced. Called
    /// with the lock held.
    fn publish(&self) -> Option<Snapshot> {
        let (Some(sink), Some(metrics)) = (&self.sink, &self.metrics) else {
            return None;
        };
        let quad = self.scene.as_ref().and_then(|quad| quad.place(metrics));
        sink.publish(Snapshot {
            map: self.map_frame(metrics),
            generation: self.generation,
            filter: self.filter,
            requested: self.scene.is_some(),
            quad,
            scene: self.frame.as_ref().map(Arc::clone),
            top_layer: self.top_frame.as_ref().map(Arc::clone),
            metrics: *metrics,
        })
    }

    /// The stored mode, when it is the elevation mode or has a table that fits `input`'s owner grid (a newer map with other places leaves an older table unused).
    fn mode_for(&self, input: &MapInput) -> Option<Arc<MapMode>> {
        let mode = self.mode.as_ref()?;
        if mode.is_elevation() || mode.is_fertility() {
            return Some(Arc::clone(mode));
        }
        let values = mode.values()?;
        let owners = input.owners()?;
        (values.len() == owners.places()).then(|| Arc::clone(mode))
    }

    /// The map lane's contribution to a snapshot made with `metrics`: the input and a camera computed for these very metrics, placed.
    /// A camera computed for earlier metrics (a resize since) contributes nothing until the matching one is published, so a frame never
    /// pairs a view size with metrics it was not computed for.
    fn map_frame(&self, metrics: &Metrics) -> Option<MapFrame> {
        let input = self.map.as_ref()?;
        let camera = self.camera.as_ref()?;
        if camera.metrics_generation() != self.metrics_generation {
            return None;
        }
        Some(MapFrame {
            input: Arc::clone(input),
            camera: Arc::clone(camera),
            placement: place_map(camera.view(), metrics),
            mode: self.mode_for(input),
            refusals: Arc::clone(&self.map_refusals),
        })
    }
}

/// The scene bridge of one run.
pub struct SceneBridge {
    state: Mutex<State>,
    registry: RegistryId,
    top_registry: RegistryId,
    limits: SceneLimits,
    #[cfg(test)]
    live_frames: Arc<AtomicUsize>,
}

impl std::fmt::Debug for SceneBridge {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let state = self.lock();
        formatter
            .debug_struct("SceneBridge")
            .field("phase", &state.phase)
            .field("generation", &state.generation)
            .field("counts", &state.counts)
            .finish_non_exhaustive()
    }
}

/// Why the writer cannot be taken: it already was.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WriterTaken;

impl std::fmt::Display for WriterTaken {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("the scene bridge's one writer was already taken")
    }
}

impl std::error::Error for WriterTaken {}

/// How the UI VM's thread writes the scene. It never waits for the render thread.
///
/// There is one per bridge ([`SceneBridge::take_writer`]). It can be moved to the thread that writes, but it
/// cannot be shared between threads or copied, so scene writes never overlap:
///
/// ```
/// fn moved<T: Send>() {}
/// moved::<ck_render_2d::SceneWriter>();
/// ```
///
/// ```compile_fail,E0277
/// fn shared<T: Sync>() {}
/// shared::<ck_render_2d::SceneWriter>();
/// ```
///
/// ```compile_fail,E0277
/// fn copied<T: Clone>() {}
/// copied::<ck_render_2d::SceneWriter>();
/// ```
#[derive(Debug)]
pub struct SceneWriter {
    bridge: Arc<SceneBridge>,
    edits: EditScene,
    compat: RefCell<Option<FrameQuad>>,
    dirty: Cell<bool>,
    frame_number: u64,
    top: bool,
    spare: Vec<FrameQuad>,
    #[cfg(test)]
    frame_counter: Arc<AtomicUsize>,
    #[cfg(test)]
    build_probe: Option<BuildProbe>,
    #[cfg(test)]
    frame_drop_hook: Option<crate::scene::FrameDropHook>,
    /// `Cell` is `Send` but not `Sync`, which makes the writer the same.
    not_sync: PhantomData<Cell<()>>,
}

/// The independent quads drawn above the scene. It has the scene's editing operations and no compatibility or hit APIs.
#[derive(Debug)]
pub struct TopLayerWriter {
    inner: SceneWriter,
}

#[cfg(test)]
#[derive(Clone)]
struct BuildProbe(Arc<dyn Fn() + Send + Sync>);

#[cfg(test)]
impl std::fmt::Debug for BuildProbe {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("BuildProbe(..)")
    }
}

mod scene_bridge;
mod writers;
