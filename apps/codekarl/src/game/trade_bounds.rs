//! Lower bounds on a trader's clipped round trip (CK-460, trade spec 11d.2 rule 3 and 11b.3 rule 10), by which a destination is given no
//! ways and no plans when no plan to it can be within the trader's limit, and a search stops at a frontier that is proved enough.
//!
//! The searches order whole centre-to-centre routes, while a plan's time is the clipped way: the clipper (`expedition_route`) removes the
//! part of each way within the visiting radius of the place it leaves and the part after the first point within the radius of the place it
//! reaches. So the bound is made of the network's own charged hours, **never of map distances** (a strait's charged length is not tied to
//! its drawn span), and allows for everything the clipper can remove. Write `U` for a pace on each mode that no plan of any shape exceeds
//! (`ck_economy::fastest_paces`), `D(x)` for the quickest time at `U` to a node `x` of the transition graph, from the home `h` (`Df`) or
//! into it (`Dr`), and `t(e)` for a transition's hours at `U`.
//!
//! **Faster is never slower.** Every speed a leg or a transition is timed at is a profile speed times the pace over 1000, rounded down
//! and at least 1, so it never falls when the pace rises, and a leg's fixed delays do not depend on the pace. The part of a way that a
//! clip keeps depends only on the route and the map, not on the pace. So for any route `P`, and any paces `K` at or under `U` on each
//! mode, the clipped hours of `P` at `K` are at least its clipped hours at `U`.
//!
//! **What a clip removes at the start.** The way's samples are tested from its first leg on: the clip starts at the first point of the
//! route that is at or over the radius from the first place's centre (`first_outside`), and every leg before it is removed whole. A leg
//! removed whole has every sample of it, its end among them, within the radius, so both of its ends are within it; the leg the cut falls
//! in starts within it. A route is a simple path, so it leaves each node once. Hence the time at `U` of the part removed from the start of
//! any route from the place `p` is at most `A(p)`: **the sum, over the nodes `v`, of the longest transition leaving `v` that can be
//! removed whole** (a land, tidal or water step with both ends within the radius of `p`'s centre; a transfer or a strait with one end
//! within it), **plus the longest part that the cut can take of a transition leaving a node within it**: the part before the first
//! point at or over the radius for a land leg (found by the clipper itself on the leg), the whole transition for any other.
//!
//! **What a clip keeps up to its end.** The way's end is the first point of the route within the radius of the second place's centre
//! (`first_inside`): everything after it is removed, and the route may leave the disc again and come back, so no bound on the removed
//! end comes from the radius. But that first point lies on some transition whose geometry comes within the radius of the centre, and a
//! route reaches it only through the node that transition leaves. So the time up to it is at least `Phi(d)`, **the least `Df` of a node
//! a transition touching the disc of `d` leaves** (a stored polyline, chord, approach or reach: a bound taken from the drawn line, which
//! always holds the points it places along it, whatever length it is charged). The clipped way out is at least `Phi(d) - A(h)`.
//!
//! **The way back.** It leaves `d` and the clip starts there (`A(d)` is the most it removes), and it ends at the first point within the
//! radius of `h`, on a transition `e'` touching the disc of `h` that leaves a node `a`. The route reaches `a` in at least
//! `Dr(d) - Dr(a)` (the triangle inequality for the quickest way `d` to `h`), and `Dr(a)` is at most `Theta(h)`, **the greatest `Dr` of a
//! node a transition touching the disc of `h` leaves**. The clipped way back is at least `Dr(d) - Theta(h) - A(d)`.
//!
//! **A frontier.** A search stopped at a frontier `F` settles exactly the nodes of `D` at most `F` (see `itinerary_search_within`); a node
//! it did not settle has `D` over `F`. A node not settled counts as `F` in `Phi`, `Theta` and `Dr(d)`, which only lowers a bound. A
//! destination is dropped only when its bound is over the limit, and the bound is over the limit for every one a frontier of
//! `limit + A(h) + 1` (forward) and `limit + Theta(h) + max A + 1` (reverse) leaves unsettled.
//!
//! The noon wait of a trip is counted as nothing, so every bound here holds whether or not the trader's limit counts it (the limit is
//! over the clipped ways and the wait, and may become over the clipped ways alone, CK-461).
//!
//! The bound is never used for anything but dropping: a destination kept is worked exactly as before, and the ways it asks for are
//! searched at their own paces to the extent they need, growing a kept search when one is not enough (`trade_ways`).

use std::collections::BTreeMap;
use std::sync::Arc;

