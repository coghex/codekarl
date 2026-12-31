//! Exact rational path sampling, bend collection, and radius clipping.

use std::collections::BTreeMap;

use ck_sim::exact_ratio::ExactRatio;
use ck_sim::travel::LandWay;
use num_bigint::BigInt;

use crate::game::stretch_tables::{self, StretchTables, WaterTable};
use crate::game::travel::{Routes, TripKind, TripLeg};

use super::{Point, WITHIN_RADIUS, distance_squared, ratio, whole};

/// A point along the CK-402 legs: the leg and the distance along it in millimetres.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Along {
    pub(super) leg: usize,
    pub(super) along: ExactRatio,
}

impl Along {
    /// Whether this point comes strictly before `other` along the route.
    pub(super) fn before(&self, other: &Self) -> bool {
        (self.leg, &self.along) < (other.leg, &other.along)
    }

    /// Whether this point is the end of the route.
    pub(super) fn is_end_of(&self, trip: &[TripLeg]) -> bool {
        trip.len() == self.leg + 1 && self.along >= trip[self.leg].length_mm
    }
}

/// The part of a leg that is a crossing (CK-489 rule 1), as the distances along it, in millimetres, where the crossing starts and ends:
/// all of a water way, a strait or a tidal stretch; the delay of a transfer, which lies at the shore end of a boarding and at the start of
/// a landing, or is all of a delay alone. `None` for a land stretch, whose fords and wades are land, and for the walked approach of a
/// transfer, which is land.
pub(super) fn crossing_span(leg: &TripLeg) -> Option<(ExactRatio, ExactRatio)> {
    match &leg.kind {
        TripKind::Land { .. } => None,
        TripKind::Tidal { .. } | TripKind::Water { .. } | TripKind::Strait { .. } => {
            Some((whole(0), leg.length_mm.clone()))
        }
        TripKind::Transfer { boarding, .. } => {
            let at = if *boarding {
                leg.length_mm.clone()
            } else {
                whole(0)
            };
            Some((at.clone(), at))
        }
    }
}

/// Where the route first leaves land and where it last comes back to it: the start of its first crossing and the end of its last, or
/// `None` for a route with no crossing.
pub(super) fn crossing_bounds(trip: &[TripLeg]) -> Option<(Along, Along)> {
    let first = trip.iter().position(|leg| crossing_span(leg).is_some())?;
    let last = trip.iter().rposition(|leg| crossing_span(leg).is_some())?;
    let (start, _) = crossing_span(&trip[first])?;
    let (_, end) = crossing_span(&trip[last])?;
    Some((
        Along {
            leg: first,
            along: start,
        },
        Along {
            leg: last,
            along: end,
        },
    ))
}

/// Where a way is cut at the visiting radius of its two places (CK-478): the first point outside the radius of the first place and the
/// first point inside the radius of the last, found once for a way whatever is then made of it (its legs, with the geometry frozen or
/// not), so that a way that is evaluated and then frozen is cut once.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Cut {
    pub(super) start: Along,
    pub(super) end: Along,
}

/// The distances along a leg where its path bends, as the exact rationals or as whole micrometres (the same distances, kept as
/// integers where the leg's tables have them, so that reading them costs no rational arithmetic).
pub(super) enum Bends {
    Exact(Vec<ExactRatio>),
    /// In order.
    Micro(std::sync::Arc<[i128]>),
}

impl Bends {
    fn len(&self) -> usize {
        match self {
            Self::Exact(bends) => bends.len(),
            Self::Micro(bends) => bends.len(),
        }
    }

    fn get(&self, index: usize) -> ExactRatio {
        match self {
            Self::Exact(bends) => bends[index].clone(),
            Self::Micro(bends) => stretch_tables::from_um(bends[index]),
        }
    }

