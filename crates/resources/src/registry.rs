//! The texture registry: generational keys, public ownership, retained references and retirement
//! (`docs/scene-design.md` §4.1, §4.2, §4.4).
//!
//! # Identity
//!
//! A [`TextureKey`] names one *incarnation* of a logical slot: the registry's identity, the slot and a generation that
//! advances each time the slot is reused, so an old key can never reach a new resource. Its [`Display`](fmt::Display)
//! is its handle token ([`Token`](crate::token::Token)). Tokens are process-local identities, not saved data and not a security boundary.
//!
//! # Ownership
//!
//! A live entry has **public ownership** (one bit: the token a script or a Rust producer holds) and **retained
//! references** ([`TextureRef`]s, which quads, snapshots and frames will hold). When it has neither it becomes
//! *retiring*: no key reaches it, its slot is not reused, and its key is appended once to a FIFO that the owner
//! drains. The owner calls [`TextureRegistry::finish_retirement`] when nothing can use the resource any more; that
//! frees the slot with its generation advanced by one and hands back the value, to be dropped outside the lock.
//!
//! **A job holds a [`TextureKey`], never a [`TextureRef`].** A job that held a reference would keep the entry live, so
//! releasing the last public token and dropping the last quad would no longer begin retirement and cancel the job
//! (`docs/scene-design.md` §4.3). The owner reaches the entry of a key, whatever its ownership, with
//! [`TextureRegistry::with_entry_value`].
//!
//! # The last-reference race, and why it is correct
//!
//! A [`TextureRef`] is an `Arc` of the registry's shared state, the key and a per-slot atomic count of the
//! references to the entry. Everything that can change whether an entry is retiring happens under the one registry
//! lock, except the count's own atomic increments and decrements, and those are arranged so that nothing is lost:
//!
//! - **Clone takes no lock.** A clone is made from an existing reference, so the count is at least one while it
//!   increments. A count of zero is never incremented by a clone.
//! - **Only [`retain`](TextureRegistry::retain) raises the count from zero**, and it does so under the lock, after
//!   checking live public ownership.
//! - **Dropping a reference decrements the count without the lock.** Only the drop that took it from one to zero
//!   goes on, and it takes the lock once and *re-checks under it*: the entry is still this incarnation (the slot's
//!   generation is the key's), is live, has lost its public ownership and the count is still zero. Otherwise it does
//!   nothing.
//! - A new `retain` that ran between the decrement and the lock raised the count again, so the re-check sees a
//!   non-zero count and the entry stays live; that new reference's own last drop reconciles later. A `retain`
//!   that runs after the lock finds the entry already retiring, which has no public ownership, and is refused.
//! - The transition is `Live -> Retiring`, made only from `Live`, so two last-drop actions (an older one and a newer
//!   one), or one of them and [`release`](TextureRegistry::release) or [`close`](TextureRegistry::close), cannot
//!   both retire the entry: the second finds `Retiring` and does nothing. An action left over from an earlier
//!   incarnation carries an older generation and finds nothing.
//!
//! So an entry retires exactly once, never while a reference exists, and never because of a stale decision.
//!
//! # Locking
//!
//! Every operation takes the one registry lock at most once, does no I/O and never runs while holding another lock
//! of this crate. No value is ever dropped while it is held: [`finish_retirement`](TextureRegistry::finish_retirement)
//! returns the value, [`close`](TextureRegistry::close) drops none and the shared state, with the values left in it,
//! is dropped when the last registry handle or reference goes.

use std::collections::VecDeque;
use std::fmt;
#[cfg(test)]
use std::ops::{Deref, DerefMut};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use crate::token::RegistryId;
#[cfg(test)]
use crate::token::{RegistryIdsExhausted, TokenError, TokenKind};

/// The retiring wake: called when an entry becomes retiring and the FIFO was empty, after the registry released its
/// lock. It is a wake, not a delivery: the owner drains the FIFO. It must be short, must not block, must not call the
/// registry synchronously and must not panic (a panic reaches the caller of the operation that retired the entry).
pub type RetiringWake = Arc<dyn Fn() + Send + Sync>;

