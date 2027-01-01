//! The travel network as a trader's look asks for it (CK-433, trade spec 11d.2 rule 3 and 11b.3 rule 10; CK-478).
//!
//! A look wants, for a home place, the places in its neighbourhood and the clipped way out and back to each for a kind of travel. Every
//! route is read from one store ([`super::route_store::RouteStore`]): the **usual route** of CK-465 for each home, kind and direction is
//! chosen by a search over whole-number times that goes on until the route of every place of the home's neighbourhood is final, the
//! homes are worked side by side on every core, and a route is trimmed to the visiting radius once, the first time it is asked for.
//!
//! **The neighbourhood** (CK-478 rule 4) is a rule of the game: the places within the store's distance of a home by the ground distance
//! the game measures between two places, the same in both directions. The distance is worked out from the travel limits and the top speed
//! the rules allow ([`Reach`], CK-487), not set. A place beyond it is not a destination of that home, for a look and for the opening's
//! nearness alike; within it every reader's own test decides from the trimmed route's hours.
//!
//! The routes are kept while no stretch's state changes and dropped when one does (CK-465 rule 5; CK-478 rule 6); a temporary route is
//! the caller's until it is given up. The planners, which measure the ways and the water once for a profile, are kept for the game.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

use ck_economy::{ConcurrentJourney, Journey, Modes, NearbyPlace, Paces, Party, Way, Ways};
use ck_sim::exact_ratio::ExactRatio;
use ck_sim::travel::{LandWay, TravelProfile, TravelRules, WayState};
use rayon::prelude::*;

use super::expedition_route::{Cut, JourneyBuilder, scaled_by_mode};
use super::route_store::{Kind, RouteStore, Temporary, Trim, TrimKey, UsualKey};
use super::stretch_tables::StretchTables;
use super::travel::{Routes, TransitionGraph, TravelPlanner};

/// What the network is made of, shared by every look of a game: the scenario with its network, the travel rules and profiles, the
/// pairs of neighbour places and the visiting radius.
pub(crate) struct TradeNetwork {
    pub(crate) scenario: ck_map::Scenario,
    pub(crate) rules: TravelRules,
    /// The neighbour places of each place (under twice the visiting radius apart, in a straight line).
    pub(crate) neighbours: BTreeMap<String, Vec<NearbyPlace>>,
    /// The visiting radius, in metres (r155).
    pub(crate) radius_m: u64,
    /// How far a limit reaches, worked out from the rules (CK-487).
    pub(crate) reach: Reach,
}

/// How far a home's destinations are (CK-487): worked out from the travel limits and the top speed the rules allow, and the first, cheap
/// filter; the time checks follow it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Reach {
    /// The top speed, in whole metres an hour, rounded up (rule 2): flat open ground at the fastest paces, whatever can make travel
    /// faster counted at its most favourable.
    pub(crate) top_speed_mh: u64,
    /// The visiting radius, in metres.
    radius_m: u64,
    /// The store's distance in metres (rule 5), the same for every home, or `None` when no kind of pop has a limit: then no home has a
    /// neighbourhood.
    store_m: Option<u64>,
}

impl Reach {
    /// The distances the rules give (CK-487 rules 2, 3 and 5).
    pub(crate) fn of(travel: &TravelRules, economy: &ck_economy::Rules) -> Self {
        let paces = ck_economy::fastest_paces(economy);
        let top_speed_mh = travel.top_speed_mh(paces.land, paces.water);
        // The opening's nearness reads the way at pace 1000 on every mode.
        let opening_speed_mh = travel.top_speed_mh(1000, 1000);
        let radius_m = economy.expedition.visit_radius_m;
        let mut reach = Self {
            top_speed_mh,
            radius_m,
            store_m: None,
        };
        let opening = &economy.expedition.opening;
        reach.store_m = economy
            .expedition
            .limit_hours
            .values()
            .map(|limit| {
                // The opening gives a share to a producer whose way out takes at most `999 x limit / reach_pm` hours at pace 1000. A legal
                // limit may be as large as a whole number of hours can be, so the product and the doubled radius are worked in wide
                // numbers and only the final distance is brought back to 64 bits, saturating there.
                let nearness = u128::from(*limit)
                    .saturating_mul(999)
                    .saturating_mul(u128::from(opening_speed_mh))
                    .div_ceil(u128::from(opening.reach_pm.max(1)))
                    .saturating_add(2 * u128::from(radius_m));
                reach
                    .limit_m(*limit)
                    .max(u64::try_from(nearness).unwrap_or(u64::MAX))
            })
            .max();
        reach
    }

    /// How far a limit of `limit_hours` reaches (rule 3): out and back at the top speed in a straight line, between the two visiting radii:
    /// `ceil(limit x top speed / 2) + 2 x visiting radius`.
    pub(crate) fn limit_m(&self, limit_hours: u64) -> u64 {
        let out_and_back = u128::from(limit_hours) * u128::from(self.top_speed_mh);
        // Both terms fit 128 bits whatever the limit (a product of two 64-bit numbers, half of it, and twice a 64-bit radius), so the sum is
        // exact and is brought back to 64 bits only once, saturating.
        let wide = out_and_back.div_ceil(2) + 2 * u128::from(self.radius_m);
        u64::try_from(wide).unwrap_or(u64::MAX)
    }

    /// The store's distance (rule 5), `None` when no kind of pop has a limit.
    pub(crate) fn store_m(&self) -> Option<u64> {
        self.store_m
    }

    /// A reach of a given store distance and top speed, for the cases that hold the rules' own aside.
    #[cfg(test)]
    pub(crate) fn fixed(top_speed_mh: u64, radius_m: u64, store_m: Option<u64>) -> Self {
        Self {
            top_speed_mh,
            radius_m,
            store_m,
        }
    }
}

/// What the routes cost, for the evidence (CK-478).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct SearchCounts {
    /// Searches of the usual routes made: a home, a kind and a direction each, forward (the ways out) and reverse (the ways back).
    pub(crate) forward: u64,
    pub(crate) reverse: u64,
    /// The states those searches settled, over all of them.
    pub(crate) settled: u64,
    /// Planners made (the measure of the ways and the water graph for one kind of travel).
    pub(crate) planners: u64,
    /// Ways asked for (read from the store).
    pub(crate) journeys: u64,
    /// Ways trimmed (the rest were read from the trims already made), and the time that took.
    pub(crate) clips: u64,
    /// Times the clipper was asked to cut a way, whatever it came to (a way wholly inside its first radius is asked once and kept).
    pub(crate) cut_calls: u64,
    /// Times a route of the store was prepared for every place, and the wall-clock time they took.
    pub(crate) prepares: u64,
    pub(crate) prepare_time: Duration,
    /// The time spent, summed over every thread, making planners, running the forward searches and the reverse searches, and trimming.
    pub(crate) planner_time: Duration,
    pub(crate) forward_time: Duration,
    pub(crate) reverse_time: Duration,
    pub(crate) journey_time: Duration,
    pub(crate) clip_time: Duration,
}

/// A tally of the searches, held by whoever watches (the evidence's harness, the cases) and handed to the network.
pub(crate) type SearchWatch = Arc<std::sync::Mutex<SearchCounts>>;

/// A kind of travel as the searches read it: the party's profile, whether it is a boat alone, and the walking pace on each mode.
type Key = Kind;

/// A clipped way: the party (its profile, whether it is a boat alone and which modes its search had), the two places, which way, whether
/// its geometry is frozen and the itinerary (the transitions it takes, in travel order).
type ClippedKey = (
    (String, bool, bool, bool),
    String,
    String,
    bool,
    bool,
    Vec<u64>,
);

/// The state of every stretch as a new game starts, as the searches read it.
pub(crate) fn starting_states(scenario: &ck_map::Scenario) -> BTreeMap<u64, WayState> {
    super::travel::current_way_states(&super::stretch::starting(scenario.network.as_ref()))
}

/// The profile of a party before any pace scales it.
fn base_profile(rules: &TravelRules, party: &Party) -> Result<TravelProfile, String> {
    let mut profile = rules
        .profiles
        .get(&party.profile)
        .ok_or_else(|| format!("unknown travel profile {}", party.profile))?
        .clone();
    if party.boat_only {
        // A boat alone cannot walk an approach (CK-402 r10 rule 1): the profile has no land speeds.
        profile.path = None;
        profile.road = None;
    }
    Ok(profile)
}

/// One home and kind to work, with the transitions of its kind, its node and which of the two directions are wanted.
type Item<'a> = (String, Key, &'a Arc<TransitionGraph>, u64, [bool; 2]);

/// What the two searches of one item found: each search's key, routes, states settled and time.
type Found = (
    Vec<(UsualKey, Routes, usize, Duration)>,
    Option<((String, Key), PendingReach)>,
);

/// The two-way result of a prepared search in neighbourhood row order.
struct PendingReach {
    node: u64,
    len: usize,
    bits: Vec<u8>,
}

impl PendingReach {
    fn new(node: u64, joined: &[(bool, bool)]) -> Self {
        let len = joined.len();
        let mut bits = vec![0; len.div_ceil(8)];
        for (row, &(out, back)) in joined.iter().enumerate() {
            if out && back {
                bits[row / 8] |= 1 << (row % 8);
            }
        }
        Self { node, len, bits }
    }

    fn matches(&self, node: u64, len: usize) -> bool {
        self.node == node && self.len == len
    }

    fn linked(&self) -> Vec<bool> {
        (0..self.len)
            .map(|row| self.bits[row / 8] & (1 << (row % 8)) != 0)
            .collect()
    }
}

/// What one kind of travel is made of for the present states: its planner and the transitions of the network.
struct Built {
    planner: Option<TravelPlanner>,
    graph: Arc<TransitionGraph>,
    planner_time: Duration,
}

/// The routes of a game (CK-478 rules 3, 5 and 6): **one** store, owned by the game, that the opening of trade works first, the hourly
/// trade system then reads and a load builds anew from the saved stretches before the load is published. The opening's worked routes
/// and its trims are what the first hours go on with: nothing is worked again while the stretches' states are the same.
pub(crate) struct TradeRoutes {
    network: Arc<TradeNetwork>,
    watch: Option<SearchWatch>,
    ways: std::sync::Mutex<NetworkWays>,
    /// The routes of a load that is being checked (CK-478 rule 6, review 2): worked from the saved stretches beside the running game's,
    /// and put in its place only when the load commits, so a refused load leaves the running routes as they were.
    staged: std::sync::Mutex<Option<NetworkWays>>,
}

impl TradeRoutes {
    /// The routes of a game over `network`: every place is worked as soon as the stretches' states are first given.
    pub(crate) fn new(network: Arc<TradeNetwork>) -> Arc<Self> {
        Arc::new(Self {
            ways: std::sync::Mutex::new(NetworkWays::new(Arc::clone(&network), None).eager()),
            network,
            watch: None,
            staged: std::sync::Mutex::new(None),
        })
    }

    /// Works the routes of a loaded game from the stretches its save holds, beside the running game's, which stay as they are. Another
    /// staging replaces this one.
    ///
    /// # Errors
    /// A message when the routes of those stretches cannot be worked; nothing is staged then.
    pub(crate) fn stage(&self, states: BTreeMap<u64, WayState>) -> Result<(), String> {
        let mut staged = NetworkWays::new(Arc::clone(&self.network), self.watch.clone()).eager();
        staged.begin(states)?;
        *self
            .staged
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(staged);
        Ok(())
    }

    /// Puts the staged routes in place of the running game's when the load commits: a loaded game starts with the routes of its saved
    /// stretches and none of the outgoing game's (a temporary route of the outgoing game's caller is gone with it). `false` when
    /// nothing was staged.
    pub(crate) fn install_staged(&self) -> bool {
        let staged = self
            .staged
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take();
        staged.is_some_and(|staged| {
            *self.lock() = staged;
            true
        })
    }

    /// The network, for whoever opens a game, plays an hour or loads a save (one at a time).
    pub(crate) fn lock(&self) -> std::sync::MutexGuard<'_, NetworkWays> {
        self.ways
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// A game's routes with a tally of what was worked, for the cases.
    #[cfg(test)]
    pub(crate) fn watched(network: Arc<TradeNetwork>, watch: SearchWatch) -> Arc<Self> {
        Arc::new(Self {
            ways: std::sync::Mutex::new(
                NetworkWays::new(Arc::clone(&network), Some(Arc::clone(&watch))).eager(),
            ),
            network,
            watch: Some(watch),
            staged: std::sync::Mutex::new(None),
        })
    }
}

/// The network for a game's looks.
pub(crate) struct NetworkWays {
    network: Arc<TradeNetwork>,
    states: BTreeMap<u64, WayState>,
    /// Whether `begin` has been told the states of a game yet.
    began: bool,
    /// Whether the routes of every place are worked again as soon as a stretch's state changes (the game and the harness), and not
    /// when a home is first asked about (the cases).
    eager: bool,
    planners: BTreeMap<Key, TravelPlanner>,
    /// The transitions of the network for each kind of travel and the present states, shared by every search of it.
    graphs: BTreeMap<Key, Arc<TransitionGraph>>,
    /// Every route the game holds (CK-478 rule 3).
    store: RouteStore,
    /// The clipped ways already built, by the itinerary they clip: the way a pair of places is clipped to depends on the itinerary the
    /// search chose and not on the kind, and many kinds choose one itinerary.
    clipped: BTreeMap<ClippedKey, Journey>,
    /// Where each way was cut at the visiting radius of its two places, by the same key as the clipped ways without the geometry flag:
    /// the way evaluated and the way frozen are cut once (CK-478 rule 3).
    cuts: BTreeMap<ClippedKey, Cut>,
    /// The exact tables of the land stretches the clips place points along, made once for the game (CK-455).
    tables: StretchTables,
    /// The network's ways, measured once for every planner (the measure does not depend on the profile; CK-455).
    measured: Option<Arc<Vec<LandWay>>>,
    /// The places of the network and their nodes, in the network's order.
    places: Vec<(String, u64)>,
    /// The neighbourhood of each place: the places within the store's distance of it, as the network nodes (CK-478 rule 4, CK-487 rule 5).
    near: BTreeMap<String, Vec<(String, u64)>>,
    /// The ground distance in metres from each place to each place of its neighbourhood, the first filter of a look (CK-487 rule 4).
    near_m: BTreeMap<(String, String), u32>,
    /// The places the network reaches from each home for each kind and back, which does not change with the stretches' states.
    reached: BTreeMap<(String, Key), Vec<String>>,
    /// Unconsumed two-way answers for the current prepared graphs.
    pending: BTreeMap<(String, Key), PendingReach>,
    /// Where the searches are tallied, for the evidence's harness and the cases; the game gives none and keeps no counts.
    watch: Option<SearchWatch>,
}

impl NetworkWays {
    pub(crate) fn new(network: Arc<TradeNetwork>, watch: Option<SearchWatch>) -> Self {
        let places: Vec<(String, u64)> = network
            .scenario
            .network
            .as_ref()
            .map(|n| {
                n.nodes
                    .iter()
                    .filter(|node| node.kind == ck_map::LandNodeKind::Place)
                    .filter_map(|node| Some((node.place.clone()?, node.id)))
                    .collect()
            })
            .unwrap_or_default();
        let nodes: BTreeMap<&str, u64> = places
            .iter()
            .map(|(name, node)| (name.as_str(), *node))
            .collect();
        // The same distance for every home; with no limit there is none, and no home has a neighbourhood (CK-487 rule 5).
        let reach_m = network
            .reach
            .store_m()
            .map(|metres| u32::try_from(metres).unwrap_or(u32::MAX));
        let mut near_m = BTreeMap::new();
        let near = reach_m
            .map(|reach_m| super::setup::nearby_places(&network.scenario, reach_m))
            .unwrap_or_default()
            .into_iter()
            .map(|(home, around)| {
                for place in &around {
                    near_m.insert((home.clone(), place.id.clone()), place.distance_m);
                }
                let mut around: Vec<(String, u64)> = around
                    .into_iter()
                    .filter_map(|place| Some((place.id.clone(), *nodes.get(place.id.as_str())?)))
                    .collect();
                around.sort_by_key(|(_, node)| *node);
                (home, around)
            })
            .collect();
        Self {
            network,
            states: BTreeMap::new(),
            began: false,
            eager: false,
            planners: BTreeMap::new(),
            graphs: BTreeMap::new(),
            store: RouteStore::default(),
            clipped: BTreeMap::new(),
            cuts: BTreeMap::new(),
            tables: StretchTables::default(),
            measured: None,
            places,
            near,
            near_m,
            reached: BTreeMap::new(),
            pending: BTreeMap::new(),
            watch,
        }
    }

