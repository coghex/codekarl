//! Routes chosen on whole-number times (CK-478).
//!
//! The usual route between two places is chosen by a search whose times are whole numbers of seconds: each transition's exact time is
//! rounded **once** to a whole number of seconds (halves up; a transition of no time stays 0) and the search adds whole numbers. The
//! labels are those of [`itinerary_search_indexed`](crate::travel::itinerary_search_indexed) and
//! [`itinerary_search_to_indexed`](crate::travel::itinerary_search_to_indexed) in every other part: the time, then the number of legs, the
//! legs' ordering keys in the order they are travelled, the water steps the way ends with, then the state and transition it ends with
//! (design 11b.3 rule 10), so the choice is the same on every machine and every run. The route chosen is the exact search's except where
//! two ways are within the rounding of each other.
//!
//! A search here goes on **until every goal is final**: the goals are the states a caller needs the route of (the places of a
//! neighbourhood), and a search settles no more than that needs. Without goals it runs to the end.

use std::{
    cmp::Reverse,
    collections::{BTreeMap, BinaryHeap},
};

use num_bigint::BigInt;
use num_rational::BigRational;

use crate::travel::{ItineraryEdge, ItineraryPath};

/// The seconds in an hour.
const SECONDS: u64 = 3600;

/// A time in whole seconds: a `u128`. A graph is **checked** ([`SecondsGraph::fits`]) that the sum of the seconds of all its edges (and of
/// the extra transitions a caller names), which no path can exceed, is within a `u128`; then the sums of a search never saturate and the
/// order of the rounded times is exact. A graph that does not fit (rules and maps that admit delays beyond 10^38 seconds: a ford of the
/// widest width at the highest rate, many times over) is searched with the same rounded edge weights as integers of any size ([`Time`] for
/// `BigInt`), so the same route is chosen by the same order.
pub type Secs = u128;

/// A time a search adds and compares: a [`Secs`] on a graph that fits, an integer of any size on one that does not, so that the same search,
/// with the same rounded edge weights and the same tie order, runs on both (review 5).
pub trait Time: Clone + Ord + std::fmt::Debug {
    /// No time.
    fn zero() -> Self;
    /// The sum of two times (a [`Secs`] saturates: only a graph that does not fit could reach it, and takes the wide integer instead).
    #[must_use]
    fn plus(&self, other: &Self) -> Self;
    /// A transition's hours as whole seconds, rounded once.
    fn of_hours(hours: &BigRational) -> Self;
    /// The time as an integer of any size.
    fn integer(&self) -> BigInt;
}

impl Time for Secs {
    fn zero() -> Self {
        0
    }
    fn plus(&self, other: &Self) -> Self {
        self.saturating_add(*other)
    }
    fn of_hours(hours: &BigRational) -> Self {
        whole_seconds(hours)
    }
    fn integer(&self) -> BigInt {
        BigInt::from(*self)
    }
}

impl Time for BigInt {
    fn zero() -> Self {
        BigInt::from(0)
    }
    fn plus(&self, other: &Self) -> Self {
        self + other
    }
    fn of_hours(hours: &BigRational) -> Self {
        exact_seconds(hours)
    }
    fn integer(&self) -> BigInt {
        self.clone()
    }
}

/// A transition's time in whole seconds: its exact hours times 3600, rounded once, halves up.
///
/// A time too long for a `u128` of seconds is the most a `u128` holds (a graph with such a time does not [fit](SecondsGraph::fits) and is
/// searched on [`exact_seconds`] instead).
///
/// # Panics
/// Panics when the time is negative.
#[must_use]
pub fn whole_seconds(hours: &BigRational) -> Secs {
    Secs::try_from(exact_seconds(hours)).unwrap_or(Secs::MAX)
}

/// A transition's time in whole seconds as an integer of any size, rounded once, halves up.
///
/// # Panics
/// Panics when the time is negative.
#[must_use]
pub fn exact_seconds(hours: &BigRational) -> BigInt {
    assert!(
        hours >= &BigRational::from_integer(0.into()),
        "a negative transition time"
    );
    // floor(h * 3600 + 1/2) = floor((2 * numer * 3600 + denom) / (2 * denom))
    let numer = hours.numer() * BigInt::from(2 * SECONDS) + hours.denom();
    let denom = hours.denom() * BigInt::from(2);
    numer / denom
}

/// The whole seconds of every edge of a graph, in the edges' order.
#[must_use]
pub fn edge_seconds<T: Time>(edges: &[ItineraryEdge]) -> Vec<T> {
    edges.iter().map(|edge| T::of_hours(&edge.hours)).collect()
}

/// A state a search has to settle before it may stop.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Goal<T = Secs> {
    /// The state.
    pub state: u64,
    /// A second way to the state that a caller reads besides the state's own label (the terminal landing of a boat alone: the state
    /// the landing starts from and the landing's seconds). The goal is final when its own state is settled, or when every label still
    /// to settle is longer than that second way, so that nothing can come before it.
    pub via: Option<(u64, T)>,
}

impl<T> Goal<T> {
    /// A goal that is the label of `state` alone.
    #[must_use]
    pub fn at(state: u64) -> Self {
        Self { state, via: None }
    }
}

