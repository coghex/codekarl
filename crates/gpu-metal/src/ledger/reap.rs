//! Internal revision removal, baseline promotion, ticket reaping, and retired cleanup.

use std::hash::Hash;

use crate::{bindless::MembershipBudget, textures::PreparedTexture};

use super::{
    BindlessLedger, LedgerEvent, LedgerState, RELEASES_PER_CALL, RevisionId, RevisionKey,
    RevisionState,
};

pub(super) fn latch_failure<K>(state: &mut LedgerState<K>, message: String) {
    state.failure_latched = true;
    if !state.failure_event_emitted {
        state.failure_event_emitted = true;
        state.events.push_back(LedgerEvent::GpuFailure { message });
    }
}

pub(super) fn remove_revision<K: Copy + Eq + Hash>(
    state: &mut LedgerState<K>,
    id: RevisionId<K>,
    displaced: &mut Vec<PreparedTexture<RevisionKey<K>>>,
    wake_room: &mut bool,
) {
    let (removed_extra, baseline_removed, empty, retiring) = {
        let Some(entry) = state.keys.get_mut(&id.key) else {
            return;
        };
        let Some(mut removed) = entry.revisions.remove(&id.revision) else {
            return;
        };
        if let Some(texture) = removed.texture.take() {
            displaced.push(texture);
        }
        if entry.active == Some(id.revision) {
            entry.active = None;
        }
        let baseline_removed = entry.baseline == Some(id.revision);
        (
            removed.extra,
            baseline_removed,
            entry.revisions.is_empty(),
            entry.retiring,
        )
    };
    if removed_extra {
        state.extra_charges = state.extra_charges.saturating_sub(1);
        *wake_room = true;
    } else if baseline_removed {
        promote_baseline(state, id.key);
    }
    if empty {
        state.keys.remove(&id.key);
        state.baseline_charges = state.baseline_charges.saturating_sub(1);
        if retiring {
            state
                .events
                .push_back(LedgerEvent::KeyRetired { key: id.key });
        }
    }
}

pub(super) fn promote_baseline<K: Copy + Eq + Hash>(state: &mut LedgerState<K>, key: K) {
    let Some(entry) = state.keys.get_mut(&key) else {
        return;
    };
    if let Some((&newest, replacement)) = entry.revisions.iter_mut().max_by_key(|(_, r)| r.sequence)
    {
        if replacement.extra {
            replacement.extra = false;
            state.extra_charges = state.extra_charges.saturating_sub(1);
        }
        entry.baseline = Some(newest);
    } else {
        entry.baseline = None;
    }
}

pub(super) fn reap_completed_ticket<K: Copy + Eq + Hash>(state: &mut LedgerState<K>) {
    if !state
        .pending
        .as_ref()
        .is_some_and(|p| p.completion.is_done())
    {
        return;
    }
    let Some(pending) = state.pending.take() else {
        return;
    };
    release_table_pin(state, pending.table_version);
    let result = pending.completion.status();
    let mut released = Vec::new();
    for id in pending.pins {
        if let Some(rev) = state
            .keys
            .get_mut(&id.key)
            .and_then(|e| e.revisions.get_mut(&id.revision))
        {
            rev.pins = rev.pins.saturating_sub(1);
            state.live_pins = state.live_pins.saturating_sub(1);
            if rev.state == RevisionState::Retired && rev.pins == 0 && !rev.release_queued {
                rev.release_queued = true;
                released.push(id);
            }
        }
    }
    state.release_candidates.extend(released);
    if let Err(message) = result {
        latch_failure(state, message);
    }
}

pub(super) fn release_table_pin<K>(state: &mut LedgerState<K>, version: Option<usize>) {
    if let Some(version) = version {
        state.table_pins[version] = state.table_pins[version].saturating_sub(1);
    }
}