    /// Works the routes of every place again as soon as a stretch's state changes, and not when a home is first asked about. The game and
    /// the harness do (the opening and a change are then one preparation on every core); the cases that ask about a place or two do not.
    pub(crate) fn eager(mut self) -> Self {
        self.eager = true;
        self
    }

    /// Begins an hour with the stretches' states of now. What was kept is dropped when a stretch's state is not what it was (a road's
    /// condition or level, which every search and clip reads) and kept when it is the same, since the network and the rules do not
    /// change within a game. A temporary route is the caller's and stays. An eager network works every place's routes again at once.
    ///
    /// # Errors
    /// A message when an eager network cannot work the routes of the new states.
    pub(crate) fn begin(&mut self, states: BTreeMap<u64, WayState>) -> Result<(), String> {
        if self.began && states == self.states {
            return Ok(());
        }
        self.began = true;
        self.states = states;
        self.graphs.clear();
        self.pending.clear();
        self.clipped.clear();
        self.cuts.clear();
        self.store.drop_usual();
        if self.eager
            && let Err(problem) = self.prepare()
        {
            // A preparation that failed is not the state it was asked for: the same states asked again are worked again, not taken for
            // routes that are held (review 2).
            self.began = false;
            self.states = BTreeMap::new();
            self.graphs.clear();
            self.pending.clear();
            self.store.drop_usual();
            return Err(problem);
        }
        Ok(())
    }

    /// Tells the watch, if there is one, of something done.
    fn note(&self, tally: impl FnOnce(&mut SearchCounts)) {
        if let Some(watch) = &self.watch
            && let Ok(mut counts) = watch.lock()
        {
            tally(&mut counts);
        }
    }

    fn base(&self, party: &Party) -> Result<TravelProfile, String> {
        base_profile(&self.network.rules, party)
    }

    fn node(&self, place: &str) -> Result<u64, String> {
        self.places
            .iter()
            .find(|(name, _)| name == place)
            .map(|(_, node)| *node)
            .ok_or_else(|| format!("place {place} is not on the network"))
    }

    /// The measure of the network's ways, made once for every planner.
    fn measure(&mut self) -> Result<Arc<Vec<LandWay>>, String> {
        if self.measured.is_none() {
            self.measured = Some(Arc::new(super::travel::measure_ways(
                &self.network.scenario,
                &self.network.rules,
            )?));
        }
        self.measured
            .clone()
            .ok_or_else(|| "ways not measured".to_owned())
    }

    /// What a kind of travel is made of for the states given: a planner (the one kept, or a new one) and the transitions.
    fn build(
        network: &TradeNetwork,
        measured: &Arc<Vec<LandWay>>,
        states: &BTreeMap<u64, WayState>,
        kept: Option<&TravelPlanner>,
        party: &Party,
        key: &Key,
    ) -> Result<Built, String> {
        let started = Instant::now();
        let made = if kept.is_some() {
            None
        } else {
            let effective = scaled_by_mode(&base_profile(&network.rules, party)?, key.2);
            Some(TravelPlanner::with_ways(
                &network.scenario,
                &effective,
                &network.rules,
                Arc::clone(measured),
            )?)
        };
        let planner_time = if made.is_some() {
            started.elapsed()
        } else {
            Duration::ZERO
        };
        let planner = kept.or(made.as_ref()).ok_or("no planner")?;
        let graph = planner.graph(&network.scenario, states)?;
        Ok(Built {
            planner: made,
            graph,
            planner_time,
        })
    }

    /// The transitions of the network for a kind and the present states, made once for them.
    fn graph(&mut self, key: &Key, party: &Party) -> Result<Arc<TransitionGraph>, String> {
        if let Some(graph) = self.graphs.get(key) {
            return Ok(Arc::clone(graph));
        }
        let measured = self.measure()?;
        let built = Self::build(
            &self.network,
            &measured,
            &self.states,
            self.planners.get(key),
            party,
            key,
        )?;
        self.keep(key, built);
        Ok(Arc::clone(&self.graphs[key]))
    }

    /// Keeps what a kind is made of.
    fn keep(&mut self, key: &Key, built: Built) {
        if let Some(planner) = built.planner {
            self.planners.insert(key.clone(), planner);
            let spent = built.planner_time;
            self.note(|counts| {
                counts.planners += 1;
                counts.planner_time += spent;
            });
        }
        self.graphs.insert(key.clone(), built.graph);
    }

    /// Every kind of travel the rules can make (CK-478 rule 5): each profile, as a party or as a boat alone, on land, on water or on both,
    /// that has a mode to travel by. In the order of the rules' profiles.
    fn kinds(&self) -> Vec<(Party, Key)> {
        let mut kinds = Vec::new();
        for name in self.network.rules.profiles.keys() {
            for boat_only in [false, true] {
                let party = Party {
                    profile: name.clone(),
                    boat_only,
                };
                for key in self.party_keys(&party) {
                    kinds.push((party.clone(), key));
                }
            }
        }
        kinds
    }

    /// The kinds of travel of one party (CK-478 rule 8's "that party's kinds"): on land, on water and on both, each that has a mode to
    /// travel by.
    fn party_keys(&self, party: &Party) -> Vec<Key> {
        let Ok(base) = self.base(party) else {
            return Vec::new();
        };
        [Modes::LAND, Modes::WATER, Modes::BOTH]
            .into_iter()
            .filter_map(|modes| {
                let paces = modes.usual_paces();
                let effective = scaled_by_mode(&base, paces);
                let has_land = effective.path.is_some() && effective.road.is_some();
                (has_land || effective.water_class.is_some())
                    .then(|| (party.profile.clone(), party.boat_only, paces))
            })
            .collect()
    }

    /// The neighbourhood of a home as the network nodes of its places (empty for a place not on the network).
    fn neighbourhood(&self, home: &str) -> &[(String, u64)] {
        self.near.get(home).map_or(&[][..], Vec::as_slice)
    }

    /// The goals of a home's searches for a kind, as network nodes: for the search out, the places of its neighbourhood the network
    /// reaches from it, and for the search into it (the ways back), those that reach it (CK-478 rule 8: a place reached one way is worked
    /// in that direction, since the opening reads the way out alone).
    fn goals_of(
        graph: &Arc<TransitionGraph>,
        home_node: u64,
        near: &[(String, u64)],
    ) -> Result<[Vec<u64>; 2], String> {
        Self::goals_and_reach(graph, home_node, near, false).map(|(goals, _)| goals)
    }

    fn goals_and_reach(
        graph: &Arc<TransitionGraph>,
        home_node: u64,
        near: &[(String, u64)],
        retain: bool,
    ) -> Result<([Vec<u64>; 2], Option<PendingReach>), String> {
        let nodes: Vec<u64> = near.iter().map(|(_, node)| *node).collect();
        let joined = graph.joined(home_node, &nodes)?;
        let goals = |back: bool| -> Vec<u64> {
            nodes
                .iter()
                .zip(&joined)
                .filter(|(_, (out, reaches))| if back { *reaches } else { *out })
                .map(|(node, _)| *node)
                .collect()
        };
        let goals = [goals(false), goals(true)];
        let pending = retain.then(|| PendingReach::new(home_node, &joined));
        Ok((goals, pending))
    }

    /// The search of one home for one kind and direction: the routes of the goals, final, and no more worked than that.
    fn search_home(
        graph: &Arc<TransitionGraph>,
        home_node: u64,
        goals: &[u64],
        backward: bool,
    ) -> Result<(Routes, usize), String> {
        // A home with no place to reach has nothing to search for: the search with no goal would run to the end of the network.
        if goals.is_empty() {
            return Ok((Routes::none(graph), 0));
        }
        let routes = if backward {
            TransitionGraph::reverse_seconds(graph, home_node, goals)?
        } else {
            TransitionGraph::forward_seconds(graph, home_node, goals)?
        };
        let settled = routes.settled();
        Ok((routes, settled))
    }

    /// Works the routes of **every place** of the scenario as a home, for every kind of travel the rules can make, in both directions,
    /// side by side on all the processor's cores (CK-478 rule 5; the library's own thread count decides how many). Each item (one home,
    /// one kind, one direction) reads the network and writes only its own result; the results are gathered in the order of the homes
    /// and kinds, never in the order they finished, so the store is the same whatever the number of threads. What is held already is
    /// kept.
    ///
    /// # Errors
    /// A message when a kind cannot be made or a search fails.
    #[expect(
        clippy::too_many_lines,
        reason = "Eager graph and route preparation keeps ordered installation and pending answers in one transaction."
    )]
    pub(crate) fn prepare(&mut self) -> Result<(), String> {
        let started = Instant::now();
        let kinds = self.kinds();
        let measured = self.measure()?;
        // The planners and transitions of the kinds not made yet, one kind to a thread.
        let missing: Vec<&(Party, Key)> = kinds
            .iter()
            .filter(|(_, key)| !self.graphs.contains_key(key))
            .collect();
        let built: Vec<Result<(Key, Built), String>> = missing
            .par_iter()
            .map(|(party, key)| {
                Self::build(
                    &self.network,
                    &measured,
                    &self.states,
                    self.planners.get(key),
                    party,
                    key,
                )
                .map(|built| (key.clone(), built))
            })
            .collect();
        for result in built {
            let (key, built) = result?;
            self.keep(&key, built);
        }
        // The searches of every home and kind, the two directions of each, those not held, in the order of the places and kinds.
        let mut items: Vec<Item> = Vec::new();
        let mut first_nodes = BTreeMap::new();
        for (name, node) in &self.places {
            first_nodes.entry(name.as_str()).or_insert(*node);
        }
        for (name, node) in &self.places {
            for (_, key) in &kinds {
                let wanted = [false, true].map(|backward| {
                    self.store
                        .usual(&(name.clone(), key.clone(), backward))
                        .is_none()
                });
                if wanted.iter().any(|wanted| *wanted) {
                    items.push((name.clone(), key.clone(), &self.graphs[key], *node, wanted));
                }
            }
        }
        let found: Vec<Result<Found, String>> = items
            .par_iter()
            .map(|(name, key, graph, node, wanted)| {
                let slot = (name.clone(), key.clone());
                let retain = key.2 == Modes::BOTH.usual_paces()
                    && first_nodes.get(name.as_str()) == Some(node)
                    && !self.reached.contains_key(&slot)
                    && !self.pending.contains_key(&slot);
                let (goals, pending) =
                    Self::goals_and_reach(graph, *node, self.neighbourhood(name), retain)?;
                let mut done = Vec::new();
                for (backward, wanted) in [false, true].into_iter().zip(wanted) {
                    if *wanted {
                        let begun = Instant::now();
                        let (routes, settled) = Self::search_home(
                            graph,
                            *node,
                            &goals[usize::from(backward)],
                            backward,
                        )?;
                        done.push((
                            (name.clone(), key.clone(), backward),
                            routes,
                            settled,
                            begun.elapsed(),
                        ));
                    }
                }
                Ok((done, pending.map(|answer| (slot, answer))))
            })
            .collect();
        let (mut forward, mut reverse, mut settled_all) = (0, 0, 0_u64);
        let (mut forward_time, mut reverse_time) = (Duration::ZERO, Duration::ZERO);
        let mut pending = Vec::new();
        for result in found {
            let (routes_found, answer) = result?;
            pending.extend(answer);
            for (usual, routes, settled, spent) in routes_found {
                if usual.2 {
                    reverse += 1;
                    reverse_time += spent;
                } else {
                    forward += 1;
                    forward_time += spent;
                }
                settled_all += settled as u64;
                self.store.put_usual(usual, Arc::new(routes));
            }
        }
        // The existing store installs successful searches in item order even
        // if a later item fails. Publish the reach answers only after all succeed.
        self.pending.extend(pending);
        let spent = started.elapsed();
        self.note(|counts| {
            counts.forward += forward;
            counts.reverse += reverse;
            counts.settled += settled_all;
            counts.forward_time += forward_time;
            counts.reverse_time += reverse_time;
            counts.prepares += 1;
            counts.prepare_time += spent;
        });
        Ok(())
    }

    /// The search of a home for a kind and direction: held by the store (prepared), or worked now for this home alone.
    fn routes_of(
        &mut self,
        home: &str,
        key: &Key,
        party: &Party,
        backward: bool,
    ) -> Result<Arc<Routes>, String> {
        let usual: UsualKey = (home.to_owned(), key.clone(), backward);
        if let Some(routes) = self.store.usual(&usual) {
            return Ok(Arc::clone(routes));
        }
        let graph = self.graph(key, party)?;
        let node = self.node(home)?;
        let began = Instant::now();
        let goals = Self::goals_of(&graph, node, self.neighbourhood(home))?;
        let (routes, settled) =
            Self::search_home(&graph, node, &goals[usize::from(backward)], backward)?;
        let spent = began.elapsed();
        self.note(|counts| {
            if backward {
                counts.reverse += 1;
                counts.reverse_time += spent;
            } else {
                counts.forward += 1;
                counts.forward_time += spent;
            }
            counts.settled += settled as u64;
        });
        let routes = Arc::new(routes);
        self.store.put_usual(usual, Arc::clone(&routes));
        Ok(routes)
    }

    /// The least stored whole seconds, centre to centre and untrimmed, of the usual routes of one party's kinds of travel between `home`
    /// and `other`: out (from `home`), or back (into `home`). `None` when no kind of the party has a route, or `other` is not a place of
    /// the network (CK-478 rule 8's `S`).
    fn stored_seconds(
        &mut self,
        home: &str,
        other: &str,
        party: &Party,
        backward: bool,
    ) -> Result<Option<u128>, String> {
        let Ok(node) = self.node(other) else {
            return Ok(None);
        };
        let mut least: Option<u128> = None;
        for key in self.party_keys(party) {
            let routes = self.routes_of(home, &key, party, backward)?;
            if let Some(seconds) = routes.seconds(node) {
                least = Some(least.map_or(seconds, |most| most.min(seconds)));
            }
        }
        Ok(least)
    }

    /// Trims the route a search gives for `to` to the visiting radius of its two places: the clipped way, with its geometry frozen or
    /// not. The same itinerary is clipped once whatever kind found it.
    #[expect(
        clippy::too_many_arguments,
        reason = "A way is named by its two places, its search, its kind, its direction, whether it is frozen and whether its caches are kept."
    )]
    fn trim(
        &mut self,
        routes: &Routes,
        home: &str,
        other: &str,
        party: &Party,
        key: &Key,
        backward: bool,
        geometry: bool,
        keep: bool,
    ) -> Result<Journey, String> {
        let (home_node, other_node) = (self.node(home)?, self.node(other)?);
        let path = routes.to(other_node).ok_or("no route")?;
        let modes = (key.2.land != 0, key.2.water != 0);
        let clip: ClippedKey = (
            (party.profile.clone(), party.boat_only, modes.0, modes.1),
            home.to_owned(),
            other.to_owned(),
            !backward,
            geometry,
            routes.stable_edges(path),
        );
        if let Some(known) = self.clipped.get(&clip) {
            return Ok(known.clone());
        }
        // The cut does not depend on the geometry: a way evaluated and then frozen is cut once.
        let mut cut_key = clip.clone();
        cut_key.4 = false;
        let cut = self.cuts.get(&cut_key).cloned();
        let base = self.base(party)?;
        self.graph(key, party)?;
        let (from, to) = if backward {
            (other_node, home_node)
        } else {
            (home_node, other_node)
        };
        let builder = JourneyBuilder::with_planner(
            &self.network.scenario,
            &self.network.rules,
            &base,
            &self.planners[key],
            &self.states,
            self.network.radius_m,
            Some(&self.tables),
        );
        let began = Instant::now();
        self.note(|counts| counts.cut_calls += 1);
        let (journey, made) =
            builder.way_cut(routes, from, to, backward, geometry, cut.as_ref())?;
        let spent = began.elapsed();
        let cut_before = cut.is_some();
        self.note(|counts| {
            // A way made again from the cut it already has is not a trim: nothing is cut.
            counts.clips += u64::from(!cut_before);
            counts.clip_time += spent;
        });
        let built = Journey {
            legs: journey.legs,
            arrival: journey.arrival,
        };
        // A temporary route is its caller's and is kept only by the store's handle: nothing of it stays in the caches of the usual routes.
        if keep {
            self.cuts.insert(cut_key, made);
            self.clipped.insert(clip, built.clone());
        }
        Ok(built)
    }

    /// One way of a trip, with its geometry frozen or not, read from the store: `None` when `other` is beyond the neighbourhood of
    /// `home` or the network does not join the two for the kind. The trim is made the first time the way is asked for.
    fn way(
        &mut self,
        home: &str,
        other: &str,
        party: &Party,
        paces: Paces,
        way: Way,
        geometry: bool,
    ) -> Result<Option<Journey>, String> {
        let key: Key = (party.profile.clone(), party.boat_only, paces);
        let backward = way == Way::Back;
        let asked: TrimKey = (
            home.to_owned(),
            other.to_owned(),
            key.clone(),
            !backward,
            geometry,
        );
        let began = Instant::now();
        if let Some(found) = self.store.trimmed(&asked) {
            let found = found.clone();
            self.note(|counts| counts.journeys += 1);
            return match found {
                Trim::Route(journey) => Ok(Some(journey)),
                Trim::NoRoute => Ok(None),
                Trim::WithinRadius => Err(super::expedition_route::WITHIN_RADIUS.to_owned()),
            };
        }
        // A place beyond the neighbourhood is not a destination of this home (CK-478 rule 4).
        let found = if self
            .neighbourhood(home)
            .iter()
            .any(|(name, _)| name == other)
        {
            let routes = self.routes_of(home, &key, party, backward)?;
            if routes.to(self.node(other)?).is_some() {
                match self.trim(&routes, home, other, party, &key, backward, geometry, true) {
                    Ok(journey) => Trim::Route(journey),
                    // A route wholly inside the radius of its first place is kept as that, so that the cut is not asked again.
                    Err(problem) if problem == super::expedition_route::WITHIN_RADIUS => {
                        Trim::WithinRadius
                    }
                    Err(problem) => return Err(problem),
                }
            } else {
                Trim::NoRoute
            }
        } else {
            Trim::NoRoute
        };
        let spent = began.elapsed();
        self.note(|counts| {
            counts.journeys += 1;
            counts.journey_time += spent;
        });
        self.store.put_trimmed(asked, found.clone());
        match found {
            Trim::Route(journey) => Ok(Some(journey)),
            Trim::NoRoute => Ok(None),
            Trim::WithinRadius => Err(super::expedition_route::WITHIN_RADIUS.to_owned()),
        }
    }
}