use ck_economy::Paces;
use ck_sim::travel::LandWay;
use num_rational::BigRational;

use super::expedition_route::{JourneyBuilder, land_leg_cut};
use super::stretch_tables::StretchTables;
use super::trade_ways::TradeNetwork;
use super::travel::{
    Routes, Transition, TransitionGraph, TripLeg, WaterStep, centre, joint_position, land_leg,
};

type Xy = (f64, f64);

/// A margin, in map units (a cell is 32768), added to every radius so that rounding in the tests of this module can only keep more.
const MARGIN: f64 = 16.0;

fn whole(value: i64) -> BigRational {
    BigRational::from_integer(value.into())
}

fn to_f64(value: &BigRational) -> Option<f64> {
    let numer = i128::try_from(value.numer().clone()).ok()?;
    let denom = i128::try_from(value.denom().clone()).ok()?;
    #[expect(
        clippy::cast_precision_loss,
        reason = "Map coordinates are far below 2^53; the margin covers any rounding."
    )]
    Some(numer as f64 / denom as f64)
}

fn point(value: &(BigRational, BigRational)) -> Option<Xy> {
    Some((to_f64(&value.0)?, to_f64(&value.1)?))
}

#[expect(
    clippy::cast_precision_loss,
    reason = "Map coordinates are far below 2^53; the margin covers any rounding."
)]
fn fixed(value: i64) -> f64 {
    value as f64
}

fn distance2(a: Xy, b: Xy) -> f64 {
    (a.0 - b.0).powi(2) + (a.1 - b.1).powi(2)
}

/// The squared distance from `at` to the segment `a` to `b`.
fn segment_distance2(at: Xy, a: Xy, b: Xy) -> f64 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let length2 = dx * dx + dy * dy;
    if length2 == 0.0 {
        return distance2(at, a);
    }
    let t = (((at.0 - a.0) * dx + (at.1 - a.1) * dy) / length2).clamp(0.0, 1.0);
    distance2(at, (a.0 + dx * t, a.1 + dy * t))
}

/// Where the nodes of a graph are on the map: the network's own, the joints and open cells of the water graph, and the gates before a
/// strait (which are where the water contact they hang off is).
struct Positions {
    nodes: Vec<Option<Xy>>,
    base: u64,
    joints: Vec<Option<Xy>>,
    width: u64,
    height: u64,
    gates: BTreeMap<u64, Xy>,
    scenario_origin: (i64, i64),
}

impl Positions {
    fn new(scenario: &ck_map::Scenario, graph: &TransitionGraph) -> Result<Self, String> {
        let n = scenario.network.as_ref().ok_or("scenario has no network")?;
        let nodes = n
            .nodes
            .iter()
            .map(|node| point(&centre(scenario, node.cell)))
            .collect();
        let joints = (0..n.joints.len())
            .map(|joint| joint_position(scenario, joint).and_then(|at| point(&at)))
            .collect();
        let origin = scenario.map.data.crop.origin;
        let mut positions = Self {
            nodes,
            base: n.nodes.len() as u64,
            joints,
            width: u64::from(scenario.map.data.crop.width),
            height: u64::from(scenario.map.data.crop.height),
            gates: BTreeMap::new(),
            scenario_origin: (i64::from(origin.x), i64::from(origin.y)),
        };
        // A gate is the node after a landing's water contact: it is placed where the contact is.
        let gate_start =
            positions.base + positions.joints.len() as u64 + positions.width * positions.height;
        for edge in graph.edges() {
            if edge.to >= gate_start
                && let Some(at) = positions.at(edge.from)
            {
                positions.gates.insert(edge.to, at);
            }
        }
        Ok(positions)
    }

    fn at(&self, id: u64) -> Option<Xy> {
        if id < self.base {
            return self.nodes.get(usize::try_from(id).ok()?).copied().flatten();
        }
        let water = id - self.base;
        let joints = self.joints.len() as u64;
        if water < joints {
            return self
                .joints
                .get(usize::try_from(water).ok()?)
                .copied()
                .flatten();
        }
        let cell = water - joints;
        if cell < self.width * self.height {
            let (x, y) = (cell % self.width, cell / self.width);
            let (x, y) = (i64::try_from(x).ok()?, i64::try_from(y).ok()?);
            return Some((
                fixed((self.scenario_origin.0 + x) * 32768 + 16384),
                fixed((self.scenario_origin.1 + y) * 32768 + 16384),
            ));
        }
        self.gates.get(&id).copied()
    }
}

