//! Indexed forward and reverse itinerary searches.

use crate::exact_ratio::ExactRatio;
use std::{
    cmp::Reverse,
    collections::{BTreeMap, BinaryHeap},
};

/// A graph transition, which may introduce zero or more itinerary legs.
#[derive(Clone, Debug)]
pub struct ItineraryEdge {
    /// Source state.
    pub from: u64,
    /// Destination state.
    pub to: u64,
    /// Unique transition ID.
    pub id: u64,
    /// Exact transition time.
    pub hours: ExactRatio,
    /// Newly started legs in the fixed order of their IDs.
    pub leg_ids: Vec<u64>,
    /// A water graph step; other transitions end the current step-count tie.
    pub water_step: bool,
}

/// An itinerary and its underlying transitions.
#[derive(Clone, Debug)]
pub struct ItineraryPath {
    /// Exact journey time.
    pub hours: ExactRatio,
    /// Logical leg ordering keys.
    pub legs: Vec<u64>,
    /// Transition IDs in traversal order.
    pub edges: Vec<u64>,
}

/// Reusable one-pass search results.
pub struct ItinerarySearch {
    start: u64,
    best: BTreeMap<u64, (ExactRatio, Vec<u64>, usize, u64, u64)>,
    /// The frontier the search stopped at, or `None` when it ran to the end (CK-460): every state whose quickest time is at most the
    /// frontier is in `best` with exactly the itinerary a complete search gives it, and every state not in `best` takes longer than the
    /// frontier (or is not reachable).
    frontier: Option<ExactRatio>,
}

impl ItinerarySearch {
    /// Read an itinerary to a reachable state.
    #[must_use]
    pub fn path(&self, end: u64) -> Option<ItineraryPath> {
        let (hours, legs, _, _, _) = self.best.get(&end)?.clone();
        let mut node = end;
        let mut edges = Vec::new();
        while node != self.start {
            let (_, _, _, previous, edge) = self.best.get(&node)?;
            edges.push(*edge);
            node = *previous;
        }
        edges.reverse();
        Some(ItineraryPath { hours, legs, edges })
    }

    /// The frontier the search stopped at: `None` when it is complete, so that a state it has no path to is not reachable.
    #[must_use]
    pub fn frontier(&self) -> Option<&ExactRatio> {
        self.frontier.as_ref()
    }

    /// The quickest time to a state, when the search settled it.
    #[must_use]
    pub fn hours(&self, end: u64) -> Option<&ExactRatio> {
        self.best.get(&end).map(|(hours, ..)| hours)
    }
}

/// Find all reachable states in one pass, comparing exact times and logical legs.
///
/// # Panics
/// Panics on a negative transition time.
#[must_use]
pub fn itinerary_search(start: u64, edges: &[ItineraryEdge]) -> ItinerarySearch {
    itinerary_search_within(start, edges, None)
}

/// The edges of a graph by the state each leaves and by the state each enters (CK-460): made once and shared by every search over the
/// graph, which used to make it again each time.
pub struct EdgeIndex {
    outgoing: BTreeMap<u64, Vec<usize>>,
    incoming: BTreeMap<u64, Vec<usize>>,
    /// Each edge's hours as a float, where it fits one (see [`certainly_longer`]).
    approximate: Vec<Option<f64>>,
}

/// A time as a float, when its numerator and denominator are small enough to convert without a loss that matters.
#[expect(
    clippy::cast_precision_loss,
    reason = "An approximation: a comparison that uses it keeps a margin far above its rounding."
)]
fn approximate(hours: &ExactRatio) -> Option<f64> {
    let (numer, denom) = hours.signed_parts()?;
    Some(numer as f64 / denom as f64)
}

/// Whether a time known only as a float is certainly longer than another, by more than any rounding of the sums that made them (a
/// path has far fewer than a million edges, each sum rounds by one part in 10^16, and the margin here is one part in 10^9): the search
/// uses it to leave unbuilt an exact label that could not be better.
fn certainly_longer(time: Option<f64>, held: Option<f64>) -> bool {
    matches!((time, held), (Some(time), Some(held)) if time > held * (1.0 + 1e-9) + 1e-9)
}

impl EdgeIndex {
    /// The positions in the edges of the ones that leave a state.
    #[must_use]
    pub fn leaving(&self, state: u64) -> &[usize] {
        self.outgoing.get(&state).map_or(&[], Vec::as_slice)
    }

    /// The positions in the edges of the ones that enter a state.
    #[must_use]
    pub fn entering(&self, state: u64) -> &[usize] {
        self.incoming.get(&state).map_or(&[], Vec::as_slice)
    }

    /// The index of `edges`.
    ///
    /// # Panics
    /// Panics on a negative transition time.
    #[must_use]
    pub fn new(edges: &[ItineraryEdge]) -> Self {
        let mut outgoing: BTreeMap<u64, Vec<usize>> = BTreeMap::new();
        let mut incoming: BTreeMap<u64, Vec<usize>> = BTreeMap::new();
        for (index, edge) in edges.iter().enumerate() {
            assert!(edge.hours >= ExactRatio::ZERO);
            outgoing.entry(edge.from).or_default().push(index);
            incoming.entry(edge.to).or_default().push(index);
        }
        Self {
            outgoing,
            incoming,
            approximate: edges.iter().map(|edge| approximate(&edge.hours)).collect(),
        }
    }
}

