//! Per-frame texture resolution tickets and borrowed native texture handles.

use std::{
    cell::{Cell, RefCell},
    collections::hash_map::Entry,
    hash::Hash,
    marker::PhantomData,
    time::Duration,
};

use crate::{
    Error,
    bindless::TableView,
    hash::{FrameMap, FrameSet},
    textures::{FrameCommandBuffer, FrameCompletion, NativeTexture, new_command_token},
};

use super::reap::{latch_failure, reap_completed_ticket, release_table_pin};
use super::{
    LedgerError, LedgerEvent, LedgerState, PendingTicket, RevisionId, RevisionState, TextureLedger,
    UncertainTicket, faults,
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum TicketPhase {
    Building,
    Submitting,
    Ended,
}

/// One frame's exact revision pins. Dropping before an explicit end conservatively retains pins.
pub struct FrameTicket<'a, K: Copy + Eq + Hash + Send + 'static> {
    pub(super) ledger: &'a TextureLedger<K>,
    pub(super) pins: RefCell<Vec<RevisionId<K>>>,
    /// The revisions in `pins`, for the "already pinned" test: a scan of `pins` per distinct key would make resolving a
    /// frame's textures quadratic in their number (CK-116 found it at 4,096 distinct textures).
    pub(super) pinned: RefCell<FrameSet<RevisionId<K>>>,
    pub(super) resolved: RefCell<FrameMap<K, Option<u64>>>,
    pub(super) completion: RefCell<Option<FrameCompletion>>,
    pub(super) table_version: Option<usize>,
    pub(super) phase: Cell<TicketPhase>,
}

#[expect(
    clippy::missing_errors_doc,
    reason = "transition failures are named by LedgerError"
)]
impl<K: Copy + Eq + Hash + Send + 'static> FrameTicket<'_, K> {
    /// The direct resource-ID table and epoch pinned by this frame, when bindless is enabled.
    #[must_use]
    pub fn bindless(&self) -> Option<TableView> {
        let version = self.table_version?;
        self.ledger
            .bindless
            .borrow()
            .as_ref()
            .map(|bindless| bindless.tables.view(version))
    }

