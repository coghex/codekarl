//! Building travel measurements from the loaded map and network.

use ck_sim::exact_ratio::ExactRatio;
use ck_sim::travel::{LandWay, TravelProfile, TravelRules};
use std::{collections::BTreeMap, sync::Arc};

mod graph;
mod itinerary;
mod routes;
mod water;

#[cfg(test)]
mod tests;

pub use self::graph::TransitionGraph;
use self::graph::build_graph;
#[cfg(test)]
use self::graph::seconds_graphs;
pub(crate) use self::itinerary::command;
#[cfg(test)]
use self::itinerary::format_itinerary;
pub(super) use self::itinerary::{
    centre, current_way_states, joint_position, land_step_length, thousandths,
};
pub(crate) use self::water::tidal_place;
#[cfg(test)]
pub(crate) use self::water::tide_sample_start;
use self::water::{WaterGraph, water_graph};
pub use self::water::{WaterStep, measure_ways};

/// Results of one exact, single-source travel search.
pub struct Routes {
    answers: BTreeMap<u64, ck_sim::travel::ItineraryPath>,
    /// The transitions the search ran over, shared by every search of the profile and states (CK-460).
    graph: Arc<TransitionGraph>,
    /// The terminal landings this search added after the graph's transitions (its transition ids go on from the graph's).
    extra: Vec<(Transition, ExactRatio)>,
    /// The quickest time to (or, for a reverse search, from) each graph node the caller asked to watch, for the nodes the search settled.
    watched: BTreeMap<u64, ExactRatio>,
    /// The frontier the search stopped at, in hours (CK-460), or `None` for a complete search: every place with a quickest time at or
    /// under it is answered with exactly the itinerary a complete search gives it, and a place with no answer takes longer than it (or
    /// is not reached at all).
    frontier: Option<ExactRatio>,
    /// The states the search settled (a search of whole seconds stops when its goals are final and settles no more than that needs).
    settled: usize,
}

/// Immutable measurements and water graph for repeated queries with one profile.
pub struct TravelPlanner {
    ways: Arc<Vec<LandWay>>,
    water: Option<WaterGraph>,
    profile: TravelProfile,
    rules: TravelRules,
}

impl TravelPlanner {
    /// Measure a loaded scenario once for the given travel profile.
    ///
    /// # Errors
    /// Returns a message if the scenario or profile cannot form a travel graph.
    pub fn new(
        scenario: &ck_map::Scenario,
        profile: &TravelProfile,
        rules: &TravelRules,
    ) -> Result<Self, String> {
        Self::with_ways(
            scenario,
            profile,
            rules,
            Arc::new(measure_ways(scenario, rules)?),
        )
    }

    /// A planner for a profile over ways already measured for the same scenario and rules (the measurement does not depend on the
    /// profile, so planners of one network share it: [`measure_ways`] is what [`Self::new`] makes it by).
    ///
    /// # Errors
    /// Returns a message if the scenario or profile cannot form a travel graph.
    pub fn with_ways(
        scenario: &ck_map::Scenario,
        profile: &TravelProfile,
        rules: &TravelRules,
        ways: Arc<Vec<LandWay>>,
    ) -> Result<Self, String> {
        profile.validate()?;
        let water = if profile.water_class.is_some() {
            Some(water_graph(scenario, profile)?)
        } else {
            None
        };
        Ok(Self {
            ways,
            water,
            profile: profile.clone(),
            rules: rules.clone(),
        })
    }

    /// Measured ways, in stable ID order, for reading itinerary legs.
    #[must_use]
    pub fn ways(&self) -> &[LandWay] {
        &self.ways
    }

    /// Search using the current stretch states without remeasuring the network.
    ///
    /// The scenario must be the same one used to construct this planner.
    ///
    /// # Errors
    /// Returns a message if the start or current stretch states are invalid.
    pub fn routes_from(
        &self,
        scenario: &ck_map::Scenario,
        states: &BTreeMap<u64, ck_sim::travel::WayState>,
        start: u64,
    ) -> Result<Routes, String> {
        self.routes_from_within(scenario, states, start, None)
    }

    /// [`Self::routes_from`] stopped at a frontier (CK-460): every place whose quickest time is at most `frontier` hours is answered
    /// exactly as the complete search answers it. `None` searches to the end.
    ///
    /// # Errors
    /// Returns a message if the start or current stretch states are invalid.
    pub fn routes_from_within(
        &self,
        scenario: &ck_map::Scenario,
        states: &BTreeMap<u64, ck_sim::travel::WayState>,
        start: u64,
        frontier: Option<&ExactRatio>,
    ) -> Result<Routes, String> {
        TransitionGraph::forward(&self.graph(scenario, states)?, start, frontier, &[])
    }

