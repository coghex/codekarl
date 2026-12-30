//! Passing low-pressure systems, picture caching and wind display helpers.

use super::{
    EndKind, Ending, Endings, High, Low, Lows, WORLD, WindField, carrying, cell_of, round,
    round_wide,
};

impl WindField<'_> {
    #[expect(
        clippy::many_single_char_names,
        reason = "symbols match the reviewed equations"
    )]
    pub(super) fn low_block(&self, k: i64, r: i64, lows: &Lows) -> (i64, i64) {
        let pair = self.surface_pair(k, r);
        let f = self.low_turning(r);
        let (x, y) = self.block_centre(k, r);
        lows.entries
            .iter()
            .map(|low| {
                let (n, e) = self.displacement(low.x, low.y, x, y);
                low_wind(n, e, low.radius, low.depth, f, pair)
            })
            .fold((0, 0), |a, b| (a.0 + b.0, a.1 + b.1))
    }

    pub(super) fn low_turning(&self, r: i64) -> i64 {
        let lat = self.latitude(r);
        let row = if lat.abs() < self.rules.wind_belt_latitude
            && let Some((north, south)) = self.belt_edges()
        {
            if lat >= 0 { north } else { south }
        } else {
            r
        };
        round(i128::from(145_842 * self.trig(row).1), 1_000_000)
    }

    pub(in crate::game) fn at(
        &self,
        lows: &Lows,
        i: u32,
        j: u32,
        year: i64,
        month: usize,
        date: i64,
    ) -> Option<(i64, i64, i64)> {
        let months = std::array::from_fn(|m| self.monthly(i, j, m).unwrap_or_default());
        self.monthly(i, j, 0)?;
        self.at_with_monthly(lows, i, j, &months, year, month, date)
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "reuses precomputed monthly wind alongside coordinates and calendar date"
    )]
    pub(in crate::game) fn at_with_monthly(
        &self,
        lows: &Lows,
        i: u32,
        j: u32,
        months: &[(i64, i64, i64); 12],
        year: i64,
        month: usize,
        date: i64,
    ) -> Option<(i64, i64, i64)> {
        self.with_systems(
            day(months, year, month, date),
            lows,
            i,
            j,
            |k, r| self.low_block(k, r, lows),
            |k, r| self.high_block(k, r, &lows.highs, self.surface_pair(k, r)),
        )
    }

    /// Adds the lows' and the highs' parts to a cell's steady wind and pressure. The three parts are
    /// worked and rounded apart.
    #[expect(
        clippy::many_single_char_names,
        reason = "symbols match the reviewed weather equations"
    )]
    fn with_systems(
        &self,
        (mut u, mut v, mut p): (i64, i64, i64),
        lows: &Lows,
        i: u32,
        j: u32,
        low_block: impl Fn(i64, i64) -> (i64, i64),
        high_block: impl Fn(i64, i64) -> (i64, i64),
    ) -> Option<(i64, i64, i64)> {
        let (x, y) = (i64::from(i) * 1000 + 500, i64::from(j) * 1000 + 500);
        if !lows.entries.is_empty() {
            let (du, dv) = self.part(i, j, low_block)?;
            u += du;
            v += dv;
            p -= lows
                .entries
                .iter()
                .map(|low| self.lowering(low, x, y))
                .sum::<i64>();
        }
        if !lows.highs.is_empty() {
            let (du, dv) = self.part(i, j, high_block)?;
            u += du;
            v += dv;
            p += self.raised(&lows.highs, x, y);
        }
        Some((u, v, p))
    }

    /// Weights the systems' part of the wind at the four block centres about a cell.
    pub(super) fn part(
        &self,
        i: u32,
        j: u32,
        block: impl Fn(i64, i64) -> (i64, i64),
    ) -> Option<(i64, i64)> {
        self.interpolate(i, j, 0, |_, k, r, _| {
            let (u, v) = block(k, r);
            (u, v, 0)
        })
        .map(|(u, v, _)| (u, v))
    }

    pub(super) fn steering(
        &self,
        i: u32,
        j: u32,
        year: i64,
        month: usize,
        date: i64,
    ) -> Option<(i64, i64)> {
        let pair = (self.rules.steer_friction, self.rules.steer_factor);
        let mut months = [(0, 0, 0); 12];
        for (m, value) in months.iter_mut().enumerate() {
            *value = self.interpolate(i, j, m, |field, col, row, m| {
                let (u, v) = field.belt_block(col, row, m, pair, Self::steering_rule);
                (u, v, 0)
            })?;
        }
        let (u, v, _) = day(&months, year, month, date);
        Some((u, v))
    }

    /// One hour of the list. Every change after the meetings is worked from the list as the meetings
    /// leave it, so the order in which systems are taken does not matter.
    pub(in crate::game) fn step(
        &self,
        list: &mut Lows,
        year: i64,
        month: usize,
        date: i64,
    ) -> Endings {
        let day = (year, month, date);
        let mut ended = Endings {
            lows: self.meet_lows(&mut list.entries),
            highs: self.meet_highs(&mut list.highs),
        };
        let lived: Vec<_> = list
            .highs
            .iter()
            .map(|high| self.life(high, &list.entries, day))
            .collect();
        self.travel_lows(&mut list.entries, &list.highs, day, &mut ended.lows);
        list.highs = self.travel_highs(lived, day, &mut ended.highs);
        ended
    }

    /// The pairs of systems, each given as its number, centre and radius, that meet in an hour: nearest
    /// first, each system in one pair at most.
    pub(super) fn meetings(&self, systems: &[(u64, i64, i64, i64)]) -> Vec<(u64, u64)> {
        let mut pairs = Vec::new();
        for (i, a) in systems.iter().enumerate() {
            for b in &systems[i + 1..] {
                let d = self.distance_squared(a.1, a.2, b.1, b.2);
                let threshold = self.rules.meet_share * a.3.max(b.3);
                if i128::from(d) * 1_000_000 < i128::from(threshold).pow(2) {
                    pairs.push((d, a.0, b.0));
                }
            }
        }
        pairs.sort_unstable();
        let mut joined = std::collections::BTreeSet::new();
        pairs.retain(|(_, a, b)| {
            let free = !joined.contains(a) && !joined.contains(b);
            if free {
                joined.extend([*a, *b]);
            }
            free
        });
        pairs.into_iter().map(|(_, a, b)| (a, b)).collect()
    }

    fn meet_lows(&self, lows: &mut Vec<Low>) -> Vec<Ending> {
        let systems: Vec<_> = lows
            .iter()
            .map(|low| (low.number, low.x, low.y, low.radius))
            .collect();
        let mut ended = Vec::new();
        for (a, b) in self.meetings(&systems) {
            let find = |number| {
                lows.iter()
                    .find(|low| low.number == number)
                    .expect("pair exists")
                    .clone()
            };
            let (left, right) = (find(a), find(b));
            let bigger_left = (
                self.strength(&left),
                left.radius,
                std::cmp::Reverse(left.number),
            ) >= (
                self.strength(&right),
                right.radius,
                std::cmp::Reverse(right.number),
            );
            let (big, small) = if bigger_left {
                (left, right)
            } else {
                (right, left)
            };
            let amount_big = i128::from(big.depth) * i128::from(big.radius).pow(2);
            let amount_small = i128::from(small.depth) * i128::from(small.radius).pow(2);
            let mut merged = big.clone();
            (merged.x, merged.y) =
                joined_centre((big.x, big.y, amount_big), (small.x, small.y, amount_small));
            merged.radius = big.radius.max(small.radius);
            merged.depth =
                round(amount_big + amount_small, i128::from(merged.radius).pow(2)).min(15_000);
            merged.strongest = merged.strongest.max(self.strength(&merged));
            ended.push(Ending {
                number: small.number,
                kind: EndKind::Merged(big.number),
                cell: cell_of(merged.x, i128::from(merged.y)),
                strongest: small.strongest,
            });
            lows.retain(|low| low.number != small.number);
            *lows
                .iter_mut()
                .find(|low| low.number == big.number)
                .expect("survivor") = merged;
        }
        ended
    }

    /// The wind that carries a low: the steering wind, its own drift, and the highs' part, which turns it
    /// aside.
    pub(super) fn carrying_low(
        &self,
        low: &Low,
        highs: &[High],
        (year, month, date): (i64, usize, i64),
    ) -> (i64, i64) {
        let i = u32::try_from(low.x / 1000).expect("valid x");
        let j = u32::try_from(low.y / 1000).expect("valid y");
        let (u, v) = carrying(
            self.steering(i, j, year, month, date)
                .expect("valid centre"),
            self.point_latitude(low.y),
            self.rules.steer_drift_west,
            self.rules.steer_drift_pole,
        );
        if highs.is_empty() {
            return (u, v);
        }
        let pair = (self.rules.steer_friction, self.rules.steer_factor);
        let (du, dv) = self
            .part(i, j, |k, r| self.high_block(k, r, highs, pair))
            .expect("valid centre");
        (u + du, v + dv)
    }

    /// Where an hour of a wind in centimetres a second takes a centre. The northward place stays wide: it
    /// may lie any distance outside the rows.
    pub(super) fn travelled(&self, x: i64, y: i64, (u, v): (i64, i64)) -> (i64, i128) {
        let by = 839 * i128::from(self.cos(self.point_latitude(y).abs()));
        let world = i128::from(WORLD * 1000);
        let x = i128::from(x) + round_wide(i128::from(u) * 36_000_000_000, by);
        (
            i64::try_from(x.rem_euclid(world)).expect("inside the ring"),
            i128::from(y) - round_wide(i128::from(v) * 36_000_000_000, by),
        )
    }

    /// The span of the backdrop's rows, in thousandths of a cell.
    pub(super) fn rows_span(&self) -> std::ops::Range<i64> {
        let b = i64::from(self.backdrop.block_cells()) * 1000;
        let first = i64::from(self.backdrop.first_row());
        first * b..(first + i64::from(self.backdrop.rows())) * b
    }

    /// A northward place when it is inside the backdrop's rows.
    pub(super) fn within_rows(&self, y: i128) -> Option<i64> {
        i64::try_from(y)
            .ok()
            .filter(|y| self.rows_span().contains(y))
    }

    pub(super) fn travel_lows(
        &self,
        lows: &mut Vec<Low>,
        highs: &[High],
        day: (i64, usize, i64),
        ended: &mut Vec<Ending>,
    ) {
        lows.retain_mut(|low| {
            let (x, y) = self.travelled(low.x, low.y, self.carrying_low(low, highs, day));
            low.x = x;
            if let Some(inside) = self.within_rows(y) {
                low.y = inside;
                low.strongest = low.strongest.max(self.strength(low));
                return true;
            }
            ended.push(Ending {
                number: low.number,
                kind: EndKind::Left,
                cell: cell_of(x, y),
                strongest: low.strongest,
            });
            false
        });
    }

    pub(in crate::game) fn validate_list(&self, list: &Lows) -> Result<(), String> {
        let rows = self.rows_span();
        let mut previous = 0;
        if list.next == 0 {
            return Err("weather list: next number".into());
        }
        for low in &list.entries {
            if low.number <= previous || low.number >= list.next {
                return Err("weather list: number order".into());
            }
            if !(0..WORLD * 1000).contains(&low.x) || !rows.contains(&low.y) {
                return Err("weather list: centre".into());
            }
            if !(50_000..=3_000_000).contains(&low.radius) {
                return Err("weather list: radius".into());
            }
            if !(1..=15_000).contains(&low.depth) {
                return Err("weather list: depth".into());
            }
            if low.strongest < 0 {
                return Err("weather list: strongest wind".into());
            }
            previous = low.number;
        }
        self.validate_highs(list)
    }

    pub(in crate::game) fn place(
        &self,
        list: &mut Lows,
        i: u32,
        j: u32,
        radius: i64,
        depth: i64,
    ) -> Result<(), String> {
        let next = list
            .next
            .checked_add(1)
            .ok_or("weather list: next number exhausted")?;
        let mut low = Low {
            number: list.next,
            x: i64::from(i) * 1000 + 500,
            y: i64::from(j) * 1000 + 500,
            radius,
            depth,
            strongest: 0,
        };
        let mut candidate = list.clone();
        candidate.next = next;
        candidate.entries.push(low.clone());
        self.validate_list(&candidate)?;
        low.strongest = self.strength(&low);
        list.next = next;
        list.entries.push(low);
        Ok(())
    }

    /// Latitude at a point measured in thousandths of a cell.
    #[expect(
        clippy::many_single_char_names,
        reason = "symbols match the latitude equation"
    )]
    pub(super) fn point_latitude(&self, y: i64) -> i64 {
        let b = i64::from(self.backdrop.block_cells()) * 1000;
        let t = y - (i64::from(self.backdrop.first_row()) * b + b / 2);
        let last = i64::from(self.backdrop.rows()) - 1;
        if t <= 0 {
            return self.latitude(0);
        }
        if t >= b * last {
            return self.latitude(last);
        }
        let r = t / b;
        let o = t % b;
        round(
            i128::from(self.latitude(r)) * i128::from(b - o)
                + i128::from(self.latitude(r + 1)) * i128::from(o),
            i128::from(b),
        )
    }

    pub(super) fn displacement(&self, ax: i64, ay: i64, bx: i64, by: i64) -> (i64, i64) {
        let (la, lb) = (self.point_latitude(ay), self.point_latitude(by));
        let world = WORLD * 1000;
        let mut dx = (ax - bx).rem_euclid(world);
        if dx * 2 > world {
            dx -= world;
        }
        let c = self.cos(round(i128::from((la + lb).abs()), 2));
        let east = round(i128::from(dx) * 839 * i128::from(c), 1_000_000_000);
        let north = round(i128::from(la - lb) * 11_131_949, 1_000_000);
        (north, east)
    }

    pub(super) fn distance_squared(&self, ax: i64, ay: i64, bx: i64, by: i64) -> i64 {
        let (n, e) = self.displacement(ax, ay, bx, by);
        n * n + e * e
    }

    pub(super) fn lowering(&self, low: &Low, x: i64, y: i64) -> i64 {
        let d2 = self.distance_squared(low.x, low.y, x, y);
        shape(d2, low.radius, low.depth)
    }

    pub(in crate::game) fn strength(&self, low: &Low) -> i64 {
        let mut lat = self.point_latitude(low.y).abs();
        let belt = self.rules.wind_belt_latitude;
        let has_belt = belt > 0
            && self.latitude(0) >= belt
            && self.latitude(i64::from(self.backdrop.rows()) - 1) <= -belt;
        if has_belt {
            lat = lat.max(belt);
        }
        let sine = self.cos(900_000 - lat);
        let f = round(i128::from(145_842 * sine), 1_000_000);
        let e = self.rules.wind_sea_friction;
        let square = u64::try_from(e * e + f * f).expect("validated rates");
        let mut root = square.isqrt();
        if square - root * root > root {
            root += 1;
        }
        (1..64)
            .map(|j| {
                let r = round(i128::from(low.radius * j), 64);
                round(
                    i128::from(balance(low.depth, low.radius, r, f))
                        * i128::from(self.rules.wind_sea_factor)
                        * i128::from(f.abs()),
                    1000 * i128::from(root),
                )
            })
            .max()
            .unwrap_or(0)
    }
}