/// Where an entry is in its life.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    Free,
    /// `public` is the one bit of public ownership.
    Live {
        public: bool,
    },
    /// `drained` is set when `drain_retiring` has handed the key out.
    Retiring {
        drained: bool,
    },
    /// The slot's generation is `u64::MAX` and it was freed: never reused.
    Exhausted,
}

struct Slot<T> {
    generation: u64,
    phase: Phase,
    value: Option<T>,
    /// The number of `TextureRef`s of this slot's current entry. One allocation serves every incarnation of the
    /// slot: a reference left over from an earlier one has already decremented, and acts only through its key's
    /// generation.
    refs: Arc<AtomicUsize>,
}

struct State<T> {
    /// Slots ever used, in index order; never longer than the capacity.
    slots: Vec<Slot<T>>,
    /// Freed slots, oldest first.
    free: VecDeque<u32>,
    /// Retiring keys not yet drained, oldest first; every entry is in it at most once.
    fifo: VecDeque<TextureKey>,
    closed: bool,
    live: u32,
    retiring: u32,
    exhausted: u32,
}

struct Inner<T> {
    id: RegistryId,
    capacity: u32,
    on_retiring: Option<RetiringWake>,
    state: Mutex<State<T>>,
    /// Called by a dropped last reference between its decrement and its lock (tests only).
    #[cfg(test)]
    drop_pause: Mutex<Option<Arc<dyn Fn() + Send + Sync>>>,
}

/// The registry of textures: a cloneable handle on shared state.
pub struct TextureRegistry<T: Send> {
    inner: Arc<Inner<T>>,
}

impl<T: Send> Clone for TextureRegistry<T> {
    fn clone(&self) -> Self {
        Self {
            inner: Arc::clone(&self.inner),
        }
    }
}

impl<T: Send> fmt::Debug for TextureRegistry<T> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("TextureRegistry")
            .field("id", &self.inner.id)
            .field("stats", &self.stats())
            .finish()
    }
}

impl<T> State<T> {
    /// The slot of `key` if the key names its current incarnation.
    fn entry(&mut self, key: TextureKey) -> Option<&mut Slot<T>> {
        self.slots
            .get_mut(usize::try_from(key.slot).ok()?)
            .filter(|slot| slot.generation == key.generation)
    }

    /// Makes the live entry at `index` retiring and appends its key to the FIFO. Returns whether the FIFO was empty,
    /// that is whether the retiring wake is owed.
    fn retire(&mut self, registry: RegistryId, index: usize) -> bool {
        let slot = &mut self.slots[index];
        debug_assert!(matches!(slot.phase, Phase::Live { .. }));
        slot.phase = Phase::Retiring { drained: false };
        let key = TextureKey {
            registry,
            slot: u32::try_from(index).unwrap_or(u32::MAX),
            generation: slot.generation,
        };
        self.live -= 1;
        self.retiring += 1;
        let was_empty = self.fifo.is_empty();
        self.fifo.push_back(key);
        was_empty
    }

    /// Room for slot number `self.slots.len()` and the queues that can hold it, grown in steps and never past
    /// `capacity`. A failure reserves nothing it cannot use and changes no entry.
    fn grow(&mut self, capacity: u32) -> Result<(), ()> {
        let have = self.slots.len();
        if have < self.slots.capacity()
            && have < self.free.capacity()
            && have < self.fifo.capacity()
        {
            return Ok(());
        }
        let want = usize::try_from(capacity).unwrap_or(usize::MAX);
        let target = have.saturating_mul(2).max(4).min(want);
        self.slots
            .try_reserve_exact(target - have)
            .map_err(|_| ())?;
        self.free
            .try_reserve_exact(target.saturating_sub(self.free.len()))
            .map_err(|_| ())?;
        self.fifo
            .try_reserve_exact(target.saturating_sub(self.fifo.len()))
            .map_err(|_| ())?;
        Ok(())
    }
}

/// The registry lock's guard. In tests it also records, per thread, that the lock is held (`lockdebug`).
#[cfg(test)]
struct Locked<'a, T> {
    guard: MutexGuard<'a, State<T>>,
    _held: crate::lockdebug::Held,
}

#[cfg(test)]
impl<T> Deref for Locked<'_, T> {
    type Target = State<T>;

    fn deref(&self) -> &State<T> {
        &self.guard
    }
}

