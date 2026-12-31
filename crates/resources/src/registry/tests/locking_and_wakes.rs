//! Lock-free drops, clone/drop locking, owner accessors, retirement wakes, and close tests.

use super::*;

// ---------------------------------------------------------------------------------------------
// Values outside the lock
// ---------------------------------------------------------------------------------------------

#[test]
fn values_are_dropped_with_the_lock_free_and_close_drops_none() {
    let (registry, dropped, held) = probed(4);
    let finished = registry.create(probe(&held, &dropped)).unwrap();
    let _public_only = registry.create(probe(&held, &dropped)).unwrap();
    let referenced = registry.create(probe(&held, &dropped)).unwrap();
    let reference = registry.retain(referenced).unwrap();
    let _retiring = registry.create(probe(&held, &dropped)).unwrap();
    // finish_retirement hands the value back: it is dropped here, after the call, with the lock free.
    registry.release(finished).unwrap();
    let mut out = Vec::new();
    registry.drain_retiring(&mut out, 8);
    let value = registry.finish_retirement(finished).unwrap();
    assert!(
        dropped.lock().unwrap().is_empty(),
        "not dropped inside the registry"
    );
    drop(value);
    assert_eq!(*dropped.lock().unwrap(), [false]);
    // close drops no value, wherever it leaves the entry (retiring, or live through a reference).
    registry.close();
    assert_eq!(dropped.lock().unwrap().len(), 1);
    drop(reference);
    assert_eq!(
        dropped.lock().unwrap().len(),
        1,
        "the last reference retires the entry, it drops nothing"
    );
    // The last handle goes with three entries unfinished: their values are dropped with the shared state.
    drop(registry);
    let seen = dropped.lock().unwrap().clone();
    assert_eq!(seen.len(), 4, "{seen:?}");
    assert!(
        seen.iter().all(|held| !held),
        "a value was dropped under the lock"
    );
}

// ---------------------------------------------------------------------------------------------
// No lock for clones
// ---------------------------------------------------------------------------------------------

/// Holds the registry lock on another thread until released; returns the release sender and the thread.
fn hold_lock<'scope>(
    scope: &'scope thread::Scope<'scope, '_>,
    registry: &'scope TextureRegistry<u32>,
) -> Sender<()> {
    let (held_tx, held) = mpsc::channel();
    let (release, release_rx) = mpsc::channel::<()>();
    scope.spawn(move || {
        registry.with_lock_held(|| {
            held_tx.send(()).unwrap();
            let _ = release_rx.recv_timeout(BOUND);
        });
    });
    held.recv_timeout(BOUND).expect("the lock is held");
    release
}

#[test]
fn cloning_a_reference_and_dropping_a_non_last_clone_need_no_lock() {
    let registry = registry(2);
    let key = registry.create(1).unwrap();
    let reference = registry.retain(key).unwrap();
    thread::scope(|scope| {
        let release = hold_lock(scope, &registry);
        assert!(registry.lock_is_held());
        let (done_tx, done) = mpsc::channel();
        scope.spawn({
            let reference = &reference;
            move || {
                let clone = reference.clone();
                let another = clone.clone();
                drop(clone);
                drop(another);
                done_tx.send(()).unwrap();
            }
        });
        let finished = done.recv_timeout(SHORT);
        release.send(()).unwrap();
        assert!(
            finished.is_ok(),
            "clone or non-last drop waited for the registry lock"
        );
    });
    drop(reference);
}

#[test]
fn dropping_the_last_reference_does_take_the_lock() {
    // The control for the test above: the last drop reconciles under the lock, so it waits for a held lock.
    let registry = registry(2);
    let key = registry.create(2).unwrap();
    let reference = registry.retain(key).unwrap();
    registry.release(key).unwrap();
    thread::scope(|scope| {
        let release = hold_lock(scope, &registry);
        let (done_tx, done) = mpsc::channel();
        scope.spawn(move || {
            drop(reference);
            done_tx.send(()).unwrap();
        });
        assert!(
            done.recv_timeout(Duration::from_millis(300)).is_err(),
            "the last drop finished while the lock was held"
        );
        release.send(()).unwrap();
        done.recv_timeout(BOUND)
            .expect("it finishes once the lock is free");
    });
    assert_eq!(registry.stats().retiring, 1);
}