/// The edges of a graph with their states numbered compactly, for the searches of whole seconds: the states an edge leaves or enters
/// are numbered from 0 in the order of their ids, whatever the ids are (they may be sparse, the numbers of map cells, or any `u64`), so a
/// search's tables are as long as the states the graph has and never as long as its greatest id.
pub struct SecondsGraph<T = Secs> {
    /// The state ids, in order: the id of each compact number.
    ids: Vec<u64>,
    /// The compact number of each state id.
    slots: BTreeMap<u64, usize>,
    /// The edges that leave and that enter each state, by compact number (positions in the edges).
    leaving: Vec<Vec<usize>>,
    entering: Vec<Vec<usize>>,
    /// Each edge's start and end, by compact number.
    from: Vec<usize>,
    to: Vec<usize>,
    /// Each edge's whole seconds ([`edge_seconds`]).
    seconds: Vec<T>,
    /// The sum of every edge's seconds and of the extra transitions named to [`Self::reserve`], as an integer of any size: no path of the
    /// graph takes longer.
    total: BigInt,
}

impl<T: Time> SecondsGraph<T> {
    /// The graph of `edges`, whose times are rounded once to whole seconds.
    ///
    /// # Panics
    /// Panics on a negative transition time.
    #[must_use]
    pub fn build(edges: &[ItineraryEdge]) -> Self {
        let mut ids: Vec<u64> = edges.iter().flat_map(|edge| [edge.from, edge.to]).collect();
        ids.sort_unstable();
        ids.dedup();
        let slots: BTreeMap<u64, usize> = ids
            .iter()
            .enumerate()
            .map(|(slot, id)| (*id, slot))
            .collect();
        let mut leaving = vec![Vec::new(); ids.len()];
        let mut entering = vec![Vec::new(); ids.len()];
        let (mut from, mut to) = (
            Vec::with_capacity(edges.len()),
            Vec::with_capacity(edges.len()),
        );
        for (position, edge) in edges.iter().enumerate() {
            let (start, end) = (slots[&edge.from], slots[&edge.to]);
            leaving[start].push(position);
            entering[end].push(position);
            from.push(start);
            to.push(end);
        }
        Self {
            ids,
            slots,
            leaving,
            entering,
            from,
            to,
            seconds: edge_seconds::<T>(edges),
            total: edges
                .iter()
                .map(|edge| exact_seconds(&edge.hours))
                .fold(BigInt::from(0), |sum, seconds| sum + seconds),
        }
    }

    /// Names the extra transitions a caller adds to a path (the terminal landings of a boat alone), so that [`Self::fits`] counts their
    /// times too.
    pub fn reserve<'a>(&mut self, extra: impl IntoIterator<Item = &'a BigRational>) {
        for hours in extra {
            self.total += exact_seconds(hours);
        }
    }

    /// Whether every path of the graph, with the extra transitions named, takes whole seconds that a [`Secs`] holds: the sum of every
    /// edge's time is within it, so no search's sum can saturate and the rounded order is exact. When not, the same search runs on a
    /// [`SecondsGraph`] of `BigInt` weights.
    #[must_use]
    pub fn fits(&self) -> bool {
        self.total <= BigInt::from(Secs::MAX)
    }

    /// How many states the edges have.
    #[must_use]
    pub fn states(&self) -> usize {
        self.ids.len()
    }

    /// The compact number of a state id, when an edge has it.
    fn slot(&self, state: u64) -> Option<usize> {
        self.slots.get(&state).copied()
    }
}

impl SecondsGraph<Secs> {
    /// The graph of `edges` on [`Secs`], whose times are rounded once to whole seconds ([`Self::fits`] says whether that is exact).
    ///
    /// # Panics
    /// Panics on a negative transition time.
    #[must_use]
    pub fn new(edges: &[ItineraryEdge]) -> Self {
        Self::build(edges)
    }
}

/// The states of one search: those of the graph, and any a caller names that no edge has (a start or a goal with no transition), which
/// take the numbers after them.
struct Numbering<'a, T> {
    graph: &'a SecondsGraph<T>,
    extra: Vec<u64>,
}

impl<'a, T: Time> Numbering<'a, T> {
    fn new(graph: &'a SecondsGraph<T>, named: impl IntoIterator<Item = u64>) -> Self {
        let mut extra: Vec<u64> = named
            .into_iter()
            .filter(|state| graph.slot(*state).is_none())
            .collect();
        extra.sort_unstable();
        extra.dedup();
        Self { graph, extra }
    }

    fn size(&self) -> usize {
        self.graph.states() + self.extra.len()
    }

    fn slot(&self, state: u64) -> Option<usize> {
        self.graph.slot(state).or_else(|| {
            self.extra
                .binary_search(&state)
                .ok()
                .map(|at| self.graph.states() + at)
        })
    }

    fn id(&self, slot: usize) -> u64 {
        if slot < self.graph.states() {
            self.graph.ids[slot]
        } else {
            self.extra[slot - self.graph.states()]
        }
    }
}

/// A forward label: the time in seconds, the number of legs, the legs, the water steps the way ends with, the state before (by id) and
/// the transition taken.
type Label<T> = (T, usize, Vec<u64>, usize, u64, u64);

/// A settled state of a forward search: its seconds, its legs, the water steps it ends with, the state before and the transition taken.
type Settled<T> = (T, Vec<u64>, usize, u64, u64);

/// The results of a forward search over whole seconds.
pub struct SecondsSearch<'a, T = Secs> {
    start: u64,
    numbering: Numbering<'a, T>,
    best: Vec<Option<Settled<T>>>,
    settled: usize,
    stopped: bool,
}