    /// Resolves the exact active revision, pinning it at most once per key. The first successful lookup is cached for this
    /// ticket: an explicit later [`TextureLedger::retire_key`] does not change a cached answer, and repeated calls may still
    /// resolve that pinned Retired revision until the ticket ends. The direct revision pin keeps its texture alive. A first
    /// lookup after retirement returns `None`.
    pub fn resolve(&self, key: K) -> Option<FrameTexture<'_>> {
        if self.phase.get() != TicketPhase::Building {
            return None;
        }
        let mut state = self.ledger.state.borrow_mut();
        // One lookup of the key's record serves both the active revision (read once per key and cached) and the revision's own record.
        let entry = state.keys.get_mut(&key);
        let (revision_id, cached) = match self.resolved.borrow_mut().entry(key) {
            Entry::Occupied(previous) => (*previous.get(), true),
            Entry::Vacant(slot) => (*slot.insert(entry.as_ref().and_then(|e| e.active)), false),
        };
        let revision_id = revision_id?;
        let id = RevisionId {
            key,
            revision: revision_id,
        };
        let (native, width, height, native_slot, new_pin) = {
            let revision = entry?.revisions.get_mut(&revision_id)?;
            if revision.state != RevisionState::Active
                && !(cached && revision.state == RevisionState::Retired)
            {
                return None;
            }
            let texture = revision.texture.as_ref()?;
            let native = texture.native_for_frame()?;
            let (width, height) = (texture.width, texture.height);
            let native_slot = revision.native_slot.unwrap_or(0);
            let new_pin = self.pinned.borrow_mut().insert(id);
            if new_pin {
                revision.pins += 1;
                self.pins.borrow_mut().push(id);
            }
            (native, width, height, native_slot, new_pin)
        };
        if new_pin {
            state.live_pins += 1;
        }
        Some(FrameTexture {
            native,
            native_slot,
            width,
            height,
            revision: revision_id,
            _ticket: PhantomData,
        })
    }

    /// Resolves the exact active revision's native slot in this frame's pinned table and the revision's number, **without
    /// pinning the revision** (bindless frames only; `None` otherwise, for an unresolved key and once the ticket left its
    /// building phase).
    ///
    /// The frame's epoch pin alone keeps every image it can sample alive and resident for the frame's whole life: a frame
    /// samples a texture only through a slot of its pinned table version with the checker bound; that version names the
    /// texture's resource ID, and the ledger releases a retired revision only after its slot is sanitised in **both**
    /// versions. A pinned version is
    /// never written (`catch_up` skips a version with pins), so its entry cannot be sanitised and the release cannot happen
    /// until the frame's token is done or its ticket discarded. Unlike [`resolve`](Self::resolve), this method does not pin
    /// the revision itself; the immutable table-version pin is the lifetime guarantee. The active revision is read once per
    /// key and cached, so every instance of a key in one frame shows the same revision. An explicit later
    /// [`TextureLedger::retire_key`] does not change a cached answer; a first lookup after retirement returns `None`.
    pub fn resolve_slot(&self, key: K) -> Option<(u32, u64)> {
        if self.phase.get() != TicketPhase::Building || self.table_version.is_none() {
            return None;
        }
        let state = self.ledger.state.borrow();
        // One lookup of the key's record serves both the active revision (read once per key and cached) and the revision's own record.
        let entry = state.keys.get(&key);
        let (revision_id, cached) = match self.resolved.borrow_mut().entry(key) {
            Entry::Occupied(previous) => (*previous.get(), true),
            Entry::Vacant(slot) => (*slot.insert(entry.and_then(|e| e.active)), false),
        };
        let revision_id = revision_id?;
        let revision = entry?.revisions.get(&revision_id)?;
        if (revision.state != RevisionState::Active
            && !(cached && revision.state == RevisionState::Retired))
            || revision.texture.is_none()
        {
            return None;
        }
        revision.native_slot.map(|slot| (slot, revision_id))
    }

    /// The native slot of one exact **currently held** compatibility revision (see [`TextureLedger::hold_compat`]), whatever
    /// its state, without pinning it (bindless frames only). The hold keeps the revision, and the epoch pin its table entry.
    /// Each call checks the current hold, so replacing or releasing the hold during a Building ticket makes this lookup
    /// return `None`; it never exposes a slot for a revision that is no longer held.
    pub fn resolve_revision_slot(&self, key: K, revision: u64) -> Option<u32> {
        if self.phase.get() != TicketPhase::Building || self.table_version.is_none() {
            return None;
        }
        let id = RevisionId { key, revision };
        let state = self.ledger.state.borrow();
        if state.compat_hold != Some(id) {
            return None;
        }
        let held = state.keys.get(&key)?.revisions.get(&revision)?;
        held.texture.as_ref()?;
        held.native_slot
    }

    /// Resolves one exact **currently held** revision (see [`TextureLedger::hold_compat`]) whatever its state: it may be
    /// retired or superseded, but the hold keeps it alive. Pins it for this ticket like [`resolve`](Self::resolve). Each call
    /// checks the current hold rather than caching it; replacing or releasing that hold during a Building ticket makes a
    /// repeated lookup return `None`.
    pub fn resolve_revision(&self, key: K, revision: u64) -> Option<FrameTexture<'_>> {
        if self.phase.get() != TicketPhase::Building {
            return None;
        }
        let id = RevisionId { key, revision };
        let mut state = self.ledger.state.borrow_mut();
        if state.compat_hold != Some(id) {
            return None;
        }
        let (native, width, height, native_slot, new_pin) = {
            let held = state.keys.get_mut(&key)?.revisions.get_mut(&revision)?;
            let texture = held.texture.as_ref()?;
            let native = texture.native_for_frame()?;
            let (width, height) = (texture.width, texture.height);
            let native_slot = held.native_slot.unwrap_or(0);
            let new_pin = self.pinned.borrow_mut().insert(id);
            if new_pin {
                held.pins += 1;
                self.pins.borrow_mut().push(id);
            }
            (native, width, height, native_slot, new_pin)
        };
        if new_pin {
            state.live_pins += 1;
        }
        Some(FrameTexture {
            native,
            native_slot,
            width,
            height,
            revision,
            _ticket: PhantomData,
        })
    }

    /// Attaches a completion token before the caller commits the command buffer.
    pub fn prepare_submit(&self, command: &mut FrameCommandBuffer) -> Result<(), LedgerError> {
        if self.phase.get() != TicketPhase::Building {
            return Err(LedgerError::InvalidState {
                state: RevisionState::Active,
                operation: "prepare_submit",
            });
        }
        {
            let mut state = self.ledger.state.borrow_mut();
            reap_completed_ticket(&mut state);
            if state.failure_latched {
                return Err(LedgerError::Ended);
            }
            if state.pending.is_some() {
                return Err(LedgerError::TicketBusy);
            }
        }
        let completion = command
            .prepare()
            .map_err(|e| LedgerError::Native(e.to_string()))?;
        let mut state = self.ledger.state.borrow_mut();
        state.building = false;
        state.submitting = true;
        *self.completion.borrow_mut() = Some(completion);
        self.phase.set(TicketPhase::Submitting);
        Ok(())
    }

    /// The presenter's form of [`prepare_submit`](Self::prepare_submit): the command buffer is the presenter's own
    /// and is committed natively, so this only prepares the completion token and returns the native token the
    /// presenter's completion handler will complete before it commits. Call
    /// [`mark_committed`](Self::mark_committed) after the commit returned.
    pub(crate) fn prepare_native(&self) -> Result<*mut std::ffi::c_void, LedgerError> {
        if self.phase.get() != TicketPhase::Building {
            return Err(LedgerError::InvalidState {
                state: RevisionState::Active,
                operation: "prepare_native",
            });
        }
        {
            let mut state = self.ledger.state.borrow_mut();
            reap_completed_ticket(&mut state);
            if state.failure_latched {
                return Err(LedgerError::Ended);
            }
            if state.pending.is_some() {
                return Err(LedgerError::TicketBusy);
            }
        }
        let (completion, token) =
            new_command_token().map_err(|error| LedgerError::Native(error.to_string()))?;
        let mut state = self.ledger.state.borrow_mut();
        state.building = false;
        state.submitting = true;
        *self.completion.borrow_mut() = Some(completion);
        self.phase.set(TicketPhase::Submitting);
        Ok(token)
    }

    /// Records that the presenter's commit of the prepared command buffer returned.
    pub(crate) fn mark_committed(&self) {
        if let Some(completion) = self.completion.borrow().as_ref() {
            completion.mark_committed();
        }
    }

    /// Finishes a committed frame; its pins remain until `pump` observes the token.
    pub fn submitted(self) -> Result<(), LedgerError> {
        if self.phase.get() != TicketPhase::Submitting {
            return Err(LedgerError::InvalidState {
                state: RevisionState::Active,
                operation: "submitted",
            });
        }
        let completion = self
            .completion
            .borrow_mut()
            .take()
            .ok_or(LedgerError::TicketBusy)?;
        if !completion.is_committed() {
            *self.completion.borrow_mut() = Some(completion);
            return Err(LedgerError::Native(
                "submitted before command commit".to_owned(),
            ));
        }
        let pins = std::mem::take(&mut *self.pins.borrow_mut());
        let table_version = self.table_version;
        let mut state = self.ledger.state.borrow_mut();
        state.submitting = false;
        state.pending = Some(PendingTicket {
            pins,
            table_version,
            completion,
        });
        self.phase.set(TicketPhase::Ended);
        Ok(())
    }

    /// Explicitly ends a building ticket that never submitted GPU work.
    pub fn discarded(self) -> Result<(), LedgerError> {
        if self.phase.get() != TicketPhase::Building {
            return Err(LedgerError::InvalidState {
                state: RevisionState::Active,
                operation: "discarded",
            });
        }
        self.end_pins();
        self.phase.set(TicketPhase::Ended);
        Ok(())
    }

    /// Ends a prepared ticket only if its command buffer was not committed.
    pub fn not_committed(self) -> Result<(), LedgerError> {
        if self.phase.get() != TicketPhase::Submitting {
            return Err(LedgerError::InvalidState {
                state: RevisionState::Active,
                operation: "not_committed",
            });
        }
        if self
            .completion
            .borrow()
            .as_ref()
            .is_some_and(FrameCompletion::is_committed)
        {
            return Err(LedgerError::Native(
                "not_committed after command commit".to_owned(),
            ));
        }
        self.end_pins();
        self.phase.set(TicketPhase::Ended);
        Ok(())
    }

    fn end_pins(&self) {
        let pins = std::mem::take(&mut *self.pins.borrow_mut());
        let mut state = self.ledger.state.borrow_mut();
        release_pins(&mut state, pins);
        release_table_pin(&mut state, self.table_version);
        state.building = false;
        state.submitting = false;
    }
}

