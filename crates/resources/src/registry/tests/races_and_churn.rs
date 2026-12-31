//! Last-drop race interleavings, capacity churn, Send/Sync bounds, and lock-scoped walk tests.

use super::*;

// ---------------------------------------------------------------------------------------------
// The last-drop race
// ---------------------------------------------------------------------------------------------

/// A pause for the last-drop action: it announces itself and waits for the test, at most `BOUND`.
struct Pause {
    arrived: Receiver<()>,
    go: Sender<()>,
}

impl Pause {
    fn arm(registry: &TextureRegistry<u32>) -> Self {
        let (arrived_tx, arrived) = mpsc::channel();
        let (go, go_rx) = mpsc::channel::<()>();
        let state = Mutex::new((arrived_tx, go_rx));
        registry.pause_last_drops(Arc::new(move || {
            let state = state.lock().unwrap();
            let _ = state.0.send(());
            let _ = state.1.recv_timeout(BOUND);
        }));
        Self { arrived, go }
    }

    /// Waits for a last drop to be between its decrement and its lock.
    fn wait_paused(&self) {
        self.arrived
            .recv_timeout(BOUND)
            .expect("a last drop paused");
    }

    /// Lets the paused action go on (and the next ones not pause).
    fn resume(&self, registry: &TextureRegistry<u32>) {
        registry.unpause_last_drops();
        self.go.send(()).unwrap();
    }
}

/// Drops `reference` on its own thread, which pauses between the decrement and the lock.
fn drop_paused(
    registry: &TextureRegistry<u32>,
    reference: TextureRef<u32>,
) -> (Pause, thread::JoinHandle<()>) {
    let pause = Pause::arm(registry);
    let dropper = thread::spawn(move || drop(reference));
    pause.wait_paused();
    (pause, dropper)
}

#[test]
fn a_retain_between_the_last_decrement_and_the_lock_keeps_the_entry_live() {
    let (registry, woken) = Woken::registry(2);
    let key = registry.create(1).unwrap();
    let reference = registry.retain(key).unwrap();
    let (pause, dropper) = drop_paused(&registry, reference);
    // The count is zero and the last-drop action has not locked yet: a new reference arrives.
    let second = registry.retain(key).unwrap();
    pause.resume(&registry);
    dropper.join().unwrap();
    assert_eq!((registry.stats().live, registry.stats().retiring), (1, 0));
    assert!(registry.queued().is_empty());
    // The new reference's own last drop does not retire it either while the public token lives; the release does.
    drop(second);
    assert_eq!(registry.stats().retiring, 0);
    registry.release(key).unwrap();
    assert_eq!(registry.queued(), [key]);
    assert_eq!(woken.calls(), 1);
}

#[test]
fn a_release_and_a_retain_between_the_decrement_and_the_lock_retire_it_exactly_once_later() {
    let (registry, woken) = Woken::registry(2);
    let key = registry.create(1).unwrap();
    let reference = registry.retain(key).unwrap();
    let (pause, dropper) = drop_paused(&registry, reference);
    let second = registry.retain(key).unwrap();
    registry.release(key).unwrap();
    assert!(
        registry.queued().is_empty(),
        "a reference exists: not retiring"
    );
    pause.resume(&registry);
    dropper.join().unwrap();
    // The older last-drop action found a reference and did nothing.
    assert_eq!((registry.stats().live, registry.stats().retiring), (1, 0));
    drop(second);
    assert_eq!(registry.queued(), [key]);
    assert_eq!(registry.stats().retiring, 1);
    assert_eq!(woken.calls(), 1);
}

#[test]
fn a_release_between_the_decrement_and_the_lock_retires_it_and_the_older_action_does_nothing() {
    let (registry, woken) = Woken::registry(2);
    let key = registry.create(1).unwrap();
    let reference = registry.retain(key).unwrap();
    let (pause, dropper) = drop_paused(&registry, reference);
    // The count is already zero: the release retires the entry itself.
    registry.release(key).unwrap();
    assert_eq!(registry.queued(), [key]);
    pause.resume(&registry);
    dropper.join().unwrap();
    assert_eq!(registry.queued(), [key], "retired exactly once");
    assert_eq!(registry.stats().retiring, 1);
    assert_eq!(woken.calls(), 1);
}

