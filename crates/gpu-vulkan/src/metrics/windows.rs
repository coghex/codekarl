use super::RangeAdmission;

// ---------------------------------------------------------------------------------------------
// Windows
// ---------------------------------------------------------------------------------------------

/// A measurement window as the requester defines it, once, for both owners: `[start, end)` on the instrumentation's clock. `end`
/// is open until [`Windows::end`] sets it (the application's run end).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MetricsWindow {
    /// A per-run counter, never reused.
    pub id: u32,
    /// The first nanosecond in the window.
    pub start: u64,
    /// The first nanosecond after the window, `None` while open.
    pub end: Option<u64>,
}

impl MetricsWindow {
    /// Whether `ns` lies in `[start, end)`.
    #[must_use]
    pub fn contains(&self, ns: u64) -> bool {
        ns >= self.start && self.end.is_none_or(|end| ns < end)
    }
}

/// Why a window request was refused (nothing changed).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RequestError {
    /// The request starts before the current window's end, or the current window has no end yet.
    Overlaps,
    /// An earlier request has not been adopted yet: the owner keeps one pending request, and a second would erase it.
    Pending,
    /// The id is not greater than every earlier id (ids are never reused), or the counter ran out.
    IdNotNew,
    /// The window's end is not after its start.
    EmptyWindow,
}

/// What `end` could not do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EndError {
    /// No window with that id is the current one.
    UnknownWindow,
    /// The window already has an end.
    AlreadyEnded,
    /// The end is not after the window's start.
    BeforeStart,
}

/// How many of `first + k * step`, `k` in `0..count`, lie in `[lo, hi)` (`hi` open when `None`), and the latest of them. Exact
/// whatever `count` is: integer arithmetic on the range, in `u128`.
fn count_in(first: u64, step: u64, count: u64, lo: u64, hi: Option<u64>) -> (u64, u64) {
    if count == 0 {
        return (0, 0);
    }
    let (first, step, count) = (
        u128::from(first),
        u128::from(step.max(1)),
        u128::from(count),
    );
    let k_from = u128::from(lo).saturating_sub(first).div_ceil(step);
    let k_to = hi
        .map_or(count, |hi| {
            u128::from(hi).saturating_sub(first).div_ceil(step)
        })
        .min(count);
    if k_to <= k_from {
        return (0, 0);
    }
    let latest = first + (k_to - 1) * step;
    (
        u64::try_from(k_to - k_from).unwrap_or(u64::MAX),
        u64::try_from(latest).unwrap_or(u64::MAX),
    )
}

/// One window with the statistics an owner gathered for it.
#[derive(Debug, Clone)]
pub struct Tracked<S> {
    /// The window.
    pub window: MetricsWindow,
    /// When the owner adopted it (its own boundary), `None` until then.
    pub adopted_at: Option<u64>,
    /// Adopted after `start`: samples between `start` and the adoption could not be admitted, so the window is **not** a pass.
    pub late_adopted: bool,
    /// Samples (by their own timestamp) that fell outside every window the owner knew.
    pub outside: u64,
    /// Results that belonged to a window older than the last ended one, which the owner no longer keeps.
    pub dropped_late: u64,
    /// The latest timestamp admitted to the window (zero: none yet).
    pub last_admitted_ns: u64,
    /// The end was set when a sample at or after it had already been admitted: the window holds work past its end. Never expected
    /// (the end is set while the owner admits nothing); it is a flag so that it cannot pass unnoticed.
    pub end_overrun: bool,
    /// The owner's statistics for this window.
    pub stats: S,
}

impl<S: Default> Tracked<S> {
    fn new(window: MetricsWindow) -> Self {
        Self {
            window,
            adopted_at: None,
            late_adopted: false,
            outside: 0,
            dropped_late: 0,
            last_admitted_ns: 0,
            end_overrun: false,
            stats: S::default(),
        }
    }
}

/// An owner's windows: the pending request, the current window and the last ended one (two kept), with admission by the sample's own
/// timestamp.
#[derive(Debug)]
pub struct Windows<S> {
    pending: Option<MetricsWindow>,
    current: Option<Tracked<S>>,
    last_ended: Option<Tracked<S>>,
    last_id: Option<u32>,
    /// Results older than anything kept (counted when no window exists to hold the count).
    dropped_late: u64,
    /// Samples outside every window when none is current.
    outside: u64,
}

impl<S: Default> Default for Windows<S> {
    fn default() -> Self {
        Self::new()
    }
}