/// The centre of two joined systems, each given as its centre and its amount, the bigger first. It lies
/// between them by their amounts, the shorter way round the ring.
pub(super) fn joined_centre(big: (i64, i64, i128), small: (i64, i64, i128)) -> (i64, i64) {
    let total = big.2 + small.2;
    let world = WORLD * 1000;
    let mut dx = (small.0 - big.0).rem_euclid(world);
    if dx * 2 > world {
        dx -= world;
    }
    (
        (big.0 + round(i128::from(dx) * small.2, total)).rem_euclid(world),
        round(
            i128::from(big.1) * big.2 + i128::from(small.1) * small.2,
            total,
        ),
    )
}

pub(super) fn nearest_root(n: u128) -> i64 {
    let q = n.isqrt();
    i64::try_from(q + u128::from(n - q * q > q)).expect("root fits")
}

#[expect(
    clippy::many_single_char_names,
    reason = "symbols match the reviewed equations"
)]
pub(super) fn balance(depth: i64, radius: i64, r: i64, f: i64) -> i64 {
    let (d, radius, r) = (i128::from(depth), i128::from(radius), i128::from(r));
    let a = round(i128::from(f.abs()) * r, 20_000_000);
    let b = round(
        4 * d * r * r * (radius * radius - r * r) * 10_000_000,
        1225 * radius.pow(4),
    );
    let q = nearest_root(
        u128::try_from(i128::from(a) * i128::from(a) + i128::from(b)).expect("positive balance"),
    );
    if a + q == 0 {
        0
    } else {
        round(i128::from(b), i128::from(a + q))
    }
}

