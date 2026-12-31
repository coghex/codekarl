//! Single-frame acquisition, recording, submission, and presentation for `Core`.

use std::sync::atomic::Ordering;

use ash::vk;
use ash::vk::Handle as _;

use crate::gpu::{FrameExtras, Gpu};
use crate::hooks::{BuildRecord, DrawnRecord, Event, TestHooks};
use crate::ledger::{Frame, PresentCall, Presented};
use crate::render::{ACQUIRE_TIMEOUT_NS, Fatal, Prep, Prepared, VulkanScene, failure};
use crate::revisions::LedgerError;
use crate::scene::{FrameSeam, SceneObject};
use crate::scene_draw::SceneDraw;
use crate::shared::{PresenterReport, lock};
use crate::slot::QuadSkipped;
use crate::unwind;

use super::timing::HandedOff;
use super::{Core, Step};

impl Core<'_> {
    pub(super) fn step(
        &mut self,
        scene: &mut dyn SceneObject,
        rgb: [f32; 3],
        size: (u32, u32),
    ) -> Result<Step, Fatal> {
        self.service_fences(scene)?;
        if size.0 == 0 || size.1 == 0 {
            return Ok(Step::Suspended);
        }
        let read = scene.read_frame();
        // A frame with a compatibility key draws that quad through the ledger; its legacy quad is not drawn.
        let legacy = VulkanScene::new(read.generation, read.quad.filter(|_| !read.has_compat))
            .with_map(read.map);
        self.retire_for(Some(&legacy));
        if self.needs_rebuild(size) {
            // A surface that is not drawable (a zero extent after the limits) suspends rendering too.
            let caps = self.query_capabilities()?;
            if Gpu::target_extent(&caps, size).is_none() {
                return Ok(Step::Suspended);
            }
            if self.ledger.retired().is_some() {
                // At most one retired swap chain: the rebuild waits, and size changes meanwhile coalesce to the latest size.
                return Ok(Step::Wait);
            }
            if !self.rebuild(size)? {
                return Ok(Step::Wait);
            }
        }
        if self
            .previous
            .is_some_and(|number| !scene.frame_proven(number))
        {
            return Ok(Step::Wait);
        }
        let prepared = match self.prepare(Some(legacy))? {
            Prep::Ready(prepared) => prepared,
            Prep::Wait => return Ok(Step::Wait),
        };
        // A map-only frame has no scene build, but it still submits and presents a GPU draw.
        let map_frame = prepared.map.is_some();
        if self.hooks.capture_frames.is_some()
            && let Some(extent) = self.gpu.current.as_ref().map(|chain| chain.extent)
        {
            self.gpu.ensure_capture(extent).map_err(failure)?;
        }
        let Some(frame) = self.ledger.take_frame() else {
            return Ok(Step::Wait);
        };
        self.hold_acquisition();
        let mut outcome: Option<Result<Step, Fatal>> = None;
        let began = scene.frame_dyn(&mut |seam| {
            let (result, submission) = self.frame(seam, frame, rgb, &prepared, map_frame);
            outcome = Some(result);
            submission
        });
        if !began {
            self.ledger.return_unused(frame);
            return Ok(Step::Wait);
        }
        outcome.unwrap_or(Ok(Step::Wait))
    }

    #[expect(
        clippy::too_many_lines,
        reason = "acquire, build, record, submit and present are one frame and read best together"
    )]
    fn frame(
        &mut self,
        seam: &mut dyn FrameSeam,
        frame: Frame,
        rgb: [f32; 3],
        prepared: &Prepared,
        map_frame: bool,
    ) -> (Result<Step, Fatal>, Option<crate::FrameSubmission>) {
        let Some(chain_id) = self.gpu.current.as_ref().map(|chain| chain.id) else {
            self.ledger.return_unused(frame);
            return (Ok(Step::Wait), None);
        };
        // ---- acquire ----
        self.timing.marks.t2 = self.shared.metrics.now();
        let injected = TestHooks::next(&mut self.hooks.acquire);
        let acquired = match injected {
            Some(code) if code != vk::Result::SUBOPTIMAL_KHR => Err(code),
            _ => {
                let Some(chain) = self.gpu.current.as_ref() else {
                    self.ledger.return_unused(frame);
                    return (Ok(Step::Wait), None);
                };
                self.gpu
                    .acquire(
                        chain,
                        vk::Semaphore::from_raw(frame.acquire),
                        ACQUIRE_TIMEOUT_NS,
                    )
                    .map(|(index, suboptimal)| (index, suboptimal || injected.is_some()))
            }
        };
        self.timing.marks.t3 = self.shared.metrics.now();
        let index = match acquired {
            Ok((index, suboptimal)) => {
                self.ledger.acquired(index, chain_id);
                self.log(Event::Acquire { index });
                self.suboptimal_pending |= suboptimal;
                index
            }
            Err(code) => {
                self.log(Event::AcquireError(code));
                self.ledger.return_unused(frame);
                return (
                    match code {
                        vk::Result::ERROR_OUT_OF_DATE_KHR => {
                            self.rebuild_wanted = true;
                            Ok(Step::Wait)
                        }
                        vk::Result::TIMEOUT | vk::Result::NOT_READY => Ok(Step::Wait),
                        vk::Result::ERROR_DEVICE_LOST => {
                            self.ledger.device_lost();
                            Err(failure(("vkAcquireNextImageKHR", code)))
                        }
                        other => Err(failure(("vkAcquireNextImageKHR", other))),
                    },
                    None,
                );
            }
        };
        if self.hooks.abandon_frames > 0 {
            self.hooks.abandon_frames -= 1;
            return (self.abandon(&frame, index).map(|()| Step::Wait), None);
        }
        let Some(extent) = self.gpu.current.as_ref().map(|chain| chain.extent) else {
            return (self.abandon(&frame, index).map(|()| Step::Wait), None);
        };
        // ---- build the instances ----
        // Every instance write below depends on the previous submission being proven: one buffer serves one frame in
        // flight. The gate checked it; it is read once more at the write, and a frame whose previous submission is not
        // proven writes nothing.
        let previous_proven = self.previous.is_none_or(|number| seam.proven(number));
        if !previous_proven {
            return (self.abandon(&frame, index).map(|()| Step::Wait), None);
        }
        // The previous frame is proven: its GPU time is read now, before this frame reuses the queries.
        self.timing
            .poll_gpu(&self.gpu, &self.shared.metrics, |number| {
                seam.proven(number)
            });
        let supported = self.pipeline.is_some();
        let built = if supported {
            seam.build(
                (extent.width, extent.height),
                &self.buffer,
                self.limits.max_quads,
            )
        } else {
            self.skip_notice();
            None
        };
        if let Some(builds) = &self.hooks.scene.builds
            && let Some(built) = &built
        {
            lock(builds).push(BuildRecord {
                counters: built.counters,
                previous_proven,
                compat: built.compat,
            });
        }
        if let Some(built) = &built {
            self.timing.built = Some((built.counters, self.bindings.bindless));
        }
        if built.as_ref().is_some_and(|built| built.gated) {
            // Held back by the initial gate: nothing is drawn, the ticket ends not submitted and the image goes back. The
            // want stays (the step waits); the gate parks it until the compatibility key has something to draw.
            return (self.abandon(&frame, index).map(|()| Step::Gated), None);
        }
        if let Some(built) = &built
            && let Err(error) = self
                .buffer
                .flush(usize::try_from(built.counters.instances).unwrap_or(usize::MAX))
        {
            let fatal = Fatal(error.to_string());
            return (self.abandon(&frame, index).and(Err(fatal)), None);
        }
        // ---- record ----
        self.timing.marks.t4 = self.shared.metrics.now();
        let stamps = self.timing.next_queries(self.gpu.has_timestamps());
        let recorded = {
            let draw = match (&built, &self.pipeline) {
                (Some(built), Some(pipeline)) => Some(SceneDraw {
                    pipeline,
                    layout: self.bindings.layout,
                    instances: self.buffer.handle(),
                    batches: seam.batches(),
                    checker: seam.checker_set(),
                    table: seam.table(),
                    samplers: self.bindings.samplers,
                    filter: built.filter,
                }),
                _ => None,
            };
            match self.gpu.current.as_ref() {
                Some(chain) => self.gpu.record_scene_frame(
                    chain,
                    index,
                    rgb,
                    prepared.draw.map(|draw| (draw.params, draw.upload)),
                    draw.as_ref(),
                    FrameExtras {
                        hold: self.hooks.scene.frame_event,
                        stamps,
                        map: prepared.map.clone(),
                    },
                ),
                None => Err((
                    "vkBeginCommandBuffer",
                    vk::Result::ERROR_INITIALIZATION_FAILED,
                )),
            }
        };
        if let Err(call_failure) = recorded {
            let fatal = failure(call_failure);
            return (self.abandon(&frame, index).and(Err(fatal)), None);
        }
        // ---- submit, through the ticket ----
        let Some(cmd) = self.gpu.cmd else {
            let fatal = Fatal("no command buffer".to_owned());
            return (self.abandon(&frame, index).and(Err(fatal)), None);
        };
        if let Some(code) = TestHooks::next(&mut self.hooks.submit) {
            self.queue.inject_submit_error(Some(code));
        }
        let submitted = seam.submit(
            &mut self.queue,
            cmd,
            &[(
                vk::Semaphore::from_raw(frame.acquire),
                vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT,
            )],
            &[vk::Semaphore::from_raw(frame.slot.semaphore)],
        );
        let submission = match submitted {
            Ok(submission) => submission,
            Err(LedgerError::Native(message)) if message.contains("ERROR_DEVICE_LOST") => {
                self.ledger.device_lost();
                return (Err(Fatal(message)), None);
            }
            Err(error) => {
                let message = match error {
                    LedgerError::Native(message) => message,
                    other => format!("the frame could not be submitted: {other:?}"),
                };
                let fatal = Fatal(message);
                return (self.abandon(&frame, index).and(Err(fatal)), None);
            }
        };
        self.ledger.submitted_numbered(&frame, submission.number());
        self.timing.submitted(submission.number(), stamps);
        self.previous = Some(submission.number());
        self.quad_submitted(submission.number(), prepared);
        self.log(Event::Submit);
        // ---- present ----
        (
            self.present(&frame, index, rgb, map_frame),
            Some(submission),
        )
    }

    /// Records the format notice, once per run, and wakes the main loop as after a report.
    pub(super) fn skip_notice(&mut self) {
        if self.notice_given {
            return;
        }
        self.notice_given = true;
        let format = self.gpu.format.format;
        *lock(&self.shared.notice) = Some(QuadSkipped { format });
        self.log(Event::QuadSkipped(format));
        self.shared.wake();
    }

    /// An empty submit that waits on `semaphore` to consume its pending signal, with `fence`, through the queue.
    fn drain(&mut self, semaphore: vk::Semaphore, fence: vk::Fence) -> Result<(), vk::Result> {
        let waits = [semaphore];
        let stages = [vk::PipelineStageFlags::ALL_COMMANDS];
        let info = vk::SubmitInfo::default()
            .wait_semaphores(&waits)
            .wait_dst_stage_mask(&stages);
        self.queue.submit(&info, fence)
    }

    /// An image acquired and not submitted: released with `vkReleaseSwapchainImagesEXT`, and its acquire semaphore's
    /// pending signal consumed by an empty submit that waits on it.
    fn abandon(&mut self, frame: &Frame, index: u32) -> Result<(), Fatal> {
        self.suboptimal_pending = false;
        if let Some(chain) = self.gpu.current.as_ref() {
            match self.gpu.release_image(chain, index) {
                Ok(()) => self.log(Event::ReleaseImages),
                Err(code) => {
                    if code == vk::Result::ERROR_DEVICE_LOST {
                        self.ledger.device_lost();
                    }
                    return Err(failure(("vkReleaseSwapchainImagesEXT", code)));
                }
            }
        }
        match self.drain(
            vk::Semaphore::from_raw(frame.acquire),
            vk::Fence::from_raw(frame.spare_fence),
        ) {
            Ok(()) => {
                self.log(Event::Drain { what: "acquire" });
                self.ledger.abandoned(frame);
                Ok(())
            }
            Err(code) => {
                if code == vk::Result::ERROR_DEVICE_LOST {
                    self.ledger.device_lost();
                }
                Err(failure(("vkQueueSubmit", code)))
            }
        }
    }

    fn present(
        &mut self,
        frame: &Frame,
        index: u32,
        rgb: [f32; 3],
        map_frame: bool,
    ) -> Result<Step, Fatal> {
        let injected = TestHooks::next(&mut self.hooks.present);
        let semaphore = vk::Semaphore::from_raw(frame.slot.semaphore);
        let fence = vk::Fence::from_raw(frame.slot.fence);
        let chain_id = self.gpu.current.as_ref().map_or(0, |chain| chain.id);
        // The presentation feedback is keyed by the present's number (when presentation timing is on).
        let present_id = self.timing.present_id(frame.slot.fence);
        let real = |core: &mut Self| match core.gpu.current.as_ref() {
            Some(chain) => {
                core.gpu
                    .present_on(&mut core.queue, chain, index, semaphore, fence, present_id)
            }
            None => Err(vk::Result::ERROR_SURFACE_LOST_KHR),
        };
        let result: Result<bool, vk::Result> = match (injected, self.gpu.current.is_some()) {
            (_, false) => Err(vk::Result::ERROR_SURFACE_LOST_KHR),
            // A queued error: the real present runs first, so its semaphore wait and fence are queued, and then the ledger
            // sees the injected result.
            (
                Some(
                    code @ (vk::Result::SUBOPTIMAL_KHR
                    | vk::Result::ERROR_OUT_OF_DATE_KHR
                    | vk::Result::ERROR_SURFACE_LOST_KHR),
                ),
                true,
            ) => match (real(self), code) {
                (Err(real), _) if real == vk::Result::ERROR_DEVICE_LOST => Err(real),
                (_, vk::Result::SUBOPTIMAL_KHR) => Ok(true),
                (_, other) => Err(other),
            },
            // Nothing queued: the real call is not made.
            (Some(code), true) => Err(code),
            (None, true) => real(self),
        };
        // The hand-off mark: the present call has returned.
        let handed_at = self.shared.metrics.now();
        let (call, code) = match result {
            Ok(false) => (PresentCall::Success, vk::Result::SUCCESS),
            Ok(true) => (PresentCall::Suboptimal, vk::Result::SUBOPTIMAL_KHR),
            Err(vk::Result::ERROR_OUT_OF_DATE_KHR) => {
                (PresentCall::OutOfDate, vk::Result::ERROR_OUT_OF_DATE_KHR)
            }
            Err(vk::Result::ERROR_SURFACE_LOST_KHR) => {
                (PresentCall::SurfaceLost, vk::Result::ERROR_SURFACE_LOST_KHR)
            }
            Err(
                code @ (vk::Result::ERROR_OUT_OF_HOST_MEMORY
                | vk::Result::ERROR_OUT_OF_DEVICE_MEMORY),
            ) => (PresentCall::OutOfMemory, code),
            Err(code) => {
                self.ledger.device_lost();
                self.log(Event::Present {
                    chain: chain_id,
                    result: code,
                });
                return Err(failure(("vkQueuePresentKHR", code)));
            }
        };
        self.log(Event::Present {
            chain: chain_id,
            result: code,
        });
        match self.ledger.presented(frame, call) {
            Presented::Outstanding { rebuild, fatal } => {
                if let Some(observer) = &self.observer {
                    observer.count_present();
                }
                if fatal {
                    return Err(Fatal(
                        "the surface was lost (VK_ERROR_SURFACE_LOST_KHR)".to_owned(),
                    ));
                }
                if matches!(call, PresentCall::Success | PresentCall::Suboptimal) {
                    let counters = self.counters_for_drawn();
                    self.hand_off(handed_at, present_id, map_frame);
                    self.drawn(rgb, counters);
                }
                if rebuild && call == PresentCall::OutOfDate {
                    self.rebuild_wanted = true;
                }
                let suboptimal =
                    std::mem::take(&mut self.suboptimal_pending) || call == PresentCall::Suboptimal;
                if suboptimal && self.suboptimal_asks_for_a_rebuild()? {
                    self.rebuild_wanted = true;
                }
                Ok(Step::Drawn {
                    again: call == PresentCall::OutOfDate || self.rebuild_wanted,
                })
            }
            Presented::NeedsDrain => {
                match self.drain(semaphore, vk::Fence::from_raw(frame.spare_fence)) {
                    Ok(()) => {
                        self.log(Event::Drain {
                            what: "render-finished",
                        });
                        self.ledger.drain_render(frame.spare_fence);
                    }
                    Err(drain) => {
                        if drain == vk::Result::ERROR_DEVICE_LOST {
                            self.ledger.device_lost();
                        }
                    }
                }
                Err(Fatal(format!("the present failed: {code:?}")))
            }
        }
    }

    /// What the frame about to be queued counted, read only for a test that asked for the drawn records: with `hooks.scene.drawn` unset
    /// this is one `is_some` test.
    fn counters_for_drawn(&self) -> Option<crate::FrameCounters> {
        self.hooks
            .scene
            .drawn
            .is_some()
            .then(|| self.timing.built.map(|(counters, _)| counters))
            .flatten()
    }

    /// The frame was handed to the presentation engine at `handed_at`: its counts and present number go to the step's record.
    fn hand_off(&mut self, handed_at: u64, present_id: Option<u32>, map_frame: bool) {
        let built = self.timing.built.take();
        let (counters, bindless) = match built {
            Some(built) => built,
            // Map passes are GPU draws outside the scene-quads build. Their hand-off still owns
            // frame timing and presentation feedback, with no scene counters to report.
            None if map_frame => (crate::FrameCounters::default(), false),
            None => return,
        };
        self.timing.handed(
            handed_at,
            HandedOff {
                counters,
                table_binds: u64::from(bindless && counters.instances != 0),
                present_id,
            },
        );
    }

    /// A frame was queued for presentation; `counters` is what its build counted, read only when `hooks.scene.drawn` is set.
    fn drawn(&mut self, rgb: [f32; 3], counters: Option<crate::FrameCounters>) {
        self.presented += 1;
        // The one lock the frame count always took; the ordinal is read inside it.
        let ordinal = {
            let mut stats = lock(&self.shared.scene_stats);
            stats.frames += 1;
            stats.frames
        };
        // Only a test sets `drawn`: in production it is `None`, and neither this lock nor the push nor any allocation happens.
        if let Some(drawn) = &self.hooks.scene.drawn {
            lock(drawn).push(DrawnRecord {
                ordinal,
                generation: self.frame_generation,
                // The frame being presented is the last one submitted.
                submission: self.previous.unwrap_or(0),
                counters: counters.unwrap_or_default(),
            });
        }
        if let Some(generation) = self.frame_generation {
            // Value first, flag second: a reader that sees the flag sees a generation.
            self.shared
                .drawn_generation
                .store(generation, Ordering::Release);
            self.shared.drawn_any.store(true, Ordering::Release);
        }
        if let Some(frames) = &self.hooks.frames {
            frames.fetch_add(1, Ordering::SeqCst);
        }
        if let Some(log) = &self.hooks.clear_log {
            lock(log).push(rgb);
        }
        if !self.first_reported {
            self.first_reported = true;
            self.shared.report(PresenterReport::FirstFrameQueued);
        }
        if self
            .hooks
            .panic_after_frames
            .is_some_and(|limit| self.presented >= limit)
        {
            unwind::forced_panic(
                self.hooks.forced_panic_payload,
                "a forced render thread panic",
            );
        }
    }
}
