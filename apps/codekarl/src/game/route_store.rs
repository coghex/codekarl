//! Every route the game holds, in one store (CK-478 rule 3).
//!
//! A route is one type, [`Journey`] (the legs of a way and where it ends), in two sorts:
//!
//! - **usual** routes (CK-465): from a home to a destination for a kind of travel, and back. What the store holds of them is the result of a
//!   search of each home, kind and direction ([`Routes`], chosen on whole seconds, CK-478 rule 1) and, for each way asked, the route
//!   **trimmed** to the visiting radius of its two places, once, the first time it is asked for. They are kept until the usual routes are
//!   next worked again (a stretch's state changed) and are not saved.
//! - **temporary** routes: from one place to another for a kind of travel, asked for by a caller that keeps the route and later gives it up.
//!   The store adds one when it is asked for and deletes it when it is given up. A working again of the usual routes does not touch them.
//!
//! The store is in memory only; a chosen plan holds its own copy of its legs and never refers into it (rule 6).

use std::collections::BTreeMap;
use std::sync::Arc;

use ck_economy::{Journey, Paces};

use super::travel::Routes;

/// A kind of travel as the searches read it: the party's profile, whether it is a boat alone, and the walking pace on each mode it may use
/// (CK-465 rule 2).
pub(crate) type Kind = (String, bool, Paces);

/// One search of the usual routes: a home place, a kind and the direction (the way back is the reverse search into home).
pub(crate) type UsualKey = (String, Kind, bool);

/// One trimmed usual route: the home, the other place, the kind, the direction and whether its geometry is frozen.
pub(crate) type TrimKey = (String, String, Kind, bool, bool);

/// What asking for a usual route came to, kept so that the same question is not worked twice (CK-478 rule 3, review 2).
#[derive(Clone, Debug)]
pub(crate) enum Trim {
    /// The route, trimmed.
    Route(Journey),
    /// The network does not join the two places for the kind, or the other place is beyond the neighbourhood.
    NoRoute,
    /// The route lies wholly inside the visiting radius of its first place: it has no way to trim (the opening reads it as a way of no
    /// time and an expedition refuses it).
    WithinRadius,
}

/// The handle of a temporary route, given when it is added and given back when it is given up.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Temporary(u64);

/// The routes of a game.
#[derive(Default)]
pub(crate) struct RouteStore {
    usual: BTreeMap<UsualKey, Arc<Routes>>,
    trimmed: BTreeMap<TrimKey, Trim>,
    temporary: BTreeMap<Temporary, Journey>,
    next: u64,
}

impl RouteStore {
    /// The search of a home for a kind and direction, when the store holds it.
    pub(crate) fn usual(&self, key: &UsualKey) -> Option<&Arc<Routes>> {
        self.usual.get(key)
    }

    /// Puts the search of a home for a kind and direction in the store.
    pub(crate) fn put_usual(&mut self, key: UsualKey, routes: Arc<Routes>) {
        self.usual.insert(key, routes);
    }

    /// What came of asking for a way, when it was asked.
    pub(crate) fn trimmed(&self, key: &TrimKey) -> Option<&Trim> {
        self.trimmed.get(key)
    }

    /// Keeps what came of asking for a way.
    pub(crate) fn put_trimmed(&mut self, key: TrimKey, trim: Trim) {
        self.trimmed.insert(key, trim);
    }

    /// Drops every usual route and every trim kept (a stretch's state changed): the temporary routes stay as they were worked out.
    pub(crate) fn drop_usual(&mut self) {
        self.usual.clear();
        self.trimmed.clear();
    }

    /// The searches the store holds, in key order.
    #[cfg(test)]
    pub(crate) fn usual_keys(&self) -> Vec<UsualKey> {
        self.usual.keys().cloned().collect()
    }
}

/// What a caller of temporary routes and a reader of the store's contents use; the game has no such caller yet.
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "Temporary routes have no caller yet (CK-478 rule 3; the military design's); the cases and the harness read the store"
    )
)]
impl RouteStore {
    /// Adds a temporary route and gives its handle.
    pub(crate) fn add_temporary(&mut self, journey: Journey) -> Temporary {
        let handle = Temporary(self.next);
        self.next += 1;
        self.temporary.insert(handle, journey);
        handle
    }

    /// A temporary route, as it was worked out, until it is given up.
    pub(crate) fn temporary(&self, handle: Temporary) -> Option<&Journey> {
        self.temporary.get(&handle)
    }

    /// Gives a temporary route up: the store deletes it. `false` when there was none.
    pub(crate) fn give_up(&mut self, handle: Temporary) -> bool {
        self.temporary.remove(&handle).is_some()
    }

    /// How many searches of the usual routes the store holds.
    pub(crate) fn searches(&self) -> usize {
        self.usual.len()
    }

    /// How many ways have been trimmed (and kept).
    pub(crate) fn trims(&self) -> usize {
        self.trimmed.len()
    }

    /// How many temporary routes the store holds.
    pub(crate) fn temporaries(&self) -> usize {
        self.temporary.len()
    }
}
