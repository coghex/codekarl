//! Public operations on [`TextureRegistry`] and retained [`TextureRef`] handles.

use std::collections::VecDeque;
use std::fmt;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use crate::token::{RegistryId, RegistryIdsExhausted};

use super::{
    CreateError, HandleError, Inner, Lifecycle, NewError, Phase, RegistryStats, RetiringWake, Slot,
    State, TextureKey, TextureRegistry,
};

impl<T: Send> TextureRegistry<T> {
    /// A registry of up to `capacity` logical texture slots. `on_retiring` is the retiring wake (`None`: the owner
    /// polls [`drain_retiring`](Self::drain_retiring)).
    ///
    /// # Errors
    ///
    /// [`NewError::ZeroCapacity`] for 0 and [`NewError::Ids`] when the process has issued every registry identity.
    pub fn new(capacity: u32, on_retiring: Option<RetiringWake>) -> Result<Self, NewError> {
        Self::with_id(capacity, on_retiring, RegistryId::allocate())
    }

    pub(crate) fn with_id(
        capacity: u32,
        on_retiring: Option<RetiringWake>,
        id: Result<RegistryId, RegistryIdsExhausted>,
    ) -> Result<Self, NewError> {
        if capacity == 0 {
            return Err(NewError::ZeroCapacity);
        }
        let id = id.map_err(NewError::Ids)?;
        Ok(Self {
            inner: Arc::new(Inner {
                id,
                capacity,
                on_retiring,
                state: Mutex::new(State {
                    slots: Vec::new(),
                    free: VecDeque::new(),
                    fifo: VecDeque::new(),
                    closed: false,
                    live: 0,
                    retiring: 0,
                    exhausted: 0,
                }),
                #[cfg(test)]
                drop_pause: Mutex::new(None),
            }),
        })
    }

    /// This registry's identity.
    #[must_use]
    pub fn id(&self) -> RegistryId {
        self.inner.id
    }

    /// The most slots the registry holds.
    #[must_use]
    pub fn capacity(&self) -> u32 {
        self.inner.capacity
    }

    /// Takes a free slot (the oldest freed first, otherwise the next never-used one), stores `value`, gives it public
    /// ownership and returns its key.
    ///
    /// # Errors
    ///
    /// [`CreateError::Closed`], [`CreateError::Full`] when no slot is free (retiring and permanently retired slots
    /// count as used), and [`CreateError::OutOfMemory`] when the memory for a new slot cannot be reserved.
    pub fn create(&self, value: T) -> Result<TextureKey, CreateError> {
        // On a refusal the value comes back and is dropped here, after the registry lock was released.
        self.create_returning(value)
            .map_err(|(error, _value)| error)
    }

    /// `create`, handing the value back on a refusal so that a caller that holds another lock can drop it after
    /// releasing that one.
    pub(crate) fn create_returning(&self, value: T) -> Result<TextureKey, (CreateError, T)> {
        let mut state = self.inner.lock();
        if state.closed {
            return Err((CreateError::Closed, value));
        }
        let index = if let Some(index) = state.free.pop_front() {
            usize::try_from(index).unwrap_or(usize::MAX)
        } else if state.slots.len() < usize::try_from(self.inner.capacity).unwrap_or(usize::MAX) {
            if state.grow(self.inner.capacity).is_err() {
                return Err((CreateError::OutOfMemory, value));
            }
            state.slots.push(Slot {
                generation: 1,
                phase: Phase::Free,
                value: None,
                refs: Arc::new(AtomicUsize::new(0)),
            });
            state.slots.len() - 1
        } else {
            return Err((
                CreateError::Full {
                    capacity: self.inner.capacity,
                },
                value,
            ));
        };
        let slot = &mut state.slots[index];
        slot.phase = Phase::Live { public: true };
        slot.value = Some(value);
        let key = TextureKey {
            registry: self.inner.id,
            slot: u32::try_from(index).unwrap_or(u32::MAX),
            generation: slot.generation,
        };
        state.live += 1;
        Ok(key)
    }

    /// Whether `key` may be used now: live public ownership in this registry.
    ///
    /// # Errors
    ///
    /// [`HandleError::Foreign`], [`HandleError::Closed`] or [`HandleError::Stale`].
    pub fn check(&self, key: TextureKey) -> Result<(), HandleError> {
        let mut state = self.inner.lock();
        self.inner.public_entry(&mut state, key).map(|_| ())
    }

