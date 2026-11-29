//! The travel network as a trader's look asks for it (CK-433, trade spec 11d.2 rule 3 and 11b.3 rule 10).
//!
//! A look wants, for a home place, the places the network reaches and the clipped way out and back to each for a party at a pace. The way
//! **out** is read from one forward single-source search from home and the way **back** from one reverse search into home, for each
//! effective profile (the party's profile with the speeds of each mode scaled by the pace it has on that mode, rule 6); both are kept
//! while the network, the rules and every stretch's state are as they were, so every trader of a place with the same effective profile
//! shares them, and dropped when a stretch's state changes (CK-460; they were dropped every hour before). The planners, which measure
//! the ways and the water once for a profile, are kept for the game.
//!
//! A trader considers only the places a plan to can be within its limit (CK-460): [`Ways::candidates`] screens the places by the lower
//! bound of [`super::trade_bounds`], and the searches a look then makes stop at a frontier that is enough for the places it kept. A kept
//! search records how far it reaches (`Routes::frontier`), and a request for a place it does not reach grows it and never reads it as
//! "not reachable", so no place's way is ever different from the one a complete search gives.

use std::collections::BTreeMap;
use std::sync::Arc;

use ck_economy::{Journey, Modes, NearbyPlace, Paces, Party, Way, Ways};
use ck_sim::travel::{TravelProfile, TravelRules, WayState};
use num_rational::BigRational;

use super::expedition_route::{JourneyBuilder, scaled_by_mode};
use super::stretch_tables::StretchTables;
use super::trade_bounds::Geometry;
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
}

/// What the searches cost, for the evidence (11d.2 rule 3).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct SearchCounts {
    /// Forward single-source searches run.
    pub(crate) forward: u64,
    /// Reverse single-source searches run.
    pub(crate) reverse: u64,
    /// Searches run with no frontier, because none was proved enough (CK-460). Both directions.
    pub(crate) complete: u64,
    /// Searches given a frontier that ended before it, having settled every state there is to settle. Both directions.
    pub(crate) exhausted: u64,
    /// Searches run again further because a kept one did not reach what was asked of it (CK-460). Both directions.
    pub(crate) grown: u64,
    /// Of them, those a way asked for at a place the kept search did not reach.
    pub(crate) grown_for_a_way: u64,
    /// Planners made (the measure of the ways and the water graph for one effective profile).
    pub(crate) planners: u64,
    /// Clipped ways built.
    pub(crate) journeys: u64,
    /// The time spent making planners, running the forward searches, the reverse searches and clipping ways, for the evidence.
    pub(crate) planner_time: std::time::Duration,
    pub(crate) forward_time: std::time::Duration,
    pub(crate) reverse_time: std::time::Duration,
    pub(crate) journey_time: std::time::Duration,
    /// How many ways were clipped (the rest were read from the clipped ways already built) and the time that took.
    pub(crate) clips: u64,
    pub(crate) clip_time: std::time::Duration,
    /// The bounds of [`super::trade_bounds`] made (a screen of one home for one party), and the time they took, searches excepted.
    pub(crate) screens: u64,
    pub(crate) screen_time: std::time::Duration,
    /// The places a screen left in, over all screens, and the places it left out.
    pub(crate) screened_in: u64,
    pub(crate) screened_out: u64,
}

/// A tally of the searches, held by whoever watches (the evidence's harness, the cases) and handed to the network.
pub(crate) type SearchWatch = Arc<std::sync::Mutex<SearchCounts>>;

/// A party at its paces on each mode: the effective profile a search is made for.
type Key = (String, bool, Paces);

/// A kept search: the home, the effective profile, and whether it watches the nodes of the bounds.
type Slot = (String, Key, bool);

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

/// A screen: the home, the party (its profile and whether it is a boat alone) and the limit.
type ScreenKey = (String, (String, bool), u64);

/// How far a search has to reach.
#[derive(Clone, Debug)]
enum Reach {
    /// To the end.
    Complete,
    /// Every place whose quickest time is at most this many hours.
    Within(BigRational),
}

/// Whether a kept search reaches as far as asked.
fn covers(routes: &Routes, reach: &Reach) -> bool {
    match (routes.frontier(), reach) {
        (None, _) => true,
        (Some(_), Reach::Complete) => false,
        (Some(have), Reach::Within(need)) => have >= need,
    }
}

/// The state of every stretch as a new game starts, as the searches read it.
pub(crate) fn starting_states(scenario: &ck_map::Scenario) -> BTreeMap<u64, WayState> {
    super::travel::current_way_states(&super::stretch::starting(scenario.network.as_ref()))
}

/// What the bounds of one effective profile hold for the present states: the discs of the places and what a clip can remove at each.
struct Bounds {
    geometry: Arc<Geometry>,
    /// What a clip removes at most from the start of a way from each place, in hours at the fastest paces.
    allowance: BTreeMap<String, BigRational>,
    /// The greatest of them.
    most: BigRational,
}

/// How far the searches of a look that follows a screen have to reach (CK-460): the greatest quickest time, at the fastest paces, of
/// a place the screen kept, forward and reverse. The searches of a look are at slower paces, which is where their frontier is scaled.
#[derive(Clone, Debug)]
struct Hint {
    fastest: Paces,
    out: Option<BigRational>,
    back: Option<BigRational>,
}

/// The network for a game's looks.
pub(crate) struct NetworkWays {
    network: Arc<TradeNetwork>,
    states: BTreeMap<u64, WayState>,
    /// Whether `begin` has been told the states of a game yet.
    began: bool,
    planners: BTreeMap<Key, TravelPlanner>,
    /// The transitions of the network for each effective profile and the present states, shared by every search of it.
    graphs: BTreeMap<Key, Arc<TransitionGraph>>,
    forward: BTreeMap<Slot, Routes>,
    reverse: BTreeMap<Slot, Routes>,
    journeys: BTreeMap<(String, String, Key, bool, bool), Option<Journey>>,
    /// The clipped ways already built, by the itinerary they clip: the way a pair of places is clipped to depends on the itinerary the
    /// search chose and not on the pace it was searched at, and many paces choose one itinerary.
    clipped: BTreeMap<ClippedKey, Journey>,
    /// The exact tables of the land stretches the clips place points along, made once for the game (CK-455).
    tables: StretchTables,
    /// The network's ways, measured once for every planner (the measure does not depend on the profile; CK-455).
    measured: Option<Arc<Vec<ck_sim::travel::LandWay>>>,
    /// The discs of the places against each profile's transitions, made once for the game (`None` when a bound cannot be made).
    geometry: BTreeMap<(String, bool), Option<Arc<Geometry>>>,
    /// The bounds of each effective profile at the fastest paces for the present states.
    bounds: BTreeMap<Key, Option<Arc<Bounds>>>,
    /// What the last screen of each home for each party found, for the frontier of the searches that follow it.
    hints: BTreeMap<(String, (String, bool)), Hint>,
    /// The places the network reaches from each home for each party and back, which does not change with the stretches' states.
    reached: BTreeMap<(String, (String, bool)), Vec<String>>,
    /// The places each screen kept, by home, party and limit: the same screen is asked for by every trader of a place with that limit.
    screened: BTreeMap<ScreenKey, Option<Vec<String>>>,
    /// Where the searches are tallied, for the evidence's harness and the cases; the game gives none and keeps no counts.
    watch: Option<SearchWatch>,
}

impl NetworkWays {
    pub(crate) fn new(network: Arc<TradeNetwork>, watch: Option<SearchWatch>) -> Self {
        Self {
            network,
            states: BTreeMap::new(),
            began: false,
            planners: BTreeMap::new(),
            graphs: BTreeMap::new(),
            forward: BTreeMap::new(),
            reverse: BTreeMap::new(),
            journeys: BTreeMap::new(),
            clipped: BTreeMap::new(),
            tables: StretchTables::default(),
            measured: None,
            geometry: BTreeMap::new(),
            bounds: BTreeMap::new(),
            hints: BTreeMap::new(),
            screened: BTreeMap::new(),
            reached: BTreeMap::new(),
            watch,
        }
    }