/// The cut-off of the opening's nearness in whole seconds (CK-478 rule 8): `ceil(hours x 3600) + margin_hours x 3600`. A way whose stored
/// seconds are over it is left out; one of exactly that many is kept. `None` for hours below nothing.
fn nearness_cutoff_seconds(hours: &ExactRatio, margin_hours: u64) -> Option<u128> {
    let seconds = u128::try_from((hours * ExactRatio::from(3600)).ceil().to_integer()).ok()?;
    Some(seconds + u128::from(margin_hours) * 3600)
}

/// The temporary routes the store gives a caller (CK-478 rule 3); the game has no caller yet.
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "Temporary routes have no caller yet (CK-478 rule 3; the military design's); the cases read the store"
    )
)]
impl NetworkWays {
    /// A route held for a caller until it is given up (CK-478 rule 3): the quickest way from `from` to `to` for a kind of travel, chosen
    /// as a usual route is and trimmed to the visiting radius of its two places. It is worked out now and stays as it was, through any
    /// working again of the usual routes, until [`Self::give_up`]; it is not saved. `None` when the network does not join the places.
    ///
    /// # Errors
    /// A message when a place is not on the network or the way cannot be placed.
    pub(crate) fn temporary_route(
        &mut self,
        from: &str,
        to: &str,
        party: &Party,
        modes: Modes,
    ) -> Result<Option<Temporary>, String> {
        let key: Key = (party.profile.clone(), party.boat_only, modes.usual_paces());
        let graph = self.graph(&key, party)?;
        let (start, end) = (self.node(from)?, self.node(to)?);
        let routes = TransitionGraph::forward_seconds(&graph, start, &[end])?;
        if routes.to(end).is_none() {
            return Ok(None);
        }
        let journey = match self.trim(&routes, from, to, party, &key, false, false, false) {
            Ok(journey) => journey,
            Err(problem) if problem == super::expedition_route::WITHIN_RADIUS => return Ok(None),
            Err(problem) => return Err(problem),
        };
        Ok(Some(self.store.add_temporary(journey)))
    }

    /// A temporary route, as it was worked out, until it is given up.
    pub(crate) fn temporary(&self, handle: Temporary) -> Option<&Journey> {
        self.store.temporary(handle)
    }

    /// Gives a temporary route up: the store deletes it.
    pub(crate) fn give_up(&mut self, handle: Temporary) -> bool {
        self.store.give_up(handle)
    }

    /// The store, for the cases and the harness to read what it holds.
    pub(crate) fn store(&self) -> &RouteStore {
        &self.store
    }

    /// The places of the network and their nodes, in the network's order, for the cases.
    pub(crate) fn places(&self) -> &[(String, u64)] {
        &self.places
    }

    /// The stretches' states the routes are worked for, for the cases that read which game's routes the store holds.
    pub(crate) fn way_states(&self) -> &BTreeMap<u64, WayState> {
        &self.states
    }
}

impl Ways for NetworkWays {
    fn neighbours(&self, a: &str, b: &str) -> bool {
        self.network
            .neighbours
            .get(a)
            .is_some_and(|list| list.iter().any(|other| other.id == b))
    }

    fn destinations(&mut self, home: &str, party: &Party) -> Result<Vec<String>, String> {
        // The places of the neighbourhood that the network joins to home both ways. Reachability does not depend on the pace or on the
        // times at all: a place is reached when a chain of edges leads to it, forward from home and into it from the place, which a
        // walk over the edges finds, and a kind that travels on every mode reaches the most.
        let key: Key = (
            party.profile.clone(),
            party.boat_only,
            Modes::BOTH.usual_paces(),
        );
        let slot = (home.to_owned(), key.clone());
        if let Some(found) = self.reached.get(&slot) {
            return Ok(found.clone());
        }
        let graph = self.graph(&key, party)?;
        let near = self.neighbourhood(home).to_vec();
        let node = self.node(home)?;
        let linked = if let Some(pending) = self
            .pending
            .get(&slot)
            .filter(|answer| answer.matches(node, near.len()))
        {
            pending.linked()
        } else {
            let nodes: Vec<u64> = near.iter().map(|(_, node)| *node).collect();
            graph.connected(node, &nodes)?
        };
        let kept: BTreeSet<&str> = near
            .iter()
            .zip(linked)
            .filter(|(_, linked)| *linked)
            .map(|((name, _), _)| name.as_str())
            .collect();
        let found: Vec<String> = self
            .places
            .iter()
            .filter(|(name, _)| kept.contains(name.as_str()))
            .map(|(name, _)| name.clone())
            .collect();
        self.pending.remove(&slot);
        self.reached.insert(slot, found.clone());
        Ok(found)
    }

    /// The first filter of a look (CK-487 rule 4) and then its quick first test (CK-478 rule 8): of the places the network joins to `home`
    /// both ways, those within the limit's distance of it whose stored round trip
    /// fits the limit with the margin at the fastest pace, in whole numbers: `(S(home, place) + S(place, home)) x 1000 <=
    /// (limit + screen_margin_hours) x 3600 x U`. No way is trimmed for it.
    fn candidates(
        &mut self,
        home: &str,
        party: &Party,
        fastest: Paces,
        limit_hours: u64,
    ) -> Result<Option<Vec<String>>, String> {
        let allowed = (u128::from(limit_hours)
            + u128::from(self.network.rules.screen_margin_hours))
            * 3600
            * u128::from(fastest.land.max(fastest.water));
        // The first filter (CK-487 rule 4): the places within the limit's distance of home, then the quick test on those.
        let within_m = self.network.reach.limit_m(limit_hours);
        let mut kept = Vec::new();
        for place in self.destinations(home, party)? {
            let near = self
                .near_m
                .get(&(home.to_owned(), place.clone()))
                .is_some_and(|metres| u64::from(*metres) <= within_m);
            if !near {
                continue;
            }
            let out = self.stored_seconds(home, &place, party, false)?;
            let back = self.stored_seconds(home, &place, party, true)?;
            if let (Some(out), Some(back)) = (out, back)
                && out.saturating_add(back).saturating_mul(1000) <= allowed
            {
                kept.push(place);
            }
        }
        Ok(Some(kept))
    }

    /// The quick first test of the opening's nearness (CK-478 rule 8): a party's way out to `other` is left out, and not trimmed, when its
    /// stored seconds are over `ceil(hours x 3600) + screen_margin_hours x 3600`. A party with no way out is not left out (it gives
    /// nothing when its way is asked for).
    fn farther_than(
        &mut self,
        home: &str,
        other: &str,
        party: &Party,
        hours: &ExactRatio,
    ) -> Result<bool, String> {
        let Some(seconds) = self.stored_seconds(home, other, party, false)? else {
            return Ok(false);
        };
        Ok(
            nearness_cutoff_seconds(hours, self.network.rules.screen_margin_hours)
                .is_some_and(|cutoff| seconds > cutoff),
        )
    }

    fn journey(
        &mut self,
        home: &str,
        other: &str,
        party: &Party,
        modes: Modes,
        way: Way,
    ) -> Result<Option<Journey>, String> {
        self.way(home, other, party, modes.usual_paces(), way, false)
    }

    fn concurrent_journey(&mut self) -> Option<ConcurrentJourney<'_>> {
        let ways = std::sync::Mutex::new(self);
        Some(Box::new(move |home, other, party, modes, way| {
            ways.lock()
                .map_err(|_| "trade network lock poisoned".to_owned())?
                .journey(home, other, party, modes, way)
        }))
    }

    fn freeze(
        &mut self,
        home: &str,
        other: &str,
        party: &Party,
        modes: Modes,
        way: Way,
    ) -> Result<Option<Journey>, String> {
        self.way(home, other, party, modes.usual_paces(), way, true)
    }

    fn clipped_hours(
        &mut self,
        home: &str,
        other: &str,
        party: &Party,
    ) -> Result<Option<ExactRatio>, String> {
        let paces = Paces::uniform(1000);
        match self.way(home, other, party, paces, Way::Out, false) {
            Ok(journey) => Ok(journey.map(|journey| journey.hours(paces))),
            // A way that never leaves the radius of home is a valid way of no time (the expedition chooser keeps neighbours away from
            // it; the opening's nearness does not).
            Err(problem) if problem == super::expedition_route::WITHIN_RADIUS => {
                Ok(Some(ExactRatio::ZERO))
            }
            Err(problem) => Err(problem),
        }
    }

    /// An island place is one the network gives an access entry, offshore at all tides or at high tide (CK-434, the designer): it is
    /// reached only by water. The entries include the lough islands, which have a barge landing and so are given a barge first.
    fn island(&self, place: &str) -> bool {
        self.network
            .scenario
            .network
            .as_ref()
            .is_some_and(|network| network.access.iter().any(|access| access.place == place))
    }
}

#[cfg(test)]
#[path = "trade_ways_store_tests.rs"]
mod store_tests;

#[cfg(test)]
mod tests {
    use std::fmt::Write as _;

    use ck_sim::exact_ratio::ExactRatio;

    use super::*;

    /// The shipped scenario, travel rules and the starting state of every stretch.
    fn world() -> (ck_map::Scenario, TravelRules, BTreeMap<u64, WayState>) {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let scenario = ck_map::load_scenario(root.join("assets/scenarios/ireland-768")).unwrap();
        let rules = TravelRules::parse(
            &std::fs::read_to_string(root.join("assets/game/travel.toml")).unwrap(),
        )
        .unwrap();
        let states = super::super::travel::current_way_states(&super::super::stretch::starting(
            scenario.network.as_ref(),
        ));
        (scenario, rules, states)
    }

    /// The reach of the cases that do not work it out from limits: wide enough for every pair of the shipped scenario and the fixture, at the
    /// top speed the rules give (CK-487).
    fn wide(rules: &TravelRules) -> Reach {
        Reach::fixed(rules.top_speed_mh(1300, 1000), 2000, Some(250_000))
    }

    fn network_ways() -> (NetworkWays, SearchWatch, BTreeMap<u64, WayState>) {
        let (scenario, rules, states) = world();
        let neighbours = super::super::setup::trade_neighbours(&scenario, 2_000);
        let network = Arc::new(TradeNetwork {
            reach: wide(&rules),
            scenario,
            rules,
            neighbours,
            radius_m: 2000,
        });
        let watch = SearchWatch::default();
        let mut ways = NetworkWays::new(network, Some(Arc::clone(&watch)));
        ways.begin(states.clone()).unwrap();
        (ways, watch, states)
    }

    fn party(profile: &str, boat_only: bool) -> Party {
        Party {
            profile: profile.to_owned(),
            boat_only,
        }
    }

    /// A cart's pace: on land, with no way by water.
    fn on_land(pace: u32) -> Paces {
        Paces {
            land: pace,
            water: 0,
        }
    }

    fn hours(journey: &Journey, pace: u32) -> ExactRatio {
        journey
            .legs
            .iter()
            .fold(ExactRatio::ZERO, |sum, leg| sum + leg.hours(pace))
    }

    /// CK-434: the opening's two questions of the network. An island is a place with an `[[access]]` entry, and the clipped hours of a way
    /// are the hours of its clipped legs, with a way that never leaves the radius of home a way of no time rather than an error.
    #[test]
    fn islands_are_the_places_with_an_access_entry_and_the_clipped_hours_of_a_near_producer_are_no_error()
     {
        let (mut ways, _, _) = network_ways();
        assert!(ways.island("inishmacsaint"), "an offshore place");
        assert!(!ways.island("tara"), "a place on the mainland");
        let cart = party("cart", false);
        let hours_to =
            |ways: &mut NetworkWays, other: &str| ways.clipped_hours("tara", other, &cart).unwrap();
        let journey = ways
            .journey("tara", "armagh", &cart, Modes::BOTH, Way::Out)
            .unwrap()
            .unwrap();
        assert_eq!(
            hours_to(&mut ways, "armagh"),
            Some(journey.hours(Paces::uniform(1000))),
            "the hours of the clipped legs"
        );
        // Every pair of neighbour places, which lie under 4 km apart and may lie within the radius of each other, has an answer.
        let pairs: Vec<(String, String)> = ways
            .network
            .neighbours
            .iter()
            .flat_map(|(from, near)| {
                near.iter()
                    .map(move |other| (from.clone(), other.id.clone()))
            })
            .take(8)
            .collect();
        assert!(!pairs.is_empty());
        for (from, other) in pairs {
            let found = ways.clipped_hours(&from, &other, &cart);
            assert!(found.is_ok(), "{from} to {other}: {found:?}");
        }
    }

