//! Public admission, reload, stats, configuration, and budget APIs on [`super::ResourceService`].

use std::collections::VecDeque;
#[cfg(feature = "test-support")]
use std::sync::PoisonError;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};

use crate::assets::{Assets, OpenReserveError};
use crate::budget::{DecodeLimits, MAX_DECODED_BYTES, MAX_SIDE};
use crate::ledger::{BudgetKind, Ledger, LedgerId, LedgerIdsExhausted};
use crate::limits::{MAX_PATH_BYTES, ResourceLimits};
use crate::pixels::{CpuPixels, PixelReservation, PixelRevision};
use crate::queue::IndexedQueue;
use crate::registry::{CreateError, HandleError, Lifecycle, TextureKey, TextureRegistry};

#[cfg(test)]
use super::core::Stage;
use super::core::{Core, Counters, Notify, Owed, Shared};
use super::errors::{
    AdmitError, Decoded, LegacyAdmitError, LegacyBudget, Refused, ServiceError, give_back, refused,
};
use super::jobs::{LoaderStats, ServiceStats};
#[cfg(test)]
use super::state::SlotReturned;
use super::state::{Discards, FileSource, Request, ResourceState, Source, Ticket};
use super::worker::{capacity, requeue, take_over};
use super::{JOB_METADATA_BYTES, Mode, RESOURCE_METADATA_BYTES, ResourceService, ServiceWakes};

impl ResourceService {
    /// A service with `limits` and no wakes.
    ///
    /// # Errors
    ///
    /// [`ServiceError`]: a limit outside its range, or an identity that cannot be issued.
    pub fn new(limits: ResourceLimits, mode: Mode) -> Result<Self, ServiceError> {
        Self::with_wakes(limits, mode, ServiceWakes::default())
    }

    /// A service with `limits` and the given wakes.
    ///
    /// # Errors
    ///
    /// As [`new`](Self::new).
    pub fn with_wakes(
        limits: ResourceLimits,
        mode: Mode,
        wakes: ServiceWakes,
    ) -> Result<Self, ServiceError> {
        Self::with_assets(limits, mode, wakes, None)
    }

    /// A service with `limits`, the given wakes and, if there is one, the configured assets root its file sources
    /// ([`load`](Self::load), [`reload`](Self::reload)) open files below. Nothing of the root is looked at yet: it is
    /// resolved by the first job that opens a file, on a loader thread.
    ///
    /// # Errors
    ///
    /// As [`new`](Self::new).
    pub fn with_assets(
        limits: ResourceLimits,
        mode: Mode,
        wakes: ServiceWakes,
        assets: Option<Assets>,
    ) -> Result<Self, ServiceError> {
        Self::build(limits, mode, wakes, assets, LedgerId::allocate())
    }

    pub(crate) fn build(
        limits: ResourceLimits,
        mode: Mode,
        wakes: ServiceWakes,
        assets: Option<Assets>,
        ledger_id: Result<LedgerId, LedgerIdsExhausted>,
    ) -> Result<Self, ServiceError> {
        limits.validate().map_err(ServiceError::Limits)?;
        let ledger = Ledger::new(
            ledger_id,
            u64::from(limits.max_pending_jobs),
            limits.cpu_pixel_bytes,
            limits.metadata_bytes,
        )
        .map_err(ServiceError::Ledger)?;
        let notify = Arc::new(Notify {
            retirement_pending: AtomicBool::new(false),
            wakes,
            shared: OnceLock::new(),
        });
        let wake: crate::registry::RetiringWake = {
            let notify = Arc::clone(&notify);
            Arc::new(move || notify.retirement_work())
        };
        let registry = TextureRegistry::new(limits.max_textures, Some(wake))
            .map_err(ServiceError::Registry)?;
        let id = registry.id();
        let shared = Arc::new(Shared {
            mode,
            limits,
            registry,
            ledger,
            notify: Arc::clone(&notify),
            core: Mutex::new(Core {
                closed: false,
                detached: false,
                jobs: IndexedQueue::new(id),
                file_jobs: IndexedQueue::new(id),
                deferred: Vec::new(),
                retrying: None,
                front_now: false,
                next_seq: 1,
                next_stamp: 0,
                queue_peak: 0,
                loaders_stop: false,
                uploads: IndexedQueue::new(id),
                backend_retire: VecDeque::new(),
                finishing: IndexedQueue::new(id),
                blocked_streak: 0,
                #[cfg(test)]
                visited: 0,
            }),
            wake: Condvar::new(),
            assets: assets.map(Arc::new),
            counters: Counters::default(),
            #[cfg(test)]
            gate: Mutex::new(None),
            #[cfg(test)]
            waiting: std::sync::atomic::AtomicUsize::new(0),
            #[cfg(test)]
            hook: Mutex::new(None),
            #[cfg(feature = "test-support")]
            job_gate: Mutex::new(None),
        });
        // The loaders sleep in `shared`; the registry's retiring wake and a return of CPU bytes wake them through
        // a weak reference, so neither keeps the service alive.
        let _ = notify.shared.set(Arc::downgrade(&shared));
        let weak = Arc::downgrade(&shared);
        shared.ledger.capacity.set_notifier(Box::new(move || {
            if let Some(shared) = weak.upgrade() {
                shared.wake_loaders();
            }
        }));
        Ok(Self { shared })
    }