/// A place's disc as the clipper has it: the centre of the place's node and the visiting radius at the row of its cell, in map units.
struct Disc {
    name: String,
    /// The node's id in the network, and its index in the graph.
    id: u64,
    node: u64,
    centre: (BigRational, BigRational),
    radius: BigRational,
    at: Xy,
    reach: f64,
}

/// A transition that can hold the cut at the start of a way from a place, and what it holds.
struct Cut {
    transition: usize,
    /// For a land or tidal leg, the leg and where the clipper cuts it (millimetres along it; `None` when the leg lies within the radius).
    land: Option<(TripLeg, Option<BigRational>)>,
}

/// What a place's disc touches in a graph (CK-460).
pub(super) struct PlaceBound {
    id: u64,
    node: u64,
    /// The nodes a transition touching the disc leaves, sorted and without repeats.
    touch: Vec<u64>,
    /// The transitions that can be removed whole from the start of a way from the place, grouped by the node they leave.
    whole: Vec<Vec<usize>>,
    /// The transitions the cut can fall in.
    cuts: Vec<Cut>,
}

impl PlaceBound {
    /// The nodes a transition touching the disc leaves.
    pub(super) fn touch(&self) -> &[u64] {
        &self.touch
    }

    /// The place's node, by its id in the network (the id a search answers for).
    pub(super) fn id(&self) -> u64 {
        self.id
    }

    /// The place's node, by its index in the graph.
    #[expect(
        dead_code,
        reason = "Kept with the place's other identity for the cases."
    )]
    pub(super) fn node(&self) -> u64 {
        self.node
    }
}

/// The discs of every place against one graph (CK-460): which transitions touch each, which a clip can remove, which hold its cut.
pub(super) struct Geometry {
    places: BTreeMap<String, PlaceBound>,
    /// Every node some place's disc is touched from, sorted: the nodes a bounded search watches.
    watch: Vec<u64>,
}

impl Geometry {
    pub(super) fn watch(&self) -> &[u64] {
        &self.watch
    }

    pub(super) fn place(&self, name: &str) -> Option<&PlaceBound> {
        self.places.get(name)
    }

    /// The names of the places, in sorted order.
    pub(super) fn names(&self) -> impl Iterator<Item = &str> {
        self.places.keys().map(String::as_str)
    }