/// [`itinerary_search`] that stops at a frontier (CK-460): with `frontier` it settles every state whose quickest time is at most the
/// frontier, every label equal to the frontier included, in the very order and with the very tie keys a complete search uses (the time
/// is the first part of every label's key, so a label over the frontier can only come after every label at or under it), and so gives
/// each of those states exactly the itinerary a complete search gives it. A search whose queue runs out before the frontier is complete.
///
/// # Panics
/// Panics on a negative transition time.
#[must_use]
pub fn itinerary_search_within(
    start: u64,
    edges: &[ItineraryEdge],
    frontier: Option<&ExactRatio>,
) -> ItinerarySearch {
    itinerary_search_indexed(start, edges, &EdgeIndex::new(edges), frontier)
}

/// [`itinerary_search_within`] over an index of the edges made once.
#[must_use]
pub fn itinerary_search_indexed(
    start: u64,
    edges: &[ItineraryEdge],
    index: &EdgeIndex,
    frontier: Option<&ExactRatio>,
) -> ItinerarySearch {
    let initial = (
        ExactRatio::ZERO,
        0_usize,
        Vec::<u64>::new(),
        0_usize,
        start,
        0_u64,
    );
    let mut pending = BTreeMap::from([(start, initial.clone())]);
    // Each pending label's time as a float, where it is known: a label certainly longer than the one held is not built.
    let mut guesses: BTreeMap<u64, Option<f64>> = BTreeMap::from([(start, Some(0.0))]);
    let mut queue = BinaryHeap::from([Reverse((initial, start))]);
    let mut best = BTreeMap::new();
    let mut stopped = false;
    while let Some(Reverse((key, node))) = queue.pop() {
        if best.contains_key(&node) || pending.get(&node) != Some(&key) {
            continue;
        }
        if frontier.is_some_and(|frontier| key.0 > *frontier) {
            stopped = true;
            break;
        }
        pending.remove(&node);
        let here = guesses.remove(&node).flatten();
        let (hours, _, legs, water_steps, previous, edge_id) = key;
        for &at in index.outgoing.get(&node).into_iter().flatten() {
            let edge = &edges[at];
            if !best.contains_key(&edge.to) {
                let guess = here.zip(index.approximate[at]).map(|(a, b)| a + b);
                if certainly_longer(guess, guesses.get(&edge.to).copied().flatten()) {
                    continue;
                }
                // The time is the first part of a label's key: one longer than the label held cannot be better, and is not built.
                let time = &hours + &edge.hours;
                if pending.get(&edge.to).is_some_and(|old| time > old.0) {
                    continue;
                }
                let mut next_legs = legs.clone();
                next_legs.extend_from_slice(&edge.leg_ids);
                let next_steps = if edge.water_step { water_steps + 1 } else { 0 };
                let candidate = (time, next_legs.len(), next_legs, next_steps, node, edge.id);
                if pending.get(&edge.to).is_none_or(|old| candidate < *old) {
                    pending.insert(edge.to, candidate.clone());
                    guesses.insert(edge.to, guess);
                    queue.push(Reverse((candidate, edge.to)));
                }
            }
        }
        best.insert(node, (hours, legs, water_steps, previous, edge_id));
    }
    ItinerarySearch {
        start,
        best,
        frontier: frontier.filter(|_| stopped).cloned(),
    }
}

/// Reusable results of a search for the ways into one state.
pub struct ItinerarySearchTo {
    target: u64,
    best: BTreeMap<u64, (ExactRatio, Vec<u64>, u64, u64)>,
    /// The frontier the search stopped at, or `None` when it ran to the end (see [`ItinerarySearch::frontier`]).
    frontier: Option<ExactRatio>,
}

impl ItinerarySearchTo {
    /// Read the itinerary from a state to the target, in the order it is travelled.
    #[must_use]
    pub fn path(&self, start: u64) -> Option<ItineraryPath> {
        let (hours, legs, _, _) = self.best.get(&start)?.clone();
        let mut node = start;
        let mut edges = Vec::new();
        while node != self.target {
            let (_, _, next, edge) = self.best.get(&node)?;
            edges.push(*edge);
            node = *next;
        }
        Some(ItineraryPath { hours, legs, edges })
    }

    /// The frontier the search stopped at: `None` when it is complete.
    #[must_use]
    pub fn frontier(&self) -> Option<&ExactRatio> {
        self.frontier.as_ref()
    }

    /// The quickest time from a state into the target, when the search settled it.
    #[must_use]
    pub fn hours(&self, start: u64) -> Option<&ExactRatio> {
        self.best.get(&start).map(|(hours, ..)| hours)
    }
}