    /// The limits.
    #[must_use]
    pub fn limits(&self) -> ResourceLimits {
        self.shared.limits
    }

    /// The mode.
    #[must_use]
    pub fn mode(&self) -> Mode {
        self.shared.mode
    }

    /// The identity of this service's budget ledger (shared by its clones).
    #[must_use]
    pub fn ledger_id(&self) -> LedgerId {
        self.shared.ledger.id()
    }

    /// The budgets' numbers and the registry's.
    #[must_use]
    pub fn stats(&self) -> ServiceStats {
        let counters = &self.shared.counters;
        // One look at the queues, the lock released before the figures are assembled.
        let (deferred_now, queue_depth_peak) = {
            let core = self.shared.lock();
            (core.deferred.len(), core.queue_peak as u64)
        };
        ServiceStats {
            jobs: self.shared.ledger.stats(BudgetKind::JobSlots),
            cpu_pixels: self.shared.ledger.stats(BudgetKind::CpuPixelBytes),
            metadata: self.shared.ledger.stats(BudgetKind::MetadataBytes),
            registry: self.shared.registry.stats(),
            loaders: LoaderStats {
                job_panics: counters.job_panics.load(Ordering::SeqCst),
                loop_failures: counters.loop_failures.load(Ordering::SeqCst),
                reservation_attempts: counters.attempts.load(Ordering::SeqCst),
                deferrals: counters.deferrals.load(Ordering::SeqCst),
                deferred_now,
                files_decoded: counters.files_decoded.load(Ordering::SeqCst),
                decoded_bytes: counters.decoded_bytes.load(Ordering::SeqCst),
                queue_depth_peak,
                inline_finishes: counters.inline_finished.load(Ordering::SeqCst),
                inline_refusals: counters.finish_refused.load(Ordering::SeqCst),
                referenced_at_teardown: counters.referenced_at_teardown.load(Ordering::SeqCst),
            },
        }
    }

    /// Gives the service a hold on named file jobs (feature `test-support`: for the tests of the crates built on the
    /// service; there is no such call, and no check in the job, without the feature).
    #[cfg(feature = "test-support")]
    pub fn set_job_gate(&self, gate: Arc<crate::jobgate::JobGate>) {
        *self
            .shared
            .job_gate
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(gate);
    }

    pub(super) fn fire(&self, owed: Owed) {
        let wakes = &self.shared.notify.wakes;
        if owed.jobs
            && let Some(wake) = &wakes.jobs
        {
            wake();
        }
        if owed.uploads
            && let Some(wake) = &wakes.uploads
        {
            wake();
        }
        if owed.retirements {
            self.shared.notify.retirement_work();
        } else if owed.backend
            && let Some(wake) = &wakes.retirements
        {
            wake();
        }
        if owed.loaders {
            self.shared.wake_loaders();
        }
    }