    /// Begins an hour with the stretches' states of now. What was kept is dropped when a stretch's state is not what it was (a road's
    /// condition or level, which every search and clip reads) and kept when it is the same, since the network and the rules do not
    /// change within a game (CK-460; the searches were dropped every hour before).
    pub(crate) fn begin(&mut self, states: BTreeMap<u64, WayState>) {
        if self.began && states == self.states {
            return;
        }
        self.began = true;
        self.states = states;
        self.graphs.clear();
        self.forward.clear();
        self.reverse.clear();
        self.journeys.clear();
        self.clipped.clear();
        self.bounds.clear();
        self.hints.clear();
        self.screened.clear();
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
        let mut profile = self
            .network
            .rules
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

    fn node(&self, place: &str) -> Result<u64, String> {
        self.network
            .scenario
            .network
            .as_ref()
            .and_then(|network| network.place_node(place))
            .map(|node| node.id)
            .ok_or_else(|| format!("place {place} is not on the network"))
    }

    /// The planner for an effective profile, made once.
    fn planner(&mut self, key: &Key, party: &Party) -> Result<(), String> {
        if !self.planners.contains_key(key) {
            let started = std::time::Instant::now();
            let effective = scaled_by_mode(&self.base(party)?, key.2);
            if self.measured.is_none() {
                self.measured = Some(Arc::new(super::travel::measure_ways(
                    &self.network.scenario,
                    &self.network.rules,
                )?));
            }
            let planner = TravelPlanner::with_ways(
                &self.network.scenario,
                &effective,
                &self.network.rules,
                Arc::clone(self.measured.as_ref().ok_or("ways not measured")?),
            )?;
            let spent = started.elapsed();
            self.note(|counts| {
                counts.planners += 1;
                counts.planner_time += spent;
            });
            self.planners.insert(key.clone(), planner);
        }
        Ok(())
    }

    /// The transitions of the network for an effective profile and the present states, made once for them.
    fn graph(&mut self, key: &Key, party: &Party) -> Result<Arc<TransitionGraph>, String> {
        if let Some(graph) = self.graphs.get(key) {
            return Ok(Arc::clone(graph));
        }
        self.planner(key, party)?;
        let graph = self.planners[key].graph(&self.network.scenario, &self.states)?;
        self.graphs.insert(key.clone(), Arc::clone(&graph));
        Ok(graph)
    }

    /// Makes the search from `home` (forward) or into it (reverse) for an effective profile reach as far as `reach` says, unless the one
    /// kept already does. A search that has to go further than the one kept is made again from the start and replaces it. With a
    /// `geometry` it also settles the labels of the nodes the bounds read (CK-460).
    fn search(
        &mut self,
        home: &str,
        key: &Key,
        party: &Party,
        backward: bool,
        reach: &Reach,
        geometry: Option<&Geometry>,
    ) -> Result<(), String> {
        let slot: Slot = (home.to_owned(), key.clone(), geometry.is_some());
        let kept = if backward {
            self.reverse.get(&slot)
        } else {
            self.forward.get(&slot)
        };
        if kept.is_some_and(|routes| covers(routes, reach)) {
            return Ok(());
        }
        let replaces = kept.is_some();
        let graph = self.graph(key, party)?;
        let node = self.node(home)?;
        let frontier = match reach {
            Reach::Within(hours) => Some(hours),
            Reach::Complete => None,
        };
        let watch: &[u64] = geometry.map_or(&[][..], Geometry::watch);
        let started = std::time::Instant::now();
        let routes = if backward {
            TransitionGraph::reverse(&graph, node, frontier, watch)?
        } else {
            TransitionGraph::forward(&graph, node, frontier, watch)?
        };
        let spent = started.elapsed();
        let unbounded = frontier.is_none();
        self.note(|counts| {
            if backward {
                counts.reverse += 1;
                counts.reverse_time += spent;
            } else {
                counts.forward += 1;
                counts.forward_time += spent;
            }
            counts.complete += u64::from(unbounded);
            counts.exhausted += u64::from(!unbounded && routes.frontier().is_none());
            counts.grown += u64::from(replaces);
        });
        if backward {
            self.reverse.insert(slot, routes);
        } else {
            self.forward.insert(slot, routes);
        }
        Ok(())
    }

    /// How far to search at the paces of `key` for a home whose last screen was at the fastest paces: the screen's greatest time of a
    /// place it kept, at the fastest paces, slowed by how much slower the paces are, with a margin for the rounding of the speeds. Only
    /// where to begin: a search that does not reach the place asked for grows (`way`). Complete when there was no screen.
    fn first_reach(&self, home: &str, key: &Key, backward: bool) -> Reach {
        // A search a screen made at these very paces is the place to begin: it reaches as far as the bound asked, and a way it does not
        // reach grows it.
        let watched: Slot = (home.to_owned(), key.clone(), true);
        let kept = if backward {
            self.reverse.get(&watched)
        } else {
            self.forward.get(&watched)
        };
        if let Some(routes) = kept {
            return routes
                .frontier()
                .map_or(Reach::Complete, |have| Reach::Within(have.clone()));
        }
        let Some(hint) = self.hints.get(&(home.to_owned(), (key.0.clone(), key.1))) else {
            return Reach::Complete;
        };
        let basis = if backward { &hint.back } else { &hint.out };
        let Some(basis) = basis else {
            return Reach::Complete;
        };
        let mut slowest = BigRational::from_integer(1.into());
        for (pace, top) in [
            (key.2.land, hint.fastest.land),
            (key.2.water, hint.fastest.water),
        ] {
            if pace != 0 {
                let ratio = BigRational::new(top.into(), pace.into());
                if ratio > slowest {
                    slowest = ratio;
                }
            }
        }
        Reach::Within(
            basis * slowest * BigRational::new(21.into(), 20.into())
                + BigRational::from_integer(1.into()),
        )
    }

    /// The discs and what a clip can remove for an effective profile at the fastest paces and the present states, or `None` when they
    /// cannot be made (the places are then screened by nothing).
    fn bounds(&mut self, key: &Key, party: &Party) -> Result<Option<Arc<Bounds>>, String> {
        if let Some(found) = self.bounds.get(key) {
            return Ok(found.clone());
        }
        let graph = self.graph(key, party)?;
        let geometry_key = (key.0.clone(), key.1);
        let geometry = if let Some(found) = self.geometry.get(&geometry_key) {
            found.clone()
        } else {
            let built = Geometry::build(
                &self.network,
                self.planners[key].ways(),
                &graph,
                Some(&self.tables),
            )
            .ok()
            .map(Arc::new);
            self.geometry.insert(geometry_key, built.clone());
            built
        };
        let made = match geometry {
            Some(geometry) => self.allowances(key, party, &graph, geometry),
            None => None,
        };
        self.bounds.insert(key.clone(), made.clone());
        Ok(made)
    }

    /// What a clip removes at most from the start of a way from each place, for the present states (`None` when a leg cannot be read).
    fn allowances(
        &self,
        key: &Key,
        party: &Party,
        graph: &Arc<TransitionGraph>,
        geometry: Arc<Geometry>,
    ) -> Option<Arc<Bounds>> {
        let base = self.base(party).ok()?;
        let builder = JourneyBuilder::with_planner(
            &self.network.scenario,
            &self.network.rules,
            &base,
            &self.planners[key],
            &self.states,
            self.network.radius_m,
            Some(&self.tables),
        );
        let none = Routes::none(graph);
        let mut allowance = BTreeMap::new();
        let mut most = BigRational::from_integer(0.into());
        for name in geometry.names() {
            let hours = geometry
                .allowance(name, graph, &builder, &none, key.2)
                .ok()?;
            if hours > most {
                most = hours.clone();
            }
            allowance.insert(name.to_owned(), hours);
        }
        Some(Arc::new(Bounds {
            geometry,
            allowance,
            most,
        }))
    }

    /// The greatest time into `home`, at the fastest paces, from a node a transition touching home's disc leaves (CK-460, `Theta`), found
    /// by reverse searches that go no further than they must: they double from a few hours until every such node is settled.
    fn theta(
        &mut self,
        home: &str,
        key: &Key,
        party: &Party,
        bounds: &Bounds,
    ) -> Result<Option<BigRational>, String> {
        let Some(here) = bounds.geometry.place(home) else {
            return Ok(None);
        };
        let mut frontier = BigRational::from_integer(4.into());
        loop {
            self.search(
                home,
                key,
                party,
                true,
                &Reach::Within(frontier.clone()),
                Some(&bounds.geometry),
            )?;
            let routes = &self.reverse[&(home.to_owned(), key.clone(), true)];
            let mut theta = BigRational::from_integer(0.into());
            let mut known = true;
            for &node in here.touch() {
                match routes.watched(node) {
                    Some(hours) => {
                        if *hours > theta {
                            theta = hours.clone();
                        }
                    }
                    // Not settled: over the frontier, or not reached at all when the search is complete.
                    None => known &= routes.frontier().is_none(),
                }
            }
            if known {
                return Ok(Some(theta));
            }
            frontier = routes
                .frontier()
                .map_or(frontier, |have| have * BigRational::from_integer(2.into()));
        }
    }

    /// The places of `home` for `party` that a bound does not put over `limit` hours (CK-460), or `None` when no bound can be made.
    #[expect(
        clippy::too_many_lines,
        reason = "One screen: the two searches to their frontiers, the bound of each place, the hint for the searches that follow."
    )]
    fn screen(
        &mut self,
        home: &str,
        party: &Party,
        fastest: Paces,
        limit: u64,
    ) -> Result<Option<Vec<String>>, String> {
        let key: Key = (party.profile.clone(), party.boat_only, fastest);
        let Some(bounds) = self.bounds(&key, party)? else {
            return Ok(None);
        };
        if bounds.geometry.place(home).is_none() {
            return Ok(None);
        }
        let one = BigRational::from_integer(1.into());
        let limit = BigRational::from_integer(limit.into());
        let allowance_home = bounds.allowance[home].clone();
        // The way out reaches the places a plan can be within the limit of: a place the search does not settle takes longer than the
        // frontier, so a way to it whose time is over the limit once what a clip removes at home is allowed for.
        let out_frontier = &limit + &allowance_home + &one;
        self.search(
            home,
            &key,
            party,
            false,
            &Reach::Within(out_frontier.clone()),
            Some(&bounds.geometry),
        )?;
        // The way back: first how far home is from the nodes a transition touching its disc leaves (Theta), by searches that stop
        // soon, then one search as far as the limit, Theta and the most any place's clip removes ask for.
        let theta = self.theta(home, &key, party, &bounds)?;
        if let Some(theta) = &theta {
            let back_frontier = &limit + theta + &bounds.most + &one;
            self.search(
                home,
                &key,
                party,
                true,
                &Reach::Within(back_frontier),
                Some(&bounds.geometry),
            )?;
        } else {
            // Theta is not known: nothing is taken from the way back, and it is searched as far as the limit and a clip ask for.
            let back_frontier = &limit + &bounds.most + &one;
            self.search(
                home,
                &key,
                party,
                true,
                &Reach::Within(back_frontier),
                Some(&bounds.geometry),
            )?;
        }
        let started = std::time::Instant::now();
        let forward = &self.forward[&(home.to_owned(), key.clone(), true)];
        let reverse = &self.reverse[&(home.to_owned(), key.clone(), true)];
        let zero = BigRational::from_integer(0.into());
        let mut kept = Vec::new();
        let (mut out_reach, mut back_reach) = (zero.clone(), zero.clone());
        let mut left_out = 0_u64;
        for name in bounds.geometry.names() {
            if name == home {
                continue;
            }
            let Some(place) = bounds.geometry.place(name) else {
                continue;
            };
            let id = place.id();
            // Reachable both ways, as `destinations` finds it: a place the search settled has its way; one it did not is over the
            // frontier, or not reached when the search is complete.
            let out = forward.to(id).map(|path| path.hours.clone());
            let back = reverse.to(id).map(|path| path.hours.clone());
            if (out.is_none() && forward.frontier().is_none())
                || (back.is_none() && reverse.frontier().is_none())
            {
                left_out += 1;
                continue;
            }
            let out_hours = out.or_else(|| forward.frontier().cloned());
            let back_hours = back.or_else(|| reverse.frontier().cloned());
            // The least time at the fastest paces to a node a transition touching the place's disc leaves.
            let phi = if place.touch().is_empty() {
                Some(zero.clone())
            } else {
                place
                    .touch()
                    .iter()
                    .filter_map(|&node| {
                        forward
                            .watched(node)
                            .cloned()
                            .or_else(|| forward.frontier().cloned())
                    })
                    .min()
            };
            let Some(phi) = phi else {
                // No transition touching the disc is reached: no way ends in it.
                left_out += 1;
                continue;
            };
            let way_out = (&phi - &allowance_home).max(zero.clone());
            let way_back = match (&theta, &back_hours) {
                (Some(theta), Some(back)) => {
                    (back - theta - &bounds.allowance[name]).max(zero.clone())
                }
                _ => zero.clone(),
            };
            if &way_out + &way_back > limit {
                left_out += 1;
                continue;
            }
            if let Some(hours) = &out_hours
                && *hours > out_reach
            {
                out_reach = hours.clone();
            }
            if let Some(hours) = &back_hours
                && *hours > back_reach
            {
                back_reach = hours.clone();
            }
            kept.push(name.to_owned());
        }
        let spent = started.elapsed();
        self.hints.insert(
            (home.to_owned(), (key.0.clone(), key.1)),
            Hint {
                fastest,
                out: Some(out_reach),
                back: Some(back_reach),
            },
        );
        self.note(|counts| {
            counts.screens += 1;
            counts.screen_time += spent;
            counts.screened_in += kept.len() as u64;
            counts.screened_out += left_out;
        });
        Ok(Some(kept))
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
        // Reachability does not depend on the pace (a pace only scales the speeds), so the edges are those of walking pace on both modes,
        // and it does not depend on the times at all: a place is reached when a chain of edges leads to it, forward from home and into
        // it from the place, which a walk over the edges finds (CK-460: the searches that found it were the cost of a look with no place
        // left to evaluate, which needs the places the network reaches only for its reason).
        let key: Key = (party.profile.clone(), party.boat_only, Paces::uniform(1000));
        let slot = (home.to_owned(), (key.0.clone(), key.1));
        if let Some(found) = self.reached.get(&slot) {
            return Ok(found.clone());
        }
        let graph = self.graph(&key, party)?;
        let network = self
            .network
            .scenario
            .network
            .as_ref()
            .ok_or("scenario has no network")?;
        let places: Vec<(&String, u64)> = network
            .nodes
            .iter()
            .filter(|node| node.kind == ck_map::LandNodeKind::Place)
            .filter_map(|node| Some((node.place.as_ref()?, node.id)))
            .collect();
        let ids: Vec<u64> = places.iter().map(|(_, id)| *id).collect();
        let linked = graph.connected(self.node(home)?, &ids)?;
        let found: Vec<String> = places
            .iter()
            .zip(linked)
            .filter(|((name, _), linked)| name.as_str() != home && *linked)
            .map(|((name, _), _)| (*name).clone())
            .collect();
        self.reached.insert(slot, found.clone());
        Ok(found)
    }

    fn candidates(
        &mut self,
        home: &str,
        party: &Party,
        fastest: Paces,
        limit_hours: u64,
    ) -> Result<Option<Vec<String>>, String> {
        let slot = (
            home.to_owned(),
            (party.profile.clone(), party.boat_only),
            limit_hours,
        );
        if let Some(found) = self.screened.get(&slot) {
            return Ok(found.clone());
        }
        let found = self.screen(home, party, fastest, limit_hours)?;
        self.screened.insert(slot, found.clone());
        Ok(found)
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
    ) -> Result<Option<BigRational>, String> {
        let paces = Paces::uniform(1000);
        match self.way(home, other, party, paces, Way::Out, false) {
            Ok(journey) => Ok(journey.map(|journey| journey.hours(paces))),
            // A way that never leaves the radius of home is a valid way of no time (the expedition chooser keeps neighbours away from
            // it; the opening's nearness does not).
            Err(problem) if problem == super::expedition_route::WITHIN_RADIUS => {
                Ok(Some(BigRational::from_integer(0.into())))
            }
            Err(problem) => Err(problem),
        }
    }

    fn farther_than(
        &mut self,
        home: &str,
        other: &str,
        party: &Party,
        hours: &BigRational,
    ) -> Result<bool, String> {
        // The nearness is read at walking pace on every mode, so the bound is at exactly those paces: no pace is faster.
        let key: Key = (party.profile.clone(), party.boat_only, Paces::uniform(1000));
        let Some(bounds) = self.bounds(&key, party)? else {
            return Ok(false);
        };
        let (Some(here), Some(there)) = (bounds.geometry.place(home), bounds.geometry.place(other))
        else {
            return Ok(false);
        };
        let _ = here;
        let allowance = bounds.allowance[home].clone();
        let frontier = hours + &allowance + BigRational::from_integer(1.into());
        self.search(
            home,
            &key,
            party,
            false,
            &Reach::Within(frontier),
            Some(&bounds.geometry),
        )?;
        let forward = &self.forward[&(home.to_owned(), key, true)];
        if there.touch().is_empty() {
            return Ok(false);
        }
        // The least time to a node a transition touching the disc of `other` leaves; a node not settled takes longer than the
        // frontier, and none is reached at all when the search is complete and no way ends in the disc.
        let reach = there
            .touch()
            .iter()
            .filter_map(|&node| {
                forward
                    .watched(node)
                    .cloned()
                    .or_else(|| forward.frontier().cloned())
            })
            .min();
        Ok(reach.is_none_or(|reach| reach - allowance > *hours))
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

impl NetworkWays {
    /// One way of a trip, with its geometry frozen or not.
    #[expect(
        clippy::too_many_lines,
        reason = "One way: the search as far as it must reach, the clip it gives and the tallies, in order."
    )]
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
        let cached = (
            home.to_owned(),
            other.to_owned(),
            key.clone(),
            way == Way::Out,
            geometry,
        );
        if let Some(found) = self.journeys.get(&cached) {
            return Ok(found.clone());
        }
        let backward = way == Way::Back;
        let (home_node, other_node) = (self.node(home)?, self.node(other)?);
        // A search a screen made at these very paces, which settles the labels of the bounds besides what a way reads, serves as well.
        let watched: Slot = (home.to_owned(), key.clone(), true);
        let kept_watched = if backward {
            self.reverse.contains_key(&watched)
        } else {
            self.forward.contains_key(&watched)
        };
        let geometry_of = if kept_watched {
            self.geometry
                .get(&(key.0.clone(), key.1))
                .cloned()
                .flatten()
        } else {
            None
        };
        let slot: Slot = (home.to_owned(), key.clone(), geometry_of.is_some());
        // Search as far as the place's last screen says is enough, and further while the place is not reached: a place the search
        // does not settle is over its frontier, not unreachable, unless the search is complete.
        let mut reach = self.first_reach(home, &key, backward);
        loop {
            self.search(home, &key, party, backward, &reach, geometry_of.as_deref())?;
            let routes = if backward {
                &self.reverse[&slot]
            } else {
                &self.forward[&slot]
            };
            if routes.to(other_node).is_some() {
                break;
            }
            match routes.frontier() {
                None => break,
                Some(have) => {
                    reach = Reach::Within(have * BigRational::from_integer(2.into()));
                    self.note(|counts| counts.grown_for_a_way += 1);
                }
            }
        }
        let base = self.base(party)?;
        let routes = if backward {
            &self.reverse[&slot]
        } else {
            &self.forward[&slot]
        };
        let (from, to) = if backward {
            (other_node, home_node)
        } else {
            (home_node, other_node)
        };
        // A place the network does not connect for this party has no way, which is not an error: both searches answer for `other`.
        let started = std::time::Instant::now();
        let found = if let Some(path) = routes.to(other_node) {
            let modes = (key.2.land != 0, key.2.water != 0);
            let clip = (
                (party.profile.clone(), party.boat_only, modes.0, modes.1),
                home.to_owned(),
                other.to_owned(),
                way == Way::Out,
                geometry,
                routes.stable_edges(path),
            );
            if let Some(known) = self.clipped.get(&clip) {
                Some(known.clone())
            } else {
                let builder = JourneyBuilder::with_planner(
                    &self.network.scenario,
                    &self.network.rules,
                    &base,
                    &self.planners[&key],
                    &self.states,
                    self.network.radius_m,
                    Some(&self.tables),
                );
                let clip_started = std::time::Instant::now();
                let journey = builder.way_in(routes, from, to, backward, geometry)?;
                let spent = clip_started.elapsed();
                self.note(|counts| {
                    counts.clips += 1;
                    counts.clip_time += spent;
                });
                let built = Journey {
                    legs: journey.legs,
                    arrival: journey.arrival,
                };
                self.clipped.insert(clip, built.clone());
                Some(built)
            }
        } else {
            None
        };
        let spent = started.elapsed();
        self.note(|counts| {
            counts.journeys += 1;
            counts.journey_time += spent;
        });
        self.journeys.insert(cached, found.clone());
        Ok(found)
    }
}

