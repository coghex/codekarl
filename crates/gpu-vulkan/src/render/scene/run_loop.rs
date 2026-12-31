//! Outer render-thread event loop (`SceneRun`), texture upload passes, idle waiting, and teardown.

use std::mem::ManuallyDrop;
use std::sync::atomic::Ordering;
use std::thread;
use std::time::{Duration, Instant};

use ash::vk;
use ash::vk::Handle as _;

use crate::hooks::WaitKind;
use crate::ledger::Proof;
use crate::render::{Fatal, Outcome};
use crate::revisions::CheckerProgress;
use crate::scene::Boundary;
use crate::shared::{SceneStats, lock};
use crate::unwind;

use super::{Core, FrameBoundary, IdleFacts, SceneRun, Step, frame_runnable, idle_deadline};

/// What one ordinary pass found.
struct PassResult {
    /// Runnable work is left: the pass was capped, or the driver or ledger said so.
    more: bool,
    /// Something completed or was reported in this pass.
    progressed: bool,
}

impl SceneRun<'_> {
    /// One non-blocking look at the checker's upload. Resident opens the gate to frames; a failure is the presenter's one
    /// `Failed` report, and nothing is drawn.
    fn poll_checker(&mut self) {
        if self.core.checker_resident || self.core.failed {
            return;
        }
        match self.scene.checker() {
            CheckerProgress::Pending => {}
            CheckerProgress::Resident => {
                self.core.checker_resident = true;
                let mut stats = lock(&self.core.shared.scene_stats);
                stats.checker_resident = true;
                stats.checker_bytes = self.scene.baseline_bytes();
            }
            CheckerProgress::Failed(reason) => self.core.fail(reason),
        }
    }

    /// Publishes the upload store's cumulative counters and byte high-water marks into the scene stats.
    fn publish_uploads(&self) {
        let counts = self.scene.uploads();
        let mut stats = lock(&self.core.shared.scene_stats);
        let checker = (stats.checker_resident, stats.checker_bytes, stats.frames);
        *stats = SceneStats {
            frames: checker.2,
            textures_created: counts.textures_created,
            textures_ready: counts.adopted,
            first_ready_ns: counts.first_adopted_ns,
            last_ready_ns: counts.last_adopted_ns,
            upload_batches_submitted: counts.uploads_submitted,
            upload_batches_completed: counts.uploads_completed,
            texture_bytes_peak: counts.texture_bytes_peak,
            staging_bytes_peak: counts.staging_bytes_peak,
            checker_resident: checker.0,
            checker_bytes: checker.1,
            bindless_slots: self.scene.bindless_slots(),
        };
    }

    /// One pass over the texture scene at `boundary`: `pump`, then the presenter's own consumption of a `GpuFailure` (a
    /// `Failed` report, queued and woken **before** any driver callback runs), then the driver with the remaining logical
    /// events. A pass that reports runnable work left marks texture work pending again, and committed revisions waiting for
    /// a frame boundary make a frame wanted.
    ///
    /// The `Ending` pass belongs to the teardown, whose proof is still open: it only *observes* (no submit, poll, reap or
    /// release) and hands the driver no events.
    fn texture_pass(&mut self, boundary: Boundary) -> PassResult {
        let (failure, pumped_more, progressed) = if boundary == Boundary::Ending {
            (self.scene.observe(), false, false)
        } else {
            let pumped = self.scene.pump(&mut self.core.queue);
            (pumped.failure, pumped.more, pumped.progressed)
        };
        if let Some(message) = failure {
            self.core.fail(message);
        }
        let outcome = self.scene.drive(boundary);
        self.publish_uploads();
        if self.core.failed || boundary == Boundary::Ending {
            return PassResult {
                more: false,
                progressed,
            };
        }
        let committed = self.scene.has_committed();
        let more = pumped_more || outcome.more;
        let mut slot = lock(&self.core.shared.slot);
        if more {
            slot.texture_work = true;
        }
        if committed {
            slot.dirty = true;
        }
        PassResult { more, progressed }
    }

    /// Waits for work or the stop. `Some` is a snapshot of what to draw; `None` is the stop.
    ///
    /// Runnable work is never delayed: a capped pass, a closed envelope, a completion observed, or a runnable frame (wanted
    /// and every gate open) makes the thread loop again with no wait. A want that fails a gate is parked, and the thread
    /// waits only when nothing is runnable (see [`idle_deadline`]).
    fn next_work(&mut self) -> Option<([f32; 3], (u32, u32))> {
        loop {
            if lock(&self.core.shared.slot).stop {
                return None;
            }
            // A requested measurement window is adopted at this boundary.
            let metrics = &self.core.shared.metrics;
            if metrics.check.swap(false, Ordering::AcqRel) {
                let now = metrics.now();
                metrics.recorder().windows.boundary(now);
                metrics.changed.notify_all();
            }
            let mut runnable = false;
            if let Err(Fatal(message)) = self.core.service_fences(&*self.scene) {
                self.core.fail(message);
            }
            // The ordinary pass: texture work was marked, GPU work is outstanding (completions are polled, there is no
            // callback), or a closed envelope waits for its submit.
            let marked = {
                let mut slot = lock(&self.core.shared.slot);
                std::mem::take(&mut slot.texture_work)
            };
            if !self.core.failed
                && (marked || self.scene.gpu_outstanding() || self.scene.envelope_ready())
            {
                let pass = self.texture_pass(Boundary::Pass);
                runnable |= pass.more || pass.progressed;
                if let Err(Fatal(message)) = self.core.service_fences(&*self.scene) {
                    self.core.fail(message);
                }
            }
            self.poll_checker();
            {
                let slot = lock(&self.core.shared.slot);
                if slot.stop {
                    return None;
                }
                let gates = self.core.gates(&*self.scene, slot.size, slot.epoch);
                if frame_runnable(slot.dirty, self.core.failed, gates) {
                    drop(slot);
                    if let Some(gate) = &self.core.hooks.gate
                        && !gate.take(|| !lock(&self.core.shared.slot).stop)
                    {
                        return None;
                    }
                    let mut slot = lock(&self.core.shared.slot);
                    if slot.stop {
                        return None;
                    }
                    if slot.dirty {
                        slot.dirty = false;
                        return Some((slot.clear, slot.size));
                    }
                    continue;
                }
            }
            if runnable || self.idle() {
                continue;
            }
            return None;
        }
    }

    /// The idle decision, with nothing runnable. `true`: look again at once (a completion landed, or a want arrived since
    /// the look); `false`: the stop. Otherwise waits, and returns `true` when the wait ended.
    fn idle(&mut self) -> bool {
        // Nothing is runnable. A test may hold the thread here, between the unlocked look and the locked recheck.
        if let Some(pause) = &self.core.hooks.scene.pause_before_wait {
            pause.wait();
        }
        // A last non-blocking look, so a completion that landed since the pass above is not waited for: with GPU
        // work outstanding, a completion already signalled at the idle decision makes the thread loop, not wait.
        if !self.core.failed && self.core.gpu_outstanding(&*self.scene) {
            let pass = self.texture_pass(Boundary::Pass);
            let freed = match self.core.service_fences(&*self.scene) {
                Ok(freed) => freed,
                Err(Fatal(message)) => {
                    self.core.fail(message);
                    false
                }
            };
            if pass.more || pass.progressed || freed {
                return true;
            }
        }
        let slot = lock(&self.core.shared.slot);
        if slot.stop {
            return false;
        }
        // The sticky predicate again, **under the mutex the wait releases**: a publication that landed since the look
        // above has set `dirty` under it, so either this read sees it or its notify comes after the thread waits.
        let gates = self.core.gates(&*self.scene, slot.size, slot.epoch);
        if frame_runnable(slot.dirty, self.core.failed, gates)
            || (slot.texture_work && !self.core.failed)
            || self.core.shared.metrics.check.load(Ordering::Acquire)
        {
            return true;
        }
        let facts = IdleFacts {
            presentation_pending: self
                .core
                .timing
                .presentation_pending(&self.core.shared.metrics),
            gpu_outstanding: self.core.gpu_outstanding(&*self.scene),
            retry_at: (slot.dirty && !self.core.failed)
                .then_some(self.core.creation_retry_at)
                .flatten()
                .filter(|_| self.core.needs_rebuild(slot.size)),
        };
        let decision = idle_deadline(Instant::now(), facts);
        if let Some(waits) = &self.core.hooks.scene.waits {
            waits.entered(decision.map_or(WaitKind::Unbounded, |(_, kind)| kind));
        }
        let _released = match decision {
            None => self
                .core
                .shared
                .signal
                .wait(slot)
                .unwrap_or_else(std::sync::PoisonError::into_inner),
            Some((deadline, _)) => {
                self.core
                    .shared
                    .signal
                    .wait_timeout(slot, deadline.saturating_duration_since(Instant::now()))
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .0
            }
        };
        true
    }

    /// Committed revisions waiting for a frame boundary make a frame wanted, so adoption never waits for an unrelated
    /// redraw.
    fn want_frame_for_committed(&mut self) {
        if !self.core.failed && self.scene.has_committed() {
            lock(&self.core.shared.slot).dirty = true;
        }
    }

    pub(super) fn frames(&mut self) {
        while let Some((rgb, size)) = self.next_work() {
            if let Some(waits) = &self.core.hooks.scene.waits {
                waits.attempted();
            }
            // The step's first mark: the latest frame is taken. The progress fence holds the windows open until it is recorded.
            let t0 = self.core.shared.metrics.now();
            self.core.timing.begin(t0);
            self.core.shared.metrics.recorder().begin_step(t0);
            // The frame boundary: the pass immediately before the frame is built, where the driver adopts. A step that is
            // attempted again keeps its boundary: texture work that woke the thread meanwhile gets an ordinary pass first.
            if self.boundary == FrameBoundary::Due {
                self.texture_pass(Boundary::Frame);
                self.boundary = FrameBoundary::Passed;
            }
            self.core.timing.marks.t1 = self.core.shared.metrics.now();
            if self.core.failed {
                // A failure the pass found: nothing more is drawn.
                self.core.finish_step();
                continue;
            }
            let outcome = self.core.step(&mut *self.scene, rgb, size);
            self.core.finish_step();
            match outcome {
                Ok(Step::Drawn { again }) => {
                    self.boundary = FrameBoundary::Due;
                    // A refused map allocation keeps a redraw wanted: the next normally paced frame asks again.
                    if again || self.core.map.retry_wanted() {
                        lock(&self.core.shared.slot).dirty = true;
                    }
                    self.want_frame_for_committed();
                }
                Ok(Step::Wait) => {
                    // The redraw stays pending. No sleep: a want that fails a gate is parked until its facts change, and
                    // one that does not is attempted again at once.
                    if !self.core.failed {
                        lock(&self.core.shared.slot).dirty = true;
                    }
                }
                Ok(Step::Gated) => {
                    self.boundary = FrameBoundary::Due;
                    if !self.core.failed {
                        lock(&self.core.shared.slot).dirty = true;
                    }
                }
                Ok(Step::Suspended) => self.boundary = FrameBoundary::Due,
                Err(Fatal(message)) => {
                    self.boundary = FrameBoundary::Due;
                    self.core.fail(message);
                }
            }
            // A frame can free what it held: the release work it queued is run by an ordinary pass now.
            if !self.core.failed && self.scene.has_release_work() {
                lock(&self.core.shared.slot).texture_work = true;
            }
            self.core.publish();
        }
    }

    // ---- teardown ----

    /// After the stop: the driver's last pass, then a look at **every** proof - the present ledger's fences, the texture
    /// ledger's frame proofs, uploads and worker - without releasing anything, again and again until all are complete or the
    /// one absolute stop deadline passes. Only when all are complete is anything destroyed, in dependency order (the
    /// pipeline and the instance buffer, the texture ledger and store, the thread's objects, the context last): `Proven`.
    /// Otherwise nothing is destroyed and every holder, the context included, is kept.
    pub(super) fn teardown(mut self) -> Outcome {
        if self.core.hooks.panic_at_stop {
            unwind::forced_panic(
                self.core.hooks.forced_panic_payload,
                "a forced stop-time panic",
            );
        }
        let deadline = lock(&self.core.shared.slot)
            .stop_deadline
            .unwrap_or_else(Instant::now);
        // 1. The driver's last pass; no ticket exists between frame steps.
        self.texture_pass(Boundary::Ending);
        loop {
            // 2. Look at the store and ledger (this stops offering) and at the present ledger. A completion error either
            //    side saw is a failure, reported before anything is released.
            if let Some(message) = self.scene.observe() {
                self.core.fail(message);
            }
            let look = Instant::now() + Duration::from_millis(2);
            let scene_outstanding = self.scene.prove(look.min(deadline));
            if let Err(Fatal(message)) = self.core.service_fences(&*self.scene) {
                self.core.fail(message);
            }
            if scene_outstanding.is_none() && self.core.ledger.proven() {
                // 3. All complete. A failure the ledger latched while it was being proven is reported first.
                if let Some(message) = self.scene.observe() {
                    self.core.fail(message);
                }
                self.core.publish();
                self.publish_uploads();
                return self.release();
            }
            if self.core.ledger.is_lost() {
                self.core.publish();
                return self.unproven(format!(
                    "{}; every object, the instance and the loader were kept",
                    self.core.ledger.describe_outstanding()
                ));
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                self.core.publish();
                let store = scene_outstanding.map_or_else(String::new, |reason| {
                    format!(" and the texture store or ledger incomplete ({reason})")
                });
                return self.unproven(format!(
                    "the stop deadline passed with {}{store}; every object, the texture store and ledger, the instance and the loader were kept",
                    self.core.ledger.describe_outstanding()
                ));
            }
            let never = Core::flag(self.core.hooks.fences_never_signal.as_ref());
            let held = Core::flag(self.core.hooks.present_fences_held.as_ref());
            let fences: Vec<vk::Fence> = self
                .core
                .ledger
                .pending()
                .into_iter()
                .filter(|(_, proof)| !(held && *proof == Proof::Present))
                .map(|(raw, _)| vk::Fence::from_raw(raw))
                .collect();
            if never || fences.is_empty() {
                thread::sleep(left.min(Duration::from_millis(1)));
            } else {
                let timeout = u64::try_from(left.min(Duration::from_millis(2)).as_nanos())
                    .unwrap_or(2_000_000);
                match self.core.gpu.wait_any(&fences, timeout) {
                    Ok(()) | Err(vk::Result::TIMEOUT) => {}
                    Err(code) => {
                        if code == vk::Result::ERROR_DEVICE_LOST {
                            self.core.ledger.device_lost();
                        }
                        self.core.fail(format!("vkWaitForFences failed: {code:?}"));
                        thread::sleep(Duration::from_millis(1));
                    }
                }
            }
        }
    }

    /// The complete proof is in: releases in dependency order.
    fn release(mut self) -> Outcome {
        if let Some(mut pipeline) = self.core.pipeline.take() {
            pipeline.destroy(&self.core.gpu.device);
        }
        self.core.buffer.destroy();
        if let Err(reason) = self.scene.release() {
            return self.unproven(format!(
                "the texture store and ledger refused their release ({reason}); the device, queue, store and ledger were kept"
            ));
        }
        self.core.gpu.destroy_all();
        self.core.gpu.release_holders();
        // The scene (released), then the queue and, last, the context.
        let SceneRun { core, scene, .. } = self;
        drop(scene);
        let Core { queue, context, .. } = core;
        drop(ManuallyDrop::into_inner(queue));
        drop(ManuallyDrop::into_inner(context));
        Outcome::Proven
    }

    /// The unproven end: nothing is destroyed, and the store, ledger and context are kept to the process end (a leak by
    /// design).
    fn unproven(&mut self, reason: String) -> Outcome {
        self.publish_uploads();
        Outcome::Unproven(reason)
    }
}
