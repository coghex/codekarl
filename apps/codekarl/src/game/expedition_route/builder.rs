//! Building clipped expedition journeys and their economic legs.

use std::collections::BTreeMap;

use ck_economy::{Delays, Leg, Mode, Speed, Term};
use ck_sim::exact_ratio::ExactRatio;
use ck_sim::travel::{TravelProfile, TravelRules, WayState};
use num_bigint::BigInt;

use crate::game::stretch_tables::StretchTables;
use crate::game::travel::{Routes, TravelPlanner, TripKind, TripLeg, WaterStep};

use super::clipper::{Clipper, Cut, crossing_bounds, crossing_span};
use super::{
    CELL_UNITS, Circles, Journey, JourneyBuilder, PlannerRef, WITHIN_RADIUS, centre, overlap,
    ratio, whole, whole_clip,
};

impl<'a> JourneyBuilder<'a> {
    /// A builder whose legs are timed from the speeds of `base` and whose way is the quickest under `effective`, the same profile at
    /// the pace the expedition travels the first leg at (they are one profile at pace 1000).
    ///
    /// # Errors
    /// A message if the scenario or a profile cannot form a travel graph.
    pub(crate) fn new(
        scenario: &'a ck_map::Scenario,
        rules: &'a TravelRules,
        base: &'a TravelProfile,
        effective: &TravelProfile,
        states: &'a BTreeMap<u64, WayState>,
        radius_m: u64,
    ) -> Result<Self, String> {
        Ok(Self {
            scenario,
            rules,
            base,
            planner: PlannerRef::Owned(TravelPlanner::new(scenario, effective, rules)?),
            states,
            radius_m,
            tables: None,
        })
    }

    /// A builder that reads a planner the caller keeps (the same profile as `effective` would give), so many builders share its measured
    /// ways and water graph.
    pub(crate) fn with_planner(
        scenario: &'a ck_map::Scenario,
        rules: &'a TravelRules,
        base: &'a TravelProfile,
        planner: &'a TravelPlanner,
        states: &'a BTreeMap<u64, WayState>,
        radius_m: u64,
        tables: Option<&'a StretchTables>,
    ) -> Self {
        Self {
            scenario,
            rules,
            base,
            planner: PlannerRef::Shared(planner),
            states,
            radius_m,
            tables,
        }
    }

    /// The clipped quickest way from the place `from` to the place `to` (network node ids).
    ///
    /// # Errors
    /// A message when the places are not connected for this party, or the way never leaves the first 2 km.
    pub(crate) fn way(&self, from: u64, to: u64) -> Result<Journey, String> {
        let routes = self.planner.routes_from(self.scenario, self.states, from)?;
        self.way_in(&routes, from, to, false, true)
    }

    /// The clipped quickest way from `from` to `to` read from a search already made: the forward search from `from`, or, when `reversed`,
    /// the reverse search into `to` (CK-433), whose itineraries are in travel order, so both give the way as the party travels it. With
    /// `geometry` false the legs have no frozen path (the work, speeds and delays, which are all a trip's time needs): freezing the
    /// points of every candidate's way is most of what a look would cost, and only the way chosen needs them.
    ///
    /// # Errors
    /// A message when the places are not connected for this party, or the way never leaves the first 2 km.
    pub(crate) fn way_in(
        &self,
        routes: &Routes,
        from: u64,
        to: u64,
        reversed: bool,
        geometry: bool,
    ) -> Result<Journey, String> {
        self.way_cut(routes, from, to, reversed, geometry, None)
            .map(|(journey, _)| journey)
    }

    /// [`Self::way_in`] with the cut of the way given (`None`: found now), and the cut it was made with returned, so that a caller that
    /// makes the way again, with its geometry frozen, cuts it once (CK-478 rule 3). The way is trimmed in whole numbers (CK-494) unless
    /// they cannot hold it, and then by the exact clipper.
    ///
    /// # Errors
    /// As [`Self::way_in`].
    pub(crate) fn way_cut(
        &self,
        routes: &Routes,
        from: u64,
        to: u64,
        reversed: bool,
        geometry: bool,
        cut: Option<&Cut>,
    ) -> Result<(Journey, Cut), String> {
        let trip = self.itinerary(routes, from, to, reversed)?;
        self.way_cut_of(routes, &trip, from, to, geometry, cut)
    }