#[cfg(test)]
impl<T> DerefMut for Locked<'_, T> {
    fn deref_mut(&mut self) -> &mut State<T> {
        &mut self.guard
    }
}

#[cfg(not(test))]
type Locked<'a, T> = MutexGuard<'a, State<T>>;

impl<T: Send> Inner<T> {
    fn lock(&self) -> Locked<'_, T> {
        let guard = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        #[cfg(test)]
        {
            Locked {
                guard,
                _held: crate::lockdebug::Held::new(),
            }
        }
        #[cfg(not(test))]
        guard
    }

    fn wake(&self, owed: bool) {
        if owed && let Some(wake) = &self.on_retiring {
            wake();
        }
    }

    /// The failure for a key that is not this registry's.
    fn check_registry(&self, key: TextureKey) -> Result<(), HandleError> {
        if key.registry == self.id {
            Ok(())
        } else {
            Err(HandleError::Foreign(key))
        }
    }

    /// The live entry of a key with public ownership, for the script-facing operations.
    fn public_entry<'a>(
        &self,
        state: &'a mut State<T>,
        key: TextureKey,
    ) -> Result<&'a mut Slot<T>, HandleError> {
        self.check_registry(key)?;
        if state.closed {
            return Err(HandleError::Closed);
        }
        match state.entry(key) {
            Some(slot) if matches!(slot.phase, Phase::Live { public: true }) => Ok(slot),
            _ => Err(HandleError::Stale(key)),
        }
    }

    /// A dropped last reference's reconciliation (see the module documentation).
    fn last_reference_dropped(&self, key: TextureKey) {
        #[cfg(test)]
        {
            let pause = self
                .drop_pause
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clone();
            if let Some(pause) = pause {
                pause();
            }
        }
        let owed = {
            let mut state = self.lock();
            let index = usize::try_from(key.slot).unwrap_or(usize::MAX);
            let retire = state.entry(key).is_some_and(|slot| {
                matches!(slot.phase, Phase::Live { public: false })
                    && slot.refs.load(Ordering::SeqCst) == 0
            });
            retire && state.retire(self.id, index)
        };
        self.wake(owed);
    }
}

mod handle;
mod types;

pub use handle::TextureRef;
pub(crate) use types::Lifecycle;
pub use types::{CreateError, HandleError, NewError, RegistryStats, TextureKey};

#[cfg(test)]
mod tests;

#[cfg(test)]
impl<T: Send> TextureRegistry<T> {
    /// Whether another holder has the registry lock right now (tests only: a drop probe).
    pub(crate) fn lock_is_held(&self) -> bool {
        matches!(
            self.inner.state.try_lock(),
            Err(std::sync::TryLockError::WouldBlock)
        )
    }

    /// Runs `body` with the registry lock held (tests only).
    pub(crate) fn with_lock_held<R>(&self, body: impl FnOnce() -> R) -> R {
        let _guard = self.inner.lock();
        body()
    }

    /// How many slots have ever been used, and how many keys wait in the retiring FIFO (tests only).
    pub(crate) fn storage(&self) -> (usize, usize) {
        let state = self.inner.lock();
        (state.slots.len(), state.fifo.len())
    }

    /// The keys waiting in the retiring FIFO, oldest first (tests only).
    pub(crate) fn queued(&self) -> Vec<TextureKey> {
        self.inner.lock().fifo.iter().copied().collect()
    }

    /// Sets the generation of the live entry of `key` and returns the key with it (tests only: reaching
    /// `u64::MAX` takes 2^64 reuses otherwise).
    pub(crate) fn force_generation(&self, key: TextureKey, generation: u64) -> TextureKey {
        let mut state = self.inner.lock();
        let slot = state.entry(key).expect("a live entry");
        slot.generation = generation;
        TextureKey { generation, ..key }
    }

    /// Makes a dropped last reference call `pause` between its decrement and its lock (tests only).
    pub(crate) fn pause_last_drops(&self, pause: Arc<dyn Fn() + Send + Sync>) {
        *self
            .inner
            .drop_pause
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(pause);
    }

    /// Removes the pause (tests only).
    pub(crate) fn unpause_last_drops(&self) {
        *self
            .inner
            .drop_pause
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = None;
    }
}