impl<K: Copy + Eq + Hash + Send + 'static> FrameTicket<'_, K> {
    /// Gives the ticket's `resolved` map and `pinned` set back to the ledger for the next ticket: each cleared, and kept only if
    /// the entries it held (counted before clearing) are within the ledger's `spare_limit`, so a kept map's capacity never exceeds
    /// what the standard map allocates for that many entries. A larger map is dropped and the next ticket starts empty.
    ///
    /// Only the allocation is reused: a cleared map holds nothing of this ticket. Every ending reaches it through `Drop`.
    fn return_maps(&mut self) {
        let mut resolved = std::mem::take(self.resolved.get_mut());
        let mut pinned = std::mem::take(self.pinned.get_mut());
        // A ledger state that is borrowed (a drop during a panic inside the ledger) simply forgoes the reuse.
        let Ok(mut state) = self.ledger.state.try_borrow_mut() else {
            return;
        };
        let limit = state.spare_limit;
        let defects = faults(&state);
        let clear = !defects.skip_clear;
        let any_size = defects.keep_oversized;
        if any_size || resolved.len() <= limit {
            if clear {
                resolved.clear();
            }
            state.spare_resolved = Some(resolved);
        }
        if any_size || pinned.len() <= limit {
            if clear {
                pinned.clear();
            }
            state.spare_pinned = Some(pinned);
        }
    }
}

