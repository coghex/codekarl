//! Transition graph construction and forward/reverse route searches.

use ck_sim::exact_ratio::ExactRatio;
use ck_sim::travel::{LandWay, TravelProfile, TravelRules};
use std::{collections::BTreeMap, sync::Arc};

use super::water::{WaterGraph, water_graph};
use super::{Routes, Transition, WaterStep};

/// Every transition of a network for a profile and the stretches' present states (CK-460): the edges a search runs over, what each one
/// is, the hours it takes, the water pieces and the terminal landings of a boat alone. It is built once and shared by every search of the
/// same profile and states, forward or reverse (a search used to build it again each time).
pub struct TransitionGraph {
    pub(super) edges: Vec<ck_sim::travel::ItineraryEdge>,
    /// The edges by the state they leave and enter, made once for every search.
    pub(super) index: ck_sim::travel::EdgeIndex,
    /// The edges with their states numbered compactly and their times in whole seconds, rounded once (CK-478): what the routes are
    /// chosen on.
    pub(super) dense: ck_sim::route_search::SecondsGraph,
    /// The same weights as integers of any size, made only when the seconds do not fit a `u128` ([`ck_sim::route_search::SecondsGraph::fits`]):
    /// the searches then run on these, with the same rounded edge weights and the same tie order (review 5).
    pub(super) wide: Option<ck_sim::route_search::SecondsGraph<num_bigint::BigInt>>,
    pub(super) transitions: Vec<Transition>,
    pub(super) transition_hours: Vec<ExactRatio>,
    pub(super) water_steps: Arc<Vec<WaterStep>>,
    /// The terminal landings of a boat alone: node, water contact, landing and transfer hours.
    pub(super) endings: Vec<(u64, u64, usize, ExactRatio)>,
    pub(super) next_leg: u64,
    /// The index of each network node, by its id.
    pub(super) node_ids: BTreeMap<u64, u64>,
}

/// The weights the searches choose on: the edges' rounded seconds, checked against a `u128` with the terminal landings a path may end with
/// counted, and, when they do not fit, the same weights as integers of any size.
type SecondsGraphs = (
    ck_sim::route_search::SecondsGraph,
    Option<ck_sim::route_search::SecondsGraph<num_bigint::BigInt>>,
);

pub(super) fn seconds_graphs(
    edges: &[ck_sim::travel::ItineraryEdge],
    endings: &[(u64, u64, usize, ExactRatio)],
) -> SecondsGraphs {
    let mut dense = ck_sim::route_search::SecondsGraph::new(edges);
    dense.reserve(endings.iter().map(|ending| &ending.3));
    let wide = (!dense.fits()).then(|| {
        let mut wide = ck_sim::route_search::SecondsGraph::<num_bigint::BigInt>::build(edges);
        wide.reserve(endings.iter().map(|ending| &ending.3));
        wide
    });
    (dense, wide)
}