#[cfg(test)]
mod tests {
    use std::fmt::Write as _;

    use num_rational::BigRational;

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

    fn network_ways() -> (NetworkWays, SearchWatch, BTreeMap<u64, WayState>) {
        let (scenario, rules, states) = world();
        let neighbours = super::super::setup::trade_neighbours(&scenario);
        let network = Arc::new(TradeNetwork {
            scenario,
            rules,
            neighbours,
            radius_m: 2000,
        });
        let watch = SearchWatch::default();
        let mut ways = NetworkWays::new(network, Some(Arc::clone(&watch)));
        ways.begin(states.clone());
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

    fn hours(journey: &Journey, pace: u32) -> BigRational {
        journey
            .legs
            .iter()
            .fold(BigRational::from_integer(0.into()), |sum, leg| {
                sum + leg.hours(pace)
            })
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
                        .fold(BigRational::from_integer(0.into()), |sum, leg| {
                            sum + &leg.hours
                        });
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
    ) -> Option<BigRational> {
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

    /// The clipped round trip of the way that is quickest at the paces themselves, which a search that followed the load would have given
    /// before CK-465: the screen bounds it too, since it bounds every clipped way.
    fn quickest_round_trip(
        ways: &mut NetworkWays,
        home: &str,
        other: &str,
        party: &Party,
        paces: Paces,
    ) -> Option<BigRational> {
        let out = ways
            .way(home, other, party, paces, Way::Out, false)
            .ok()??;
        let back = ways
            .way(home, other, party, paces, Way::Back, false)
            .ok()??;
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

    /// CK-465 rule 4, the limit edge: the clipped round trip of the way that is quickest at the fastest paces can be longer than the usual
    /// route's (the search chooses by the whole time and the clip then removes what lies inside the visiting radii), so a screen that
    /// read the first would leave out a place the usual route reaches within the limit. Cork to Naas for the currach is such a pair: the
    /// limit is set between the two, and the screen keeps the place.
    #[test]
    fn the_screen_keeps_a_place_whose_usual_route_fits_the_limit_though_the_quickest_way_at_the_fastest_paces_does_not()
     {
        let (mut ways, _, _) = network_ways();
        let currach = party("currach", false);
        let (home, place) = ("cork", "naas");
        let usual = round_trip(&mut ways, home, place, &currach, fastest()).expect("a usual route");
        let quickest =
            quickest_round_trip(&mut ways, home, place, &currach, fastest()).expect("a way");
        assert!(
            usual < quickest,
            "the usual route keeps less after the clip: {usual} against {quickest}"
        );
        let limit = u64::try_from(usual.ceil().to_integer()).unwrap();
        let limit_hours = BigRational::from_integer(limit.into());
        assert!(
            usual <= limit_hours && limit_hours < quickest,
            "{usual} <= {limit} < {quickest}"
        );
        let kept = ways
            .candidates(home, &currach, fastest(), limit)
            .unwrap()
            .expect("a bound");
        assert!(
            kept.contains(&place.to_owned()),
            "the place whose usual route fits {limit} hours is kept"
        );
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
            plain.begin(states.clone());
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
        ways.begin(worn);
        let next = ways
            .journey(home, &place, &cart, Modes::LAND, Way::Out)
            .unwrap()
            .unwrap();
        assert_eq!(next, other, "the next request is given the other route");
        assert_ne!(next.legs, kept.legs);
    }

    /// CK-460 section 1: a look is given the places a plan to can be within its limit, not every place the network reaches, and the
    /// searches it makes are kept while no stretch changes. A place left out has a clipped round trip over the limit at the fastest paces
    /// (so at every pace), and a place a plan can fit is never left out.
    #[test]
    fn a_look_is_given_the_places_not_proved_over_its_limit_and_the_searches_are_kept_while_no_stretch_changes()
     {
        let (mut ways, watch, states) = network_ways();
        let cart = party("cart", false);
        let reached = ways.destinations("tara", &cart).unwrap();
        assert!(!reached.contains(&"tara".to_owned()));
        assert!(reached.contains(&"clonmacnoise".to_owned()));
        assert!(
            reached.len() > 40,
            "every place the network reaches, far ones too: {}",
            reached.len()
        );
        assert_eq!(
            {
                let counts = watch.lock().unwrap();
                (counts.forward, counts.reverse, counts.planners)
            },
            (0, 0, 1),
            "the places the network reaches are found by a walk over the edges, not by searches"
        );
        let limit = 48;
        let kept = ways
            .candidates("tara", &cart, fastest(), limit)
            .unwrap()
            .expect("the network can bound a place");
        assert!(
            kept.iter().all(|place| reached.contains(place)),
            "a place is given only if the network reaches it"
        );
        assert!(
            kept.len() < reached.len(),
            "a limit of {limit} hours leaves some of the {} places out: {} kept",
            reached.len(),
            kept.len()
        );
        let bound = BigRational::from_integer(limit.into());
        let (mut fitting, mut over) = (0, 0);
        for place in &reached {
            let Some(round) = round_trip(&mut ways, "tara", place, &cart, fastest()) else {
                continue;
            };
            if kept.contains(place) {
                continue;
            }
            assert!(
                round > bound,
                "{place} is left out but its clipped round trip is {round} hours"
            );
            over += 1;
        }
        for place in &kept {
            if let Some(round) = round_trip(&mut ways, "tara", place, &cart, fastest())
                && round <= bound
            {
                fitting += 1;
            }
        }
        assert!(over > 0 && fitting > 0, "{over} over, {fitting} fitting");
        // The searches of a screen stop at a frontier, and what is asked of them afterwards is the same as a complete search gives.
        let (complete, run) = {
            let counts = watch.lock().unwrap();
            (counts.complete, counts.forward + counts.reverse)
        };
        assert!(complete < run, "some search stopped at a frontier");
        // Asked again with the stretches as they were, nothing is searched again; a stretch that changed drops what was kept.
        let before = {
            let counts = watch.lock().unwrap();
            (counts.forward, counts.reverse)
        };
        ways.begin(states.clone());
        ways.candidates("tara", &cart, fastest(), limit).unwrap();
        ways.journey("tara", "clonmacnoise", &cart, Modes::BOTH, Way::Out)
            .unwrap();
        assert_eq!(
            {
                let counts = watch.lock().unwrap();
                (counts.forward, counts.reverse)
            },
            before,
            "an hour with the same stretches searches nothing again"
        );
        let mut changed = states;
        for way in changed.values_mut().filter(|way| way.road) {
            way.condition = way.condition.saturating_sub(100).max(1);
        }
        ways.begin(changed);
        ways.candidates("tara", &cart, fastest(), limit).unwrap();
        assert!(
            watch.lock().unwrap().forward > before.0,
            "a stretch whose condition changed is searched afresh"
        );
    }

    /// CK-460: the places the network reaches from home are found by a walk over the edges now, and are exactly the places a complete
    /// forward search from home and a complete reverse search into it both reach, for the cart, the currach and a boat alone.
    #[test]
    fn the_places_a_walk_over_the_edges_reaches_are_those_complete_searches_reach() {
        let (mut ways, _, _) = network_ways();
        let homes: Vec<String> = {
            let network = ways.network.scenario.network.as_ref().unwrap();
            network
                .nodes
                .iter()
                .filter(|node| node.kind == ck_map::LandNodeKind::Place)
                .filter_map(|node| node.place.clone())
                .collect()
        };
        let mut compared = 0;
        for home in homes.iter().step_by(5) {
            for party in [
                party("cart", false),
                party("currach", false),
                party("currach", true),
            ] {
                let walked = ways.destinations(home, &party).unwrap();
                let key: Key = (party.profile.clone(), party.boat_only, Paces::uniform(1000));
                ways.search(home, &key, &party, false, &Reach::Complete, None)
                    .unwrap();
                ways.search(home, &key, &party, true, &Reach::Complete, None)
                    .unwrap();
                let slot: Slot = (home.clone(), key, false);
                let searched: Vec<String> = homes
                    .iter()
                    .filter(|place| {
                        let node = ways.node(place).unwrap();
                        place.as_str() != home
                            && ways.forward[&slot].to(node).is_some()
                            && ways.reverse[&slot].to(node).is_some()
                    })
                    .cloned()
                    .collect();
                let mut walked_sorted = walked.clone();
                walked_sorted.sort();
                let mut searched_sorted = searched;
                searched_sorted.sort();
                assert_eq!(walked_sorted, searched_sorted, "{home} for {party:?}");
                compared += walked.len();
            }
        }
        assert!(compared > 100, "{compared} places compared");
    }

    /// CK-460 review 1: a landing's water contact is placed by the empty water leg between boarding and landing, and can be the first
    /// point of a way inside a disc when the lines from both landings to the shore miss it and no water step touches it. The contact is
    /// then a node the disc is touched from, for the round-trip screen and the opening's bound, in both directions.
    #[test]
    fn a_landing_contact_inside_a_disc_that_no_line_to_the_shore_touches_is_a_node_the_disc_is_touched_from()
     {
        let (scenario, rules, states) = fixture();
        let make = |scenario: ck_map::Scenario| {
            let network = Arc::new(TradeNetwork {
                scenario,
                rules: rules.clone(),
                neighbours: BTreeMap::new(),
                radius_m: 2000,
            });
            let mut ways = NetworkWays::new(network, None);
            ways.begin(states.clone());
            ways
        };
        let key: Key = ("currach".to_owned(), false, Paces::uniform(1000));
        let currach = party("currach", false);
        // A cell next to place `a` that no transition of the water graph enters or leaves: an isolated contact.
        let mut plain = make(scenario.clone());
        let graph = plain.graph(&key, &currach).unwrap();
        let network = scenario.network.as_ref().unwrap();
        // The place farthest from the landing's shore and node, so that no line the landing draws comes near its disc.
        let landing = network
            .landings
            .iter()
            .find(|landing| landing.cell.is_some())
            .expect("an open contact");
        let landing_node = network
            .nodes
            .iter()
            .find(|node| node.id == landing.node)
            .unwrap()
            .cell;
        let far = |cell: [i32; 2]| {
            [landing.shore, landing_node]
                .iter()
                .map(|at| (at[0] - cell[0]).abs().max((at[1] - cell[1]).abs()))
                .min()
                .unwrap()
        };
        let (name, place) = network
            .nodes
            .iter()
            .filter(|node| node.kind == ck_map::LandNodeKind::Place)
            .map(|node| (node.place.clone().unwrap(), node.cell))
            .max_by_key(|(_, cell)| far(*cell))
            .unwrap();
        assert!(
            far(place) > 4,
            "a place more than four cells (3.4 km) from the landing's lines"
        );
        let (width, joints, base) = (
            u64::from(scenario.map.data.crop.width),
            network.joints.len() as u64,
            network.nodes.len() as u64,
        );
        let cell_id = |cell: [i32; 2]| {
            base + joints
                + u64::try_from(cell[1]).unwrap() * width
                + u64::try_from(cell[0]).unwrap()
        };
        let contact = (-1..=1)
            .flat_map(|dy| (-1..=1).map(move |dx| [place[0] + dx, place[1] + dy]))
            .filter(|cell| cell[0] >= 0 && cell[1] >= 0)
            .find(|cell| {
                let id = cell_id(*cell);
                graph
                    .edges()
                    .iter()
                    .all(|edge| edge.from != id && edge.to != id)
            })
            .expect("an isolated cell next to the place");
        let mut scenario = scenario;
        let landing = scenario
            .network
            .as_mut()
            .unwrap()
            .landings
            .iter_mut()
            .find(|landing| landing.cell.is_some())
            .expect("an open contact");
        landing.cell = Some(contact);
        let id = cell_id(contact);
        let mut ways = make(scenario);
        let bounds = ways.bounds(&key, &currach).unwrap().expect("a bound");
        let touch = bounds.geometry.place(&name).unwrap().touch();
        assert!(
            touch.contains(&id),
            "the contact {id} is touched from for place {name}: {touch:?}"
        );
    }

    /// CK-460 section 1.1: the bound never exceeds what it bounds. For several homes, limits and paces at or under the fastest, every
    /// place whose clipped round trip fits the limit is kept by the screen at the fastest paces.
    #[test]
    fn no_place_a_plan_can_reach_within_the_limit_is_ever_left_out() {
        let (mut ways, _, _) = network_ways();
        let cart = party("cart", false);
        let mut checked = 0;
        for home in ["tara", "clonmacnoise"] {
            let reached = ways.destinations(home, &cart).unwrap();
            for limit in [10_u64, 24, 72] {
                let kept = ways
                    .candidates(home, &cart, fastest(), limit)
                    .unwrap()
                    .expect("a bound");
                for paces in [fastest(), on_land(1000), on_land(600)] {
                    for place in &reached {
                        for round in [
                            round_trip(&mut ways, home, place, &cart, paces),
                            quickest_round_trip(&mut ways, home, place, &cart, paces),
                        ]
                        .into_iter()
                        .flatten()
                        {
                            if round <= BigRational::from_integer(limit.into()) {
                                assert!(
                                    kept.contains(place),
                                    "{home} to {place}: a round trip of {round} hours at {paces:?} fits {limit} but the place was left out"
                                );
                                checked += 1;
                            }
                        }
                    }
                }
            }
        }
        assert!(checked > 20, "{checked} fitting round trips were checked");
    }

    /// CK-460 section 1.1, the same property over many homes and the cart, the currach and the currach alone: no place whose clipped
    /// round trip fits the limit at paces at or under the fastest is left out. Slow (a complete search for every party of every home), so
    /// it runs when asked for (`cargo test -- --ignored`).
    #[test]
    #[ignore = "searches every home for three parties at three paces; run on request"]
    fn no_place_a_plan_can_reach_within_the_limit_is_left_out_over_many_homes_and_parties() {
        let (mut ways, _, _) = network_ways();
        let homes: Vec<String> = {
            let network = ways.network.scenario.network.as_ref().unwrap();
            network
                .nodes
                .iter()
                .filter(|node| node.kind == ck_map::LandNodeKind::Place)
                .filter_map(|node| node.place.clone())
                .collect()
        };
        let (mut checked, mut left_out) = (0_u64, 0_u64);
        for (index, home) in homes.iter().enumerate() {
            if index % 3 != 0 {
                continue;
            }
            for party in [
                party("cart", false),
                party("currach", false),
                party("currach", true),
            ] {
                let reached = ways.destinations(home, &party).unwrap();
                let limits = [6_u64, 24, 72];
                let kept: Vec<Vec<String>> = limits
                    .iter()
                    .map(|limit| {
                        ways.candidates(home, &party, fastest(), *limit)
                            .unwrap()
                            .expect("a bound")
                    })
                    .collect();
                for paces in [
                    fastest(),
                    Paces::uniform(1000),
                    Paces {
                        land: 700,
                        water: 500,
                    },
                ] {
                    for place in &reached {
                        let Some(round) = round_trip(&mut ways, home, place, &party, paces) else {
                            continue;
                        };
                        for (limit, kept) in limits.iter().zip(&kept) {
                            if round <= BigRational::from_integer((*limit).into()) {
                                assert!(
                                    kept.contains(place),
                                    "{home} to {place} for {party:?}: {round} hours at {paces:?} fits {limit} but the place was left out"
                                );
                                checked += 1;
                            } else if !kept.contains(place) {
                                left_out += 1;
                            }
                        }
                    }
                }
            }
        }
        assert!(
            checked > 100 && left_out > 100,
            "{checked} fitting, {left_out} left out"
        );
    }

    /// CK-461 with CK-460's screen: the limit measures the travel hours and not the wait for the noon exchange, and the screen counted the
    /// wait as nothing already: a place whose clipped round trip at the fastest paces is within the limit is admitted when the trip with a
    /// day's wait added would not be, and a limit under the travel (by a quarter of an hour) admits nothing it must not.
    #[test]
    fn the_screen_admits_a_place_whose_travel_is_within_the_limit_though_the_trip_with_its_wait_is_not()
     {
        let (mut ways, _, _) = network_ways();
        let cart = party("cart", false);
        let reached = ways.destinations("tara", &cart).unwrap();
        let mut witnesses = 0;
        for place in &reached {
            let Some(travel) = round_trip(&mut ways, "tara", place, &cart, fastest()) else {
                continue;
            };
            let limit = u64::try_from(travel.ceil().to_integer()).unwrap();
            // Within 48 travel hours, with a wait of a day the trip would be over the limit it is held to.
            if limit == 0 || limit > 48 || travel <= BigRational::from_integer(24.into()) {
                continue;
            }
            let kept = ways
                .candidates("tara", &cart, fastest(), limit)
                .unwrap()
                .expect("a bound");
            assert!(
                kept.contains(place),
                "{place}: {travel} travel hours fit {limit} and the wait is not counted"
            );
            witnesses += 1;
        }
        assert!(
            witnesses > 0,
            "a place between 24 and 48 travel hours from Tara"
        );
    }

    /// CK-460 section 1.1: a full-crew fast wagon (1300 per mille on land) can make a round trip that a walker cannot, and the screen
    /// at the fastest paces keeps the place; a place whose round trip is exactly the limit is kept.
    #[test]
    fn a_place_only_a_fast_wagon_can_reach_within_the_limit_is_kept_and_one_exactly_at_it_is_too() {
        let (mut ways, _, _) = network_ways();
        let cart = party("cart", false);
        let walking = on_land(1000);
        let reached = ways.destinations("tara", &cart).unwrap();
        let mut witness = None;
        let mut exact = None;
        for place in &reached {
            let (Some(fast), Some(slow)) = (
                round_trip(&mut ways, "tara", place, &cart, fastest()),
                round_trip(&mut ways, "tara", place, &cart, walking),
            ) else {
                continue;
            };
            let limit = fast.ceil().to_integer();
            if BigRational::from_integer(limit.clone()) < slow && witness.is_none() {
                witness = Some((place.clone(), u64::try_from(limit).unwrap()));
            }
            if fast.is_integer() && exact.is_none() && fast > BigRational::from_integer(1.into()) {
                exact = Some((place.clone(), u64::try_from(fast.to_integer()).unwrap()));
            }
        }
        let (place, limit) = witness.expect("a place the wagon reaches and a walker does not");
        let kept = ways
            .candidates("tara", &cart, fastest(), limit)
            .unwrap()
            .unwrap();
        assert!(
            kept.contains(&place),
            "{place} fits {limit} hours for a wagon at 1300 per mille but a walker needs more"
        );
        if let Some((place, limit)) = exact {
            let kept = ways
                .candidates("tara", &cart, fastest(), limit)
                .unwrap()
                .unwrap();
            assert!(kept.contains(&place), "{place} is exactly {limit} hours");
        }
    }

    /// CK-460 section 1.2 and 1.4: a search stopped at a frontier answers every place at or under it exactly as the complete search
    /// does, one a request needs beyond it grows the kept search and is never read as "not reachable", and a narrow request then a wide
    /// one on the same key reaches the far place.
    #[test]
    fn a_search_kept_to_a_frontier_gives_the_ways_a_complete_one_gives_and_grows_for_a_place_beyond_it()
     {
        let (mut complete, _, _) = network_ways();
        let (mut bounded, watch, _) = network_ways();
        let cart = party("cart", false);
        let key: Key = ("cart".to_owned(), false, on_land(1000));
        let slot: Slot = ("tara".to_owned(), key.clone(), false);
        bounded
            .search(
                "tara",
                &key,
                &cart,
                false,
                &Reach::Within(BigRational::from_integer(20.into())),
                None,
            )
            .unwrap();
        complete
            .search("tara", &key, &cart, false, &Reach::Complete, None)
            .unwrap();
        let near = &bounded.forward[&slot];
        let all = &complete.forward[&slot];
        assert!(near.frontier().is_some() && all.frontier().is_none());
        let (mut inside, mut beyond) = (0, 0);
        for node in 0..200_u64 {
            match (near.to(node), all.to(node)) {
                (Some(a), Some(b)) => {
                    assert_eq!((&a.hours, &a.legs, &a.edges), (&b.hours, &b.legs, &b.edges));
                    assert!(a.hours <= BigRational::from_integer(20.into()));
                    inside += 1;
                }
                (None, Some(b)) => {
                    assert!(b.hours > BigRational::from_integer(20.into()));
                    beyond += 1;
                }
                (Some(_), None) => {
                    panic!("a bounded search reached a place the complete one did not")
                }
                (None, None) => {}
            }
        }
        assert!(inside > 0 && beyond > 0, "{inside} inside, {beyond} beyond");
        // A way to a place beyond the frontier grows the kept search and is the way the complete search gives.
        let far = complete
            .destinations("tara", &cart)
            .unwrap()
            .into_iter()
            .find(|place| {
                let node = bounded.node(place).unwrap();
                bounded.forward[&slot].to(node).is_none()
            })
            .expect("a place beyond the frontier");
        let grown = bounded
            .journey("tara", &far, &cart, Modes::LAND, Way::Out)
            .unwrap();
        let exact = complete
            .journey("tara", &far, &cart, Modes::LAND, Way::Out)
            .unwrap();
        assert!(grown.is_some() && grown == exact);
        assert!(watch.lock().unwrap().grown > 0, "the kept search was grown");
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
        assert!(hours(&back, 1000) > BigRational::from_integer(0.into()));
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
        let limit = BigRational::from_integer(41.into());
        assert!(path.hours <= limit, "{} h", path.hours);
        // The strait itself takes the time the stored 8 km takes at the currach's sea speed, not 300 km's.
        let trip = routes.itinerary(&scenario, &ways, 7, &rules).unwrap();
        assert_eq!(trip.len(), 3, "a transfer at either end");
        let sea = BigRational::from_integer(8000.into())
            / BigRational::from_integer(boat.sea.unwrap().into());
        assert!(
            trip[1].hours >= sea,
            "the strait takes at least its stored length"
        );
        assert!(
            trip[1].hours < BigRational::from_integer(41.into()),
            "{}",
            trip[1].hours
        );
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
            scenario,
            rules,
            neighbours,
            radius_m: 2000,
        });
        let mut ways = NetworkWays::new(network, None);
        ways.begin(states);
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
        let limit = &round + BigRational::from_integer(1.into());
        assert!(
            round <= limit && limit < centre,
            "{round} <= {limit} < {centre}"
        );
    }

    /// CK-460 section 1.2: a retained itinerary can need a search label beyond the limit the centre-to-centre trip is held to, because the
    /// clip removes enough of it to fit. The screen keeps such a place, and the way a look then asks for is the one a complete search
    /// gives, though its centre-to-centre round trip is over the limit.
    #[test]
    fn a_retained_itinerary_that_needs_a_label_past_the_unadjusted_cap_is_kept_and_found() {
        let make = || {
            let (scenario, rules, states) = fixture();
            let network = Arc::new(TradeNetwork {
                scenario,
                rules,
                neighbours: BTreeMap::new(),
                radius_m: 2000,
            });
            let mut ways = NetworkWays::new(network, None);
            ways.begin(states);
            ways
        };
        let cart = party("cart", false);
        let pace = Modes::LAND;
        let mut complete = make();
        let out = complete
            .journey("a", "b", &cart, pace, Way::Out)
            .unwrap()
            .unwrap();
        let back = complete
            .journey("a", "b", &cart, pace, Way::Back)
            .unwrap()
            .unwrap();
        let round = hours(&out, 1000) + hours(&back, 1000);
        let limit = u64::try_from(round.ceil().to_integer()).unwrap();
        // The centre-to-centre round trip of the whole network search is over the limit: the label the search needs is past it.
        let (scenario, rules, states) = fixture();
        let network = scenario.network.as_ref().unwrap();
        let (a, b) = (
            network.place_node("a").unwrap().id,
            network.place_node("b").unwrap().id,
        );
        let planner =
            TravelPlanner::new(&scenario, &rules.profiles["cart"].clone(), &rules).unwrap();
        let centre = &planner
            .routes_from(&scenario, &states, a)
            .unwrap()
            .to(b)
            .unwrap()
            .hours
            + &planner
                .routes_to(&scenario, &states, a)
                .unwrap()
                .to(b)
                .unwrap()
                .hours;
        assert!(
            BigRational::from_integer(limit.into()) < centre,
            "{limit} < {centre}: the clipped trip fits and the centre-to-centre one does not"
        );
        let mut fresh = make();
        let kept = fresh
            .candidates("a", &cart, Paces::uniform(1000), limit)
            .unwrap()
            .expect("a bound");
        assert!(
            kept.contains(&"b".to_owned()),
            "the clipped trip fits {limit}"
        );
        assert_eq!(
            fresh
                .journey("a", "b", &cart, pace, Way::Out)
                .unwrap()
                .unwrap(),
            out
        );
        assert_eq!(
            fresh
                .journey("a", "b", &cart, pace, Way::Back)
                .unwrap()
                .unwrap(),
            back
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
            scenario,
            rules,
            neighbours,
            radius_m: 2000,
        });
        let mut ways = NetworkWays::new(network, None);
        ways.begin(states);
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
        looks_for(scenario, rules, states, economy, state, (date, limit), true)
    }

