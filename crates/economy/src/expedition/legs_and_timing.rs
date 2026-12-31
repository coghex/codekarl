//! Leg speeds, located delays, piece timings, and exact hour-total accumulators.

use super::{BigInt, ExactRatio, Hours, ratio, whole};

/// What moves an expedition on a leg: the land vehicles and walkers, or the boats.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// Ground: roads, paths, tidal flats and the approach to a landing.
    Land,
    /// Water: rivers, loughs, the sea and straits.
    Water,
}

/// The speed a term of a leg is travelled at, in metres an hour, before the expedition's pace is applied.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Speed {
    /// One speed (a river, lough or sea speed, or a path's).
    Plain(u64),
    /// A road's speed, which is its path's and its road's mixed by the road's condition in thousandths (CK-402 `land_speed`).
    Road {
        /// The path speed at the stretch's level.
        path: u64,
        /// The road speed at the stretch's level.
        road: u64,
        /// The road's condition, in thousandths.
        condition: u16,
    },
}

impl Speed {
    /// [`Self::at`] as a fraction of machine whole numbers, or `None` when it cannot be held.
    #[inline]
    fn at_whole(&self, pace_pm: u32) -> Option<Frac> {
        let scale = |speed: u64| {
            u128::from(speed)
                .saturating_mul(u128::from(pace_pm))
                .checked_div(1000)
                .unwrap_or(0)
                .max(1)
        };
        match self {
            Self::Plain(speed) => Some(Frac {
                n: scale(*speed),
                d: 1,
            }),
            Self::Road {
                path,
                road,
                condition,
            } => {
                let condition = (*condition).min(1000);
                if condition == 0 {
                    return Some(Frac {
                        n: scale(*path),
                        d: 1,
                    });
                }
                if condition == 1000 {
                    return Some(Frac {
                        n: scale(*road),
                        d: 1,
                    });
                }
                let c = u128::from(condition);
                let num = scale(*path)
                    .checked_mul(1000 - c)?
                    .checked_add(scale(*road).checked_mul(c)?)?;
                let rem = if let Ok(n64) = u64::try_from(num) {
                    n64 % 1000
                } else {
                    u64::try_from(num % 1000).expect("remainder fits in u64")
                };
                let g = gcd_u64(rem, 1000);
                if g == 1 {
                    Some(Frac { n: num, d: 1000 })
                } else if let Ok(n64) = u64::try_from(num) {
                    Some(Frac {
                        n: u128::from(n64 / g),
                        d: u128::from(1000 / g),
                    })
                } else {
                    Some(Frac {
                        n: num / u128::from(g),
                        d: u128::from(1000 / g),
                    })
                }
            }
        }
    }

    /// The speed at a pace (11b.3 rule 6): each profile speed times the pace over 1000, rounded down, at least 1, and a road's two
    /// speeds then mixed as CK-402 mixes them.
    pub(super) fn at(&self, pace_pm: u32) -> Hours {
        let scale = |speed: u64| {
            u128::from(speed)
                .saturating_mul(u128::from(pace_pm))
                .checked_div(1000)
                .unwrap_or(0)
                .max(1)
        };
        match self {
            Self::Plain(speed) => ratio(scale(*speed), 1),
            Self::Road {
                path,
                road,
                condition,
            } => {
                let condition = u128::from((*condition).min(1000));
                ratio(
                    scale(*path) * (1000 - condition) + scale(*road) * condition,
                    1000,
                )
            }
        }
    }
}

/// One stretch of a leg whose time depends on the speed: its work (hours times metres an hour) over the speed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Term {
    /// The work: the hours the stretch takes at a speed of one metre an hour.
    pub work: Hours,
    /// The speed it is travelled at.
    pub speed: Speed,
}