impl<T: Time> SecondsSearch<'_, T> {
    fn found(&self, state: u64) -> Option<&Settled<T>> {
        self.best.get(self.numbering.slot(state)?)?.as_ref()
    }

    /// The itinerary to a settled state, its time as the hours its whole seconds make.
    #[must_use]
    pub fn path(&self, end: u64) -> Option<ItineraryPath> {
        let (seconds, legs, ..) = self.found(end)?.clone();
        let mut node = end;
        let mut edges = Vec::new();
        while node != self.start {
            let (_, _, _, previous, edge) = self.found(node)?;
            edges.push(*edge);
            node = *previous;
        }
        edges.reverse();
        Some(ItineraryPath {
            hours: BigRational::new(seconds.integer(), SECONDS.into()),
            legs,
            edges,
        })
    }

    /// The seconds of a settled state.
    #[must_use]
    pub fn seconds(&self, end: u64) -> Option<T> {
        self.found(end).map(|settled| settled.0.clone())
    }

    /// Whether the search stopped before the end of what it could reach.
    #[must_use]
    pub fn stopped(&self) -> bool {
        self.stopped
    }

    /// The number of states the search settled.
    #[must_use]
    pub fn settled(&self) -> usize {
        self.settled
    }
}

/// What a search has to settle before it may stop: the goals with no second way to wait for, counted, and the goals with one, each
/// final when its state is settled or nothing still to settle is shorter than the second way.
struct Wanted<T> {
    open: Vec<bool>,
    left: usize,
    waits: Vec<(usize, usize, T)>,
}

impl<T: Time> Wanted<T> {
    fn new(goals: &[Goal<T>], numbering: &Numbering<'_, T>) -> Self {
        let mut open = vec![false; numbering.size()];
        let mut left = 0;
        let mut waits = Vec::new();
        for goal in goals {
            let Some(state) = numbering.slot(goal.state) else {
                continue;
            };
            match &goal.via {
                None => {
                    if !open[state] {
                        open[state] = true;
                        left += 1;
                    }
                }
                Some((water, extra)) => {
                    if let Some(water) = numbering.slot(*water) {
                        waits.push((state, water, extra.clone()));
                    }
                }
            }
        }
        Self { open, left, waits }
    }

    /// A state settled.
    fn settled(&mut self, state: usize) {
        if self.open[state] {
            self.open[state] = false;
            self.left -= 1;
        }
    }

    /// Whether every goal is final, the label that is next having `next` seconds. `seconds` reads a settled state's seconds.
    fn done(&mut self, next: &T, seconds: impl Fn(usize) -> Option<T>) -> bool {
        if self.left > 0 {
            return false;
        }
        // Nothing still to settle is shorter than the second way, and a tie would be settled first: final.
        self.waits.retain(|(state, water, extra)| {
            seconds(*state).is_none()
                && seconds(*water).is_none_or(|reached| *next <= reached.plus(extra))
        });
        self.waits.is_empty()
    }
}

/// The quickest itinerary from `start` to every state it needs, over whole seconds: the search of
/// [`itinerary_search_indexed`](crate::travel::itinerary_search_indexed) with whole-number times, stopped when every goal is final.
/// `edges` are the edges `graph` was made of. With no goals the search runs to the end.
///
/// # Panics
/// Panics when `edges` are not the edges of `graph`.
#[must_use]
pub fn itinerary_search_seconds<'a, T: Time>(
    start: u64,
    edges: &[ItineraryEdge],
    graph: &'a SecondsGraph<T>,
    goals: &[Goal<T>],
) -> SecondsSearch<'a, T> {
    assert_eq!(graph.seconds.len(), edges.len());
    let numbering = Numbering::new(
        graph,
        goals
            .iter()
            .flat_map(|goal| {
                [
                    goal.state,
                    goal.via.as_ref().map_or(goal.state, |(water, _)| *water),
                ]
            })
            .chain([start]),
    );
    let size = numbering.size();
    let origin = numbering.slot(start).expect("the start is numbered");
    let initial: Label<T> = (T::zero(), 0, Vec::new(), 0, start, 0);
    let mut pending: Vec<Option<Label<T>>> = vec![None; size];
    pending[origin] = Some(initial.clone());
    let mut queue = BinaryHeap::from([Reverse((initial, origin))]);
    let mut best: Vec<Option<Settled<T>>> = vec![None; size];
    let mut wanted = Wanted::new(goals, &numbering);
    let (mut settled, mut stopped) = (0, false);
    while let Some(Reverse((key, node))) = queue.pop() {
        if best[node].is_some() || pending[node].as_ref() != Some(&key) {
            continue;
        }
        if !goals.is_empty()
            && wanted.done(&key.0, |state| {
                best.get(state)?.as_ref().map(|found| found.0.clone())
            })
        {
            stopped = true;
            break;
        }
        pending[node] = None;
        let (time, _, legs, water_steps, previous, edge_id) = key;
        if let Some(leaving) = graph.leaving.get(node) {
            for &position in leaving {
                let edge = &edges[position];
                let to = graph.to[position];
                if best[to].is_some() {
                    continue;
                }
                let reached = time.plus(&graph.seconds[position]);
                if pending[to].as_ref().is_some_and(|old| reached > old.0) {
                    continue;
                }
                let mut next_legs = Vec::with_capacity(legs.len() + edge.leg_ids.len());
                next_legs.extend_from_slice(&legs);
                next_legs.extend_from_slice(&edge.leg_ids);
                let next_steps = if edge.water_step { water_steps + 1 } else { 0 };
                let candidate: Label<T> = (
                    reached,
                    next_legs.len(),
                    next_legs,
                    next_steps,
                    numbering.id(node),
                    edge.id,
                );
                if pending[to].as_ref().is_none_or(|old| candidate < *old) {
                    pending[to] = Some(candidate.clone());
                    queue.push(Reverse((candidate, to)));
                }
            }
        }
        best[node] = Some((time, legs, water_steps, previous, edge_id));
        wanted.settled(node);
        settled += 1;
    }
    SecondsSearch {
        start,
        numbering,
        best,
        settled,
        stopped,
    }
}

