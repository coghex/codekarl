//! A way trimmed, and its legs made, in whole numbers (CK-494).
//!
//! The exact clipper of the parent module trims a way with fractions of unlimited size. This trims it with whole numbers, and **every
//! decision it makes is the exact clipper's**: a point of a leg is the exact fraction `(x / d, y / d)` of whole numbers the tables give (no
//! rounding), and whether it is inside a radius is decided by the squares of whole numbers, 256 bits wide where they need to be, with the
//! exact calculation for the one comparison that does not fit them. So every test of the halving, every sample, every leg of the way and
//! both cuts are the exact clipper's own, to the same whole millimetre. Only what is *made* from the cuts is rounded, each quantity once, in
//! a fixed unit, halves up:
//!
//! | quantity | unit | where it is rounded |
//! |---|---|---|
//! | a term's work, a leg's fixed delay | whole millionths of their unit | the one division that makes the part of a stretch kept |
//! | a point of the frozen path, the arrival point | whole map units | the one division of the fraction the table gives |
//! | a distance in a leg's `along` | whole millimetres | `(micrometres + 500) / 1000` |
//!
//! A way the whole numbers cannot hold is left to the exact clipper ([`Unmodelled`]): a stretch or water step whose length is not whole
//! micrometres, a leg the tables do not hold, a point that cannot be placed in whole numbers, a cut that is not a whole number of
//! millimetres along its leg (a shallow contact, found at the nearest point of a straight piece), and a path that comes within the radius
//! between two samples (the exact clipper finds that contact at the nearest point of the piece).

use std::sync::Arc;

use ck_economy::{Delays, Leg, Mode, Speed, Term};
use ck_sim::travel::{LandWay, TravelProfile, TravelRules, WayState};
use num_bigint::BigInt;
use num_rational::BigRational;

use super::{Along, CELL_UNITS, Cut, Journey, WITHIN_RADIUS, adopt_neighbouring_modes, whole};
use crate::game::stretch_tables::{Fp, LandTable, StretchTables, WaterTable, to_um};
use crate::game::travel::{Routes, TripKind, TripLeg, WaterStep};

/// Micrometres in a millimetre.
const UM: i128 = 1000;

/// The distance between samples along a leg in micrometres (100 m), where nothing else is known of its shape.
const SAMPLE_UM: i128 = 100_000_000;

/// Millionths in a unit.
const MILLIONTHS: i128 = 1_000_000;

/// A leg's frozen path: its points in whole map units, and each one's distance along the leg in whole millimetres.
type FrozenPath = (Vec<[i64; 2]>, Vec<u64>);

/// What the model and the path say when a number does not fit the machine's whole numbers: the exact clipper makes the way, which can
/// hold it (never an error of the route's data, which is the exact clipper's to report).
const NUMERIC: &str = "a number of the way does not fit machine whole numbers";

/// What a scan says when the way is not one it can hold in whole numbers: the exact clipper trims it.
struct Unmodelled;

/// The radius of a visiting circle in map units, as the fraction `n / d` the exact clipper holds it as.
#[derive(Clone, Copy)]
struct Radius {
    n: i128,
    d: i128,
}

impl Radius {
    /// The least whole number of map units that is not under it.
    fn ceil(self) -> i128 {
        (self.n + self.d - 1).div_euclid(self.d)
    }
}

/// The visiting circles of a way's two places, in whole map units: each centre and its radius as a fraction.
struct WholeCircles {
    home: (i128, i128),
    away: (i128, i128),
    leave: Radius,
    arrive: Radius,
}

/// `a x b` as 256 bits: `(high, low)`.
fn wide_mul(a: u128, b: u128) -> (u128, u128) {
    const MASK: u128 = (1 << 64) - 1;
    let (a1, a0) = (a >> 64, a & MASK);
    let (b1, b0) = (b >> 64, b & MASK);
    let (p00, p01, p10, p11) = (a0 * b0, a0 * b1, a1 * b0, a1 * b1);
    let middle = (p00 >> 64) + (p01 & MASK) + (p10 & MASK);
    let low = (p00 & MASK) | (middle << 64);
    let high = p11 + (p01 >> 64) + (p10 >> 64) + (middle >> 64);
    (high, low)
}

/// How the squared distance of `p` from the whole-unit point `c` compares with the square of `radius`, exactly.
fn compare_radius(p: &Fp, c: (i128, i128), radius: Radius) -> std::cmp::Ordering {
    let fast = || -> Option<std::cmp::Ordering> {
        let dx = p.x.checked_sub(c.0.checked_mul(p.d)?)?.unsigned_abs();
        let dy = p.y.checked_sub(c.1.checked_mul(p.d)?)?.unsigned_abs();
        // Each square must fit with the other's: a distance of 2^62 units of `1 / d` is far outside any radius, but is decided below.
        if dx >= 1 << 63 || dy >= 1 << 63 {
            return None;
        }
        let squared = dx * dx + dy * dy;
        let rd = u128::try_from(radius.d).ok()?;
        let rn = u128::try_from(radius.n).ok()?;
        let d = u128::try_from(p.d).ok()?;
        if rd >= 1 << 63 || rn >= 1 << 63 || d >= 1 << 63 {
            return None;
        }
        // squared / d^2  against  rn^2 / rd^2, cross-multiplied.
        let left = wide_mul(squared, rd * rd);
        let right = wide_mul(rn * rn, d * d);
        Some(left.cmp(&right))
    };
    fast().unwrap_or_else(|| {
        // The one comparison that does not fit: the exact calculation.
        compare_limit(
            p,
            c,
            &BigRational::new(BigInt::from(radius.n), BigInt::from(radius.d)),
        )
    })
}

/// How the squared distance of `p` from the whole-unit point `c` compares with the square of `limit`, in fractions of any size.
fn compare_limit(p: &Fp, c: (i128, i128), limit: &BigRational) -> std::cmp::Ordering {
    let point = |value: i128, d: i128| BigRational::new(BigInt::from(value), BigInt::from(d));
    let (dx, dy) = (
        point(p.x, p.d) - BigRational::from_integer(BigInt::from(c.0)),
        point(p.y, p.d) - BigRational::from_integer(BigInt::from(c.1)),
    );
    let distance = &dx * &dx + &dy * &dy;
    distance.cmp(&(limit * limit))
}

/// What a leg's points are read from.
enum Geo {
    /// A land stretch of whole steps.
    Land(Arc<LandTable>),
    /// A straight line between two points (a tidal stretch, a landing approach, a strait).
    Line((i128, i128), (i128, i128)),
    /// A water leg.
    Water(std::rc::Rc<WaterTable>),
}

/// A leg of the itinerary in whole numbers.
struct Whole {
    kind: TripKind,
    /// The length in whole micrometres.
    length_um: i128,
    geo: Geo,
    /// The distances along the leg where its path bends, in whole micrometres, in order.
    bends: Arc<[i128]>,
}

/// The way trimmer in whole numbers, over the same inputs as the exact clipper.
pub(super) struct WholeTrimmer<'a> {
    pub(super) scenario: &'a ck_map::Scenario,
    pub(super) ways: &'a [LandWay],
    pub(super) rules: &'a TravelRules,
    pub(super) base: &'a TravelProfile,
    pub(super) states: &'a std::collections::BTreeMap<u64, WayState>,
    pub(super) radius_m: u64,
    pub(super) tables: &'a StretchTables,
}