/// Where a leg's fixed delays lie along it. The network locates the delay of boarding or landing at the shore, which is an end of the
/// leg; it does not locate a ford, a wade or a tide, which are spread along their stretch in proportion to its length (the one stated
/// approximation of the clip, 11b.3 rule 10).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Delays {
    /// Spread over the leg's stretches in proportion to their work.
    Along,
    /// Before the leg's first stretch: the expedition waits at the leg's first point (a landing).
    AtStart,
    /// After the leg's last stretch: the expedition waits at the leg's last point (a boarding).
    AtEnd,
}

/// One leg of an itinerary: what moves along it, what takes time at the pace and what does not, and where it lies.
#[derive(Clone, PartialEq, Eq)]
pub struct Leg {
    /// What moves the expedition on it.
    pub mode: Mode,
    /// The stretches that depend on speed, in the order they are travelled; each one's work is its distance, in the one unit all the
    /// stretches of a leg share, so the leg's path is divided among them in proportion to their work.
    pub terms: Vec<Term>,
    /// The fixed delays of transfers, fords, wades and tides, which no pace changes (11b.3 rule 6).
    pub fixed: Hours,
    /// Where those delays lie.
    pub delays: Delays,
    /// What kind of leg it is and where it lies, for the application's reading; the economy never looks at it.
    pub key: [u64; 4],
    /// The points the leg runs through, in fixed-point map units, at equal distances along the part of the way it covers, first to last
    /// (frozen when the way was chosen, so a saved expedition's position is the same whatever the network becomes). Empty for a leg that
    /// has none, such as one the tests make up.
    pub path: Vec<[i64; 2]>,
    /// The distance of each point of the path from its first, in millimetres of the way, so the bends of the network keep the places they
    /// are at: the same length as the path, from 0, never decreasing. Empty for a path whose points are at equal distances.
    pub along: Vec<u64>,
    /// The latitude and longitude, in ten-thousandths of a degree, of the place whose tide gates the leg (CK-493): a tidal stretch is
    /// entered only in an hour the tide there leaves it open. `fixed` is then the worst wait the tide can give, which planning reads;
    /// movement waits at the start of the leg, where it stands, for an open hour instead (its delay is `AtStart`).
    pub tide: Option<[i32; 2]>,
}

/// A leg prints as the derive would print it, except that the tide gate is named only on a leg that has one: the digests of the economy's
/// state that the tests and the references record read this form, and the legs of every way that crosses no tidal stretch are as they
/// were (CK-493).
impl std::fmt::Debug for Leg {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut shown = f.debug_struct("Leg");
        shown
            .field("mode", &self.mode)
            .field("terms", &self.terms)
            .field("fixed", &self.fixed)
            .field("delays", &self.delays)
            .field("key", &self.key)
            .field("path", &self.path)
            .field("along", &self.along);
        if self.tide.is_some() {
            shown.field("tide", &self.tide);
        }
        shown.finish()
    }
}

/// The most points a leg's path holds.
pub const MOST_LEG_PATH: usize = 4096;

/// The pace at which a leg's progress is measured: a leg is a run of pieces (stretches walked, delays waited), and how much of it is
/// done is how much of that run is, each piece weighed by its hours at this pace. Progress is then the same whatever the pace is
/// afterwards: a change of pace changes how long each piece takes, never which piece or how far into it an expedition is.
const REFERENCE_PACE_PM: u32 = 1000;

/// One piece of a leg: a stretch walked at its own speed (with its share of any delay spread along the leg) or a delay waited out.
struct Piece<'a> {
    /// The distance it covers, in the one unit all the stretches of a leg share; none for a delay waited out.
    distance: Hours,
    /// What takes time at the pace: the stretch's work and speed.
    moving: Option<(&'a Hours, &'a Speed)>,
    /// What takes time whatever the pace is.
    fixed: Hours,
}

impl Piece<'_> {
    /// The hours the piece takes at a pace.
    fn hours(&self, pace_pm: u32) -> Hours {
        match self.moving {
            Some((work, speed)) => work / speed.at(pace_pm) + &self.fixed,
            None => self.fixed.clone(),
        }
    }
}