    /// The same look, with the screens (`bounded`) or without them (the reference that asks the unscreened network for every place).
    fn looks_for(
        scenario: &ck_map::Scenario,
        rules: &TravelRules,
        states: &BTreeMap<u64, WayState>,
        economy: &ck_economy::Rules,
        state: &ck_economy::EconomyState,
        (date, limit): (ck_sim::Date, u64),
        bounded: bool,
    ) -> Option<ck_economy::Plan> {
        let mut economy = economy.clone();
        economy
            .expedition
            .limit_hours
            .insert("peasant".to_owned(), limit);
        let network = Arc::new(TradeNetwork {
            scenario: scenario.clone(),
            rules: rules.clone(),
            neighbours: BTreeMap::new(),
            radius_m: 2000,
        });
        let mut ways = NetworkWays::new(network, None);
        ways.begin(states.clone());
        if bounded {
            look_with(&mut ways, &economy, state, date)
        } else {
            look_with(&mut Unbounded(&mut ways), &economy, state, date)
        }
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
        ) -> Result<Option<BigRational>, String> {
            self.ways.clipped_hours(home, other, party)
        }
        fn farther_than(
            &mut self,
            home: &str,
            other: &str,
            party: &Party,
            hours: &BigRational,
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
                ck_economy::fixtures::home_place(&economy, "a", 4000, 4000),
                ck_economy::fixtures::dest_place(&economy, "b", 8000, 1500),
            ]);
            let mut ways = NetworkWays::new(Arc::clone(&network), None);
            ways.begin(states.clone());
            let report =
                ck_economy::run_opening(&economy, &mut state, start, seed, &mut ways, &mut ())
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
        ) -> Result<Option<BigRational>, String> {
            self.0.clipped_hours(home, other, party)
        }
        fn island(&self, place: &str) -> bool {
            self.0.island(place)
        }
    }

    /// The opening of the fixture game and the first hours of its looks, as a trace and the economy's digest, with the bounds or without.
    fn opened_and_looked(
        bounded: bool,
        limit: Option<u64>,
        reach_pm: Option<u64>,
    ) -> (String, ck_economy::OpeningReport) {
        let (scenario, rules, states) = world();
        let mut economy = ck_economy::fixtures::rules_with(&["hand_cart"]);
        economy.expedition.looks = true;
        economy.expedition.look_hours = 7;
        if let Some(limit) = limit {
            for kind in ["peasant", "labourer", "monk", "noble"] {
                economy
                    .expedition
                    .limit_hours
                    .insert(kind.to_owned(), limit);
            }
        }
        if let Some(reach) = reach_pm {
            economy.expedition.opening.reach_pm = reach;
        }
        let neighbours = super::super::setup::trade_neighbours(&scenario);
        let network = Arc::new(TradeNetwork {
            scenario,
            rules,
            neighbours,
            radius_m: 2000,
        });
        let mut state = fixture_look_state(&economy);
        let mut date = ck_sim::Date {
            year: 768,
            month: 3,
            day: 10,
            hour: 6,
        };
        let start = ck_sim::GameTime::from_date(date).unwrap().hours();
        let mut ways = NetworkWays::new(network, None);
        ways.begin(states.clone());
        let mut watcher = ck_economy::LookTrace::default();
        let report = if bounded {
            ck_economy::run_opening(&economy, &mut state, start, 42, &mut ways, &mut watcher)
        } else {
            ck_economy::run_opening(
                &economy,
                &mut state,
                start,
                42,
                &mut Unbounded(&mut ways),
                &mut watcher,
            )
        }
        .unwrap();
        writeln!(watcher.text, "opening {:016x}", fnv(&format!("{state:?}"))).unwrap();
        for _ in 0..30_u32 {
            ways.begin(states.clone());
            if bounded {
                ck_economy::run_trade_hour_with_looks(
                    &economy,
                    &mut state,
                    date,
                    &mut ways,
                    &mut watcher,
                )
            } else {
                ck_economy::run_trade_hour_with_looks(
                    &economy,
                    &mut state,
                    date,
                    &mut Unbounded(&mut ways),
                    &mut watcher,
                )
            }
            .unwrap();
            date.hour += 1;
            if date.hour == 24 {
                date.hour = 0;
                date.day += 1;
            }
        }
        writeln!(watcher.text, "end {:016x}", fnv(&format!("{state:?}"))).unwrap();
        (watcher.text, report)
    }

    /// CK-460 section 1 and 3: whatever the limit and the opening's reach, the looks and the opening's goods are those of the network
    /// without its bounds, outcome for outcome (the trace and the economy's digest), though the bounds give far fewer places.
    #[test]
    fn the_opening_and_the_looks_are_the_same_with_the_bounds_as_without_them() {
        for (limit, reach) in [
            (None, None),
            (Some(1), None),
            (Some(6), Some(8000)),
            (Some(24), Some(500)),
            (Some(48), Some(2000)),
        ] {
            let (with, report) = opened_and_looked(true, limit, reach);
            let (without, expected) = opened_and_looked(false, limit, reach);
            assert_eq!(report, expected, "the opening at {limit:?} and {reach:?}");
            assert_eq!(with, without, "the looks at {limit:?} and {reach:?}");
        }
    }

    /// CK-460 section 1.3: a producer is left out of the opening's nearness only when its clipped one-way hours are provably over the
    /// threshold, and one whose raw route hours are over a threshold the clipped way is within is kept.
    #[test]
    fn the_opening_bound_never_leaves_out_a_producer_within_the_threshold() {
        let (mut ways, _, _) = network_ways();
        let cart = party("cart", false);
        let reached = ways.destinations("tara", &cart).unwrap();
        let key: Key = ("cart".to_owned(), false, on_land(1000));
        ways.search("tara", &key, &cart, false, &Reach::Complete, None)
            .unwrap();
        let (mut left_out, mut kept_though_raw_over) = (0, 0);
        for place in &reached {
            let Ok(Some(clipped)) = ways.clipped_hours("tara", place, &cart) else {
                continue;
            };
            let node = ways.node(place).unwrap();
            let raw = ways.forward[&("tara".to_owned(), key.clone(), false)]
                .to(node)
                .map(|path| path.hours.clone())
                .unwrap();
            for threshold in [1_i64, 3, 6, 12, 24, 48, 96] {
                let threshold = BigRational::from_integer(threshold.into());
                let farther = ways.farther_than("tara", place, &cart, &threshold).unwrap();
                if farther {
                    assert!(
                        clipped > threshold,
                        "{place} is left out at {threshold} but its clipped way takes {clipped}"
                    );
                    left_out += 1;
                } else if raw > threshold && clipped <= threshold {
                    kept_though_raw_over += 1;
                }
            }
            // A threshold exactly at the clipped hours keeps the producer: it gives a share at that time.
            assert!(
                !ways.farther_than("tara", place, &cart, &clipped).unwrap(),
                "{place} at exactly its clipped hours"
            );
        }
        assert!(left_out > 0, "the bound leaves some producers out");
        let _ = kept_though_raw_over;
    }

    /// CK-460 section 1.6: a trader whose only reachable destination is screened out by the limit has the look's reason "no destination
    /// gains within the time limit" (the places were reached and none gained), not "no destination".
    #[test]
    fn a_trader_whose_only_reachable_destinations_are_screened_out_keeps_the_gains_reason() {
        let (trace, _) = opened_and_looked(true, Some(1), None);
        assert!(
            trace.contains("outcome=no plan: no destination gains within the time limit"),
            "{trace}"
        );
        assert!(
            !trace
                .lines()
                .any(|line| line.ends_with("outcome=no plan: no destination")),
            "a place left out by the limit is still a place the network reaches"
        );
    }

    /// A look at noon through the real adapter at a limit of 48 hours, with the cart's speeds all `speed` metres an hour: the trace of the
    /// look, so that what it chose is read as the chooser wrote it.
    fn traced_look_at_48(speed: u64) -> String {
        let (scenario, mut rules, states) = world();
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
        let neighbours = super::super::setup::trade_neighbours(&scenario);
        let network = Arc::new(TradeNetwork {
            scenario,
            rules,
            neighbours,
            radius_m: 2000,
        });
        let mut ways = NetworkWays::new(network, None);
        ways.begin(states);
        let mut state = state;
        let mut trace = ck_economy::LookTrace::default();
        let date = ck_sim::Date {
            year: 768,
            month: 3,
            day: 10,
            hour: 12,
        };
        ck_economy::run_trade_hour_with_looks(&economy, &mut state, date, &mut ways, &mut trace)
            .unwrap();
        trace
            .text
            .lines()
            .find(|line| line.contains("place=tara pop=0 "))
            .expect("the peasant of Tara looked")
            .to_owned()
    }

    fn rational(text: &str) -> BigRational {
        let (numer, denom) = text.split_once('/').unwrap_or((text, "1"));
        BigRational::new(numer.parse().unwrap(), denom.parse().unwrap())
    }

    /// The trip a chosen plan's trace line holds: its travel hours (the legs of both ways) and its hours with the wait.
    fn trip_of(line: &str) -> Option<(BigRational, BigRational)> {
        if !line.contains("outcome=trade ") {
            return None;
        }
        let list = |key: &str| -> BigRational {
            let rest = &line[line.find(key).unwrap() + key.len()..];
            rest[..rest.find(']').unwrap()]
                .split(',')
                .filter(|part| !part.is_empty())
                .map(rational)
                .fold(BigRational::from_integer(0.into()), |sum, hours| {
                    sum + hours
                })
        };
        let with_wait = rational(
            line.split(' ')
                .find_map(|part| part.strip_prefix("hours="))
                .expect("the trace holds the trip's hours"),
        );
        Some((list("out-hours=[") + list("back-hours=["), with_wait))
    }

    /// CK-461 through the real adapter, CK-460's screen and the chooser, at one limit of 48 hours: the cart's speed is set so that the
    /// clipped trip to Clonmacnoise is just under 48 travel hours, and one metre an hour slower just over. The first is kept by the screen and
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
        let limit = BigRational::from_integer(48.into());
        assert!(travel <= limit, "{travel} travel hours");
        assert!(
            limit.clone() - &travel < BigRational::from_integer(1.into()),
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
        // The screen at the fastest paces admits the first and does not have to refuse the second.
        let (scenario, mut rules, states) = world();
        let cart = rules.profiles.get_mut("cart").unwrap();
        cart.path = Some([fast; 6]);
        cart.road = Some([fast; 6]);
        let economy = ck_economy::fixtures::rules_with(&["hand_cart"]);
        let neighbours = super::super::setup::trade_neighbours(&scenario);
        let network = Arc::new(TradeNetwork {
            scenario,
            rules,
            neighbours,
            radius_m: 2000,
        });
        let mut ways = NetworkWays::new(network, None);
        ways.begin(states);
        let admitted = ways
            .candidates(
                "tara",
                &party("cart", false),
                ck_economy::fastest_paces(&economy),
                48,
            )
            .unwrap()
            .expect("a bound");
        assert!(
            admitted.contains(&"clonmacnoise".to_owned()),
            "the 48-hour trip is admitted"
        );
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
            BigRational::from_integer(cap.into()) < centre,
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
        economy.vehicles[0].carried_ml = Some(2_000_000);
        economy.expedition.foot_people = 0;
        economy.expedition.full_load_slowing_pm = 0;
        economy.expedition.short_crew_slowing_pm = 0;
        for item in &mut economy.goods {
            if item.id == "barley" {
                item.weight_g = 500;
            }
        }
        let mut home = ck_economy::fixtures::home_place(&economy, "cork", 40, 40);
        home.trade.vehicles.push(ck_economy::Vehicle {
            number: 2,
            kind: 1,
            pop: u32::try_from(ck_economy::fixtures::PEASANT).unwrap(),
            free: true,
            materials: None,
        });
        let mut state = ck_economy::fixtures::world(vec![
            home,
            ck_economy::fixtures::dest_place(&economy, "naas", 100, 100),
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
        let chosen = |limit: u64, bounded: bool| {
            looks_for(
                &scenario,
                &rules,
                &states,
                &economy,
                &state,
                (date, limit),
                bounded,
            )
        };
        // The least whole limit at which the reference with no screen chooses a trip, looked for from the usual round trip of the party on
        // land and water (a window to search in, nothing is claimed of it).
        let (mut ways, _, _) = network_ways();
        let currach = party("currach", false);
        let window = round_trip(&mut ways, "cork", "naas", &currach, paces).expect("a usual route");
        let first = u64::try_from(window.floor().to_integer()).unwrap().max(1);
        let limit = (first..first + 40)
            .find(|limit| chosen(*limit, false).is_some())
            .expect("the reference chooses a trip within the window");
        // At that limit both choose, and the same trip; one hour less, neither.
        let reference = chosen(limit, false).expect("the reference chooses the trip");
        let screened = chosen(limit, true).expect("the look with the screens chooses the trip");
        assert_eq!(
            screened, reference,
            "the same trip with and without the screen"
        );
        assert_eq!(reference.destination, 1);
        assert!(chosen(limit - 1, false).is_none() && chosen(limit - 1, true).is_none());
        // The trip's party and kinds, read from the routes the look froze into the plan (the screened look, watched).
        let network = Arc::new(TradeNetwork {
            scenario: scenario.clone(),
            rules: rules.clone(),
            neighbours: BTreeMap::new(),
            radius_m: 2000,
        });
        let mut watched = NetworkWays::new(network, None);
        watched.begin(states.clone());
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
        let mut usual = BigRational::from_integer(0.into());
        let mut quickest = BigRational::from_integer(0.into());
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
                    .fold(BigRational::from_integer(0.into()), |sum, leg| {
                        sum + leg.hours(1000)
                    })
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
        let limit_hours = BigRational::from_integer(limit.into());
        assert!(
            usual <= limit_hours && limit_hours < quickest,
            "the usual round trip {usual} fits {limit} h and the quickest {quickest} does not, for the party and kinds the plan was made with"
        );
        // The legs frozen into the plan, at the paces of the load, take no more than the limit, and more than an hour less.
        let travel = plan
            .out
            .iter()
            .chain(&plan.back)
            .fold(BigRational::from_integer(0.into()), |hours, leg| {
                hours + leg.hours(paces.on(leg.mode))
            });
        assert!(
            travel <= limit_hours,
            "the trip's legs take {travel} h at the paces of its load, over the limit {limit}"
        );
        assert!(
            travel > BigRational::from_integer((limit - 1).into()),
            "{travel} h is the edge of the limit {limit}"
        );
    }

    /// CK-433 spec 12 part D, through the real adapter and the look: the isle's strait is drawn 300 km across and stored 8 km long, and
    /// the isle's own water landings are shut so that the strait is its only way off (a fixture with the isle's other landings open
    /// has the trader board there instead). A trader of the isle goes to `shore` with a wagon and a currach (no one walks): the trip is
    /// chosen at a limit of 168 hours (the wait not counted), its way out begins with the strait, and that leg takes the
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
        let strait = plan
            .out
            .first()
            .filter(|leg| leg.key[0] == 4)
            .unwrap_or_else(|| {
                panic!(
                    "the way out begins with the strait: {:?}",
                    plan.out.iter().map(|leg| leg.key).collect::<Vec<_>>()
                )
            });
        assert_eq!(strait.mode, ck_economy::Mode::Water);
        // The limit is the one that decides: the same trip is refused at a limit it cannot meet (the noon wait and the way home alone
        // are more than ten hours).
        assert!(looks(&scenario, &rules, &states, &economy, &state, date, 10).is_none());
        assert!(
            strait.hours(1000) < BigRational::from_integer(41.into()),
            "the strait takes {} h at walking pace",
            strait.hours(1000)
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
            ("monk", 720),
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
            ck_economy::fixtures::home_place(economy, "armagh", 4000, 4000),
            ck_economy::fixtures::dest_place(economy, "clogher", 8000, 1500),
            ck_economy::fixtures::dest_place(economy, "clones", 3000, 1500),
            ck_economy::fixtures::home_place(economy, "dromore", 2500, 2500),
            ck_economy::fixtures::dest_place(economy, "dunleer", 1000, 500),
            ck_economy::fixtures::dest_place(economy, "dromiskin", 5000, 1200),
            ck_economy::fixtures::dest_place(economy, "connor", 2000, 900),
        ])
    }

    /// The same trace; with `plain` the network is a reference: built afresh each hour on that hour's states, with no screen, no kept search
    /// and no cache from an earlier hour, so every way is the accepted complete search at walking pace on the modes it is asked for
    /// (CK-465, the definition of the usual route).
    fn fixture_look_trace_with(plain: bool) -> (String, ck_economy::OpeningReport) {
        let (scenario, rules, mut states) = world();
        let economy = fixture_look_economy();
        let neighbours = super::super::setup::trade_neighbours(&scenario);
        let network = Arc::new(TradeNetwork {
            scenario,
            rules,
            neighbours,
            radius_m: 2000,
        });
        let mut state = fixture_look_state(&economy);
        let mut date = ck_sim::Date {
            year: 768,
            month: 3,
            day: 10,
            hour: 6,
        };
        let start = ck_sim::GameTime::from_date(date).unwrap().hours();
        let mut ways = NetworkWays::new(Arc::clone(&network), None);
        let mut watcher = ck_economy::LookTrace::default();
        ways.begin(states.clone());
        let opening = if plain {
            ck_economy::run_opening(
                &economy,
                &mut state,
                start,
                42,
                &mut Unbounded(&mut ways),
                &mut watcher,
            )
        } else {
            ck_economy::run_opening(&economy, &mut state, start, 42, &mut ways, &mut watcher)
        }
        .unwrap();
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
            if plain {
                let mut fresh = NetworkWays::new(Arc::clone(&network), None);
                fresh.begin(states.clone());
                ck_economy::run_trade_hour_with_looks(
                    &economy,
                    &mut state,
                    date,
                    &mut Unbounded(&mut fresh),
                    &mut watcher,
                )
            } else {
                ways.begin(states.clone());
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
    /// further changes to the clipper, caches or searches must reproduce this opening byte for byte. `CK455_RECORD_TRACE=1` writes it anew.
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
                let mut reached: Vec<(BigRational, u64, &str)> = network
                    .nodes
                    .iter()
                    .filter(|node| node.kind == ck_map::LandNodeKind::Place)
                    .filter_map(|node| {
                        let name = node.place.as_deref()?;
                        let (out, back) = (forward.to(node.id)?, reverse.to(node.id)?);
                        (name != *home && back.hours >= BigRational::from_integer(0.into()))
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
                            let (a, b) = (
                                with_tables.way_in(routes, one, other, reversed, geometry),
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
