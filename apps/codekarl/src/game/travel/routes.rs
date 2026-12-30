//! Querying paths, itineraries, positions and breakpoints from [`Routes`].

use ck_sim::exact_ratio::ExactRatio;
use ck_sim::travel::{LandWay, TravelRules};
use std::{collections::BTreeMap, sync::Arc};

use super::{
    Routes, Transition, TransitionGraph, TripKind, TripLeg, WaterStep, centre, joint_position,
    land_step_length,
};

impl Routes {
    /// A search result with no answers, for the code that needs a `Routes` to read a leg that is not water.
    pub(in crate::game) fn none(graph: &Arc<TransitionGraph>) -> Self {
        Self {
            answers: BTreeMap::new(),
            graph: Arc::clone(graph),
            extra: Vec::new(),
            watched: BTreeMap::new(),
            frontier: None,
            settled: 0,
        }
    }

    /// All places at or below an exact whole-hour limit, in network order.
    #[must_use]
    pub fn places_within(
        &self,
        scenario: &ck_map::Scenario,
        hours: u64,
    ) -> Vec<(String, ExactRatio)> {
        let limit = ExactRatio::from(hours);
        let Some(n) = &scenario.network else {
            return Vec::new();
        };
        n.nodes
            .iter()
            .filter(|node| node.kind == ck_map::LandNodeKind::Place)
            .filter_map(|node| {
                let name = node.place.as_ref()?;
                let path = self.to(node.id)?;
                (path.hours <= limit).then(|| (name.clone(), path.hours.clone()))
            })
            .collect()
    }
    /// A water piece recorded on an itinerary, including a reach's direction.
    #[must_use]
    pub fn water_step(&self, index: usize) -> Option<&WaterStep> {
        self.graph.water_steps.get(index)
    }
    /// The whole seconds of the route to a network node (the time the search chose it on, CK-478 rule 8), if it has one.
    #[must_use]
    pub fn seconds(&self, node: u64) -> Option<u128> {
        // The rounded seconds of the exact hours: a search on seconds stored them, so this is exactly what it chose on; the exact search's
        // (a graph beyond a `u128` of seconds) is the same rounding of its hours, saturated.
        Some(ck_sim::route_search::whole_seconds(
            &self.answers.get(&node)?.hours,
        ))
    }

    /// The exact path to a network node, if reachable (and, for a search with a frontier, if it takes no longer than the frontier).
    #[must_use]
    pub fn to(&self, node: u64) -> Option<&ck_sim::travel::ItineraryPath> {
        self.answers.get(&node)
    }

    /// How many states the search settled.
    #[must_use]
    pub fn settled(&self) -> usize {
        self.settled
    }

    /// The exact hours of a transition a search added to the graph's own (the terminal landing of a boat alone), by its id.
    #[cfg(test)]
    pub(in crate::game) fn extra_hours(&self, id: u64) -> Option<ExactRatio> {
        let shared = u64::try_from(self.graph.transitions.len()).ok()?;
        let at = usize::try_from(id.checked_sub(shared)?).ok()?;
        self.extra.get(at).map(|(_, hours)| hours.clone())
    }

    /// The frontier of the search in hours, or `None` when the search is complete (CK-460): a node with no [`Self::to`] answer is then
    /// not reachable, and otherwise it is not reachable or takes longer than the frontier.
    #[must_use]
    pub fn frontier(&self) -> Option<&ExactRatio> {
        self.frontier.as_ref()
    }

    /// The quickest time to (a reverse search: from) a graph node the search was asked to watch, when it settled it.
    #[must_use]
    pub fn watched(&self, node: u64) -> Option<&ExactRatio> {
        self.watched.get(&node)
    }

    /// The ids of the transitions of a path, written so that they mean the same wherever the path was found: a terminal landing a search
    /// adds is named by its landing (its id depends on how many such landings the search found, which a frontier changes), and the rest
    /// by their ids in the graph.
    #[must_use]
    pub fn stable_edges(&self, path: &ck_sim::travel::ItineraryPath) -> Vec<u64> {
        let shared = self.graph.transitions.len() as u64;
        path.edges
            .iter()
            .map(|&id| {
                if id < shared {
                    id
                } else {
                    match usize::try_from(id - shared)
                        .ok()
                        .and_then(|index| self.extra.get(index))
                    {
                        Some((Transition::LandAt { landing }, _)) => u64::MAX / 2 + *landing as u64,
                        _ => u64::MAX,
                    }
                }
            })
            .collect()
    }

    /// A transition by its id and the hours it takes: the graph's, or a terminal landing this search added after them.
    fn transition(&self, index: usize) -> Option<(&Transition, ExactRatio)> {
        let shared = self.graph.transitions.len();
        if index < shared {
            Some((
                self.graph.transitions.get(index)?,
                self.graph.transition_hours.get(index)?.clone(),
            ))
        } else {
            let (transition, hours) = self.extra.get(index - shared)?;
            Some((transition, hours.clone()))
        }
    }