#[expect(
    clippy::too_many_lines,
    reason = "This builds the connected land, water and boat-only transfer states for the searches, forward or reverse."
)]
pub(super) fn build_graph(
    scenario: &ck_map::Scenario,
    ways: &[LandWay],
    states: &BTreeMap<u64, ck_sim::travel::WayState>,
    profile: &TravelProfile,
    rules: &TravelRules,
    prepared_water: Option<&WaterGraph>,
) -> Result<TransitionGraph, String> {
    profile.validate()?;
    let n = scenario.network.as_ref().ok_or("scenario has no network")?;
    let node_ids = n
        .nodes
        .iter()
        .enumerate()
        .map(|(index, node)| Ok((node.id, u64::try_from(index).map_err(|_| "too many nodes")?)))
        .collect::<Result<BTreeMap<_, _>, String>>()?;
    for way in ways {
        let state = states
            .get(&way.id)
            .ok_or_else(|| format!("missing state for way {}", way.id))?;
        if state.level > 5 || state.condition > 1000 {
            return Err(format!("invalid state for way {}", way.id));
        }
    }
    let mut edges = Vec::<ck_sim::travel::ItineraryEdge>::new();
    let mut transitions = Vec::<Transition>::new();
    let mut transition_hours = Vec::<ExactRatio>::new();
    let mut next_leg = 0_u64;
    let mut push = |from: u64,
                    to: u64,
                    hours: ExactRatio,
                    kind: Transition,
                    leg_count: u8,
                    water_step: bool|
     -> Result<(), String> {
        let id = u64::try_from(transitions.len()).map_err(|_| "too many transitions")?;
        let mut leg_ids = Vec::new();
        for _ in 0..leg_count {
            leg_ids.push(next_leg);
            next_leg = next_leg.checked_add(1).ok_or("too many legs")?;
        }
        transition_hours.push(hours.clone());
        edges.push(ck_sim::travel::ItineraryEdge {
            from,
            to,
            id,
            hours,
            leg_ids,
            water_step,
        });
        transitions.push(kind);
        Ok(())
    };
    for edge in ck_sim::travel::land_edges(ways, states, profile, rules) {
        let index = usize::try_from(edge.id / 2).map_err(|_| "way index too large")?;
        push(
            *node_ids.get(&edge.from).ok_or("unknown way start")?,
            *node_ids.get(&edge.to).ok_or("unknown way end")?,
            edge.hours,
            Transition::Land {
                way: index,
                backward: edge.id % 2 == 1,
            },
            1,
            false,
        )?;
    }
    let mut water_steps = Arc::new(Vec::new());
    let mut endings = Vec::<(u64, u64, usize, ExactRatio)>::new();
    if let Some(class_name) = &profile.water_class {
        let class = n
            .classes
            .iter()
            .position(|class| &class.id == class_name)
            .ok_or("unknown water class")?;
        let fallback;
        let graph = if let Some(graph) = prepared_water {
            graph
        } else {
            fallback = water_graph(scenario, profile)?;
            &fallback
        };
        let base = u64::try_from(n.nodes.len()).map_err(|_| "too many nodes")?;
        let width = usize::try_from(scenario.map.data.crop.width).map_err(|_| "width too large")?;
        let contact = |landing: &ck_map::Landing| -> Result<u64, String> {
            let node = if let Some(joint) = landing.joint {
                u64::try_from(joint).map_err(|_| "joint too large")?
            } else if let Some(cell) = landing.cell {
                let x = usize::try_from(cell[0]).map_err(|_| "negative column")?;
                let y = usize::try_from(cell[1]).map_err(|_| "negative row")?;
                u64::try_from(n.joints.len() + y * width + x).map_err(|_| "cell ID too large")?
            } else {
                return Err("landing has no contact".into());
            };
            base.checked_add(node)
                .ok_or_else(|| "water node overflow".into())
        };
        water_steps = Arc::clone(&graph.steps);
        for (index, edge) in graph.edges.iter().cloned().enumerate() {
            push(
                base.checked_add(edge.from).ok_or("water node overflow")?,
                base.checked_add(edge.to).ok_or("water node overflow")?,
                edge.hours,
                Transition::Water { step: index },
                0,
                true,
            )?;
        }
        let land = profile.path.is_some();
        let mut next_node = base
            .checked_add(
                u64::try_from(
                    n.joints.len()
                        + width
                            * usize::try_from(scenario.map.data.crop.height)
                                .map_err(|_| "height too large")?,
                )
                .map_err(|_| "too many water nodes")?,
            )
            .ok_or("node overflow")?;
        for (index, landing) in n.landings.iter().enumerate() {
            if landing.bodies.get(class).copied().unwrap_or(-1) < 0 {
                continue;
            }
            let Some(transfer) = ck_sim::travel::transfer_hours(
                landing.approach_m,
                profile.path.map(|speeds| speeds[0]),
                profile.slowing,
                rules,
            ) else {
                continue;
            };
            let hub = *node_ids.get(&landing.node).ok_or("landing node missing")?;
            let water = contact(landing)?;
            push(
                hub,
                water,
                transfer.clone(),
                Transition::Board { landing: index },
                2,
                false,
            )?;
            if land {
                push(
                    water,
                    hub,
                    transfer,
                    Transition::LandAt { landing: index },
                    1,
                    false,
                )?;
            } else {
                // A terminal transition is considered only at the queried destination, so it cannot portage a boat.
                endings.push((landing.node, water, index, transfer.clone()));
                for (strait_index, strait) in n
                    .straits
                    .iter()
                    .enumerate()
                    .filter(|(_, strait)| strait.classes.contains(class_name))
                {
                    let (destination, backward) = if strait.from == landing.node {
                        (strait.to, false)
                    } else if strait.to == landing.node {
                        (strait.from, true)
                    } else {
                        continue;
                    };
                    let gate = next_node;
                    next_node = next_node.checked_add(1).ok_or("node overflow")?;
                    push(
                        water,
                        gate,
                        transfer.clone(),
                        Transition::LandAt { landing: index },
                        1,
                        false,
                    )?;
                    let hours = ck_sim::travel::strait_hours(
                        strait.length_m,
                        profile.sea.ok_or("missing sea speed")?,
                        profile.slowing,
                        rules,
                    );
                    push(
                        gate,
                        node_ids[&destination],
                        hours,
                        Transition::Strait {
                            index: strait_index,
                            backward,
                        },
                        3,
                        false,
                    )?;
                }
            }
        }
        for (index, strait) in n
            .straits
            .iter()
            .enumerate()
            .filter(|(_, strait)| strait.classes.contains(class_name))
        {
            let hours = ck_sim::travel::strait_hours(
                strait.length_m,
                profile.sea.ok_or("missing sea speed")?,
                profile.slowing,
                rules,
            );
            push(
                node_ids[&strait.from],
                node_ids[&strait.to],
                hours.clone(),
                Transition::Strait {
                    index,
                    backward: false,
                },
                3,
                false,
            )?;
            push(
                node_ids[&strait.to],
                node_ids[&strait.from],
                hours,
                Transition::Strait {
                    index,
                    backward: true,
                },
                3,
                false,
            )?;
        }
    }
    // The seconds the searches choose on are checked against a `u128` with the terminal landings a path may end with counted (review 4).
    let (dense, wide) = seconds_graphs(&edges, &endings);
    Ok(TransitionGraph {
        index: ck_sim::travel::EdgeIndex::new(&edges),
        dense,
        wide,
        edges,
        transitions,
        transition_hours,
        water_steps,
        endings,
        next_leg,
        node_ids,
    })
}