    /// A job slot and its metadata charge, or the refusal.
    pub(super) fn ticket(&self) -> Result<Ticket, AdmitError> {
        let ledger = &self.shared.ledger;
        let slot = ledger
            .reserve(BudgetKind::JobSlots, 1)
            .map_err(|_| AdmitError::JobsFull)?;
        let metadata = ledger
            .reserve(BudgetKind::MetadataBytes, JOB_METADATA_BYTES)
            .map_err(|short| AdmitError::Capacity {
                budget: BudgetKind::MetadataBytes,
                requested: short.requested,
                available: short.available,
            })?;
        Ok(Ticket {
            _slot: slot,
            #[cfg(test)]
            _between: SlotReturned(Arc::downgrade(&self.shared)),
            _metadata: metadata,
        })
    }

    // -----------------------------------------------------------------------------------------
    // Caller side
    // -----------------------------------------------------------------------------------------

    /// Reserves the CPU pixel bytes of a `width` x `height` image, before the caller allocates its buffer (so the
    /// allocation is inside the engine's bound). There is no way to submit pixels without such a reservation.
    ///
    /// # Errors
    ///
    /// [`AdmitError::TooLarge`] for a side outside 1 to 8192 or more than 64 MiB of RGBA8 (checked before any
    /// reservation), [`AdmitError::Capacity`] when the CPU budget cannot cover it.
    pub fn reserve_pixels(&self, width: u32, height: u32) -> Result<PixelReservation, AdmitError> {
        let too_large = AdmitError::TooLarge { width, height };
        if !(1..=MAX_SIDE).contains(&width) || !(1..=MAX_SIDE).contains(&height) {
            return Err(too_large);
        }
        let bytes = u64::from(width)
            .checked_mul(u64::from(height))
            .and_then(|pixels| pixels.checked_mul(4))
            .filter(|bytes| *bytes <= MAX_DECODED_BYTES as u64)
            .ok_or(too_large)?;
        let reservation = self
            .shared
            .ledger
            .reserve(BudgetKind::CpuPixelBytes, bytes)
            .map_err(|short| AdmitError::Capacity {
                budget: BudgetKind::CpuPixelBytes,
                requested: short.requested,
                available: short.available,
            })?;
        Ok(PixelReservation::new(reservation, width, height))
    }

    /// Synchronously decodes and admits a PNG as revision 1, reserving its CPU bytes before the decoder allocates them.
    /// Unlike [`load`](Self::load), this compatibility operation creates no loader job: the finished revision waits
    /// directly for the backend's upload step.
    ///
    /// # Errors
    ///
    /// Returns the original assets error, a shared budget refusal, `Ended`, `NoAssets`, or `Mode(Headless)`. On every
    /// refusal all reservations and decoded pixels are returned and no registry entry remains.
    pub fn create_decoded(&self, name: &str) -> Result<Decoded, LegacyAdmitError> {
        if self.shared.mode != Mode::Backend {
            return Err(LegacyAdmitError::Mode(self.shared.mode));
        }
        let assets = self
            .shared
            .assets
            .as_ref()
            .ok_or(LegacyAdmitError::NoAssets)?;
        {
            let core = self.shared.lock();
            if core.closed {
                return Err(LegacyAdmitError::Ended);
            }
        }

        let opened = assets.open_reserving(name, &DecodeLimits::SHIPPED, |bytes| {
            self.shared.counters.attempts.fetch_add(1, Ordering::SeqCst);
            match self.shared.ledger.reserve(BudgetKind::CpuPixelBytes, bytes) {
                Ok(reservation) => {
                    #[cfg(test)]
                    self.shared.hook_call(Stage::Reserved, None);
                    Ok(reservation)
                }
                Err(short) => Err(short),
            }
        });
        let (image, reservation) = match opened {
            Ok(decoded) => decoded,
            Err(OpenReserveError::Assets(error)) => {
                return Err(LegacyAdmitError::Assets(error));
            }
            Err(OpenReserveError::Refused(short)) => {
                return Err(LegacyAdmitError::Budget {
                    budget: LegacyBudget::CpuPixelBytes,
                    requested: short.requested,
                    available: short.available,
                });
            }
        };
        let (width, height) = (image.width(), image.height());
        let mut discards = Discards::default();
        let mut owed = Owed::default();
        let key = {
            let mut core = self.shared.lock();
            if core.closed {
                return Err(LegacyAdmitError::Ended);
            }
            let charge = self
                .shared
                .ledger
                .reserve(BudgetKind::MetadataBytes, RESOURCE_METADATA_BYTES)
                .map_err(|short| LegacyAdmitError::Budget {
                    budget: LegacyBudget::MetadataBytes,
                    requested: short.requested,
                    available: short.available,
                })?;
            let state = ResourceState::new(charge, false);
            let key = match self.shared.registry.create_returning(state) {
                Ok(key) => key,
                Err((error, state)) => {
                    discards.states.push(state);
                    return Err(match error {
                        CreateError::Closed => LegacyAdmitError::Ended,
                        CreateError::Full { .. } | CreateError::OutOfMemory => {
                            LegacyAdmitError::Budget {
                                budget: LegacyBudget::RegistrySlots,
                                requested: 1,
                                available: 0,
                            }
                        }
                    });
                }
            };
            let revision = PixelRevision::from_decoded(key, 1, image, reservation);
            let _ = self.shared.registry.with_entry_value(key, |state| {
                state.waiting = Some(revision);
            });
            owed.uploads = core.uploads.is_empty();
            core.uploads.push_back(key);
            key
        };
        drop(discards);
        self.fire(owed);
        Ok(Decoded { key, width, height })
    }