/// A reverse label: the forward comparison's key, whether every transition of the path is a water step (the count it ends with then
/// grows when one is put in front), and the state (by id) and transition that follow the state it labels.
type ReverseLabel<T> = ((T, usize, Vec<u64>, usize, u64, u64), bool, u64, u64);

/// A settled state of a reverse search: its seconds, its legs, the state after it and the transition taken.
type SettledTo<T> = (T, Vec<u64>, u64, u64);

/// The results of a reverse search over whole seconds.
pub struct SecondsSearchTo<'a, T = Secs> {
    target: u64,
    numbering: Numbering<'a, T>,
    best: Vec<Option<SettledTo<T>>>,
    settled: usize,
    stopped: bool,
}

impl<T: Time> SecondsSearchTo<'_, T> {
    fn found(&self, state: u64) -> Option<&SettledTo<T>> {
        self.best.get(self.numbering.slot(state)?)?.as_ref()
    }

    /// The itinerary from a settled state to the target, in the order it is travelled.
    #[must_use]
    pub fn path(&self, start: u64) -> Option<ItineraryPath> {
        let (seconds, legs, ..) = self.found(start)?.clone();
        let mut node = start;
        let mut edges = Vec::new();
        while node != self.target {
            let (_, _, next, edge) = self.found(node)?;
            edges.push(*edge);
            node = *next;
        }
        Some(ItineraryPath {
            hours: BigRational::new(seconds.integer(), SECONDS.into()),
            legs,
            edges,
        })
    }

    /// The seconds of a settled state into the target.
    #[must_use]
    pub fn seconds(&self, start: u64) -> Option<T> {
        self.found(start).map(|settled| settled.0.clone())
    }

    /// Whether the search stopped before the end of what it could reach.
    #[must_use]
    pub fn stopped(&self) -> bool {
        self.stopped
    }

    /// The number of states the search settled.
    #[must_use]
    pub fn settled(&self) -> usize {
        self.settled
    }
}