    /// CK-492: Inisfallen and the Loch Léin seat lie under 4 km apart with water between them. They are no longer neighbours, so each
    /// is a destination the other's look can name: the look takes the places the network joins to home that are not neighbours, and the
    /// shipped barge way (CK-489) reaches each from the other.
    #[test]
    fn inisfallen_and_the_loch_lein_seat_are_destinations_of_each_other_s_look() {
        let (mut ways, _, _) = network_ways();
        for (home, other) in [("inisfallen", "locha_lein"), ("locha_lein", "inisfallen")] {
            assert!(!ways.neighbours(home, other), "{home} and {other}");
            let barge = party("barge", false);
            let reached = ways.destinations(home, &barge).unwrap();
            assert!(
                reached.iter().any(|place| place == other),
                "{home}: {reached:?}"
            );
        }
        // A pair joined by land is still a neighbour, and so no destination of the look.
        let (from, near) = ways
            .network
            .neighbours
            .iter()
            .find_map(|(from, near)| near.first().map(|other| (from.clone(), other.id.clone())))
            .expect("a neighbour pair");
        assert!(ways.neighbours(&from, &near));
        assert!(ways.neighbours(&near, &from));
    }

    /// CK-492 (review 1): the actual look, not graph reachability. A trader with a barge at one of Inisfallen and the Loch Léin seat, who
    /// wants fish and holds barley the other place's monks want, chooses a trip to the other over the shipped network with the real
    /// neighbour table, in both directions: the pair is no longer screened out as neighbours, and the quick test and the time limit
    /// let the barge way through.
    #[test]
    fn the_actual_look_of_each_of_inisfallen_and_the_loch_lein_seat_chooses_a_trip_to_the_other() {
        let (scenario, rules, states) = world();
        let neighbours = super::super::setup::trade_neighbours(&scenario, 2_000);
        let mut economy = ck_economy::fixtures::rules_with(&["simple_barge"]);
        economy.expedition.foot_people = 0;
        economy
            .expedition
            .limit_hours
            .insert("peasant".to_owned(), 168);
        let date = ck_sim::Date {
            year: 768,
            month: 3,
            day: 10,
            hour: 2,
        };
        for (home_id, other_id) in [("locha_lein", "inisfallen"), ("inisfallen", "locha_lein")] {
            let state = ck_economy::fixtures::world(vec![
                ck_economy::fixtures::home_place(&economy, home_id, 40, 40),
                ck_economy::fixtures::dest_place(&economy, other_id, 100, 100),
            ]);
            let network = Arc::new(TradeNetwork {
                reach: wide(&rules),
                scenario: scenario.clone(),
                rules: rules.clone(),
                neighbours: neighbours.clone(),
                radius_m: 2000,
            });
            let mut ways = NetworkWays::new(network, None);
            ways.begin(states.clone()).unwrap();
            assert!(!ways.neighbours(home_id, other_id), "{home_id}, {other_id}");
            let plan = look_with(&mut ways, &economy, &state, date)
                .unwrap_or_else(|| panic!("the look at {home_id} chooses no trip"));
            assert_eq!(
                plan.destination, 1,
                "the look at {home_id} names {other_id}"
            );
            // The control: with the table of straight-line neighbours the pair is screened out and the same look chooses no trip.
            let straight = Arc::new(TradeNetwork {
                reach: wide(&rules),
                scenario: scenario.clone(),
                rules: rules.clone(),
                neighbours: super::super::setup::marriage_reach(&scenario, 3_999),
                radius_m: 2000,
            });
            let mut screened = NetworkWays::new(straight, None);
            screened.begin(states.clone()).unwrap();
            assert!(screened.neighbours(home_id, other_id));
            assert!(
                look_with(&mut screened, &economy, &state, date).is_none(),
                "the pair as neighbours is no destination: {home_id}"
            );
        }
    }

    /// The reverse search gives a place's time home exactly as a forward search from that place does (itineraries may differ only
    /// among ways of equal time and legs, which the search's own fixed rule tells apart), for every kind of party the plans use.
    #[test]
    fn the_reverse_search_takes_the_time_a_forward_search_from_the_destination_takes() {
        let (scenario, rules, states) = world();
        let n = scenario.network.as_ref().unwrap();
        let home = n.place_node("tara").unwrap().id;
        let places: Vec<u64> = n
            .nodes
            .iter()
            .filter(|node| node.kind == ck_map::LandNodeKind::Place)
            .map(|node| node.id)
            .step_by(7)
            .collect();
        assert!(places.len() >= 10);
        for (name, boat_only) in [
            ("cart", false),
            ("barge", false),
            ("currach", false),
            ("currach", true),
        ] {
            let mut profile = rules.profiles[name].clone();
            if boat_only {
                profile.path = None;
                profile.road = None;
            }
            let planner = TravelPlanner::new(&scenario, &profile, &rules).unwrap();
            let reverse = planner.routes_to(&scenario, &states, home).unwrap();
            let mut reached = 0;
            for place in &places {
                let forward = planner.routes_from(&scenario, &states, *place).unwrap();
                let (back, answer) = (
                    forward.to(home).map(|path| path.hours.clone()),
                    reverse.to(*place).map(|path| path.hours.clone()),
                );
                assert_eq!(
                    back, answer,
                    "{name} boat-only {boat_only}: place {place} to tara"
                );
                // The itinerary has the legs a forward search from the place gives, in the order travelled (ways of equal time and equal
                // legs may differ in the water steps between: the reverse search's own fixed rule chooses among them, and what it chooses
                // is the way evaluated and frozen).
                assert_eq!(
                    forward.to(home).map(|path| path.legs.clone()),
                    reverse.to(*place).map(|path| path.legs.clone()),
                    "{name}: place {place} to tara has the forward search's legs"
                );
                if let Some(path) = reverse.to(*place) {
                    reached += 1;
                    // Its itinerary is in travel order: it expands to legs from the place to home, and they take the path's time.
                    let trip = reverse
                        .itinerary(&scenario, planner.ways(), *place, &rules)
                        .unwrap_or_else(|| panic!("{name}: an itinerary from {place}"));
                    let total = trip
                        .iter()
                        .fold(ExactRatio::ZERO, |sum, leg| sum + &leg.hours);
                    assert_eq!(total, path.hours, "{name}: the legs add up to the path");
                }
            }
            assert!(reached > 0 || boat_only, "{name} reaches something");
        }
    }

    /// The fastest a plan is timed at in these cases: the covered wagon's land pace (1300 per mille) and walking pace on water.
    fn fastest() -> Paces {
        Paces {
            land: 1300,
            water: 1000,
        }
    }

    /// The clipped round trip of a place at paces, the hours of its two ways, or `None` when it has no way (a neighbour, or no road): the
    /// usual routes of the kind of travel the paces allow (CK-465), each leg at the pace of its own mode. A route with a leg of a mode that
    /// has no pace gives none, as the chooser gives no way for a load that cannot travel it.
    fn round_trip(
        ways: &mut NetworkWays,
        home: &str,
        other: &str,
        party: &Party,
        paces: Paces,
    ) -> Option<ExactRatio> {
        let modes = Modes {
            land: paces.land != 0,
            water: paces.water != 0,
        };
        let out = ways.journey(home, other, party, modes, Way::Out).ok()??;
        let back = ways.journey(home, other, party, modes, Way::Back).ok()??;
        if out
            .legs
            .iter()
            .chain(&back.legs)
            .any(|leg| paces.on(leg.mode) == 0)
        {
            return None;
        }
        Some(out.hours(paces) + back.hours(paces))
    }

    /// CK-465 rule 3: a load changes the hours of a route and never which route it is. Clonmacnoise to Lusk is a pair the accepted search
    /// gives one way at a slow pace and another at a fast pace (the case asserts it, so the pair is known to tell them apart). Both parties
    /// are given the usual route, the way at walking pace, and each one's hours are that route's at its own pace.
    #[test]
    fn a_load_changes_the_hours_of_the_usual_route_and_never_which_route_it_is() {
        let (mut ways, _, _) = network_ways();
        let cart = party("cart", false);
        let (home, other) = ("clonmacnoise", "lusk");
        let (slow, fast) = (on_land(300), on_land(1300));
        let at = |ways: &mut NetworkWays, paces: Paces| {
            ways.way(home, other, &cart, paces, Way::Out, false)
                .unwrap()
                .expect("a way")
        };
        let (at_slow, at_fast) = (at(&mut ways, slow), at(&mut ways, fast));
        assert_ne!(
            at_slow.legs, at_fast.legs,
            "the search at a slow pace and the search at a fast pace take different ways"
        );
        let walking = at(&mut ways, on_land(1000));
        let usual = |ways: &mut NetworkWays| {
            ways.journey(home, other, &cart, Modes::LAND, Way::Out)
                .unwrap()
                .expect("a usual route")
        };
        let (for_the_slow_load, for_the_fast_load) = (usual(&mut ways), usual(&mut ways));
        assert_eq!(for_the_slow_load, for_the_fast_load, "one route for both");
        assert_eq!(
            for_the_slow_load.legs, walking.legs,
            "the usual route is the way at walking pace"
        );
        assert_eq!(
            for_the_slow_load.hours(slow),
            hours(&for_the_slow_load, 300)
        );
        assert_eq!(
            for_the_fast_load.hours(fast),
            hours(&for_the_fast_load, 1300)
        );
        assert!(
            for_the_slow_load.hours(slow) > for_the_fast_load.hours(fast),
            "the slow load takes longer on the same route"
        );
        // The change the owner agreed to: the search that followed the load found a way at least as quick at the load's own pace.
        assert!(at_slow.hours(slow) <= for_the_slow_load.hours(slow));
    }