#[expect(
    clippy::many_single_char_names,
    reason = "symbols match the reviewed equations"
)]
pub(super) fn low_wind(
    n: i64,
    e: i64,
    radius: i64,
    depth: i64,
    f: i64,
    pair: (i64, i64),
) -> (i64, i64) {
    let square = n * n + e * e;
    if f == 0 || square == 0 || square >= radius * radius {
        return (0, 0);
    }
    let r = nearest_root(u128::try_from(square).expect("positive distance"));
    if r >= radius {
        return (0, 0);
    }
    let g = i128::from(balance(depth, radius, r, f));
    let (friction, factor, f) = (i128::from(pair.0), i128::from(pair.1), i128::from(f));
    let den = 1000 * (friction * friction + f * f);
    let a = round(g * factor * f * f, den);
    let inward = round(g * factor * friction * f.abs(), den);
    (
        round(
            i128::from(a) * f.signum() * i128::from(n) + i128::from(inward) * i128::from(e),
            i128::from(r),
        ),
        round(
            -i128::from(a) * f.signum() * i128::from(e) + i128::from(inward) * i128::from(n),
            i128::from(r),
        ),
    )
}

type Cache<K, V> = std::cell::RefCell<std::collections::HashMap<K, V>>;

fn cached<K: Copy + Eq + std::hash::Hash, V: Copy>(
    cache: &Cache<K, V>,
    key: K,
    work: impl FnOnce() -> V,
) -> V {
    let found = cache.borrow().get(&key).copied();
    found.unwrap_or_else(|| {
        let value = work();
        cache.borrow_mut().insert(key, value);
        value
    })
}