    /// A retained reference to the entry of `key`, which needs live public ownership (a quad is created from a public
    /// token).
    ///
    /// # Errors
    ///
    /// As [`check`](Self::check).
    pub fn retain(&self, key: TextureKey) -> Result<TextureRef<T>, HandleError> {
        let mut state = self.inner.lock();
        let slot = self.inner.public_entry(&mut state, key)?;
        // Raised from zero only here, under the lock, and only while the entry has public ownership.
        slot.refs.fetch_add(1, Ordering::SeqCst);
        let refs = Arc::clone(&slot.refs);
        drop(state);
        Ok(TextureRef {
            inner: Arc::clone(&self.inner),
            key,
            refs,
        })
    }

    /// Ends public ownership of `key` at once. An entry with no retained reference becomes retiring.
    ///
    /// # Errors
    ///
    /// As [`check`](Self::check); a second release is [`HandleError::Stale`].
    pub fn release(&self, key: TextureKey) -> Result<(), HandleError> {
        let owed = {
            let mut state = self.inner.lock();
            let slot = self.inner.public_entry(&mut state, key)?;
            slot.phase = Phase::Live { public: false };
            let unreferenced = slot.refs.load(Ordering::SeqCst) == 0;
            let index = usize::try_from(key.slot).unwrap_or(usize::MAX);
            unreferenced && state.retire(self.inner.id, index)
        };
        self.inner.wake(owed);
        Ok(())
    }

    /// Runs `f` on the value of `key`, under the registry lock, and returns its result. The key needs live public
    /// ownership.
    ///
    /// `f` must be short, must not call the registry, and must not drop a [`TextureRef`] or a large value: it would
    /// deadlock, or hold the lock across a large free.
    ///
    /// # Errors
    ///
    /// As [`check`](Self::check).
    pub fn with_value<R>(
        &self,
        key: TextureKey,
        f: impl FnOnce(&mut T) -> R,
    ) -> Result<R, HandleError> {
        let mut state = self.inner.lock();
        let slot = self.inner.public_entry(&mut state, key)?;
        slot.value.as_mut().map(f).ok_or(HandleError::Stale(key))
    }

    /// The owner's accessor: runs `f` on the value of the entry of exactly this key's generation, under the registry
    /// lock, **whatever its ownership**: live with public ownership, live through retained references only, or
    /// retiring. It keeps working after [`close`](Self::close). It is for the owner of the per-resource state, not for
    /// validating a script's token: script-facing operations use [`check`](Self::check), [`retain`](Self::retain),
    /// [`release`](Self::release) and [`with_value`](Self::with_value), which require live public ownership.
    ///
    /// `f` has the rules of [`with_value`](Self::with_value). A job holds a [`TextureKey`] and reaches its entry
    /// through this method, never through a [`TextureRef`].
    ///
    /// # Errors
    ///
    /// [`HandleError::Foreign`], or [`HandleError::Stale`] once the entry's retirement has finished.
    pub fn with_entry_value<R>(
        &self,
        key: TextureKey,
        f: impl FnOnce(&mut T) -> R,
    ) -> Result<R, HandleError> {
        self.inner.check_registry(key)?;
        let mut state = self.inner.lock();
        match state.entry(key) {
            Some(slot) if matches!(slot.phase, Phase::Live { .. } | Phase::Retiring { .. }) => {
                slot.value.as_mut().map(f).ok_or(HandleError::Stale(key))
            }
            _ => Err(HandleError::Stale(key)),
        }
    }