impl<S: Default> Windows<S> {
    /// Windows with nothing requested.
    #[must_use]
    pub fn new() -> Self {
        Self {
            pending: None,
            current: None,
            last_ended: None,
            last_id: None,
            dropped_late: 0,
            outside: 0,
        }
    }

    /// Takes a request. It is adopted at the owner's next [`boundary`](Self::boundary).
    ///
    /// # Errors
    ///
    /// A request that overlaps the current window (its start is before the current window's end, or the current has no end), whose
    /// id is not new, or whose end is not after its start, is refused and changes nothing.
    pub fn request(&mut self, window: MetricsWindow) -> Result<(), RequestError> {
        if window.end.is_some_and(|end| end <= window.start) {
            return Err(RequestError::EmptyWindow);
        }
        if self.last_id.is_some_and(|last| window.id <= last) || self.last_id == Some(u32::MAX) {
            return Err(RequestError::IdNotNew);
        }
        // One request waits at a time: a second would silently erase the first, which was acknowledged. Refused, nothing changes.
        if self.pending.is_some() {
            return Err(RequestError::Pending);
        }
        let blocked = |tracked: &Tracked<S>| match tracked.window.end {
            None => true,
            Some(end) => window.start < end,
        };
        if self.current.as_ref().is_some_and(blocked) {
            return Err(RequestError::Overlaps);
        }
        self.pending = Some(window);
        self.last_id = Some(window.id);
        Ok(())
    }

    /// The owner's boundary at `now`: a pending request is adopted (its adoption time is `now`, and it is late if `now` is after its
    /// `start`), and the current window is retired to `last_ended` once `now` has passed its end.
    pub fn boundary(&mut self, now: u64) {
        if let Some(current) = &self.current
            && current.window.end.is_some_and(|end| now >= end)
            && self.pending.is_some()
        {
            self.last_ended = self.current.take();
        }
        if self.current.is_none()
            && let Some(window) = self.pending.take()
        {
            let mut tracked = Tracked::new(window);
            tracked.adopted_at = Some(now);
            tracked.late_adopted = now > window.start;
            self.current = Some(tracked);
        }
    }

    /// Sets the end of the current (or pending) window `id`.
    ///
    /// # Errors
    ///
    /// The window is unknown, already ended, or `end` is not after its start.
    pub fn end(&mut self, id: u32, end: u64) -> Result<(), EndError> {
        if let Some(pending) = self.pending.as_mut().filter(|window| window.id == id) {
            if pending.end.is_some() {
                return Err(EndError::AlreadyEnded);
            }
            if end <= pending.start {
                return Err(EndError::BeforeStart);
            }
            pending.end = Some(end);
            return Ok(());
        }
        let Some(tracked) = self
            .current
            .as_mut()
            .filter(|tracked| tracked.window.id == id)
        else {
            return Err(EndError::UnknownWindow);
        };
        if tracked.window.end.is_some() {
            return Err(EndError::AlreadyEnded);
        }
        if end <= tracked.window.start {
            return Err(EndError::BeforeStart);
        }
        tracked.window.end = Some(end);
        // A sample at or after the end already admitted means the end reached this owner after work past it: flagged.
        tracked.end_overrun = tracked.last_admitted_ns >= end;
        Ok(())
    }

    /// The window a sample timestamped `ns` belongs to, with its statistics: the current window, else the last ended one (a late
    /// result is attributed to its own window), else `None` after counting it as outside (inside the span the owner knows) or dropped
    /// late (before the last ended window began).
    pub fn admit(&mut self, ns: u64) -> Option<&mut Tracked<S>> {
        if self
            .current
            .as_ref()
            .is_some_and(|tracked| tracked.window.contains(ns))
        {
            let tracked = self.current.as_mut()?;
            tracked.last_admitted_ns = tracked.last_admitted_ns.max(ns);
            return Some(tracked);
        }
        if self
            .last_ended
            .as_ref()
            .is_some_and(|tracked| tracked.window.contains(ns))
        {
            let tracked = self.last_ended.as_mut()?;
            tracked.last_admitted_ns = tracked.last_admitted_ns.max(ns);
            return Some(tracked);
        }
        let known_older = self
            .last_ended
            .as_ref()
            .is_some_and(|tracked| ns < tracked.window.start);
        if known_older {
            self.dropped_late = self.dropped_late.saturating_add(1);
            if let Some(tracked) = self.current.as_mut() {
                tracked.dropped_late = tracked.dropped_late.saturating_add(1);
            }
        } else if let Some(tracked) = self.current.as_mut() {
            tracked.outside = tracked.outside.saturating_add(1);
        } else {
            self.outside = self.outside.saturating_add(1);
        }
        None
    }