impl WholeTrimmer<'_> {
    fn centre(&self, cell: [i32; 2]) -> (i128, i128) {
        let origin = self.scenario.map.data.crop.origin;
        (
            (i128::from(origin.x) + i128::from(cell[0])) * i128::from(CELL_UNITS)
                + i128::from(CELL_UNITS) / 2,
            (i128::from(origin.y) + i128::from(cell[1])) * i128::from(CELL_UNITS)
                + i128::from(CELL_UNITS) / 2,
        )
    }

    fn node_cell(&self, id: u64) -> Option<[i32; 2]> {
        self.scenario
            .network
            .as_ref()?
            .nodes
            .iter()
            .find(|node| node.id == id)
            .map(|node| node.cell)
    }

    /// The radius of the visiting circle round a cell, in map units, at the row of the cell.
    fn radius(&self, cell: [i32; 2]) -> Option<Radius> {
        let side = i128::from(
            *self
                .scenario
                .network
                .as_ref()?
                .cell_side_mm
                .get(usize::try_from(cell[1]).ok()?)?,
        );
        let n = i128::from(self.radius_m)
            .checked_mul(1000)?
            .checked_mul(i128::from(CELL_UNITS))?;
        let g = {
            let (mut a, mut b) = (n, side);
            while b != 0 {
                (a, b) = (b, a % b);
            }
            a.max(1)
        };
        Some(Radius {
            n: n / g,
            d: side / g,
        })
    }

    /// The itinerary in whole numbers, or `None` when the route has a part this does not hold.
    fn legs(&self, routes: &Routes, trip: &[TripLeg]) -> Option<Vec<Whole>> {
        let network = self.scenario.network.as_ref()?;
        let no_bends: Arc<[i128]> = Arc::from(Vec::new());
        let mut legs = Vec::with_capacity(trip.len());
        for leg in trip {
            let length_um = to_um(&leg.length_mm)?;
            let (geo, bends) = match &leg.kind {
                TripKind::Land { way, backward } => {
                    let table =
                        self.tables
                            .land(self.scenario, self.ways.get(*way)?.id, *backward)?;
                    if !table.is_whole_land() {
                        return None;
                    }
                    let bends = table.breakpoints_um()?;
                    (Geo::Land(table), bends)
                }
                TripKind::Tidal { way, backward } => {
                    let id = self.ways.get(*way)?.id;
                    let stretch = network.stretches.iter().find(|stretch| stretch.id == id)?;
                    let mut cells = stretch.cells.clone();
                    if *backward {
                        cells.reverse();
                    }
                    (
                        Geo::Line(self.centre(*cells.first()?), self.centre(*cells.last()?)),
                        Arc::clone(&no_bends),
                    )
                }
                TripKind::Transfer {
                    landing,
                    node,
                    boarding,
                } => {
                    let from = self.centre(self.node_cell(*node)?);
                    let shore = landing
                        .and_then(|index| network.landings.get(index))
                        .map_or(from, |entry| self.centre(entry.shore));
                    // A transfer of no length is at the node, whichever way it goes (`Routes::position`), and not at the shore it would
                    // have started from.
                    let line = if length_um == 0 {
                        Geo::Line(from, from)
                    } else if *boarding {
                        Geo::Line(from, shore)
                    } else {
                        Geo::Line(shore, from)
                    };
                    (line, Arc::clone(&no_bends))
                }
                TripKind::Strait { index, backward } => {
                    let strait = network.straits.get(*index)?;
                    let (from, to) = if *backward {
                        (strait.to, strait.from)
                    } else {
                        (strait.from, strait.to)
                    };
                    (
                        Geo::Line(
                            self.centre(self.node_cell(from)?),
                            self.centre(self.node_cell(to)?),
                        ),
                        Arc::clone(&no_bends),
                    )
                }
                TripKind::Water { .. } => {
                    let table = self.tables.water(self.scenario, routes, leg)?;
                    let bends = table.breakpoints_um(self.scenario, routes, self.tables)?;
                    (Geo::Water(std::rc::Rc::new(table)), bends)
                }
            };
            legs.push(Whole {
                kind: leg.kind.clone(),
                length_um,
                geo,
                bends,
            });
        }
        Some(legs)
    }

    /// The point `distance_um` along a leg, as the exact fraction the exact clipper places.
    fn point(&self, routes: &Routes, leg: &Whole, distance_um: i128) -> Result<Fp, Unmodelled> {
        let distance = distance_um.clamp(0, leg.length_um);
        let found = match &leg.geo {
            Geo::Land(table) => table.position_fp(leg.length_um, distance),
            Geo::Line(a, b) => {
                if leg.length_um == 0 {
                    Some(Fp::whole(*a))
                } else {
                    let numerator = |from: i128, to: i128| -> Option<i128> {
                        from.checked_mul(leg.length_um)?
                            .checked_add((to - from).checked_mul(distance)?)
                    };
                    numerator(a.0, b.0)
                        .zip(numerator(a.1, b.1))
                        .map(|(x, y)| Fp {
                            x,
                            y,
                            d: leg.length_um,
                        })
                }
            }
            Geo::Water(table) => table
                .position_fp(self.scenario, routes, self.tables, leg.length_um, distance)
                .or_else(|| {
                    // A water leg of no steps (a landing next to the one it boards from) is at the landing it starts from.
                    let TripKind::Water { from, .. } = &leg.kind else {
                        return None;
                    };
                    let landing = self.scenario.network.as_ref()?.landings.get(*from)?;
                    match landing.cell {
                        Some(cell) => Some(Fp::whole(self.centre(cell))),
                        None => self
                            .tables
                            .joint_point(self.scenario, landing.joint?)
                            .map(Fp::whole),
                    }
                }),
        };
        found.ok_or(Unmodelled)
    }

    /// The least sample after `at` on a leg scanned from `from`: the next point of the grid, the next bend, or the end.
    fn after(leg: &Whole, from: i128, at: i128) -> Option<i128> {
        let grid = from + ((at - from).div_euclid(SAMPLE_UM) + 1) * SAMPLE_UM;
        let mut found = (grid < leg.length_um).then_some(grid);
        let first = leg.bends.partition_point(|bend| *bend <= at);
        if let Some(bend) = leg.bends.get(first).copied()
            && bend > from
            && bend < leg.length_um
            && found.is_none_or(|best| bend < best)
        {
            found = Some(bend);
        }
        if leg.length_um > from
            && leg.length_um > at
            && found.is_none_or(|best| leg.length_um < best)
        {
            found = Some(leg.length_um);
        }
        found
    }

    /// The greatest sample at or before `at` on a leg scanned from `from`.
    fn at_or_before(leg: &Whole, from: i128, at: i128) -> i128 {
        if leg.length_um > from && leg.length_um <= at {
            return leg.length_um;
        }
        let mut found = from;
        let count = (at - from).div_euclid(SAMPLE_UM);
        if count >= 1 {
            let grid = from + count * SAMPLE_UM;
            if grid < leg.length_um && grid > found {
                found = grid;
            }
        }
        let mut past = leg.bends.partition_point(|bend| *bend <= at);
        while past > 0 {
            let bend = leg.bends[past - 1];
            if bend > from && bend < leg.length_um {
                if bend > found {
                    found = bend;
                }
                break;
            }
            past -= 1;
        }
        found
    }

    /// The least whole-millimetre distance in `(low, high]` along a leg at which `test` holds, given that it fails at `low` and holds at
    /// `high`, in micrometres: the exact clipper's halving.
    fn bisect(
        &self,
        routes: &Routes,
        leg: &Whole,
        low: i128,
        high: i128,
        test: &dyn Fn(&Fp) -> bool,
    ) -> Result<i128, Unmodelled> {
        let (mut low, mut high) = (low, high);
        while high - low > UM {
            let mut middle = (low + high).div_euclid(2 * UM) * UM;
            if middle <= low {
                // A span of a little over one millimetre (the end of a leg is not a whole millimetre) still shrinks.
                middle = low + UM;
            }
            let point = self.point(routes, leg, middle)?;
            if test(&point) {
                high = middle;
            } else {
                low = middle;
            }
        }
        Ok(high)
    }

    /// Whether the straight piece of path from `from` to `to`, two samples neither of which is inside the circle, comes within the radius
    /// at its nearest point to the centre (the exact clipper then finds a cut there, which this does not make). Decided with rounded
    /// points where they are clearly far, and exactly where they are not.
    fn chord_within(from: &Fp, to: &Fp, centre: (i128, i128), radius: Radius) -> bool {
        let (Some(a), Some(b)) = (from.rounded(), to.rounded()) else {
            return Self::chord_exact(from, to, centre, radius);
        };
        // The distance from the centre to the piece moves by at most the distance an end moves in rounding (under one unit).
        let reach = radius.ceil() + 2;
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let length_squared = dx * dx + dy * dy;
        let nearest = if length_squared == 0 {
            a
        } else {
            let dot = ((centre.0 - a.0) * dx + (centre.1 - a.1) * dy).clamp(0, length_squared);
            (
                a.0 + (dx * dot).div_euclid(length_squared),
                a.1 + (dy * dot).div_euclid(length_squared),
            )
        };
        let (gx, gy) = (nearest.0 - centre.0, nearest.1 - centre.1);
        // The nearest of the rounded piece, within a unit of the rounding of the piece: clearly far is not within.
        if gx * gx + gy * gy > (reach + 1) * (reach + 1) {
            return false;
        }
        Self::chord_exact(from, to, centre, radius)
    }

    /// [`Self::chord_within`] by the exact calculation of the exact clipper.
    fn chord_exact(from: &Fp, to: &Fp, centre: (i128, i128), radius: Radius) -> bool {
        let point = |p: &Fp| {
            (
                BigRational::new(BigInt::from(p.x), BigInt::from(p.d)),
                BigRational::new(BigInt::from(p.y), BigInt::from(p.d)),
            )
        };
        let (p, q) = (point(from), point(to));
        let c = (
            BigRational::from_integer(BigInt::from(centre.0)),
            BigRational::from_integer(BigInt::from(centre.1)),
        );
        let (dx, dy) = (&q.0 - &p.0, &q.1 - &p.1);
        let length_squared = &dx * &dx + &dy * &dy;
        if length_squared == whole(0) {
            return false;
        }
        let dot = (&c.0 - &p.0) * &dx + (&c.1 - &p.1) * &dy;
        let t = (dot / &length_squared).max(whole(0)).min(whole(1));
        let nearest = (&p.0 + &dx * &t, &p.1 + &dy * &t);
        let (gx, gy) = (&nearest.0 - &c.0, &nearest.1 - &c.1);
        let limit = BigRational::new(BigInt::from(radius.n), BigInt::from(radius.d));
        &gx * &gx + &gy * &gy <= &limit * &limit
    }

    /// A distance along a land leg of whole steps, in whole micrometres, within which every point from `here` is farther from `centre`
    /// than `radius`, or `None` when that is not a distance worth skipping: the exact clipper's `safe_arc`, in whole numbers.
    fn safe_arc(
        here: &Fp,
        centre: (i128, i128),
        radius: Radius,
        min_side_mm: i128,
    ) -> Option<i128> {
        let dx = here
            .x
            .checked_sub(centre.0.checked_mul(here.d)?)?
            .unsigned_abs();
        let dy = here
            .y
            .checked_sub(centre.1.checked_mul(here.d)?)?
            .unsigned_abs();
        if dx >= 1 << 63 || dy >= 1 << 63 {
            return None;
        }
        let d = u128::try_from(here.d).ok()?;
        // The floor of the squared distance, whole.
        let squared = (dx * dx + dy * dy) / (d * d);
        let far = i128::try_from(squared.isqrt()).ok()?;
        let margin = radius.ceil() + 1;
        if far <= margin {
            return None;
        }
        // The path moves at most 1.01 times `units_per_mm` map units in a millimetre, `units_per_mm` being `CELL_UNITS / min_side_mm`.
        let arc_mm = (far - margin)
            .checked_mul(min_side_mm)?
            .checked_mul(100)?
            .div_euclid(i128::from(CELL_UNITS) * 101);
        (arc_mm >= SAMPLE_UM / UM).then_some(arc_mm * UM)
    }

    /// An arc along water leg `leg` up to which every point of the leg after the one at `at` is outside the circle: the exact clipper's
    /// `water_reach`.
    fn water_reach(
        &self,
        routes: &Routes,
        leg: &Whole,
        at: i128,
        centre: (i128, i128),
        radius: Radius,
    ) -> Option<i128> {
        let Geo::Water(table) = &leg.geo else {
            return None;
        };
        let at = at.min(leg.length_um);
        let first = table.piece_at(at);
        let sums = table.sums_um();
        let reach = radius.ceil() + 1;
        let far = |bounds: &crate::game::stretch_tables::Bbox| {
            let gap = |at: i128, low: i128, high: i128| (low - at).max(at - high).max(0);
            let (dx, dy) = (
                gap(centre.0, bounds[0], bounds[2]),
                gap(centre.1, bounds[1], bounds[3]),
            );
            dx.checked_mul(dx)
                .zip(dy.checked_mul(dy))
                .and_then(|(x, y)| x.checked_add(y))
                .zip(reach.checked_mul(reach))
                .is_some_and(|(squared, limit)| squared > limit)
        };
        let mut bounds = table.piece_box(self.scenario, routes, self.tables, first)?;
        if !far(&bounds) {
            return None;
        }
        let mut last = first;
        while last + 1 < sums.len() {
            let Some(next) = table.piece_box(self.scenario, routes, self.tables, last + 1) else {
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
        Some(sums[last])
    }

    /// The first point at or after `begin` where `test` holds, in micrometres along its leg; with `near` (a centre and a radius) a leg
    /// that cannot come within the radius is skipped without sampling, and a piece of path between two samples that comes within the
    /// radius is not this scan's to cut (`Unmodelled`).
    fn first(
        &self,
        routes: &Routes,
        legs: &[Whole],
        begin: (usize, i128),
        test: &dyn Fn(&Fp) -> bool,
        near: Option<((i128, i128), Radius)>,
        min_side_mm: i128,
    ) -> Result<Option<(usize, i128)>, Unmodelled> {
        let mut previous: Option<(usize, i128, Fp)> = None;
        for (index, leg) in legs.iter().enumerate().skip(begin.0) {
            let from = if index == begin.0 { begin.1 } else { 0 };
            if let Some((centre, radius)) = near {
                let start = self.point(routes, leg, from)?;
                if Self::too_far(&start, centre, radius, leg.length_um - from, min_side_mm) {
                    previous = None;
                    continue;
                }
            }
            let jumps = near.filter(|_| matches!(leg.geo, Geo::Land(_)));
            let mut cursor = Some(from);
            while let Some(at) = cursor.take() {
                let here = self.point(routes, leg, at)?;
                if test(&here) {
                    // Between the last sample that failed and this one lies the first point; at the very first sample it is that one.
                    return Ok(Some(match &previous {
                        Some((before, before_at, _)) if *before == index => {
                            (index, self.bisect(routes, leg, *before_at, at, test)?)
                        }
                        _ => (index, at),
                    }));
                }
                if let (Some((centre, radius)), Some((before, _, before_point))) = (near, &previous)
                    && *before == index
                    && Self::chord_within(before_point, &here, centre, radius)
                {
                    return Err(Unmodelled);
                }
                cursor = Self::after(leg, from, at);
                // Where the path is provably far from the circle, the samples are not looked at one by one.
                let reach = near.and_then(|(centre, radius)| {
                    if jumps.is_some() {
                        Self::safe_arc(&here, centre, radius, min_side_mm).map(|arc| at + arc)
                    } else {
                        self.water_reach(routes, leg, at, centre, radius)
                    }
                });
                if let Some(reach) = reach
                    && cursor.is_some_and(|next| next <= reach)
                {
                    let last = Self::at_or_before(leg, from, reach);
                    let point = self.point(routes, leg, last)?;
                    cursor = Self::after(leg, from, last);
                    previous = Some((index, last, point));
                    continue;
                }
                previous = Some((index, at, here));
            }
        }
        Ok(None)
    }

    /// Whether a leg of `rest_um` micrometres still to scan, from the point `start`, cannot come within `radius` of `centre`: the exact clipper's
    /// test, which skips the leg when the squared gap from the start to the centre is over the square of the most the rest of the leg can
    /// span (`rest x units_per_mm`) and the radius. Decided by the bounds of the whole numbers where they are clear, and exactly (in
    /// fractions of any size, so that no product can overflow) where the gap is within a map unit of the reach or a bound does not fit.
    fn too_far(
        start: &Fp,
        centre: (i128, i128),
        radius: Radius,
        rest_um: i128,
        min_side_mm: i128,
    ) -> bool {
        Self::bounded_too_far(start, centre, radius, rest_um, min_side_mm).unwrap_or_else(|| {
            let cell = BigInt::from(CELL_UNITS);
            let span = BigRational::new(
                BigInt::from(rest_um) * cell,
                BigInt::from(min_side_mm) * BigInt::from(UM),
            );
            let reach = span + BigRational::new(BigInt::from(radius.n), BigInt::from(radius.d));
            compare_limit(start, centre, &reach).is_gt()
        })
    }

    /// [`Self::too_far`] by the whole-number bounds on the reach (a whole number of map units under it and one over it), or `None` where
    /// the bounds leave the decision open or a number of them does not fit.
    fn bounded_too_far(
        start: &Fp,
        centre: (i128, i128),
        radius: Radius,
        rest_um: i128,
        min_side_mm: i128,
    ) -> Option<bool> {
        let span = rest_um
            .checked_mul(i128::from(CELL_UNITS))?
            .div_euclid(min_side_mm.checked_mul(UM)?);
        let low = span.checked_add(radius.n.div_euclid(radius.d))?;
        let high = span.checked_add(1)?.checked_add(radius.ceil())?;
        if compare_radius(start, centre, Radius { n: high, d: 1 }).is_gt() {
            return Some(true);
        }
        if compare_radius(start, centre, Radius { n: low, d: 1 }).is_le() {
            return Some(false);
        }
        None
    }
}

/// `a x b / c`, rounded half up, for non-negative `a` and `b` and positive `c`; `None` when it does not fit.
fn proportion(a: i128, b: i128, c: i128) -> Option<i128> {
    if c <= 0 {
        return None;
    }
    let scaled = a.checked_mul(b)?.checked_mul(2)?.checked_add(c)?;
    Some(scaled.div_euclid(c.checked_mul(2)?))
}

/// The part of a leg that is a crossing (CK-489 rule 1), as the distances along it in micrometres where it starts and ends.
fn crossing_span(leg: &Whole) -> Option<(i128, i128)> {
    match &leg.kind {
        TripKind::Land { .. } => None,
        TripKind::Tidal { .. } | TripKind::Water { .. } | TripKind::Strait { .. } => {
            Some((0, leg.length_um))
        }
        TripKind::Transfer { boarding, .. } => {
            let at = if *boarding { leg.length_um } else { 0 };
            Some((at, at))
        }
    }
}

/// A cut as the whole-micrometre distance along its leg, or `None` when it is not a whole number of millimetres.
fn whole_mm(at: &Along) -> Option<(usize, i128)> {
    let along = &at.along;
    if !along.is_integer() {
        return None;
    }
    Some((at.leg, i128::try_from(along.to_integer()).ok()? * UM))
}

fn cut_at((leg, along_um): (usize, i128)) -> Along {
    Along {
        leg,
        along: whole(i64::try_from(along_um / UM).unwrap_or(i64::MAX)),
    }
}

impl WholeTrimmer<'_> {
    /// The way from `from` to `to` over `trip`, trimmed in whole numbers, and the cut it was made with; `Ok(None)` when the way is one the
    /// whole numbers do not hold and the exact clipper trims it.
    ///
    /// # Errors
    /// The exact clipper's, for a way that never leaves the first radius or never comes within the last.
    pub(super) fn way_cut(
        &self,
        routes: &Routes,
        trip: &[TripLeg],
        from: u64,
        to: u64,
        geometry: bool,
        cut: Option<&Cut>,
    ) -> Result<Option<(Journey, Cut)>, String> {
        let (Some(home_cell), Some(away_cell)) = (self.node_cell(from), self.node_cell(to)) else {
            return Err(format!("unknown node {from} or {to}"));
        };
        let (Some(leave), Some(arrive)) = (self.radius(home_cell), self.radius(away_cell)) else {
            return Err("row outside the map".to_owned());
        };
        let circles = WholeCircles {
            home: self.centre(home_cell),
            away: self.centre(away_cell),
            leave,
            arrive,
        };
        self.way_within(routes, trip, &circles, geometry, cut)
    }

    /// [`Self::way_cut`] between the visiting circles `circles` as the exact clipper holds them, `Ok(None)` where they are not whole
    /// numbers of map units and fractions of them.
    #[cfg(test)]
    pub(super) fn way_cut_in(
        &self,
        routes: &Routes,
        trip: &[TripLeg],
        circles: &super::Circles,
        geometry: bool,
        cut: Option<&Cut>,
    ) -> Result<Option<(Journey, Cut)>, String> {
        let whole_point = |point: &super::Point| -> Option<(i128, i128)> {
            Some((
                i128::try_from(point.0.to_integer())
                    .ok()
                    .filter(|_| point.0.is_integer())?,
                i128::try_from(point.1.to_integer())
                    .ok()
                    .filter(|_| point.1.is_integer())?,
            ))
        };
        let radius_of = |radius: &BigRational| -> Option<Radius> {
            Some(Radius {
                n: i128::try_from(radius.numer().clone()).ok()?,
                d: i128::try_from(radius.denom().clone()).ok()?,
            })
        };
        let (Some(home), Some(away), Some(leave), Some(arrive)) = (
            whole_point(&circles.home),
            whole_point(&circles.away),
            radius_of(&circles.leave),
            radius_of(&circles.arrive),
        ) else {
            return Ok(None);
        };
        self.way_within(
            routes,
            trip,
            &WholeCircles {
                home,
                away,
                leave,
                arrive,
            },
            geometry,
            cut,
        )
    }

    #[expect(
        clippy::too_many_lines,
        reason = "The cut, then the legs between the cuts, then the arrival, in the order the exact clipper makes them."
    )]
    fn way_within(
        &self,
        routes: &Routes,
        trip: &[TripLeg],
        circles: &WholeCircles,
        geometry: bool,
        cut: Option<&Cut>,
    ) -> Result<Option<(Journey, Cut)>, String> {
        let Some(legs) = self.legs(routes, trip) else {
            return Ok(None);
        };
        let network = self
            .scenario
            .network
            .as_ref()
            .ok_or("scenario has no network")?;
        let min_side = i128::from(
            network
                .cell_side_mm
                .iter()
                .copied()
                .min()
                .ok_or("the network has no cell sides")?,
        );
        let (home, away) = (circles.home, circles.away);
        let (leave, arrive) = (circles.leave, circles.arrive);
        let (start, end) = if let Some(cut) = cut {
            let (Some(start), Some(end)) = (whole_mm(&cut.start), whole_mm(&cut.end)) else {
                return Ok(None);
            };
            (start, end)
        } else {
            // A way is on land joined to its places (CK-489): it starts no later than where the route first leaves land and ends no
            // earlier than where the route last comes back to it, so that no crossing is cut off by the straight-line radius.
            let first_crossing = legs.iter().position(|leg| crossing_span(leg).is_some());
            let last_crossing = legs.iter().rposition(|leg| crossing_span(leg).is_some());
            let crossings = first_crossing.zip(last_crossing).and_then(|(first, last)| {
                Some((
                    (first, crossing_span(&legs[first])?.0),
                    (last, crossing_span(&legs[last])?.1),
                ))
            });
            let outside = |point: &Fp| compare_radius(point, home, leave).is_ge();
            let found = match self.first(routes, &legs, (0, 0), &outside, None, min_side) {
                Ok(found) => found,
                Err(Unmodelled) => return Ok(None),
            };
            let start = match (found, crossings) {
                (Some(found), Some((first, _))) if first < found => first,
                (Some(found), _) => found,
                (None, Some((first, _))) => first,
                (None, None) => return Err(WITHIN_RADIUS.to_owned()),
            };
            let end = match crossings {
                None => self.arrival(routes, &legs, start, away, arrive, min_side)?,
                // The route ends with its last crossing: the way ends where the route does.
                Some((_, last)) if last.0 + 1 == legs.len() && last.1 >= legs[last.0].length_um => {
                    Some(last)
                }
                Some((_, last)) => self.arrival(routes, &legs, last, away, arrive, min_side)?,
            };
            let whole_mm = |at: (usize, i128)| (at.1 % UM == 0).then_some(at);
            let (Some(start), Some(end)) = (whole_mm(start), end.and_then(whole_mm)) else {
                return Ok(None);
            };
            (start, end)
        };
        let mut made: Vec<Leg> = Vec::new();
        for (index, leg) in legs.iter().enumerate() {
            let first = if index == start.0 { start.1 } else { 0 };
            let last = if index == end.0 { end.1 } else { leg.length_um };
            // Legs before the start or after the end are not on the way. A leg that takes some of the way is on it; so is a leg of no
            // length (a transfer's delay) that lies before the end, but not one at the arrival point itself. Every crossing between the
            // two cuts is on the way, whatever its length (CK-489 rule 4).
            let on = index >= start.0
                && index <= end.0
                && (last > first
                    || (leg.length_um == 0 && index < end.0)
                    || crossing_span(leg).is_some());
            if !on {
                continue;
            }
            let mut modelled = match self.model(leg, routes, trip.get(index), first, last) {
                Ok(Some(modelled)) => modelled,
                Ok(None) => return Ok(None),
                Err(problem) if problem == NUMERIC => return Ok(None),
                Err(problem) => return Err(problem),
            };
            if geometry {
                match self.path(routes, leg, first, last) {
                    Ok(Some((path, along))) => (modelled.path, modelled.along) = (path, along),
                    Ok(None) => return Ok(None),
                    Err(problem) if problem == NUMERIC => return Ok(None),
                    Err(problem) => return Err(problem),
                }
            }
            made.push(modelled);
        }
        adopt_neighbouring_modes(&mut made);
        let last = &legs[end.0];
        let at = end.1.min(last.length_um);
        let Ok(point) = self.point(routes, last, at) else {
            return Ok(None);
        };
        let Some((x, y)) = point.rounded() else {
            return Ok(None);
        };
        let (Ok(x), Ok(y)) = (i64::try_from(x), i64::try_from(y)) else {
            return Ok(None);
        };
        Ok(Some((
            Journey {
                legs: made,
                arrival: [x, y],
            },
            Cut {
                start: cut_at(start),
                end: cut_at(end),
            },
        )))
    }

    /// The first point at or after `begin` within the radius of `away` (rule 10: where the way arrives).
    fn arrival(
        &self,
        routes: &Routes,
        legs: &[Whole],
        begin: (usize, i128),
        away: (i128, i128),
        arrive: Radius,
        min_side: i128,
    ) -> Result<Option<(usize, i128)>, String> {
        let inside = |point: &Fp| compare_radius(point, away, arrive).is_le();
        match self.first(routes, legs, begin, &inside, Some((away, arrive)), min_side) {
            Ok(Some(found)) => Ok(Some(found)),
            Ok(None) => Err("the way never comes within the radius of its last place".to_owned()),
            Err(Unmodelled) => Ok(None),
        }
    }
}