pub(super) fn shape(distance_squared: i64, radius: i64, depth: i64) -> i64 {
    let radius_squared = radius * radius;
    if distance_squared >= radius_squared {
        return 0;
    }
    let q = round(
        i128::from(distance_squared) * 1_000_000,
        i128::from(radius_squared),
    );
    let g = round(i128::from(1_000_000 - q).pow(2), 1_000_000);
    round(i128::from(depth) * i128::from(g), 1_000_000)
}

/// Per-picture block cache; a new instance binds the unchanged list for one image.
pub(in crate::game) struct PictureField<'a, 'b> {
    field: &'a WindField<'b>,
    lows: &'a Lows,
    steady: Cache<(i64, i64, usize), (i64, i64, i64)>,
    low: Cache<(i64, i64), (i64, i64)>,
    high: Cache<(i64, i64), (i64, i64)>,
}

impl<'a, 'b> PictureField<'a, 'b> {
    pub(in crate::game) fn new(field: &'a WindField<'b>, lows: &'a Lows) -> Self {
        Self {
            field,
            lows,
            steady: std::cell::RefCell::default(),
            low: std::cell::RefCell::default(),
            high: std::cell::RefCell::default(),
        }
    }
    pub(in crate::game) fn at(
        &self,
        i: u32,
        j: u32,
        year: i64,
        month: usize,
        date: i64,
    ) -> Option<(i64, i64, i64)> {
        let (other, ..) = month_weights(year, month, date);
        let mut months = [(0, 0, 0); 12];
        for m in [month - 1, other - 1] {
            months[m] = self.field.interpolate(i, j, m, |field, col, row, m| {
                cached(&self.steady, (col, row, m), || {
                    let (u, v) = field.block(col, row, m);
                    (u, v, i64::from(field.sample(col, row, m).pressure_pa))
                })
            })?;
        }
        let field = self.field;
        field.with_systems(
            day(&months, year, month, date),
            self.lows,
            i,
            j,
            |k, r| cached(&self.low, (k, r), || field.low_block(k, r, self.lows)),
            |k, r| {
                cached(&self.high, (k, r), || {
                    field.high_block(k, r, &self.lows.highs, field.surface_pair(k, r))
                })
            },
        )
    }
}