    /// Admits a new resource whose first request, revision 1, is `pixels`. Admission is transactional: a registry slot,
    /// the resource's metadata charge and one job slot (with its metadata charge) are all reserved, or none is.
    ///
    /// # Errors
    ///
    /// [`Refused`] with the reason and the pixels (and their reservation) handed back; nothing changed.
    pub fn create_from_pixels(&self, pixels: CpuPixels) -> Result<TextureKey, Refused<CpuPixels>> {
        if !pixels.belongs_to(&self.shared.ledger) {
            return Err(refused(AdmitError::ForeignReservation, pixels));
        }
        let mut discards = Discards::default();
        let mut owed = Owed::default();
        let key = {
            let mut core = self.shared.lock();
            if core.closed {
                return Err(refused(AdmitError::Ended, pixels));
            }
            let ticket = match self.ticket() {
                Ok(ticket) => ticket,
                Err(error) => return Err(refused(error, pixels)),
            };
            let charge = match self
                .shared
                .ledger
                .reserve(BudgetKind::MetadataBytes, RESOURCE_METADATA_BYTES)
            {
                Ok(charge) => charge,
                Err(short) => {
                    return Err(refused(
                        AdmitError::Capacity {
                            budget: BudgetKind::MetadataBytes,
                            requested: short.requested,
                            available: short.available,
                        },
                        pixels,
                    ));
                }
            };
            let state = ResourceState::new(charge, self.shared.mode == Mode::Headless);
            let key = match self.shared.registry.create_returning(state) {
                Ok(key) => key,
                Err((error, state)) => {
                    // The state comes back to be dropped after the locks are released.
                    discards.states.push(state);
                    let error = match error {
                        CreateError::Closed => AdmitError::Ended,
                        CreateError::Full { .. } | CreateError::OutOfMemory => {
                            AdmitError::RegistryFull
                        }
                    };
                    return Err(refused(error, pixels));
                }
            };
            let stamp = core.stamp();
            let mut request = Some(Request {
                revision: 1,
                source: Source::Pixels(pixels),
                ticket,
                stamp,
            });
            let _ = self
                .shared
                .registry
                .with_entry_value(key, |state| state.queued = request.take());
            if let Some(request) = request {
                discards.requests.push(request);
            }
            owed.jobs = core.jobs.is_empty() && core.file_jobs.is_empty();
            owed.loaders = true;
            core.push_job(key);
            key
        };
        drop(discards);
        self.fire(owed);
        Ok(key)
    }