// ---------------------------------------------------------------------------------------------
// The owner's accessor
// ---------------------------------------------------------------------------------------------

#[test]
fn the_owners_accessor_reaches_an_entry_whatever_its_ownership() {
    let registry = registry(2);
    let key = registry.create(1).unwrap();
    // With public ownership.
    assert_eq!(
        registry.with_entry_value(key, |v| std::mem::replace(v, 2)),
        Ok(1)
    );
    assert_eq!(registry.with_value(key, |v| *v), Ok(2));
    // Public token released, a reference keeps it live: with_value is stale, the accessor is not.
    let reference = registry.retain(key).unwrap();
    registry.release(key).unwrap();
    assert_eq!(
        registry.with_value(key, |v| *v),
        Err(HandleError::Stale(key))
    );
    assert_eq!(
        registry.with_entry_value(key, |v| std::mem::replace(v, 3)),
        Ok(2)
    );
    assert_eq!(reference.with_value(|v| *v), 3);
    // Retiring: with_value and retain are stale, the accessor reaches it.
    drop(reference);
    assert_eq!(registry.stats().retiring, 1);
    assert_eq!(
        registry.with_value(key, |v| *v),
        Err(HandleError::Stale(key))
    );
    assert_eq!(registry.retain(key).unwrap_err(), HandleError::Stale(key));
    assert_eq!(
        registry.with_entry_value(key, |v| std::mem::replace(v, 4)),
        Ok(3)
    );
    // After a drain, still retiring.
    drained(&registry);
    assert_eq!(registry.with_entry_value(key, |v| *v), Ok(4));
    // After close.
    let other = registry.create(10).unwrap();
    registry.close();
    assert_eq!(registry.with_entry_value(other, |v| *v), Ok(10));
    assert_eq!(registry.with_value(other, |v| *v), Err(HandleError::Closed));
    // Stale after the retirement finished, and for the old key once the slot is reused.
    assert_eq!(registry.finish_retirement(key), Ok(4));
    assert_eq!(
        registry.with_entry_value(key, |v| *v),
        Err(HandleError::Stale(key))
    );
}

#[test]
fn the_owners_accessor_does_not_reach_a_reused_slot_through_an_old_key() {
    let registry = registry(1);
    let old = registry.create(1).unwrap();
    retire(&registry, old);
    let new = registry.create(2).unwrap();
    assert_eq!(
        registry.with_entry_value(old, |v| *v),
        Err(HandleError::Stale(old))
    );
    assert_eq!(registry.with_entry_value(new, |v| *v), Ok(2));
}

// ---------------------------------------------------------------------------------------------
// The retiring wake
// ---------------------------------------------------------------------------------------------

#[test]
fn the_last_reference_dropped_on_another_thread_wakes_the_owner_once_and_the_key_is_queued() {
    let (registry, woken) = Woken::registry(2);
    let key = registry.create(1).unwrap();
    let reference = registry.retain(key).unwrap();
    registry.release(key).unwrap();
    assert_eq!(woken.calls(), 0);
    let dropper = thread::spawn(move || drop(reference));
    // No further registry call from this thread: the hook alone tells it.
    wait_until("the retiring wake", || woken.calls() >= 1);
    dropper.join().unwrap();
    assert_eq!(woken.calls(), 1);
    assert_eq!(drained(&registry), [key]);
    assert!(
        !woken.lock_was_held(),
        "the wake ran with the registry lock held"
    );
}

#[test]
fn release_and_close_wake_too() {
    let (registry, woken) = Woken::registry(3);
    let released = registry.create(1).unwrap();
    registry.release(released).unwrap();
    assert_eq!(woken.calls(), 1);
    drained(&registry);
    let (a, b) = (registry.create(2).unwrap(), registry.create(3).unwrap());
    registry.close();
    assert_eq!(woken.calls(), 2, "one wake for both entries close retired");
    assert_eq!(drained(&registry), [a, b]);
    registry.close();
    assert_eq!(woken.calls(), 2, "a second close changes nothing");
    assert!(!woken.lock_was_held());
}

