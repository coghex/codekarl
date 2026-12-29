//! Render-loop work selection, frame pacing, texture passes, metrics ingest and teardown.

use std::ffi::c_char;
use std::mem::ManuallyDrop;
use std::sync::PoisonError;
use std::sync::atomic::Ordering;
use std::thread;
use std::time::{Duration, Instant};

use crate::batch::FrameCounters;
use crate::frame_limit::{self, FrameStart};
use crate::metrics::{Recorder, now_ns};
use crate::quad::MetalScene;
use crate::scene::{Baseline, Boundary, CheckerProgress, FrameGate};

use super::ffi::{
    FRAME_ABANDONED, FRAME_DRAWN, FRAME_SKIPPED, NativeTiming, ck_pr_outstanding, ck_pr_poll,
    ck_pr_release_all, ck_pr_set_display_sync_enabled, ck_pr_take_timing, ck_pr_tokens_state,
};
use super::render_loop::{
    FrameBoundary, Hold, Loop, Work, apply_timing, observer_presented_short, publish_compat_stats,
    publish_upload_counters, released, text,
};
use super::{CleanupResult, ErrorPoll, POLL, PresenterReport, lock, may_start_frame, wants_frame};

impl Loop<'_> {
    /// Applies a pending layer setting on this render thread before any frame acquires a drawable.
    pub(super) fn apply_display_sync(&self) {
        let enabled = {
            let mut slot = lock(&self.shared.slot);
            if std::mem::replace(&mut slot.display_sync_pending, false) {
                Some(slot.display_sync_enabled)
            } else {
                None
            }
        };
        if let Some(enabled) = enabled {
            // SAFETY: `Core` is confined to this render thread; this boundary precedes drawable acquisition.
            let actual =
                unsafe { ck_pr_set_display_sync_enabled(self.core.0.as_ptr(), i32::from(enabled)) };
            {
                let _wait = lock(&self.shared.display_sync_wait);
                self.shared
                    .display_sync_applied
                    .store(actual, Ordering::Release);
                self.shared.display_sync_changed.notify_all();
            }
        }
    }

    /// Waits for work or the stop. `Some` is a frame to draw or an ordinary texture pass; `None` is the stop.
    ///
    /// A wanted frame goes first and its boundary pass serves any texture work pending, so texture work never
    /// delays a wanted frame beyond one pass; texture work alone runs an ordinary pass and goes back to waiting.
    pub(super) fn next_work(&mut self) -> Option<Work> {
        loop {
            self.apply_display_sync();
            // The checker's upload may have completed (its completion woke the thread): no frame is taken before it is
            // resident, and its completion alone makes the waiting first frame run.
            self.poll_checker();
            // A requested measurement window is adopted at this boundary.
            if lock(&self.shared.slot).metrics_check {
                self.metrics_boundary();
            }
            // The initial gate: a frame held back for a compatibility image that has not appeared is not attempted again
            // until the facts change (the gating key has a revision to adopt or draw, or the frame published since has
            // another compatibility key). Read from the ledger and the frame slot each time, never from a remembered edge.
            let gate_open = self.gate_open();
            // 1. Wait until a frame or texture work is wanted, or the stop. Between frames the thread waits on the
            //    slot's signal, with a short timeout only while a completion or token is outstanding.
            let (wanted, texture) = {
                let slot = lock(&self.shared.slot);
                if slot.stop {
                    return None;
                }
                (
                    may_start_frame(&slot, self.failed, self.checker_resident, gate_open),
                    slot.texture_work && !self.failed && self.scene.is_some(),
                )
            };
            if !wanted && !texture {
                // SAFETY: the core is live and used on this thread only.
                let outstanding = unsafe { ck_pr_outstanding(self.core.0.as_ptr()) } != 0;
                // The look at the tokens consumes the results of those that arrived (it moves them into the ring), and when it says
                // nothing is outstanding the thread sleeps without a timer: they are moved into the windows now, not at some later
                // wake, or a window would stay open on results that were already here.
                self.drain_timing();
                if let Some(pause) = &self.hooks.wait_pause {
                    pause.pause(|| !lock(&self.shared.slot).stop);
                }
                {
                    let slot = lock(&self.shared.slot);
                    // The gate is read again **under the mutex the wait releases**: a publication that landed since the read
                    // above has set `dirty` and notified under this mutex's protection of the flag, and its frame swap came
                    // before that, so either this read sees the new frame or the notify comes after the thread waits.
                    let gate_open = self.gate_open();
                    let texture_waits = slot.texture_work && !self.failed && self.scene.is_some();
                    if !slot.stop
                        && (!wants_frame(&slot)
                            || self.failed
                            || !self.checker_resident
                            || !gate_open)
                        && !texture_waits
                        && !slot.metrics_check
                    {
                        let _released = if outstanding {
                            self.shared
                                .signal
                                .wait_timeout(slot, POLL)
                                .unwrap_or_else(PoisonError::into_inner)
                                .0
                        } else {
                            self.shared
                                .signal
                                .wait(slot)
                                .unwrap_or_else(PoisonError::into_inner)
                        };
                    }
                }
                if !self.failed {
                    self.poll_while_running();
                }
                continue;
            }
            if !wanted {
                // Texture work only: read and cleared under the slot's mutex, with the stop.
                let mut slot = lock(&self.shared.slot);
                if slot.stop {
                    return None;
                }
                if slot.texture_work && !self.failed {
                    slot.texture_work = false;
                    return Some(Work::Texture);
                }
                continue;
            }
            // 1b. The frame-rate limit: a wanted frame that comes sooner than its interval allows waits (CK-313).
            match self.hold_for_limit() {
                Hold::Go => {}
                Hold::Stop => return None,
                Hold::Texture => return Some(Work::Texture),
                Hold::Waited => continue,
            }
            // 2. The gate, if a test holds frame progress.
            if let Some(gate) = &self.hooks.gate
                && !gate.take(|| !lock(&self.shared.slot).stop)
            {
                return None;
            }
            // 3. Take the latest values (the last colour wins) and clear the wants: the frame's own boundary pass
            //    serves the texture work pending now, and a wake after this point sets the flag again.
            let mut slot = lock(&self.shared.slot);
            if slot.stop {
                return None;
            }
            if wants_frame(&slot) {
                slot.dirty = false;
                if self.boundary == FrameBoundary::Due {
                    slot.texture_work = false;
                }
                self.last_frame_start = Some(Instant::now());
                return Some(Work::Frame(slot.clear, slot.size));
            }
        }
    }

    /// Applies the frame-rate limit to the wanted frame [`next_work`](Self::next_work) is about to take.
    ///
    /// Without a limit, or once the interval since the last frame's start has passed, the frame goes ahead. Otherwise the thread
    /// serves what must not wait (the stop, pending texture work, a requested measurement window) and, with nothing of that, waits
    /// on the slot's signal until the interval ends. The limit is read again under the mutex the wait releases, so a limit set
    /// meanwhile, which signals under that mutex, is never missed and a new limit decides at once.
    pub(super) fn hold_for_limit(&mut self) -> Hold {
        let adopt_window = {
            let mut slot = lock(&self.shared.slot);
            if slot.stop {
                return Hold::Stop;
            }
            match frame_limit::decide(self.last_frame_start, Instant::now(), slot.frame_limit) {
                FrameStart::Now => return Hold::Go,
                FrameStart::At(_) => {}
            }
            // Texture work does not wait for the interval: it runs as an ordinary pass and the frame stays wanted.
            if slot.texture_work && !self.failed && self.scene.is_some() {
                slot.texture_work = false;
                return Hold::Texture;
            }
            slot.metrics_check
        };
        if adopt_window {
            // The measurement window is adopted at the top of the loop.
            return Hold::Waited;
        }
        // SAFETY: the core is live and used on this thread only.
        let outstanding = unsafe { ck_pr_outstanding(self.core.0.as_ptr()) } != 0;
        self.drain_timing();
        {
            let slot = lock(&self.shared.slot);
            let now = Instant::now();
            let texture_waits = slot.texture_work && !self.failed && self.scene.is_some();
            let work_pending = slot.stop || slot.metrics_check || texture_waits;
            if !work_pending
                && let FrameStart::At(due) =
                    frame_limit::decide(self.last_frame_start, now, slot.frame_limit)
            {
                let wait = due.saturating_duration_since(now);
                let wait = if outstanding { wait.min(POLL) } else { wait };
                drop(
                    self.shared
                        .signal
                        .wait_timeout(slot, wait)
                        .unwrap_or_else(PoisonError::into_inner),
                );
            }
        }
        if !self.failed {
            self.poll_while_running();
        }
        Hold::Waited
    }

    /// Whether the initial gate lets a frame be attempted (always, without a scene).
    pub(super) fn gate_open(&mut self) -> bool {
        self.scene
            .as_mut()
            .is_none_or(|scene| scene.frame_gate() == FrameGate::Open)
    }

    /// One non-blocking look at the checker's upload. Resident opens the gate to frames; a failure is the presenter's one
    /// `Failed` report, and nothing is drawn.
    pub(super) fn poll_checker(&mut self) {
        if self.checker_resident || self.failed {
            return;
        }
        let Some(scene) = self.scene.as_mut() else {
            return;
        };
        match scene.checker() {
            CheckerProgress::Pending => {}
            CheckerProgress::Resident => {
                self.checker_resident = true;
                let Baseline {
                    texture_bytes,
                    staging_bytes,
                    residency_set_allocation,
                    bindless_table_allocation,
                    bindless_slots,
                } = scene.baseline();
                let mut stats = lock(&self.shared.scene_stats);
                stats.checker_resident = true;
                stats.checker_texture_bytes = texture_bytes;
                stats.checker_staging_bytes = staging_bytes;
                stats.residency_set_bytes = residency_set_allocation;
                stats.bindless_table_bytes = bindless_table_allocation;
                stats.bindless_slots = bindless_slots;
            }
            CheckerProgress::Failed(reason) => self.fail(reason),
        }
    }

    /// Committed revisions waiting for a frame boundary make a frame wanted, so adoption never waits for an
    /// unrelated redraw (and never takes more than the per-boundary limit's worth of frames).
    pub(super) fn want_frame_for_committed(&mut self) {
        if self.failed {
            return;
        }
        if self
            .scene
            .as_ref()
            .is_some_and(|scene| scene.has_committed())
        {
            lock(&self.shared.slot).dirty = true;
        }
    }

    /// One pass over the texture scene at `boundary`. The order is `pump`, then the presenter's own consumption of a
    /// `GpuFailure` (a `Failed` report under the existing rules, queued and woken **before** any driver callback
    /// runs, so a driver that panics cannot hide a failure already observed), then the driver with the remaining
    /// logical events. A pass that reports runnable work left marks texture work pending again before the thread next
    /// evaluates its wait, and committed revisions waiting for a frame boundary make a frame wanted, so adoption never
    /// waits for an unrelated redraw.
    ///
    /// The `Ending` pass belongs to the teardown, whose proof is still open: it only *observes* (no submit, poll, reap
    /// or release), so nothing device-dependent is dropped before the combined proof; it hands the driver no events.
    /// Publishes the upload store's cumulative counters and byte high-water marks into the scene stats (a presenter without a
    /// scene publishes nothing); see [`publish_upload_counters`].
    pub(super) fn publish_uploads(&self) {
        if let Some(scene) = self.scene.as_ref() {
            publish_upload_counters(self.shared, &**scene);
        }
    }

    pub(super) fn texture_pass(&mut self, boundary: Boundary) {
        let Some(scene) = self.scene.as_mut() else {
            return;
        };
        let (failure, pumped_more) = if boundary == Boundary::Ending {
            (scene.observe(), false)
        } else {
            let pumped = scene.pump();
            (pumped.failure, pumped.more)
        };
        if let Some(message) = failure {
            self.fail(message);
        }
        let Some(scene) = self.scene.as_mut() else {
            return;
        };
        let outcome = scene.drive(boundary);
        {
            // The compatibility counters, including a failure this very pass found (published before the early return).
            let counters = scene.compat_stats();
            let mut stats = lock(&self.shared.scene_stats);
            stats.gate_holds = counters.gate_holds;
            stats.gate_longest_hold_micros = counters.gate_longest_hold_micros;
            stats.held_compat_frames = counters.held_frames;
            stats.held_compat_revision = counters.held_revision;
            stats.compat_upload_failures = counters.upload_failures;
        }
        // The cumulative upload counters and byte peaks, after this pass's pump and driver (what it submitted, created or
        // committed). Published on **every** pass that has a scene, a failing one and the `Ending` one too: the figures the
        // application reads at the end are the store's high-water marks as of the last pass, so a pass that stopped early
        // must not leave out what it charged.
        self.publish_uploads();
        if self.failed || boundary == Boundary::Ending {
            return;
        }
        let committed = self
            .scene
            .as_ref()
            .is_some_and(|scene| scene.has_committed());
        let mut slot = lock(&self.shared.slot);
        if pumped_more || outcome.more {
            slot.texture_work = true;
        }
        if committed {
            slot.dirty = true;
        }
    }

    /// Notes what a scene frame attempt did to the instance buffer and, when the frame was committed, its counters.
    pub(super) fn record_scene_stats(&self, busy: bool, built: Option<FrameCounters>, drawn: bool) {
        if !busy && built.is_none() {
            return;
        }
        let compat = if drawn {
            self.scene.as_ref().map(|scene| scene.compat_stats())
        } else {
            None
        };
        let mut stats = lock(&self.shared.scene_stats);
        stats.buffer_busy += u64::from(busy);
        if let Some(counters) = built {
            stats.instances_written += counters.instances;
            if drawn {
                stats.frames += 1;
                stats.last = counters;
                stats.peak = stats.peak.max(counters);
                if let Some(compat) = compat {
                    publish_compat_stats(&mut stats, compat);
                }
            }
        }
    }

    /// The latest frame from the slot: the scene's, or the legacy quad slot's.
    pub(super) fn take_latest(&mut self) -> Option<MetalScene> {
        match self.scene.as_mut() {
            Some(scene) => Some(scene.read_frame()),
            None => self.quads.as_ref().map(|slot| slot.latest()),
        }
    }

    /// The render thread's boundary for the measurement windows: a pending request is adopted now (its adoption time is this
    /// instant, and it is late if after its `start`), and an ended window is retired once a newer one is waiting.
    pub(super) fn metrics_boundary(&self) {
        if let Some(hold) = &self.hooks.hold_metrics_adoption
            && lock(&self.shared.metrics).windows.has_pending()
        {
            let limit = Instant::now() + Duration::from_secs(30);
            while hold.load(Ordering::SeqCst) != 0 && Instant::now() < limit {
                thread::sleep(Duration::from_millis(1));
            }
        }
        lock(&self.shared.slot).metrics_check = false;
        lock(&self.shared.metrics).windows.boundary(now_ns());
        self.shared.metrics_changed.notify_all();
    }

    /// Records one finished frame step in the measurement windows, by its own timestamps: a committed frame with valid marks
    /// gives its intervals and counts (the CPU total once, as that frame's sum) and two results still to come (its GPU time and
    /// its presentation); invalid marks and frames that committed nothing are counted and not sampled.
    pub(super) fn record_frame(&mut self, code: i32) {
        // Test only: after a step that committed, the thread stays here, before recording it, while the flag reads non-zero (a busy
        // attempt that committed nothing does not hold: it must be free to retry).
        if let Some(hold) = self
            .hooks
            .hold_before_record
            .as_ref()
            .filter(|_| code == FRAME_DRAWN)
        {
            let limit = Instant::now() + Duration::from_secs(30);
            while hold.load(Ordering::SeqCst) != 0 && Instant::now() < limit {
                thread::sleep(Duration::from_millis(1));
            }
        }
        let marks = self.marks;
        let counters = self.step_counters.unwrap_or_default();
        if code == FRAME_DRAWN
            && let Some(probe) = &self.hooks.frame_marks
        {
            (probe.0)(&marks);
        }
        let mut metrics = lock(&self.shared.metrics);
        match code {
            FRAME_DRAWN => metrics.drawn_at(&marks, self.submitted, &counters),
            FRAME_SKIPPED | FRAME_ABANDONED => metrics.not_drawn(marks.t0),
            _ => {}
        }
        drop(metrics);
        self.shared.metrics_changed.notify_all();
    }

    /// Moves the timing results the native core consumed from its tokens into the windows, each by the commit mark (`t5`) of the
    /// frame it belongs to: a GPU time (an inverted pair or a zero start is invalid), a presented time (zero is not presented) and
    /// the interval between consecutive presented times (only when both lie in the window). Never waits.
    pub(super) fn drain_timing(&mut self) {
        let holding = self
            .hooks
            .hold_presentations
            .as_ref()
            .is_some_and(|hold| hold.load(Ordering::SeqCst) != 0);
        if !holding && !self.held_presentations.is_empty() {
            // The test let the kept presentation results go: recorded now, in the order they were taken.
            let held = std::mem::take(&mut self.held_presentations);
            let mut metrics = lock(&self.shared.metrics);
            for sample in &held {
                self.apply_timing(&mut metrics, sample);
            }
            drop(metrics);
        }
        let mut samples = [NativeTiming::default(); 16];
        let mut lost = 0_u64;
        loop {
            // SAFETY: the core is live and used on this thread only; `samples` and `lost` are valid for the call.
            let taken = unsafe {
                ck_pr_take_timing(
                    self.core.0.as_ptr(),
                    samples.as_mut_ptr(),
                    16,
                    &raw mut lost,
                )
            } as usize;
            if taken == 0 {
                break;
            }
            let mut metrics = lock(&self.shared.metrics);
            for sample in &samples[..taken.min(16)] {
                if holding && sample.kind == 2 && self.held_presentations.len() < 16 {
                    self.held_presentations.push(*sample);
                } else {
                    self.apply_timing(&mut metrics, sample);
                }
            }
            drop(metrics);
        }
        if lost != 0 {
            lock(&self.shared.metrics).timing_lost += lost;
        }
        self.shared.metrics_changed.notify_all();
    }

    /// Records one consumed timing result, after the test's replacement of it when one is installed.
    pub(super) fn apply_timing(&self, metrics: &mut Recorder, sample: &NativeTiming) {
        apply_timing(
            metrics,
            sample,
            self.hooks.timing_override.as_ref(),
            &self.shared.shown_times,
        );
    }

    /// A test's blocked acquisition: waits (at most 30 s) while the shared flag reads non-zero. The flag is
    /// an `AtomicI32` that only Rust code reads and writes.
    pub(super) fn hold_acquisition(&self) {
        if let Some(hold) = &self.hooks.hold_next_drawable {
            let limit = Instant::now() + Duration::from_secs(30);
            while hold.load(Ordering::SeqCst) != 0 && Instant::now() < limit {
                thread::sleep(Duration::from_millis(1));
            }
        }
    }

    /// The poll for completion errors between the frame steps, in the order the test hooks select.
    pub(super) fn poll_while_running(&mut self) {
        match self.hooks.error_poll {
            ErrorPoll::Normal => {}
            ErrorPoll::Never => return,
            ErrorPoll::OutstandingFirst => {
                if self.committed > 0 && !self.adverse_done {
                    self.adverse_done = true;
                    self.ask_outstanding_after_the_completion();
                }
            }
        }
        self.poll_completion_errors();
    }

    /// Test order: the completion has arrived, then the thread asks whether anything is outstanding, then
    /// it polls. Bounded at 5 s; the observer's completion count says when the handler has run.
    pub(super) fn ask_outstanding_after_the_completion(&self) {
        let limit = Instant::now() + Duration::from_secs(5);
        if let Some(observer) = &self.hooks.observer {
            while observer.completion_handlers_run() < i64::try_from(self.committed).unwrap_or(0)
                && Instant::now() < limit
            {
                thread::sleep(Duration::from_millis(1));
            }
        }
        // The handler sets its token a moment after it counts itself, and the drawable's presented handler
        // must have run too.
        while observer_presented_short(self) && Instant::now() < limit {
            thread::sleep(Duration::from_millis(1));
        }
        thread::sleep(Duration::from_millis(100));
        // The answer is recorded: with every token arrived and an error not yet taken it must be 1.
        // SAFETY: the core is live and used on this thread only.
        let outstanding = unsafe { ck_pr_outstanding(self.core.0.as_ptr()) };
        if let Some(seen) = &self.hooks.outstanding_seen {
            seen.store(outstanding, Ordering::SeqCst);
        }
    }

    pub(super) fn drawn(&mut self) {
        self.committed += 1;
        if let Some(generation) = self.pending_generation {
            // Value first, flag second: a reader that sees the flag sees a generation.
            self.shared
                .drawn_generation
                .store(generation, Ordering::Release);
            self.shared.drawn_any.store(true, Ordering::Release);
        }
        if !self.first_reported {
            self.first_reported = true;
            self.shared.report(PresenterReport::FirstFrameQueued);
        }
        if let Some(frames) = &self.hooks.frames {
            if let Some(observer) = &self.hooks.observer {
                let reports = lock(&self.shared.reports);
                frames.fetch_add(1, Ordering::SeqCst);
                observer.record_first_frame_hook_report_visibility(
                    reports.contains(&PresenterReport::FirstFrameQueued),
                );
            } else {
                frames.fetch_add(1, Ordering::SeqCst);
            }
        }
        if let (Some(log), Some(rgb)) = (&self.hooks.clear_log, self.last_clear) {
            lock(log).push(rgb);
        }
        if let (Some(log), Some(generation)) = (&self.hooks.generation_log, self.pending_generation)
        {
            lock(log).push(generation);
        }
        if self
            .hooks
            .panic_after_frames
            .is_some_and(|limit| self.committed >= limit)
        {
            match self.hooks.forced_panic_payload {
                Some(raise) => raise(),
                None => panic!("a forced render thread panic"),
            }
        }
    }

    pub(super) fn fail(&mut self, message_text: String) {
        if !self.failed {
            self.failed = true;
            self.shared.report(PresenterReport::Failed {
                message: message_text,
            });
        }
    }

    /// A command buffer that completed with an error: its token is set (Metal has finished with its
    /// resources) and the thread reports `Failed`.
    pub(super) fn poll_completion_errors(&mut self) {
        let mut buffer = [0_u8; 512];
        // SAFETY: the core is live and used on this thread only; the buffer is valid for the call.
        let error = unsafe {
            ck_pr_poll(
                self.core.0.as_ptr(),
                buffer.as_mut_ptr().cast::<c_char>(),
                buffer.len(),
            )
        };
        // The tokens the poll just consumed hold timing results: moved into the windows now.
        self.drain_timing();
        if error != 0 {
            self.fail(text(&buffer));
        }
    }

    /// After the stop: stops drawing and calling the driver for new work (the driver's last pass is the `Ending`
    /// one), then gathers **every** proof - the texture store and ledger, and the presenter's own drawable and
    /// command tokens - without releasing anything, looking at each again without waiting until **both** are complete
    /// or the one absolute stop deadline (real time, re-read on every look) passes. Only when both are complete are
    /// the store's and ledger's objects released, then the presenter's holders, then the queue and device, and the
    /// context last: `Proven`. Otherwise nothing device-dependent is released and `Unproven` names every outstanding
    /// item from either side.
    pub(super) fn teardown(&mut self) -> CleanupResult {
        let deadline = lock(&self.shared.slot)
            .stop_deadline
            .unwrap_or_else(Instant::now);
        // 1. The driver's last pass; no building ticket exists between frame steps.
        self.texture_pass(Boundary::Ending);
        let mut outstanding = [0_u8; 512];
        loop {
            // 2. Look at the store and ledger (this stops offering), and at the presenter's tokens. A completion
            //    error either side saw is a failure, reported before anything is released.
            if let Some(scene) = self.scene.as_mut()
                && let Some(message) = scene.observe()
            {
                self.fail(message);
            }
            let scene_outstanding = self.scene.as_mut().and_then(|scene| scene.prove());
            // SAFETY: the core is live and used on this thread only; the buffer is valid for the call.
            let presenter_done = unsafe {
                ck_pr_tokens_state(
                    self.core.0.as_ptr(),
                    outstanding.as_mut_ptr().cast::<c_char>(),
                    outstanding.len(),
                )
            } != 0;
            self.poll_completion_errors();
            if presenter_done && scene_outstanding.is_none() {
                // 3. Both complete. A failure the ledger latched while it was being proven is reported first.
                if let Some(scene) = self.scene.as_mut()
                    && let Some(message) = scene.observe()
                {
                    self.fail(message);
                }
                // Every token arrived and the poll above moved its result into the windows: nothing will be committed or shown again,
                // so no window has a closing interval still to come.
                lock(&self.shared.metrics).stop();
                self.shared.metrics_changed.notify_all();
                // The last look at the store's counters and peaks, before it is released and the scene dropped.
                self.publish_uploads();
                if let Some(scene) = self.scene.as_mut()
                    && let Err(reason) = scene.release()
                {
                    return self.unproven(format!(
                        "the texture store and ledger refused their release ({reason}); the device, queue, layer, store and ledger were kept"
                    ));
                }
                if self.scene.is_some() {
                    released(self.hooks.release_log.as_ref(), "store_and_ledger");
                }
                // SAFETY: every token arrived and the store and ledger are proven finished and released, so the GPU and
                // Core Animation are done with what the core owns; nothing else uses it.
                unsafe { ck_pr_release_all(self.core.0.as_ptr()) };
                released(self.hooks.release_log.as_ref(), "presenter");
                // The scene (released) and, last, the context.
                drop(self.scene.take());
                if let Some(context) = self.context.take() {
                    released(self.hooks.release_log.as_ref(), "context");
                    drop(ManuallyDrop::into_inner(context));
                }
                return CleanupResult::Proven;
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                let presenter = if presenter_done {
                    "no drawable or command token".to_owned()
                } else {
                    text(&outstanding)
                };
                let reason = match scene_outstanding {
                    None if self.scene.is_none() => format!(
                        "the stop deadline passed with {presenter}; the device, queue, layer and command buffer were kept"
                    ),
                    store => format!(
                        "the stop deadline passed with {presenter}{}; the device, queue, layer, command buffer, texture store and ledger were kept",
                        store.map_or_else(String::new, |reason| format!(
                            " and the texture store or ledger incomplete ({reason})"
                        ))
                    ),
                };
                return self.unproven(reason);
            }
            if let Some(pause) = self.hooks.pause_in_wait.take() {
                // A test's late schedule: whatever time this takes comes out of the same deadline, and
                // the tokens are looked at again before the deadline is judged.
                thread::sleep(pause);
            } else {
                thread::sleep(left.min(Duration::from_millis(1)));
            }
        }
    }

    /// The unproven end: nothing device-dependent is released - the store and ledger and the context are kept to the
    /// process end (a leak by design), like the core.
    pub(super) fn unproven(&mut self, reason: String) -> CleanupResult {
        // The last look at the counters, before the scene is forgotten (a lower bound: see `publish_upload_counters`).
        self.publish_uploads();
        if let Some(scene) = self.scene.take() {
            std::mem::forget(scene);
        }
        CleanupResult::Unproven { reason }
    }
}