impl TransitionGraph {
    /// The edges of the graph, in transition order (an edge's `id` is its index), for the cases that read what a route took.
    #[cfg(test)]
    pub(in crate::game) fn edges(&self) -> &[ck_sim::travel::ItineraryEdge] {
        &self.edges
    }

    /// This graph with every transition into the network node `node` ending at a state nothing leaves, so that no search into `node`
    /// reaches anything while a search from it reaches what it did (CK-478 rule 8's cases of a place joined one way only; the shipped
    /// network and the fixture join every pair both ways). The transitions keep their ids.
    #[cfg(test)]
    pub(in crate::game) fn cut_into(&self, node: u64) -> Self {
        let state = self.node_ids[&node];
        let dead = self
            .edges
            .iter()
            .map(|edge| edge.from.max(edge.to))
            .max()
            .map_or(0, |most| most + 1)
            .max(u64::try_from(self.node_ids.len()).unwrap_or(0));
        let edges: Vec<ck_sim::travel::ItineraryEdge> = self
            .edges
            .iter()
            .map(|edge| {
                let mut edge = edge.clone();
                if edge.to == state {
                    edge.to = dead;
                }
                edge
            })
            .collect();
        Self {
            index: ck_sim::travel::EdgeIndex::new(&edges),
            dense: ck_sim::route_search::SecondsGraph::new(&edges),
            wide: None,
            edges,
            transitions: self.transitions.clone(),
            transition_hours: self.transition_hours.clone(),
            water_steps: Arc::clone(&self.water_steps),
            endings: self
                .endings
                .iter()
                .filter(|ending| ending.0 != node)
                .cloned()
                .collect(),
            next_leg: self.next_leg,
            node_ids: self.node_ids.clone(),
        }
    }

    /// The network node a state of the graph is, when it is one (the water states between nodes are not), for the cases that follow a
    /// route over the map.
    #[cfg(test)]
    pub(in crate::game) fn node_of(&self, state: u64) -> Option<u64> {
        self.node_ids
            .iter()
            .find(|(_, number)| **number == state)
            .map(|(node, _)| *node)
    }

