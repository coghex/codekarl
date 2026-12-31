//! [`SceneBridge`] lifecycle, window/map/hit publication, and test inspection methods.

use std::cell::{Cell, RefCell};
use std::marker::PhantomData;
#[cfg(test)]
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use ck_resources::RegistryId;
use ck_window::{PixelSize, WindowDesc};

use crate::filter::Filter;
use crate::hit::HitRegions;
use crate::map::{MapCamera, MapError, MapInput, MapMode, MapPublication, MapRefusals};
use crate::quad::{Metrics, Quad};
use crate::scene::{EditScene, SceneLimits, SceneLimitsError};

use super::{
    AttachRefused, Displaced, Phase, QuadSink, SceneBridge, SceneWriter, State, TopLayerWriter,
    WriteCounts, WriterTaken,
};

impl SceneBridge {
    /// A bridge in [`Phase::Before`] with no quad, sampling with `filter`.
    ///
    /// # Panics
    ///
    /// Panics only if the process-wide registry identity space is exhausted.
    #[must_use]
    pub fn new(filter: Filter) -> Arc<Self> {
        Self::with_limits(filter, SceneLimits::DEFAULT).expect("the default scene limits are valid")
    }

    /// A bridge with a caller-selected maximum number of live quads.
    ///
    /// # Errors
    ///
    /// Returns a [`SceneLimitsError`] naming `max_quads` when it is outside 1..=1,048,576.
    ///
    /// # Panics
    ///
    /// Panics only if the process-wide registry identity space is exhausted.
    pub fn with_limits(filter: Filter, limits: SceneLimits) -> Result<Arc<Self>, SceneLimitsError> {
        let limits = limits.validate()?;
        let registry =
            RegistryId::allocate().expect("the process-wide scene identity counter is available");
        let top_registry =
            RegistryId::allocate().expect("the process-wide scene identity counter is available");
        #[cfg(test)]
        let live_frames = Arc::new(AtomicUsize::new(0));
        Ok(Arc::new(Self {
            registry,
            top_registry,
            limits,
            #[cfg(test)]
            live_frames,
            state: Mutex::new(State {
                scene: None,
                frame: None,
                top_frame: None,
                hit_regions: None,
                map: None,
                camera: None,
                mode: None,
                map_refusals: Arc::new(MapRefusals::default()),
                metrics_generation: 0,
                metrics: None,
                ui_scale_limit: None,
                ui_units: false,
                filter,
                generation: 0,
                sink: None,
                phase: Phase::Before,
                counts: WriteCounts::default(),
                writer_taken: false,
                top_writer_taken: false,
            }),
        }))
    }

    /// The configured scene capacity.
    #[must_use]
    pub fn limits(&self) -> SceneLimits {
        self.limits
    }