#[test]
fn an_older_last_drop_cannot_retire_a_later_incarnation_of_the_slot() {
    let registry = registry(1);
    let old = registry.create(1).unwrap();
    let reference = registry.retain(old).unwrap();
    let (pause, dropper) = drop_paused(&registry, reference);
    // The old incarnation retires, is finished and the slot is reused, all while the action waits.
    assert_eq!(retire(&registry, old), 1);
    let new = registry.create(2).unwrap();
    assert_eq!(new.slot(), old.slot());
    let held = registry.retain(new).unwrap();
    pause.resume(&registry);
    dropper.join().unwrap();
    assert_eq!(
        registry.check(new),
        Ok(()),
        "the new incarnation is untouched"
    );
    assert!(registry.queued().is_empty());
    drop(held);
    registry.release(new).unwrap();
    assert_eq!(registry.queued(), [new]);
}

#[test]
fn many_threads_retaining_cloning_and_dropping_never_retire_a_live_entry_and_it_retires_once() {
    let (registry, woken) = Woken::registry(2);
    let key = registry.create(1).unwrap();
    thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| {
                for _ in 0..2000 {
                    // The public token is live throughout, so every retain must succeed.
                    let reference = registry.retain(key).expect("the entry never retired early");
                    let clone = reference.clone();
                    drop(reference);
                    drop(clone);
                }
            });
        }
    });
    assert_eq!((registry.stats().live, registry.stats().retiring), (1, 0));
    assert_eq!(woken.calls(), 0);
    // References racing the release: afterwards it retires exactly once.
    let references: Vec<_> = (0..8).map(|_| registry.retain(key).unwrap()).collect();
    thread::scope(|scope| {
        scope.spawn(|| registry.release(key).unwrap());
        for reference in references {
            scope.spawn(move || {
                let clone = reference.clone();
                drop(reference);
                drop(clone);
            });
        }
    });
    assert_eq!(registry.queued(), [key]);
    assert_eq!((registry.stats().live, registry.stats().retiring), (0, 1));
    assert_eq!(woken.calls(), 1);
}

// ---------------------------------------------------------------------------------------------
// Bounds
// ---------------------------------------------------------------------------------------------

#[test]
fn churn_never_grows_storage_or_the_fifo_past_the_capacity() {
    let registry = registry(3);
    for round in 0..200_u32 {
        let keys: Vec<_> = (0..3)
            .map(|n| registry.create(round * 3 + n).unwrap())
            .collect();
        assert_eq!(registry.create(0), Err(CreateError::Full { capacity: 3 }));
        for key in &keys {
            registry.release(*key).unwrap();
        }
        let (slots, queued) = registry.storage();
        assert!(slots <= 3 && queued <= 3, "{slots} slots, {queued} queued");
        for key in drained(&registry) {
            registry.finish_retirement(key).unwrap();
        }
    }
    assert_eq!(registry.storage(), (3, 0));
    assert_eq!(registry.stats().free, 3);
}

#[test]
fn capacity_one_churn_with_an_undrained_finish_in_between_keeps_the_fifo_at_one() {
    let registry = registry(1);
    let mut generation = 1;
    for _ in 0..500 {
        let key = registry.create(0).unwrap();
        assert_eq!(key.generation(), generation);
        registry.release(key).unwrap();
        // Finishing before the drain is refused: the key stays queued and the slot is not reused.
        assert_eq!(
            registry.finish_retirement(key),
            Err(HandleError::NotDrained(key))
        );
        assert_eq!(registry.create(1), Err(CreateError::Full { capacity: 1 }));
        assert_eq!(registry.queued(), [key]);
        assert_eq!(drained(&registry), [key]);
        assert_eq!(registry.finish_retirement(key), Ok(0));
        let (slots, queued) = registry.storage();
        assert_eq!(
            (slots, queued),
            (1, 0),
            "no key of a finished generation stays queued"
        );
        generation += 1;
    }
}

#[test]
fn storage_grows_on_demand_and_not_before() {
    let registry = registry(1000);
    assert_eq!(registry.storage(), (0, 0));
    for n in 0..5 {
        registry.create(n).unwrap();
    }
    assert_eq!(registry.storage().0, 5);
    assert_eq!(registry.stats().free, 995);
}

// ---------------------------------------------------------------------------------------------
// Auto traits, messages
// ---------------------------------------------------------------------------------------------

#[test]
fn the_registry_and_its_references_are_send_and_sync_for_a_value_that_is_only_send() {
    fn assert_send_sync<X: Send + Sync>() {}
    assert_send_sync::<TextureRegistry<std::cell::Cell<u32>>>();
    assert_send_sync::<TextureRef<std::cell::Cell<u32>>>();
    assert_send_sync::<TextureKey>();
}

