//! CK-106: the texture registry. Every wait is bounded; a test that fails while a thread is held lets it go first.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use super::*;

/// The longest any test waits for something that must happen.
const BOUND: Duration = Duration::from_secs(10);
/// How long a thread that must not be blocked has to finish.
const SHORT: Duration = Duration::from_secs(5);

fn wait_until(what: &str, mut condition: impl FnMut() -> bool) {
    let started = Instant::now();
    while !condition() {
        assert!(started.elapsed() < BOUND, "gave up waiting for {what}");
        thread::yield_now();
    }
}

fn registry(capacity: u32) -> TextureRegistry<u32> {
    TextureRegistry::new(capacity, None).expect("a registry")
}

/// A registry whose retiring wake counts its calls and notes whether the registry lock was held at the time.
struct Woken {
    calls: Arc<AtomicUsize>,
    held: Arc<AtomicBool>,
}

impl Woken {
    fn registry(capacity: u32) -> (TextureRegistry<u32>, Self) {
        let calls = Arc::new(AtomicUsize::new(0));
        let held = Arc::new(AtomicBool::new(false));
        let cell: Arc<Mutex<Option<TextureRegistry<u32>>>> = Arc::new(Mutex::new(None));
        let wake: RetiringWake = {
            let (calls, held, cell) = (Arc::clone(&calls), Arc::clone(&held), Arc::clone(&cell));
            Arc::new(move || {
                if cell
                    .lock()
                    .unwrap()
                    .as_ref()
                    .is_some_and(TextureRegistry::lock_is_held)
                {
                    held.store(true, Ordering::SeqCst);
                }
                calls.fetch_add(1, Ordering::SeqCst);
            })
        };
        let registry = TextureRegistry::new(capacity, Some(wake)).expect("a registry");
        *cell.lock().unwrap() = Some(registry.clone());
        (registry, Self { calls, held })
    }

    fn calls(&self) -> usize {
        self.calls.load(Ordering::SeqCst)
    }

    fn lock_was_held(&self) -> bool {
        self.held.load(Ordering::SeqCst)
    }
}

fn drained(registry: &TextureRegistry<u32>) -> Vec<TextureKey> {
    let mut out = Vec::new();
    registry.drain_retiring(&mut out, usize::MAX);
    out
}

/// Releases, drains and finishes: the whole retirement of an unreferenced entry.
fn retire(registry: &TextureRegistry<u32>, key: TextureKey) -> u32 {
    registry.release(key).expect("released");
    assert_eq!(drained(registry), [key]);
    registry.finish_retirement(key).expect("finished")
}

/// A value whose drop records whether the registry lock was held at the time.
struct Probe {
    held: Arc<dyn Fn() -> bool + Send + Sync>,
    dropped: Arc<Mutex<Vec<bool>>>,
}

impl Drop for Probe {
    fn drop(&mut self) {
        let held = (self.held)();
        self.dropped.lock().unwrap().push(held);
    }
}

/// What each drop of a `Probe` saw: whether the registry lock was held.
type Dropped = Arc<Mutex<Vec<bool>>>;

/// Answers whether the registry's lock is held right now. It holds the state weakly, so a value in it can carry it.
type Held = Arc<dyn Fn() -> bool + Send + Sync>;

fn probed(capacity: u32) -> (TextureRegistry<Probe>, Dropped, Held) {
    let registry = TextureRegistry::<Probe>::new(capacity, None).unwrap();
    let weak = Arc::downgrade(&registry.inner);
    let held: Arc<dyn Fn() -> bool + Send + Sync> = Arc::new(move || {
        weak.upgrade().is_some_and(|inner| {
            matches!(
                inner.state.try_lock(),
                Err(std::sync::TryLockError::WouldBlock)
            )
        })
    });
    (registry, Arc::new(Mutex::new(Vec::new())), held)
}

fn probe(held: &Arc<dyn Fn() -> bool + Send + Sync>, dropped: &Arc<Mutex<Vec<bool>>>) -> Probe {
    Probe {
        held: Arc::clone(held),
        dropped: Arc::clone(dropped),
    }
}

mod lifecycle_and_slots;
mod locking_and_wakes;
mod races_and_churn;