    /// The entry of `key` with its lifecycle, for the service layer: runs `f` under the registry lock on the value of the
    /// entry of exactly this key's generation, live (with or without public ownership) or retiring, and returns its
    /// result. The decision to accept work is made inside `f`, so a last-reference drop (which needs this lock to make
    /// the entry retiring) falls either before it or after it. `f` has the rules of [`with_value`](Self::with_value);
    /// it may move values out for the caller to drop, and drops none itself.
    pub(crate) fn with_entry_lifecycle<R>(
        &self,
        key: TextureKey,
        f: impl FnOnce(Lifecycle, &mut T) -> R,
    ) -> Result<R, HandleError> {
        self.inner.check_registry(key)?;
        let mut state = self.inner.lock();
        match state.entry(key) {
            Some(slot) => {
                let lifecycle = match slot.phase {
                    Phase::Live { public } => Lifecycle::Live {
                        public,
                        referenced: slot.refs.load(Ordering::SeqCst) > 0,
                    },
                    Phase::Retiring { .. } => Lifecycle::Retiring,
                    Phase::Free | Phase::Exhausted => return Err(HandleError::Stale(key)),
                };
                slot.value
                    .as_mut()
                    .map(|value| f(lifecycle, value))
                    .ok_or(HandleError::Stale(key))
            }
            None => Err(HandleError::Stale(key)),
        }
    }

    /// Runs `f` on every live or retiring entry, under the registry lock, in slot order (for the service's `close`,
    /// which is O(capacity) like the registry's own). `f` has the rules of
    /// [`with_value`](Self::with_value).
    pub(crate) fn for_each_entry(&self, mut f: impl FnMut(TextureKey, Lifecycle, &mut T)) {
        let mut state = self.inner.lock();
        let id = self.inner.id;
        for (index, slot) in state.slots.iter_mut().enumerate() {
            let lifecycle = match slot.phase {
                Phase::Live { public } => Lifecycle::Live {
                    public,
                    referenced: slot.refs.load(Ordering::SeqCst) > 0,
                },
                Phase::Retiring { .. } => Lifecycle::Retiring,
                Phase::Free | Phase::Exhausted => continue,
            };
            let key = TextureKey {
                registry: id,
                slot: u32::try_from(index).unwrap_or(u32::MAX),
                generation: slot.generation,
            };
            if let Some(value) = slot.value.as_mut() {
                f(key, lifecycle, value);
            }
        }
    }

    /// Moves at most `limit` retiring keys into `out`, oldest first, and marks them drained. A key is handed out
    /// once.
    pub fn drain_retiring(&self, out: &mut Vec<TextureKey>, limit: usize) -> usize {
        // Reserved before the lock, so nothing below allocates under it; the FIFO never holds more than `capacity`.
        out.reserve(limit.min(usize::try_from(self.inner.capacity).unwrap_or(usize::MAX)));
        let mut state = self.inner.lock();
        let mut moved = 0;
        while moved < limit {
            let Some(key) = state.fifo.pop_front() else {
                break;
            };
            if let Some(slot) = state.entry(key) {
                slot.phase = Phase::Retiring { drained: true };
            }
            out.push(key);
            moved += 1;
        }
        moved
    }

    /// The proof point the owners call once nothing can use the resource any more: frees the slot with its generation
    /// advanced by one (a slot whose generation is `u64::MAX` is never reused) and returns the value, to be dropped
    /// outside the lock.
    ///
    /// # Errors
    ///
    /// [`HandleError::Foreign`]; [`HandleError::Stale`] for an entry that is not retiring with that generation (live,
    /// already finished, reused); [`HandleError::NotDrained`] for a retiring key that [`drain_retiring`](Self::drain_retiring)
    /// has not handed out, which changes nothing. It works after [`close`](Self::close).
    pub fn finish_retirement(&self, key: TextureKey) -> Result<T, HandleError> {
        self.inner.check_registry(key)?;
        let mut state = self.inner.lock();
        let Some(slot) = state.entry(key) else {
            return Err(HandleError::Stale(key));
        };
        match slot.phase {
            Phase::Retiring { drained: true } => {}
            Phase::Retiring { drained: false } => return Err(HandleError::NotDrained(key)),
            _ => return Err(HandleError::Stale(key)),
        }
        let value = slot.value.take().ok_or(HandleError::Stale(key))?;
        let exhausted = slot.generation == u64::MAX;
        if exhausted {
            slot.phase = Phase::Exhausted;
        } else {
            slot.generation += 1;
            slot.phase = Phase::Free;
        }
        state.retiring -= 1;
        if exhausted {
            state.exhausted += 1;
        } else {
            state.free.push_back(key.slot);
        }
        drop(state);
        Ok(value)
    }