    /// Whether a forward search from the network node `home` would reach each place of `places` (network node ids) and a reverse search
    /// into it would (CK-460): which places the network connects both ways with it. A search reaches a state when some chain of edges
    /// leads to it, whatever the times, so this is found without them, by a walk over the edges that is much cheaper than the search.
    /// A boat alone's terminal landing makes a place reached when its water contact is (forward), and any state that reaches that
    /// contact reaches home when it is the landing's place (reverse).
    pub(in crate::game) fn connected(
        &self,
        home: u64,
        places: &[u64],
    ) -> Result<Vec<bool>, String> {
        Ok(self
            .joined(home, places)?
            .into_iter()
            .map(|(out, back)| out && back)
            .collect())
    }

    /// For each place of `places`, whether a forward search from `home` reaches it and whether a reverse search into `home` does, found as
    /// [`Self::connected`] finds them (CK-478 rule 8: the opening reads the way out alone, so a place reached one way is worked in that
    /// direction).
    pub(in crate::game) fn joined(
        &self,
        home: u64,
        places: &[u64],
    ) -> Result<Vec<(bool, bool)>, String> {
        let source = *self.node_ids.get(&home).ok_or("unknown starting node")?;
        let size = self
            .edges
            .iter()
            .map(|edge| edge.from.max(edge.to))
            .max()
            .map_or(0, |most| usize::try_from(most).unwrap_or(0) + 1)
            .max(self.node_ids.len());
        let walk = |forward: bool| -> Vec<bool> {
            let mut seen = vec![false; size];
            let mut stack = vec![source];
            seen[usize::try_from(source).unwrap_or(0)] = true;
            if !forward {
                // The terminal landing of a boat alone into home: its water contact reaches home.
                for (node, water, _, _) in &self.endings {
                    if *node == home && !seen[usize::try_from(*water).unwrap_or(0)] {
                        seen[usize::try_from(*water).unwrap_or(0)] = true;
                        stack.push(*water);
                    }
                }
            }
            while let Some(state) = stack.pop() {
                let edges = if forward {
                    self.index.leaving(state)
                } else {
                    self.index.entering(state)
                };
                for &at in edges {
                    let edge = &self.edges[at];
                    let next = if forward { edge.to } else { edge.from };
                    let slot = usize::try_from(next).unwrap_or(0);
                    if !seen[slot] {
                        seen[slot] = true;
                        stack.push(next);
                    }
                }
            }
            seen
        };
        let (out, back) = (walk(true), walk(false));
        Ok(places
            .iter()
            .map(|place| {
                let Some(&index) = self.node_ids.get(place) else {
                    return (false, false);
                };
                let slot = usize::try_from(index).unwrap_or(0);
                let forward = out[slot]
                    || self.endings.iter().any(|(node, water, _, _)| {
                        node == place && out[usize::try_from(*water).unwrap_or(0)]
                    });
                (forward, back[slot])
            })
            .collect())
    }

    /// The forward search from the network node `start` (CK-460: stopped at `frontier` hours when there is one).
    pub(in crate::game) fn forward(
        this: &Arc<Self>,
        start: u64,
        frontier: Option<&ExactRatio>,
        watch: &[u64],
    ) -> Result<Routes, String> {
        let source = *this.node_ids.get(&start).ok_or("unknown starting node")?;
        let search =
            ck_sim::travel::itinerary_search_indexed(source, &this.edges, &this.index, frontier);
        let mut answers = this
            .node_ids
            .iter()
            .filter_map(|(&node, &id)| search.path(id).map(|path| (node, path)))
            .collect::<BTreeMap<_, _>>();
        let mut extra = Vec::new();
        let mut next_leg = this.next_leg;
        for (node, water, landing, transfer) in &this.endings {
            let Some(mut candidate) = search.path(*water) else {
                continue;
            };
            let id = u64::try_from(this.transitions.len() + extra.len())
                .map_err(|_| "too many transitions")?;
            candidate.hours += transfer;
            if search
                .frontier()
                .is_some_and(|frontier| candidate.hours > *frontier)
            {
                // A way over the frontier, longer than any the search settled: it has no answer.
                continue;
            }
            candidate.legs.push(next_leg);
            next_leg = next_leg.checked_add(1).ok_or("too many legs")?;
            candidate.edges.push(id);
            extra.push((Transition::LandAt { landing: *landing }, transfer.clone()));
            let replace = answers.get(node).is_none_or(|old| {
                (&candidate.hours, candidate.legs.len(), &candidate.legs)
                    < (&old.hours, old.legs.len(), &old.legs)
            });
            if replace {
                answers.insert(*node, candidate);
            }
        }
        Ok(Routes {
            answers,
            graph: Arc::clone(this),
            extra,
            watched: watch
                .iter()
                .filter_map(|&node| Some((node, search.hours(node)?.clone())))
                .collect(),
            frontier: search.frontier().cloned(),
            settled: 0,
        })
    }