/// The quickest itinerary into `target` from every state it needs, over whole seconds, in one pass over the edges turned round, in
/// travel order: [`itinerary_search_to_indexed`](crate::travel::itinerary_search_to_indexed) with whole-number times (and so its fixed
/// tie rule), stopped when every goal state is settled. `extra` are the edges a caller adds to a graph it shares, with their whole
/// `extra_seconds`. With no goals the search runs to the end.
///
/// # Panics
/// Panics when `edges` are not the edges of `graph`, or `extra_seconds` is not as long as `extra`.
#[must_use]
#[expect(
    clippy::too_many_lines,
    reason = "One search: the numbering, the added edges, the pass over the labels and the results, in order, like its forward twin."
)]
pub fn itinerary_search_to_seconds<'a, T: Time>(
    target: u64,
    edges: &[ItineraryEdge],
    graph: &'a SecondsGraph<T>,
    extra: &[ItineraryEdge],
    extra_seconds: &[T],
    goals: &[u64],
) -> SecondsSearchTo<'a, T> {
    assert_eq!(graph.seconds.len(), edges.len());
    assert_eq!(extra_seconds.len(), extra.len());
    let numbering = Numbering::new(
        graph,
        goals
            .iter()
            .copied()
            .chain(extra.iter().flat_map(|edge| [edge.from, edge.to]))
            .chain([target]),
    );
    let size = numbering.size();
    let origin = numbering.slot(target).expect("the target is numbered");
    let mut added: BTreeMap<usize, Vec<(&ItineraryEdge, usize, T)>> = BTreeMap::new();
    for (edge, edge_seconds) in extra.iter().zip(extra_seconds) {
        if let (Some(from), Some(to)) = (numbering.slot(edge.from), numbering.slot(edge.to)) {
            added
                .entry(to)
                .or_default()
                .push((edge, from, edge_seconds.clone()));
        }
    }
    let initial: ReverseLabel<T> = ((T::zero(), 0, Vec::new(), 0, target, 0), true, target, 0);
    let mut pending: Vec<Option<ReverseLabel<T>>> = vec![None; size];
    pending[origin] = Some(initial.clone());
    let mut queue = BinaryHeap::from([Reverse((initial, origin))]);
    let mut best: Vec<Option<SettledTo<T>>> = vec![None; size];
    let goal_list: Vec<Goal<T>> = goals.iter().map(|state| Goal::at(*state)).collect();
    let mut wanted = Wanted::new(&goal_list, &numbering);
    let (mut settled, mut stopped) = (0, false);
    while let Some(Reverse((label, node))) = queue.pop() {
        if best[node].is_some() || pending[node].as_ref() != Some(&label) {
            continue;
        }
        if !goals.is_empty()
            && wanted.done(&label.0.0, |state| {
                best.get(state)?.as_ref().map(|found| found.0.clone())
            })
        {
            stopped = true;
            break;
        }
        pending[node] = None;
        let ((time, _, legs, trailing, last_from, last_edge), all_water, next, edge_id) = label;
        let shared = graph
            .entering
            .get(node)
            .into_iter()
            .flatten()
            .map(|&position| {
                (
                    &edges[position],
                    graph.from[position],
                    graph.seconds[position].clone(),
                )
            });
        let more = added
            .get(&node)
            .into_iter()
            .flatten()
            .map(|(edge, from, edge_seconds)| (*edge, *from, edge_seconds.clone()));
        for (edge, from, edge_seconds) in shared.chain(more) {
            if best[from].is_some() {
                continue;
            }
            let reached = time.plus(&edge_seconds);
            if pending[from].as_ref().is_some_and(|old| reached > old.0.0) {
                continue;
            }
            let mut front = Vec::with_capacity(legs.len() + edge.leg_ids.len());
            front.extend_from_slice(&edge.leg_ids);
            front.extend_from_slice(&legs);
            let into_target = node == origin;
            let candidate: ReverseLabel<T> = (
                (
                    reached,
                    front.len(),
                    front,
                    if all_water && edge.water_step {
                        trailing + 1
                    } else {
                        trailing
                    },
                    if into_target { edge.from } else { last_from },
                    if into_target { edge.id } else { last_edge },
                ),
                all_water && edge.water_step,
                numbering.id(node),
                edge.id,
            );
            if pending[from].as_ref().is_none_or(|old| candidate < *old) {
                pending[from] = Some(candidate.clone());
                queue.push(Reverse((candidate, from)));
            }
        }
        best[node] = Some((time, legs, next, edge_id));
        wanted.settled(node);
        settled += 1;
    }
    SecondsSearchTo {
        target,
        numbering,
        best,
        settled,
        stopped,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::travel::{
        EdgeIndex, itinerary_search, itinerary_search_indexed, itinerary_search_to,
    };

    fn edge(
        from: u64,
        to: u64,
        id: u64,
        hours: (i64, i64),
        legs: &[u64],
        water: bool,
    ) -> ItineraryEdge {
        ItineraryEdge {
            from,
            to,
            id,
            hours: BigRational::new(hours.0.into(), hours.1.into()),
            leg_ids: legs.to_vec(),
            water_step: water,
        }
    }

    #[test]
    fn a_time_is_rounded_once_to_whole_seconds_halves_up() {
        let seconds =
            |numer: i64, denom: i64| whole_seconds(&BigRational::new(numer.into(), denom.into()));
        assert_eq!(seconds(0, 1), 0);
        // One second is 1/3600 of an hour: half a second is 1/7200, which rounds up; a little less rounds down.
        assert_eq!(seconds(1, 7200), 1);
        assert_eq!(seconds(1, 7201), 0);
        assert_eq!(seconds(3, 7200), 2, "one and a half rounds up to two");
        assert_eq!(seconds(5, 2), 9000);
        assert_eq!(seconds(1, 3), 1200);
    }

    /// A small graph with two ways from 0 to 3, one of two hops, one of one.
    fn graph() -> Vec<ItineraryEdge> {
        vec![
            edge(0, 1, 0, (1, 1), &[10], false),
            edge(1, 3, 1, (1, 1), &[11], false),
            edge(0, 2, 2, (3, 2), &[20], false),
            edge(2, 3, 3, (1, 2), &[21], false),
            edge(0, 3, 4, (5, 2), &[30], false),
        ]
    }

    #[test]
    fn a_search_gives_the_exact_searchs_itinerary_when_times_are_whole() {
        let edges = graph();
        let graph = SecondsGraph::new(&edges);
        let ours = itinerary_search_seconds(0, &edges, &graph, &[]);
        let exact = itinerary_search(0, &edges);
        for state in 0..4 {
            let (a, b) = (ours.path(state), exact.path(state));
            assert_eq!(
                a.as_ref().map(|path| (&path.legs, &path.edges)),
                b.as_ref().map(|path| (&path.legs, &path.edges)),
                "state {state}"
            );
        }
        // 0 -> 1 -> 3 takes 2 hours and 0 -> 2 -> 3 takes 2 hours, 0 -> 3 takes 2.5: a tie at 7200 s, broken by the fewer legs and then the
        // legs in the order they are travelled: [10, 11] before [20, 21].
        assert_eq!(ours.seconds(3), Some(7200));
        assert_eq!(ours.path(3).unwrap().legs, vec![10, 11]);
    }

    #[test]
    fn a_tie_is_broken_by_the_existing_order_in_both_directions() {
        let edges = graph();
        let graph = SecondsGraph::new(&edges);
        let forward = itinerary_search_seconds(0, &edges, &graph, &[]);
        let reverse = itinerary_search_to_seconds(3, &edges, &graph, &[], &[], &[]);
        let exact = itinerary_search_to(3, &edges);
        assert_eq!(forward.path(3).unwrap().legs, vec![10, 11]);
        assert_eq!(reverse.path(0).unwrap().legs, vec![10, 11]);
        assert_eq!(reverse.path(0).unwrap().edges, exact.path(0).unwrap().edges);
    }

    #[test]
    fn two_ways_within_the_rounding_of_each_other_are_one_time_and_the_order_chooses() {
        // 1/7201 of an hour apart is under half a second: both round to the same whole seconds, so the order decides, and the exact search
        // would have chosen the other way.
        let edges = vec![
            edge(0, 1, 0, (1, 1), &[40], false),
            edge(0, 1, 1, (7202, 7201), &[10], false),
        ];
        let graph = SecondsGraph::new(&edges);
        let seconds = edge_seconds::<Secs>(&edges);
        assert_eq!(seconds, vec![3600, 3600]);
        let ours = itinerary_search_seconds(0, &edges, &graph, &[]);
        assert_eq!(ours.path(1).unwrap().legs, vec![10]);
        assert_eq!(itinerary_search(0, &edges).path(1).unwrap().legs, vec![40]);
    }

    #[test]
    fn a_search_stops_when_every_goal_is_final_and_settles_no_more_than_that() {
        // A line 0 - 1 - 2 - ... - 9, an hour each: the goals 2 and 3 are final after those two settle.
        let edges: Vec<ItineraryEdge> = (0..9)
            .map(|state| edge(state, state + 1, state, (1, 1), &[state], false))
            .collect();
        let graph = SecondsGraph::new(&edges);
        let all = itinerary_search_seconds(0, &edges, &graph, &[]);
        let some = itinerary_search_seconds(0, &edges, &graph, &[Goal::at(2), Goal::at(3)]);
        assert_eq!(all.settled(), 10);
        assert!(!all.stopped());
        assert!(some.stopped(), "it stopped before the end");
        assert!(some.settled() < all.settled(), "a far part was not worked");
        for goal in [2, 3] {
            assert_eq!(some.path(goal).unwrap().legs, all.path(goal).unwrap().legs);
            assert_eq!(some.seconds(goal), all.seconds(goal));
        }
        assert!(some.path(8).is_none());
        let reverse = itinerary_search_to_seconds(9, &edges, &graph, &[], &[], &[7, 6]);
        let reverse_all = itinerary_search_to_seconds(9, &edges, &graph, &[], &[], &[]);
        assert!(reverse.stopped() && reverse.settled() < reverse_all.settled());
        assert_eq!(
            reverse.path(7).unwrap().legs,
            reverse_all.path(7).unwrap().legs
        );
    }

    #[test]
    fn a_goal_with_a_second_way_waits_for_nothing_shorter_than_it() {
        // State 5 is reached by a long own way (10 hours) and by a landing from state 1 (1 hour + a half hour transfer): the landing's
        // seconds are 5400, and the goal is final only once the next label is over them.
        let edges = vec![
            edge(0, 1, 0, (1, 1), &[1], false),
            edge(0, 2, 1, (2, 1), &[2], false),
            edge(2, 3, 2, (3, 1), &[3], false),
            edge(3, 5, 3, (5, 1), &[4], false),
        ];
        let graph = SecondsGraph::new(&edges);
        let goal = Goal {
            state: 5,
            via: Some((1, 1800)),
        };
        let search = itinerary_search_seconds(0, &edges, &graph, &[goal]);
        assert!(
            search.stopped(),
            "it stopped when nothing shorter than the landing was left"
        );
        assert_eq!(search.seconds(1), Some(3600));
        assert!(
            search.seconds(5).is_none(),
            "its own, longer way was never settled"
        );
    }

    #[test]
    fn states_numbered_sparsely_cost_nothing_and_the_exact_search_still_runs_on_them() {
        // One edge from state 0 to the greatest u64: the tables of a search are as long as the states there are (two), not as the greatest
        // id, and the accepted exact search takes the same edges.
        let edges = vec![edge(0, u64::MAX, 7, (3, 2), &[5], false)];
        let graph = SecondsGraph::new(&edges);
        assert_eq!(graph.states(), 2);
        let ours = itinerary_search_seconds(0, &edges, &graph, &[Goal::at(u64::MAX)]);
        assert_eq!(ours.seconds(u64::MAX), Some(5400));
        assert_eq!(ours.path(u64::MAX).unwrap().edges, vec![7]);
        let reverse = itinerary_search_to_seconds(u64::MAX, &edges, &graph, &[], &[], &[0]);
        assert_eq!(reverse.path(0).unwrap().edges, vec![7]);
        let index = EdgeIndex::new(&edges);
        let exact = itinerary_search_indexed(0, &edges, &index, None);
        assert_eq!(exact.path(u64::MAX).unwrap().edges, vec![7]);
        // A start or a goal no edge has is numbered after the others and found, not an error.
        let alone = itinerary_search_seconds(99, &edges, &graph, &[Goal::at(99)]);
        assert_eq!(alone.seconds(99), Some(0));
        assert!(alone.path(u64::MAX).is_none());
    }

    /// Reviews 2 and 3: the order of the rounded times is the order the routes have beyond a `u64` of seconds. A delay the rules admit that
    /// is over a `u64` of seconds (a tide of six thousand million thousand-hours) is its own number of seconds; two alternatives that differ
    /// by an hour of it are not tied and the shorter is chosen (a tie would have let the leg keys choose the longer); two stretches each within
    /// a `u64` whose sum is over it are not taken for short ones or tied with a longer pair; and only a time beyond a `u128` saturates, with no
    /// panic. The accepted exact search takes the same routes in every case.
    #[test]
    fn the_order_of_the_rounded_times_holds_beyond_a_u64_of_seconds() {
        let huge = BigRational::from_integer(BigInt::from(6_000_000_000_000_000_i64) * 1000);
        assert_eq!(whole_seconds(&huge), 21_600_000_000_000_000_000_000);
        let beyond = BigRational::from_integer(BigInt::from(10).pow(40));
        assert_eq!(
            whole_seconds(&beyond),
            Secs::MAX,
            "only a u128 is saturated"
        );
        // Two single-leg alternatives, each over a u64 of seconds, an hour apart: the shorter has the later leg key and still wins.
        let alternatives = vec![
            edge(0, 1, 0, (6_000_000_000_000_001, 1), &[1], false),
            edge(0, 1, 1, (6_000_000_000_000_000, 1), &[2], false),
        ];
        let graph = SecondsGraph::new(&alternatives);
        let found = itinerary_search_seconds(0, &alternatives, &graph, &[Goal::at(1)]);
        assert_eq!(found.path(1).unwrap().edges, vec![1], "forward");
        assert_eq!(found.seconds(1), Some(6_000_000_000_000_000 * 3600));
        let reverse = itinerary_search_to_seconds(1, &alternatives, &graph, &[], &[], &[0]);
        assert_eq!(reverse.path(0).unwrap().edges, vec![1], "reverse");
        let index = EdgeIndex::new(&alternatives);
        let exact = itinerary_search_indexed(0, &alternatives, &index, None);
        assert_eq!(exact.path(1).unwrap().edges, vec![1], "the exact search");
        // Two pairs of stretches, each stretch within a u64 of seconds (3 x 10^15 hours is 1.08 x 10^19 seconds) and each pair's sum over
        // it: the pair that is an hour shorter wins though its leg keys are the later ones.
        let stretch = 3_000_000_000_000_000_i64;
        let pairs = vec![
            edge(0, 1, 0, (stretch, 1), &[5], false),
            edge(1, 3, 1, (stretch, 1), &[6], false),
            edge(0, 2, 2, (stretch + 1, 1), &[1], false),
            edge(2, 3, 3, (stretch + 1, 1), &[2], false),
        ];
        let seconds_each = u128::try_from(stretch).unwrap() * 3600;
        assert!(
            seconds_each < u128::from(u64::MAX) && 2 * seconds_each > u128::from(u64::MAX),
            "each stretch fits a u64 of seconds and a pair's sum does not"
        );
        let graph = SecondsGraph::new(&pairs);
        let found = itinerary_search_seconds(0, &pairs, &graph, &[Goal::at(3)]);
        assert_eq!(found.path(3).unwrap().edges, vec![0, 1], "forward");
        assert_eq!(
            found.seconds(3),
            Some(2 * u128::try_from(stretch).unwrap() * 3600)
        );
        let reverse = itinerary_search_to_seconds(3, &pairs, &graph, &[], &[], &[0]);
        assert_eq!(reverse.path(0).unwrap().edges, vec![0, 1], "reverse");
        let index = EdgeIndex::new(&pairs);
        let exact = itinerary_search_indexed(0, &pairs, &index, None);
        assert_eq!(exact.path(3).unwrap().edges, vec![0, 1], "the exact search");
    }

    /// The hours of a land leg of no length with `fords` fords of the widest width at the highest rate the rules parse
    /// (`ford_per_metre_thousandths` and a width in tenths of a metre, both `i64::MAX`), as `land_leg_hours` adds them.
    fn widest_fords(fords: i64) -> BigRational {
        let widest = BigInt::from(i64::MAX);
        BigRational::new(
            BigInt::from(fords) * (&widest * &widest / BigInt::from(10)),
            BigInt::from(1000),
        )
    }

    /// Review 4: a ford's width times the rate is a delay of its own, and twelve of the widest at the highest rate are over a `u128` of
    /// seconds (3.7 x 10^38). A graph with such an edge does not fit: it says so, and the searches of the game take the exact search, which
    /// orders by exact hours. Two parallel edges of twelve and thirteen such fords tie in any capped time and the leg keys would choose the
    /// longer; the accepted exact search takes the twelve.
    #[test]
    fn a_graph_whose_seconds_do_not_fit_a_u128_says_so_and_the_exact_order_is_the_accepted_one() {
        let (thirteen, twelve) = (widest_fords(13), widest_fords(12));
        assert!(
            exact_seconds(&twelve) > BigInt::from(Secs::MAX),
            "twelve fords alone are over a u128"
        );
        let parallel = vec![
            ItineraryEdge {
                from: 0,
                to: 1,
                id: 0,
                hours: thirteen,
                leg_ids: vec![1],
                water_step: false,
            },
            ItineraryEdge {
                from: 0,
                to: 1,
                id: 1,
                hours: twelve,
                leg_ids: vec![2],
                water_step: false,
            },
        ];
        let graph = SecondsGraph::new(&parallel);
        assert!(!graph.fits(), "the graph does not fit");
        let index = EdgeIndex::new(&parallel);
        let exact = itinerary_search_indexed(0, &parallel, &index, None);
        assert_eq!(
            exact.path(1).unwrap().edges,
            vec![1],
            "the exact search takes the twelve fords"
        );
        // Many edges each within a u128 whose sum is over it do not fit either; extras named to the graph count.
        let each = BigRational::from_integer(BigInt::from(Secs::MAX / 3) / BigInt::from(3600));
        let chain: Vec<ItineraryEdge> = (0..4)
            .map(|at| edge(at, at + 1, at, (0, 1), &[at], false))
            .map(|mut edge| {
                edge.hours = each.clone();
                edge
            })
            .collect();
        assert!(
            !SecondsGraph::new(&chain).fits(),
            "four edges of a third of a u128 sum over it"
        );
        let mut small = SecondsGraph::new(&chain[..2]);
        assert!(small.fits());
        small.reserve([&each, &each]);
        assert!(!small.fits(), "the extra transitions named count");
    }

    /// Review 4, with the rules' own weights: the rate the rules parse (a TOML integer, at most `i64::MAX`) and a ford width as wide, put through
    /// `land_leg_hours` for twelve and thirteen fords, are over a `u128` of seconds each and the graph of the two parallel edges does not fit.
    #[test]
    fn the_land_leg_hours_of_the_widest_fords_at_the_highest_rate_do_not_fit() {
        use crate::travel::{LandMeasure, TravelRules, land_leg_hours};
        let rules = TravelRules {
            screen_margin_hours: 0,
            climb_thousandths: 20,
            ground: BTreeMap::new(),
            wade_thousandths: 0,
            ford_thousandths: 0,
            ford_per_metre_thousandths: u64::try_from(i64::MAX).unwrap(),
            transfer_thousandths: 0,
            tide: crate::tide::TideRules {
                twice_daily_gain_thousandths: 0,
                open_thousandths: 0,
                components: Vec::new(),
            },
            cosine: None,
            profiles: BTreeMap::new(),
        };
        let measure = LandMeasure::from_steps(&[], 20);
        let hours = |fords: usize| {
            land_leg_hours(
                &measure,
                0,
                &BigRational::from_integer(1000.into()),
                1000,
                0,
                &vec![u64::try_from(i64::MAX).unwrap(); fords],
                &rules,
            )
        };
        let parallel = vec![
            edge_of(0, 1, 0, hours(13), 1),
            edge_of(0, 1, 1, hours(12), 2),
        ];
        assert!(
            exact_seconds(&parallel[1].hours) > BigInt::from(Secs::MAX),
            "twelve fords are over a u128 of seconds"
        );
        assert!(!SecondsGraph::new(&parallel).fits());
        let index = EdgeIndex::new(&parallel);
        assert_eq!(
            itinerary_search_indexed(0, &parallel, &index, None)
                .path(1)
                .unwrap()
                .edges,
            vec![1]
        );
    }

    fn edge_of(from: u64, to: u64, id: u64, hours: BigRational, leg: u64) -> ItineraryEdge {
        ItineraryEdge {
            from,
            to,
            id,
            hours,
            leg_ids: vec![leg],
            water_step: false,
        }
    }

    /// Review 5: the wide search (integers of any size) takes the same route as the `u128` search, with the same rounded edge weights, tie
    /// order and seconds, wherever both hold; it also holds the graph the `u128` cannot.
    #[test]
    fn the_wide_search_takes_the_same_route_and_seconds_as_the_u128_search_where_both_hold() {
        let stretch = 3_000_000_000_000_000_i64;
        let graphs: Vec<Vec<ItineraryEdge>> = vec![
            vec![
                edge(0, 1, 0, (6_000_000_000_000_001, 1), &[1], false),
                edge(0, 1, 1, (6_000_000_000_000_000, 1), &[2], false),
            ],
            vec![
                edge(0, 1, 0, (stretch, 1), &[5], false),
                edge(1, 3, 1, (stretch, 1), &[6], false),
                edge(0, 2, 2, (stretch + 1, 1), &[1], false),
                edge(2, 3, 3, (stretch + 1, 1), &[2], false),
            ],
            vec![
                edge(0, 1, 0, (7, 2), &[1], true),
                edge(1, 2, 1, (1, 3), &[2], true),
                edge(0, 2, 2, (23, 6), &[3], false),
                edge(2, 3, 3, (5, 7), &[4], false),
            ],
        ];
        for edges in &graphs {
            let narrow = SecondsGraph::new(edges);
            let wide = SecondsGraph::<BigInt>::build(edges);
            let last = edges.iter().map(|edge| edge.to).max().unwrap();
            let (a, b) = (
                itinerary_search_seconds(0, edges, &narrow, &[Goal::at(last)]),
                itinerary_search_seconds(0, edges, &wide, &[Goal::at(last)]),
            );
            let (pa, pb) = (a.path(last).unwrap(), b.path(last).unwrap());
            assert_eq!((pa.edges, pa.legs, pa.hours), (pb.edges, pb.legs, pb.hours));
            assert_eq!(
                BigInt::from(a.seconds(last).unwrap()),
                b.seconds(last).unwrap()
            );
            let (ra, rb) = (
                itinerary_search_to_seconds(last, edges, &narrow, &[], &[], &[0]),
                itinerary_search_to_seconds(last, edges, &wide, &[], &[], &[0]),
            );
            let (pa, pb) = (ra.path(0).unwrap(), rb.path(0).unwrap());
            assert_eq!((pa.edges, pa.legs, pa.hours), (pb.edges, pb.legs, pb.hours));
        }
        // And the graph a u128 cannot hold: the twelve fords win, as the exact search has them.
        let parallel = vec![
            edge_of(0, 1, 0, widest_fords(13), 1),
            edge_of(0, 1, 1, widest_fords(12), 2),
        ];
        let wide = SecondsGraph::<BigInt>::build(&parallel);
        let found = itinerary_search_seconds(0, &parallel, &wide, &[Goal::at(1)]);
        assert_eq!(found.path(1).unwrap().edges, vec![1]);
        assert!(found.seconds(1).unwrap() > BigInt::from(Secs::MAX));
    }
}
