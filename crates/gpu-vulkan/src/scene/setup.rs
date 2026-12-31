//! [`SceneSetup`] construction and the concrete render-thread scene driver implementation.

use std::hash::Hash;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Instant;

use ash::vk;

use crate::Error;
use crate::batch::{Batch, InstanceLayout};
use crate::context::{RenderQueue, VulkanContext};
use crate::frame::{VulkanFrame, VulkanFrameSlot};
use crate::gate::BindlessLimits;
use crate::metrics::MetricsClock;
use crate::revisions::{
    BindingChoice, BindingNotice, CheckerProgress, FrameSubmission, FrameTicket, LedgerError,
    LedgerEvent, LedgerLimits, LedgerProof, TextureLedger,
};
use crate::scene_draw::InstanceBuffer;
use crate::slot::SlotWake;
use crate::textures::{TestHooks as TextureTestHooks, TextureLimits, TextureWakes};

use super::{
    Boundary, BuiltFrame, CHECKER_SIDE, CheckerSource, CompatOutcome, FrameRead, FrameSeam,
    HeldCompat, PassOutcome, Pumped, SceneBindings, SceneLimits, SceneObject, SceneSetup,
    SceneStart, Scratch, TextureDriver, TicketEnding, UploadCounts, build_frame, checker_pixels,
};

impl SceneSetup {
    /// The clock the presenter takes its frame-timing marks from (nanoseconds, monotonic, never zero): the application's, so one
    /// measurement window is one interval on one clock for every owner. Without one the presenter uses a clock of its own.
    #[must_use]
    pub fn with_clock(mut self, clock: MetricsClock) -> Self {
        self.1 = Some(clock);
        self
    }

    /// A scene over `context`. `bindless` is the tables' slot count: the device gate decides at the scene's start whether the
    /// textures are bound through the bindless tables or, with one notice, through per-revision sets (the owner's logged
    /// fallback). `texture_hooks` are the store's fault switches (tests only; `None` in production).
    #[expect(
        clippy::too_many_arguments,
        reason = "the context, the four limits, the driver, the frame slot and the hook set the specification names"
    )]
    pub fn new<K, D>(
        context: Arc<VulkanContext>,
        texture_limits: TextureLimits,
        ledger_limits: LedgerLimits,
        max_textures: usize,
        bindless: BindlessLimits,
        limits: SceneLimits,
        driver: D,
        frames: Arc<VulkanFrameSlot<K>>,
        texture_hooks: Option<TextureTestHooks>,
    ) -> Self
    where
        K: Copy + Eq + Hash + Send + 'static,
        D: TextureDriver<K> + 'static,
    {
        Self::with_binding_choice(
            context,
            texture_limits,
            ledger_limits,
            max_textures,
            BindingChoice::Auto(bindless),
            limits,
            driver,
            frames,
            texture_hooks,
        )
    }

    /// [`new`](Self::new) with the binding forced: [`BindingChoice::PerRevision`] is the baseline a measurement compares the
    /// bindless mode against, and the tests of the per-revision path. No configuration, `start_scene` or production path
    /// reaches it.
    #[doc(hidden)]
    #[expect(
        clippy::too_many_arguments,
        reason = "new's arguments with the binding choice in place of the slot count"
    )]
    pub fn with_binding_choice<K, D>(
        context: Arc<VulkanContext>,
        texture_limits: TextureLimits,
        ledger_limits: LedgerLimits,
        max_textures: usize,
        binding: BindingChoice,
        limits: SceneLimits,
        driver: D,
        frames: Arc<VulkanFrameSlot<K>>,
        texture_hooks: Option<TextureTestHooks>,
    ) -> Self
    where
        K: Copy + Eq + Hash + Send + 'static,
        D: TextureDriver<K> + 'static,
    {
        Self(
            Arc::new(Parts {
                context,
                texture_limits,
                ledger_limits,
                max_textures,
                binding,
                limits,
                driver: Mutex::new(Some(driver)),
                frames,
                texture_hooks,
            }),
            None,
        )
    }
}

struct Parts<K, D> {
    context: Arc<VulkanContext>,
    texture_limits: TextureLimits,
    ledger_limits: LedgerLimits,
    max_textures: usize,
    binding: BindingChoice,
    limits: SceneLimits,
    driver: Mutex<Option<D>>,
    frames: Arc<VulkanFrameSlot<K>>,
    texture_hooks: Option<TextureTestHooks>,
}