    /// Ends the run: ends public ownership of every live entry (so a forgotten release cannot outlive it) and makes
    /// every later `create` and key operation [`Closed`](HandleError::Closed). It drops no value. Entries with no
    /// retained reference become retiring at once; the rest retire when their last [`TextureRef`] drops.
    /// [`drain_retiring`](Self::drain_retiring), [`finish_retirement`](Self::finish_retirement),
    /// [`with_entry_value`](Self::with_entry_value), [`TextureRef::with_value`] and the retiring wake keep working, so
    /// teardown can finish. A second close does nothing.
    pub fn close(&self) {
        let owed = {
            let mut state = self.inner.lock();
            if state.closed {
                return;
            }
            state.closed = true;
            let mut owed = false;
            for index in 0..state.slots.len() {
                let slot = &mut state.slots[index];
                if slot.phase != (Phase::Live { public: true }) {
                    continue;
                }
                slot.phase = Phase::Live { public: false };
                if slot.refs.load(Ordering::SeqCst) == 0 {
                    owed |= state.retire(self.inner.id, index);
                }
            }
            owed
        };
        self.inner.wake(owed);
    }

    /// The counters.
    #[must_use]
    pub fn stats(&self) -> RegistryStats {
        let state = self.inner.lock();
        let never_used = self
            .inner
            .capacity
            .saturating_sub(u32::try_from(state.slots.len()).unwrap_or(u32::MAX));
        RegistryStats {
            capacity: self.inner.capacity,
            live: state.live,
            retiring: state.retiring,
            exhausted: state.exhausted,
            free: u32::try_from(state.free.len()).unwrap_or(u32::MAX) + never_used,
        }
    }
}

/// A retained reference to a texture entry: it keeps the entry (and the registry's shared state) alive after the
/// public token is released or the registry is closed, so existing quads keep working.
///
/// Cloning takes no registry lock (it raises an atomic count); dropping a reference that is not the entry's last takes
/// none either; dropping the last takes it once. A job must not hold one: it holds the [`TextureKey`] (see the module
/// documentation).
pub struct TextureRef<T: Send> {
    inner: Arc<Inner<T>>,
    key: TextureKey,
    refs: Arc<AtomicUsize>,
}

impl<T: Send> TextureRef<T> {
    /// The key of the entry this reference retains.
    #[must_use]
    pub fn key(&self) -> TextureKey {
        self.key
    }

    /// The number of references retaining this entry (this one included) at the moment of the call.
    ///
    /// For tests: a snapshot, which other holders may change at once. It reads the count with the same ordering the references use.
    #[doc(hidden)]
    #[must_use]
    pub fn reference_count(&self) -> usize {
        self.refs.load(Ordering::SeqCst)
    }

    /// Runs `f` on the value, under the registry lock. It works for any holder of a reference, whatever the entry's
    /// public ownership and even after the registry is closed or every registry handle is dropped.
    ///
    /// `f` must be short, must not call the registry, and must not drop a [`TextureRef`] or a large value.
    ///
    /// # Panics
    ///
    /// Only if the registry's own invariant is broken: an entry with a retained reference is always live and holds
    /// its value.
    pub fn with_value<R>(&self, f: impl FnOnce(&mut T) -> R) -> R {
        let mut state = self.inner.lock();
        let value = state
            .entry(self.key)
            .and_then(|slot| slot.value.as_mut())
            .expect("an entry with a retained reference is live and has its value");
        f(value)
    }
}

impl<T: Send> Clone for TextureRef<T> {
    fn clone(&self) -> Self {
        // This reference holds the count above zero, so the count is never raised from zero here (only `retain`, under
        // the lock, does that).
        if self.refs.fetch_add(1, Ordering::SeqCst) > usize::MAX / 2 {
            std::process::abort();
        }
        Self {
            inner: Arc::clone(&self.inner),
            key: self.key,
            refs: Arc::clone(&self.refs),
        }
    }
}

impl<T: Send> Drop for TextureRef<T> {
    fn drop(&mut self) {
        if self.refs.fetch_sub(1, Ordering::SeqCst) == 1 {
            self.inner.last_reference_dropped(self.key);
        }
    }
}

impl<T: Send> fmt::Debug for TextureRef<T> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("TextureRef")
            .field("key", &self.key)
            .finish_non_exhaustive()
    }
}
