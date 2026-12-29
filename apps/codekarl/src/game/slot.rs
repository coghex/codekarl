//! What the simulation owner publishes: an immutable snapshot in a latest-wins slot, and a terminal failure.

use std::sync::{Arc, Mutex, PoisonError};

use ck_sim::{Date, GameTime, Speed};

use super::view::EconomyView;

/// Why the game is paused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PauseReason {
    /// The player paused.
    Player,
    /// A system failed, or the calendar ended.
    Error,
    /// The game was just started or loaded.
    Load,
}

pub(crate) use ck_sim::MapLayers;

/// A layer selected by the player.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MapLayer {
    Rivers,
    Roads,
    Expeditions,
}

/// Per-place temperature in tenths of a degree and optional wind in knots and compass direction.
pub(crate) type HourlyWeather = std::collections::BTreeMap<String, (i64, Option<(i64, String)>)>;

/// What the UI shows of the simulation, at one moment.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SimSnapshot {
    /// The hour that runs next.
    pub(crate) tick: GameTime,
    /// The date of that hour.
    pub(crate) date: Date,
    /// The speed.
    pub(crate) speed: Speed,
    /// `None` while running.
    pub(crate) paused: Option<PauseReason>,
    /// Whether the current game state has changes since its last successful save.
    pub(crate) unsaved: bool,
    /// View layers at this ordered boundary.
    pub(crate) layers: MapLayers,
    pub(crate) log_choices: ck_sim::LogChoices,
    /// The revision of [`economy`](Self::economy): it rises with every new view, a load included, and is `0` while there is
    /// none.
    pub(crate) economy_revision: u64,
    /// The revision of the running history the graph viewer reads: it rises whenever that history changes (a month recorded, a load,
    /// a new game), and is `0` while the game has none.
    pub(crate) history_revision: u64,
    /// The economy view of that revision, immutable and published in this same write as the time fields (design §6).
    pub(crate) economy: Option<Arc<EconomyView>>,
    /// Positions and frozen paths at this hour.
    pub(crate) expeditions: Arc<Vec<super::expedition_map::ExpeditionMap>>,
    pub(crate) pop_trade: Arc<Vec<super::trade_panel::PopTrade>>,
    /// Weather computed from the state at this hour, independent of the economy revision.
    pub(crate) weather: Arc<HourlyWeather>,
    /// Event rows at this revision.
    pub(crate) events: Arc<Vec<super::events::Event>>,
    pub(crate) events_revision: u64,
    /// The world: `0` for the session's first, one more each time the simulation is replaced (a named or guarded load, a quickload). It never
    /// falls and is not saved. Every later snapshot carries the risen number, so the UI sees a load even when the snapshot the load
    /// published was replaced before the UI read it (latest wins), and even when the pause reason has changed again (CK-375 §1).
    pub(crate) world: u64,
}

impl std::fmt::Display for SimSnapshot {
    /// `snapshot <date> speed <level> running`, or `... paused (<reason>)`.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "snapshot {} speed {} ", self.date, self.speed.level())?;
        match self.paused {
            None => f.write_str("running"),
            Some(PauseReason::Player) => f.write_str("paused (player)"),
            Some(PauseReason::Error) => f.write_str("paused (error)"),
            Some(PauseReason::Load) => f.write_str("paused (load)"),
        }
    }
}

impl SimSnapshot {
    /// Whether anything the UI displays differs: the date (to the hour), the speed, the pause or the economy revision.
    pub(crate) fn differs_from(&self, other: &Self) -> bool {
        self.date != other.date
            || self.speed != other.speed
            || self.paused != other.paused
            || self.unsaved != other.unsaved
            || self.layers != other.layers
            || self.log_choices != other.log_choices
            || self.economy_revision != other.economy_revision
            || self.history_revision != other.history_revision
            || (!Arc::ptr_eq(&self.expeditions, &other.expeditions)
                && self.expeditions != other.expeditions)
            || (!Arc::ptr_eq(&self.pop_trade, &other.pop_trade)
                && self.pop_trade != other.pop_trade)
            || self.events_revision != other.events_revision
            || self.world != other.world
    }
}

#[derive(Default)]
struct Published {
    latest: Option<SimSnapshot>,
    failure: Option<String>,
}

/// The slot the owner writes and the main thread reads. Every change wakes the main thread through `wake`.
pub(crate) struct SimSlot {
    published: Mutex<Published>,
    wake: Arc<dyn Fn() + Send + Sync>,
}

impl SimSlot {
    /// An empty slot that wakes the main thread through `wake`.
    pub(crate) fn new(wake: Arc<dyn Fn() + Send + Sync>) -> Arc<Self> {
        Arc::new(Self {
            published: Mutex::new(Published::default()),
            wake,
        })
    }

    fn locked(&self) -> std::sync::MutexGuard<'_, Published> {
        self.published
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// Replaces the snapshot and wakes the main thread.
    pub(crate) fn publish(&self, snapshot: SimSnapshot) {
        self.locked().latest = Some(snapshot);
        (self.wake)();
    }

    /// Records the terminal failure, once, and wakes the main thread. A second call changes nothing.
    pub(crate) fn fail(&self, message: String) {
        {
            let mut published = self.locked();
            if published.failure.is_some() {
                return;
            }
            published.failure = Some(message);
        }
        (self.wake)();
    }

    /// The latest snapshot, if one was published.
    pub(crate) fn latest(&self) -> Option<SimSnapshot> {
        self.locked().latest.clone()
    }

    /// The terminal failure, if the simulation has one. It is never cleared.
    pub(crate) fn failure(&self) -> Option<String> {
        self.locked().failure.clone()
    }
}