impl Leg {
    /// The leg as the run of pieces it is travelled in: a delay at the start, the stretches in order each with its share of the delays
    /// along them, a delay at the end. A leg with no distance is one delay. No piece takes no time.
    fn pieces(&self) -> Vec<Piece<'_>> {
        let total = self
            .terms
            .iter()
            .fold(whole(0), |sum, term| sum + &term.work);
        let wait = |hours: Hours| Piece {
            distance: whole(0),
            moving: None,
            fixed: hours,
        };
        let mut pieces = Vec::with_capacity(self.terms.len() + 2);
        if total == whole(0) {
            if self.fixed != whole(0) {
                pieces.push(wait(self.fixed.clone()));
            }
            return pieces;
        }
        if self.delays == Delays::AtStart && self.fixed != whole(0) {
            pieces.push(wait(self.fixed.clone()));
        }
        for term in self.terms.iter().filter(|term| term.work != whole(0)) {
            pieces.push(Piece {
                distance: term.work.clone(),
                moving: Some((&term.work, &term.speed)),
                fixed: if self.delays == Delays::Along {
                    &self.fixed * &term.work / &total
                } else {
                    whole(0)
                },
            });
        }
        if self.delays == Delays::AtEnd && self.fixed != whole(0) {
            pieces.push(wait(self.fixed.clone()));
        }
        pieces
    }

    /// Which piece the progress `done` (from 0 up to 1) is in, and how far into it: the piece's index and the share of it done.
    fn locate(pieces: &[Piece<'_>], done: &Hours) -> (usize, Hours) {
        let weights: Vec<Hours> = pieces
            .iter()
            .map(|piece| piece.hours(REFERENCE_PACE_PM))
            .collect();
        let total = weights.iter().fold(whole(0), |sum, weight| sum + weight);
        if total == whole(0) {
            return (pieces.len(), whole(0));
        }
        let mut left = done.clone().max(whole(0)).min(whole(1)) * &total;
        for (index, weight) in weights.iter().enumerate() {
            if left < *weight {
                return (index, left / weight);
            }
            left -= weight;
        }
        (pieces.len(), whole(0))
    }

    /// The progress at which a party has entered a leg that waits at its start: when the delay at the start has been waited out (1 for a
    /// leg that is only that delay), and 0 for a leg with none. A tidal stretch (CK-493) is entered by the tide, not by waiting the
    /// planned hours, so the party's progress jumps to this when the stretch is open and it stands at the start with travel left.
    pub(super) fn entry(&self) -> Hours {
        let pieces = self.pieces();
        match pieces.first() {
            Some(piece) if piece.moving.is_none() => Self::progress_at(&pieces, 1, &whole(0)),
            _ => whole(0),
        }
    }

    /// The progress (from 0 up to 1) that is `share` of the way through piece `index`.
    fn progress_at(pieces: &[Piece<'_>], index: usize, share: &Hours) -> Hours {
        let weights: Vec<Hours> = pieces
            .iter()
            .map(|piece| piece.hours(REFERENCE_PACE_PM))
            .collect();
        let total = weights.iter().fold(whole(0), |sum, weight| sum + weight);
        if total == whole(0) {
            return whole(0);
        }
        let before = weights[..index]
            .iter()
            .fold(whole(0), |sum, weight| sum + weight);
        let spent = before
            + weights
                .get(index)
                .map_or_else(|| whole(0), |weight| weight * share);
        spent / total
    }

    /// The hours still to travel of the leg at a pace when `done` of it is: the rest of the piece it is in and every piece after it,
    /// each at that pace, so a located delay's rest takes the time it was always going to.
    #[must_use]
    pub fn hours_left(&self, done: &Hours, pace_pm: u32) -> Hours {
        let pieces = self.pieces();
        let (index, share) = Self::locate(&pieces, done);
        pieces
            .iter()
            .enumerate()
            .skip(index)
            .fold(whole(0), |sum, (at, piece)| {
                let hours = piece.hours(pace_pm);
                if at == index {
                    sum + hours * (whole(1) - &share)
                } else {
                    sum + hours
                }
            })
    }

    /// The progress after `budget` hours more travel at a pace, from `done`: `budget` must be less than the hours left.
    #[must_use]
    pub fn progress_after(&self, done: &Hours, budget: &Hours, pace_pm: u32) -> Hours {
        let pieces = self.pieces();
        let (mut index, share) = Self::locate(&pieces, done);
        let mut budget = budget.clone();
        let mut share = share;
        while let Some(piece) = pieces.get(index) {
            let hours = piece.hours(pace_pm);
            let rest = &hours * (whole(1) - &share);
            if budget < rest {
                share += budget / hours;
                return Self::progress_at(&pieces, index, &share);
            }
            budget -= rest;
            index += 1;
            share = whole(0);
        }
        whole(1)
    }

    /// The point the expedition has reached when `done` of the leg is (from 0 up to 1), by linear interpolation between the points of
    /// its frozen path, in fixed-point map units; `None` for a leg with no path. It follows the movement: the stretches in order, and
    /// a delay at the shore waited out at the shore, so it depends on the progress alone and not on the pace it was made at.
    #[must_use]
    pub fn position(&self, done: &Hours) -> Option<(Hours, Hours)> {
        let last = self.path.len().checked_sub(1)?;
        if last == 0 {
            let [x, y] = self.path[0];
            return Some((ExactRatio::from(x), ExactRatio::from(y)));
        }
        let (index, rest) = self.path_segment(done)?;
        let ([ax, ay], [bx, by]) = (self.path[index], self.path[index + 1]);
        let mix = |a: i64, b: i64| {
            ExactRatio::from(a) + (ExactRatio::from(b) - ExactRatio::from(a)) * &rest
        };
        Some((mix(ax, bx), mix(ay, by)))
    }

    /// The frozen path segment and its fraction at this movement progress, including fixed delays.
    #[must_use]
    pub fn path_segment(&self, done: &Hours) -> Option<(usize, Hours)> {
        let last = self.path.len().checked_sub(1)?;
        if last == 0 {
            return None;
        }
        let pieces = self.pieces();
        let total: Hours = pieces
            .iter()
            .fold(whole(0), |sum, piece| sum + &piece.distance);
        let (index, share) = Self::locate(&pieces, done);
        let fraction = if total == whole(0) {
            whole(0)
        } else {
            let before = pieces[..index]
                .iter()
                .fold(whole(0), |sum, piece| sum + &piece.distance);
            let inside = pieces
                .get(index)
                .map_or_else(|| whole(0), |piece| &piece.distance * &share);
            (before + inside) / total
        };
        self.segment(&fraction, last)
    }

    /// The segment of the path `fraction` of the leg's distance lies in (the index of its first point) and how far along it, from 0 to 1.
    fn segment(&self, fraction: &Hours, last: usize) -> Option<(usize, Hours)> {
        if self.along.is_empty() {
            let along = fraction * BigInt::from(last);
            let index = usize::try_from(along.floor().to_integer())
                .ok()?
                .min(last - 1);
            return Some((index, along - BigInt::from(index)));
        }
        let total = *self.along.last()?;
        if total == 0 {
            return Some((0, whole(0)));
        }
        let target = fraction * BigInt::from(total);
        let index = self.along[..last]
            .partition_point(|at| ExactRatio::from(*at) <= target)
            .saturating_sub(1);
        let (from, to) = (self.along[index], self.along[index + 1]);
        let rest = if to == from {
            whole(0)
        } else {
            ((target - BigInt::from(from)) / BigInt::from(to - from)).min(whole(1))
        };
        Some((index, rest))
    }

    /// The hours the leg takes at a pace, exactly. A leg whose work and delay are whole millionths is timed in machine whole numbers
    /// ([`Self::hours_whole`], CK-494 rule 5), the value being the same: whenever a term or a sum cannot be held in them, and for a leg
    /// whose values are not whole millionths, it is worked in fractions of unlimited size ([`Self::hours_exact`]).
    #[must_use]
    pub fn hours(&self, pace_pm: u32) -> Hours {
        self.hours_whole(pace_pm)
            .unwrap_or_else(|| self.hours_exact(pace_pm))
    }

    /// The hours the leg takes at a pace, in fractions of unlimited size.
    #[must_use]
    pub fn hours_exact(&self, pace_pm: u32) -> Hours {
        self.terms.iter().fold(self.fixed.clone(), |sum, term| {
            sum + &term.work / term.speed.at(pace_pm)
        })
    }

    /// The hours the leg takes at a pace in machine whole numbers, exactly, or `None` when the leg's work and delay are not whole
    /// millionths or when any term, speed or sum cannot be held in them (values that each fit can still give a fraction that does not).
    #[must_use]
    pub fn hours_whole(&self, pace_pm: u32) -> Option<Hours> {
        self.hours_frac(pace_pm).map(|sum| ratio(sum.n, sum.d))
    }

    /// [`Self::hours_whole`] as the fraction of machine whole numbers it is worked as.
    fn hours_frac(&self, pace_pm: u32) -> Option<Frac> {
        let millionths = |value: &Hours| {
            Frac::of(value).filter(|frac| {
                u32::try_from(frac.d)
                    .is_ok_and(|d| d <= 1_000_000 && 1_000_000_u32.is_multiple_of(d))
            })
        };
        let mut sum = millionths(&self.fixed)?;
        for term in &self.terms {
            let part = millionths(&term.work)?.over(term.speed.at_whole(pace_pm)?)?;
            sum = sum.plus(part)?;
        }
        Some(sum)
    }
}

/// A running total of the hours of legs, which is the sum a plan makes over a way (CK-494 rule 5): worked in machine whole numbers, exactly,
/// while every leg and the total are held by them, and in fractions of unlimited size from the first leg or total that is not. The value is
/// the exact one in every case.
#[derive(Clone, Debug)]
pub(crate) struct HoursTotal {
    /// The total in machine whole numbers, while it is held by them.
    machine: Option<Frac>,
    /// The total in fractions of unlimited size, once it is not.
    exact: Option<Hours>,
}

impl Default for HoursTotal {
    fn default() -> Self {
        Self::new()
    }
}

impl HoursTotal {
    /// A total of no hours.
    #[must_use]
    pub(crate) const fn new() -> Self {
        Self {
            machine: Some(Frac { n: 0, d: 1 }),
            exact: None,
        }
    }

    /// Adds the hours of a leg at a pace.
    pub(crate) fn add(&mut self, leg: &Leg, pace_pm: u32) {
        self.add_hours(leg.hours_frac(pace_pm), || leg.hours(pace_pm));
    }

    /// Adds hours that are held by machine whole numbers or not (`frac` is `None`) and are `exact` as fractions of unlimited size.
    fn add_hours(&mut self, frac: Option<Frac>, exact: impl FnOnce() -> Hours) {
        if let (Some(total), Some(part)) = (self.machine, frac)
            && let Some(sum) = total.plus(part)
        {
            self.machine = Some(sum);
            return;
        }
        let held = match self.machine.take() {
            Some(total) => ratio(total.n, total.d),
            None => self.exact.take().unwrap_or_else(|| whole(0)),
        };
        self.exact = Some(held + exact());
    }

    /// The total, exactly.
    #[must_use]
    pub(crate) fn total(&self) -> Hours {
        match (&self.machine, &self.exact) {
            (Some(total), _) => ratio(total.n, total.d),
            (None, Some(total)) => total.clone(),
            (None, None) => whole(0),
        }
    }
}

/// A non-negative fraction of machine whole numbers, in lowest terms (the denominator is positive).
#[derive(Clone, Copy, Debug)]
struct Frac {
    n: u128,
    d: u128,
}

#[inline]
fn gcd_u64(mut u: u64, mut v: u64) -> u64 {
    if u == 0 {
        return v;
    }
    if v == 0 {
        return u;
    }
    let shift = (u | v).trailing_zeros();
    u >>= u.trailing_zeros();
    loop {
        v >>= v.trailing_zeros();
        if u > v {
            std::mem::swap(&mut u, &mut v);
        }
        v -= u;
        if v == 0 {
            return u << shift;
        }
    }
}

#[inline]
fn gcd_u128(mut u: u128, mut v: u128) -> u128 {
    if u == 0 {
        return v;
    }
    if v == 0 {
        return u;
    }
    let shift = (u | v).trailing_zeros();
    u >>= u.trailing_zeros();
    loop {
        v >>= v.trailing_zeros();
        if let (Ok(u64_val), Ok(v64_val)) = (u64::try_from(u), u64::try_from(v)) {
            return u128::from(gcd_u64(u64_val, v64_val)) << shift;
        }
        if u > v {
            std::mem::swap(&mut u, &mut v);
        }
        v -= u;
        if v == 0 {
            return u << shift;
        }
    }
}

#[inline]
fn div_exact_u128(value: u128, divisor: u128) -> u128 {
    if divisor == 1 {
        value
    } else if let (Ok(v64), Ok(d64)) = (u64::try_from(value), u64::try_from(divisor)) {
        u128::from(v64 / d64)
    } else {
        value / divisor
    }
}

impl Frac {
    /// The fraction a value of unlimited size is, when it fits (already in lowest terms).
    #[inline]
    fn of(value: &Hours) -> Option<Self> {
        let (n, d) = value.unsigned_parts()?;
        Some(Self { n, d })
    }

    /// The sum, or `None` when it cannot be held.
    #[inline]
    fn plus(self, other: Self) -> Option<Self> {
        if other.n == 0 {
            return Some(self);
        }
        if self.n == 0 {
            return Some(other);
        }
        if self.d == other.d {
            let n = self.n.checked_add(other.n)?;
            if self.d == 1 {
                return Some(Self { n, d: 1 });
            }
            let g = gcd_u128(n, self.d);
            return Some(if g == 1 {
                Self { n, d: self.d }
            } else {
                Self {
                    n: div_exact_u128(n, g),
                    d: div_exact_u128(self.d, g),
                }
            });
        }
        if other.d == 1 {
            let n = self.n.checked_add(other.n.checked_mul(self.d)?)?;
            return Some(Self { n, d: self.d });
        }
        if self.d == 1 {
            let n = self.n.checked_mul(other.d)?.checked_add(other.n)?;
            return Some(Self { n, d: other.d });
        }
        let g = gcd_u128(self.d, other.d);
        if g == 1 {
            let common = self.d.checked_mul(other.d)?;
            let n = self
                .n
                .checked_mul(other.d)?
                .checked_add(other.n.checked_mul(self.d)?)?;
            return Some(Self { n, d: common });
        }
        let d1 = div_exact_u128(self.d, g);
        let common = d1.checked_mul(other.d)?;
        let d2 = div_exact_u128(other.d, g);
        let n = self
            .n
            .checked_mul(d2)?
            .checked_add(other.n.checked_mul(d1)?)?;
        let rem = if let (Ok(n64), Ok(g64)) = (u64::try_from(n), u64::try_from(g)) {
            u128::from(n64 % g64)
        } else {
            n % g
        };
        let g2 = gcd_u128(rem, g);
        if g2 == 1 {
            Some(Self { n, d: common })
        } else {
            Some(Self {
                n: div_exact_u128(n, g2),
                d: div_exact_u128(common, g2),
            })
        }
    }

    /// This over a speed (which is not zero), or `None` when the result cannot be held.
    #[inline]
    fn over(self, speed: Self) -> Option<Self> {
        if speed.n == 0 {
            return None;
        }
        if self.n == 0 {
            return Some(Self { n: 0, d: 1 });
        }
        // Preserve the exact pre-reduction overflow contract for public `Leg::hours_whole`.
        let _ = self.n.checked_mul(speed.d)?;
        let _ = self.d.checked_mul(speed.n)?;
        let g1 = gcd_u128(self.n, speed.n);
        let g2 = if self.d == 1 || speed.d == 1 {
            1
        } else {
            gcd_u128(self.d, speed.d)
        };
        let n = div_exact_u128(self.n, g1) * div_exact_u128(speed.d, g2);
        let d = div_exact_u128(self.d, g2) * div_exact_u128(speed.n, g1);
        Some(Self { n, d })
    }
}

/// A plan's leg list is as long as the longest itinerary a game can hold, and no more.
pub(crate) const MOST_LEGS: usize = 4096;

#[cfg(test)]
mod frac_tests {
    use super::{Delays, Frac, Leg, Mode, Speed, Term, ratio};

    #[test]
    fn frac_arithmetic_and_road_speed_match_exact_ratio() {
        let samples = [
            (0_u128, 1_u128),
            (1, 1),
            (5, 1),
            (1, 2),
            (3, 4),
            (5, 6),
            (7, 12),
            (11, 18),
            (13, 35),
            (999_999, 1_000_000),
            (1, 1_000_000_007),
        ];
        for &(an, ad) in &samples {
            let ea = ratio(an, ad);
            let fa = Frac::of(&ea).expect("fits");
            assert_eq!(ratio(fa.n, fa.d), ea);
            for &(bn, bd) in &samples {
                let eb = ratio(bn, bd);
                let fb = Frac::of(&eb).expect("fits");
                let sum = fa.plus(fb).expect("sum fits");
                assert_eq!(ratio(sum.n, sum.d), &ea + &eb);
                assert_eq!(super::gcd_u128(sum.n, sum.d), 1);
                if bn != 0 {
                    let quot = fa.over(fb).expect("quot fits");
                    assert_eq!(ratio(quot.n, quot.d), &ea / &eb);
                    assert_eq!(super::gcd_u128(quot.n, quot.d), 1);
                } else {
                    assert!(fa.over(fb).is_none());
                }
            }
        }
        for condition in [0_u16, 1, 250, 500, 750, 999, 1000, 1200] {
            let road = Speed::Road {
                path: 2_345,
                road: 4_567,
                condition,
            };
            for pace in [250_u32, 750, 1000, 1500] {
                let whole = road.at_whole(pace).expect("road speed fits");
                assert_eq!(super::gcd_u128(whole.n, whole.d), 1);
                assert_eq!(ratio(whole.n, whole.d), road.at(pace));
            }
        }
    }

    #[test]
    fn hours_whole_preserves_pre_reduction_overflow_contract() {
        // Cross-cancellation in `Frac::over`: `u128::MAX` is divisible by 3, and the road speed
        // at pace 1000 is 3/2, so `u128::MAX * 2` overflows before reduction even though the
        // reduced quotient `(u128::MAX / 3) * 2` fits in `u128`.
        let leg = Leg {
            mode: Mode::Land,
            terms: vec![Term {
                work: ratio(u128::MAX, 1),
                speed: Speed::Road {
                    path: 1,
                    road: 2,
                    condition: 500,
                },
            }],
            fixed: ratio(0, 1),
            delays: Delays::Along,
            key: [0; 4],
            path: Vec::new(),
            along: Vec::new(),
            tide: None,
        };
        assert_eq!(leg.hours_whole(1000), None);
        assert_eq!(leg.hours(1000), leg.hours_exact(1000));

        // Common denominator overflow in `Frac::plus`: `d1 * d2` (~2.25e38) fits in `u128`
        // and `d1 + d2` is even (`g2 = g = 2` would cancel `g`), yet `common = d1 * (2 * d2)`
        // (~4.50e38) overflows `u128`, matching the original pre-reduction contract.
        let d1 = 15_000_000_000_000_000_001_u128;
        let d2 = 15_000_000_000_000_000_003_u128;
        assert!(d1.checked_mul(d2).is_some());
        assert!(d1.checked_mul(d2 * 2).is_none());
        let a = Frac { n: 1, d: d1 * 2 };
        let b = Frac { n: 1, d: d2 * 2 };
        assert!(a.plus(b).is_none());
    }
}