    /// Admits the next revision of an existing resource. It needs live public ownership. A queued request is replaced in
    /// place (its pixels and CPU reservation are dropped, and its job slot passes to the new request, so this succeeds
    /// even when the job budget is full); otherwise it takes a new job slot. Every older revision is superseded: an
    /// executing job's result will be discarded, a revision waiting for upload is dropped at once, and a revision the
    /// backend has taken will be rejected at commit. A resource loaded from a file is [`reload`](Self::reload)ed
    /// instead (`NotACpuSource`).
    ///
    /// # Errors
    ///
    /// [`Refused`] with the reason and the pixels handed back; nothing changed.
    pub fn replace_pixels(
        &self,
        key: TextureKey,
        pixels: CpuPixels,
    ) -> Result<u64, Refused<CpuPixels>> {
        if !pixels.belongs_to(&self.shared.ledger) {
            return Err(refused(AdmitError::ForeignReservation, pixels));
        }
        let mut discards = Discards::default();
        let mut owed = Owed::default();
        let mut source = Some(pixels);
        let revision = {
            let mut core = self.shared.lock();
            if core.closed {
                return Err(give_back(AdmitError::Ended, &mut source));
            }
            let fresh_stamp = core.stamp();
            let outcome = self
                .shared
                .registry
                .with_entry_lifecycle(key, |life, state| {
                    if !matches!(life, Lifecycle::Live { public: true, .. }) {
                        return Err(AdmitError::Handle(HandleError::Stale(key)));
                    }
                    if state.file.is_some() {
                        return Err(AdmitError::NotACpuSource);
                    }
                    let Some(revision) = state.requested.checked_add(1) else {
                        return Err(AdmitError::RevisionsExhausted);
                    };
                    let (ticket, stamp) = match state.queued.take() {
                        // Replaced in place: the old job slot passes to the new request, which keeps its place.
                        Some(old) => take_over(old, &mut discards),
                        None => (self.ticket()?, fresh_stamp),
                    };
                    let Some(pixels) = source.take() else {
                        return Err(AdmitError::Ended);
                    };
                    state.queued = Some(Request {
                        revision,
                        source: Source::Pixels(pixels),
                        ticket,
                        stamp,
                    });
                    state.requested = revision;
                    // A revision waiting for upload is superseded: dropped at once, and its position in the upload
                    // queue goes with it (a replacement is new work, queued when its own job completes).
                    let superseded = state.waiting.take().map(|waiting| {
                        discards.revisions.push(waiting);
                    });
                    Ok((revision, state.executing.is_none(), superseded.is_some()))
                });
            match outcome {
                Ok(Ok((revision, runnable, superseded))) => {
                    if superseded {
                        core.uploads.remove(key.slot());
                    }
                    requeue(
                        &mut core,
                        &self.shared.ledger,
                        key,
                        false,
                        runnable,
                        &mut owed,
                    );
                    revision
                }
                Ok(Err(error)) => return Err(give_back(error, &mut source)),
                Err(error) => return Err(give_back(AdmitError::Handle(error), &mut source)),
            }
        };
        drop(discards);
        self.fire(owed);
        Ok(revision)
    }