    /// How many bends are at or before `at`.
    fn up_to(&self, at: &ExactRatio) -> usize {
        match self {
            Self::Exact(bends) => bends.partition_point(|bend| bend <= at),
            // A bend is a whole number of micrometres, so it is at or before `at` exactly when it is at or before the micrometre
            // at or below `at`.
            Self::Micro(bends) => {
                let micrometres = (at * whole(1000)).floor().to_integer();
                let limit = i128::try_from(micrometres).unwrap_or(i128::MAX);
                bends.partition_point(|bend| *bend <= limit)
            }
        }
    }

    fn into_exact(self) -> Vec<ExactRatio> {
        match self {
            Self::Exact(bends) => bends,
            Self::Micro(bends) => bends
                .iter()
                .map(|bend| stretch_tables::from_um(*bend))
                .collect(),
        }
    }
}

/// The samples of a leg from a start, read one after another: the start, a point every [`SAMPLE_MM`] before the leg's end, every bend
/// between the start and the end, and the end, in order and with no point twice. The scan can ask for the sample after a distance, and
/// for the last one at or before it, without making the ones between.
pub(super) struct Samples {
    from: ExactRatio,
    length: ExactRatio,
    /// The bends of the leg, in order.
    bends: Bends,
}

impl Samples {
    pub(super) fn new(bends: Bends, from: ExactRatio, length: ExactRatio) -> Self {
        let bends = match bends {
            Bends::Exact(mut bends) => {
                bends.sort();
                bends.dedup();
                Bends::Exact(bends)
            }
            micro @ Bends::Micro(_) => micro,
        };
        Self {
            from,
            length,
            bends,
        }
    }

    /// The least sample after `at`, if there is one (`at` is at or after the start).
    pub(super) fn after(&self, at: &ExactRatio) -> Option<ExactRatio> {
        let step = whole(SAMPLE_MM);
        // The first point of the grid after `at`, if it is before the end of the leg.
        let count = ((at - &self.from) / &step).floor() + whole(1);
        let grid = &self.from + count * step;
        let mut found = (grid < self.length).then_some(grid);
        // The bends are in order, so the first one after `at` is the only one that can be the least.
        let first = self.bends.up_to(at);
        if first < self.bends.len() {
            let bend = self.bends.get(first);
            if bend > self.from
                && bend < self.length
                && found.as_ref().is_none_or(|best| bend < *best)
            {
                found = Some(bend);
            }
        }
        if self.length > self.from
            && self.length > *at
            && found.as_ref().is_none_or(|best| self.length < *best)
        {
            found = Some(self.length.clone());
        }
        found
    }

    /// The greatest sample at or before `at` (which is at or after the start).
    pub(super) fn at_or_before(&self, at: &ExactRatio) -> ExactRatio {
        // The end is the last sample of a leg that has one.
        if self.length > self.from && self.length <= *at {
            return self.length.clone();
        }
        let step = whole(SAMPLE_MM);
        let mut found = self.from.clone();
        let count = ((at - &self.from) / &step).floor();
        if count >= whole(1) {
            let grid = &self.from + count * step;
            if grid < self.length && grid > found {
                found = grid;
            }
        }
        let mut past = self.bends.up_to(at);
        while past > 0 {
            let bend = self.bends.get(past - 1);
            if bend > self.from && bend < self.length {
                if bend > found {
                    found = bend;
                }
                break;
            }
            past -= 1;
        }
        found
    }
}

/// Finds the points of a route where it leaves or reaches a disc, to the millimetre.
pub(super) struct Clipper<'a> {
    pub(super) scenario: &'a ck_map::Scenario,
    pub(super) ways: &'a [LandWay],
    pub(super) routes: &'a Routes,
    pub(super) trip: &'a [TripLeg],
    pub(super) units_per_mm: ExactRatio,
    /// The exact tables of the land stretches (CK-455): the point at a distance along a land leg is then found from them and not by
    /// the walk of `Routes::position`, which gives the same point.
    pub(super) tables: Option<&'a StretchTables>,
    /// The tables of the water legs this clip has placed points along, made once for each leg.
    pub(super) water: std::cell::RefCell<BTreeMap<usize, Option<std::rc::Rc<WaterTable>>>>,
}