    /// [`Self::way_cut`] of the itinerary `trip`: by the whole numbers where they hold the way, else by the exact clipper.
    pub(crate) fn way_cut_of(
        &self,
        routes: &Routes,
        trip: &[TripLeg],
        from: u64,
        to: u64,
        geometry: bool,
        cut: Option<&Cut>,
    ) -> Result<(Journey, Cut), String> {
        let trimmer = self.trimmer();
        Self::whole_or_exact(
            trimmer.map(|trimmer| trimmer.way_cut(routes, trip, from, to, geometry, cut)),
            || self.exact_way_cut(routes, trip, from, to, geometry, cut),
        )
    }

    /// [`Self::way_cut_of`] with the circles the way is clipped by given (the visiting circles of its two places, which the tests of a
    /// contact that no two cells make give by hand).
    #[cfg(test)]
    pub(crate) fn way_cut_in(
        &self,
        routes: &Routes,
        trip: &[TripLeg],
        circles: &Circles,
        geometry: bool,
        cut: Option<&Cut>,
    ) -> Result<(Journey, Cut), String> {
        Self::whole_or_exact(
            self.trimmer()
                .map(|trimmer| trimmer.way_cut_in(routes, trip, circles, geometry, cut)),
            || self.exact_way_in(routes, trip, circles, geometry, cut),
        )
    }