    /// The window that contains `ns` among the ones the owner keeps (the current one, else the last ended one), without counting
    /// anything as outside. For a result whose own timestamps, and not a frame's commit, decide its window.
    pub fn window_at(&mut self, ns: u64) -> Option<&mut Tracked<S>> {
        if self
            .current
            .as_ref()
            .is_some_and(|tracked| tracked.window.contains(ns))
        {
            return self.current.as_mut();
        }
        self.last_ended
            .as_mut()
            .filter(|tracked| tracked.window.contains(ns))
    }

    /// The current window, mutably.
    pub fn current_mut(&mut self) -> Option<&mut Tracked<S>> {
        self.current.as_mut()
    }

    /// The last ended window, mutably.
    pub fn last_ended_mut(&mut self) -> Option<&mut Tracked<S>> {
        self.last_ended.as_mut()
    }

    /// Admits the `count` timestamps `first`, `first + step`, `first + 2 * step`, ... by their own values, in bounded work whatever
    /// `count` is (arithmetic on the ranges, not a loop over the samples): how many fall in the current window and in the last ended
    /// one is returned for the caller to add to their statistics, and the rest are counted exactly as [`admit`](Self::admit) counts
    /// a single sample, outside or dropped late.
    pub fn admit_range(&mut self, first: u64, step: u64, count: u64) -> RangeAdmission {
        let bounds = |tracked: &Tracked<S>| (tracked.window.start, tracked.window.end);
        let in_current = self
            .current
            .as_ref()
            .map(bounds)
            .map_or((0, 0), |(lo, hi)| count_in(first, step, count, lo, hi));
        let in_last = self
            .last_ended
            .as_ref()
            .map(bounds)
            .map_or((0, 0), |(lo, hi)| count_in(first, step, count, lo, hi));
        let older = self.last_ended.as_ref().map_or(0, |tracked| {
            count_in(first, step, count, 0, Some(tracked.window.start)).0
        });
        let outside = count
            .saturating_sub(in_current.0)
            .saturating_sub(in_last.0)
            .saturating_sub(older);
        if let Some(tracked) = self.current.as_mut() {
            if in_current.0 != 0 {
                tracked.last_admitted_ns = tracked.last_admitted_ns.max(in_current.1);
            }
            tracked.dropped_late = tracked.dropped_late.saturating_add(older);
            tracked.outside = tracked.outside.saturating_add(outside);
        } else {
            self.outside = self.outside.saturating_add(outside);
        }
        if let Some(tracked) = self.last_ended.as_mut()
            && in_last.0 != 0
        {
            tracked.last_admitted_ns = tracked.last_admitted_ns.max(in_last.1);
        }
        self.dropped_late = self.dropped_late.saturating_add(older);
        RangeAdmission {
            current: in_current.0,
            last_ended: in_last.0,
        }
    }

    /// A request is waiting for the owner's next boundary.
    #[must_use]
    pub const fn has_pending(&self) -> bool {
        self.pending.is_some()
    }

    /// The current window.
    #[must_use]
    pub fn current(&self) -> Option<&Tracked<S>> {
        self.current.as_ref()
    }

    /// The last ended window.
    #[must_use]
    pub fn last_ended(&self) -> Option<&Tracked<S>> {
        self.last_ended.as_ref()
    }

    /// The window `id` if the owner still keeps it (the current or the last ended one).
    #[must_use]
    pub fn get(&self, id: u32) -> Option<&Tracked<S>> {
        self.current
            .iter()
            .chain(self.last_ended.iter())
            .find(|tracked| tracked.window.id == id)
    }

    /// The adoption time of window `id`, once adopted.
    #[must_use]
    pub fn adopted(&self, id: u32) -> Option<u64> {
        self.get(id).and_then(|tracked| tracked.adopted_at)
    }

    /// Results counted as dropped late with no window to hold them.
    #[must_use]
    pub fn dropped_late(&self) -> u64 {
        self.dropped_late
    }

    /// Samples counted as outside while no window was current.
    #[must_use]
    pub fn outside_without_window(&self) -> u64 {
        self.outside
    }
}