/// Find, for every state, a quickest itinerary into `target` in one pass over the edges turned round, in travel order.
///
/// **The fixed tie rule** (design 11b.3 rule 10: the quickest way home is by exact time, then the number of legs; among equal ways this
/// search's own rule chooses, and what it chooses is the way evaluated and the way frozen): exact time, then the number of legs, then the
/// legs' ordering keys **in the order they are travelled** (the same comparison a forward search makes, which a search that appended
/// edges to a path built from the target would make from the target back), then the number of water steps the way ends with, then the
/// state and transition it ends with. The forward search's later tie-breaks (per state, from the origin) are not reproduced: two ways
/// that tie on time and on legs may be told apart differently by a forward search from the origin, at the same time and with the same
/// legs (a detour of water steps of the same time before a landing, for one). A search that puts each edge in front of the path it leads
/// into keeps this comparison consistent (a better path into a state stays better with the same edge in front of it).
///
/// # Panics
/// Panics on a negative transition time.
#[must_use]
pub fn itinerary_search_to(target: u64, edges: &[ItineraryEdge]) -> ItinerarySearchTo {
    itinerary_search_to_within(target, edges, &[], None)
}

/// [`itinerary_search_to`] that stops at a frontier, as [`itinerary_search_within`] does: every state whose quickest time into
/// `target` is at most the frontier is given exactly the itinerary a complete search gives it. The edges are `edges` then `extra`, the
/// ones a caller adds to a graph it shares (CK-460).
///
/// # Panics
/// Panics on a negative transition time.
#[must_use]
pub fn itinerary_search_to_within(
    target: u64,
    edges: &[ItineraryEdge],
    extra: &[ItineraryEdge],
    frontier: Option<&ExactRatio>,
) -> ItinerarySearchTo {
    itinerary_search_to_indexed(target, edges, &EdgeIndex::new(edges), extra, frontier)
}

/// [`itinerary_search_to_within`] over an index of `edges` made once.
///
/// # Panics
/// Panics on a negative transition time.
#[must_use]
pub fn itinerary_search_to_indexed(
    target: u64,
    edges: &[ItineraryEdge],
    index: &EdgeIndex,
    extra: &[ItineraryEdge],
    frontier: Option<&ExactRatio>,
) -> ItinerarySearchTo {
    // A label: the forward comparison's key, whether every transition of the path is a water step (the count it ends with then grows
    // when one is put in front), and the state and transition that follow the state it labels.
    type Label = (
        (ExactRatio, usize, Vec<u64>, usize, u64, u64),
        bool,
        u64,
        u64,
    );
    let mut added: BTreeMap<u64, Vec<&ItineraryEdge>> = BTreeMap::new();
    for edge in extra {
        assert!(edge.hours >= ExactRatio::ZERO);
        added.entry(edge.to).or_default().push(edge);
    }
    let initial: Label = (
        (ExactRatio::ZERO, 0, Vec::new(), 0, target, 0),
        true,
        target,
        0,
    );
    let mut pending = BTreeMap::from([(target, initial.clone())]);
    let mut guesses: BTreeMap<u64, Option<f64>> = BTreeMap::from([(target, Some(0.0))]);
    let mut queue = BinaryHeap::from([Reverse((initial, target))]);
    let mut best: BTreeMap<u64, (ExactRatio, Vec<u64>, u64, u64)> = BTreeMap::new();
    let mut stopped = false;
    while let Some(Reverse((label, node))) = queue.pop() {
        if best.contains_key(&node) || pending.get(&node) != Some(&label) {
            continue;
        }
        if frontier.is_some_and(|frontier| label.0.0 > *frontier) {
            stopped = true;
            break;
        }
        pending.remove(&node);
        let here = guesses.remove(&node).flatten();
        let ((hours, _, legs, trailing, last_from, last_edge), all_water, next, edge_id) = label;
        let entering = index
            .incoming
            .get(&node)
            .into_iter()
            .flatten()
            .map(|&at| (&edges[at], index.approximate[at]))
            .chain(
                added
                    .get(&node)
                    .into_iter()
                    .flatten()
                    .map(|&edge| (edge, approximate(&edge.hours))),
            );
        for (edge, approximate_hours) in entering {
            if best.contains_key(&edge.from) {
                continue;
            }
            let guess = here.zip(approximate_hours).map(|(a, b)| a + b);
            if certainly_longer(guess, guesses.get(&edge.from).copied().flatten()) {
                continue;
            }
            // The time is the first part of a label's key: one longer than the label held cannot be better, and is not built.
            let time = &hours + &edge.hours;
            if pending.get(&edge.from).is_some_and(|old| time > old.0.0) {
                continue;
            }
            let mut front = edge.leg_ids.clone();
            front.extend_from_slice(&legs);
            let into_target = node == target;
            let candidate: Label = (
                (
                    time,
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
                node,
                edge.id,
            );
            if pending.get(&edge.from).is_none_or(|old| candidate < *old) {
                pending.insert(edge.from, candidate.clone());
                guesses.insert(edge.from, guess);
                queue.push(Reverse((candidate, edge.from)));
            }
        }
        best.insert(node, (hours, legs, next, edge_id));
    }
    ItinerarySearchTo {
        target,
        best,
        frontier: frontier.filter(|_| stopped).cloned(),
    }
}