impl<K, D> SceneStart for Parts<K, D>
where
    K: Copy + Eq + Hash + Send + 'static,
    D: TextureDriver<K> + 'static,
{
    fn context(&self) -> Arc<VulkanContext> {
        Arc::clone(&self.context)
    }

    fn start(
        &self,
        wakes: TextureWakes,
        log: Option<Arc<Mutex<Vec<TicketEnding>>>>,
    ) -> Result<Box<dyn SceneObject>, Error> {
        let driver = self
            .driver
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
            .ok_or_else(|| Error("the scene was already started".to_owned()))?;
        let ledger = TextureLedger::start_with_binding(
            Arc::clone(&self.context),
            self.texture_limits,
            self.ledger_limits,
            self.max_textures,
            self.binding,
            wakes,
            self.texture_hooks.clone().unwrap_or_default(),
        )?;
        // The most distinct keys one frame resolves: an instance for each of the `max_quads` it has room for. The ledger keeps
        // a ticket's map for the next frame only within this bound (CK-148); the setting is made once, before any frame, so a
        // refusal is a programming error.
        ledger
            .set_spare_limit(self.limits.max_quads.saturating_add(2))
            .map_err(|error| Error(format!("the ledger's spare limit was refused: {error:?}")))?;
        // The checker's upload, through the store as a baseline item (a refusal is the checker's failure, which the
        // presenter reports before any frame).
        let _ = ledger.start_checker(
            CHECKER_SIDE,
            CHECKER_SIDE,
            Arc::new(CheckerSource(checker_pixels())),
        );
        Ok(Box::new(SceneState {
            ledger,
            driver,
            held: Vec::new(),
            proof: None,
            log,
            frames: Arc::clone(&self.frames),
            current: None,
            scratch: Some(Scratch::default()),
            drawn: None,
            blocked: None,
        }))
    }

    fn limits(&self) -> SceneLimits {
        self.limits
    }

    fn instance_layout(&self) -> Result<InstanceLayout, Error> {
        let BindingChoice::Auto(bindless) = self.binding else {
            return Ok(InstanceLayout::PER_REVISION);
        };
        let bindless =
            bindless.validate(self.max_textures, self.ledger_limits.max_extra_revisions)?;
        let caps = self.context.bindless_caps();
        if !crate::gate::evaluate(caps, bindless.texture_slots).is_empty() {
            return Ok(InstanceLayout::PER_REVISION);
        }
        InstanceLayout::bindless(caps.limits.min_vertex_input_binding_stride_alignment)
            .ok_or_else(|| Error("the bindless instance stride overflows".to_owned()))
    }

    fn register_wake(&self, wake: SlotWake) {
        self.frames.register_wake(wake);
    }

    fn clear_wake(&self) {
        self.frames.clear_wake();
    }
}

struct SceneState<K: Copy + Eq + Hash + Send + 'static, D> {
    ledger: TextureLedger<K>,
    driver: D,
    /// The logical events the last pump produced, for the next driver pass.
    held: Vec<LedgerEvent<K>>,
    proof: Option<LedgerProof>,
    log: Option<Arc<Mutex<Vec<TicketEnding>>>>,
    /// The renderer's latest-value slot of frames.
    frames: Arc<VulkanFrameSlot<K>>,
    /// The frame read for the attempt in progress.
    current: Option<VulkanFrame<K>>,
    /// Taken by the seam of a frame and put back after it.
    scratch: Option<Scratch<K>>,
    /// The last compatibility image a committed frame drew. The ledger holds its revision for as long as this is set.
    drawn: Option<HeldCompat<K>>,
    /// The compatibility key of the frame held back by the initial gate, if any.
    blocked: Option<K>,
}

impl<K: Copy + Eq + Hash + Send + 'static, D> SceneState<K, D> {
    /// What a frame's ending means for the compatibility quad. Called after the ticket ended; a frame that was only
    /// *attempted* (not submitted) never changes what was last drawn.
    fn note_compat(&mut self, outcome: &CompatOutcome<K>, submitted: bool) {
        match *outcome {
            CompatOutcome::Gated(key) => self.blocked = Some(key),
            CompatOutcome::Drew(drawn) if submitted => {
                self.blocked = None;
                // The image just drawn is the one kept on screen: hold its revision (a newer hold releases the older).
                if self.ledger.hold_compat(drawn.key, drawn.revision).is_ok() {
                    self.drawn = Some(drawn);
                }
            }
            CompatOutcome::Absent if submitted => {
                // A drawn frame that drew nothing for the compatibility quad clears what was kept.
                self.drawn = None;
                self.blocked = None;
                self.ledger.release_compat_hold();
            }
            _ => {}
        }
    }

    fn record(&self, ending: TicketEnding) {
        if let Some(log) = &self.log {
            log.lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(ending);
        }
    }
}