/// The terms of the part `[first2, last2]` (half micrometres along the leg) of a run of water `parts`, each a length in half micrometres
/// travelled at a plain speed: one term for each run at the same speed, its work (in millionths of a unit) summed before it is rounded,
/// once, halves up. `slowing` is in thousandths.
fn water_terms(
    parts: &[(i128, u64)],
    first2: i128,
    last2: i128,
    slowing: i128,
) -> Result<Vec<Term>, String> {
    let mut cursor = 0_i128;
    let mut sums: Vec<(u64, i128)> = Vec::new();
    for (part, speed) in parts {
        let next = cursor + part;
        let inside = (next.min(last2) - cursor.max(first2)).max(0);
        cursor = next;
        if inside == 0 {
            continue;
        }
        let weight = inside.checked_mul(slowing).ok_or(NUMERIC)?;
        match sums.last_mut() {
            Some(run) if run.0 == *speed => run.1 += weight,
            _ => sums.push((*speed, weight)),
        }
    }
    sums.into_iter()
        .map(|(speed, weight)| {
            // `inside` half micrometres is `inside / 2,000,000` metres, times the slowing's thousandths over 1,000, in millionths.
            let work = proportion(weight, 1, 2000).ok_or(NUMERIC)?;
            Ok(Term {
                work: BigRational::new(BigInt::from(work), BigInt::from(MILLIONTHS)),
                speed: Speed::Plain(speed),
            })
        })
        .collect()
}