#[expect(
    clippy::too_many_lines,
    reason = "retirement readiness, bounded table sanitization and release stay in one ordered pass"
)]
pub(super) fn release_retired<K: Copy + Eq + Hash>(
    state: &mut LedgerState<K>,
    displaced: &mut Vec<PreparedTexture<RevisionKey<K>>>,
    wake_room: &mut bool,
    bindless: Option<&mut BindlessLedger>,
    residency_budget: &mut Option<MembershipBudget>,
    membership_edits: &mut usize,
) -> bool {
    let mut bindless = bindless;
    let mut membership_dirty = false;
    for _ in 0..RELEASES_PER_CALL {
        let Some(id) = state.release_candidates.pop_front() else {
            break;
        };
        let Some((candidate_state, candidate_pins, candidate_slot)) = state
            .keys
            .get(&id.key)
            .and_then(|entry| entry.revisions.get(&id.revision))
            .map(|candidate| (candidate.state, candidate.pins, candidate.native_slot))
        else {
            continue;
        };
        if candidate_state != RevisionState::Retired {
            continue;
        }
        if candidate_pins != 0 {
            // A cached ticket resolution can pin a Retired revision after retirement first queued it.
            // Let the final unpin enqueue it again instead of leaving a stale queued flag behind.
            if let Some(candidate) = state
                .keys
                .get_mut(&id.key)
                .and_then(|entry| entry.revisions.get_mut(&id.revision))
            {
                candidate.release_queued = false;
            }
            continue;
        }
        let safe_to_release = bindless.as_deref().is_none_or(|item| {
            candidate_slot.is_none_or(|slot| {
                item.checker_resource_id.is_none_or(|checker_id| {
                    item.tables.contents(0, slot) == Some(checker_id)
                        && item.tables.contents(1, slot) == Some(checker_id)
                })
            })
        });
        if !safe_to_release {
            if let Some(bindless) = bindless.as_deref_mut()
                && let (Some(slot), Some(checker_id)) =
                    (candidate_slot, bindless.checker_resource_id)
            {
                bindless.tables.sanitize(slot, checker_id);
            }
            state.release_candidates.push_back(id);
            continue;
        }
        if residency_budget
            .as_ref()
            .is_some_and(|budget| budget.remaining() == 0)
        {
            state.release_candidates.push_front(id);
            break;
        }
        let (extra, baseline_removed, empty, retiring) = {
            let Some(entry) = state.keys.get_mut(&id.key) else {
                continue;
            };
            let Some(candidate) = entry.revisions.get_mut(&id.revision) else {
                continue;
            };
            candidate.release_queued = false;
            let Some(mut removed) = entry.revisions.remove(&id.revision) else {
                continue;
            };
            if let Some(texture) = removed.texture.take() {
                if let Some(bindless) = bindless.as_deref_mut() {
                    bindless.residency.remove(texture.metal());
                    *membership_edits += 1;
                    if let Some(budget) = residency_budget.as_mut() {
                        let took = budget.take();
                        debug_assert!(took);
                    }
                    if let Some(slot) = removed.native_slot.take() {
                        bindless.tables.clear_staged(slot);
                        bindless.slots.release(slot);
                    }
                    membership_dirty = true;
                }
                displaced.push(texture);
            }
            if entry.active == Some(id.revision) {
                entry.active = None;
            }
            (
                removed.extra,
                entry.baseline == Some(id.revision),
                entry.revisions.is_empty(),
                entry.retiring,
            )
        };
        if extra {
            state.extra_charges = state.extra_charges.saturating_sub(1);
            *wake_room = true;
        } else if baseline_removed {
            promote_baseline(state, id.key);
        }
        state.releases = state.releases.saturating_add(1);
        if empty {
            state.keys.remove(&id.key);
            state.baseline_charges = state.baseline_charges.saturating_sub(1);
            if retiring {
                state
                    .events
                    .push_back(LedgerEvent::KeyRetired { key: id.key });
            }
        }
    }
    membership_dirty
}
