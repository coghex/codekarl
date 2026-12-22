//! Directed land and water graphs and exact shortest paths.

use super::{LandMeasure, TravelProfile, TravelRules, land_leg_hours, land_speed, leg_time};
use crate::exact_ratio::ExactRatio;
use std::{
    cmp::Reverse,
    collections::{BTreeMap, BinaryHeap},
};

/// A directed candidate leg in a travel graph.
#[derive(Clone, Debug)]
pub struct Edge {
    /// Start state.
    pub from: u64,
    /// End state.
    pub to: u64,
    /// Stable leg ordering key.
    pub id: u64,
    /// Exact nonnegative travel time.
    pub hours: ExactRatio,
}

/// The best journey to a state.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Journey {
    /// Exact time in hours.
    pub hours: ExactRatio,
    /// Leg IDs in traversal order.
    pub legs: Vec<u64>,
}

/// A measured land stretch; geometry is measured once and state is read for each query.
#[derive(Clone, Debug)]
pub struct LandWay {
    /// Stable stretch ID.
    pub id: u64,
    /// Start node.
    pub from: u64,
    /// End node.
    pub to: u64,
    /// Forward directional measure.
    pub forward: LandMeasure,
    /// Backward directional measure.
    pub backward: LandMeasure,
    /// Number of wades.
    pub wades: usize,
    /// Ford widths in tenths of a metre.
    pub fords: Vec<u64>,
    /// False if any crossing lacks a ford.
    pub land_passable: bool,
    /// Tidal distance in metres, if this is a tidal stretch.
    pub tidal_length_m: Option<u64>,
    /// The worst wait of a tidal stretch in whole hours, over the sample of its place's tide (CK-493 rule 6); 0 for any other way. A
    /// tidal stretch shut in every hour of the sample is not `land_passable`.
    pub tidal_wait_hours: u64,
}

/// Current mutable state of a way.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WayState {
    /// Road when true; path when false.
    pub road: bool,
    /// Level zero through five.
    pub level: u8,
    /// Road condition in thousandths.
    pub condition: u16,
}

/// Build directed land candidates in the supplied stable way order.
/// Edge IDs are twice the way's index, plus one for the backward direction.
///
/// # Panics
/// Panics on missing or invalid way state, invalid speeds, or too many ways for edge IDs.
#[must_use]
pub fn land_edges(
    ways: &[LandWay],
    states: &BTreeMap<u64, WayState>,
    profile: &TravelProfile,
    rules: &TravelRules,
) -> Vec<Edge> {
    let (Some(paths), Some(roads)) = (&profile.path, &profile.road) else {
        return Vec::new();
    };
    let mut edges = Vec::new();
    for (index, way) in ways.iter().enumerate() {
        if !way.land_passable {
            continue;
        }
        let state = states[&way.id];
        let level = usize::from(state.level);
        let speed = land_speed(
            paths[level],
            roads[level],
            state.road.then_some(state.condition),
        );
        let id = u64::try_from(index)
            .expect("way index fits u64")
            .checked_mul(2)
            .expect("edge ID fits u64");
        for (from, to, measure, edge_id) in [
            (way.from, way.to, &way.forward, id),
            (way.to, way.from, &way.backward, id + 1),
        ] {
            let hours = if let Some(length) = way.tidal_length_m {
                let travel = ExactRatio::from(length) / &speed;
                leg_time(
                    &travel,
                    profile.slowing,
                    &ExactRatio::from(way.tidal_wait_hours),
                )
            } else {
                land_leg_hours(
                    measure,
                    state.level,
                    &speed,
                    profile.slowing,
                    way.wades,
                    &way.fords,
                    rules,
                )
            };
            edges.push(Edge {
                from,
                to,
                id: edge_id,
                hours,
            });
        }
    }
    edges
}