    /// The whole-number trimmer, where this builder has the tables it needs.
    fn trimmer(&self) -> Option<whole_clip::WholeTrimmer<'_>> {
        Some(whole_clip::WholeTrimmer {
            scenario: self.scenario,
            ways: self.planner.ways(),
            rules: self.rules,
            base: self.base,
            states: self.states,
            radius_m: self.radius_m,
            tables: self.tables?,
        })
    }

    /// The way the whole numbers made, where they hold it, else the way `exact` makes.
    fn whole_or_exact(
        whole: Option<Result<Option<(Journey, Cut)>, String>>,
        exact: impl FnOnce() -> Result<(Journey, Cut), String>,
    ) -> Result<(Journey, Cut), String> {
        if let Some(done) = whole.transpose()?.flatten() {
            return Ok(done);
        }
        exact()
    }

    /// The route of a way: the itinerary of the search that answers for it.
    fn itinerary(
        &self,
        routes: &Routes,
        from: u64,
        to: u64,
        reversed: bool,
    ) -> Result<Vec<TripLeg>, String> {
        // A forward search is from `from` and answers for `to`; a reverse search is into `to` and answers for `from`.
        let asked = if reversed { from } else { to };
        routes
            .itinerary(self.scenario, self.planner.ways(), asked, self.rules)
            .ok_or_else(|| "the places are not connected for this party".to_owned())
    }

    /// [`Self::way_cut`] by the exact clipper, which the whole-number trim is compared with (the tests') and which trims a way the whole
    /// numbers do not hold.
    #[cfg(test)]
    pub(crate) fn way_cut_exact(
        &self,
        routes: &Routes,
        from: u64,
        to: u64,
        reversed: bool,
        geometry: bool,
        cut: Option<&Cut>,
    ) -> Result<(Journey, Cut), String> {
        let trip = self.itinerary(routes, from, to, reversed)?;
        self.exact_way_cut(routes, &trip, from, to, geometry, cut)
    }

    pub(super) fn exact_way_cut(
        &self,
        routes: &Routes,
        trip: &[TripLeg],
        from: u64,
        to: u64,
        geometry: bool,
        cut: Option<&Cut>,
    ) -> Result<(Journey, Cut), String> {
        let circles = self.circles(from, to)?;
        self.exact_way_in(routes, trip, &circles, geometry, cut)
    }

    /// The visiting circles of the two places of a way: each one's centre, and its radius in fixed-point units at the row of the centre
    /// it is measured from.
    fn circles(&self, from: u64, to: u64) -> Result<Circles, String> {
        let n = self
            .scenario
            .network
            .as_ref()
            .ok_or("scenario has no network")?;
        let node_point = |id: u64| {
            n.nodes
                .iter()
                .find(|node| node.id == id)
                .map(|node| (centre(self.scenario, node.cell), node.cell))
                .ok_or_else(|| format!("unknown node {id}"))
        };
        let (home, home_cell) = node_point(from)?;
        let (away, away_cell) = node_point(to)?;
        let radius = |cell: [i32; 2]| -> Result<ExactRatio, String> {
            let side = n
                .cell_side_mm
                .get(usize::try_from(cell[1]).map_err(|_| "negative row")?)
                .copied()
                .ok_or("row outside the map")?;
            // The radius in fixed-point units at the row of the centre it is measured from.
            Ok(ratio(
                i64::try_from(self.radius_m * 1000).map_err(|_| "radius too large")? * CELL_UNITS,
                i64::try_from(side).map_err(|_| "cell side too large")?,
            ))
        };
        Ok(Circles {
            home,
            away,
            leave: radius(home_cell)?,
            arrive: radius(away_cell)?,
        })
    }

    /// The exact clipper's way over `trip` between the visiting circles `circles`, and the cut it was made with.
    fn exact_way_in(
        &self,
        routes: &Routes,
        trip: &[TripLeg],
        circles: &Circles,
        geometry: bool,
        cut: Option<&Cut>,
    ) -> Result<(Journey, Cut), String> {
        let (home, away) = (&circles.home, &circles.away);
        let (leave_radius, arrive_radius) = (&circles.leave, &circles.arrive);
        let clipper = Clipper {
            scenario: self.scenario,
            ways: self.planner.ways(),
            routes,
            trip,
            units_per_mm: self.units_per_mm()?,
            tables: self.tables,
            water: std::cell::RefCell::default(),
        };
        let (start, end) = if let Some(cut) = cut {
            (cut.start.clone(), cut.end.clone())
        } else {
            // A way is on land joined to its places (CK-489): it starts no later than where the route first leaves land and ends no
            // earlier than where the route last comes back to it, so that no crossing is cut off by the straight-line radius.
            let crossings = crossing_bounds(trip);
            let start = match (clipper.first_outside(home, leave_radius), &crossings) {
                (Ok(found), Some((first, _))) if first.before(&found) => first.clone(),
                (Ok(found), _) => found,
                (Err(problem), Some((first, _))) if problem == WITHIN_RADIUS => first.clone(),
                (Err(problem), _) => return Err(problem),
            };
            let end = match &crossings {
                None => clipper.first_inside(away, arrive_radius, &start)?,
                // The route ends with its last crossing: the way ends where the route does.
                Some((_, last)) if last.is_end_of(trip) => last.clone(),
                Some((_, last)) => clipper.first_inside(away, arrive_radius, last)?,
            };
            (start, end)
        };
        let mut legs: Vec<Leg> = Vec::new();
        for (index, leg) in trip.iter().enumerate() {
            let length = &leg.length_mm;
            let from_mm = if index == start.leg {
                start.along.clone()
            } else {
                whole(0)
            };
            let to_mm = if index == end.leg {
                end.along.clone()
            } else {
                length.clone()
            };
            // Legs before the start or after the end are not on the way. A leg that takes some of the way is on it; so is a leg of no
            // length (a transfer's delay) that lies before the end, but not one at the arrival point itself. Every crossing between
            // the two cuts is on the way, whatever its length (CK-489 rule 4): the cuts lie outside every crossing of the route.
            let on = index >= start.leg
                && index <= end.leg
                && (to_mm > from_mm
                    || (*length == whole(0) && index < end.leg)
                    || crossing_span(leg).is_some());
            if !on {
                continue;
            }
            let mut modelled = self.model(leg, routes, &from_mm, &to_mm)?;
            if geometry {
                (modelled.path, modelled.along) = clipper.path(index, &from_mm, &to_mm)?;
            }
            legs.push(modelled);
        }
        adopt_neighbouring_modes(&mut legs);
        let (x, y) = clipper.point(&end)?;
        let round = |value: &ExactRatio| -> Result<i64, String> {
            i64::try_from((value + ratio(1, 2)).floor().to_integer())
                .map_err(|_| "a point is outside the map".to_owned())
        };
        Ok((
            Journey {
                legs,
                arrival: [round(&x)?, round(&y)?],
            },
            Cut { start, end },
        ))
    }

    /// Fixed-point units in a millimetre of ground, at the smallest cell side (so a leg's length in units is never understated).
    pub(super) fn units_per_mm(&self) -> Result<ExactRatio, String> {
        let n = self
            .scenario
            .network
            .as_ref()
            .ok_or("scenario has no network")?;
        let side = n
            .cell_side_mm
            .iter()
            .copied()
            .min()
            .ok_or("the network has no cell sides")?;
        Ok(ratio(
            CELL_UNITS,
            i64::try_from(side).map_err(|_| "cell side too large")?,
        ))
    }

    /// The part `[from, to]` (millimetres along the leg) of one CK-402 leg as the economy times it: the work of each stretch over its
    /// profile speed, and the fixed delays, each kept where it lies on the part kept (see the module's note on the one approximation).
    #[expect(
        clippy::too_many_lines,
        reason = "Each kind of leg is given its work, speed and delays here, side by side."
    )]
    pub(super) fn model(
        &self,
        leg: &TripLeg,
        routes: &Routes,
        from: &ExactRatio,
        to: &ExactRatio,
    ) -> Result<Leg, String> {
        let n = self
            .scenario
            .network
            .as_ref()
            .ok_or("scenario has no network")?;
        let slowing = ratio(i64::from(self.base.slowing), 1000);
        let delay = |thousandths: u64| ratio(i64::try_from(thousandths).unwrap_or(i64::MAX), 1000);
        let length = &leg.length_mm;
        // The part of the leg kept, as a share of its length, for what cannot be located along it.
        let share = if *length == whole(0) {
            whole(1)
        } else {
            (to - from) / length
        };
        let mut terms: Vec<Term> = Vec::new();
        let mut fixed = whole(0);
        // The delays of a ford or a wade are spread along their stretch; a landing's or a boarding's lie at the shore, and so does a
        // tidal stretch's wait, which a party waits at its start for the tide to open (CK-493).
        let mut delays = Delays::Along;
        let mut tide = None;
        let mode;
        match &leg.kind {
            TripKind::Land { way, backward } | TripKind::Tidal { way, backward } => {
                mode = Mode::Land;
                let way = self.planner.ways().get(*way).ok_or("unknown way")?;
                let state = self.states.get(&way.id).ok_or("missing way state")?;
                let (paths, roads) = self
                    .base
                    .path
                    .zip(self.base.road)
                    .ok_or("the party cannot walk")?;
                let level = usize::from(state.level);
                let speed = if state.road {
                    Speed::Road {
                        path: paths[level],
                        road: roads[level],
                        condition: state.condition,
                    }
                } else {
                    Speed::Plain(paths[level])
                };
                if let Some(length_m) = way.tidal_length_m {
                    terms.push(Term {
                        work: whole(i64::try_from(length_m).map_err(|_| "tidal length")?)
                            * &slowing
                            * &share,
                        speed,
                    });
                    // Planning counts the worst wait the tide can give; the party waits at the strand for the tide itself.
                    fixed += whole(i64::try_from(way.tidal_wait_hours).map_err(|_| "tidal wait")?);
                    delays = Delays::AtStart;
                    let stretch = n
                        .stretches
                        .iter()
                        .find(|stretch| stretch.id == way.id)
                        .ok_or("a tidal way has no stretch")?;
                    let place = crate::game::travel::tidal_place(self.scenario, stretch)?;
                    tide = Some([place.latitude_e4, place.longitude_e4]);
                } else {
                    let measure = if *backward {
                        &way.backward
                    } else {
                        &way.forward
                    };
                    terms.push(Term {
                        work: measure.hours(state.level, &whole(1)) * &slowing * &share,
                        speed,
                    });
                    let mut delays =
                        delay(self.rules.wade_thousandths * u64::try_from(way.wades).unwrap_or(0));
                    for width in &way.fords {
                        delays += delay(self.rules.ford_thousandths);
                        delays += ExactRatio::new(
                            BigInt::from(*width) * self.rules.ford_per_metre_thousandths,
                            BigInt::from(10_000),
                        );
                    }
                    fixed += delays * &share;
                }
            }
            TripKind::Transfer {
                landing, boarding, ..
            } => {
                mode = Mode::Land;
                let approach = landing
                    .and_then(|index| n.landings.get(index))
                    .map_or(0, |entry| entry.approach_m);
                if approach > 0 && share > whole(0) {
                    let path = self
                        .base
                        .path
                        .map(|speeds| speeds[0])
                        .ok_or("the party cannot walk")?;
                    terms.push(Term {
                        work: whole(i64::try_from(approach).map_err(|_| "approach")?)
                            * &slowing
                            * &share,
                        speed: Speed::Plain(path),
                    });
                }
                // The delay of boarding or landing lies at the shore: the end of a boarding approach, the start of a landing one. A
                // delay-only transfer is at its one point, which is on the journey whenever the leg is.
                let at = if *boarding { length.clone() } else { whole(0) };
                delays = if *boarding {
                    Delays::AtEnd
                } else {
                    Delays::AtStart
                };
                if *length == whole(0) || (*from <= at && at <= *to) {
                    fixed += delay(self.rules.transfer_thousandths);
                }
            }
            TripKind::Water { pieces, .. } => {
                mode = Mode::Water;
                // The stretches are kept in the order they are travelled, one for each run at the same speed, so the economy can say
                // where along the leg an expedition is at any hour of it.
                let mut cursor = whole(0);
                for piece in pieces {
                    let step = routes.water_step(*piece).ok_or("unknown water step")?;
                    for (part, speed) in self.step_speeds(step)? {
                        let next = &cursor + &part;
                        let kept = overlap(&cursor, &next, from, to);
                        let work = kept * &slowing / BigInt::from(1000);
                        cursor = next;
                        if work == whole(0) {
                            continue;
                        }
                        match terms.last_mut() {
                            Some(last) if last.speed == Speed::Plain(speed) => last.work += work,
                            _ => terms.push(Term {
                                work,
                                speed: Speed::Plain(speed),
                            }),
                        }
                    }
                }
            }
            TripKind::Strait { index, .. } => {
                mode = Mode::Water;
                let strait = n.straits.get(*index).ok_or("unknown strait")?;
                terms.push(Term {
                    work: whole(i64::try_from(strait.length_m).map_err(|_| "strait length")?)
                        * &slowing
                        * &share,
                    speed: Speed::Plain(self.base.sea.ok_or("missing sea speed")?),
                });
            }
        }
        let (kind, a, b) = match &leg.kind {
            TripKind::Land { way, backward } => (0, *way as u64, u64::from(*backward)),
            TripKind::Tidal { way, backward } => (1, *way as u64, u64::from(*backward)),
            TripKind::Transfer {
                landing, boarding, ..
            } => (
                2,
                landing.map_or(u64::MAX, |index| index as u64),
                u64::from(*boarding),
            ),
            TripKind::Water { from, to, .. } => (3, *from as u64, *to as u64),
            TripKind::Strait { index, backward } => (4, *index as u64, u64::from(*backward)),
        };
        Ok(Leg {
            mode,
            terms,
            fixed,
            delays,
            key: [kind, a, b, 0],
            along: Vec::new(),
            path: Vec::new(),
            tide,
        })
    }

    /// The pieces of a water step with the profile speed each is travelled at (a step between a lough cell and a sea cell spends
    /// half its length at each speed, as CK-402 times it), in the order they are travelled.
    fn step_speeds(&self, step: &WaterStep) -> Result<Vec<(ExactRatio, u64)>, String> {
        let n = self
            .scenario
            .network
            .as_ref()
            .ok_or("scenario has no network")?;
        let river = self.base.river.ok_or("missing river speed")?;
        let lough = self.base.lough.ok_or("missing lough speed")?;
        let sea = self.base.sea.ok_or("missing sea speed")?;
        let width = usize::try_from(self.scenario.map.data.crop.width).map_err(|_| "width")?;
        let cell_speed = |cell: [i32; 2]| -> Result<u64, String> {
            let x = usize::try_from(cell[0]).map_err(|_| "negative column")?;
            let y = usize::try_from(cell[1]).map_err(|_| "negative row")?;
            match self.scenario.map.data.cells.get(y * width + x) {
                Some(ck_map::Surface::Lake) => Ok(lough),
                Some(ck_map::Surface::Sea { .. }) => Ok(sea),
                _ => Err("water move enters land".to_owned()),
            }
        };
        let length = step.length(self.scenario).ok_or("water step length")?;
        Ok(match step {
            WaterStep::Reach { reach, .. } => {
                let kind = n.reaches.get(*reach).ok_or("unknown reach")?.kind;
                vec![(
                    length,
                    match kind {
                        ck_map::ReachKind::River => river,
                        ck_map::ReachKind::Lough => lough,
                        ck_map::ReachKind::Tidal => sea,
                    },
                )]
            }
            WaterStep::ReachJoin { .. } => Vec::new(),
            WaterStep::CellJoin { cell, .. } => vec![(length, cell_speed(*cell)?)],
            WaterStep::Open { from, to } => {
                let half = length / BigInt::from(2);
                vec![(half.clone(), cell_speed(*from)?), (half, cell_speed(*to)?)]
            }
        })
    }
}

/// A delay-only transfer (no ground approach, as at a strait) adds its fixed delay and needs no carriers of its own: it takes the mode
/// of the leg before it, or of the leg after it when it is first, so a journey that needs no land travel needs no land carriers (11c.3
/// rule 10). A transfer with a ground approach keeps the land mode.
pub(super) fn adopt_neighbouring_modes(legs: &mut [Leg]) {
    for index in 0..legs.len() {
        let delay_only = legs[index].key[0] == 2 && legs[index].terms.is_empty();
        if !delay_only {
            continue;
        }
        if index > 0 {
            legs[index].mode = legs[index - 1].mode;
        } else if let Some(next) = legs.get(1).map(|leg| leg.mode) {
            legs[index].mode = next;
        }
    }
}