impl WholeTrimmer<'_> {
    /// The distance `um` along a leg as the leg keeps it.
    fn path(
        &self,
        routes: &Routes,
        leg: &Whole,
        first: i128,
        last: i128,
    ) -> Result<Option<FrozenPath>, String> {
        let mut stops: Vec<i128> = leg
            .bends
            .iter()
            .copied()
            .filter(|bend| *bend > first && *bend < last)
            .collect();
        let mut sampled = Vec::new();
        let mut at = first + SAMPLE_UM;
        while at < last && sampled.len() < ck_economy::MOST_LEG_PATH {
            sampled.push(at);
            at += SAMPLE_UM;
        }
        if stops.len() + sampled.len() + 2 <= ck_economy::MOST_LEG_PATH {
            stops.extend(sampled);
        }
        stops.sort_unstable();
        stops.dedup();
        if stops.len() + 2 > ck_economy::MOST_LEG_PATH {
            return Err("a leg has more bends than a path holds".to_owned());
        }
        stops.insert(0, first);
        if last > first {
            stops.push(last);
        }
        let mut points = Vec::with_capacity(stops.len());
        let mut along = Vec::with_capacity(stops.len());
        for stop in &stops {
            let Ok(point) = self.point(routes, leg, *stop) else {
                return Ok(None);
            };
            let Some((x, y)) = point.rounded() else {
                return Ok(None);
            };
            points.push([
                i64::try_from(x).map_err(|_| NUMERIC.to_owned())?,
                i64::try_from(y).map_err(|_| NUMERIC.to_owned())?,
            ]);
            along.push(
                u64::try_from((stop - first + UM / 2).div_euclid(UM))
                    .map_err(|_| "a leg runs backwards".to_owned())?,
            );
        }
        Ok(Some((points, along)))
    }

    /// The part `[first, last]` (micrometres along the leg) of one itinerary leg as the economy times it: the work of each stretch and the
    /// fixed delays, each in whole millionths, rounded once, and each kept where it lies on the part kept (the exact model's rule, in whole
    /// numbers). `Ok(None)` when the leg's measure is not whole.
    #[expect(
        clippy::too_many_lines,
        reason = "Each kind of leg is given its work, speed and delays here, side by side, as in the exact model."
    )]
    fn model(
        &self,
        leg: &Whole,
        routes: &Routes,
        trip_leg: Option<&TripLeg>,
        first: i128,
        last: i128,
    ) -> Result<Option<Leg>, String> {
        let _ = trip_leg;
        let network = self
            .scenario
            .network
            .as_ref()
            .ok_or("scenario has no network")?;
        let slowing = i128::from(self.base.slowing);
        let kept = last - first;
        // `numerator / denominator x kept / length`, one division, rounded once, halves up: the part of a quantity that lies on the part
        // kept. A leg of no length keeps all.
        let part = |numerator: i128, denominator: i128| -> Result<i128, String> {
            let fits = || NUMERIC.to_owned();
            if leg.length_um == 0 {
                proportion(numerator, 1, denominator).ok_or_else(fits)
            } else {
                proportion(
                    numerator.checked_mul(kept).ok_or_else(fits)?,
                    1,
                    denominator.checked_mul(leg.length_um).ok_or_else(fits)?,
                )
                .ok_or_else(fits)
            }
        };
        let millionths =
            |value: i128| BigRational::new(BigInt::from(value), BigInt::from(MILLIONTHS));
        let mut terms: Vec<Term> = Vec::new();
        let mut fixed = 0_i128;
        // The delays of a ford or a wade are spread along their stretch; a landing's or a boarding's lie at the shore, and so does a
        // tidal stretch's wait, which a party waits at its start for the tide to open (CK-493).
        let mut delays = Delays::Along;
        let mut tide = None;
        let mode;
        match &leg.kind {
            TripKind::Land { way, backward } | TripKind::Tidal { way, backward } => {
                mode = Mode::Land;
                let way = self.ways.get(*way).ok_or("unknown way")?;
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
                    let metres = i128::from(length_m) * MILLIONTHS;
                    terms.push(Term {
                        work: millionths(part(metres * slowing, 1000)?),
                        speed,
                    });
                    // Planning counts the worst wait the tide can give; the party waits at the strand for the tide itself.
                    fixed += i128::from(way.tidal_wait_hours) * MILLIONTHS;
                    delays = Delays::AtStart;
                    let stretch = network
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
                    let Some(scaled) = measure.scaled_um(state.level) else {
                        return Ok(None);
                    };
                    // Hours at one metre an hour: `scaled` (micrometres x 10,000) over 10,000 millionths, times the slowing's thousandths
                    // over 1,000, times the part kept: one division.
                    terms.push(Term {
                        work: millionths(part(
                            scaled.checked_mul(slowing).ok_or(NUMERIC)?,
                            1000 * 10_000,
                        )?),
                        speed,
                    });
                    let mut delay = i128::from(self.rules.wade_thousandths)
                        * i128::try_from(way.wades).unwrap_or(0)
                        * 1000;
                    for width in &way.fords {
                        delay += i128::from(self.rules.ford_thousandths) * 1000;
                        delay += i128::from(*width)
                            * i128::from(self.rules.ford_per_metre_thousandths)
                            * 100;
                    }
                    fixed += part(delay, 1)?;
                }
            }
            TripKind::Transfer {
                landing, boarding, ..
            } => {
                mode = Mode::Land;
                let approach = landing
                    .and_then(|index| network.landings.get(index))
                    .map_or(0, |entry| entry.approach_m);
                if approach > 0 && (leg.length_um == 0 || kept > 0) {
                    let path = self
                        .base
                        .path
                        .map(|speeds| speeds[0])
                        .ok_or("the party cannot walk")?;
                    let metres = i128::from(approach) * MILLIONTHS;
                    terms.push(Term {
                        work: millionths(part(metres * slowing, 1000)?),
                        speed: Speed::Plain(path),
                    });
                }
                // The delay of boarding or landing lies at the shore: the end of a boarding approach, the start of a landing one. A
                // delay-only transfer is at its one point, which is on the journey whenever the leg is.
                let at = if *boarding { leg.length_um } else { 0 };
                delays = if *boarding {
                    Delays::AtEnd
                } else {
                    Delays::AtStart
                };
                if leg.length_um == 0 || (first <= at && at <= last) {
                    fixed += i128::from(self.rules.transfer_thousandths) * 1000;
                }
            }
            TripKind::Water { pieces, .. } => {
                mode = Mode::Water;
                let Geo::Water(table) = &leg.geo else {
                    return Ok(None);
                };
                // The stretches are kept in the order they are travelled, one for each run at the same speed, so the economy can say
                // where along the leg an expedition is at any hour of it. The distances are in half micrometres, so that the half a step
                // that is travelled at each of two speeds is exact whatever the step's length; each term's work is summed before it is
                // rounded, once.
                let mut parts: Vec<(i128, u64)> = Vec::new();
                for (piece, length) in pieces.iter().zip(table.lengths_um()) {
                    let step = routes.water_step(*piece).ok_or("unknown water step")?;
                    parts.extend(self.parts(step, *length)?);
                }
                terms.extend(water_terms(&parts, first * 2, last * 2, slowing)?);
            }
            TripKind::Strait { index, .. } => {
                mode = Mode::Water;
                let strait = network.straits.get(*index).ok_or("unknown strait")?;
                let metres = i128::from(strait.length_m) * MILLIONTHS;
                terms.push(Term {
                    work: millionths(part(metres * slowing, 1000)?),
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
        Ok(Some(Leg {
            mode,
            terms,
            fixed: millionths(fixed),
            delays,
            key: [kind, a, b, 0],
            along: Vec::new(),
            path: Vec::new(),
            tide,
        }))
    }

    /// The pieces of a water step of `length` micrometres, in half micrometres, with the profile speed each is travelled at (a step
    /// between a lough cell and a sea cell spends exactly half its length at each speed), in the order they are travelled.
    fn parts(&self, step: &WaterStep, length: i128) -> Result<Vec<(i128, u64)>, String> {
        let network = self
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
        Ok(match step {
            WaterStep::Reach { reach, .. } => {
                let kind = network.reaches.get(*reach).ok_or("unknown reach")?.kind;
                vec![(
                    length * 2,
                    match kind {
                        ck_map::ReachKind::River => river,
                        ck_map::ReachKind::Lough => lough,
                        ck_map::ReachKind::Tidal => sea,
                    },
                )]
            }
            WaterStep::ReachJoin { .. } => Vec::new(),
            WaterStep::CellJoin { cell, .. } => vec![(length * 2, cell_speed(*cell)?)],
            WaterStep::Open { from, to } => {
                // Half the step's length, in half micrometres, is the step's length in micrometres.
                vec![(length, cell_speed(*from)?), (length, cell_speed(*to)?)]
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use std::cmp::Ordering;

    use super::*;

    fn at(x: i128, y: i128, d: i128) -> Fp {
        Fp { x, y, d }
    }

    /// A diagonal step between a lake cell and a sea cell on rows whose sides are 1,000,000 and 1,000,001 mm is 1,414,000,707 micrometres: it
    /// is travelled half at each speed, and each half is exact, so each speed's work is `1,414,000,707 / 2` micrometres at a slowing of 1,250,
    /// 883,750,441.875 millionths, rounded once to 883,750,442 (not 883,750,441 and 883,750,443 from a half floored to a whole micrometre).
    #[test]
    fn the_halves_of_an_odd_lake_to_sea_step_are_exact_and_each_work_is_rounded_once() {
        let length = 1_414_000_707_i128;
        let terms = water_terms(&[(length, 1700), (length, 2000)], 0, 2 * length, 1250).unwrap();
        let expected =
            |millionths: i128| BigRational::new(BigInt::from(millionths), BigInt::from(MILLIONTHS));
        assert_eq!(terms.len(), 2);
        assert_eq!(terms[0].work, expected(883_750_442));
        assert_eq!(terms[1].work, expected(883_750_442));
        // Part of it kept: the second speed's half and a quarter of the first's, to the half micrometre.
        let terms = water_terms(
            &[(length, 1700), (length, 2000)],
            length / 2,
            2 * length,
            1250,
        )
        .unwrap();
        assert_eq!(terms.len(), 2);
        assert_eq!(terms[1].work, expected(883_750_442));
        // The sum that does not fit machine numbers is the exact clipper's, not an error of the route.
        assert_eq!(
            water_terms(&[(i128::MAX / 2000, 1700)], 0, i128::MAX / 2000, 1250)
                .err()
                .as_deref(),
            Some(NUMERIC)
        );
    }

    /// The skip of a leg that cannot come within the radius, where the whole-number bounds on the reach (32,767 and 32,769 map units) leave
    /// the gap of 32,768 open and the exact reach, `294912000000000000000000 / 8999999999999999999` (just over the gap), is the product of
    /// numbers that do not fit machine words (a 151-bit numerator and a 136-bit denominator): the leg is kept, as the exact clipper keeps it,
    /// and nothing overflows on the way. A reach just under the gap is skipped.
    #[test]
    fn the_skip_decision_is_exact_where_the_bounds_are_open_and_the_products_do_not_fit() {
        let side = 8_999_999_999_999_999_999_i128;
        let radius = Radius {
            n: 400 * 1000 * i128::from(CELL_UNITS),
            d: side,
        };
        let start = Fp::whole((i128::from(CELL_UNITS), 0));
        let rest_um = 8_999_999_999_999_600_i128 * 1_000_000;
        // The old calculation's products do not fit: the numerator needs more than 127 bits.
        assert!(
            rest_um
                .checked_mul(i128::from(CELL_UNITS))
                .and_then(|scaled| scaled.checked_mul(radius.d))
                .is_none()
        );
        // The bounds leave the decision open, and the decision is the exact one: the gap is under the reach by 32768 / 8999999999999999999.
        assert_eq!(
            WholeTrimmer::bounded_too_far(&start, (0, 0), radius, rest_um, side),
            None
        );
        assert!(!WholeTrimmer::too_far(
            &start,
            (0, 0),
            radius,
            rest_um,
            side
        ));
        // One micrometre less to go puts the reach under the gap: the leg is skipped.
        let exact_too_far = |rest: i128| {
            let reach = BigRational::new(
                BigInt::from(rest) * BigInt::from(CELL_UNITS),
                BigInt::from(side) * BigInt::from(UM),
            ) + BigRational::new(BigInt::from(radius.n), BigInt::from(radius.d));
            BigRational::from_integer(BigInt::from(CELL_UNITS)) > reach
        };
        for rest in [rest_um - 1_000_000_000, rest_um - 1, rest_um, rest_um + 1] {
            assert_eq!(
                WholeTrimmer::too_far(&start, (0, 0), radius, rest, side),
                exact_too_far(rest),
                "{rest}"
            );
        }
    }

    /// A point exactly on the radius is neither inside nor outside it: the comparison is exact at the boundary, whatever fraction the point
    /// is written as, and a point a hair either side of it is told apart.
    #[test]
    fn a_point_exactly_on_the_radius_compares_equal_and_a_hair_either_side_does_not() {
        let radius = Radius { n: 5, d: 1 };
        assert_eq!(
            compare_radius(&at(3, 4, 1), (0, 0), radius),
            Ordering::Equal
        );
        assert_eq!(
            compare_radius(&at(6, 8, 2), (0, 0), radius),
            Ordering::Equal
        );
        assert_eq!(
            compare_radius(&at(3_000_000, 4_000_000, 1_000_000), (0, 0), radius),
            Ordering::Equal
        );
        // One part in a million either side, over a denominator that is a billion.
        let d = 1_000_000_007;
        assert_eq!(
            compare_radius(&at(3 * d - 1, 4 * d, d), (0, 0), radius),
            Ordering::Less
        );
        assert_eq!(
            compare_radius(&at(3 * d + 1, 4 * d, d), (0, 0), radius),
            Ordering::Greater
        );
        // A radius that is a fraction, as the exact clipper holds it: 1,000,000 / 7 units, and the point a hair from it.
        let radius = Radius { n: 1_000_000, d: 7 };
        assert_eq!(
            compare_radius(&at(1_000_000, 0, 7), (0, 0), radius),
            Ordering::Equal
        );
        assert_eq!(
            compare_radius(&at(1_000_001, 0, 7), (0, 0), radius),
            Ordering::Greater
        );
        assert_eq!(
            compare_radius(&at(999_999, 0, 7), (0, 0), radius),
            Ordering::Less
        );
    }

    /// Where the whole numbers do not fit, the comparison is the exact calculation's and is the same.
    #[test]
    fn a_comparison_that_does_not_fit_the_machine_is_made_exactly() {
        let big = 1_i128 << 100;
        let radius = Radius { n: big, d: 1 };
        // Far over any machine square: the point at (big, 0) over a denominator of 1 is on the radius.
        assert_eq!(
            compare_radius(&at(big, 0, 1), (0, 0), radius),
            Ordering::Equal
        );
        assert_eq!(
            compare_radius(&at(big + 1, 0, 1), (0, 0), radius),
            Ordering::Greater
        );
        assert_eq!(
            compare_radius(&at(big - 1, 0, 1), (0, 0), radius),
            Ordering::Less
        );
        assert_eq!(wide_mul(u128::MAX, u128::MAX), (u128::MAX - 1, 1));
        assert_eq!(wide_mul(1 << 100, 1 << 100), (1 << 72, 0));
    }

    /// The filed tangent (CK-494 rule 4, a cut between millimetres), on one geometry from the whole-number scan to the way the dispatch
    /// makes: a land step of 100,000 mm over 32,768 map units (a cell and the next, in a row of sides of 100,000 mm) and a visiting circle
    /// of 4,000 map units centred one map unit along the path and 4,000 above it, which touches the path at 3.0517578125 mm (3,125 /
    /// 1,024 mm) along, between its samples. A circle centre is a cell centre in every journey between two places, so the circles are
    /// given by hand to the dispatch that takes them from the places. The whole-number scan leaves the contact (`Unmodelled`), the exact
    /// clipper's scan over the same path and circle finds that point, and the dispatch gives the exact way: cut there, arriving one map
    /// unit along the path, with its leg, key and the work of that part.
    #[test]
    #[expect(
        clippy::too_many_lines,
        reason = "One geometry built once and taken from the scans to the way in a row: the case is that sequence."
    )]
    fn the_filed_tangent_is_left_by_the_whole_number_scan_and_made_into_the_exact_way_by_the_dispatch()
     {
        use super::super::{
            Along, Circles, Clipper, JourneyBuilder, centre, distance_squared, ratio, whole,
        };
        let mut scenario = ck_map::load_scenario(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../crates/map/tests/network/scenarios/fixture"),
        )
        .unwrap();
        let network = scenario.network.as_mut().unwrap();
        network.cell_side_mm[5] = 100_000;
        let stretch = network
            .stretches
            .iter_mut()
            .find(|stretch| !stretch.tidal)
            .unwrap();
        stretch.cells = vec![[5, 5], [6, 5]];
        let stretch_id = stretch.id;
        let places: Vec<u64> = network
            .nodes
            .iter()
            .filter(|node| node.kind == ck_map::LandNodeKind::Place)
            .map(|node| node.id)
            .take(2)
            .collect();
        for (id, cell) in [(places[0], [5, 5]), (places[1], [6, 5])] {
            network
                .nodes
                .iter_mut()
                .find(|node| node.id == id)
                .unwrap()
                .cell = cell;
        }
        let rules = TravelRules::parse(
            &std::fs::read_to_string(
                std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("../../assets/game/travel.toml"),
            )
            .unwrap(),
        )
        .unwrap();
        let states = crate::game::trade_ways::starting_states(&scenario);
        let tables = StretchTables::default();
        let base = &rules.profiles["cart"];
        let planner = crate::game::travel::TravelPlanner::new(&scenario, base, &rules).unwrap();
        let routes = planner.routes_from(&scenario, &states, places[0]).unwrap();
        let index = planner
            .ways()
            .iter()
            .position(|way| way.id == stretch_id)
            .unwrap();
        let length = crate::game::travel::land_step_length(&scenario, [5, 5], [6, 5]).unwrap();
        assert_eq!(length, ratio(100_000, 1), "the step is 100,000 mm");
        let trip = vec![TripLeg {
            kind: TripKind::Land {
                way: index,
                backward: false,
            },
            length_mm: length,
            hours: ratio(0, 1),
        }];
        let trimmer = WholeTrimmer {
            scenario: &scenario,
            ways: planner.ways(),
            rules: &rules,
            base,
            states: &states,
            radius_m: 100,
            tables: &tables,
        };
        // The circles: the path starts at the centre of the cell (5, 5), far outside the first one; the last is the filed one.
        let start = centre(&scenario, [5, 5]);
        let circles = Circles {
            home: (&start.0 - whole(100_000), start.1.clone()),
            away: (&start.0 + whole(1), &start.1 + whole(4000)),
            leave: ratio(1, 1),
            arrive: ratio(4000, 1),
        };
        // The whole-number scan over that path and circle leaves the contact between the samples.
        let circle = (
            i128::try_from(circles.away.0.to_integer()).unwrap(),
            i128::try_from(circles.away.1.to_integer()).unwrap(),
        );
        let radius = Radius { n: 4000, d: 1 };
        let legs = trimmer.legs(&routes, &trip).unwrap();
        let inside = |point: &Fp| compare_radius(point, circle, radius).is_le();
        let found = trimmer.first(
            &routes,
            &legs,
            (0, 0),
            &inside,
            Some((circle, radius)),
            1000,
        );
        assert!(
            matches!(found, Err(Unmodelled)),
            "the contact between the two samples is the exact clipper's"
        );
        // The exact clipper's scan, over the same path and the same circle, finds the point of contact.
        let builder = JourneyBuilder::with_planner(
            &scenario,
            &rules,
            base,
            &planner,
            &states,
            100,
            Some(&tables),
        );
        let clipper = Clipper {
            scenario: &scenario,
            ways: planner.ways(),
            routes: &routes,
            trip: &trip,
            units_per_mm: builder.units_per_mm().unwrap(),
            tables: Some(&tables),
            water: std::cell::RefCell::default(),
        };
        let square = &circles.arrive * &circles.arrive;
        let reached = clipper
            .first(
                &Along {
                    leg: 0,
                    along: whole(0),
                },
                &|point| distance_squared(point, &circles.away) <= square,
                Some((&circles.away, &circles.arrive)),
            )
            .unwrap();
        assert_eq!(
            reached,
            Some(Along {
                leg: 0,
                along: ratio(3125, 1024)
            }),
            "the exact scan finds the point of contact, 3.0517578125 mm along"
        );
        // The dispatch: the whole numbers decline, and the way is the exact clipper's, cut at that point.
        assert!(
            trimmer
                .way_cut_in(&routes, &trip, &circles, false, None)
                .unwrap()
                .is_none(),
            "the whole numbers leave the way to the exact clipper"
        );
        let (way, cut) = builder
            .way_cut_in(&routes, &trip, &circles, false, None)
            .unwrap();
        assert_eq!(
            (cut.start.leg, &cut.start.along, cut.end.leg, &cut.end.along),
            (0, &whole(0), 0, &ratio(3125, 1024)),
            "cut at the point of contact"
        );
        assert_eq!(
            way.arrival,
            [
                i64::try_from(start.0.to_integer()).unwrap() + 1,
                i64::try_from(start.1.to_integer()).unwrap()
            ],
            "arriving one map unit along the path"
        );
        assert_eq!(way.legs.len(), 1, "its leg");
        // Its work: the part of the whole step's work, in proportion.
        let whole_step = Cut {
            start: Along {
                leg: 0,
                along: whole(0),
            },
            end: Along {
                leg: 0,
                along: ratio(100_000, 1),
            },
        };
        let (full, _) = builder
            .way_cut_in(&routes, &trip, &circles, false, Some(&whole_step))
            .unwrap();
        assert_eq!(way.legs[0].key, full.legs[0].key, "the same stretch");
        assert_eq!(way.legs[0].mode, full.legs[0].mode);
        assert_eq!(way.legs[0].terms.len(), full.legs[0].terms.len());
        assert_eq!(
            way.legs[0].terms[0].work,
            &full.legs[0].terms[0].work * ratio(3125, 1024) / ratio(100_000, 1),
            "its work, the part of the step's that 3.0517578125 mm of 100,000 mm is"
        );
    }

    /// The test for a piece of path that comes within the radius between two samples, with rounded points where they are clearly far and
    /// the exact calculation where they are not, never says "far" when the exact calculation says "within": over a grid of pieces and
    /// circles that graze, touch and miss.
    #[test]
    fn the_chord_filter_never_misses_a_contact_the_exact_calculation_finds() {
        let mut seen = (0_u32, 0_u32);
        for radius in [1_i128, 5, 17, 100, 1000] {
            for offset in -3..=3_i128 {
                for slope in [0_i128, 1, 7, -3] {
                    for denominator in [1_i128, 3, 1000] {
                        let from = at(0, 0, 1);
                        let to = at(40 * denominator + slope, slope * denominator, denominator);
                        // The centre `radius + offset` above the piece's middle.
                        let centre = (20, radius + offset);
                        let radius = Radius { n: radius, d: 1 };
                        let filter = WholeTrimmer::chord_within(&from, &to, centre, radius);
                        let exact = WholeTrimmer::chord_exact(&from, &to, centre, radius);
                        assert_eq!(
                            filter,
                            exact,
                            "r {radius_n} offset {offset} slope {slope} d {denominator}",
                            radius_n = radius.n
                        );
                        if exact {
                            seen.0 += 1;
                        } else {
                            seen.1 += 1;
                        }
                    }
                }
            }
        }
        assert!(
            seen.0 > 10 && seen.1 > 10,
            "contacts and misses both occur: {seen:?}"
        );
    }
}