#[test]
fn entries_retiring_before_a_drain_give_one_wake_and_both_keys() {
    let (registry, woken) = Woken::registry(3);
    let (a, b) = (registry.create(1).unwrap(), registry.create(2).unwrap());
    registry.release(a).unwrap();
    registry.release(b).unwrap();
    assert_eq!(woken.calls(), 1);
    assert_eq!(drained(&registry), [a, b]);
}

#[test]
fn a_partial_drain_gives_no_new_wake_and_an_empty_fifo_wakes_again() {
    let (registry, woken) = Woken::registry(4);
    let keys: Vec<_> = (0..3).map(|n| registry.create(n).unwrap()).collect();
    registry.release(keys[0]).unwrap();
    registry.release(keys[1]).unwrap();
    assert_eq!(woken.calls(), 1);
    let mut out = Vec::new();
    registry.drain_retiring(&mut out, 1);
    // One key is still queued: the FIFO, not the wake count, holds the work.
    registry.release(keys[2]).unwrap();
    assert_eq!(woken.calls(), 1);
    registry.drain_retiring(&mut out, 8);
    assert_eq!(out, keys);
    let more = registry.create(9).unwrap();
    registry.release(more).unwrap();
    assert_eq!(woken.calls(), 2, "the FIFO had been emptied");
}

#[test]
fn without_a_wake_the_owner_polls() {
    let registry = registry(1);
    let key = registry.create(1).unwrap();
    registry.release(key).unwrap();
    assert_eq!(drained(&registry), [key]);
}

// ---------------------------------------------------------------------------------------------
// Close
// ---------------------------------------------------------------------------------------------

#[test]
fn after_close_the_key_operations_are_closed_and_retirement_goes_on() {
    let registry = registry(4);
    let plain = registry.create(1).unwrap();
    let referenced = registry.create(2).unwrap();
    let reference = registry.retain(referenced).unwrap();
    registry.close();
    assert_eq!(registry.create(3), Err(CreateError::Closed));
    assert_eq!(registry.check(plain), Err(HandleError::Closed));
    assert_eq!(registry.retain(plain).unwrap_err(), HandleError::Closed);
    assert_eq!(registry.release(plain), Err(HandleError::Closed));
    assert_eq!(registry.with_value(plain, |v| *v), Err(HandleError::Closed));
    // Foreign still wins over Closed.
    let other = self::registry(1).create(1).unwrap();
    assert_eq!(registry.check(other), Err(HandleError::Foreign(other)));
    // The entry without a reference is retiring and drainable; the referenced one waits for its reference.
    assert_eq!(registry.queued(), [plain]);
    assert_eq!(registry.stats().live, 1);
    assert_eq!(reference.with_value(|v| *v), 2);
    drop(reference);
    assert_eq!(registry.queued(), [plain, referenced]);
    assert_eq!(drained(&registry), [plain, referenced]);
    assert_eq!(registry.finish_retirement(plain), Ok(1));
    assert_eq!(registry.finish_retirement(referenced), Ok(2));
    let before = registry.stats();
    registry.close();
    assert_eq!(registry.stats(), before);
    assert_eq!(registry.create(1), Err(CreateError::Closed));
}

#[test]
fn a_reference_outlives_every_registry_handle_and_the_last_drop_frees_the_values() {
    let (registry, dropped, held) = probed(2);
    let key = registry.create(probe(&held, &dropped)).unwrap();
    let reference = registry.retain(key).unwrap();
    let other = registry.create(probe(&held, &dropped)).unwrap();
    registry.release(other).unwrap();
    drop(registry);
    assert!(
        dropped.lock().unwrap().is_empty(),
        "the state is alive while a reference is"
    );
    assert_eq!(reference.with_value(|_| 5), 5);
    let clone = reference.clone();
    drop(reference);
    assert!(dropped.lock().unwrap().is_empty());
    drop(clone);
    // The last reference went: the shared state and the remaining values, with no lock held.
    let seen = dropped.lock().unwrap().clone();
    assert_eq!(seen, [false, false]);
}