#[test]
fn an_error_message_gives_the_slot_and_the_generation_as_numbers() {
    let registry = registry(1);
    let key = registry.create(1).unwrap();
    registry.release(key).unwrap();
    let message = registry.check(key).unwrap_err().to_string();
    assert!(
        message.contains(&key.slot().to_string())
            && message.contains(&key.generation().to_string()),
        "{message}"
    );
    let message = registry.finish_retirement(key).unwrap_err().to_string();
    assert!(
        message.contains("slot 0") && message.contains("generation 1"),
        "{message}"
    );
    assert!(HandleError::Closed.to_string().contains("closed"));
    assert!(CreateError::Full { capacity: 7 }.to_string().contains('7'));
}

// ---------------------------------------------------------------------------------------------
// The service layer's view (CK-107): lifecycle under the lock, and the walk over every entry
// ---------------------------------------------------------------------------------------------

#[test]
fn the_lifecycle_of_an_entry_is_seen_under_the_lock_for_exactly_its_generation() {
    let registry = registry(2);
    let key = registry.create(1).unwrap();
    let lifecycle = |key| registry.with_entry_lifecycle(key, |life, _| life);
    assert_eq!(
        lifecycle(key),
        Ok(Lifecycle::Live {
            public: true,
            referenced: false
        })
    );
    let reference = registry.retain(key).unwrap();
    assert_eq!(
        lifecycle(key),
        Ok(Lifecycle::Live {
            public: true,
            referenced: true
        })
    );
    registry.release(key).unwrap();
    assert_eq!(
        lifecycle(key),
        Ok(Lifecycle::Live {
            public: false,
            referenced: true
        })
    );
    drop(reference);
    assert_eq!(lifecycle(key), Ok(Lifecycle::Retiring));
    // The closure may change the value.
    assert_eq!(
        registry.with_entry_lifecycle(key, |_, v| std::mem::replace(v, 5)),
        Ok(1)
    );
    assert_eq!(registry.with_entry_value(key, |v| *v), Ok(5));
    drained(&registry);
    registry.finish_retirement(key).unwrap();
    assert_eq!(lifecycle(key), Err(HandleError::Stale(key)));
    let other = self::registry(1).create(1).unwrap();
    assert_eq!(lifecycle(other), Err(HandleError::Foreign(other)));
    // The new incarnation: the old key still reaches nothing.
    let new = registry.create(2).unwrap();
    assert_eq!(lifecycle(key), Err(HandleError::Stale(key)));
    assert_eq!(
        lifecycle(new),
        Ok(Lifecycle::Live {
            public: true,
            referenced: false
        })
    );
}

#[test]
fn the_walk_over_entries_visits_live_and_retiring_ones_and_not_free_ones() {
    let registry = registry(4);
    let live = registry.create(1).unwrap();
    let retiring = registry.create(2).unwrap();
    let finished = registry.create(3).unwrap();
    registry.release(retiring).unwrap();
    registry.release(finished).unwrap();
    drained(&registry);
    registry.finish_retirement(finished).unwrap();
    let mut seen = Vec::new();
    registry.for_each_entry(|key, life, value| {
        seen.push((key, life, *value));
        *value += 10;
    });
    assert_eq!(
        seen,
        [
            (
                live,
                Lifecycle::Live {
                    public: true,
                    referenced: false
                },
                1
            ),
            (retiring, Lifecycle::Retiring, 2)
        ]
    );
    assert_eq!(registry.with_entry_value(live, |v| *v), Ok(11));
}

#[test]
fn a_refused_create_hands_the_value_back_without_dropping_it_under_the_lock() {
    let (registry, dropped, held) = probed(1);
    let key = registry.create(probe(&held, &dropped)).unwrap();
    let (error, value) = registry
        .create_returning(probe(&held, &dropped))
        .map(|_| ())
        .unwrap_err();
    assert_eq!(error, CreateError::Full { capacity: 1 });
    assert!(
        dropped.lock().unwrap().is_empty(),
        "the value came back, not dropped"
    );
    drop(value);
    assert_eq!(*dropped.lock().unwrap(), [false]);
    registry.close();
    let (error, value) = registry
        .create_returning(probe(&held, &dropped))
        .map(|_| ())
        .unwrap_err();
    assert_eq!(error, CreateError::Closed);
    drop(value);
    let _ = key;
}