/// The distance between samples along a leg, in millimetres, where nothing else is known of its shape.
pub(super) const SAMPLE_MM: i64 = 100_000;

/// Where, between two points of a path that is a straight line between them, it first comes within the radius of `centre`, if it does
/// so at the nearest point of the line to `centre` and not at either end: the distance along the path of that nearest point. A path
/// that dips into the disc and out again between two samples is found by this, not by looking at the samples. `None` when the nearest
/// point is no closer than the radius or the points coincide.
pub(super) fn chord_entry(
    from: &(ExactRatio, Point),
    to: &(ExactRatio, Point),
    centre: &Point,
    limit: &ExactRatio,
) -> Option<ExactRatio> {
    let (dx, dy) = (&to.1.0 - &from.1.0, &to.1.1 - &from.1.1);
    let length_squared = &dx * &dx + &dy * &dy;
    if length_squared == whole(0) {
        return None;
    }
    let dot = (&centre.0 - &from.1.0) * &dx + (&centre.1 - &from.1.1) * &dy;
    let t = (dot / &length_squared).max(whole(0)).min(whole(1));
    let nearest = (&from.1.0 + &dx * &t, &from.1.1 + &dy * &t);
    (distance_squared(&nearest, centre) <= *limit).then(|| &from.0 + (&to.0 - &from.0) * t)
}