    /// The reverse search into the network node `target`: for every node a quickest itinerary home (exact time, then the legs in the
    /// order they are travelled, `ck_sim::travel::itinerary_search_to`, whose fixed tie rule is documented there), in travel order. Its
    /// time and legs are a forward search's from that node; among ways of equal time and legs its own rule chooses, and the itinerary
    /// it gives is the one evaluated and the one frozen. The terminal landing of a boat-only way, which a forward search considers only
    /// at the queried place, ends the way at the target. Stopped at `frontier` hours when there is one.
    pub(in crate::game) fn reverse(
        this: &Arc<Self>,
        target: u64,
        frontier: Option<&ExactRatio>,
        watch: &[u64],
    ) -> Result<Routes, String> {
        let source = *this.node_ids.get(&target).ok_or("unknown starting node")?;
        let mut extra = Vec::new();
        let mut into = Vec::new();
        let mut next_leg = this.next_leg;
        for (node, water, landing, transfer) in &this.endings {
            if *node != target {
                continue;
            }
            let id = u64::try_from(this.transitions.len() + extra.len())
                .map_err(|_| "too many transitions")?;
            extra.push((Transition::LandAt { landing: *landing }, transfer.clone()));
            into.push(ck_sim::travel::ItineraryEdge {
                from: *water,
                to: source,
                id,
                hours: transfer.clone(),
                leg_ids: vec![next_leg],
                water_step: false,
            });
            next_leg = next_leg.checked_add(1).ok_or("too many legs")?;
        }
        let search = ck_sim::travel::itinerary_search_to_indexed(
            source,
            &this.edges,
            &this.index,
            &into,
            frontier,
        );
        let answers = this
            .node_ids
            .iter()
            .filter_map(|(&node, &id)| Some((node, search.path(id)?)))
            .collect::<BTreeMap<_, _>>();
        Ok(Routes {
            answers,
            graph: Arc::clone(this),
            extra,
            watched: watch
                .iter()
                .filter_map(|&node| Some((node, search.hours(node)?.clone())))
                .collect(),
            frontier: search.frontier().cloned(),
            settled: 0,
        })
    }
}
impl TransitionGraph {
    /// The usual routes from the network node `start` to the network nodes `goals`, chosen on whole seconds (CK-478): the search runs
    /// until the route of every goal is final and settles no more than that needs. A goal reached by a terminal landing of a boat alone
    /// is final when nothing shorter than the landing is left. The routes of nodes that are not goals are not made.
    pub(in crate::game) fn forward_seconds(
        this: &Arc<Self>,
        start: u64,
        goals: &[u64],
    ) -> Result<Routes, String> {
        // A graph whose seconds do not fit a `u128` is searched on the same rounded weights as integers of any size (review 5).
        match &this.wide {
            Some(wide) => Self::forward_on(this, wide, start, goals),
            None => Self::forward_on(this, &this.dense, start, goals),
        }
    }