    /// CK-465 rule 5: a usual route is kept while no stretch changes and dropped when one does. With the roads' condition lowered, some
    /// pair is given another route, and it is the route a network built afresh on the new states gives.
    #[test]
    fn a_stretch_that_changes_gives_the_next_request_the_other_route() {
        let (mut ways, _, states) = network_ways();
        let cart = party("cart", false);
        let mut worn = states.clone();
        for way in worn.values_mut().filter(|way| way.road) {
            way.condition = 300;
        }
        let fresh = |states: &BTreeMap<u64, WayState>| {
            let (mut plain, _, _) = network_ways();
            plain.begin(states.clone()).unwrap();
            plain
        };
        let mut found = None;
        let mut before = fresh(&states);
        let mut after = fresh(&worn);
        'search: for home in ["tara", "clonmacnoise", "armagh"] {
            for place in before.destinations(home, &cart).unwrap() {
                let one = before
                    .journey(home, &place, &cart, Modes::LAND, Way::Out)
                    .unwrap();
                let other = after
                    .journey(home, &place, &cart, Modes::LAND, Way::Out)
                    .unwrap();
                if let (Some(one), Some(other)) = (one, other)
                    && one.legs != other.legs
                {
                    found = Some((home, place, one, other));
                    break 'search;
                }
            }
        }
        let (home, place, one, other) = found.expect("a pair whose usual route the wear changes");
        // The network that has kept the route is given the new states: the next request is given the other route, as a fresh network gives it.
        let kept = ways
            .journey(home, &place, &cart, Modes::LAND, Way::Out)
            .unwrap()
            .unwrap();
        assert_eq!(
            kept, one,
            "the route kept while the stretches are as they were"
        );
        ways.begin(worn).unwrap();
        let next = ways
            .journey(home, &place, &cart, Modes::LAND, Way::Out)
            .unwrap()
            .unwrap();
        assert_eq!(next, other, "the next request is given the other route");
        assert_ne!(next.legs, kept.legs);
    }

    #[test]
    fn the_clipped_way_out_and_back_is_the_quickest_way_less_the_visiting_radius_at_each_end() {
        let (mut ways, _, _) = network_ways();
        let cart = party("cart", false);
        let out = ways
            .journey("tara", "clonmacnoise", &cart, Modes::LAND, Way::Out)
            .unwrap()
            .expect("a way out");
        let back = ways
            .journey("tara", "clonmacnoise", &cart, Modes::LAND, Way::Back)
            .unwrap()
            .expect("a way back");
        // The unclipped trips: centre to centre, by a forward search from each end.
        let (scenario, rules, states) = world();
        let n = scenario.network.as_ref().unwrap();
        let planner = TravelPlanner::new(&scenario, &rules.profiles["cart"], &rules).unwrap();
        let (a, b) = (
            n.place_node("tara").unwrap().id,
            n.place_node("clonmacnoise").unwrap().id,
        );
        let centre_out = planner
            .routes_from(&scenario, &states, a)
            .unwrap()
            .to(b)
            .unwrap()
            .hours
            .clone();
        let centre_back = planner
            .routes_from(&scenario, &states, b)
            .unwrap()
            .to(a)
            .unwrap()
            .hours
            .clone();
        assert!(
            hours(&out, 1000) < centre_out,
            "clipped out is shorter than centre to centre"
        );
        assert!(hours(&back, 1000) < centre_back, "so is the way back");
        // The reverse search gives the way back its own direction's time: the same as a forward search from the destination, less the
        // clip (which is the same two ends' radius).
        assert!(hours(&back, 1000) > ExactRatio::ZERO);
        // Places with no way between them for a party have none, which is not an error.
        let island = ways
            .journey("tara", "killeany", &cart, Modes::LAND, Way::Out)
            .unwrap();
        assert!(island.is_none(), "a cart cannot reach an island");
    }

    /// A party with a pace on each mode searches with the land speeds scaled by its land pace and the water speeds by its water pace,
    /// and a mode it has no pace on is left out of the search.
    #[test]
    fn the_effective_profile_scales_each_mode_by_its_own_pace_and_drops_a_mode_with_none() {
        let (_, rules, _) = world();
        let base = rules.profiles.get("currach").expect("the currach profile");
        let scaled = scaled_by_mode(
            base,
            Paces {
                land: 500,
                water: 1000,
            },
        );
        let half = |speed: u64| (speed * 500 / 1000).max(1);
        assert_eq!(scaled.path, base.path.map(|speeds| speeds.map(half)));
        assert_eq!(scaled.river, base.river, "a water speed at the water pace");
        assert_eq!(scaled.sea, base.sea);
        let on_water = scaled_by_mode(
            base,
            Paces {
                land: 0,
                water: 800,
            },
        );
        assert!(on_water.path.is_none() && on_water.road.is_none());
        assert!(on_water.river.is_some() || on_water.sea.is_some() || on_water.lough.is_some());
        let on_land = scaled_by_mode(
            base,
            Paces {
                land: 800,
                water: 0,
            },
        );
        assert!(on_land.river.is_none() && on_land.lough.is_none() && on_land.sea.is_none());
        assert!(on_land.path.is_some());
    }

    /// The fixture network (places a to e, an isle and a shore, with a travel profile for each kind of party).
    fn fixture() -> (ck_map::Scenario, TravelRules, BTreeMap<u64, WayState>) {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let scenario =
            ck_map::load_scenario(root.join("crates/map/tests/network/scenarios/fixture")).unwrap();
        let rules = TravelRules::parse(
            &std::fs::read_to_string(root.join("assets/game/travel.toml")).unwrap(),
        )
        .unwrap();
        let states = super::super::travel::current_way_states(&super::super::stretch::starting(
            scenario.network.as_ref(),
        ));
        (scenario, rules, states)
    }

    /// CK-433 spec 12 part D: a strait drawn across 300 km of map with a stored length of 8 km is crossed in the time its stored length
    /// takes, which is far under the 168-hour limit (at most 41 hours): the way is found with no cut-off on the distance a screen
    /// would have read off the drawing.
    #[test]
    fn a_strait_drawn_300_km_across_with_a_stored_length_of_8_km_takes_the_time_its_stored_length_takes()
     {
        let (mut scenario, rules, states) = fixture();
        let network = scenario.network.as_mut().unwrap();
        network.straits[0].length_m = 8000;
        // Node 7, the landing, is drawn 358 cells (839 m each, about 300 km) east of the isle's node 6.
        let landing = network.nodes.iter_mut().find(|node| node.id == 7).unwrap();
        landing.cell[0] += 358;
        let drawn = {
            let place = network.nodes.iter().find(|node| node.id == 6).unwrap().cell;
            let landing = network.nodes.iter().find(|node| node.id == 7).unwrap().cell;
            let (dx, dy) = (
                f64::from(landing[0] - place[0]),
                f64::from(landing[1] - place[1]),
            );
            dx.hypot(dy) * ck_map::CELL_METRES
        };
        assert!((299_000.0..=301_000.0).contains(&drawn), "{drawn} m");
        let ways = super::super::travel::measure_ways(&scenario, &rules).unwrap();
        let mut boat = rules.profiles["currach"].clone();
        boat.path = None;
        boat.road = None;
        let routes =
            super::super::travel::routes_from(&scenario, &ways, &states, &boat, &rules, 6).unwrap();
        let path = routes.to(7).expect("the strait is crossed");
        let limit = ExactRatio::from(41);
        assert!(path.hours <= limit, "{} h", path.hours);
        // The strait itself takes the time the stored 8 km takes at the currach's sea speed, not 300 km's.
        let trip = routes.itinerary(&scenario, &ways, 7, &rules).unwrap();
        assert_eq!(trip.len(), 3, "a transfer at either end");
        let sea = ExactRatio::from(8000) / ExactRatio::from_integer(boat.sea.unwrap().into());
        assert!(
            trip[1].hours >= sea,
            "the strait takes at least its stored length"
        );
        assert!(trip[1].hours < ExactRatio::from(41), "{}", trip[1].hours);
    }

    /// CK-433 spec 12 part D: a place whose centre-to-centre round trip is over a limit but whose clipped trip (2 km off each end, both
    /// ways) is within it is given to the look, and the way it is given is the clipped one: the search has no cut-off, and the hours it
    /// returns are the clipped trip's, which fit the limit the centre-to-centre trip does not.
    #[test]
    fn a_place_whose_centre_to_centre_round_trip_is_over_the_limit_is_given_with_its_clipped_trip_within_it()
     {
        let (scenario, rules, states) = fixture();
        let neighbours = BTreeMap::new();
        let (a, b) = (
            scenario
                .network
                .as_ref()
                .unwrap()
                .place_node("a")
                .unwrap()
                .id,
            scenario
                .network
                .as_ref()
                .unwrap()
                .place_node("b")
                .unwrap()
                .id,
        );
        let cart = rules.profiles["cart"].clone();
        let planner = TravelPlanner::new(&scenario, &cart, &rules).unwrap();
        let out = planner.routes_from(&scenario, &states, a).unwrap();
        let back = planner.routes_to(&scenario, &states, a).unwrap();
        let centre = &out.to(b).unwrap().hours + &back.to(b).unwrap().hours;
        let network = Arc::new(TradeNetwork {
            reach: wide(&rules),
            scenario,
            rules,
            neighbours,
            radius_m: 2000,
        });
        let mut ways = NetworkWays::new(network, None);
        ways.begin(states).unwrap();
        let party = party("cart", false);
        // The usual route on land: walking pace, as a look's first search is.
        let pace = Modes::LAND;
        assert!(
            ways.destinations("a", &party)
                .unwrap()
                .contains(&"b".to_owned()),
            "no cut-off on the time a place is from home"
        );
        let clipped = ways
            .journey("a", "b", &party, pace, Way::Out)
            .unwrap()
            .unwrap();
        let home = ways
            .journey("a", "b", &party, pace, Way::Back)
            .unwrap()
            .unwrap();
        let round = hours(&clipped, 1000) + hours(&home, 1000);
        // A limit an hour over the clipped trip is under the centre-to-centre one (which the clipping shortens by 4 km each way).
        let limit = &round + ExactRatio::ONE;
        assert!(
            round <= limit && limit < centre,
            "{round} <= {limit} < {centre}"
        );
    }

    /// A party whose load fits only on land searches with the land half of a mixed profile: the water capability goes as a unit, so the
    /// profile is valid and a way on land is found (it used to be refused as a class without speeds).
    #[test]
    fn a_mixed_party_with_no_pace_on_water_searches_the_land_alone() {
        let (scenario, rules, states) = fixture();
        let base = rules.profiles["currach"].clone();
        let land_only = scaled_by_mode(&base, on_land(1000));
        land_only.validate().expect("a land-only profile is valid");
        assert!(land_only.water_class.is_none());
        let planner = TravelPlanner::new(&scenario, &land_only, &rules).unwrap();
        let a = scenario
            .network
            .as_ref()
            .unwrap()
            .place_node("a")
            .unwrap()
            .id;
        let b = scenario
            .network
            .as_ref()
            .unwrap()
            .place_node("b")
            .unwrap()
            .id;
        let routes = planner.routes_from(&scenario, &states, a).unwrap();
        assert!(routes.to(b).is_some(), "the way on land is found");
        // The same through the adapter, for the party of a wagon carrying a currach.
        let neighbours = BTreeMap::new();
        let network = Arc::new(TradeNetwork {
            reach: wide(&rules),
            scenario,
            rules,
            neighbours,
            radius_m: 2000,
        });
        let mut ways = NetworkWays::new(network, None);
        ways.begin(states).unwrap();
        let journey = ways
            .journey("a", "b", &party("currach", false), Modes::LAND, Way::Out)
            .unwrap();
        assert!(journey.is_some());
    }

    /// A look at `date` for the trader of place `home` over the fixture network, with `limit` hours as its pop's limit: whether it chose
    /// a trip, and the plan it chose.
    fn looks(
        scenario: &ck_map::Scenario,
        rules: &TravelRules,
        states: &BTreeMap<u64, WayState>,
        economy: &ck_economy::Rules,
        state: &ck_economy::EconomyState,
        date: ck_sim::Date,
        limit: u64,
    ) -> Option<ck_economy::Plan> {
        look_at_limit(
            &mut look_ways(scenario, rules, states),
            economy,
            state,
            date,
            limit,
        )
    }

    fn look_ways(
        scenario: &ck_map::Scenario,
        rules: &TravelRules,
        states: &BTreeMap<u64, WayState>,
    ) -> NetworkWays {
        let network = Arc::new(TradeNetwork {
            reach: wide(rules),
            scenario: scenario.clone(),
            rules: rules.clone(),
            neighbours: BTreeMap::new(),
            radius_m: 2000,
        });
        let mut ways = NetworkWays::new(network, None);
        ways.begin(states.clone()).unwrap();
        ways
    }

    fn look_at_limit(
        ways: &mut dyn Ways,
        economy: &ck_economy::Rules,
        state: &ck_economy::EconomyState,
        date: ck_sim::Date,
        limit: u64,
    ) -> Option<ck_economy::Plan> {
        let mut economy = economy.clone();
        economy
            .expedition
            .limit_hours
            .insert("peasant".to_owned(), limit);
        look_with(ways, &economy, state, date)
    }

    /// The look of `date` over `ways` for the trader of pop 0 of place 0, and the plan it chose.
    fn look_with(
        ways: &mut dyn Ways,
        economy: &ck_economy::Rules,
        state: &ck_economy::EconomyState,
        date: ck_sim::Date,
    ) -> Option<ck_economy::Plan> {
        let mut state = state.clone();
        let mut report = ck_economy::LookReport::default();
        ck_economy::run_trade_hour_with_looks(economy, &mut state, date, ways, &mut report)
            .unwrap();
        let place = &state.places[0];
        // The peasant's trip: the trader of pop 0.
        place
            .trade
            .jobs
            .iter()
            .filter(|job| job.pop == 0)
            .find_map(|job| match &job.kind {
                ck_economy::JobKind::Trade { plan } => Some((**plan).clone()),
                _ => None,
            })
            .or_else(|| {
                place
                    .trade
                    .expeditions
                    .iter()
                    .find(|expedition| expedition.trader == 0)
                    .map(|expedition| expedition.plan.clone())
            })
    }

    /// What a look froze: the routes the plans it chose carry, with the kind of travel each was asked for.
    struct Froze {
        party: Party,
        modes: Modes,
        way: Way,
        journey: Option<Journey>,
    }

    /// The screened network, recording each route frozen into a plan (the look's own choices, the way it asks for them).
    struct Spy<'a> {
        ways: &'a mut NetworkWays,
        froze: Vec<Froze>,
    }

    impl Ways for Spy<'_> {
        fn neighbours(&self, a: &str, b: &str) -> bool {
            self.ways.neighbours(a, b)
        }
        fn destinations(&mut self, home: &str, party: &Party) -> Result<Vec<String>, String> {
            self.ways.destinations(home, party)
        }
        fn candidates(
            &mut self,
            home: &str,
            party: &Party,
            fastest: Paces,
            limit_hours: u64,
        ) -> Result<Option<Vec<String>>, String> {
            self.ways.candidates(home, party, fastest, limit_hours)
        }
        fn journey(
            &mut self,
            home: &str,
            other: &str,
            party: &Party,
            modes: Modes,
            way: Way,
        ) -> Result<Option<Journey>, String> {
            self.ways.journey(home, other, party, modes, way)
        }
        fn freeze(
            &mut self,
            home: &str,
            other: &str,
            party: &Party,
            modes: Modes,
            way: Way,
        ) -> Result<Option<Journey>, String> {
            let journey = self.ways.freeze(home, other, party, modes, way)?;
            self.froze.push(Froze {
                party: party.clone(),
                modes,
                way,
                journey: journey.clone(),
            });
            Ok(journey)
        }
        fn clipped_hours(
            &mut self,
            home: &str,
            other: &str,
            party: &Party,
        ) -> Result<Option<ExactRatio>, String> {
            self.ways.clipped_hours(home, other, party)
        }
        fn farther_than(
            &mut self,
            home: &str,
            other: &str,
            party: &Party,
            hours: &ExactRatio,
        ) -> Result<bool, String> {
            self.ways.farther_than(home, other, party, hours)
        }
        fn island(&self, place: &str) -> bool {
            self.ways.island(place)
        }
    }

    /// CK-434, through the real adapter: the opening's first look of the peasant of `a` finds the trip to `b` on the fixture network, makes
    /// it a job, starts it at once (its vehicle and people are at home) part way out by its own draw, and the state it leaves is one a game
    /// at the first tick can hold. The same seed opens the same game.
    #[test]
    fn the_opening_over_the_fixture_network_starts_the_peasants_trip_part_way_out_and_the_same_seed_opens_the_same_game()
     {
        let (scenario, rules, states) = fixture();
        let mut economy = ck_economy::fixtures::rules_with(&["hand_cart"]);
        economy.expedition.looks = true;
        let network = Arc::new(TradeNetwork {
            reach: wide(&rules),
            scenario,
            rules,
            neighbours: BTreeMap::new(),
            radius_m: 2000,
        });
        let start = ck_sim::GameTime::from_date(ck_sim::Date {
            year: 768,
            month: 3,
            day: 10,
            hour: 6,
        })
        .unwrap()
        .hours();
        let open = |seed: u64| {
            let mut state = ck_economy::fixtures::world(vec![
                ck_economy::fixtures::home_place(&economy, "a", 1400, 4000),
                ck_economy::fixtures::dest_place(&economy, "b", 8000, 1500),
            ]);
            let handoff = ck_economy::fixtures::no_imports(&economy, &mut state);
            let mut ways = NetworkWays::new(Arc::clone(&network), None);
            ways.begin(states.clone()).unwrap();
            let report = ck_economy::run_opening(
                &economy,
                &mut state,
                &handoff,
                None,
                start,
                seed,
                &mut ways,
                &mut (),
            )
            .unwrap();
            (state, report)
        };
        let (state, report) = open(42);
        assert!(report.looks.jobs >= 1, "{report:?}");
        let peasant = state.places[0]
            .trade
            .expeditions
            .iter()
            .find(|expedition| expedition.trader == 0)
            .expect("the peasant's trip started at once");
        assert_eq!(peasant.plan.destination, 1, "the trip to b");
        assert!(peasant.plan.arrival.is_some(), "its way is frozen");
        assert!(peasant.left < start, "it left before the first tick");
        ck_economy::validate_trade_state_at(&economy, &state, start)
            .expect("a state the first tick can hold");
        let (again, _) = open(42);
        assert!(again == state, "the same seed, the same opening");
    }

    /// The network with its bounds left out: every place is given and every producer's way is made, as the accepted code did (CK-460's
    /// reference for the cases).
    /// The usual route's paces as the definition states them (CK-465), written out here and not taken from `Modes::usual_paces`: walking
    /// pace, 1000, on each mode the kind of travel allows and none on the others.
    fn explicit_paces(modes: Modes) -> Paces {
        Paces {
            land: if modes.land { 1000 } else { 0 },
            water: if modes.water { 1000 } else { 0 },
        }
    }

    struct Unbounded<'a>(&'a mut NetworkWays);

    impl Ways for Unbounded<'_> {
        fn neighbours(&self, a: &str, b: &str) -> bool {
            self.0.neighbours(a, b)
        }
        fn destinations(&mut self, home: &str, party: &Party) -> Result<Vec<String>, String> {
            self.0.destinations(home, party)
        }
        fn journey(
            &mut self,
            home: &str,
            other: &str,
            party: &Party,
            modes: Modes,
            way: Way,
        ) -> Result<Option<Journey>, String> {
            self.0
                .way(home, other, party, explicit_paces(modes), way, false)
        }
        fn freeze(
            &mut self,
            home: &str,
            other: &str,
            party: &Party,
            modes: Modes,
            way: Way,
        ) -> Result<Option<Journey>, String> {
            self.0
                .way(home, other, party, explicit_paces(modes), way, true)
        }
        fn clipped_hours(
            &mut self,
            home: &str,
            other: &str,
            party: &Party,
        ) -> Result<Option<ExactRatio>, String> {
            self.0.clipped_hours(home, other, party)
        }
        fn island(&self, place: &str) -> bool {
            self.0.island(place)
        }
    }

    /// A look at noon through the real adapter at a limit of 48 hours, with the cart's speeds all `speed` metres an hour: the trace of the
    /// look, so that what it chose is read as the chooser wrote it.
    fn traced_look_at_48(speed: u64) -> String {
        traced_look_with_margin(speed, None)
    }

    /// A look trace that also counts the destinations the chooser evaluated (what a failure to evaluate the actual decision would hide).
    #[derive(Default)]
    struct Watched {
        trace: ck_economy::LookTrace,
        destinations: u64,
    }

    impl ck_economy::LookObserver for Watched {
        fn observe(&mut self, event: ck_economy::LookEvent) {
            if matches!(event, ck_economy::LookEvent::Destination) {
                self.destinations += 1;
            }
            self.trace.observe(event);
        }
        fn tracing(&self) -> bool {
            self.trace.tracing()
        }
        fn trace(&mut self, line: &str) {
            self.trace.trace(line);
        }
    }

    /// [`traced_look_at_48`] with the margin of the quick first test set (CK-478 rule 8), or the shipped one.
    fn traced_look_with_margin(speed: u64, margin: Option<u64>) -> String {
        looked_at_48(speed, margin).0
    }

    /// The trace of the look of [`traced_look_at_48`], the destinations the chooser evaluated in it and whether the quick first test kept
    /// Clonmacnoise for it.
    fn looked_at_48(speed: u64, margin: Option<u64>) -> (String, u64, bool) {
        let (scenario, mut rules, states) = world();
        if let Some(margin) = margin {
            rules.screen_margin_hours = margin;
        }
        let cart = rules.profiles.get_mut("cart").unwrap();
        cart.path = Some([speed; 6]);
        cart.road = Some([speed; 6]);
        let mut economy = ck_economy::fixtures::rules_with(&["hand_cart"]);
        economy
            .expedition
            .limit_hours
            .insert("peasant".to_owned(), 48);
        let state = ck_economy::fixtures::world(vec![
            ck_economy::fixtures::home_place(&economy, "tara", 40, 40),
            ck_economy::fixtures::dest_place(&economy, "clonmacnoise", 100, 100),
        ]);
        let neighbours = super::super::setup::trade_neighbours(&scenario, 2_000);
        let network = Arc::new(TradeNetwork {
            reach: wide(&rules),
            scenario,
            rules,
            neighbours,
            radius_m: 2000,
        });
        let mut ways = NetworkWays::new(network, None);
        ways.begin(states).unwrap();
        let kept = ways
            .candidates(
                "tara",
                &party("cart", false),
                ck_economy::fastest_paces(&economy),
                48,
            )
            .unwrap()
            .expect("the network has the quick test")
            .contains(&"clonmacnoise".to_owned());
        let mut state = state;
        let mut watched = Watched::default();
        let date = ck_sim::Date {
            year: 768,
            month: 3,
            day: 10,
            hour: 12,
        };
        ck_economy::run_trade_hour_with_looks(&economy, &mut state, date, &mut ways, &mut watched)
            .unwrap();
        let line = watched
            .trace
            .text
            .lines()
            .find(|line| line.contains("place=tara pop=0 "))
            .expect("the peasant of Tara looked")
            .to_owned();
        (line, watched.destinations, kept)
    }

    fn rational(text: &str) -> ExactRatio {
        let (numer, denom) = text.split_once('/').unwrap_or((text, "1"));
        ExactRatio::new(numer.parse().unwrap(), denom.parse().unwrap())
    }

    /// The trip a chosen plan's trace line holds: its travel hours (the legs of both ways) and its hours with the wait.
    fn trip_of(line: &str) -> Option<(ExactRatio, ExactRatio)> {
        if !line.contains("outcome=trade ") {
            return None;
        }
        let list = |key: &str| -> ExactRatio {
            let rest = &line[line.find(key).unwrap() + key.len()..];
            rest[..rest.find(']').unwrap()]
                .split(',')
                .filter(|part| !part.is_empty())
                .map(rational)
                .fold(ExactRatio::ZERO, |sum, hours| sum + hours)
        };
        let with_wait = rational(
            line.split(' ')
                .find_map(|part| part.strip_prefix("hours="))
                .expect("the trace holds the trip's hours"),
        );
        Some((list("out-hours=[") + list("back-hours=["), with_wait))
    }

    /// CK-461 through the real adapter, CK-460's screen and the chooser, at one limit of 48 hours: the cart's speed is set so that the
    /// clipped trip to Clonmacnoise is just under 48 travel hours, and one metre an hour slower just over. The first is
    /// chosen though its trip with the wait (a look at noon, the way out ending after the cut-off) is far over 48; the second gets no plan.
    #[test]
    fn the_real_adapter_and_chooser_keep_a_trip_just_within_48_travel_hours_and_refuse_one_just_over_it()
     {
        let kept = |speed: u64| trip_of(&traced_look_at_48(speed));
        // The least speed that keeps the trip: the trip gets longer as the speed falls.
        let (mut slow, mut fast) = (1_u64, 100_000_u64);
        assert!(kept(fast).is_some(), "a fast cart keeps the trip");
        while fast - slow > 1 {
            let middle = u64::midpoint(slow, fast);
            if kept(middle).is_some() {
                fast = middle;
            } else {
                slow = middle;
            }
        }
        let (travel, with_wait) = kept(fast).expect("the least speed that keeps it");
        let limit = ExactRatio::from(48);
        assert!(travel <= limit, "{travel} travel hours");
        assert!(
            limit.clone() - &travel < ExactRatio::ONE,
            "just within the limit: {travel}"
        );
        assert!(
            with_wait > limit,
            "the trip with its wait is over the limit that does not count it: {with_wait} against {travel}"
        );
        // One metre an hour slower: no plan, for no destination gains within the limit (screen or chooser).
        let over = traced_look_at_48(slow);
        assert!(
            over.contains("outcome=no plan: no destination gains within the time limit"),
            "{over}"
        );
    }

    /// CK-478 rule 8, through the real adapter and the look: the trip the case above keeps at its least speed has a round trip, centre to
    /// centre, over the 48 hours of its limit by what lies within the two visiting radii. With the shipped margin the quick first test
    /// keeps the place; with the margin at nothing it leaves it out, for the stored seconds are over the limit, and the look gives the
    /// reason it gives when nothing is left of its places after the time test.
    #[test]
    fn with_the_margin_at_nothing_the_quick_first_test_leaves_out_the_trip_whose_radii_hold_the_hours_over_the_limit()
     {
        let kept = |speed: u64, margin: Option<u64>| {
            trip_of(&traced_look_with_margin(speed, margin)).is_some()
        };
        let (mut slow, mut fast) = (1_u64, 100_000_u64);
        while fast - slow > 1 {
            let middle = u64::midpoint(slow, fast);
            if kept(middle, None) {
                fast = middle;
            } else {
                slow = middle;
            }
        }
        assert!(kept(fast, None), "the shipped margin keeps the trip");
        assert!(
            !kept(fast, Some(0)),
            "with no margin the stored round trip, over the limit centre to centre, leaves the place out"
        );
        let left_out = traced_look_with_margin(fast, Some(0));
        assert!(
            left_out.contains("outcome=no plan: no destination gains within the time limit"),
            "{left_out}"
        );
    }

    /// CK-478 rule 8 at its caller (review 2): at one metre an hour under the least speed that keeps the trip, the quick first test still
    /// keeps Clonmacnoise (its stored round trip is within the limit and the margin) and the look's chooser evaluates it, and refuses it,
    /// for its trimmed round trip is over the limit. At the speed that keeps the trip the same look evaluates it and chooses it. With the
    /// margin at nothing the place is not evaluated at all.
    #[test]
    fn a_place_the_quick_first_test_keeps_is_evaluated_by_the_chooser_which_refuses_it_when_its_trimmed_trip_is_over_the_limit()
     {
        let kept = |speed: u64| trip_of(&traced_look_at_48(speed)).is_some();
        let (mut slow, mut fast) = (1_u64, 100_000_u64);
        while fast - slow > 1 {
            let middle = u64::midpoint(slow, fast);
            if kept(middle) {
                fast = middle;
            } else {
                slow = middle;
            }
        }
        // With no margin the place is left out and the chooser is never asked about it: what the look evaluates then is the baseline (the
        // look evaluates one destination of its own besides the places the screen gives).
        let (left_out, baseline, screened_in) = looked_at_48(fast, Some(0));
        assert!(!screened_in);
        assert!(trip_of(&left_out).is_none(), "{left_out}");
        // One metre an hour under: kept by the screen, evaluated by the chooser, refused.
        let (over, evaluated, screened_in) = looked_at_48(slow, None);
        assert!(screened_in, "the quick first test keeps the place");
        assert_eq!(evaluated, baseline + 1, "the chooser evaluated it: {over}");
        assert!(
            over.contains("outcome=no plan: no destination gains within the time limit"),
            "and refused it: {over}"
        );
        // At the speed that keeps the trip: evaluated and chosen.
        let (chosen, evaluated, screened_in) = looked_at_48(fast, None);
        assert!(screened_in);
        assert_eq!(evaluated, baseline + 1);
        assert!(trip_of(&chosen).is_some(), "chosen: {chosen}");
    }

    /// CK-433 spec 12 part D, through the real adapter and the look: a trader of `a` whose trip to `b` is over the limit centre to
    /// centre and within it clipped is given the trip, and chooses it at the cap, to the hour: the cap that keeps it is the clipped round
    /// travel (the clipped way out plus the clipped way back, the noon wait not counted, CK-461), and one hour less refuses it.
    #[test]
    fn a_profitable_trip_over_the_limit_centre_to_centre_is_chosen_at_the_cap_when_its_clipped_trip_fits()
     {
        let (scenario, rules, states) = fixture();
        let economy = ck_economy::fixtures::rules_with(&["hand_cart"]);
        let state = ck_economy::fixtures::world(vec![
            ck_economy::fixtures::home_place(&economy, "a", 40, 40),
            ck_economy::fixtures::dest_place(&economy, "b", 100, 100),
        ]);
        let chosen = |hour: u8, limit: u64| {
            let date = ck_sim::Date {
                year: 768,
                month: 3,
                day: 10,
                hour,
            };
            looks(&scenario, &rules, &states, &economy, &state, date, limit).is_some()
        };
        // The cap that just keeps the trip at an hour of the day: the least whole limit at which it is chosen. The limit measures the
        // travel hours alone and the wait for the noon exchange is not counted (CK-461): the fixture's two places are a few kilometres
        // apart, so the clipped trip is a fraction of an hour, and the cap is no more than a whole hour at every hour of the day (with
        // the wait counted it was the hours to the next noon, up to 24 more).
        let caps: Vec<u64> = (0..24)
            .map(|hour| {
                (0..400)
                    .find(|limit| chosen(hour, *limit))
                    .expect("the trip is chosen with room to spare")
            })
            .collect();
        let cap = *caps.iter().max().unwrap();
        assert!(cap <= 2, "the cap does not carry the wait: {caps:?}");
        // The centre-to-centre round trip is over that cap.
        let cart = rules.profiles["cart"].clone();
        let planner = TravelPlanner::new(&scenario, &cart, &rules).unwrap();
        let place = |id: &str| {
            scenario
                .network
                .as_ref()
                .unwrap()
                .place_node(id)
                .unwrap()
                .id
        };
        let out = planner.routes_from(&scenario, &states, place("a")).unwrap();
        let back = planner.routes_to(&scenario, &states, place("a")).unwrap();
        let centre = &out.to(place("b")).unwrap().hours + &back.to(place("b")).unwrap().hours;
        assert!(
            ExactRatio::from(cap) < centre,
            "{cap} h is under the centre-to-centre round trip of {centre} h at walking pace"
        );
    }

    /// CK-465 reviews 1 and 2, through the real adapter and a funded look on the shipped network: a trader of Cork with a wagon and a currach
    /// (loads that do not slow, so the paces it travels at are the fastest the rules give) and a profitable trip to Naas. The look is
    /// asked at the least whole limit at which the unscreened reference chooses a trip. The trip it chooses is read from the routes it
    /// froze into the plan: its party and the kind of travel of each direction (here the out way on land and water and the way home
    /// on land alone, so the two directions are different kinds). For exactly that party and those kinds the usual routes are made
    /// independently and the plan's legs are those routes, whose clipped round trip at the fastest paces is within the limit, while the
    /// quickest ways of the same kinds at the same paces are over it: the screen has to keep the place and the chooser has to take the
    /// usual route. With the screens the look chooses the same trip as without; one hour less, neither does.
    #[test]
    #[expect(
        clippy::too_many_lines,
        reason = "One funded look, read back leg by leg."
    )]
    fn a_funded_look_at_the_limit_where_the_usual_route_fits_and_the_quickest_way_does_not_chooses_the_trip_with_and_without_the_screen()
     {
        let (scenario, rules, states) = world();
        let mut economy = ck_economy::fixtures::rules_with(&["covered_wagon", "currach"]);
        // The route threshold is independent of spoilage; cured fish survives the round trip.
        for profile in economy.diet_profiles.values_mut() {
            for entry in ["fish", "white_fish"] {
                if let Some(share) = profile.remove(entry) {
                    *profile.entry("cured_fish".into()).or_default() += share;
                }
            }
        }
        economy.vehicles[0].carried_ml = Some(2_000_000);
        economy.expedition.foot_people = 0;
        economy.expedition.full_load_slowing_pm = 0;
        economy.expedition.short_crew_slowing_pm = 0;
        for item in &mut economy.goods {
            if item.id == "barley" {
                item.weight_g = 500;
            }
        }
        let mut home =
            ck_economy::fixtures::home_place_for_good(&economy, "cork", "cured_fish", 40, 40);
        home.trade.vehicles.push(ck_economy::Vehicle {
            number: 2,
            kind: 1,
            pop: u32::try_from(ck_economy::fixtures::PEASANT).unwrap(),
            free: true,
            materials: None,
        });
        let mut state = ck_economy::fixtures::world(vec![
            home,
            ck_economy::fixtures::dest_place_for_good(&economy, "naas", "cured_fish", 100, 100),
        ]);
        state.trade.vehicles = 2;
        let date = ck_sim::Date {
            year: 768,
            month: 3,
            day: 10,
            hour: 2,
        };
        let paces = ck_economy::fastest_paces(&economy);
        assert_eq!(paces, fastest(), "the load does not slow the pair");
        let chosen = |limit: u64, screened: bool| {
            let mut ways = look_ways(&scenario, &rules, &states);
            if screened {
                look_at_limit(&mut ways, &economy, &state, date, limit)
            } else {
                look_at_limit(&mut Unbounded(&mut ways), &economy, &state, date, limit)
            }
        };
        // The least whole limit at which the reference with no screen chooses a trip, looked for from the usual round trip of the party on
        // land and water (a window to search in, nothing is claimed of it).
        let (mut ways, _, _) = network_ways();
        let currach = party("currach", false);
        let window = round_trip(&mut ways, "cork", "naas", &currach, paces).expect("a usual route");
        // (The clipped usual round trip is over what the look chooses by a few hours now that a way keeps its crossings, CK-489: the
        // window starts below it.)
        let first = u64::try_from(window.floor().to_integer())
            .unwrap()
            .saturating_sub(24)
            .max(1);
        // The route keys depend on the fixed network and journey arguments. Each probe changes
        // only the economic limit and starts with a fresh economy.
        let (limit, cached_plan) = {
            let mut probe = look_ways(&scenario, &rules, &states);
            (first..first + 64)
                .find_map(|limit| {
                    look_at_limit(&mut Unbounded(&mut probe), &economy, &state, date, limit)
                        .map(|plan| (limit, plan))
                })
                .expect("the reference chooses a trip within the window")
        };
        // At that limit both choose the same trip. One hour less, neither chooses a trip.
        let reference = chosen(limit, false).expect("the reference chooses the trip");
        assert_eq!(
            cached_plan, reference,
            "the probe found the fresh network's trip"
        );
        let screened = chosen(limit, true).expect("the look with the screens chooses the trip");
        assert_eq!(
            screened, reference,
            "the same trip with and without the screen"
        );
        assert_eq!(reference.destination, 1);
        assert!(chosen(limit - 1, false).is_none() && chosen(limit - 1, true).is_none());
        // The trip's party and kinds, read from the routes the look froze into the plan (the screened look, watched).
        let network = Arc::new(TradeNetwork {
            reach: wide(&rules),
            scenario: scenario.clone(),
            rules: rules.clone(),
            neighbours: BTreeMap::new(),
            radius_m: 2000,
        });
        let mut watched = NetworkWays::new(network, None);
        watched.begin(states.clone()).unwrap();
        let mut spy = Spy {
            ways: &mut watched,
            froze: Vec::new(),
        };
        let mut limited = economy.clone();
        limited
            .expedition
            .limit_hours
            .insert("peasant".to_owned(), limit);
        let plan = look_with(&mut spy, &limited, &state, date).expect("the look chooses the trip");
        assert_eq!(plan, reference, "the watched look is the look");
        let frozen = |way: Way, legs: &[ck_economy::Leg]| {
            spy.froze
                .iter()
                .find(|froze| {
                    froze.way == way
                        && froze
                            .journey
                            .as_ref()
                            .is_some_and(|journey| journey.legs == legs)
                })
                .expect("the look froze this route for the plan")
        };
        let (out, back) = (frozen(Way::Out, &plan.out), frozen(Way::Back, &plan.back));
        assert_eq!(out.party, back.party, "one party goes and returns");
        let party = out.party.clone();
        let at = |modes: Modes| Paces {
            land: if modes.land { paces.land } else { 0 },
            water: if modes.water { paces.water } else { 0 },
        };
        // The same party and kinds, made independently: the usual routes and the quickest ways, each way at its own kind's paces.
        let (mut fresh, _, _) = network_ways();
        let mut usual = ExactRatio::ZERO;
        let mut quickest = ExactRatio::ZERO;
        // (A way is asked for between home and the other place; the way back is the one from the other place to home.)
        for (froze, legs) in [(out, &plan.out), (back, &plan.back)] {
            let (from, to) = ("cork", "naas");
            let route = fresh
                .journey(from, to, &party, froze.modes, froze.way)
                .unwrap()
                .expect("the usual route of the kind");
            let kinds = |legs: &[ck_economy::Leg]| {
                legs.iter()
                    .map(|leg| (leg.key, leg.mode))
                    .collect::<Vec<_>>()
            };
            assert_eq!(
                kinds(&route.legs),
                kinds(legs),
                "the plan's {:?} legs are the usual route of its kind {:?}",
                froze.way,
                froze.modes
            );
            let hours = |legs: &[ck_economy::Leg]| {
                legs.iter()
                    .fold(ExactRatio::ZERO, |sum, leg| sum + leg.hours(1000))
            };
            assert_eq!(
                hours(&route.legs),
                hours(legs),
                "and take as long at walking pace"
            );
            usual += route.hours(at(froze.modes));
            quickest += fresh
                .way(from, to, &party, at(froze.modes), froze.way, false)
                .unwrap()
                .expect("a quickest way of the kind")
                .hours(at(froze.modes));
        }
        let limit_hours = ExactRatio::from(limit);
        assert!(
            usual <= limit_hours && limit_hours < quickest,
            "the usual round trip {usual} fits {limit} h and the quickest {quickest} does not, for the party and kinds the plan was made with"
        );
        // The legs frozen into the plan, at the paces of the load, take no more than the limit, and more than an hour less.
        let travel = plan
            .out
            .iter()
            .chain(&plan.back)
            .fold(ExactRatio::ZERO, |hours, leg| {
                hours + leg.hours(paces.on(leg.mode))
            });
        assert!(
            travel <= limit_hours,
            "the trip's legs take {travel} h at the paces of its load, over the limit {limit}"
        );
        assert!(
            travel > ExactRatio::from(limit - 1),
            "{travel} h is the edge of the limit {limit}"
        );
    }

    /// CK-433 spec 12 part D, through the real adapter and the look: the isle's strait is drawn 300 km across and stored 8 km long, and
    /// the isle's own water landings are shut so that the strait is its only way off (a fixture with the isle's other landings open
    /// has the trader board there instead). A trader of the isle goes to `shore` with a wagon and a currach (no one walks): the trip is
    /// chosen at a limit of 168 hours (the wait not counted), its way out begins with the delay at the strait and then the strait (CK-489), and that leg takes the
    /// time of the stored 8 km (under 41 hours), not of the drawn 300 km.
    #[test]
    fn a_profitable_trip_across_the_strait_drawn_300_km_and_stored_8_km_is_chosen_at_168_hours() {
        let (mut scenario, rules, states) = fixture();
        let network = scenario.network.as_mut().unwrap();
        network.straits[0].length_m = 8000;
        network
            .nodes
            .iter_mut()
            .find(|node| node.id == 7)
            .unwrap()
            .cell[0] += 358;
        for landing in network
            .landings
            .iter_mut()
            .filter(|landing| landing.node == 6)
        {
            landing.bodies.iter_mut().for_each(|body| *body = -1);
        }
        // A wagon that carries the currach on land and is carried by it on water, and light barley.
        let mut economy = ck_economy::fixtures::rules_with(&["covered_wagon", "currach"]);
        economy.vehicles[0].carried_ml = Some(2_000_000);
        economy.expedition.foot_people = 0;
        for item in &mut economy.goods {
            if item.id == "barley" {
                item.weight_g = 500;
            }
        }
        let mut home = ck_economy::fixtures::home_place(&economy, "isle", 40, 40);
        home.trade.vehicles.push(ck_economy::Vehicle {
            number: 2,
            kind: 1,
            pop: u32::try_from(ck_economy::fixtures::PEASANT).unwrap(),
            free: true,
            materials: None,
        });
        let mut state = ck_economy::fixtures::world(vec![
            home,
            ck_economy::fixtures::dest_place(&economy, "shore", 100, 100),
        ]);
        state.trade.vehicles = 2;
        let date = ck_sim::Date {
            year: 768,
            month: 3,
            day: 10,
            hour: 2,
        };
        let plan = looks(&scenario, &rules, &states, &economy, &state, date, 168)
            .expect("the trip across the strait is chosen at the limit");
        assert_eq!(plan.destination, 1);
        // The way starts where the route first leaves land (CK-489): with the delay of boarding at the strait, then the strait.
        let strait = plan
            .out
            .first()
            .filter(|leg| leg.key[0] == 2 && leg.terms.is_empty())
            .and(plan.out.get(1))
            .filter(|leg| leg.key[0] == 4)
            .unwrap_or_else(|| {
                panic!(
                    "the way out begins with the delay at the strait and then the strait: {:?}",
                    plan.out.iter().map(|leg| leg.key).collect::<Vec<_>>()
                )
            });
        assert_eq!(strait.mode, ck_economy::Mode::Water);
        // The limit is the one that decides: the same trip is refused at a limit it cannot meet (the noon wait and the way home alone
        // are more than ten hours).
        assert!(looks(&scenario, &rules, &states, &economy, &state, date, 10).is_none());
        assert!(
            strait.hours(1000) < ExactRatio::from(41),
            "the strait takes {} h at walking pace",
            strait.hours(1000)
        );
    }
    /// One hour of an expedition: its phase and where it is.
    type Hour = (
        ck_economy::Phase,
        Option<(ck_economy::Hours, ck_economy::Hours)>,
    );

    /// CK-489 (review 1): what an expedition does on a way across water, run through the economy's own hourly and daily steps (a look, the
    /// start at noon, the movement hour by hour, the exchange). Returns `(phase, position)` of the home's expedition each hour, with its plan.
    fn drive(
        from: &str,
        to: &str,
        level: Option<i64>,
        modes: &[&str],
    ) -> (ck_economy::Plan, Vec<Hour>) {
        let (plan, seen, _) = drive_timed(from, to, level, modes);
        (plan, seen)
    }

    /// [`drive`], and the hour of the game's clock of the first hour it saw the expedition in (CK-493: the hours of its tide).
    fn drive_timed(
        from: &str,
        to: &str,
        level: Option<i64>,
        modes: &[&str],
    ) -> (ck_economy::Plan, Vec<Hour>, u64) {
        let (scenario, mut rules, states) = fixture();
        if let Some(level) = level {
            rules = super::super::tide_support::at_level(&rules, level);
        }
        let mut economy = ck_economy::fixtures::rules_with(modes);
        economy.tide = Some(rules.tide());
        economy.vehicles[0].carried_ml = Some(2_000_000);
        economy.expedition.foot_people = 0;
        economy.expedition.look_hours = 720;
        for item in &mut economy.goods {
            if item.id == "barley" {
                item.weight_g = 500;
            }
        }
        let mut home = ck_economy::fixtures::home_place(&economy, from, 40, 40);
        if modes.len() > 1 {
            home.trade.vehicles.push(ck_economy::Vehicle {
                number: 2,
                kind: 1,
                pop: u32::try_from(ck_economy::fixtures::PEASANT).unwrap(),
                free: true,
                materials: None,
            });
        }
        let mut state = ck_economy::fixtures::world(vec![
            home,
            ck_economy::fixtures::dest_place(&economy, to, 100, 100),
        ]);
        state.trade.vehicles = u32::try_from(modes.len()).unwrap().into();
        economy
            .expedition
            .limit_hours
            .insert("peasant".to_owned(), 168);
        let network = Arc::new(TradeNetwork {
            reach: wide(&rules),
            scenario,
            rules,
            neighbours: BTreeMap::new(),
            radius_m: 2000,
        });
        let mut ways = NetworkWays::new(network, None);
        ways.begin(states).unwrap();
        let first = ck_sim::GameTime::from_date(ck_sim::Date {
            year: 768,
            month: 3,
            day: 10,
            hour: 2,
        })
        .unwrap()
        .hours();
        let mut report = ck_economy::LookReport::default();
        let (mut plan, mut seen, mut seen_from) = (None, Vec::new(), 0);
        for step in 0..400 {
            let date = ck_sim::GameTime::from_hours(first + step).date().unwrap();
            if date.hour == 12 {
                // The daily step refuses rules in which no one walks (the plans of these cases have none); nothing in it plans a trip.
                let mut daily = economy.clone();
                daily.expedition.foot_people = 1;
                ck_economy::run_noon_economy(&daily, &mut state, date).unwrap();
            } else if date.hour == 18 {
                let mut daily = economy.clone();
                daily.expedition.foot_people = 1;
                ck_economy::run_supper(&daily, &mut state, date, &BTreeMap::new()).unwrap();
            }
            ck_economy::run_trade_hour_with_looks(
                &economy,
                &mut state,
                date,
                &mut ways,
                &mut report,
            )
            .unwrap();
            if let Some(trip) = state.places[0].trade.expeditions.first() {
                if plan.is_none() {
                    seen_from = first + step;
                }
                plan.get_or_insert_with(|| trip.plan.clone());
                seen.push((trip.phase, trip.position()));
            }
        }
        (plan.expect("an expedition went"), seen, seen_from)
    }

    /// The point of a plan's arrival as an expedition's position holds it.
    fn at_point(point: [i64; 2]) -> (ck_economy::Hours, ck_economy::Hours) {
        (ExactRatio::from(point[0]), ExactRatio::from(point[1]))
    }

    /// CK-489 spec r2, an island destination: a trader of the mainland shore (`b`) goes to a place on an island (`isle`) within 2 km of
    /// that shore. Its way boards, crosses and lands; the expedition is outbound through the delays and the strait, waits at the island
    /// point where the landing is (the plan's arrival), and starts its return from there, on the island. On the base its arrival was the
    /// mainland shore, [735395840, 491043476], reached with no boarding, no crossing and no landing.
    #[test]
    fn an_expedition_to_an_island_place_lands_waits_on_the_island_and_starts_its_return_there() {
        let (plan, seen) = drive("b", "isle", None, &["covered_wagon", "currach"]);
        let keys: Vec<[u64; 3]> = plan
            .out
            .iter()
            .map(|leg| [leg.key[0], leg.key[1], leg.key[2]])
            .collect();
        assert_eq!(
            keys,
            [[0, 0, 0], [2, u64::MAX, 1], [4, 0, 1], [2, u64::MAX, 0]],
            "the walk to the shore, the boarding, the strait and the landing"
        );
        let island = [735_395_840, 491_077_632];
        assert_eq!(plan.arrival, Some(island), "the arrival is on the island");
        let phases: Vec<ck_economy::Phase> = seen.iter().map(|(phase, _)| *phase).collect();
        let waits = phases
            .iter()
            .position(|phase| *phase == ck_economy::Phase::Waiting)
            .expect("it arrived");
        assert!(
            waits >= 4,
            "the boarding, the strait and the landing take hours: arrived after {waits} hours"
        );
        assert!(
            seen[..waits]
                .iter()
                .any(|(_, position)| *position != Some(at_point(island))),
            "it was not on the island before it landed"
        );
        for (phase, position) in &seen[waits..] {
            if *phase == ck_economy::Phase::Waiting {
                assert_eq!(*position, Some(at_point(island)), "it waits at the island");
            }
        }
        let home = phases
            .iter()
            .position(|phase| *phase == ck_economy::Phase::Homeward)
            .expect("it started back");
        assert_eq!(
            seen[home].1,
            Some(at_point(island)),
            "the way back starts from the island point where the way out ended"
        );
        assert!(
            seen[home..]
                .iter()
                .any(|(_, position)| *position != Some(at_point(island))),
            "and then leaves it"
        );
    }

    /// CK-489 spec r2 and CK-493 rules 5 and 6, a tidal connector of no length (the shipped map has two): the way to the place beyond is
    /// the connector alone. At a level that opens every hour the expedition crosses it at once, arriving on its first movement hour; at
    /// the shipped level it waits at the strand, outbound, for every shut hour the tide gives from its first hour, and crosses in the first
    /// open one. On the base it had no leg and no wait either way.
    #[test]
    fn a_connector_of_no_length_is_crossed_at_once_when_open_and_waited_for_when_shut() {
        let outbound = |level| {
            let (plan, seen, from) = drive_timed("b", "tide", level, &["covered_wagon"]);
            let keys: Vec<[u64; 3]> = plan
                .out
                .iter()
                .map(|leg| [leg.key[0], leg.key[1], leg.key[2]])
                .collect();
            assert_eq!(keys, [[1, 11, 0]], "the connector alone is the way out");
            assert_eq!(plan.arrival, Some([735_428_608, 490_946_560]));
            let hours = |phase| seen.iter().filter(|(now, _)| *now == phase).count();
            for (_, position) in &seen {
                assert_eq!(
                    *position,
                    Some(at_point(plan.arrival.unwrap())),
                    "one point"
                );
            }
            assert!(
                hours(ck_economy::Phase::Waiting) > 0,
                "it arrived and waited, level {level:?}"
            );
            (hours(ck_economy::Phase::Outbound), seen[0].0, from)
        };
        let (none, first, _) = outbound(Some(1000));
        assert_eq!(
            (none, first),
            (1, ck_economy::Phase::Outbound),
            "at a level that opens every hour it is outbound for its first hour only: it crosses at once"
        );
        let (waited, _, from) = outbound(None);
        let (scenario, rules, _) = fixture();
        let tide = rules.tide();
        let stretch = scenario
            .network
            .as_ref()
            .unwrap()
            .stretches
            .iter()
            .find(|stretch| stretch.tidal)
            .unwrap();
        let place = super::super::travel::tidal_place(&scenario, stretch).unwrap();
        let at = tide.place(place.latitude_e4, place.longitude_e4);
        // The job starts in the hour it is first seen in and moves from the next, whose tide is the first it reads.
        let shut = (from + 1..from + 400)
            .take_while(|hour| !tide.is_open(&at, *hour))
            .count();
        assert!(
            shut > 0,
            "the tide is shut when it first stands at the strand"
        );
        assert_eq!(
            waited,
            shut + none,
            "outbound for the hour it started in, each shut hour after it and the hour it crosses in"
        );
    }

    /// CK-493 rule 5, leaving as arriving: an expedition from the tidal place itself, whose way starts with the connector, stands at the
    /// strand for every shut hour its movement meets and then walks on; it is at the point of the strand throughout the wait.
    #[test]
    fn an_expedition_leaving_the_tidal_place_stands_at_the_strand_until_the_tide_opens() {
        let (plan, seen, from) = drive_timed("tide", "b", None, &["covered_wagon"]);
        assert_eq!(
            plan.out.first().map(|leg| leg.key[0]),
            Some(1),
            "the way starts with the connector"
        );
        assert!(plan.out.first().is_some_and(|leg| leg.tide.is_some()));
        let (scenario, rules, _) = fixture();
        let tide = rules.tide();
        let stretch = scenario
            .network
            .as_ref()
            .unwrap()
            .stretches
            .iter()
            .find(|stretch| stretch.tidal)
            .unwrap();
        let place = super::super::travel::tidal_place(&scenario, stretch).unwrap();
        let at = tide.place(place.latitude_e4, place.longitude_e4);
        // The job starts in the hour it is first seen in and moves from the next, whose tide is the first it reads.
        let shut = (from + 1..from + 400)
            .take_while(|hour| !tide.is_open(&at, *hour))
            .count();
        // The way from the tidal place to `b` is the connector alone, so it is outbound, at the strand, for every shut hour and has
        // arrived (and waits for the market) in the first open one.
        assert!(shut > 0, "the strand is shut when it first stands there");
        let here = seen[0].1.clone();
        assert!(here.is_some());
        for (index, (phase, position)) in seen.iter().enumerate().take(shut + 1) {
            assert_eq!(*phase, ck_economy::Phase::Outbound, "after {index} hours");
            assert_eq!(*position, here, "at the strand after {index} hours");
        }
        assert_eq!(
            seen[shut + 1].0,
            ck_economy::Phase::Waiting,
            "it crosses in the first open hour: shut for {shut} hours from {from}"
        );
    }

    /// The canonical digest the trace writes after each day: FNV-1a over the state's `Debug` form.
    fn fnv(text: &str) -> u64 {
        text.bytes().fold(0xcbf2_9ce4_8422_2325, |digest, byte| {
            (digest ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
        })
    }

    /// CK-455 section 1: the look trace of a small hand-built world on the shipped network (seven places round Armagh, two of them homes
    /// whose peasants have a hand cart and want fish, the others offering it and wanting barley), through the real adapter and its
    /// caches: the opening, two days of hours with the network's state given afresh each hour as the game gives it, looks every seven
    /// hours after it, the roads' condition changing twice (at hours 18 and 30, so what an hour's cache kept must not be read after), and
    /// a digest of the economy after each day.
    fn fixture_look_trace() -> String {
        fixture_look_trace_with(false).0
    }

    /// The economy of the recorded fixture trace.
    fn fixture_look_economy() -> ck_economy::Rules {
        let mut economy = ck_economy::fixtures::rules_with(&["hand_cart"]);
        economy.expedition.looks = true;
        economy.expedition.look_hours = 7;
        // The reference was recorded with the limits of r137, which the fixture's places (30 to 60 hours apart) need: a peasant's 168
        // hours and a monk's 720. The shipped limits are shorter now (CK-461), so this case sets its own.
        for (kind, limit) in [
            ("peasant", 168),
            ("labourer", 168),
            ("clergy", 720),
            ("noble", 720),
        ] {
            economy
                .expedition
                .limit_hours
                .insert(kind.to_owned(), limit);
        }
        economy
    }

    /// The fixture's places.
    fn fixture_look_state(economy: &ck_economy::Rules) -> ck_economy::EconomyState {
        ck_economy::fixtures::world(vec![
            ck_economy::fixtures::home_place(economy, "armagh", 1400, 4000),
            ck_economy::fixtures::dest_place(economy, "clogher", 8000, 1500),
            ck_economy::fixtures::dest_place(economy, "clones", 3000, 1500),
            ck_economy::fixtures::home_place(economy, "dromore", 1200, 2500),
            ck_economy::fixtures::dest_place(economy, "dunleer", 1000, 500),
            ck_economy::fixtures::dest_place(economy, "dromiskin", 5000, 1200),
            ck_economy::fixtures::dest_place(economy, "connor", 2000, 900),
        ])
    }

    #[test]
    fn an_application_fixture_look_chooses_the_same_plan_with_one_or_eight_workers() {
        let (scenario, travel, states) = world();
        let economy = fixture_look_economy();
        let mut state = fixture_look_state(&economy);
        let date = ck_sim::Date {
            year: 768,
            month: 3,
            day: 10,
            hour: 6,
        };
        let now = ck_sim::GameTime::from_date(date).unwrap().hours();
        // Keep only Armagh's peasant due so the observer counts this look alone.
        for place in &mut state.places {
            for pop in 0..place.pops.len() {
                if place.id != "armagh" || pop != 0 {
                    place.trade.looks.insert(
                        u32::try_from(pop).unwrap(),
                        ck_economy::Look {
                            last: now,
                            rest: None,
                            rotation: None,
                        },
                    );
                }
            }
        }
        let neighbours = super::super::setup::trade_neighbours(&scenario, 2_000);
        let network = Arc::new(TradeNetwork {
            reach: wide(&travel),
            scenario,
            rules: travel,
            neighbours,
            radius_m: 2000,
        });
        let look = |threads| {
            rayon::ThreadPoolBuilder::new()
                .num_threads(threads)
                .build()
                .unwrap()
                .install(|| {
                    let mut ways = NetworkWays::new(Arc::clone(&network), None);
                    ways.begin(states.clone()).unwrap();
                    let mut state = state.clone();
                    let mut report = ck_economy::LookReport::default();
                    ck_economy::run_trade_hour_with_looks(
                        &economy,
                        &mut state,
                        date,
                        &mut ways,
                        &mut report,
                    )
                    .unwrap();
                    assert_eq!(report.looks, 1);
                    assert!(
                        report.destinations > 1,
                        "the Armagh look must evaluate several destinations"
                    );
                    assert_eq!(report.trades, 1, "the Armagh look must choose a trade");
                    eprintln!(
                        "Armagh peasant look evaluated {} destinations with {threads} threads",
                        report.destinations,
                    );
                    let armagh = state
                        .places
                        .into_iter()
                        .find(|place| place.id == "armagh")
                        .unwrap();
                    (armagh.trade, report)
                })
        };
        assert_eq!(look(1), look(8));
    }

    /// The same trace; with `plain` the network is a reference: built afresh each hour on that hour's states, with no screen, no kept search
    /// and no cache from an earlier hour, so every way is the accepted complete search at walking pace on the modes it is asked for
    /// (CK-465, the definition of the usual route).
    #[expect(
        clippy::too_many_lines,
        reason = "The same fixture runs the complete and screened routes through an identical opening and hourly trace."
    )]
    fn fixture_look_trace_with(plain: bool) -> (String, ck_economy::OpeningReport) {
        let (scenario, rules, mut states) = world();
        let economy = fixture_look_economy();
        let neighbours = super::super::setup::trade_neighbours(&scenario, 2_000);
        let network = Arc::new(TradeNetwork {
            reach: wide(&rules),
            scenario,
            rules,
            neighbours,
            radius_m: 2000,
        });
        let mut state = fixture_look_state(&economy);
        let handoff = ck_economy::fixtures::no_imports(&economy, &mut state);
        let mut date = ck_sim::Date {
            year: 768,
            month: 3,
            day: 10,
            hour: 6,
        };
        let start = ck_sim::GameTime::from_date(date).unwrap().hours();
        let mut ways = NetworkWays::new(Arc::clone(&network), None);
        let mut watcher = ck_economy::LookTrace::default();
        ways.begin(states.clone()).unwrap();
        let opening = if plain {
            ck_economy::run_opening(
                &economy,
                &mut state,
                &handoff,
                None,
                start,
                42,
                &mut Unbounded(&mut ways),
                &mut watcher,
            )
        } else {
            ck_economy::run_opening(
                &economy,
                &mut state,
                &handoff,
                None,
                start,
                42,
                &mut ways,
                &mut watcher,
            )
        }
        .unwrap();
        ck_economy::initialize_supper(&economy, &mut state, start).unwrap();
        writeln!(
            watcher.text,
            "opening digest {:016x}",
            fnv(&format!("{state:?}"))
        )
        .unwrap();
        for hour in 0..48_u32 {
            // The roads' condition changes partway, so what a cache kept before it must not be read after it.
            let condition = match hour {
                0..18 => None,
                18..30 => Some(500),
                _ => Some(300),
            };
            if let Some(condition) = condition {
                for way in states.values_mut().filter(|way| way.road) {
                    way.condition = condition;
                }
            }
            if date.hour == 12 {
                ck_economy::run_noon_economy(&economy, &mut state, date).unwrap();
            } else if date.hour == 18 {
                ck_economy::run_supper(&economy, &mut state, date, &BTreeMap::new()).unwrap();
            }
            if plain {
                let mut fresh = NetworkWays::new(Arc::clone(&network), None);
                fresh.begin(states.clone()).unwrap();
                ck_economy::run_trade_hour_with_looks(
                    &economy,
                    &mut state,
                    date,
                    &mut Unbounded(&mut fresh),
                    &mut watcher,
                )
            } else {
                ways.begin(states.clone()).unwrap();
                ck_economy::run_trade_hour_with_looks(
                    &economy,
                    &mut state,
                    date,
                    &mut ways,
                    &mut watcher,
                )
            }
            .unwrap();
            if date.hour == 23 {
                writeln!(
                    watcher.text,
                    "day {}-{:02}-{:02} digest {:016x}",
                    date.year,
                    date.month,
                    date.day,
                    fnv(&format!("{state:?}"))
                )
                .unwrap();
            }
            date.hour += 1;
            if date.hour == 24 {
                date.hour = 0;
                date.day += 1;
            }
        }
        (watcher.text, opening)
    }

    /// CK-465: the look trace the shipped adapter gives (the screens, the kept searches, the cache across hours) is the one a plain reference
    /// network gives, built afresh each hour with no screen, while the roads' condition changes at hours 18 and 30.
    #[test]
    fn the_fixture_looks_are_those_of_a_plain_reference_network_while_the_roads_change() {
        let (trace, opening) = fixture_look_trace_with(false);
        let (plain_trace, plain_opening) = fixture_look_trace_with(true);
        assert_eq!(
            opening, plain_opening,
            "the opening report is the one of a network with no screen, asked for the usual route at walking pace on the modes of each kind"
        );
        assert!(
            trace == plain_trace,
            "the looks and the economy's digests are those of a network with no screen and no kept search, the roads' condition changing at hours 18 and 30"
        );
    }

    /// CK-455 section 1: the fixture's reference trace. CK-451 changes the opening economy and goods, so its trace is refreshed;
    /// so does CK-683, by which a party takes out goods only for what fits its way back, CK-724 with the good tallow, CK-731 with the
    /// vehicles, own animals and trip food a trader reckons with, CK-732 and CK-733 with Connor's new place and the Moynagh path, and CK-739
    /// with the good manure, and CK-740, CK-757 and CK-760 with the islanders' boats and the homes' fuel, and CK-802
    /// with the goods bone and sheepskins, CK-820 with the good soap, the hunger rules (CK-661, and CK-775 to CK-822), CK-812 with the
    /// goods flax, woollen cloth and leather. CK-832 to CK-839 move only the three digests of the state. CK-875 adds the good night soil, and CK-877
    /// the goods oatmeal, barley flour and husks. CK-886 and CK-887 add the condition of animals on a trip or in a job, and the good hay, and move no
    /// outcome of a look. Further changes to the clipper,
    /// caches or searches must reproduce this opening byte for byte.
    /// `CK455_RECORD_TRACE=1` writes it anew.
    #[test]
    fn the_fixture_look_trace_is_the_one_recorded_with_the_original_clipper() {
        let trace = fixture_look_trace();
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("src/game/trade_looks_fixture_trace.txt");
        if std::env::var_os("CK455_RECORD_TRACE").is_some() {
            std::fs::write(&path, &trace).unwrap();
            return;
        }
        assert!(
            trace.contains("outcome=trade ") || trace.contains("outcome=given "),
            "the world chooses a trip"
        );
        assert!(trace.lines().count() > 20);
        assert!(
            trace == include_str!("trade_looks_fixture_trace.txt"),
            "the look trace changed: an outcome of a look is not the one recorded"
        );
    }
    /// CK-455 fix A: the clipper with the exact tables gives the very way the rational walk gives: for the pairs of places of a few homes
    /// (the nearest, the farthest and a spread between, for a cart and a currach, out and back, with and without the frozen geometry)
    /// every leg, its path and its arrival are equal. The farthest pairs are the most extreme geometry the shipped map offers.
    fn tabled_and_rational_clips_agree(homes: &[&str], per_home: usize) {
        let (scenario, rules, states) = world();
        let tables = StretchTables::default();
        let network = scenario.network.as_ref().unwrap();
        for profile in ["cart", "currach"] {
            let base = rules.profiles[profile].clone();
            let effective = scaled_by_mode(&base, Paces::uniform(1000));
            let planner = TravelPlanner::new(&scenario, &effective, &rules).unwrap();
            for home in homes {
                let from = network.place_node(home).unwrap().id;
                let forward = planner.routes_from(&scenario, &states, from).unwrap();
                let reverse = planner.routes_to(&scenario, &states, from).unwrap();
                // The places reached both ways, by the hours of the way out, so the nearest and the farthest are in the sample.
                let mut reached: Vec<(ExactRatio, u64, &str)> = network
                    .nodes
                    .iter()
                    .filter(|node| node.kind == ck_map::LandNodeKind::Place)
                    .filter_map(|node| {
                        let name = node.place.as_deref()?;
                        let (out, back) = (forward.to(node.id)?, reverse.to(node.id)?);
                        (name != *home && back.hours >= ExactRatio::ZERO)
                            .then(|| (out.hours.clone(), node.id, name))
                    })
                    .collect();
                reached.sort();
                let take = per_home.min(reached.len());
                let chosen: Vec<_> = (0..take)
                    .map(|index| reached[index * (reached.len() - 1) / (take - 1).max(1)].clone())
                    .collect();
                for (_, to, name) in chosen {
                    for (routes, reversed) in [(&forward, false), (&reverse, true)] {
                        for geometry in [false, true] {
                            let with_tables = JourneyBuilder::with_planner(
                                &scenario,
                                &rules,
                                &base,
                                &planner,
                                &states,
                                2000,
                                Some(&tables),
                            );
                            let walked = JourneyBuilder::with_planner(
                                &scenario, &rules, &base, &planner, &states, 2000, None,
                            );
                            let (one, other) = if reversed { (to, from) } else { (from, to) };
                            // The exact clipper over the tables and over the walk: the tables give the walk's points. (A way trimmed in whole
                            // numbers, CK-494, is compared with the exact trim in the clipper's own tests.)
                            let (a, b) = (
                                with_tables
                                    .way_cut_exact(routes, one, other, reversed, geometry, None)
                                    .map(|(journey, _)| journey),
                                walked.way_in(routes, one, other, reversed, geometry),
                            );
                            let what = format!(
                                "{profile} {home}->{name} reversed {reversed} geometry {geometry}"
                            );
                            match (a, b) {
                                (Ok(a), Ok(b)) => {
                                    assert!(a.legs == b.legs && a.arrival == b.arrival, "{what}");
                                }
                                (Err(a), Err(b)) => assert_eq!(a, b, "{what}"),
                                (a, b) => panic!("{what}: {:?} against {:?}", a.is_ok(), b.is_ok()),
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn the_exact_tables_give_the_ways_the_rational_walk_gives() {
        tabled_and_rational_clips_agree(&["armagh"], 3);
    }

    /// The evidence's larger sample, run on request: `cargo test --release -- --ignored`.
    #[test]
    #[ignore = "evidence: a large sample of the clips, in a release build"]
    fn the_exact_tables_give_the_ways_the_rational_walk_gives_over_many_homes() {
        tabled_and_rational_clips_agree(
            &[
                "armagh",
                "cork",
                "derry",
                "cashel",
                "antrim",
                "birr",
                "clonmacnoise",
                "ardfert",
            ],
            40,
        );
    }
}