/// The ticket of one frame step, as the frame step sees it.
struct TicketSeam<'t, 'a, K: Copy + Eq + Hash + Send + 'static> {
    ledger: &'a TextureLedger<K>,
    ticket: &'t FrameTicket<'a, K>,
    frame: Option<VulkanFrame<K>>,
    scratch: Scratch<K>,
    checker: vk::DescriptorSet,
    /// The table version's set this ticket pinned (null in the per-revision mode).
    table: vk::DescriptorSet,
    /// The image the last committed frame drew for the compatibility quad.
    drawn: Option<HeldCompat<K>>,
    /// What this frame did with the compatibility quad.
    outcome: CompatOutcome<K>,
}

impl<K: Copy + Eq + Hash + Send + 'static> FrameSeam for TicketSeam<'_, '_, K> {
    fn build(
        &mut self,
        size: (u32, u32),
        buffer: &InstanceBuffer,
        max_quads: usize,
    ) -> Option<BuiltFrame> {
        let frame = self.frame.as_ref()?;
        let (built, outcome) = build_frame(
            self.ticket,
            frame,
            size,
            buffer,
            max_quads,
            &mut self.scratch,
            self.drawn,
        )?;
        self.outcome = outcome;
        Some(built)
    }

    fn batches(&self) -> &[Batch] {
        &self.scratch.batches
    }

    fn checker_set(&self) -> vk::DescriptorSet {
        self.checker
    }

    fn table(&self) -> vk::DescriptorSet {
        self.table
    }

    fn proven(&self, number: u64) -> bool {
        self.ledger.frame_proven_number(number)
    }

    fn submit(
        &mut self,
        queue: &mut RenderQueue,
        command_buffer: vk::CommandBuffer,
        waits: &[(vk::Semaphore, vk::PipelineStageFlags)],
        signals: &[vk::Semaphore],
    ) -> Result<FrameSubmission, LedgerError> {
        self.ticket.submit(queue, command_buffer, waits, signals)
    }
}