    /// Expand a path into its ordered, timed legs.
    #[must_use]
    #[expect(
        clippy::too_many_lines,
        reason = "Each transition is expanded into its exact ordered itinerary legs here."
    )]
    pub fn itinerary(
        &self,
        scenario: &ck_map::Scenario,
        ways: &[LandWay],
        node: u64,
        rules: &TravelRules,
    ) -> Option<Vec<TripLeg>> {
        let n = scenario.network.as_ref()?;
        let mut result = Vec::new();
        let mut water: Option<(usize, Vec<usize>, ExactRatio, ExactRatio)> = None;
        for &id in &self.to(node)?.edges {
            let index = usize::try_from(id).ok()?;
            let (transition, hours) = self.transition(index)?;
            match transition {
                Transition::Land { way, backward } => {
                    let measured = ways.get(*way)?;
                    let stretch = n
                        .stretches
                        .iter()
                        .find(|stretch| stretch.id == measured.id)?;
                    let kind = if stretch.tidal {
                        TripKind::Tidal {
                            way: *way,
                            backward: *backward,
                        }
                    } else {
                        TripKind::Land {
                            way: *way,
                            backward: *backward,
                        }
                    };
                    let length_mm = if stretch.tidal {
                        ExactRatio::from_integer(num_bigint::BigInt::from(stretch.length_m) * 1000)
                    } else {
                        stretch
                            .cells
                            .windows(2)
                            .try_fold(ExactRatio::ZERO, |total, pair| {
                                Some(total + land_step_length(scenario, pair[0], pair[1])?)
                            })?
                    };
                    result.push(TripLeg {
                        kind,
                        length_mm,
                        hours,
                    });
                }
                Transition::Board { landing } => {
                    let entry = n.landings.get(*landing)?;
                    result.push(TripLeg {
                        kind: TripKind::Transfer {
                            landing: Some(*landing),
                            node: entry.node,
                            boarding: true,
                        },
                        length_mm: ExactRatio::from_integer(
                            num_bigint::BigInt::from(entry.approach_m) * 1000,
                        ),
                        hours,
                    });
                    water = Some((*landing, Vec::new(), ExactRatio::ZERO, ExactRatio::ZERO));
                }
                Transition::Water { step } => {
                    let (_, pieces, length, time) = water.as_mut()?;
                    pieces.push(*step);
                    *length += self.graph.water_steps.get(*step)?.length(scenario)?;
                    *time += hours;
                }
                Transition::LandAt { landing } => {
                    let (from, pieces, length, time) = water.take()?;
                    result.push(TripLeg {
                        kind: TripKind::Water {
                            from,
                            to: *landing,
                            pieces,
                        },
                        length_mm: length,
                        hours: time,
                    });
                    let entry = n.landings.get(*landing)?;
                    result.push(TripLeg {
                        kind: TripKind::Transfer {
                            landing: Some(*landing),
                            node: entry.node,
                            boarding: false,
                        },
                        length_mm: ExactRatio::from_integer(
                            num_bigint::BigInt::from(entry.approach_m) * 1000,
                        ),
                        hours,
                    });
                }
                Transition::Strait { index, backward } => {
                    let strait = n.straits.get(*index)?;
                    let transfer =
                        ExactRatio::from_signed(i128::from(rules.transfer_thousandths), 1000);
                    for boarding in [true, false] {
                        if !boarding {
                            result.push(TripLeg {
                                kind: TripKind::Strait {
                                    index: *index,
                                    backward: *backward,
                                },
                                length_mm: ExactRatio::from_integer(
                                    num_bigint::BigInt::from(strait.length_m) * 1000,
                                ),
                                hours: &hours - &transfer * num_bigint::BigInt::from(2),
                            });
                        }
                        let from = if *backward { strait.to } else { strait.from };
                        let to = if *backward { strait.from } else { strait.to };
                        result.push(TripLeg {
                            kind: TripKind::Transfer {
                                landing: None,
                                node: if boarding { from } else { to },
                                boarding,
                            },
                            length_mm: ExactRatio::ZERO,
                            hours: transfer.clone(),
                        });
                    }
                }
            }
        }
        if water.is_some() {
            return None;
        }
        Some(result)
    }

    /// Drawing position at a distance along a leg, in global fixed-point cell units.
    #[must_use]
    #[expect(
        clippy::too_many_lines,
        reason = "Each leg kind maps distance into its own stored geometry."
    )]
    pub fn position(
        &self,
        scenario: &ck_map::Scenario,
        ways: &[LandWay],
        leg: &TripLeg,
        distance_mm: &ExactRatio,
    ) -> Option<(ExactRatio, ExactRatio)> {
        let n = scenario.network.as_ref()?;
        if *distance_mm < ExactRatio::ZERO {
            return None;
        }
        let distance = distance_mm.min(&leg.length_mm).clone();
        let node_point = |id| {
            n.nodes
                .iter()
                .find(|node| node.id == id)
                .map(|node| centre(scenario, node.cell))
        };
        let ratio = |length: &ExactRatio, along: &ExactRatio| {
            if *length == ExactRatio::ZERO {
                ExactRatio::ZERO
            } else {
                along / length
            }
        };
        match &leg.kind {
            TripKind::Land { way, backward } | TripKind::Tidal { way, backward } => {
                let way_id = ways.get(*way)?.id;
                let stretch = n.stretches.iter().find(|stretch| stretch.id == way_id)?;
                let mut cells = stretch.cells.clone();
                if *backward {
                    cells.reverse();
                }
                if stretch.tidal {
                    return Some(ck_sim::travel::interpolate(
                        &centre(scenario, *cells.first()?),
                        &centre(scenario, *cells.last()?),
                        &ratio(&leg.length_mm, &distance),
                    ));
                }
                let mut left = distance;
                for pair in cells.windows(2) {
                    let length = land_step_length(scenario, pair[0], pair[1])?;
                    if left <= length {
                        return Some(ck_sim::travel::interpolate(
                            &centre(scenario, pair[0]),
                            &centre(scenario, pair[1]),
                            &ratio(&length, &left),
                        ));
                    }
                    left -= length;
                }
                Some(centre(scenario, *cells.last()?))
            }
            TripKind::Transfer {
                landing,
                node,
                boarding,
            } => {
                let from = node_point(*node)?;
                if leg.length_mm == ExactRatio::ZERO {
                    return Some(from);
                }
                let shore = landing
                    .and_then(|index| n.landings.get(index))
                    .map_or_else(|| from.clone(), |landing| centre(scenario, landing.shore));
                let (a, b) = if *boarding {
                    (from, shore)
                } else {
                    (shore, from)
                };
                Some(ck_sim::travel::interpolate(
                    &a,
                    &b,
                    &ratio(&leg.length_mm, &distance),
                ))
            }
            TripKind::Strait { index, backward } => {
                let strait = n.straits.get(*index)?;
                let (from, to) = if *backward {
                    (strait.to, strait.from)
                } else {
                    (strait.from, strait.to)
                };
                Some(ck_sim::travel::interpolate(
                    &node_point(from)?,
                    &node_point(to)?,
                    &ratio(&leg.length_mm, &distance),
                ))
            }
            TripKind::Water { from, pieces, .. } => {
                let mut left = distance;
                for index in pieces {
                    let step = self.graph.water_steps.get(*index)?;
                    let length = step.length(scenario)?;
                    if left <= length {
                        return step.position(scenario, &ratio(&length, &left));
                    }
                    left -= length;
                }
                let landing = n.landings.get(*from)?;
                if let Some(cell) = landing.cell {
                    Some(centre(scenario, cell))
                } else {
                    joint_position(scenario, landing.joint?)
                }
            }
        }
    }
}