/// Find all reachable states in one pass, ordering ties by leg count then leg IDs.
///
/// # Panics
/// Panics if an edge has a negative time.
#[must_use]
pub fn shortest_paths(start: u64, edges: &[Edge]) -> BTreeMap<u64, Journey> {
    let mut outgoing: BTreeMap<u64, Vec<&Edge>> = BTreeMap::new();
    for edge in edges {
        assert!(edge.hours >= ExactRatio::ZERO);
        outgoing.entry(edge.from).or_default().push(edge);
    }
    let mut queue = BinaryHeap::new();
    queue.push(Reverse((
        ExactRatio::ZERO,
        0_usize,
        Vec::<u64>::new(),
        start,
    )));
    let mut result = BTreeMap::new();
    while let Some(Reverse((hours, _, legs, node))) = queue.pop() {
        if result.contains_key(&node) {
            continue;
        }
        for edge in outgoing.get(&node).into_iter().flatten() {
            if result.contains_key(&edge.to) {
                continue;
            }
            let mut next = legs.clone();
            next.push(edge.id);
            queue.push(Reverse((&hours + &edge.hours, next.len(), next, edge.to)));
        }
        result.insert(node, Journey { hours, legs });
    }
    result
}

/// All states reached within an inclusive whole-hour limit, comparing exact times.
///
/// # Panics
/// Panics if an edge has a negative time.
#[must_use]
pub fn within_hours(start: u64, edges: &[Edge], limit: u64) -> BTreeMap<u64, Journey> {
    let limit = ExactRatio::from(limit);
    shortest_paths(start, edges)
        .into_iter()
        .filter(|(_, journey)| journey.hours <= limit)
        .collect()
}

/// Find a water way, breaking exact ties by steps and then predecessors in node order.
///
/// Nodes must use the prescribed order: joints by ID followed by cells by row and column.
///
/// # Panics
/// Panics if an edge has a negative time.
#[must_use]
pub fn water_path(start: u64, end: u64, edges: &[Edge]) -> Option<Journey> {
    water_search(start, edges).path(end)
}

/// A single-source water search, reusable for every destination in its body.
pub struct WaterSearch {
    start: u64,
    best: BTreeMap<u64, (ExactRatio, usize)>,
    previous: BTreeMap<u64, (u64, u64)>,
}

/// Compute exact water times and step counts once for one source.
///
/// # Panics
/// Panics if an edge has a negative time.
#[must_use]
pub fn water_search(start: u64, edges: &[Edge]) -> WaterSearch {
    let mut outgoing: BTreeMap<u64, Vec<&Edge>> = BTreeMap::new();
    for edge in edges {
        assert!(edge.hours >= ExactRatio::ZERO);
        outgoing.entry(edge.from).or_default().push(edge);
    }
    let mut queue = BinaryHeap::new();
    queue.push(Reverse((ExactRatio::ZERO, 0_usize, start)));
    let mut best = BTreeMap::new();
    while let Some(Reverse((time, steps, node))) = queue.pop() {
        if best.contains_key(&node) {
            continue;
        }
        for edge in outgoing.get(&node).into_iter().flatten() {
            if !best.contains_key(&edge.to) {
                queue.push(Reverse((&time + &edge.hours, steps + 1, edge.to)));
            }
        }
        best.insert(node, (time, steps));
    }
    let mut previous: BTreeMap<u64, (u64, u64)> = BTreeMap::new();
    for edge in edges {
        if let (Some((before, before_steps)), Some((after, after_steps))) =
            (best.get(&edge.from), best.get(&edge.to))
            && before_steps + 1 == *after_steps
            && before + &edge.hours == *after
        {
            let candidate = (edge.from, edge.id);
            previous
                .entry(edge.to)
                .and_modify(|old| *old = (*old).min(candidate))
                .or_insert(candidate);
        }
    }
    WaterSearch {
        start,
        best,
        previous,
    }
}

impl WaterSearch {
    /// Read the selected path back by the earliest predecessor one step nearer the source.
    #[must_use]
    pub fn path(&self, end: u64) -> Option<Journey> {
        let (hours, _) = self.best.get(&end)?.clone();
        let mut node = end;
        let mut legs = Vec::new();
        while node != self.start {
            let &(from, edge_id) = self.previous.get(&node)?;
            legs.push(edge_id);
            node = from;
        }
        legs.reverse();
        Some(Journey { hours, legs })
    }
}