impl Clipper<'_> {
    pub(super) fn point(&self, at: &Along) -> Result<Point, String> {
        let leg = &self.trip[at.leg];
        let found = match (self.tables, &leg.kind) {
            (Some(tables), TripKind::Land { .. } | TripKind::Tidal { .. }) => tables
                .of_leg(self.scenario, self.ways, leg)
                .and_then(|table| table.position(leg, &at.along)),
            (Some(tables), TripKind::Water { .. }) => self
                .water_table(at.leg)
                .and_then(|table| {
                    table.position(self.scenario, self.routes, tables, leg, &at.along)
                })
                .or_else(|| {
                    self.routes
                        .position(self.scenario, self.ways, leg, &at.along)
                }),
            _ => self
                .routes
                .position(self.scenario, self.ways, leg, &at.along),
        };
        found.ok_or_else(|| "a point of the way cannot be placed".to_owned())
    }

    /// The table of water leg `leg`, made once for the clip (`None` for a leg that is not water or whose steps the tables do not hold).
    fn water_table(&self, leg: usize) -> Option<std::rc::Rc<WaterTable>> {
        let tables = self.tables?;
        self.water
            .borrow_mut()
            .entry(leg)
            .or_insert_with(|| {
                tables
                    .water(self.scenario, self.routes, &self.trip[leg])
                    .map(std::rc::Rc::new)
            })
            .clone()
    }

    /// The distances along `leg` where its path bends, as `Routes::breakpoints` gives them.
    fn breakpoints(&self, leg: usize) -> Bends {
        let trip_leg = &self.trip[leg];
        let exact = || Bends::Exact(self.routes.breakpoints(self.scenario, self.ways, trip_leg));
        match (self.tables, &trip_leg.kind) {
            (Some(tables), TripKind::Land { .. }) => {
                match tables.of_leg(self.scenario, self.ways, trip_leg) {
                    Some(table) => table
                        .breakpoints_um()
                        .map_or_else(|| Bends::Exact(table.breakpoints()), Bends::Micro),
                    None => Bends::Exact(Vec::new()),
                }
            }
            (Some(tables), TripKind::Water { .. }) => self
                .water_table(leg)
                .and_then(|table| table.breakpoints_um(self.scenario, self.routes, tables))
                .map_or_else(exact, Bends::Micro),
            _ => exact(),
        }
    }

    /// The frozen path of the part `[from_mm, to_mm]` of leg `leg`: its points rounded to whole map units and each one's distance from
    /// the first in millimetres. Every bend of the leg on that part is a point, so the path runs along the network and not across its
    /// corners, and a point is added every [`SAMPLE_MM`] where no bend says otherwise (given up only for a leg too long to hold them).
    pub(super) fn path(
        &self,
        leg: usize,
        from_mm: &ExactRatio,
        to_mm: &ExactRatio,
    ) -> Result<(Vec<[i64; 2]>, Vec<u64>), String> {
        let round = |value: &ExactRatio| -> Result<i64, String> {
            i64::try_from((value + ratio(1, 2)).floor().to_integer())
                .map_err(|_| "a point is outside the map".to_owned())
        };
        let mut stops: Vec<ExactRatio> = self
            .breakpoints(leg)
            .into_exact()
            .into_iter()
            .filter(|bend| bend > from_mm && bend < to_mm)
            .collect();
        let mut sampled = Vec::new();
        let mut at = from_mm + whole(SAMPLE_MM);
        while at < *to_mm && sampled.len() < ck_economy::MOST_LEG_PATH {
            sampled.push(at.clone());
            at += whole(SAMPLE_MM);
        }
        if stops.len() + sampled.len() + 2 <= ck_economy::MOST_LEG_PATH {
            stops.extend(sampled);
        }
        stops.sort();
        stops.dedup();
        if stops.len() + 2 > ck_economy::MOST_LEG_PATH {
            return Err("a leg has more bends than a path holds".to_owned());
        }
        stops.insert(0, from_mm.clone());
        if to_mm > from_mm {
            stops.push(to_mm.clone());
        }
        let mut points = Vec::with_capacity(stops.len());
        let mut along = Vec::with_capacity(stops.len());
        for stop in &stops {
            let (x, y) = self.point(&Along {
                leg,
                along: stop.clone(),
            })?;
            points.push([round(&x)?, round(&y)?]);
            along.push(
                u64::try_from(round(&(stop - from_mm))?).map_err(|_| "a leg runs backwards")?,
            );
        }
        Ok((points, along))
    }

    /// The least whole-millimetre distance in `(low, high]` along `leg` at which `test` holds, given that it fails at `low` and holds at
    /// `high`.
    fn bisect(
        &self,
        leg: usize,
        mut low: ExactRatio,
        mut high: ExactRatio,
        test: &dyn Fn(&Point) -> bool,
    ) -> Result<ExactRatio, String> {
        while &high - &low > whole(1) {
            let mut middle = ((&low + &high) / BigInt::from(2)).floor();
            if middle <= low {
                // A span of a little over one millimetre (the end of a leg is not a whole millimetre) still shrinks.
                middle = &low + whole(1);
            }
            let point = self.point(&Along {
                leg,
                along: middle.clone(),
            })?;
            if test(&point) {
                high = middle;
            } else {
                low = middle;
            }
        }
        Ok(high)
    }

    /// The first point of the route 2 km (not under) from `centre` in a straight line (rule 10: where the way leaves home).
    pub(super) fn first_outside(
        &self,
        centre: &Point,
        radius: &ExactRatio,
    ) -> Result<Along, String> {
        let limit = radius * radius;
        let outside = |point: &Point| distance_squared(point, centre) >= limit;
        self.first(
            &Along {
                leg: 0,
                along: whole(0),
            },
            &outside,
            None,
        )?
        .ok_or_else(|| WITHIN_RADIUS.to_owned())
    }

    /// The first point at or after `start` within the radius of `centre` (rule 10: where the way arrives).
    pub(super) fn first_inside(
        &self,
        centre: &Point,
        radius: &ExactRatio,
        start: &Along,
    ) -> Result<Along, String> {
        let limit = radius * radius;
        let inside = |point: &Point| distance_squared(point, centre) <= limit;
        let begin = Along {
            leg: start.leg,
            along: start.along.clone(),
        };
        self.first(&begin, &inside, Some((centre, radius)))?
            .ok_or_else(|| "the way never comes within the radius of its last place".to_owned())
    }

    /// Whether the path of leg `leg` moves no faster across the map than [`Self::units_per_mm`] with a margin (a land leg of whole steps
    /// of the cells: a step covers its cells' distance in the length of a move between them, which is at most a thousandth over the
    /// side of the smallest cell for a diagonal), so that the distance from a point of the leg to the centre changes at most that fast
    /// along it. A tidal stretch, a transfer, a strait or a water leg is placed by its own stored length and is not held to it.
    fn jumpable(&self, leg: usize) -> bool {
        let trip_leg = &self.trip[leg];
        self.tables.is_some_and(|tables| {
            matches!(trip_leg.kind, TripKind::Land { .. })
                && tables
                    .of_leg(self.scenario, self.ways, trip_leg)
                    .is_some_and(|table| table.is_whole_land())
        })
    }

    /// A distance along a [jumpable](Self::jumpable) leg, in whole millimetres, within which every point of the leg from `here` is
    /// farther from `centre` than `radius`, or `None` when that is not a distance worth skipping. The distance from `here` to the centre
    /// is bounded below by the integer square root of the floor of its square, the radius is rounded up with a unit's margin, and the
    /// path moves at most 1.01 times [`Self::units_per_mm`] map units in a millimetre: all of it exact, none of it rounded the other way.
    fn safe_arc(&self, here: &Point, centre: &Point, radius: &ExactRatio) -> Option<ExactRatio> {
        let squared = distance_squared(here, centre).floor().to_integer();
        let far = ExactRatio::from_integer(squared.sqrt());
        let margin = radius.ceil() + whole(1);
        if far <= margin {
            return None;
        }
        let rate = &self.units_per_mm * ratio(101, 100);
        let arc = ((far - margin) / rate).floor();
        (arc >= whole(SAMPLE_MM)).then_some(arc)
    }

    /// An arc along water leg `leg` up to which every point of the leg after the one at `along` is outside the circle, and so is every
    /// piece of straight path between two samples there, or `None`. Each piece of a water leg (a step: a reach, a join, a move between
    /// two cells) holds all the points the leg has while it is on that step, in a box known exactly; the sample at `along` is on one
    /// piece, and while the box of that piece and of the pieces after it, taken together, is farther from the centre than the radius
    /// (with a unit's margin), no sample on them is inside, and no straight piece between two of them comes within it either.
    fn water_reach(
        &self,
        leg: usize,
        along: &ExactRatio,
        centre: &Point,
        radius: &ExactRatio,
    ) -> Option<ExactRatio> {
        let tables = self.tables?;
        let trip_leg = &self.trip[leg];
        let table = self.water_table(leg)?;
        let length = stretch_tables::to_um(&trip_leg.length_mm)?;
        let at = stretch_tables::to_um(along)?.min(length);
        let first = table.piece_at(at);
        let sums = table.sums_um();
        let reach = i128::try_from(radius.ceil().to_integer()).ok()? + 1;
        let (cx, cy) = (
            i128::try_from(centre.0.to_integer())
                .ok()
                .filter(|_| centre.0.is_integer())?,
            i128::try_from(centre.1.to_integer())
                .ok()
                .filter(|_| centre.1.is_integer())?,
        );
        let far = |bounds: &stretch_tables::Bbox| {
            let gap = |at: i128, low: i128, high: i128| (low - at).max(at - high).max(0);
            let (dx, dy) = (gap(cx, bounds[0], bounds[2]), gap(cy, bounds[1], bounds[3]));
            dx.checked_mul(dx)
                .zip(dy.checked_mul(dy))
                .and_then(|(x, y)| x.checked_add(y))
                .zip(reach.checked_mul(reach))
                .is_some_and(|(squared, limit)| squared > limit)
        };
        let mut bounds = table.piece_box(self.scenario, self.routes, tables, first)?;
        if !far(&bounds) {
            return None;
        }
        let mut last = first;
        while last + 1 < sums.len() {
            let Some(next) = table.piece_box(self.scenario, self.routes, tables, last + 1) else {
                break;
            };
            let joined = [
                bounds[0].min(next[0]),
                bounds[1].min(next[1]),
                bounds[2].max(next[2]),
                bounds[3].max(next[3]),
            ];
            if !far(&joined) {
                break;
            }
            bounds = joined;
            last += 1;
        }
        Some(stretch_tables::from_um(sums[last]))
    }

    /// The first point at or after `begin` where `test` holds. With `near` (a centre and radius) a leg that cannot come within the
    /// radius, because its start is farther from the centre than the leg is long plus the radius, is skipped without sampling, and
    /// between two samples the straight piece of path is tested at its nearest point to the centre, so a crossing that falls wholly
    /// between samples (a shallow or tangential one) is found.
    pub(super) fn first(
        &self,
        begin: &Along,
        test: &dyn Fn(&Point) -> bool,
        near: Option<(&Point, &ExactRatio)>,
    ) -> Result<Option<Along>, String> {
        let mut previous: Option<(usize, ExactRatio, Point)> = None;
        for leg in begin.leg..self.trip.len() {
            let from = if leg == begin.leg {
                begin.along.clone()
            } else {
                whole(0)
            };
            if let Some((centre, radius)) = near {
                let start = self.point(&Along {
                    leg,
                    along: from.clone(),
                })?;
                let reach = (&self.trip[leg].length_mm - &from) * &self.units_per_mm + radius;
                let gap = distance_squared(&start, centre);
                if gap > &reach * &reach {
                    previous = None;
                    continue;
                }
            }
            let samples = Samples::new(
                self.breakpoints(leg),
                from.clone(),
                self.trip[leg].length_mm.clone(),
            );
            // Where the path is provably far from the circle, the samples are not looked at one by one (see `safe_arc`).
            let jumps = near.filter(|_| self.jumpable(leg));
            let mut cursor = Some(from.clone());
            while let Some(along) = cursor.take() {
                let here = self.point(&Along {
                    leg,
                    along: along.clone(),
                })?;
                if test(&here) {
                    // Between the last sample that failed and this one lies the first point; at the very first sample it is that one.
                    return Ok(Some(match &previous {
                        Some((before, before_along, _)) if *before == leg => Along {
                            leg,
                            along: self.bisect(leg, before_along.clone(), along, test)?,
                        },
                        _ => Along { leg, along },
                    }));
                }
                if let (Some((centre, radius)), Some((before, before_along, before_point))) =
                    (near, &previous)
                    && *before == leg
                    && let Some(nearest) = chord_entry(
                        &(before_along.clone(), before_point.clone()),
                        &(along.clone(), here.clone()),
                        centre,
                        &(radius * radius),
                    )
                {
                    return Ok(Some(Along {
                        leg,
                        along: self.bisect(leg, before_along.clone(), nearest, test)?,
                    }));
                }
                cursor = samples.after(&along);
                // Where the path is provably far from the circle, the samples are not looked at one by one: up to `reach`, none of them
                // is inside and no piece of path between two of them comes within the radius (`safe_arc` for a land leg, `water_reach`
                // for a water one).
                let reach = near.and_then(|(centre, radius)| {
                    if jumps.is_some() {
                        self.safe_arc(&here, centre, radius).map(|arc| &along + arc)
                    } else {
                        self.water_reach(leg, &along, centre, radius)
                    }
                });
                if let Some(reach) = reach
                    && cursor.as_ref().is_some_and(|next| *next <= reach)
                {
                    // The scan goes on from the last sample at or before `reach`, which is the sample before the first one it looks
                    // at, as in the walk over every sample.
                    let last = samples.at_or_before(&reach);
                    let point = self.point(&Along {
                        leg,
                        along: last.clone(),
                    })?;
                    cursor = samples.after(&last);
                    previous = Some((leg, last, point));
                    continue;
                }
                previous = Some((leg, along, here));
            }
        }
        Ok(None)
    }
}