    /// The geometry of every place against `graph`, whose transitions are those of one profile.
    ///
    /// # Errors
    /// A message when a transition has no geometry to bound or a point of a leg cannot be placed.
    #[expect(
        clippy::too_many_lines,
        reason = "Each kind of transition is given its drawn line, then every place's disc is tested against it."
    )]
    pub(super) fn build(
        network: &TradeNetwork,
        ways: &[LandWay],
        graph: &Arc<TransitionGraph>,
        tables: Option<&StretchTables>,
    ) -> Result<Self, String> {
        let scenario = &network.scenario;
        let n = scenario.network.as_ref().ok_or("scenario has no network")?;
        let positions = Positions::new(scenario, graph)?;
        let discs = discs(network)?;
        let none = Routes::none(graph);
        let mut touch: Vec<Vec<u64>> = vec![Vec::new(); discs.len()];
        let mut whole_by_from: Vec<BTreeMap<u64, Vec<usize>>> = vec![BTreeMap::new(); discs.len()];
        let mut cuts: Vec<Vec<Cut>> = (0..discs.len()).map(|_| Vec::new()).collect();
        let node_point = |id: u64| -> Option<Xy> {
            n.nodes
                .iter()
                .find(|node| node.id == id)
                .and_then(|node| point(&centre(scenario, node.cell)))
        };
        for (index, edge) in graph.edges().iter().enumerate() {
            let transition = &graph.transitions()[index];
            let line = match transition {
                Transition::Water { step } => step_line(
                    scenario,
                    graph
                        .water_steps()
                        .get(*step)
                        .ok_or("a transition has no water step")?,
                )?,
                other => edge_line(scenario, ways, other, &node_point)?,
            };
            let from = positions.at(edge.from);
            let to = positions.at(edge.to);
            let step = matches!(
                transition,
                Transition::Land { .. } | Transition::Water { .. }
            );
            for (slot, disc) in discs.iter().enumerate() {
                let reach2 = disc.reach * disc.reach;
                let touches = line
                    .iter()
                    .any(|(a, b)| segment_distance2(disc.at, *a, *b) <= reach2);
                if touches {
                    touch[slot].push(edge.from);
                }
                let inside = |at: Option<Xy>| at.is_none_or(|at| distance2(at, disc.at) <= reach2);
                // A landing's water contact is a point the clipper samples (the empty water leg between boarding and landing is placed at
                // it), and it can be the first point inside a disc when both lines to the shore miss it: a way reaches it only through
                // the node it is, so that node counts as touching (a time to it is at least the time to the node that stands for it).
                let contact = match transition {
                    Transition::Board { .. } => Some((edge.to, to)),
                    Transition::LandAt { .. } => Some((edge.from, from)),
                    _ => None,
                };
                if let Some((node, at)) = contact
                    && at.is_none_or(|at| distance2(at, disc.at) <= reach2)
                {
                    touch[slot].push(node);
                }
                let (from_in, to_in) = (inside(from), inside(to));
                let removable = if step {
                    from_in && to_in
                } else {
                    from_in || to_in
                };
                if removable {
                    whole_by_from[slot]
                        .entry(edge.from)
                        .or_default()
                        .push(index);
                }
                if from_in || (!step && to_in) {
                    let land = match transition {
                        Transition::Land { way, backward } => {
                            let leg = land_leg(scenario, ways, *way, *backward)
                                .ok_or("a land way has no leg")?;
                            let at = land_leg_cut(
                                scenario,
                                ways,
                                tables,
                                &none,
                                &leg,
                                &disc.centre,
                                &disc.radius,
                            )?;
                            Some((leg, at))
                        }
                        _ => None,
                    };
                    cuts[slot].push(Cut {
                        transition: index,
                        land,
                    });
                }
            }
        }
        // A boat alone's terminal landing is a transition into its place only a search adds: it is touched from the water contact.
        for (landing_node, water, landing, _) in graph.endings() {
            let Some(shore) = n
                .landings
                .get(*landing)
                .and_then(|entry| point(&centre(scenario, entry.shore)))
            else {
                return Err("a landing has no shore".to_owned());
            };
            let Some(place) = node_point(*landing_node) else {
                return Err("a landing has no node".to_owned());
            };
            for (slot, disc) in discs.iter().enumerate() {
                let contact_in = positions
                    .at(*water)
                    .is_none_or(|at| distance2(at, disc.at) <= disc.reach * disc.reach);
                if contact_in || segment_distance2(disc.at, shore, place) <= disc.reach * disc.reach
                {
                    touch[slot].push(*water);
                }
            }
        }
        let mut watch: Vec<u64> = Vec::new();
        let mut places = BTreeMap::new();
        for (slot, disc) in discs.iter().enumerate() {
            let mut nodes = std::mem::take(&mut touch[slot]);
            nodes.sort_unstable();
            nodes.dedup();
            watch.extend(&nodes);
            places.insert(
                disc.name.clone(),
                PlaceBound {
                    id: disc.id,
                    node: disc.node,
                    touch: nodes,
                    whole: std::mem::take(&mut whole_by_from[slot])
                        .into_values()
                        .collect(),
                    cuts: std::mem::take(&mut cuts[slot]),
                },
            );
        }
        watch.sort_unstable();
        watch.dedup();
        Ok(Self { places, watch })
    }

    /// The most the clip of a way removes from its start at `place`, at the paces given, for the present states (`graph`'s hours).
    ///
    /// # Errors
    /// A message when a leg is not one of the network's.
    pub(super) fn allowance(
        &self,
        place: &str,
        graph: &TransitionGraph,
        builder: &JourneyBuilder<'_>,
        none: &Routes,
        paces: Paces,
    ) -> Result<BigRational, String> {
        let bound = self
            .places
            .get(place)
            .ok_or_else(|| format!("no disc for {place}"))?;
        let mut total = whole(0);
        for group in &bound.whole {
            let mut longest = whole(0);
            for &transition in group {
                let hours = graph.hours_of(transition);
                if *hours > longest {
                    longest = hours.clone();
                }
            }
            total += longest;
        }
        let mut worst = whole(0);
        for cut in &bound.cuts {
            let hours = match &cut.land {
                Some((leg, Some(at))) => builder.part_hours(leg, none, &whole(0), at, paces)?,
                _ => graph.hours_of(cut.transition).clone(),
            };
            if hours > worst {
                worst = hours;
            }
        }
        Ok(total + worst)
    }
}