    /// [`Self::forward_seconds`] on the weights `dense`, of the time type that holds every path's seconds.
    fn forward_on<T: ck_sim::route_search::Time>(
        this: &Arc<Self>,
        dense: &ck_sim::route_search::SecondsGraph<T>,
        start: u64,
        goals: &[u64],
    ) -> Result<Routes, String> {
        let source = *this.node_ids.get(&start).ok_or("unknown starting node")?;
        let mut states = Vec::new();
        for node in goals {
            let state = *this.node_ids.get(node).ok_or("unknown goal node")?;
            let landings: Vec<ck_sim::route_search::Goal<T>> = this
                .endings
                .iter()
                .filter(|(place, ..)| place == node)
                .map(|(_, water, _, transfer)| ck_sim::route_search::Goal {
                    state,
                    via: Some((*water, T::of_hours(transfer))),
                })
                .collect();
            if landings.is_empty() {
                states.push(ck_sim::route_search::Goal::at(state));
            }
            states.extend(landings);
        }
        let search =
            ck_sim::route_search::itinerary_search_seconds(source, &this.edges, dense, &states);
        let mut answers = BTreeMap::new();
        for node in goals {
            if let Some(path) = search.path(this.node_ids[node]) {
                answers.insert(*node, path);
            }
        }
        let mut extra = Vec::new();
        let mut next_leg = this.next_leg;
        for (node, water, landing, transfer) in &this.endings {
            if !goals.contains(node) {
                continue;
            }
            let Some(mut candidate) = search.path(*water) else {
                continue;
            };
            let id = u64::try_from(this.transitions.len() + extra.len())
                .map_err(|_| "too many transitions")?;
            candidate.hours +=
                ExactRatio::new(ck_sim::route_search::exact_seconds(transfer), 3600.into());
            candidate.legs.push(next_leg);
            next_leg = next_leg.checked_add(1).ok_or("too many legs")?;
            candidate.edges.push(id);
            extra.push((Transition::LandAt { landing: *landing }, transfer.clone()));
            let replace = answers.get(node).is_none_or(|old| {
                (&candidate.hours, candidate.legs.len(), &candidate.legs)
                    < (&old.hours, old.legs.len(), &old.legs)
            });
            if replace {
                answers.insert(*node, candidate);
            }
        }
        Ok(Routes {
            answers,
            graph: Arc::clone(this),
            extra,
            watched: BTreeMap::new(),
            frontier: None,
            settled: search.settled(),
        })
    }

    /// The usual routes into the network node `target` from the network nodes `goals`, chosen on whole seconds (CK-478), in travel
    /// order, as [`Self::reverse`] gives them but stopped when the route of every goal is final.
    pub(in crate::game) fn reverse_seconds(
        this: &Arc<Self>,
        target: u64,
        goals: &[u64],
    ) -> Result<Routes, String> {
        match &this.wide {
            Some(wide) => Self::reverse_on(this, wide, target, goals),
            None => Self::reverse_on(this, &this.dense, target, goals),
        }
    }

    /// [`Self::reverse_seconds`] on the weights `dense`, of the time type that holds every path's seconds.
    fn reverse_on<T: ck_sim::route_search::Time>(
        this: &Arc<Self>,
        dense: &ck_sim::route_search::SecondsGraph<T>,
        target: u64,
        goals: &[u64],
    ) -> Result<Routes, String> {
        let source = *this.node_ids.get(&target).ok_or("unknown starting node")?;
        let mut extra = Vec::new();
        let mut into = Vec::new();
        let mut into_seconds = Vec::new();
        let mut next_leg = this.next_leg;
        for (node, water, landing, transfer) in &this.endings {
            if *node != target {
                continue;
            }
            let id = u64::try_from(this.transitions.len() + extra.len())
                .map_err(|_| "too many transitions")?;
            extra.push((Transition::LandAt { landing: *landing }, transfer.clone()));
            into.push(ck_sim::travel::ItineraryEdge {
                from: *water,
                to: source,
                id,
                hours: transfer.clone(),
                leg_ids: vec![next_leg],
                water_step: false,
            });
            into_seconds.push(T::of_hours(transfer));
            next_leg = next_leg.checked_add(1).ok_or("too many legs")?;
        }
        let states = goals
            .iter()
            .map(|node| {
                this.node_ids
                    .get(node)
                    .copied()
                    .ok_or("unknown goal node".to_owned())
            })
            .collect::<Result<Vec<_>, String>>()?;
        let search = ck_sim::route_search::itinerary_search_to_seconds(
            source,
            &this.edges,
            dense,
            &into,
            &into_seconds,
            &states,
        );
        let answers = goals
            .iter()
            .filter_map(|node| Some((*node, search.path(this.node_ids[node])?)))
            .collect::<BTreeMap<_, _>>();
        Ok(Routes {
            answers,
            graph: Arc::clone(this),
            extra,
            watched: BTreeMap::new(),
            frontier: None,
            settled: search.settled(),
        })
    }
}