    /// The state, even after a panic elsewhere left the lock poisoned: every change leaves it consistent.
    pub(super) fn lock(&self) -> MutexGuard<'_, State> {
        match self.state.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        }
    }

    /// The one writer, for the UI VM's thread.
    ///
    /// # Errors
    ///
    /// [`WriterTaken`] if it was taken before: a bridge has exactly one producer.
    pub fn take_writer(self: &Arc<Self>) -> Result<SceneWriter, WriterTaken> {
        let mut state = self.lock();
        if state.writer_taken {
            return Err(WriterTaken);
        }
        state.writer_taken = true;
        Ok(self.writer(
            self.registry,
            self.limits.max_quads,
            self.limits.max_groups,
            false,
        ))
    }

    /// Takes the independent, small writer for quads drawn after the scene.
    ///
    /// # Errors
    ///
    /// Returns [`WriterTaken`] if the top writer was already taken.
    ///
    pub fn take_top_writer(self: &Arc<Self>) -> Result<TopLayerWriter, WriterTaken> {
        let mut state = self.lock();
        if state.top_writer_taken {
            return Err(WriterTaken);
        }
        state.top_writer_taken = true;
        Ok(TopLayerWriter {
            inner: self.writer(self.top_registry, 1_024, 16, true),
        })
    }

    fn writer(
        self: &Arc<Self>,
        registry: RegistryId,
        quads: u32,
        groups: u32,
        top: bool,
    ) -> SceneWriter {
        SceneWriter {
            bridge: Arc::clone(self),
            edits: EditScene::new(registry, quads, groups),
            compat: RefCell::new(None),
            dirty: Cell::new(false),
            frame_number: 0,
            top,
            spare: Vec::new(),
            #[cfg(test)]
            frame_counter: Arc::clone(&self.live_frames),
            #[cfg(test)]
            build_probe: None,
            #[cfg(test)]
            frame_drop_hook: None,
            not_sync: PhantomData,
        }
    }

    /// Clones the latest immutable hit regions, if the scene has been published.
    #[must_use]
    pub fn hit_regions(&self) -> Option<Arc<HitRegions>> {
        self.lock().hit_regions.as_ref().map(Arc::clone)
    }

    /// Attaches the sink and publishes the current scene to it.
    ///
    /// # Errors
    ///
    /// [`AttachRefused`] unless the bridge is still in [`Phase::Before`]; nothing changes.
    pub fn attach(
        &self,
        desc: &WindowDesc,
        pixels: PixelSize,
        sink: Arc<dyn QuadSink>,
    ) -> Result<(), AttachRefused> {
        // Declared before the guard, so that on every path, an unwinding one included, it is dropped after it.
        let mut displaced = Displaced::default();
        {
            let mut state = self.lock();
            if state.phase != Phase::Before {
                return Err(AttachRefused { phase: state.phase });
            }
            state.ui_units = desc.pixel_request.is_some();
            state.metrics = Some(state.with_ui_scale(Metrics::new(desc, pixels)));
            state.metrics_generation += 1;
            state.sink = Some(sink);
            state.phase = Phase::Attached;
            state.generation += 1;
            displaced.snapshot = state.publish();
        }
        drop(displaced);
        Ok(())
    }

    /// Replaces the window's metrics, its size in points and the drawable's size in pixels together, counts one new metrics
    /// generation and publishes the scene converted with them. Nothing happens unless a sink is attached.
    pub fn set_metrics(&self, points: (u32, u32), pixels: PixelSize) {
        let mut displaced = Displaced::default();
        {
            let mut state = self.lock();
            if state.phase != Phase::Attached {
                return;
            }
            if let Some(metrics) = state.metrics {
                let replaced = Metrics {
                    points_width: points.0,
                    points_height: points.1,
                    pixels,
                    ..metrics
                };
                state.metrics = Some(state.with_ui_scale(replaced));
                state.metrics_generation += 1;
            }
            state.generation += 1;
            displaced.snapshot = state.publish();
        }
        drop(displaced);
    }

    /// The UI scale as `k` for a drawable of `pixels`, when the window was opened in screen pixels (its UI scene is in UI units); `None` for a
    /// window opened in points, whose scene is in points.
    #[must_use]
    pub fn ui_scale(&self, pixels: PixelSize) -> Option<u32> {
        let state = self.lock();
        state
            .ui_units
            .then(|| crate::ui_scale::scale_k(pixels, state.ui_scale_limit))
    }

    /// Limits the UI scale of a window opened in screen pixels to `k` (2, 3 or 4: the configured scale 1, 1.5 or 2), or lifts the limit. It
    /// is read at startup and applies to the metrics set after it.
    pub fn set_ui_scale_limit(&self, limit_k: Option<u32>) {
        let mut displaced = Displaced::default();
        {
            let mut state = self.lock();
            if state.ui_scale_limit == limit_k {
                return;
            }
            state.ui_scale_limit = limit_k;
            let Some(metrics) = state.metrics else {
                return;
            };
            let updated = state.with_ui_scale(metrics);
            if updated.ui_scale_k == metrics.ui_scale_k {
                return;
            }
            state.metrics = Some(updated);
            state.metrics_generation += 1;
            state.generation += 1;
            // Hit regions were laid out in the previous units; input remains unowned until the next layout publishes new ones.
            displaced.hit_regions = state.hit_regions.take();
            displaced.snapshot = state.publish();
        }
        drop(displaced);
    }

    /// Removes the sink and ends the bridge. Nothing is published afterwards, and it is idempotent.
    pub fn detach(&self) {
        let mut displaced = Displaced::default();
        {
            let mut state = self.lock();
            if state.phase != Phase::Ended {
                state.generation += 1;
            }
            displaced.frame = state.frame.take();
            displaced.top_frame = state.top_frame.take();
            displaced.hit_regions = state.hit_regions.take();
            displaced.map = state.map.take();
            displaced.camera = state.camera.take();
            displaced.mode = state.mode.take();
            // Replace the consumer's latest snapshot before detaching it, so an idle sink cannot pin the scene frame or the map.
            if state.phase == Phase::Attached
                && (displaced.frame.is_some()
                    || displaced.top_frame.is_some()
                    || displaced.map.is_some())
            {
                displaced.snapshot = state.publish();
            }
            state.phase = Phase::Ended;
            // The sink may hold images: it goes after the lock does.
            displaced.sink = state.sink.take();
        }
        drop(displaced);
    }

    /// How many metrics the bridge has had: it grows by one at [`attach`](Self::attach) and at every
    /// [`set_metrics`](Self::set_metrics). A [`MapCamera`] is computed for one of them.
    #[must_use]
    pub fn metrics_generation(&self) -> u64 {
        self.lock().metrics_generation
    }

    /// A refusal of the presenter to make a map image (the grids or the target), once per episode: `None` when there is none to
    /// report. It is not a failure of the run: the presenter drew the frame without the map and tries again on its next frame; a
    /// later success ends the episode and the next refusal is a new message.
    pub fn take_map_refusal(&self) -> Option<String> {
        let refusals = Arc::clone(&self.lock().map_refusals);
        refusals.take()
    }

    /// Publishes the loaded map (once per loaded map): stored, and sent to the sink when one is attached.
    ///
    /// [`MapPublication::Stale`] when `input` is not newer than the stored one (its generation is not larger), and
    /// [`MapPublication::Detached`] after [`detach`](Self::detach); neither changes anything. Before a sink is attached the input is
    /// stored and goes out at [`attach`](Self::attach), like a scene write.
    pub fn publish_map(&self, input: Arc<MapInput>) -> MapPublication {
        // What the publication displaces, or is itself when refused, is dropped after the lock is released.
        let mut displaced = Displaced::default();
        let outcome = {
            let mut state = self.lock();
            if state.phase == Phase::Ended {
                displaced.map = Some(input);
                MapPublication::Detached
            } else if state
                .map
                .as_ref()
                .is_some_and(|held| input.generation() <= held.generation())
            {
                displaced.map = Some(input);
                MapPublication::Stale
            } else {
                displaced.map = state.map.replace(input);
                state.generation += 1;
                displaced.snapshot = state.publish();
                MapPublication::Published
            }
        };
        drop(displaced);
        outcome
    }

    /// Publishes the camera: stored, and sent to the sink when one is attached.
    ///
    /// [`MapPublication::Stale`] when the camera was computed for other metrics than the bridge's now
    /// ([`metrics_generation`](Self::metrics_generation)), and [`MapPublication::Detached`] after [`detach`](Self::detach); neither
    /// changes anything.
    pub fn publish_camera(&self, camera: Arc<MapCamera>) -> MapPublication {
        let mut displaced = Displaced::default();
        let outcome = {
            let mut state = self.lock();
            if state.phase == Phase::Ended {
                displaced.camera = Some(camera);
                MapPublication::Detached
            } else if camera.metrics_generation() != state.metrics_generation {
                displaced.camera = Some(camera);
                MapPublication::Stale
            } else {
                displaced.camera = state.camera.replace(camera);
                state.generation += 1;
                displaced.snapshot = state.publish();
                MapPublication::Published
            }
        };
        drop(displaced);
        outcome
    }

    /// Publishes the map mode (the values each place shows, or off): stored, and sent to the sink when one is attached.
    ///
    /// # Errors
    ///
    /// With a map published, [`MapError::ModeWithoutOwners`] for a table when the map has no owner grid and
    /// [`MapError::ModeTableLength`] when the table's length is not the map's place count. A refused mode changes nothing: the lane
    /// keeps the mode it accepted before. (A table published before the map is held, and carried only while it fits the map's places.)
    ///
    /// # Returns
    ///
    /// [`MapPublication::Stale`] when `mode` is not newer than the stored one (its revision is not larger), and
    /// [`MapPublication::Detached`] after [`detach`](Self::detach); neither changes anything.
    pub fn publish_mode(&self, mode: Arc<MapMode>) -> Result<MapPublication, MapError> {
        let mut displaced = Displaced::default();
        let outcome = {
            let mut state = self.lock();
            if let (Some(values), Some(input)) = (mode.values(), state.map.as_ref()) {
                match input.owners() {
                    None => return Err(MapError::ModeWithoutOwners),
                    Some(owners) if owners.places() != values.len() => {
                        return Err(MapError::ModeTableLength {
                            expected: owners.places(),
                            actual: values.len(),
                        });
                    }
                    Some(_) => {}
                }
            }
            if state.phase == Phase::Ended {
                displaced.mode = Some(mode);
                MapPublication::Detached
            } else if state
                .mode
                .as_ref()
                .is_some_and(|held| mode.revision() <= held.revision())
            {
                displaced.mode = Some(mode);
                MapPublication::Stale
            } else {
                displaced.mode = state.mode.replace(mode);
                state.generation += 1;
                displaced.snapshot = state.publish();
                MapPublication::Published
            }
        };
        drop(displaced);
        Ok(outcome)
    }

    /// Stages the initial camera before the first presenter attach. The caller computes it from the accepted window description;
    /// its metrics generation must be the one the first `attach` will create. This lets the first rendered frame contain the complete
    /// map instead of briefly showing an empty map lane.
    ///
    /// Returns [`MapPublication::Stale`] once a presenter has attached, when metrics already exist, or when the camera does not name
    /// exactly the next metrics generation. A detached bridge returns [`MapPublication::Detached`].
    pub fn stage_initial_camera(&self, camera: Arc<MapCamera>) -> MapPublication {
        let mut displaced = Displaced::default();
        let outcome = {
            let mut state = self.lock();
            if state.phase == Phase::Ended {
                displaced.camera = Some(camera);
                MapPublication::Detached
            } else if state.sink.is_some()
                || state.metrics.is_some()
                || camera.metrics_generation() != state.metrics_generation.saturating_add(1)
            {
                displaced.camera = Some(camera);
                MapPublication::Stale
            } else {
                displaced.camera = state.camera.replace(camera);
                state.generation = state.generation.saturating_add(1);
                MapPublication::Published
            }
        };
        drop(displaced);
        outcome
    }

    /// Where the bridge is.
    #[must_use]
    pub fn phase(&self) -> Phase {
        self.lock().phase
    }

    /// How many scene writes were made and how many were discarded, for the run's `debug` record.
    #[must_use]
    pub fn counts(&self) -> WriteCounts {
        self.lock().counts
    }

    pub(super) fn write(&self, quad: Option<Quad>) {
        // Whatever the write displaces, or is itself when it is discarded, leaves the lock to be dropped. The
        // binding is declared before the guard and filled before the sink is called: if the sink panics, the
        // unwind drops the guard first and this second, so even then nothing is freed under the lock.
        let mut displaced = Displaced::default();
        {
            let mut state = self.lock();
            state.counts.accepted += 1;
            if state.phase == Phase::Ended {
                state.counts.discarded += 1;
                displaced.quad = quad;
            } else if quad.is_some() || state.scene.is_some() {
                state.generation += 1;
                displaced.quad = std::mem::replace(&mut state.scene, quad);
                displaced.snapshot = state.publish();
            }
        }
        drop(displaced);
    }
}

#[cfg(test)]
impl SceneBridge {
    /// Whether another holder has the lock right now (tests only: a drop probe).
    pub(crate) fn lock_is_held(&self) -> bool {
        matches!(
            self.state.try_lock(),
            Err(std::sync::TryLockError::WouldBlock)
        )
    }

    /// Runs `body` with the lock held (tests only).
    pub(crate) fn with_lock_held<R>(&self, body: impl FnOnce() -> R) -> R {
        let _guard = self.lock();
        body()
    }

    /// Whether a panic poisoned the lock (tests only).
    pub(crate) fn is_poisoned(&self) -> bool {
        self.state.is_poisoned()
    }

    /// Number of live immutable frames for this bridge (tests only).
    pub(crate) fn live_frames(&self) -> usize {
        self.live_frames.load(Ordering::SeqCst)
    }
}