/// The month whose middle lies on a Gregorian day's other side, with the weights of the day's own month
/// and of that one and their sum.
pub(super) fn month_weights(year: i64, month: usize, date: i64) -> (usize, i64, i64, i64) {
    fn days(year: i64, month: usize) -> i64 {
        match month {
            2 if year % 4 == 0 && (year % 100 != 0 || year % 400 == 0) => 29,
            2 => 28,
            4 | 6 | 9 | 11 => 30,
            _ => 31,
        }
    }
    let here = days(year, month);
    let x = 2 * date - 1;
    let (other, other_year, part) = if x >= here {
        (month % 12 + 1, year + i64::from(month == 12), x - here)
    } else {
        (
            if month == 1 { 12 } else { month - 1 },
            year - i64::from(month == 1),
            here - x,
        )
    };
    let whole = here + days(other_year, other);
    (other, whole - part, part, whole)
}

/// Interpolate monthly values for a Gregorian day.
pub(in crate::game) fn day(
    months: &[(i64, i64, i64); 12],
    year: i64,
    month: usize,
    date: i64,
) -> (i64, i64, i64) {
    let (other, mine, theirs, whole) = month_weights(year, month, date);
    let a = months[month - 1];
    let b = months[other - 1];
    let mix = |x: i64, y: i64| round(i128::from(x * mine + y * theirs), i128::from(whole));
    (mix(a.0, b.0), mix(a.1, b.1), mix(a.2, b.2))
}
/// Whole knots and the compass point the wind comes from, or calm.
pub(in crate::game) fn display(u: i64, v: i64) -> (i64, &'static str) {
    let square = u128::try_from(i128::from(u) * i128::from(u) + i128::from(v) * i128::from(v))
        .expect("sum of squares");
    let q = square.isqrt();
    let speed = q + u128::from(square - q * q > q);
    let knots = round(i128::try_from(speed * 9).expect("speed fits"), 463);
    if knots == 0 {
        return (0, "");
    }
    let (au, av) = (i128::from(u).abs(), i128::from(v).abs());
    let point = if 1_000_000 * av <= 414_214 * au {
        if u > 0 { "W" } else { "E" }
    } else if 1_000_000 * au <= 414_214 * av {
        if v > 0 { "S" } else { "N" }
    } else {
        match (u > 0, v > 0) {
            (true, true) => "SW",
            (true, false) => "NW",
            (false, true) => "SE",
            (false, false) => "NE",
        }
    };
    (knots, point)
}