impl Routes {
    /// The distances along a leg **in the direction it is travelled**, in millimetres, where its path bends: the cell centres of a land
    /// stretch, the boundaries of the water steps of a water leg and the surveyed bends inside each river reach. Between two of them the
    /// path is a straight line, which lets a search for where the path comes within a distance of a point test each straight piece
    /// exactly. Empty for a leg that is one straight line.
    #[must_use]
    pub(in crate::game) fn breakpoints(
        &self,
        scenario: &ck_map::Scenario,
        ways: &[LandWay],
        leg: &TripLeg,
    ) -> Vec<ExactRatio> {
        let mut at = Vec::new();
        let zero = ExactRatio::ZERO;
        let Some(n) = scenario.network.as_ref() else {
            return at;
        };
        match &leg.kind {
            TripKind::Land { way, backward } => {
                let Some(stretch) = ways.get(*way).and_then(|measured| {
                    n.stretches.iter().find(|stretch| stretch.id == measured.id)
                }) else {
                    return at;
                };
                // The same order of cells `position` walks.
                let mut cells = stretch.cells.clone();
                if *backward {
                    cells.reverse();
                }
                let mut total = zero;
                for pair in cells.windows(2) {
                    let Some(length) = land_step_length(scenario, pair[0], pair[1]) else {
                        return Vec::new();
                    };
                    total += length;
                    at.push(total.clone());
                }
            }
            TripKind::Water { pieces, .. } => {
                let mut cursor = zero;
                for index in pieces {
                    let Some(step) = self.graph.water_steps.get(*index) else {
                        return Vec::new();
                    };
                    let Some(length) = step.length(scenario) else {
                        return Vec::new();
                    };
                    // A river reach bends where its survey does; the bends are placed from the end the step is travelled from.
                    if let WaterStep::Reach { reach, downstream } = step
                        && let Some(entry) = n.reaches.get(*reach)
                    {
                        let mut inside: Vec<ExactRatio> = n
                            .water()
                            .bends_along(entry)
                            .into_iter()
                            .map(ExactRatio::from)
                            .collect();
                        if !*downstream {
                            inside = inside.into_iter().map(|bend| &length - bend).collect();
                        }
                        inside.sort();
                        at.extend(inside.into_iter().map(|bend| &cursor + bend));
                    }
                    cursor += length;
                    at.push(cursor.clone());
                }
            }
            TripKind::Tidal { .. } | TripKind::Transfer { .. } | TripKind::Strait { .. } => {}
        }
        at
    }
}