    /// Every transition of the network for this profile and `states`, which any number of searches can then share (CK-460).
    ///
    /// # Errors
    /// Returns a message if the current stretch states are invalid.
    pub fn graph(
        &self,
        scenario: &ck_map::Scenario,
        states: &BTreeMap<u64, ck_sim::travel::WayState>,
    ) -> Result<Arc<TransitionGraph>, String> {
        build_graph(
            scenario,
            &self.ways,
            states,
            &self.profile,
            &self.rules,
            self.water.as_ref(),
        )
        .map(Arc::new)
    }

    /// The reverse single-source search (CK-433, trade spec 11d.2 rule 3): the quickest way from every place **to** `target`, found
    /// over the same transitions as [`Self::routes_from`] with each reversed, by the same exact-time ordering and fixed tie order. Its
    /// itineraries are read in travel order, from the place to the target, so the way home of an expedition is reckoned in its own
    /// direction (a climb is counted going up, a road's condition as it is).
    ///
    /// # Errors
    /// Returns a message if the target or current stretch states are invalid.
    pub fn routes_to(
        &self,
        scenario: &ck_map::Scenario,
        states: &BTreeMap<u64, ck_sim::travel::WayState>,
        target: u64,
    ) -> Result<Routes, String> {
        self.routes_to_within(scenario, states, target, None)
    }

    /// [`Self::routes_to`] stopped at a frontier (CK-460), as [`Self::routes_from_within`] is.
    ///
    /// # Errors
    /// Returns a message if the target or current stretch states are invalid.
    pub fn routes_to_within(
        &self,
        scenario: &ck_map::Scenario,
        states: &BTreeMap<u64, ck_sim::travel::WayState>,
        target: u64,
        frontier: Option<&ExactRatio>,
    ) -> Result<Routes, String> {
        TransitionGraph::reverse(&self.graph(scenario, states)?, target, frontier, &[])
    }
}

/// An itinerary leg with its exact length and time.
#[derive(Clone, Debug)]
pub struct TripLeg {
    /// The route and direction of this leg.
    pub kind: TripKind,
    /// Ground length in millimetres.
    pub length_mm: ExactRatio,
    /// Exact time in hours.
    pub hours: ExactRatio,
}

/// The kind and stored identifiers of an itinerary leg.
#[derive(Clone, Debug)]
pub enum TripKind {
    /// A land stretch, indexed in the measured ways, with its direction.
    Land {
        /// Index in the measured ways.
        way: usize,
        /// Whether travelled backwards.
        backward: bool,
    },
    /// A tidal stretch, indexed in the measured ways, with its direction.
    Tidal {
        /// Index in the measured ways.
        way: usize,
        /// Whether travelled backwards.
        backward: bool,
    },
    /// A landing approach, or a zero-length transfer at a strait.
    Transfer {
        /// Landing index, absent at a strait.
        landing: Option<usize>,
        /// Node ID.
        node: u64,
        /// True when boarding.
        boarding: bool,
    },
    /// A water way between landing indices, with its stored piece indices.
    Water {
        /// Starting landing index.
        from: usize,
        /// Ending landing index.
        to: usize,
        /// Internal water piece IDs.
        pieces: Vec<usize>,
    },
    /// A strait in the network, with its direction.
    Strait {
        /// Strait index.
        index: usize,
        /// Whether travelled backwards.
        backward: bool,
    },
}

#[derive(Clone, Debug)]
pub(super) enum Transition {
    Land { way: usize, backward: bool },
    Board { landing: usize },
    LandAt { landing: usize },
    Water { step: usize },
    Strait { index: usize, backward: bool },
}

/// Find all reachable nodes for a profile and the current state of each stretch.
///
/// # Errors
/// Returns a message if the scenario, profile or network is inconsistent.
pub fn routes_from(
    scenario: &ck_map::Scenario,
    ways: &[LandWay],
    states: &BTreeMap<u64, ck_sim::travel::WayState>,
    profile: &TravelProfile,
    rules: &TravelRules,
    start: u64,
) -> Result<Routes, String> {
    let graph = Arc::new(build_graph(scenario, ways, states, profile, rules, None)?);
    TransitionGraph::forward(&graph, start, None, &[])
}