impl<K, D> SceneObject for SceneState<K, D>
where
    K: Copy + Eq + Hash + Send + 'static,
    D: TextureDriver<K>,
{
    fn read_frame(&mut self) -> FrameRead {
        let frame = self.frames.latest();
        // Each newer frame gives the ledger its current compatibility key (one slot), so a failed upload of it is also the
        // presenter's, whatever was placed.
        self.ledger.set_compat_key(frame.compat_key().copied());
        let read = FrameRead {
            generation: frame.generation(),
            quad: frame.quad().cloned(),
            has_compat: frame.compat_key().is_some(),
            map: frame.map().cloned(),
        };
        self.current = Some(frame);
        read
    }

    fn frame_gate_open(&self) -> bool {
        let Some(blocked) = self.blocked else {
            return true;
        };
        // A newer frame with another compatibility key (replaced, or cleared) re-evaluates; so does the gating key having
        // something to adopt or draw. Both are facts read now, so no wake can be lost.
        self.frames.latest().compat_key().copied() != Some(blocked)
            || self.ledger.has_committed_or_active(blocked)
    }

    fn checker(&mut self) -> CheckerProgress {
        self.ledger.checker_progress()
    }

    fn baseline_bytes(&self) -> u64 {
        self.ledger.checker_bytes()
    }

    fn pump(&mut self, queue: &mut RenderQueue) -> Pumped {
        // The key is marked before the pump that may see its failure: an upload failing before any frame was built is
        // classified all the same.
        let marked = self.frames.latest().compat_key().copied();
        self.ledger.set_compat_key(marked);
        let mut events = Vec::new();
        let before = self.ledger.upload_stats().batches_completed;
        let more = self.ledger.pump(queue, &mut events);
        let mut failure = None;
        events.retain(|event| match event {
            LedgerEvent::GpuFailure { message } => {
                failure.get_or_insert_with(|| message.clone());
                false
            }
            // The presenter's observation of a compatibility upload failure; the driver keeps the ordinary
            // `UploadFailed` of the same failure (the service's status shows it).
            LedgerEvent::CompatUploadFailed { reason, .. } => {
                failure.get_or_insert_with(|| {
                    format!("the legacy quad's image upload failed: {reason}")
                });
                false
            }
            _ => true,
        });
        let progressed =
            self.ledger.upload_stats().batches_completed != before || !events.is_empty();
        self.held.extend(events);
        Pumped {
            failure,
            more,
            progressed,
        }
    }

    fn has_release_work(&self) -> bool {
        self.ledger.has_release_work()
    }

    fn envelope_ready(&self) -> bool {
        self.ledger.envelope_ready_unsubmitted()
    }

    fn gpu_outstanding(&self) -> bool {
        self.ledger.has_submitted() || self.ledger.frame_pending() || self.ledger.has_release_work()
    }

    fn frame_proven(&self, number: u64) -> bool {
        self.ledger.frame_proven_number(number)
    }

    fn bindings(&self) -> SceneBindings {
        SceneBindings {
            layout: self.ledger.pipeline_layout(),
            samplers: self.ledger.sampler_sets(),
            bindless: self.ledger.bindless_slots() != 0,
        }
    }

    fn binding_notice(&mut self) -> Option<BindingNotice> {
        self.ledger.take_binding_notice()
    }

    fn bindless_slots(&self) -> u32 {
        self.ledger.bindless_slots()
    }

    fn drive(&mut self, boundary: Boundary) -> PassOutcome {
        let events = std::mem::take(&mut self.held);
        self.driver.pass(&mut self.ledger, boundary, events)
    }

    fn observe(&mut self) -> Option<String> {
        // The checker's outcome too: a checker whose upload failed while the presenter is stopping is still a failure,
        // reported before anything is released. The presenter's exactly-once latch keeps it from being reported twice.
        let ledger = self.ledger.observe_failure();
        match self.ledger.checker_progress() {
            CheckerProgress::Failed(reason) => ledger.or(Some(reason)),
            CheckerProgress::Pending | CheckerProgress::Resident => ledger,
        }
    }

    fn has_committed(&self) -> bool {
        self.ledger.has_committed()
    }

    fn uploads(&self) -> UploadCounts {
        let stats = self.ledger.upload_stats();
        let (adopted, first_adopted_ns, last_adopted_ns) = self.ledger.adoption_counts();
        UploadCounts {
            adopted,
            first_adopted_ns,
            last_adopted_ns,
            textures_created: stats.textures_created,
            uploads_submitted: stats.batches_submitted,
            uploads_completed: stats.batches_completed,
            texture_bytes_peak: stats.texture_bytes_peak,
            staging_bytes_peak: stats.staging_bytes_peak,
        }
    }

    fn frame_dyn(
        &mut self,
        run: &mut dyn FnMut(&mut dyn FrameSeam) -> Option<FrameSubmission>,
    ) -> bool {
        let ticket = match self.ledger.begin_frame() {
            Ok(ticket) => ticket,
            Err(error) => {
                self.record(TicketEnding::Refused(format!("{error:?}")));
                return false;
            }
        };
        let checker = self
            .ledger
            .checker_set()
            .unwrap_or_else(vk::DescriptorSet::null);
        let (submission, scratch, outcome) = {
            let mut seam = TicketSeam {
                ledger: &self.ledger,
                ticket: &ticket,
                frame: self.current.take(),
                scratch: self.scratch.take().unwrap_or_default(),
                checker,
                table: ticket.table().unwrap_or_else(vk::DescriptorSet::null),
                drawn: self.drawn,
                outcome: CompatOutcome::Absent,
            };
            let submission = run(&mut seam);
            (submission, seam.scratch, seam.outcome)
        };
        self.scratch = Some(scratch);
        // The ticket ends exactly as the frame did: submitted -> the submit ended it (its pins wait for the proof);
        // anything else -> not submitted. A ticket dropped without an ending would be uncertain, never this.
        if submission.is_some() {
            // `FrameTicket::submit` already ended the ticket; dropping it only returns its maps.
            drop(ticket);
            self.record(TicketEnding::Submitted);
        } else {
            match ticket.not_submitted() {
                Ok(()) => self.record(TicketEnding::Discarded),
                Err(error) => self.record(TicketEnding::Refused(format!("{error:?}"))),
            }
        }
        self.note_compat(&outcome, submission.is_some());
        true
    }

    fn prove(&mut self, deadline: Instant) -> Option<String> {
        let proof = self.ledger.prove(deadline);
        if proof.is_complete() {
            self.proof = Some(proof);
            None
        } else {
            self.proof = None;
            Some(
                proof
                    .reason()
                    .unwrap_or("the texture ledger's proof is incomplete")
                    .to_owned(),
            )
        }
    }

    fn release(&mut self) -> Result<(), String> {
        let proof = self
            .proof
            .take()
            .ok_or_else(|| "no complete proof of the texture ledger to release with".to_owned())?;
        self.ledger.release(proof)
    }
}