    /// Admits a new resource loaded from the PNG file `name` below the configured assets root; its first request,
    /// revision 1, is a file job. **On the caller's thread this makes no file-system call** (`docs/scene-design.md`
    /// §5.2): it checks the name's length and rules and then admits transactionally, as
    /// [`create_from_pixels`](Self::create_from_pixels) does (a registry slot, the resource's metadata charge plus the
    /// name's length, one job slot with its metadata charge). The file is opened and decoded by a job; its failures
    /// arrive asynchronously in [`status`](Self::status). Each call makes a new resource, even for a name already
    /// loaded (there is no implicit deduplication).
    ///
    /// # Errors
    ///
    /// [`AdmitError::NoAssets`] without a configured root, [`AdmitError::PathTooLong`] over [`MAX_PATH_BYTES`] bytes
    /// (checked first, so a refused name in a message is bounded), [`AdmitError::Name`] for a name [`Assets::check_name`]
    /// refuses, and the capacity, `Ended` and handle errors of any admission. Nothing changes on a refusal.
    pub fn load(&self, name: &str) -> Result<TextureKey, AdmitError> {
        if self.shared.assets.is_none() {
            return Err(AdmitError::NoAssets);
        }
        if name.len() > MAX_PATH_BYTES {
            return Err(AdmitError::PathTooLong { bytes: name.len() });
        }
        Assets::check_name(name).map_err(|error| AdmitError::Name(error.to_string()))?;
        // Allocated before the lock.
        let name: Arc<str> = Arc::from(name);
        let mut discards = Discards::default();
        let mut owed = Owed::default();
        let key = {
            let mut core = self.shared.lock();
            if core.closed {
                return Err(AdmitError::Ended);
            }
            let ticket = self.ticket()?;
            let ledger = &self.shared.ledger;
            let charge = ledger
                .reserve(BudgetKind::MetadataBytes, RESOURCE_METADATA_BYTES)
                .map_err(|short| capacity(BudgetKind::MetadataBytes, short))?;
            let name_charge = ledger
                .reserve(BudgetKind::MetadataBytes, name.len() as u64)
                .map_err(|short| capacity(BudgetKind::MetadataBytes, short))?;
            let mut state = ResourceState::new(charge, self.shared.mode == Mode::Headless);
            state.file = Some(FileSource {
                name,
                _charge: name_charge,
            });
            let key = match self.shared.registry.create_returning(state) {
                Ok(key) => key,
                Err((error, state)) => {
                    // The state comes back to be dropped after the locks are released.
                    discards.states.push(state);
                    return Err(match error {
                        CreateError::Closed => AdmitError::Ended,
                        CreateError::Full { .. } | CreateError::OutOfMemory => {
                            AdmitError::RegistryFull
                        }
                    });
                }
            };
            let stamp = core.stamp();
            let mut request = Some(Request {
                revision: 1,
                source: Source::File,
                ticket,
                stamp,
            });
            let _ = self
                .shared
                .registry
                .with_entry_value(key, |state| state.queued = request.take());
            if let Some(request) = request {
                discards.requests.push(request);
            }
            owed.jobs = core.jobs.is_empty() && core.file_jobs.is_empty();
            owed.loaders = true;
            core.push_file_job(key);
            key
        };
        drop(discards);
        self.fire(owed);
        Ok(key)
    }

    /// Admits the next revision of a **file** resource: the same name, decoded again by a new job, with the coalescing
    /// of [`replace_pixels`](Self::replace_pixels) (a queued request, a deferred one included, is replaced in place and
    /// keeps its job slot). It needs live public ownership. A failed reload changes neither the committed nor the shown
    /// revision (`docs/scene-design.md` §5.3): the old content stays, with the error beside it. There is no file watching.
    ///
    /// # Errors
    ///
    /// [`AdmitError::NotAFileSource`] for a resource made from a Rust buffer, and the handle, capacity and `Ended`
    /// errors of any admission. Nothing changes on a refusal.
    pub fn reload(&self, key: TextureKey) -> Result<u64, AdmitError> {
        let mut discards = Discards::default();
        let mut owed = Owed::default();
        let revision = {
            let mut core = self.shared.lock();
            if core.closed {
                return Err(AdmitError::Ended);
            }
            let fresh_stamp = core.stamp();
            let outcome = self
                .shared
                .registry
                .with_entry_lifecycle(key, |life, state| {
                    if !matches!(life, Lifecycle::Live { public: true, .. }) {
                        return Err(AdmitError::Handle(HandleError::Stale(key)));
                    }
                    if state.file.is_none() {
                        return Err(AdmitError::NotAFileSource);
                    }
                    let Some(revision) = state.requested.checked_add(1) else {
                        return Err(AdmitError::RevisionsExhausted);
                    };
                    let (ticket, stamp) = match state.queued.take() {
                        Some(old) => take_over(old, &mut discards),
                        None => (self.ticket()?, fresh_stamp),
                    };
                    state.queued = Some(Request {
                        revision,
                        source: Source::File,
                        ticket,
                        stamp,
                    });
                    state.requested = revision;
                    let superseded = state.waiting.take().map(|waiting| {
                        discards.revisions.push(waiting);
                    });
                    Ok((revision, state.executing.is_none(), superseded.is_some()))
                });
            match outcome {
                Ok(Ok((revision, runnable, superseded))) => {
                    if superseded {
                        core.uploads.remove(key.slot());
                    }
                    requeue(
                        &mut core,
                        &self.shared.ledger,
                        key,
                        true,
                        runnable,
                        &mut owed,
                    );
                    revision
                }
                Ok(Err(error)) => return Err(error),
                Err(error) => return Err(AdmitError::Handle(error)),
            }
        };
        drop(discards);
        self.fire(owed);
        Ok(revision)
    }
}
