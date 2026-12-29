//! Render-loop frame preparation, instance-buffer filling and native Metal frame execution.

use std::ffi::{c_char, c_void};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::thread;
use std::time::{Duration, Instant};

use crate::batch::FrameCounters;
use crate::map::{MetalMap, NativeMap};
use crate::metrics::{FrameMarks, now_ns};
use crate::quad::{MetalQuad, MetalScene};
use crate::scene::{Boundary, BuildRequest, FrameSeam};

use super::ffi::{
    FRAME_BUSY, FRAME_DRAWN, FRAME_FAILED, FRAME_GATED, FRAME_SKIPPED, Faults, NativePacket,
    NativeQuad, NativeQuadResult, NativeTicket, NativeUpload, ck_pr_frame_quad,
    ck_pr_instance_buffer_free,
};
use super::render_loop::{FrameBoundary, Loop, Work, prepare_ticket, publish_compat_stats, text};
use super::{NeverComplete, POLL, TestHooks, lock};

impl Loop<'_> {
    #[expect(
        clippy::too_many_lines,
        reason = "one frame step's boundary, marks, faults, native step and outcome read best together"
    )]
    pub(super) fn frames(&mut self) {
        while let Some(work) = self.next_work() {
            let (rgb, (width, height)) = match work {
                Work::Texture => {
                    self.texture_pass(Boundary::Pass);
                    self.poll_while_running();
                    continue;
                }
                Work::Frame(rgb, size) => (rgb, size),
            };
            // A requested measurement window is adopted before the step. Then the frame-timing marks: `t0` is the latest frame taken
            // from the slot, `t1` the texture driver's pass and any boundary adoption returned, `t2` the frame built (see
            // `native_frame`), and the native step brings `t3`, `t4` and `t5`.
            self.metrics_boundary();
            let latest = self.take_latest();
            self.marks = FrameMarks {
                t0: now_ns(),
                ..FrameMarks::default()
            };
            lock(&self.shared.metrics).begin_step(self.marks.t0);
            self.submitted = 0;
            self.step_counters = None;
            // The frame boundary: the pass immediately before the frame is built, where the driver adopts. A step that
            // is attempted again (busy, skipped, abandoned) keeps its boundary: texture work that woke the thread
            // meanwhile gets an ordinary pass first.
            if self.boundary == FrameBoundary::Passed {
                if self.scene.is_some() && lock(&self.shared.slot).texture_work {
                    lock(&self.shared.slot).texture_work = false;
                    self.texture_pass(Boundary::Pass);
                }
            } else {
                self.texture_pass(Boundary::Frame);
                if self.scene.is_some() {
                    self.boundary = FrameBoundary::Passed;
                }
            }
            self.marks.t1 = now_ns();
            if self.failed {
                // A failure the pass found: nothing more is drawn.
                lock(&self.shared.metrics).end_step();
                self.shared.metrics_changed.notify_all();
                continue;
            }
            self.last_clear = Some(rgb);
            let mut faults = Faults::NONE;
            faults.abandon_after_acquire = TestHooks::consume(&mut self.hooks.abandon_frames);
            faults.nil_command_buffer =
                TestHooks::consume(&mut self.hooks.nil_command_buffer_frames);
            faults.nil_render_pass = TestHooks::consume(&mut self.hooks.nil_render_pass_frames);
            faults.nil_encoder = TestHooks::consume(&mut self.hooks.nil_encoder_frames);
            faults.partial_encoding = TestHooks::consume(&mut self.hooks.partial_encoding_frames);
            faults.error_completion = TestHooks::consume(&mut self.hooks.error_completion_frames);
            let never = self.hooks.never_complete;
            faults.never_complete_drawable_tokens = i32::from(matches!(
                never,
                NeverComplete::Everything | NeverComplete::Drawables
            ));
            faults.never_complete_command_tokens = i32::from(matches!(
                never,
                NeverComplete::Everything | NeverComplete::Commands
            ));
            faults.handler_delay_ms =
                i32::try_from(self.hooks.handler_delay.as_millis()).unwrap_or(i32::MAX);
            faults.completion_delay_ms =
                i32::try_from(self.hooks.completion_delay.as_millis()).unwrap_or(i32::MAX);
            faults.fail_texture_allocation =
                TestHooks::consume(&mut self.hooks.fail_texture_allocation_frames);
            faults.fail_quad_encode = TestHooks::consume(&mut self.hooks.fail_quad_encode_frames);
            faults.retired_token_delay_ms =
                i32::try_from(self.hooks.retired_token_delay.as_millis()).unwrap_or(i32::MAX);
            faults.pause_after_reap_for_token = i32::from(self.hooks.pause_after_reap_for_token);
            faults.abandon_after_prepare =
                TestHooks::consume(&mut self.hooks.abandon_after_prepare_frames);
            faults.skip_next_drawable = TestHooks::consume(&mut self.hooks.skipped_frames);
            faults.capture = i32::from(self.hooks.capture_frames);
            faults.completion_gate = self.frame_gate;
            faults.hold_acquire = self
                .hooks
                .hold_in_acquire
                .as_ref()
                .map_or(std::ptr::null(), Arc::as_ptr);
            faults.hold_after_commit = self
                .hooks
                .hold_after_commit
                .as_ref()
                .map_or(std::ptr::null(), Arc::as_ptr);
            self.hold_acquisition();
            let mut message_buffer = [0_u8; 512];
            let code =
                self.native_frame(rgb, (width, height), &faults, &mut message_buffer, latest);
            self.record_frame(code);
            // Test only: after a frame that committed, the thread stays here, between recording it and moving its ready results into
            // the windows (a step that committed nothing, a busy attempt for one, does not hold: it must be free to retry).
            if let Some(hold) = self
                .hooks
                .hold_before_drain
                .as_ref()
                .filter(|_| code == FRAME_DRAWN)
            {
                // Tests can wait for this acknowledgement before inspecting the published frame snapshot. The same nonzero
                // value continues to hold the thread until the test stores zero; a concurrent release cannot be overwritten.
                let requested = hold.load(Ordering::SeqCst);
                if requested != 0 {
                    let _ =
                        hold.compare_exchange(requested, -1, Ordering::SeqCst, Ordering::SeqCst);
                }
                let limit = Instant::now() + Duration::from_secs(30);
                while hold.load(Ordering::SeqCst) != 0 && Instant::now() < limit {
                    thread::sleep(Duration::from_millis(1));
                }
            }
            self.drain_timing();
            // The step is over only now: recorded, and its ready results moved into the windows.
            lock(&self.shared.metrics).end_step();
            self.shared.metrics_changed.notify_all();
            match code {
                FRAME_DRAWN => {
                    self.boundary = FrameBoundary::Due;
                    self.drawn();
                    // After each frame boundary's adoption the presenter re-checks whether committed revisions
                    // remain and, if so, keeps a frame wanted (the retries of a busy step consumed the want the
                    // boundary pass set).
                    self.want_frame_for_committed();
                }
                FRAME_FAILED => {
                    self.boundary = FrameBoundary::Due;
                    self.fail(text(&message_buffer));
                }
                // Held back by the initial gate: the want was consumed and is not set again; the thread waits for the facts
                // (a commit, a newer frame) and its next attempt runs a frame boundary, where bounded adoption makes progress.
                FRAME_GATED => {
                    self.boundary = FrameBoundary::Due;
                }
                // Skipped, busy or abandoned: the redraw stays pending, and the thread looks again in a moment.
                _ => {
                    if !self.failed {
                        lock(&self.shared.slot).dirty = true;
                    }
                    thread::sleep(POLL);
                }
            }
            // A committed frame publishes its compatibility counters with the frame stats, before `drawn` exposes the frame to
            // its hook. Other outcomes can still change these counters without committing a frame.
            if code != FRAME_DRAWN {
                self.publish_compat();
            }
            // A frame can free what it held (the compatibility hold moved on or was cleared): the release work it queued
            // is run by an ordinary pass now, not at some unrelated wake.
            if !self.failed
                && self
                    .scene
                    .as_ref()
                    .is_some_and(|scene| scene.has_release_work())
            {
                lock(&self.shared.slot).texture_work = true;
            }
            self.poll_while_running();
        }
    }

    /// Copies the scene's compatibility-quad counters into the presenter's stats.
    pub(super) fn publish_compat(&self) {
        let Some(scene) = self.scene.as_ref() else {
            return;
        };
        let counters = scene.compat_stats();
        let mut stats = lock(&self.shared.scene_stats);
        publish_compat_stats(&mut stats, counters);
    }

    /// The legacy quad of a frame as the native step takes it, and the quad whose image must be uploaded because it is not
    /// the resident texture's (`None` when the resident texture already shows it, or there is no quad).
    pub(super) fn quad_to_draw<'q>(
        &self,
        latest: Option<&'q MetalScene>,
    ) -> (Option<NativeQuad>, Option<&'q MetalQuad>) {
        match latest.map(MetalScene::quad) {
            None => (None, None),
            Some(None) => (Some(NativeQuad::NONE), None),
            Some(Some(quad)) => {
                let resident = self
                    .resident
                    .as_ref()
                    .is_some_and(|(image, width, height)| {
                        std::ptr::addr_eq(image.as_ptr(), Arc::as_ptr(quad.pixels()))
                            && (*width, *height) == (quad.width(), quad.height())
                    });
                (Some(NativeQuad::of(quad)), (!resident).then_some(quad))
            }
        }
    }

    /// One native frame step, with the slot's latest value (if there is a slot) as the quad.
    ///
    /// The slot is read here, in the frame, after the gate: a quad published before the first frame is in it.
    /// When the quad's image is not the resident texture's, its pixels go to the native step, which makes the
    /// texture inside the call (admission, allocation and copy happen only in a frame that is being drawn).
    /// The clone of the quad, and with it this thread's only reference to the pixel source, is dropped as
    /// soon as the call returns.
    #[expect(
        clippy::too_many_lines,
        reason = "one frame's ticket, build, gate check and native step read best together"
    )]
    pub(super) fn native_frame(
        &mut self,
        rgb: [f32; 3],
        (width, height): (u32, u32),
        faults: &Faults,
        message_buffer: &mut [u8; 512],
        latest: Option<MetalScene>,
    ) -> i32 {
        let mut faults = *faults;
        let faults = &mut faults;
        // `latest` is the frame taken from the scene's slot at the start of the step (the legacy quad is part of it); the scene
        // source and filter stay with the scene for this attempt's build.
        let mut built_at = 0_u64;
        let generation = latest.as_ref().map(MetalScene::generation);
        let (native, upload_from) = self.quad_to_draw(latest.as_ref());
        let upload = upload_from.map(|quad| {
            let pixels = quad.pixels().pixels();
            NativeUpload {
                pixels: pixels.as_ptr(),
                length: pixels.len(),
            }
        });
        let identity =
            upload_from.map(|quad| (Arc::downgrade(quad.pixels()), quad.width(), quad.height()));
        // The map (milestone 6, slice 1): its description for the native step, with the grids only when their generation is not
        // the one the core holds. `latest` keeps the grids alive until after the call.
        let frame_map = latest.as_ref().and_then(MetalScene::map);
        let map_generation = frame_map.map(MetalMap::generation);
        let map_refusals = frame_map.and_then(MetalMap::refusals).cloned();
        // A test's refusals of the map's images count only in a step that needs a creation (a new input, or a view of another size)
        // **and reaches the allocation** (a busy step does not), so they land on the attempt they name however many other steps run.
        let needs_creation = frame_map.is_some_and(|map| {
            self.map_resident != Some(map.generation()) || self.map_target != Some(map.view())
        });
        if needs_creation
            && self.hooks.skip_map_allocations == 0
            && self.hooks.fail_map_allocations > 0
        {
            faults.fail_texture_allocation = 1;
        }
        let inject_palette_failure = frame_map.is_some_and(|map| {
            self.map_resident != Some(map.generation())
                && self.hooks.fail_map_palette_allocations > 0
        });
        faults.fail_overlay_palette_allocation = i32::from(inject_palette_failure);
        let map_view = frame_map.map(MetalMap::view);
        let native_map =
            frame_map.map(|map| NativeMap::of(map, self.map_resident != Some(map.generation())));
        let mut result = NativeQuadResult::default();
        let native_core = self.core.0.as_ptr();
        let instances = self.instances;
        let mut step = |ticket: *const NativeTicket, packet: *const NativePacket| -> i32 {
            // SAFETY: the core is live and used on this thread only; `rgb`, `faults`, the quad, the upload (whose
            // pixels `latest` keeps alive until after the call), the ticket (the frame's own seam, valid for the
            // call), the result and the message buffer are valid for the call.
            unsafe {
                ck_pr_frame_quad(
                    native_core,
                    rgb.as_ptr(),
                    width,
                    height,
                    faults,
                    native.as_ref().map_or(std::ptr::null(), std::ptr::from_ref),
                    upload.as_ref().map_or(std::ptr::null(), std::ptr::from_ref),
                    packet,
                    native_map
                        .as_ref()
                        .map_or(std::ptr::null(), std::ptr::from_ref),
                    ticket,
                    &raw mut result,
                    message_buffer.as_mut_ptr().cast::<c_char>(),
                    message_buffer.len(),
                )
            }
        };
        // A scene presenter's frame runs inside a ledger ticket, begun before the frame is built; it is ended by
        // the frame's fate. A frame that could not begin its ticket is skipped (the pass of the next attempt finds
        // out why).
        let mut no_ticket = false;
        let mut busy = false;
        let mut built: Option<FrameCounters> = None;
        let code = match self.scene.as_mut() {
            None => {
                built_at = now_ns();
                step(std::ptr::null(), std::ptr::null())
            }
            Some(scene) => scene
                .frame(&mut |seam| {
                    let started = Instant::now();
                    let mut build_micros = 0;
                    let mut seam: &mut dyn FrameSeam = seam;
                    let mut frame = None;
                    if let Some(buffer) = instances {
                        // The one instance buffer is free to write only once the previous frame's command buffer has
                        // completed (the presenter's one-frame-in-flight cap). That is proven here, by the command
                        // completion token and never by a drawable's presented token or an upload token, before
                        // anything is written; raising the cap needs a buffer per frame in flight.
                        // SAFETY: the core is live and used on this thread only.
                        if unsafe { ck_pr_instance_buffer_free(native_core) } == 0 {
                            busy = true;
                            return (FRAME_BUSY, false);
                        }
                        frame = seam.build(&BuildRequest {
                            size: (width, height),
                            buffer: buffer.base.as_ptr(),
                            capacity: buffer.capacity,
                            scene_capacity: buffer.scene_capacity,
                            chunk: self.hooks.draw_chunk_limit.unwrap_or(u32::MAX),
                            force_out_of_range_at: self.hooks.force_out_of_range_slot_at,
                        });
                        build_micros =
                            u64::try_from(started.elapsed().as_micros()).unwrap_or(u64::MAX);
                    }
                    if frame.as_ref().is_some_and(|built| built.gated) {
                        // The initial gate: nothing is drawn, the native step is not run and the ticket is discarded.
                        return (FRAME_GATED, false);
                    }
                    let packet = frame.as_ref().map(|frame| NativePacket {
                        batches: frame.batches,
                        batch_count: frame.batch_count,
                        filter: frame.filter,
                        checker: frame.checker,
                        table: frame.table,
                        table_slots: frame.table_slots,
                        use_resources: std::ptr::null(),
                        use_count: 0,
                    });
                    let ticket = NativeTicket {
                        userdata: (&raw mut seam).cast::<c_void>(),
                        prepare: Some(prepare_ticket),
                    };
                    // `t2`: the frame is built and the native step is entered.
                    built_at = now_ns();
                    let step_code = step(
                        &raw const ticket,
                        packet.as_ref().map_or(std::ptr::null(), std::ptr::from_ref),
                    );
                    // A scene presenter's frame without a scene source (clear and legacy quad only) has zero scene counters.
                    built = Some(FrameCounters {
                        build_micros,
                        micros: u64::try_from(started.elapsed().as_micros()).unwrap_or(u64::MAX),
                        ..frame.map_or_else(FrameCounters::default, |frame| frame.counters)
                    });
                    (step_code, step_code == FRAME_DRAWN)
                })
                .unwrap_or_else(|| {
                    no_ticket = true;
                    FRAME_SKIPPED
                }),
        };
        self.record_scene_stats(busy, built, code == FRAME_DRAWN);
        self.marks.t2 = built_at;
        self.marks.t3 = result.acquire_begin;
        self.marks.t4 = result.acquire_end;
        self.marks.t5 = result.committed;
        self.submitted = result.submitted;
        self.step_counters = built;
        if no_ticket {
            // Nothing ran: the next attempt starts with a boundary pass, which pumps and finds out why.
            self.boundary = FrameBoundary::Due;
        }
        // The upload is done: this thread lets go of the pixel source now, however the step ended.
        drop(latest);
        if result.uploaded != 0 {
            self.resident = identity;
        } else if result.removed != 0 {
            self.resident = None;
        }
        if result.map_grids != 0 {
            self.map_resident = map_generation;
        }
        // The publisher hears of a refused map once per episode, and of the first success after it (the notice type keeps the
        // episode); the frame was drawn without the map, and the next frame asks again.
        if result.map_refused != 0 {
            // A refused map allocation keeps a redraw wanted: the next normally paced frame (the drawable acquisition paces it, one
            // attempt per frame) asks again with nothing else changing; the first success ends it.
            lock(&self.shared.slot).dirty = true;
        }
        if let Some(refusals) = &map_refusals {
            if result.map_refused != 0 {
                refusals.refused(&text(&result.map_refusal.0));
                self.map_refusing = true;
            } else if result.map_admitted != 0 && self.map_refusing {
                refusals.cleared();
                self.map_refusing = false;
            }
        }
        if needs_creation {
            if result.map_admitted != 0 && self.hooks.skip_map_allocations > 0 {
                self.hooks.skip_map_allocations -= 1;
            } else if result.map_refused != 0 && self.hooks.fail_map_allocations > 0 {
                self.hooks.fail_map_allocations -= 1;
            }
        }
        if inject_palette_failure
            && result.map_refused != 0
            && text(&result.map_refusal.0).contains("overlay-palette")
        {
            self.hooks.fail_map_palette_allocations -= 1;
        }
        if result.map_admitted != 0 {
            self.map_target = map_view;
        }
        self.pending_generation = generation;
        code
    }
}
