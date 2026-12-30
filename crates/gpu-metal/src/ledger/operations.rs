//! Startup, offer, commit, reject, retire, and pump operations for [`TextureLedger`].

use std::{
    cell::{Cell, RefCell},
    hash::Hash,
    marker::PhantomData,
    sync::{Arc, atomic::Ordering},
};

use crate::{
    Error,
    bindless::{
        BindlessLimits, MembershipBudget, RESIDENCY_CHANGES_PER_PASS, ResidencySet, ResourceSlots,
        ResourceTables, TableView,
    },
    hash::FrameMap,
    quad::PixelSource,
    textures::{
        Completed, MetalContext, Refused, TextureLimits, TextureStore, TextureWakes, UploadItem,
    },
};

use super::reap::{latch_failure, reap_completed_ticket, release_retired, remove_revision};
use super::ticket::push_upload_failed;
use super::{
    BindlessLedger, FrameTexture, KeyRevisions, LedgerError, LedgerEvent, LedgerLimits,
    LedgerState, NEXT_LEDGER_ID, OfferRefusal, Revision, RevisionId, RevisionKey, RevisionState,
    TextureLedger,
};

#[expect(
    clippy::missing_errors_doc,
    reason = "all operation errors are described by the public LedgerError or Error type"
)]
impl<K: Copy + Eq + Hash + Send + 'static> TextureLedger<K> {
    /// Starts the upload worker and creates the owner-thread revision ledger.
    pub fn start(
        context: Arc<MetalContext>,
        texture_limits: TextureLimits,
        limits: LedgerLimits,
        wakes: TextureWakes,
    ) -> Result<Self, Error> {
        let limits = limits.validate()?;
        let (port, owner) = TextureStore::start(context, texture_limits, wakes.clone())?;
        Ok(Self {
            port,
            owner: RefCell::new(Some(owner)),
            state: RefCell::new(LedgerState::default()),
            bindless: RefCell::new(None),
            residency_budget_per_pass: RESIDENCY_CHANGES_PER_PASS,
            limits,
            wakes,
            id: NEXT_LEDGER_ID.fetch_add(1, Ordering::Relaxed),
            released: Cell::new(false),
            _not_sync: PhantomData,
        })
    }

    /// Test-only fault boundary for delayed uploads and injected Metal completion failures.
    #[doc(hidden)]
    pub fn start_with_test_hooks(
        context: Arc<MetalContext>,
        texture_limits: TextureLimits,
        limits: LedgerLimits,
        wakes: TextureWakes,
        hooks: crate::TextureTestHooks,
    ) -> Result<Self, Error> {
        let limits = limits.validate()?;
        let (port, owner) =
            TextureStore::start_with_test_hooks(context, texture_limits, wakes.clone(), hooks)?;
        Ok(Self {
            port,
            owner: RefCell::new(Some(owner)),
            state: RefCell::new(LedgerState::default()),
            bindless: RefCell::new(None),
            residency_budget_per_pass: RESIDENCY_CHANGES_PER_PASS,
            limits,
            wakes,
            id: NEXT_LEDGER_ID.fetch_add(1, Ordering::Relaxed),
            released: Cell::new(false),
            _not_sync: PhantomData,
        })
    }

    /// Starts a ledger with a checked bindless gate and its queue-owned residency set.
    #[expect(
        clippy::too_many_arguments,
        reason = "the bindless start receives the scene geometry budget and its reserved instance-buffer bytes"
    )]
    pub fn start_bindless(
        context: Arc<MetalContext>,
        texture_limits: TextureLimits,
        limits: LedgerLimits,
        bindless_limits: BindlessLimits,
        binding_geometry_bytes: u64,
        instance_buffer_bytes: u64,
        wakes: TextureWakes,
        hooks: crate::TextureTestHooks,
    ) -> Result<Self, Error> {
        let limits = limits.validate()?;
        let residency_budget_per_pass = hooks
            .residency_change_budget
            .unwrap_or(RESIDENCY_CHANGES_PER_PASS);
        let mut residency = ResidencySet::start(
            &context,
            bindless_limits,
            hooks.force_bindless_tier1,
            hooks.fail_residency_creation,
        )?;
        let tables = ResourceTables::new(
            &context,
            bindless_limits.texture_slots,
            binding_geometry_bytes,
            instance_buffer_bytes,
        )?;
        tables.add_residency(&mut residency);
        residency.commit();
        let table_bytes = tables.allocated_size();
        let (port, owner) =
            TextureStore::start_with_test_hooks(context, texture_limits, wakes.clone(), hooks)?;
        Ok(Self {
            port,
            owner: RefCell::new(Some(owner)),
            state: RefCell::new(LedgerState::default()),
            bindless: RefCell::new(Some(BindlessLedger {
                residency,
                slots: ResourceSlots::new(bindless_limits.texture_slots),
                checker: None,
                checker_owner: None,
                tables,
                table_bytes,
                checker_resource_id: None,
            })),
            residency_budget_per_pass,
            limits,
            wakes,
            id: NEXT_LEDGER_ID.fetch_add(1, Ordering::Relaxed),
            released: Cell::new(false),
            _not_sync: PhantomData,
        })
    }

    /// Adds and commits the presenter-owned checker in reserved native slot zero.
    pub(crate) fn bind_checker(
        &self,
        texture: *mut std::ffi::c_void,
        resource_id: u64,
    ) -> Result<(), Error> {
        if let Some(bindless) = self.bindless.borrow_mut().as_mut() {
            bindless.tables.initialize_checker(resource_id)?;
            bindless.residency.add(texture);
            bindless.commit();
            bindless.checker = Some(texture);
            bindless.checker_resource_id = Some(resource_id);
        }
        Ok(())
    }

    /// Binds a separately owned checker texture in off-screen bindless tests.
    #[doc(hidden)]
    pub fn test_bind_checker(&self, checker: &FrameTexture<'_>) -> Result<(), Error> {
        let native = checker.native.clone_for_frame();
        let texture = native.metal();
        let resource_id = native.resource_id();
        let mut bindless = self.bindless.borrow_mut();
        let Some(bindless) = bindless.as_mut() else {
            return Err(Error(
                "bindless checker requested from an ordinary ledger".to_owned(),
            ));
        };
        if bindless.checker.is_some() {
            return Err(Error("bindless checker is already installed".to_owned()));
        }
        bindless.tables.initialize_checker(resource_id)?;
        bindless.residency.add(texture);
        bindless.commit();
        bindless.checker = Some(texture);
        bindless.checker_owner = Some(native);
        bindless.checker_resource_id = Some(resource_id);
        Ok(())
    }

    /// Returns the two CPU-mirrored table entries when neither version is pinned.
    #[doc(hidden)]
    pub fn test_bindless_entries(&self, slot: u32) -> Option<[u64; 2]> {
        if self.state.borrow().table_pins != [0, 0] {
            return None;
        }
        let bindless = self.bindless.borrow();
        let tables = &bindless.as_ref()?.tables;
        Some([tables.contents(0, slot)?, tables.contents(1, slot)?])
    }

    /// Returns both table versions' views (native buffer, epoch, entry count) so a test can observe each buffer's own length;
    /// `None` for an ordinary ledger. The buffers stay valid while the ledger lives.
    #[doc(hidden)]
    pub fn test_table_views(&self) -> Option<[TableView; 2]> {
        let bindless = self.bindless.borrow();
        let tables = &bindless.as_ref()?.tables;
        Some([tables.view(0), tables.view(1)])
    }

    /// Returns a revision's native slot to the off-screen lifecycle tests.
    #[doc(hidden)]
    pub fn test_native_slot(&self, key: K, revision: u64) -> Option<u32> {
        self.state
            .borrow()
            .keys
            .get(&key)?
            .revisions
            .get(&revision)?
            .native_slot
    }

    /// Native commit calls made to this bindless residency set, for off-screen accounting tests.
    #[doc(hidden)]
    pub fn test_residency_commit_count(&self) -> Option<u64> {
        self.bindless
            .borrow()
            .as_ref()
            .map(|bindless| bindless.residency.commit_count())
    }

    /// The residency set's measured allocation, separate from texture charges.
    pub(crate) fn residency_set_allocation(&self) -> u64 {
        self.bindless
            .borrow()
            .as_ref()
            .map_or(0, |bindless| bindless.residency.allocated_size())
    }

    /// The entry count of each resource-ID table (zero for an ordinary ledger).
    pub(crate) fn table_slots(&self) -> u32 {
        self.bindless.borrow().as_ref().map_or(0, |bindless| {
            bindless.tables.view(bindless.tables.current()).slots
        })
    }

    /// Measured allocation for the two resource-ID tables, separate from texture charges.
    pub(crate) fn table_allocation(&self) -> u64 {
        self.bindless
            .borrow()
            .as_ref()
            .map_or(0, |bindless| bindless.table_bytes)
    }

    /// Number of upload slots currently available.
    #[must_use]
    pub fn room(&self) -> usize {
        self.port.room()
    }

    /// Number of replacement slots currently available.
    #[must_use]
    pub fn extra_room(&self) -> usize {
        self.limits
            .max_extra_revisions
            .saturating_sub(self.state.borrow().extra_charges)
    }

    /// Offers one immutable CPU image revision. This creates an in-flight revision but does not change the active mapping.
    /// Callers must reserve at most `min(room(), extra_room())` offers before calling this method.
    pub fn offer(
        &self,
        key: K,
        revision: u64,
        width: u32,
        height: u32,
        pixels: Arc<dyn PixelSource>,
    ) -> Result<(), OfferRefusal> {
        let mut state = self.state.borrow_mut();
        if state.ending || state.failure_latched {
            state.refused_protocol = state.refused_protocol.saturating_add(1);
            return Err(OfferRefusal::Protocol(
                "ledger is ending or failed".to_owned(),
            ));
        }
        if state.keys.get(&key).is_some_and(|entry| entry.retiring) {
            state.refused_key_retiring = state.refused_key_retiring.saturating_add(1);
            return Err(OfferRefusal::KeyRetiring);
        }
        let existing = state.keys.get(&key);
        if existing.is_some_and(|entry| entry.revisions.contains_key(&revision)) {
            state.refused_protocol = state.refused_protocol.saturating_add(1);
            return Err(OfferRefusal::Protocol(
                "duplicate live key/revision".to_owned(),
            ));
        }
        let is_new_key = existing.is_none_or(|entry| entry.revisions.is_empty());
        if self.port.room() == 0
            || (!is_new_key && state.extra_charges >= self.limits.max_extra_revisions)
        {
            state.refused_protocol = state.refused_protocol.saturating_add(1);
            return Err(OfferRefusal::Protocol(
                "offer exceeded reserved room".to_owned(),
            ));
        }
        state.sequence = state.sequence.saturating_add(1);
        let sequence = state.sequence;
        let id = RevisionId { key, revision };
        let item = UploadItem {
            tag: RevisionKey(id),
            width,
            height,
            pixels,
        };
        if let Err(Refused(item)) = self.port.offer(item) {
            drop(item);
            state.refused_protocol = state.refused_protocol.saturating_add(1);
            return Err(OfferRefusal::Protocol(
                "upload port refused reserved room".to_owned(),
            ));
        }
        if is_new_key {
            state.baseline_charges = state.baseline_charges.saturating_add(1);
            state.keys.insert(
                key,
                KeyRevisions {
                    revisions: FrameMap::default(),
                    baseline: Some(revision),
                    active: None,
                    retiring: false,
                },
            );
        }
        let extra = state
            .keys
            .get(&key)
            .is_some_and(|entry| entry.baseline != Some(revision));
        if extra {
            state.extra_charges += 1;
            state.extra_peak = state.extra_peak.max(state.extra_charges);
        }
        let Some(entry) = state.keys.get_mut(&key) else {
            state.refused_protocol = state.refused_protocol.saturating_add(1);
            return Err(OfferRefusal::Protocol(
                "ledger key insertion failed".to_owned(),
            ));
        };
        entry.revisions.insert(
            revision,
            Revision {
                id,
                sequence,
                state: RevisionState::InFlight,
                extra,
                pins: 0,
                release_queued: false,
                native_slot: None,
                texture: None,
            },
        );
        Ok(())
    }

    /// Commits a service-approved prepared revision; it remains invisible until adoption. Committing changes candidate
    /// state and the pending FIFO, not the active mapping or either published table.
    pub fn commit(&self, key: K, revision: u64) -> Result<(), LedgerError> {
        let mut state = self.state.borrow_mut();
        let (old, ready_to_release) = {
            let entry = state
                .keys
                .get_mut(&key)
                .ok_or(LedgerError::UnknownRevision)?;
            let item = entry
                .revisions
                .get_mut(&revision)
                .ok_or(LedgerError::UnknownRevision)?;
            if item.state != RevisionState::Prepared {
                return Err(LedgerError::InvalidState {
                    state: item.state,
                    operation: "commit",
                });
            }
            item.state = RevisionState::Committed;
            let old: Vec<u64> = entry
                .revisions
                .iter()
                .filter_map(|(&id, rev)| {
                    (id != revision && rev.state == RevisionState::Committed).then_some(id)
                })
                .collect();
            for old_revision in &old {
                if let Some(old_item) = entry.revisions.get_mut(old_revision) {
                    old_item.state = RevisionState::Retired;
                }
            }
            let ready = old
                .iter()
                .filter_map(|&old_revision| {
                    entry.revisions.get_mut(&old_revision).and_then(|item| {
                        if item.pins == 0 && !item.release_queued {
                            item.release_queued = true;
                            Some(item.id)
                        } else {
                            None
                        }
                    })
                })
                .collect::<Vec<_>>();
            (old, ready)
        };
        state.release_candidates.extend(ready_to_release);
        for old_revision in old {
            state
                .committed
                .retain(|id| id.key != key || id.revision != old_revision);
        }
        state.committed.push_back(RevisionId { key, revision });
        Ok(())
    }

    /// Rejects a prepared revision for bounded release on a subsequent owner step. A prepared revision is not active, so
    /// rejection does not change any active mapping or published table entry.
    pub fn reject(&self, key: K, revision: u64) -> Result<(), LedgerError> {
        let mut state = self.state.borrow_mut();
        let id = {
            let item = state
                .keys
                .get_mut(&key)
                .and_then(|e| e.revisions.get_mut(&revision))
                .ok_or(LedgerError::UnknownRevision)?;
            if item.state != RevisionState::Prepared {
                return Err(LedgerError::InvalidState {
                    state: item.state,
                    operation: "reject",
                });
            }
            item.state = RevisionState::Retired;
            if item.pins == 0 {
                item.release_queued = true;
                Some(item.id)
            } else {
                None
            }
        };
        if let Some(id) = id {
            state.release_candidates.push_back(id);
        }
        Ok(())
    }

    /// Retires all revisions for a key and refuses future offers for that key. This explicitly clears the active mapping
    /// immediately, even while a frame ticket is Building. A key already resolved by that ticket keeps returning its
    /// cached revision until the ticket ends; a first lookup after retirement returns `None`. `resolve` pins that revision
    /// directly, while `resolve_slot` is protected by the ticket's immutable table-version pin: catch-up never writes a
    /// pinned table, and release waits until the slot is sanitized in both table versions.
    pub fn retire_key(&self, key: K) {
        let mut state = self.state.borrow_mut();
        let (ready, empty) = {
            let Some(entry) = state.keys.get_mut(&key) else {
                state.events.push_back(LedgerEvent::KeyRetired { key });
                return;
            };
            entry.retiring = true;
            entry.active = None;
            let mut ready = Vec::new();
            for revision in entry.revisions.values_mut() {
                if revision.state != RevisionState::InFlight {
                    revision.state = RevisionState::Retired;
                    if revision.pins == 0 && !revision.release_queued {
                        revision.release_queued = true;
                        ready.push(revision.id);
                    }
                }
            }
            (ready, entry.revisions.is_empty())
        };
        if empty {
            state.keys.remove(&key);
            state.baseline_charges = state.baseline_charges.saturating_sub(1);
            state.events.push_back(LedgerEvent::KeyRetired { key });
        }
        state.release_candidates.extend(ready);
    }

    /// One owner pass: submits and polls uploads and frame tokens without waiting; emits queued events. Every
    /// `pump` or `adopt` invocation has its own 1,024 membership-change budget and at most one residency commit.
    /// Returns whether this pass left runnable work, so a caller that sleeps on wakes pumps again instead.
    #[expect(
        clippy::too_many_lines,
        reason = "one owner pass keeps upload completions, residency changes, and the single commit ordered"
    )]
    pub fn pump(&self, out: &mut Vec<LedgerEvent<K>>) -> bool {
        let mut completed = Vec::new();
        let mut store_failure = None;
        if let Some(owner) = self.owner.borrow_mut().as_mut() {
            owner.submit();
            owner.poll(&mut completed);
            store_failure = owner.take_failure();
        }
        let mut displaced = Vec::new();
        let mut wake_room = false;
        let mut bindless = self.bindless.borrow_mut();
        let mut membership_dirty = false;
        let mut membership_edits = 0;
        let mut residency_budget = bindless
            .as_ref()
            .map(|_| MembershipBudget::new(self.residency_budget_per_pass));
        let more;
        {
            let mut state = self.state.borrow_mut();
            state.completed_pending.extend(completed);
            while let Some(result) = state.completed_pending.pop_front() {
                match result {
                    Completed::Ready(texture) => {
                        if residency_budget
                            .as_ref()
                            .is_some_and(|budget| budget.remaining() == 0)
                        {
                            state
                                .completed_pending
                                .push_front(Completed::Ready(texture));
                            break;
                        }
                        let RevisionKey(id) = texture.tag;
                        if !state
                            .keys
                            .get(&id.key)
                            .is_some_and(|entry| entry.revisions.contains_key(&id.revision))
                        {
                            displaced.push(texture);
                            continue;
                        }
                        let native_slot = if let Some(bindless) = bindless.as_mut() {
                            if let Some(slot) = bindless.slots.allocate() {
                                bindless.residency.add(texture.metal());
                                bindless.tables.stage(slot, texture.resource_id());
                                membership_dirty = true;
                                membership_edits += 1;
                                if let Some(budget) = residency_budget.as_mut() {
                                    let took = budget.take();
                                    debug_assert!(took);
                                }
                                Some(slot)
                            } else {
                                remove_revision(&mut state, id, &mut displaced, &mut wake_room);
                                let reason = format!(
                                    "bindless texture slots exhausted ({} in use, {} configured)",
                                    bindless.slots.in_use(),
                                    bindless.slots.capacity()
                                );
                                push_upload_failed(&mut state, id, reason);
                                displaced.push(texture);
                                continue;
                            }
                        } else {
                            None
                        };
                        let retiring = state.keys.get(&id.key).is_some_and(|entry| entry.retiring);
                        if let Some(item) = state
                            .keys
                            .get_mut(&id.key)
                            .and_then(|e| e.revisions.get_mut(&id.revision))
                        {
                            item.texture = Some(texture);
                            item.native_slot = native_slot;
                            item.state = if retiring {
                                RevisionState::Retired
                            } else {
                                RevisionState::Prepared
                            };
                            if !retiring {
                                state.events.push_back(LedgerEvent::Prepared {
                                    key: id.key,
                                    revision: id.revision,
                                });
                            } else if item.pins == 0 && !item.release_queued {
                                item.release_queued = true;
                                state.release_candidates.push_back(id);
                            }
                        }
                    }
                    Completed::Failed {
                        tag: RevisionKey(id),
                        reason,
                    } => {
                        remove_revision(&mut state, id, &mut displaced, &mut wake_room);
                        push_upload_failed(&mut state, id, reason);
                    }
                }
            }
            if let Some(message) = store_failure {
                latch_failure(&mut state, message);
            }
            reap_completed_ticket(&mut state);
            if let Some(bindless) = bindless.as_mut()
                && let Err(error) = bindless.tables.catch_up(state.table_pins)
            {
                latch_failure(
                    &mut state,
                    format!("bindless table catch-up failed: {error}"),
                );
            }
            membership_dirty |= release_retired(
                &mut state,
                &mut displaced,
                &mut wake_room,
                bindless.as_mut(),
                &mut residency_budget,
                &mut membership_edits,
            );
            out.extend(state.events.drain(..));
            more = !state.release_candidates.is_empty()
                || !state.completed_pending.is_empty()
                || bindless
                    .as_ref()
                    .is_some_and(|item| item.tables.has_dirty());
        }
        if membership_dirty && let Some(bindless) = bindless.as_mut() {
            bindless.commit();
        }
        {
            let mut state = self.state.borrow_mut();
            state.residency_changes_last_pass = membership_edits;
            state.residency_commits_last_pass = usize::from(membership_dirty);
        }
        drop(displaced);
        if wake_room {
            self.wake_room();
        }
        more
    }
}