impl<K: Copy + Eq + Hash + Send + 'static> Drop for FrameTicket<'_, K> {
    fn drop(&mut self) {
        let explicit_only = self.phase.get() != TicketPhase::Ended
            && self
                .ledger
                .state
                .try_borrow()
                .is_ok_and(|state| faults(&state).explicit_only);
        if !explicit_only {
            self.return_maps();
        }
        if self.phase.get() == TicketPhase::Ended {
            return;
        }
        let pins = std::mem::take(&mut *self.pins.borrow_mut());
        let completion = self.completion.borrow_mut().take();
        let table_version = self.table_version;
        let mut state = self.ledger.state.borrow_mut();
        state.building = false;
        state.submitting = false;
        state.uncertain.push(UncertainTicket {
            _pins: pins,
            _table_version: table_version,
            _completion: completion,
        });
        latch_failure(
            &mut state,
            "frame ticket dropped without an explicit outcome".to_owned(),
        );
        self.phase.set(TicketPhase::Ended);
    }
}

/// One failed upload, two observations, classified here before any consumer sees either: the ordinary
/// [`LedgerEvent::UploadFailed`] (the service's status), and [`LedgerEvent::CompatUploadFailed`] first when `id.key` is the marked
/// compatibility key. Every way an offered revision can fail (the store's per-item errors, the bindless slots running out) goes
/// through here.
pub(super) fn push_upload_failed<K: Copy + Eq + Hash>(
    state: &mut LedgerState<K>,
    id: RevisionId<K>,
    reason: String,
) {
    if state.compat_key == Some(id.key) {
        state.events.push_back(LedgerEvent::CompatUploadFailed {
            key: id.key,
            reason: reason.clone(),
        });
    }
    state.events.push_back(LedgerEvent::UploadFailed {
        key: id.key,
        revision: id.revision,
        reason,
    });
}

pub(super) fn release_pins<K: Copy + Eq + Hash>(
    state: &mut LedgerState<K>,
    pins: Vec<RevisionId<K>>,
) {
    let mut released = Vec::new();
    for id in pins {
        if let Some(revision) = state
            .keys
            .get_mut(&id.key)
            .and_then(|e| e.revisions.get_mut(&id.revision))
        {
            revision.pins = revision.pins.saturating_sub(1);
            state.live_pins = state.live_pins.saturating_sub(1);
            if revision.state == RevisionState::Retired
                && revision.pins == 0
                && !revision.release_queued
            {
                revision.release_queued = true;
                released.push(id);
            }
        }
    }
    state.release_candidates.extend(released);
}

/// Frame-scoped native reference to one exact active revision.
///
/// A resolved texture cannot outlive its ticket:
///
/// ```compile_fail
/// use ck_gpu_metal::{FrameTexture, TextureLedger};
/// fn escape<'a>(ledger: &'a TextureLedger<u32>) -> FrameTexture<'a> {
///     let ticket = ledger.begin_frame().unwrap();
///     ticket.resolve(1).unwrap()
/// }
/// ```
pub struct FrameTexture<'a> {
    pub(super) native: NativeTexture,
    native_slot: u32,
    width: u32,
    height: u32,
    revision: u64,
    _ticket: PhantomData<&'a ()>,
}

impl FrameTexture<'_> {
    /// The revision this texture is (for the hold of the last compatibility image drawn).
    pub(crate) fn revision(&self) -> u64 {
        self.revision
    }

    /// The Metal texture the frame binds (an `id<MTLTexture>`, not retained); valid while the ticket pins the revision.
    pub(crate) fn metal(&self) -> *mut std::ffi::c_void {
        self.native.metal()
    }

    /// Creates a test-only blit reader that verifies this revision's pixels and completion pin.
    /// Its optional delay defers publication on a global queue and never blocks Metal's completion thread.
    #[doc(hidden)]
    ///
    /// # Errors
    ///
    /// Returns a native resource creation failure.
    pub fn test_reader(
        &self,
        delay: Duration,
        error_completion: bool,
    ) -> Result<FrameCommandBuffer, Error> {
        FrameCommandBuffer::new(
            &self.native,
            self.width,
            self.height,
            delay,
            error_completion,
        )
    }

    /// The native resource-ID table index for this revision (slot zero is reserved for the checker).
    #[must_use]
    pub fn native_slot(&self) -> u32 {
        self.native_slot
    }
}