/// The discs of the network's places.
fn discs(network: &TradeNetwork) -> Result<Vec<Disc>, String> {
    let scenario = &network.scenario;
    let n = scenario.network.as_ref().ok_or("scenario has no network")?;
    let mut found = Vec::new();
    for (index, node) in n.nodes.iter().enumerate() {
        if node.kind != ck_map::LandNodeKind::Place {
            continue;
        }
        let Some(name) = node.place.clone() else {
            continue;
        };
        let side = *n
            .cell_side_mm
            .get(usize::try_from(node.cell[1]).map_err(|_| "negative row")?)
            .ok_or("row outside the map")?;
        // The radius in fixed-point units at the row of the centre it is measured from, as the clipper has it.
        let radius = BigRational::new(
            (i64::try_from(network.radius_m * 1000).map_err(|_| "radius")? * 32768).into(),
            i64::try_from(side).map_err(|_| "side")?.into(),
        );
        let at = point(&centre(scenario, node.cell)).ok_or("a centre is outside the map")?;
        let reach = to_f64(&radius).ok_or("radius")? + MARGIN;
        found.push(Disc {
            name,
            id: node.id,
            node: index as u64,
            centre: centre(scenario, node.cell),
            radius,
            at,
            reach,
        });
    }
    Ok(found)
}

/// The line a transition is drawn along: every point the clipper can place along it is on it.
fn edge_line(
    scenario: &ck_map::Scenario,
    ways: &[LandWay],
    transition: &Transition,
    node_point: &dyn Fn(u64) -> Option<Xy>,
) -> Result<Vec<(Xy, Xy)>, String> {
    let n = scenario.network.as_ref().ok_or("scenario has no network")?;
    let cell = |at: [i32; 2]| point(&centre(scenario, at)).ok_or("a cell is outside the map");
    let mut line = Vec::new();
    match transition {
        Transition::Land { way, .. } => {
            let measured = ways.get(*way).ok_or("unknown way")?;
            let stretch = n
                .stretches
                .iter()
                .find(|stretch| stretch.id == measured.id)
                .ok_or("unknown stretch")?;
            if stretch.tidal {
                let (first, last) = (
                    stretch.cells.first().ok_or("an empty stretch")?,
                    stretch.cells.last().ok_or("an empty stretch")?,
                );
                line.push((cell(*first)?, cell(*last)?));
            } else {
                for pair in stretch.cells.windows(2) {
                    line.push((cell(pair[0])?, cell(pair[1])?));
                }
                if let [only] = stretch.cells.as_slice() {
                    line.push((cell(*only)?, cell(*only)?));
                }
            }
        }
        Transition::Board { landing } | Transition::LandAt { landing } => {
            let entry = n.landings.get(*landing).ok_or("unknown landing")?;
            let shore = cell(entry.shore)?;
            let place = node_point(entry.node).ok_or("a landing has no node")?;
            line.push((shore, place));
        }
        Transition::Strait { index, .. } => {
            let strait = n.straits.get(*index).ok_or("unknown strait")?;
            let (from, to) = (
                node_point(strait.from).ok_or("a strait has no end")?,
                node_point(strait.to).ok_or("a strait has no end")?,
            );
            line.push((from, to));
        }
        Transition::Water { .. } => return Err("a water step is drawn by `step_line`".to_owned()),
    }
    Ok(line)
}

/// The line a water step is drawn along.
fn step_line(scenario: &ck_map::Scenario, step: &WaterStep) -> Result<Vec<(Xy, Xy)>, String> {
    let n = scenario.network.as_ref().ok_or("scenario has no network")?;
    let cell = |at: [i32; 2]| point(&centre(scenario, at)).ok_or("a cell is outside the map");
    let joint = |at: usize| {
        joint_position(scenario, at)
            .and_then(|found| point(&found))
            .ok_or("a joint has no place")
    };
    let mut line = Vec::new();
    match step {
        WaterStep::Reach { reach, .. } => {
            let entry = n.reaches.get(*reach).ok_or("unknown reach")?;
            let at = |distance: u64| {
                n.water()
                    .position_along(entry, distance)
                    .map(|found| (fixed(i64::from(found.x)), fixed(i64::from(found.y))))
                    .ok_or("a reach has no point")
            };
            let mut stops = vec![0_u64];
            stops.extend(n.water().bends_along(entry));
            stops.push(entry.length_mm);
            for pair in stops.windows(2) {
                line.push((at(pair[0])?, at(pair[1])?));
            }
        }
        WaterStep::ReachJoin { from, .. } => {
            let at = joint(*from)?;
            line.push((at, at));
        }
        WaterStep::CellJoin {
            joint: joint_index,
            cell: open,
            ..
        } => line.push((joint(*joint_index)?, cell(*open)?)),
        WaterStep::Open { from, to } => line.push((cell(*from)?, cell(*to)?)),
    }
    Ok(line)
}
