//! Integer steady-pressure wind derived from the validated backdrop.
use ck_map::Backdrop;
use ck_sim::weather::WeatherRules;

use super::lows::{EndKind, Ending, Endings, High, Low, Lows};

mod highs;

const WORLD: i64 = 47_766;
/// The least cosine, in millionths, that travel may divide by.
const COSINE_LEAST: i64 = 500;
type SteeringCache = std::sync::Arc<std::sync::OnceLock<Vec<i64>>>;

fn contrast(temperature: i64, strength: i64) -> i64 {
    round(i128::from(temperature) * i128::from(strength), 10_000)
}

fn carrying(wind: (i64, i64), latitude: i64, west: i64, pole: i64) -> (i64, i64) {
    (
        wind.0 - west,
        wind.1 + if latitude >= 0 { pole } else { -pole },
    )
}

fn horizontal_mean(values: &[i64], cols: usize, rows: usize, radius: usize) -> Vec<i64> {
    let width = 2 * radius + 1;
    let mut horizontal = vec![0; values.len()];
    for r in 0..rows {
        for c in 0..cols {
            let sum: i64 = (0..width)
                .map(|d| values[r * cols + (c + cols + d - radius) % cols])
                .sum();
            horizontal[r * cols + c] = round(i128::from(sum), width as i128);
        }
    }
    horizontal
}

fn smooth(input: &[i64], cols: usize, rows: usize, radius: usize, passes: usize) -> Vec<i64> {
    let mut values = input.to_vec();
    let width = 2 * radius + 1;
    for _ in 0..passes {
        let horizontal = horizontal_mean(&values, cols, rows, radius);
        for r in 0..rows {
            for c in 0..cols {
                let sum: i64 = (0..width)
                    .map(|d| horizontal[(r + d).saturating_sub(radius).min(rows - 1) * cols + c])
                    .sum();
                values[r * cols + c] = round(i128::from(sum), width as i128);
            }
        }
    }
    values
}
fn round_wide(n: i128, d: i128) -> i128 {
    let q = (n.abs() + d / 2) / d;
    if n < 0 { -q } else { q }
}
fn round(n: i128, d: i128) -> i64 {
    i64::try_from(round_wide(n, d)).expect("validated wind fits i64")
}
/// The cell that holds a centre in thousandths of a cell.
fn cell_of(x: i64, y: i128) -> (i128, i128) {
    (i128::from(x).div_euclid(1000), y.div_euclid(1000))
}

#[expect(
    clippy::many_single_char_names,
    reason = "symbols match the reviewed equation"
)]
fn pressure_wind(
    dx: i64,
    dy: i64,
    sx: i64,
    sy: i64,
    c: i64,
    s: i64,
    pair: (i64, i64),
) -> (i64, i64) {
    let f = round(i128::from(145_842 * s), 1_000_000);
    let (e, f, dx, dy, sx, sy, c, factor) = (
        i128::from(pair.0),
        i128::from(f),
        i128::from(dx),
        i128::from(dy),
        i128::from(sx),
        i128::from(sy),
        i128::from(c),
        i128::from(pair.1),
    );
    let (u, v, span) = if sy == 0 {
        (-e * dx, f * dx, sx)
    } else {
        (
            -(e * dx * sy + f * dy * sx),
            f * dx * sy - e * dy * sx,
            sx * sy,
        )
    };
    let den = span * 839 * c * 1225 * (e * e + f * f);
    (
        round(u * factor * 100_000_000_000_000_000, den),
        round(v * factor * 100_000_000_000_000_000, den),
    )
}

pub(super) struct WindField<'a> {
    backdrop: &'a Backdrop,
    rules: &'a WeatherRules,
    count: i64,
    pub(super) steering_cache: SteeringCache,
}
impl<'a> WindField<'a> {
    pub(super) fn new(backdrop: &'a Backdrop, rules: &'a WeatherRules) -> Result<Self, String> {
        let b = i64::from(backdrop.block_cells());
        let count = (WORLD - 1 - b / 2) / b + 1;
        let field = Self {
            backdrop,
            rules,
            count,
            steering_cache: SteeringCache::default(),
        };
        if 2 * rules.steer_smooth_blocks + 1 > count {
            return Err("weather.toml: steer_smooth_blocks too wide for backdrop".into());
        }
        if 2 * rules.wind_slope_blocks >= count {
            return Err("weather.toml: wind_slope_blocks too wide for backdrop".into());
        }
        for r in 0..i64::from(backdrop.rows()) {
            if field.trig(r).0 <= 0 {
                return Err(format!(
                    "weather.toml: cosine table gives row {} a nonpositive cosine",
                    r + i64::from(backdrop.first_row())
                ));
            }
        }
        // A centre between two rows reads entries that no row reads by itself, and travel divides by them.
        for entry in field.readable_cosines() {
            let value = rules.cosine[entry];
            if value < COSINE_LEAST {
                return Err(format!(
                    "weather.toml: cosine table entry {entry} is {value}, below {COSINE_LEAST}, where the backdrop's rows lie"
                ));
            }
        }
        Ok(field)
    }
    /// The entries of the cosine table that a point between the backdrop's end rows can read.
    fn readable_cosines(&self) -> std::ops::RangeInclusive<usize> {
        let north = self.latitude(0);
        let south = self.latitude(i64::from(self.backdrop.rows()) - 1);
        let least = if north >= 0 && south <= 0 {
            0
        } else {
            north.abs().min(south.abs())
        };
        let entry = |angle: i64| usize::try_from(angle).expect("valid angle");
        entry(least / 1000)..=entry((north.abs().max(south.abs()) + 999) / 1000)
    }
    fn latitude(&self, r: i64) -> i64 {
        i64::from(
            self.backdrop
                .row_latitude_e4(
                    u32::try_from(r + i64::from(self.backdrop.first_row())).expect("validated row"),
                )
                .expect("validated row"),
        )
    }
    fn cos(&self, a: i64) -> i64 {
        let k = usize::try_from(a / 1000).expect("valid angle");
        let rem = a % 1000;
        if rem == 0 {
            return self.rules.cosine[k];
        }
        round(
            i128::from(self.rules.cosine[k] * (1000 - rem) + self.rules.cosine[k + 1] * rem),
            1000,
        )
    }
    fn trig(&self, r: i64) -> (i64, i64) {
        let lat = self.latitude(r);
        (
            self.cos(lat.abs()),
            self.cos(900_000 - lat.abs()) * lat.signum(),
        )
    }
    fn gap(&self, k: i64) -> i64 {
        let b = i64::from(self.backdrop.block_cells());
        if k + 1 == self.count {
            WORLD - (k * b + b / 2) + b / 2
        } else {
            b
        }
    }
    fn sample(&self, k: i64, r: i64, month: usize) -> ck_map::BackdropSample {
        self.backdrop
            .sample(
                u32::try_from(k).expect("valid column"),
                u32::try_from(r + i64::from(self.backdrop.first_row())).expect("validated row"),
                u32::try_from(month).expect("valid month"),
            )
            .expect("validated block")
    }
    fn steering_pressure(&self, k: i64, r: i64, month: usize) -> i64 {
        let cols = usize::try_from(self.count).expect("valid columns");
        let rows = usize::try_from(self.backdrop.rows()).expect("valid rows");
        let values = self.steering_cache.get_or_init(|| {
            let mut all = Vec::with_capacity(12 * cols * rows);
            for m in 0..12 {
                let temperatures: Vec<i64> = (0..rows)
                    .flat_map(|row| {
                        (0..cols).map(move |col| {
                            i64::from(
                                self.sample(
                                    i64::try_from(col).expect("valid column"),
                                    i64::try_from(row).expect("valid row"),
                                    m,
                                )
                                .air_temperature_tenths,
                            ) * 100
                        })
                    })
                    .collect();
                let smoothed = smooth(
                    &temperatures,
                    cols,
                    rows,
                    usize::try_from(self.rules.steer_smooth_blocks).expect("validated radius"),
                    usize::try_from(self.rules.steer_smooth_passes).expect("validated passes"),
                );
                all.extend(smoothed);
            }
            all
        });
        i64::from(self.sample(k, r, month).pressure_pa)
            + contrast(
                values[month * cols * rows
                    + usize::try_from(r).expect("valid row") * cols
                    + usize::try_from(k).expect("valid column")],
                self.rules.steer_contrast,
            )
    }

    fn steering_rule(&self, k: i64, r: i64, month: usize, pair: (i64, i64)) -> (i64, i64) {
        self.sloped(k, r, pair, i64::MAX, |k, r| {
            self.steering_pressure(k, r, month)
        })
    }

    fn rule(&self, k: i64, r: i64, month: usize, pair: (i64, i64)) -> (i64, i64) {
        self.sloped(k, r, pair, i64::MAX, |k, r| {
            i64::from(self.sample(k, r, month).pressure_pa)
        })
    }

    /// The wind that a pressure's slope between the sampled blocks about one block gives it. Each of the
    /// two differences is held within `most`.
    #[expect(
        clippy::many_single_char_names,
        reason = "symbols match the reviewed equations"
    )]
    fn sloped(
        &self,
        k: i64,
        r: i64,
        pair: (i64, i64),
        most: i64,
        pressure: impl Fn(i64, i64) -> i64,
    ) -> (i64, i64) {
        let n = self.rules.wind_slope_blocks;
        let east = (k + n).rem_euclid(self.count);
        let west = (k - n).rem_euclid(self.count);
        let sx: i64 = (0..n)
            .map(|s| self.gap((k + s) % self.count) + self.gap((k - 1 - s).rem_euclid(self.count)))
            .sum();
        let north = (r - n).max(0);
        let south = (r + n).min(i64::from(self.backdrop.rows()) - 1);
        let sy = (south - north) * i64::from(self.backdrop.block_cells());
        let dx = (pressure(east, r) - pressure(west, r)).clamp(-most, most);
        let dy = (pressure(k, north) - pressure(k, south)).clamp(-most, most);
        let (c, s) = self.trig(r);
        pressure_wind(dx, dy, sx, sy, c, s, pair)
    }

    /// The pair of friction and speed factor of a block's own surface.
    fn surface_pair(&self, k: i64, r: i64) -> (i64, i64) {
        if self.sample(k, r, 0).land {
            (self.rules.wind_land_friction, self.rules.wind_land_factor)
        } else {
            (self.rules.wind_sea_friction, self.rules.wind_sea_factor)
        }
    }

    /// A block's centre, in thousandths of a cell.
    fn block_centre(&self, k: i64, r: i64) -> (i64, i64) {
        let b = i64::from(self.backdrop.block_cells());
        (
            (k * b + b / 2) * 1000,
            ((r + i64::from(self.backdrop.first_row())) * b + b / 2) * 1000,
        )
    }

    fn block(&self, k: i64, r: i64, month: usize) -> (i64, i64) {
        self.belt_block(k, r, month, self.surface_pair(k, r), Self::rule)
    }

    /// The rows at the equatorial belt's northern and southern edges, where there is a belt.
    fn belt_edges(&self) -> Option<(i64, i64)> {
        let belt = self.rules.wind_belt_latitude;
        let rows = 0..i64::from(self.backdrop.rows());
        let north = rows
            .clone()
            .filter(|&q| self.latitude(q) >= belt)
            .next_back();
        let south = rows.into_iter().find(|&q| self.latitude(q) <= -belt);
        (belt > 0).then_some(())?;
        north.zip(south)
    }

    fn belt_block(
        &self,
        k: i64,
        r: i64,
        month: usize,
        pair: (i64, i64),
        rule: impl Fn(&Self, i64, i64, usize, (i64, i64)) -> (i64, i64),
    ) -> (i64, i64) {
        let lat = self.latitude(r);
        if lat.abs() < self.rules.wind_belt_latitude
            && let Some((n, s)) = self.belt_edges()
        {
            let a = rule(self, k, n, month, pair);
            let b = rule(self, k, s, month, pair);
            let whole = i128::from(self.latitude(n) - self.latitude(s));
            let part = i128::from(self.latitude(n) - lat);
            let mix = |a: i64, b: i64| {
                round(i128::from(a) * (whole - part) + i128::from(b) * part, whole)
            };
            return (mix(a.0, b.0), mix(a.1, b.1));
        }
        rule(self, k, r, month, pair)
    }
    pub(super) fn monthly(&self, i: u32, j: u32, month: usize) -> Option<(i64, i64, i64)> {
        self.interpolate(i, j, month, |field, col, row, month| {
            let (u, v) = field.block(col, row, month);
            (u, v, i64::from(field.sample(col, row, month).pressure_pa))
        })
    }

    #[expect(
        clippy::many_single_char_names,
        reason = "symbols match the reviewed weather equations"
    )]
    fn interpolate(
        &self,
        i: u32,
        j: u32,
        month: usize,
        block: impl Fn(&Self, i64, i64, usize) -> (i64, i64, i64),
    ) -> Option<(i64, i64, i64)> {
        let b = i64::from(self.backdrop.block_cells());
        let first = i64::from(self.backdrop.first_row());
        let rows = i64::from(self.backdrop.rows());
        let (i, j) = (i64::from(i), i64::from(j));
        if i >= WORLD || j < first * b || j >= (first + rows) * b || month >= 12 {
            return None;
        }
        let mut x = 2 * i + 1;
        let k = if x < b {
            x += 2 * WORLD;
            self.count - 1
        } else {
            ((x - b) / (2 * b)).min(self.count - 1)
        };
        let wide = 2 * self.gap(k);
        let ox = x - 2 * (k * b + b / 2);
        let y = 2 * j + 1 - 2 * first * b - b;
        let tall = 2 * b;
        let (r, oy) = if y < 0 {
            (0, 0)
        } else if y >= tall * (rows - 1) {
            (rows - 1, 0)
        } else {
            (y / tall, y % tall)
        };
        let k2 = (k + 1) % self.count;
        let r2 = (r + 1).min(rows - 1);
        let corners = [(k, r), (k2, r), (k, r2), (k2, r2)];
        let weights = [
            (wide - ox) * (tall - oy),
            ox * (tall - oy),
            (wide - ox) * oy,
            ox * oy,
        ];
        let mut sums = [0i128; 3];
        for ((col, row), w) in corners.into_iter().zip(weights) {
            let (u, v, p) = block(self, col, row, month);
            for (sum, value) in sums.iter_mut().zip([u, v, p]) {
                *sum += i128::from(w) * i128::from(value);
            }
        }
        let den = i128::from(wide * tall);
        Some((
            round(sums[0], den),
            round(sums[1], den),
            round(sums[2], den),
        ))
    }
}

impl WindField<'_> {
    #[expect(
        clippy::many_single_char_names,
        reason = "symbols match the reviewed equations"
    )]
    fn low_block(&self, k: i64, r: i64, lows: &Lows) -> (i64, i64) {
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

    fn low_turning(&self, r: i64) -> i64 {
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

    pub(super) fn at(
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
    pub(super) fn at_with_monthly(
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
    fn part(&self, i: u32, j: u32, block: impl Fn(i64, i64) -> (i64, i64)) -> Option<(i64, i64)> {
        self.interpolate(i, j, 0, |_, k, r, _| {
            let (u, v) = block(k, r);
            (u, v, 0)
        })
        .map(|(u, v, _)| (u, v))
    }

    fn steering(&self, i: u32, j: u32, year: i64, month: usize, date: i64) -> Option<(i64, i64)> {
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
    pub(super) fn step(&self, list: &mut Lows, year: i64, month: usize, date: i64) -> Endings {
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
    fn meetings(&self, systems: &[(u64, i64, i64, i64)]) -> Vec<(u64, u64)> {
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
    fn carrying_low(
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
    fn travelled(&self, x: i64, y: i64, (u, v): (i64, i64)) -> (i64, i128) {
        let by = 839 * i128::from(self.cos(self.point_latitude(y).abs()));
        let world = i128::from(WORLD * 1000);
        let x = i128::from(x) + round_wide(i128::from(u) * 36_000_000_000, by);
        (
            i64::try_from(x.rem_euclid(world)).expect("inside the ring"),
            i128::from(y) - round_wide(i128::from(v) * 36_000_000_000, by),
        )
    }

    /// The span of the backdrop's rows, in thousandths of a cell.
    fn rows_span(&self) -> std::ops::Range<i64> {
        let b = i64::from(self.backdrop.block_cells()) * 1000;
        let first = i64::from(self.backdrop.first_row());
        first * b..(first + i64::from(self.backdrop.rows())) * b
    }

    /// A northward place when it is inside the backdrop's rows.
    fn within_rows(&self, y: i128) -> Option<i64> {
        i64::try_from(y)
            .ok()
            .filter(|y| self.rows_span().contains(y))
    }

    fn travel_lows(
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

    pub(super) fn validate_list(&self, list: &Lows) -> Result<(), String> {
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

    pub(super) fn place(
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
    fn point_latitude(&self, y: i64) -> i64 {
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

    fn displacement(&self, ax: i64, ay: i64, bx: i64, by: i64) -> (i64, i64) {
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

    fn distance_squared(&self, ax: i64, ay: i64, bx: i64, by: i64) -> i64 {
        let (n, e) = self.displacement(ax, ay, bx, by);
        n * n + e * e
    }

    fn lowering(&self, low: &Low, x: i64, y: i64) -> i64 {
        let d2 = self.distance_squared(low.x, low.y, x, y);
        shape(d2, low.radius, low.depth)
    }

    pub(super) fn strength(&self, low: &Low) -> i64 {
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
fn joined_centre(big: (i64, i64, i128), small: (i64, i64, i128)) -> (i64, i64) {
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

fn nearest_root(n: u128) -> i64 {
    let q = n.isqrt();
    i64::try_from(q + u128::from(n - q * q > q)).expect("root fits")
}

#[expect(
    clippy::many_single_char_names,
    reason = "symbols match the reviewed equations"
)]
fn balance(depth: i64, radius: i64, r: i64, f: i64) -> i64 {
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
fn low_wind(n: i64, e: i64, radius: i64, depth: i64, f: i64, pair: (i64, i64)) -> (i64, i64) {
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

fn shape(distance_squared: i64, radius: i64, depth: i64) -> i64 {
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
pub(super) struct PictureField<'a, 'b> {
    field: &'a WindField<'b>,
    lows: &'a Lows,
    steady: Cache<(i64, i64, usize), (i64, i64, i64)>,
    low: Cache<(i64, i64), (i64, i64)>,
    high: Cache<(i64, i64), (i64, i64)>,
}

impl<'a, 'b> PictureField<'a, 'b> {
    pub(super) fn new(field: &'a WindField<'b>, lows: &'a Lows) -> Self {
        Self {
            field,
            lows,
            steady: std::cell::RefCell::default(),
            low: std::cell::RefCell::default(),
            high: std::cell::RefCell::default(),
        }
    }
    pub(super) fn at(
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
fn month_weights(year: i64, month: usize, date: i64) -> (usize, i64, i64, i64) {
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
pub(super) fn day(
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
pub(super) fn display(u: i64, v: i64) -> (i64, &'static str) {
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
/// What the weather's tests share.
#[cfg(test)]
pub(super) mod testing {
    use std::path::{Path, PathBuf};

    pub(in crate::game) fn shipped_root() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets")
    }

    /// Makes an asset root with the shipped backdrop and the shipped rules but for the cosine table.
    pub(in crate::game) fn root_with_cosines(root: &Path, change: impl FnOnce(&mut [i64])) {
        let shipped = shipped_root();
        let text = std::fs::read_to_string(shipped.join("game/weather.toml")).unwrap();
        let mut cosine = ck_sim::weather::WeatherRules::parse(&text).unwrap().cosine;
        change(&mut cosine);
        let start = text.find("cosine = [").unwrap();
        let end = start + text[start..].find(']').unwrap() + 1;
        let changed = format!("{}cosine = {cosine:?}{}", &text[..start], &text[end..]);
        std::fs::create_dir_all(root.join("game")).unwrap();
        std::fs::create_dir_all(root.join("map")).unwrap();
        std::fs::write(root.join("game/weather.toml"), changed).unwrap();
        let backdrop = shipped.join("map/backdrop").canonicalize().unwrap();
        std::os::unix::fs::symlink(backdrop, root.join("map/backdrop")).unwrap();
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn contrast_rounding_and_poleward_drift() {
        for (t, part) in [(-4, -1), (4, 1), (-12, -2)] {
            assert_eq!(contrast(t, 1250), part);
        }
        assert_eq!(contrast(-7400, 1225), -907);
        assert_eq!(carrying((163, 289), 0, 100, 200), (63, 489));
        assert_eq!(carrying((163, 289), 8, 100, 200), (63, 489));
        assert_eq!(carrying((163, 289), -67, 100, 200), (63, 89));
    }

    #[test]
    #[expect(
        clippy::too_many_lines,
        reason = "the backdrop table and travel examples share the loaded field"
    )]
    fn steering_reference_on_backdrop() {
        use ck_sim::Canonical;
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
        let backdrop = ck_map::load_backdrop(&root.join("map/backdrop")).unwrap();
        let rules =
            WeatherRules::parse(&std::fs::read_to_string(root.join("game/weather.toml")).unwrap())
                .unwrap();
        let field = WindField::new(&backdrop, &rules).unwrap();
        let first = i64::from(backdrop.first_row());
        for (m, col, row, pressure) in [
            (0, 356, 242, 101_912),
            (0, 357, 243, 101_958),
            (0, 333, 246, 101_985),
            (0, 300, 300, 104_346),
            (0, 0, 242, 99_983),
            (0, 745, 242, 99_978),
            (0, 356, 132, 99_316),
            (0, 356, 529, 98_965),
            (0, 420, 135, 100_141),
            (6, 356, 242, 103_309),
            (6, 333, 246, 103_463),
            (6, 356, 529, 97_423),
        ] {
            assert_eq!(
                field.steering_pressure(col, row - first, m),
                pressure,
                "month {m}, block {col},{row}"
            );
        }
        let temperatures = field.steering_cache.get().unwrap();
        let cols = usize::try_from(field.count).unwrap();
        let rows = backdrop.rows() as usize;
        for (m, col, row, air, smoothed) in [
            (0, 356, 242, 35, 6184),
            (0, 357, 243, 39, 6120),
            (0, 333, 246, 95, 9394),
            (0, 300, 300, 182, 18_160),
            (0, 0, 242, 4, 427),
            (0, 745, 242, 4, 378),
            (0, 356, 132, -160, -14_939),
            (0, 356, 529, -10, -849),
            (0, 420, 135, -84, -7400),
            (6, 356, 242, 138, 14_422),
            (6, 333, 246, 149, 14_841),
            (6, 356, 529, -167, -15_750),
        ] {
            assert_eq!(
                field.sample(col, row - first, m).air_temperature_tenths,
                air
            );
            assert_eq!(
                temperatures[m * cols * rows
                    + usize::try_from(row - first).unwrap() * cols
                    + usize::try_from(col).unwrap()],
                smoothed
            );
        }
        for (i, j, latitude, steering, carried) in [
            (21_361, 15_777, 520_003, (1066, 376), (966, 576)),
            (22_833, 15_538, 530_954, (1028, -171), (928, 29)),
            (14_196, 18_756, 360_011, (1977, 729), (1877, 929)),
            (21_361, 23_882, 8, (163, 289), (63, 489)),
            (21_361, 23_883, -67, (163, 289), (63, 89)),
            (26_536, 31_565, -499_979, (1808, -58), (1708, -258)),
        ] {
            let actual_latitude = field.point_latitude(i64::from(j) * 1000 + 500);
            let actual_steering = field.steering(i, j, 769, 1, 7).unwrap();
            assert_eq!(actual_latitude, latitude, "cell {i},{j}");
            assert_eq!(actual_steering, steering, "cell {i},{j}");
            assert_eq!(
                carrying(
                    actual_steering,
                    actual_latitude,
                    rules.steer_drift_west,
                    rules.steer_drift_pole
                ),
                carried,
                "cell {i},{j}"
            );
        }
        let mut lows = Lows::default();
        field
            .place(&mut lows, 21_361, 15_777, 500_000, 3000)
            .unwrap();
        field.step(&mut lows, 769, 1, 7);
        assert_eq!(
            (lows.entries[0].x, lows.entries[0].y),
            (21_428_825, 15_737_356)
        );
        for _ in 1..6 {
            field.step(&mut lows, 769, 1, 7);
        }
        assert_eq!(
            (lows.entries[0].x, lows.entries[0].y),
            (21_769_841, 15_530_381)
        );
        let bytes = lows.to_bytes().unwrap();
        let mut restored = Lows::from_bytes(&bytes).unwrap();
        assert_eq!(restored, lows);
        assert_eq!(lows.entries[0].to_bytes().unwrap().len(), 6 * 8);
        field.step(&mut lows, 769, 1, 7);
        field.step(&mut restored, 769, 1, 7);
        assert_eq!(restored, lows);
        let mut half = Lows::default();
        field.place(&mut half, 26_912, 8800, 400_000, 1000).unwrap();
        field.step(&mut half, 769, 1, 7);
        assert_eq!(
            (half.entries[0].x, half.entries[0].y),
            (27_053_172, 8_721_501)
        );
        let mut long = Lows::default();
        field
            .place(&mut long, 14_196, 18_756, 600_000, 2000)
            .unwrap();
        for hour in 1..=144 {
            field.step(&mut long, 769, 1, 7 + (hour - 1) / 24);
            match hour {
                48 => assert_eq!(
                    (long.entries[0].x, long.entries[0].y),
                    (19_078_282, 16_870_254)
                ),
                96 => assert_eq!(
                    (long.entries[0].x, long.entries[0].y),
                    (22_439_323, 14_971_703)
                ),
                144 => assert_eq!(
                    (long.entries[0].x, long.entries[0].y),
                    (23_643_532, 13_755_732)
                ),
                _ => (),
            }
        }
    }

    #[test]
    fn smoothing_reference_ring() {
        let input = vec![1000, 2000, 4000, 8000, 0, 0, 0, 0, -3000, 5000, -3000, 5000];
        assert_eq!(
            horizontal_mean(&input, 4, 3, 1),
            vec![3667, 2333, 4667, 4333, 0, 0, 0, 0, 2333, -333, 2333, -333]
        );
        assert_eq!(
            smooth(&input, 4, 3, 1, 1),
            vec![
                2445, 1555, 3111, 2889, 2000, 667, 2333, 1333, 1555, -222, 1555, -222
            ]
        );
        assert_eq!(
            smooth(&input, 4, 3, 1, 2),
            vec![
                1975, 2136, 2160, 2506, 1333, 1667, 1444, 1889, 691, 1198, 728, 1272
            ]
        );
        assert_eq!(smooth(&input, 4, 3, 0, 2), input);
        assert_eq!(smooth(&input, 4, 3, 1, 0), input);
    }

    use super::*;
    #[test]
    fn turning_balance_and_wind_worked_examples() {
        for (f, r, radius, depth, expected) in [
            (116_749, 288_675, 500_000, 3000, 3275),
            (116_749, 100_000, 500_000, 3000, 1441),
            (116_749, 499_000, 500_000, 3000, 66),
            (116_749, 577_350, 1_000_000, 4000, 2985),
            (49881, 288_675, 500_000, 3000, 4001),
            (-116_749, 288_675, 500_000, 3000, 3275),
            (0, 288_675, 500_000, 3000, 4665),
            (15493, 288_675, 500_000, 3000, 4447),
            (116_749, 1, 500_000, 3000, 0),
            (116_749, 28868, 50000, 15000, 10266),
        ] {
            assert_eq!(balance(depth, radius, r, f), expected);
        }
        let sea = (15000, 690);
        let land = (70000, 330);
        for (n, e, f, pair, want) in [
            (0, -100_565, 116_749, sea, (-126, 984)),
            (0, 100_565, 116_749, sea, (126, -984)),
            (-111_319, 0, 116_749, sea, (-1083, -139)),
            (111_319, 0, 116_749, sea, (1083, 139)),
            (0, -100_565, 116_749, land, (-211, 352)),
            (0, -100_565, -116_749, sea, (-126, -984)),
            (0, -100_565, 0, sea, (0, 0)),
            (0, 0, 116_749, sea, (0, 0)),
            (0, -500_000, 116_749, sea, (0, 0)),
            // The reference point 1,000 cells east, beyond the radius.
            (0, -502_824, 116_749, sea, (0, 0)),
        ] {
            assert_eq!(low_wind(n, e, 500_000, 3000, f, pair), want);
        }
        // The squared distance is inside, but its rounded root reaches the radius.
        assert_eq!(
            low_wind(148_055, -302_785, 337_045, 3000, 116_749, sea),
            (0, 0)
        );
    }

    #[test]
    fn turning_rows_and_strength_rings() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
        let backdrop = ck_map::load_backdrop(&root.join("map/backdrop")).unwrap();
        let mut rules =
            WeatherRules::parse(&std::fs::read_to_string(root.join("game/weather.toml")).unwrap())
                .unwrap();
        let field = WindField::new(&backdrop, &rules).unwrap();
        let first = i64::from(backdrop.first_row());
        for (row, expected) in [
            (242, 116_749),
            (330, 50243),
            (360, 15493),
            (361, 15493),
            (372, 15493),
            (373, -16303),
            (385, -16303),
            (386, -16303),
            (482, -105_898),
        ] {
            assert_eq!(field.low_turning(row - first), expected, "row {row}");
        }
        let f = 116_749;
        let root = nearest_root((15000_u128.pow(2)) + u128::try_from(f).unwrap().pow(2));
        let values: Vec<_> = (36..=42)
            .map(|j| {
                let r = round(500_000 * i128::from(j), 64);
                round(
                    i128::from(balance(3000, 500_000, r, f)) * 690 * i128::from(f),
                    1000 * i128::from(root),
                )
            })
            .collect();
        assert_eq!(values, [2221, 2243, 2260, 2274, 2284, 2290, 2291]);
        rules.wind_belt_latitude = 0;
        let field = WindField::new(&backdrop, &rules).unwrap();
        for row in [360, 372, 373, 386] {
            let r = row - first;
            assert_eq!(
                field.low_turning(r),
                round(i128::from(145_842 * field.trig(r).1), 1_000_000)
            );
        }
    }

    #[test]
    #[expect(
        clippy::too_many_lines,
        reason = "one reviewed fixture covers the cutoff and the resulting meeting"
    )]
    fn storm_cutoff_two_lows_and_reversal() {
        use super::super::lows::{EndKind, Low, Lows};
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
        let backdrop = ck_map::load_backdrop(&root.join("map/backdrop")).unwrap();
        let mut rules =
            WeatherRules::parse(&std::fs::read_to_string(root.join("game/weather.toml")).unwrap())
                .unwrap();
        rules.steer_contrast = 0;
        rules.steer_drift_west = 0;
        rules.steer_drift_pole = 0;
        let field = WindField::new(&backdrop, &rules).unwrap();
        let low = Low {
            number: 1,
            x: 22_272_508,
            y: 15_286_864,
            radius: 500_000,
            depth: 3000,
            strongest: 2302,
        };
        let mut list = Lows::from_entries(2, vec![low.clone()]);
        assert_eq!(
            field.at(&list, 23256, 15505, 769, 1, 7),
            Some((363, 437, 101_292))
        );
        assert_eq!(
            field.at(&list, 21173, 15050, 769, 1, 7),
            Some((416, 304, 100_470))
        );
        list.entries[0].radius = 337_045;
        assert_eq!(
            field.distance_squared(low.x, low.y, (357 * 64 + 32) * 1000, (243 * 64 + 32) * 1000),
            113_599_039_250
        );
        assert_eq!(
            field.low_block(357, 243 - i64::from(backdrop.first_row()), &list),
            (0, 0)
        );
        let mut first = Lows::default();
        field
            .place(&mut first, 22400, 15538, 500_000, 3000)
            .unwrap();
        let mut second = Lows::default();
        field
            .place(&mut second, 23600, 15538, 800_000, 2000)
            .unwrap();
        let part = |list: &Lows| {
            let (u, v, _) = field
                .interpolate(22833, 15538, 0, |f, c, r, _| {
                    let (u, v) = f.low_block(c, r, list);
                    (u, v, 0)
                })
                .unwrap();
            (u, v)
        };
        assert_eq!(part(&first), (-409, 682));
        assert_eq!(part(&second), (268, -446));
        assert_eq!(
            (
                field.strength(&first.entries[0]),
                field.strength(&second.entries[0])
            ),
            (2291, 1361)
        );
        let mut other = second.entries[0].clone();
        other.number = 2;
        first.entries.push(other);
        assert_eq!(part(&first), (-141, 236));
        let total = field.at(&first, 22833, 15538, 769, 1, 7).unwrap();
        assert_eq!((total.0, total.1), (-50, 426));
        let a = Low {
            number: 1,
            x: 22_833_499,
            y: 23_072_000,
            radius: 500_000,
            depth: 3000,
            strongest: 2322,
        };
        let b = Low {
            number: 2,
            x: 22_834_500,
            y: 23_008_000,
            radius: 500_000,
            depth: 3000,
            strongest: 2394,
        };
        let mut list = Lows::from_entries(3, vec![a, b]);
        assert_eq!(
            (
                field.strength(&list.entries[0]),
                field.strength(&list.entries[1])
            ),
            (2322, 2394)
        );
        let events = field.step(&mut list, 769, 1, 7).lows;
        assert_eq!(
            (
                events[0].number,
                &events[0].kind,
                events[0].cell,
                events[0].strongest
            ),
            (1, &EndKind::Merged(2), (22833, 23040), 2322)
        );
        let low = &list.entries[0];
        assert_eq!(
            (
                low.number,
                low.x,
                low.y,
                low.radius,
                low.depth,
                low.strongest
            ),
            (2, 22_840_173, 23_084_510, 500_000, 6000, 3393)
        );
        assert_eq!(field.steering(22833, 23040, 769, 1, 7), Some((143, -1031)));
        assert_eq!(field.at(&list, 22450, 22800, 769, 1, 7).unwrap().2, 100_204);
    }

    #[test]
    fn placed_low_has_reviewed_strength_and_shape() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
        let backdrop = ck_map::load_backdrop(&root.join("map/backdrop")).unwrap();
        let rules =
            WeatherRules::parse(&std::fs::read_to_string(root.join("game/weather.toml")).unwrap())
                .unwrap();
        let field = WindField::new(&backdrop, &rules).unwrap();
        let mut list = Lows::default();
        field
            .place(&mut list, 21361, 15777, 500_000, 3_000)
            .unwrap();
        let low = &list.entries[0];
        assert_eq!(
            (low.number, low.x, low.y, low.strongest),
            (1, 21_361_500, 15_777_500, 2302)
        );
        assert_eq!(field.lowering(low, low.x, low.y), 3000);
        assert_eq!(field.distance_squared(low.x, low.y, low.x, low.y), 0);
        assert!(field.place(&mut list, 21361, 15777, 49_999, 3000).is_err());
        assert_eq!(list.next, 2);
        let mut invalid = list.clone();
        invalid.entries.push(invalid.entries[0].clone());
        assert!(field.validate_list(&invalid).is_err());
    }

    #[test]
    fn trial_b_merges_and_travels() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
        let backdrop = ck_map::load_backdrop(&root.join("map/backdrop")).unwrap();
        let mut rules =
            WeatherRules::parse(&std::fs::read_to_string(root.join("game/weather.toml")).unwrap())
                .unwrap();
        rules.steer_contrast = 0;
        rules.steer_drift_west = 0;
        rules.steer_drift_pole = 0;
        let field = WindField::new(&backdrop, &rules).unwrap();
        let mut list = Lows::default();
        field.place(&mut list, 21361, 15777, 500_000, 3000).unwrap();
        field.place(&mut list, 21892, 15336, 800_000, 2000).unwrap();
        assert_eq!(
            field.distance_squared(
                list.entries[0].x,
                list.entries[0].y,
                list.entries[1].x,
                list.entries[1].y
            ),
            121_442_909_458
        );
        let offset = ck_sim::weather::julian_day(769, 1, 3) - ck_sim::weather::julian_day(1, 1, 1);
        let (y, m, d) = ck_sim::weather::gregorian(offset).unwrap();
        let ended = field
            .step(&mut list, y, usize::try_from(m).unwrap(), d)
            .lows;
        assert_eq!(ended[0].cell, (21696, 15499));
        let low = &list.entries[0];
        assert_eq!(
            (
                low.number,
                low.x,
                low.y,
                low.radius,
                low.depth,
                low.strongest
            ),
            (1, 21_746_472, 15_468_291, 800_000, 3172, 2302)
        );
    }

    #[test]
    fn equal_distance_order_is_stable_for_every_input_permutation() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
        let backdrop = ck_map::load_backdrop(&root.join("map/backdrop")).unwrap();
        let mut rules =
            WeatherRules::parse(&std::fs::read_to_string(root.join("game/weather.toml")).unwrap())
                .unwrap();
        rules.steer_contrast = 0;
        rules.steer_drift_west = 0;
        rules.steer_drift_pole = 0;
        let field = WindField::new(&backdrop, &rules).unwrap();
        let mut original = Lows::default();
        for i in [20002, 19902, 20102] {
            field.place(&mut original, i, 16199, 600_000, 2000).unwrap();
        }
        for order in [
            [0, 1, 2],
            [0, 2, 1],
            [1, 0, 2],
            [1, 2, 0],
            [2, 0, 1],
            [2, 1, 0],
        ] {
            let entries = order
                .into_iter()
                .map(|i| original.entries[i].clone())
                .collect();
            let mut list = Lows::from_entries(4, entries);
            assert_eq!(list, original);
            let events = field.step(&mut list, 769, 1, 7).lows;
            assert_eq!(
                (events[0].number, &events[0].kind, events[0].cell),
                (2, &EndKind::Merged(1), (19952, 16199))
            );
            let low = &list.entries[0];
            assert_eq!(
                (low.x, low.y, low.depth, low.strongest),
                (20_003_699, 16_182_679, 4000, 2648)
            );
            let other = &list.entries[1];
            assert_eq!(
                (
                    other.number,
                    other.x,
                    other.y,
                    other.radius,
                    other.depth,
                    other.strongest
                ),
                (3, 20_155_768, 16_182_211, 600_000, 2000, 1621)
            );
            let events = field.step(&mut list, 769, 1, 7).lows;
            assert_eq!(
                (events[0].number, &events[0].kind, events[0].cell),
                (3, &EndKind::Merged(1), (20054, 16182))
            );
            let low = &list.entries[0];
            assert_eq!(
                (low.x, low.y, low.depth, low.strongest),
                (20_106_478, 16_165_338, 6000, 3467)
            );
        }
    }

    #[test]
    fn merged_low_leaving_in_same_hour_keeps_joined_strength() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
        let backdrop = ck_map::load_backdrop(&root.join("map/backdrop")).unwrap();
        let mut rules =
            WeatherRules::parse(&std::fs::read_to_string(root.join("game/weather.toml")).unwrap())
                .unwrap();
        rules.steer_contrast = 0;
        rules.steer_drift_west = 0;
        rules.steer_drift_pole = 0;
        let field = WindField::new(&backdrop, &rules).unwrap();
        let mut list = Lows::default();
        for _ in 0..2 {
            field.place(&mut list, 17120, 8480, 400_000, 1000).unwrap();
        }
        let endings = field.step(&mut list, 769, 1, 7).lows;
        assert_eq!(endings.len(), 2);
        assert_eq!((endings[0].number, endings[0].strongest), (2, 1054));
        assert_eq!(
            (endings[1].number, endings[1].cell, endings[1].strongest),
            (1, (17058, 8327), 1757)
        );
        assert!(list.entries.is_empty());
        assert_eq!(list.next, 3);
    }

    #[test]
    fn three_lows_remain_ordered_across_a_save_and_reload() {
        use ck_sim::Canonical;
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
        let backdrop = ck_map::load_backdrop(&root.join("map/backdrop")).unwrap();
        let mut rules =
            WeatherRules::parse(&std::fs::read_to_string(root.join("game/weather.toml")).unwrap())
                .unwrap();
        rules.steer_contrast = 0;
        rules.steer_drift_west = 0;
        rules.steer_drift_pole = 0;
        let field = WindField::new(&backdrop, &rules).unwrap();
        let mut original = Lows::default();
        for (i, depth) in [(19902, 1500), (20202, 2500), (20462, 2000)] {
            field
                .place(&mut original, i, 16199, 600_000, depth)
                .unwrap();
        }
        for order in [
            [0, 1, 2],
            [0, 2, 1],
            [1, 0, 2],
            [1, 2, 0],
            [2, 0, 1],
            [2, 1, 0],
        ] {
            let entries = order
                .into_iter()
                .map(|i| original.entries[i].clone())
                .collect();
            let mut list = Lows::from_entries(4, entries);
            let events = field.step(&mut list, 769, 1, 7).lows;
            assert_eq!(
                (
                    events[0].number,
                    &events[0].kind,
                    events[0].cell,
                    events[0].strongest
                ),
                (3, &EndKind::Merged(2), (20318, 16199), 1621)
            );
            assert_eq!(
                (
                    list.entries[0].number,
                    list.entries[0].x,
                    list.entries[0].y,
                    list.entries[0].radius,
                    list.entries[0].depth,
                    list.entries[0].strongest
                ),
                (1, 19_953_298, 16_183_146, 600_000, 1500, 1307)
            );
            assert_eq!(
                (
                    list.entries[1].number,
                    list.entries[1].x,
                    list.entries[1].y,
                    list.entries[1].depth,
                    list.entries[1].radius,
                    list.entries[1].strongest
                ),
                (2, 20_369_922, 16_179_608, 4500, 600_000, 2868)
            );
            list = Lows::from_bytes(&list.to_bytes().unwrap()).unwrap();
            let events = field.step(&mut list, 769, 1, 7).lows;
            assert_eq!(
                (
                    events[0].number,
                    &events[0].kind,
                    events[0].cell,
                    events[0].strongest
                ),
                (1, &EndKind::Merged(2), (20265, 16180), 1307)
            );
            assert_eq!(
                (
                    list.entries[0].number,
                    list.entries[0].x,
                    list.entries[0].y,
                    list.entries[0].depth,
                    list.entries[0].radius,
                    list.entries[0].strongest
                ),
                (2, 20_318_334, 16_161_165, 6000, 600_000, 3467)
            );
            field.step(&mut list, 769, 1, 7);
            assert_eq!(
                (
                    list.entries[0].x,
                    list.entries[0].y,
                    list.entries[0].strongest
                ),
                (20_369_865, 16_140_526, 3467)
            );
        }
    }

    #[test]
    fn wrap_pressure_wind_and_merge_match_worked_example() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
        let backdrop = ck_map::load_backdrop(&root.join("map/backdrop")).unwrap();
        let mut rules =
            WeatherRules::parse(&std::fs::read_to_string(root.join("game/weather.toml")).unwrap())
                .unwrap();
        rules.steer_contrast = 0;
        rules.steer_drift_west = 0;
        rules.steer_drift_pole = 0;
        let field = WindField::new(&backdrop, &rules).unwrap();
        let mut list = Lows::default();
        field.place(&mut list, 47700, 15776, 500_000, 3000).unwrap();
        let picture = PictureField::new(&field, &list);
        for (i, pressure, u, v) in [
            (47200, 98958, 1709, -1784),
            (47600, 97756, 1814, -250),
            (47765, 97724, 1690, 545),
            (0, 97725, 1689, 550),
            (200, 98098, 1494, 1467),
            (600, 99632, 913, 2148),
        ] {
            assert_eq!(field.at(&list, i, 16076, 769, 1, 7), Some((u, v, pressure)));
            assert_eq!(picture.at(i, 16076, 769, 1, 7), Some((u, v, pressure)));
        }
        drop(picture);
        field.place(&mut list, 100, 15776, 800_000, 2000).unwrap();
        let events = field.step(&mut list, 769, 1, 7).lows;
        assert_eq!(events[0].cell, (39, 15776));
        assert_eq!(
            (
                list.entries[0].number,
                list.entries[0].x,
                list.entries[0].y,
                list.entries[0].radius,
                list.entries[0].depth,
                list.entries[0].strongest
            ),
            (1, 55_829, 15_776_221, 800_000, 3172, 2302)
        );
    }

    #[test]
    fn shape_and_strength_match_the_reviewed_tables() {
        for (distance, expected) in [
            (0_i64, 3000),
            (100_000, 2765),
            (250_000, 1688),
            (288_675, 1333),
            (400_000, 389),
            (499_999, 0),
            (500_000, 0),
        ] {
            assert_eq!(shape(distance * distance, 500_000, 3000), expected);
        }
        assert_eq!(shape(440_000_i64.pow(2), 800_000, 1), 0);
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
        let backdrop = ck_map::load_backdrop(&root.join("map/backdrop")).unwrap();
        let mut rules =
            WeatherRules::parse(&std::fs::read_to_string(root.join("game/weather.toml")).unwrap())
                .unwrap();
        let field = WindField::new(&backdrop, &rules).unwrap();
        let mut low = Low {
            number: 1,
            x: 22_816_000,
            y: 15_520_000,
            radius: 500_000,
            depth: 3000,
            strongest: 0,
        };
        for (row, radius, depth, expected) in [
            (242, 500_000, 3000, 2291),
            (242, 1_200_000, 3000, 1465),
            (242, 800_000, 2000, 1360),
            (242, 1_000_000, 4000, 2063),
            (330, 500_000, 3000, 2746),
            (373, 500_000, 3000, 2305),
            (360, 500_000, 3000, 2322),
            (482, 500_000, 3000, 2365),
            (242, 3_000_000, 1, 0),
            (360, 50_000, 15000, 5472),
            (242, 50_000, 15000, 7434),
        ] {
            low.y = (row * 64 + 32) * 1000;
            low.radius = radius;
            low.depth = depth;
            assert_eq!(field.strength(&low), expected);
        }
        rules.wind_belt_latitude = 0;
        let field = WindField::new(&backdrop, &rules).unwrap();
        low.y = (373 * 64 + 32) * 1000;
        low.radius = 500_000;
        low.depth = 3000;
        assert_eq!(field.strength(&low), 93);
    }

    #[test]
    fn low_block_winds_and_rounding_witness() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
        let backdrop = ck_map::load_backdrop(&root.join("map/backdrop")).unwrap();
        let rules =
            WeatherRules::parse(&std::fs::read_to_string(root.join("game/weather.toml")).unwrap())
                .unwrap();
        let field = WindField::new(&backdrop, &rules).unwrap();
        let low = Low {
            number: 1,
            x: 22_816_000,
            y: 15_520_000,
            radius: 500_000,
            depth: 3000,
            strongest: 0,
        };
        let list = Lows::from_entries(2, vec![low]);
        for (col, row, expected) in [
            (356, 242, (0, 0)),
            (360, 242, (-265, 443)),
            (352, 242, (159, -1237)),
            (356, 238, (-439, -259)),
            (356, 246, (446, 272)),
            (362, 236, (-1705, 1325)),
            (348, 246, (1265, -1874)),
            (370, 242, (-298, 497)),
        ] {
            assert_eq!(
                field.low_block(col, row - i64::from(backdrop.first_row()), &list),
                expected
            );
        }
        let mut trial = Lows::default();
        field
            .place(&mut trial, 21361, 15777, 500_000, 3000)
            .unwrap();
        let row = 246 - i64::from(backdrop.first_row());
        assert_eq!(field.block(333, row, 0), (470, 258));
        assert_eq!(field.low_block(333, row, &trial), (4, -93));
        let steady = field.block(333, row, 0);
        let added = field.low_block(333, row, &trial);
        assert_eq!((steady.0 + added.0, steady.1 + added.1), (474, 165));
    }

    #[test]
    fn equal_lows_choose_lower_number_and_clamp_depth() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
        let backdrop = ck_map::load_backdrop(&root.join("map/backdrop")).unwrap();
        let mut rules =
            WeatherRules::parse(&std::fs::read_to_string(root.join("game/weather.toml")).unwrap())
                .unwrap();
        rules.steer_contrast = 0;
        rules.steer_drift_west = 0;
        rules.steer_drift_pole = 0;
        let field = WindField::new(&backdrop, &rules).unwrap();
        for (depth, joined_depth, strongest) in [(2000, 4000, 2648), (9000, 15000, 6147)] {
            let mut list = Lows {
                next: 4,
                entries: vec![],
                highs: vec![],
            };
            field
                .place(&mut list, 19902, 16199, 600_000, depth)
                .unwrap();
            field
                .place(&mut list, 20002, 16199, 600_000, depth)
                .unwrap();
            let endings = field.step(&mut list, 769, 1, 7).lows;
            assert_eq!(
                (endings[0].number, &endings[0].kind, endings[0].cell),
                (5, &EndKind::Merged(4), (19952, 16199))
            );
            assert_eq!(
                (
                    list.entries[0].number,
                    list.entries[0].depth,
                    list.entries[0].strongest
                ),
                (4, joined_depth, strongest)
            );
        }
    }

    #[test]
    fn placement_validates_ranges_and_numbers_survive_a_departure() {
        use ck_sim::Canonical;
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
        let backdrop = ck_map::load_backdrop(&root.join("map/backdrop")).unwrap();
        let mut rules =
            WeatherRules::parse(&std::fs::read_to_string(root.join("game/weather.toml")).unwrap())
                .unwrap();
        rules.steer_contrast = 0;
        rules.steer_drift_west = 0;
        rules.steer_drift_pole = 0;
        let field = WindField::new(&backdrop, &rules).unwrap();
        let mut list = Lows {
            next: 7,
            entries: vec![],
            highs: vec![],
        };
        for (i, j, radius, depth) in [
            (47766, 8608, 400_000, 1000),
            (1, 8447, 400_000, 1000),
            (1, 33920, 400_000, 1000),
            (1, 8608, 49_999, 1000),
            (1, 8608, 3_000_001, 1000),
            (1, 8608, 400_000, 0),
            (1, 8608, 400_000, 15_001),
        ] {
            assert!(field.place(&mut list, i, j, radius, depth).is_err());
            assert_eq!(list.next, 7);
        }
        field.place(&mut list, 17120, 8608, 400_000, 1000).unwrap();
        field.step(&mut list, 769, 1, 7);
        field.step(&mut list, 769, 1, 7);
        assert!(list.entries.is_empty());
        assert_eq!(list.next, 8);
        let mut loaded = Lows::from_bytes(&list.to_bytes().unwrap()).unwrap();
        field
            .place(&mut loaded, 17120, 8608, 400_000, 1000)
            .unwrap();
        assert_eq!(loaded.entries[0].number, 8);
        assert_eq!(loaded.next, 9);
    }

    #[test]
    fn latitude_and_distance_tables() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
        let backdrop = ck_map::load_backdrop(&root.join("map/backdrop")).unwrap();
        let rules =
            WeatherRules::parse(&std::fs::read_to_string(root.join("game/weather.toml")).unwrap())
                .unwrap();
        let field = WindField::new(&backdrop, &rules).unwrap();
        for (y, latitude) in [
            (8_448_001, 749_780),
            (8_480_000, 749_780),
            (15_520_000, 531_793),
            (15_536_000, 531_068),
            (15_538_500, 530_954),
            (15_584_000, 528_892),
            (33_919_999, -599_766),
        ] {
            assert_eq!(field.point_latitude(y), latitude);
        }
        // Find a point at each table latitude without duplicating the distance equation.
        let at_latitude = |wanted: i64| {
            let (mut north, mut south) = (8_448_000, 33_919_999);
            while north < south {
                let mid = i64::midpoint(north, south);
                if field.point_latitude(mid) > wanted {
                    north = mid + 1;
                } else {
                    south = mid;
                }
            }
            assert_eq!(field.point_latitude(north), wanted);
            north
        };
        for (ax, ay, bx, by, square) in [
            (
                0,
                at_latitude(535_000),
                0,
                at_latitude(525_000),
                12_391_919_761,
            ),
            (1_000_000, 15_520_000, 0, 15_520_000, 252_831_974_976),
            (
                47_700_500,
                at_latitude(0),
                100_500,
                at_latitude(0),
                19_397_247_076,
            ),
            (
                23_883_000,
                at_latitude(600_000),
                0,
                at_latitude(600_000),
                100_378_737_928_561,
            ),
            (
                22_833_500,
                15_538_500,
                22_484_500,
                15_826_500,
                53_566_091_204,
            ),
        ] {
            assert_eq!(field.distance_squared(ax, ay, bx, by), square);
        }
    }

    #[test]
    fn centre_block_and_cell_worked_example_in_full() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
        let backdrop = ck_map::load_backdrop(&root.join("map/backdrop")).unwrap();
        let rules =
            WeatherRules::parse(&std::fs::read_to_string(root.join("game/weather.toml")).unwrap())
                .unwrap();
        let field = WindField::new(&backdrop, &rules).unwrap();
        let low = Low {
            number: 1,
            x: 22_816_000,
            y: 15_520_000,
            radius: 500_000,
            depth: 3000,
            strongest: 0,
        };
        let block_centre = |col: i64, row: i64| ((col * 64 + 32) * 1000, (row * 64 + 32) * 1000);
        for (col, row, expected) in [
            (362, 242, 2172),
            (358, 242, 2901),
            (360, 240, 2530),
            (360, 244, 2517),
        ] {
            let (x, y) = block_centre(col, row);
            assert_eq!(field.lowering(&low, x, y), expected);
        }
        let list = Lows::from_entries(2, vec![low]);
        let first = i64::from(backdrop.first_row());
        for (col, row, expected) in [
            (360, 242, (-265, 443)),
            (361, 242, (-194, 1507)),
            (360, 243, (-155, 509)),
            (361, 243, (108, 1547)),
        ] {
            assert_eq!(field.low_block(col, row - first, &list), expected);
        }
        let (du, dv, _) = field
            .interpolate(23080, 15538, 0, |f, c, r, _| {
                let (u, v) = f.low_block(c, r, &list);
                (u, v, 0)
            })
            .unwrap();
        assert_eq!((du, dv), (-216, 602));
        assert_eq!(
            field.at(&list, 23080, 15538, 769, 1, 7),
            Some((-77, 757, 98679))
        );
        assert_eq!(shape(0, 800_000, 1), 1);
    }

    #[test]
    fn trial_a_first_steps_and_birr_at_hour_eighteen() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
        let backdrop = ck_map::load_backdrop(&root.join("map/backdrop")).unwrap();
        let mut rules =
            WeatherRules::parse(&std::fs::read_to_string(root.join("game/weather.toml")).unwrap())
                .unwrap();
        rules.steer_contrast = 0;
        rules.steer_drift_west = 0;
        rules.steer_drift_pole = 0;
        let field = WindField::new(&backdrop, &rules).unwrap();
        let mut list = Lows::default();
        field.place(&mut list, 21361, 15777, 500_000, 3000).unwrap();
        for (u, v, x, y) in [
            (728, 309, 21_412_238, 15_755_964),
            (738, 316, 21_463_788, 15_733_891),
            (755, 328, 21_516_646, 15_710_927),
        ] {
            let low = &list.entries[0];
            assert_eq!(
                field.steering(
                    u32::try_from(low.x / 1000).unwrap(),
                    u32::try_from(low.y / 1000).unwrap(),
                    769,
                    1,
                    7
                ),
                Some((u, v))
            );
            field.step(&mut list, 769, 1, 7);
            assert_eq!((list.entries[0].x, list.entries[0].y), (x, y));
        }
        for _ in 3..18 {
            field.step(&mut list, 769, 1, 7);
        }
        let low = &list.entries[0];
        for (col, row, expected) in [
            (358, 242, 754),
            (354, 242, 1807),
            (356, 240, 1477),
            (356, 244, 989),
        ] {
            assert_eq!(
                field.lowering(low, (col * 64 + 32) * 1000, (row * 64 + 32) * 1000),
                expected
            );
        }
        // Rule 4's independent worked distances and balance at the four block centres.
        for (col, row, north, east, distance, f, speed) in [
            (356, 242, 115_761, -269_956, 293_729, 116_749, 3293),
            (357, 242, 115_761, -301_746, 323_189, 116_749, 3347),
            (356, 243, 148_055, -270_886, 308_706, 116_305, 3336),
            (357, 243, 148_055, -302_785, 337_045, 116_305, 3343),
        ] {
            let (n, e) =
                field.displacement(low.x, low.y, (col * 64 + 32) * 1000, (row * 64 + 32) * 1000);
            assert_eq!((n, e), (north, east));
            assert_eq!(
                nearest_root(u128::try_from(n * n + e * e).unwrap()),
                distance
            );
            assert_eq!(field.low_turning(row - i64::from(backdrop.first_row())), f);
            assert_eq!(balance(low.depth, low.radius, distance, f), speed);
        }
        let first = i64::from(backdrop.first_row());
        for (col, row, expected) in [
            (356, 242, (-125, 923)),
            (357, 242, (-164, 933)),
            (356, 243, (-39, 942)),
            (357, 243, (-82, 942)),
        ] {
            assert_eq!(field.low_block(col, row - first, &list), expected);
        }
        let (u, v, _) = field
            .interpolate(22833, 15538, 0, |f, c, r, _| {
                let (u, v) = f.low_block(c, r, &list);
                (u, v, 0)
            })
            .unwrap();
        assert_eq!((u, v), (-111, 930));
        assert_eq!(field.lowering(low, 22_833_500, 15_538_500), 1176);
        assert_eq!(
            field.at(&list, 22833, 15538, 769, 1, 7),
            Some((-20, 1120, 100_033))
        );
    }

    #[test]
    fn empty_list_matches_steady_values_for_all_three_places_and_table_days() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
        let backdrop = ck_map::load_backdrop(&root.join("map/backdrop")).unwrap();
        let rules =
            WeatherRules::parse(&std::fs::read_to_string(root.join("game/weather.toml")).unwrap())
                .unwrap();
        let field = WindField::new(&backdrop, &rules).unwrap();
        let empty = Lows::default();
        // The designer's independent reference gives each (u, v, pressure) triple.
        for (year, month, date, values) in [
            (
                768,
                10,
                12,
                [(37, 74, 101_273), (82, 85, 101_216), (257, 111, 101_305)],
            ),
            (
                768,
                10,
                13,
                [(36, 74, 101_263), (82, 84, 101_206), (258, 109, 101_295)],
            ),
            (
                768,
                10,
                20,
                [(41, 74, 101_235), (77, 87, 101_180), (265, 121, 101_269)],
            ),
            (
                768,
                11,
                5,
                [(67, 82, 101_245), (67, 105, 101_188), (269, 196, 101_277)],
            ),
            (
                769,
                1,
                13,
                [(84, 202, 101_182), (93, 192, 101_113), (435, 401, 101_188)],
            ),
            (
                769,
                1,
                14,
                [(83, 204, 101_178), (92, 193, 101_110), (439, 405, 101_182)],
            ),
            (
                769,
                1,
                16,
                [(81, 208, 101_169), (91, 196, 101_104), (447, 412, 101_171)],
            ),
            (
                769,
                1,
                17,
                [(81, 204, 101_178), (91, 194, 101_113), (440, 406, 101_181)],
            ),
            (
                769,
                3,
                1,
                [(70, 69, 101_402), (84, 109, 101_342), (193, 164, 101_431)],
            ),
            (
                769,
                7,
                16,
                [(92, 40, 101_546), (94, 43, 101_471), (292, 7, 101_643)],
            ),
            (
                772,
                2,
                29,
                [(71, 70, 101_403), (84, 110, 101_343), (194, 167, 101_433)],
            ),
        ] {
            for ((i, j), expected) in [(22833, 15538), (22999, 15257), (22484, 15826)]
                .into_iter()
                .zip(values)
            {
                assert_eq!(field.at(&empty, i, j, year, month, date), Some(expected));
            }
        }
    }

    #[test]
    fn shipped_blocks_edges_wrap_and_dates() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
        let backdrop = ck_map::load_backdrop(&root.join("map/backdrop")).unwrap();
        let rules =
            WeatherRules::parse(&std::fs::read_to_string(root.join("game/weather.toml")).unwrap())
                .unwrap();
        let f = WindField::new(&backdrop, &rules).unwrap();
        assert_eq!((f.count, f.gap(745)), (746, 86));
        for (row, c, s, rate) in [
            (242, 599_313, 800_514, 116_749),
            (373, 999_996, -2814, -410),
            (529, 500_354, -865_820, -126_273),
        ] {
            let r = row - i64::from(backdrop.first_row());
            let trig = f.trig(r);
            assert_eq!(trig, (c, s));
            assert_eq!(round(i128::from(145_842 * trig.1), 1_000_000), rate);
        }
        for (col, row, jan, jul) in [
            (348, 246, (443, 325), (309, 14)),
            (351, 246, (425, 437), (291, 12)),
            (357, 234, (349, 440), (209, 22)),
            (290, 339, (-592, -193), (-525, -263)),
            (559, 493, (785, -61), (708, -58)),
            (311, 373, (-414, -96), (-297, 201)),
            (207, 373, (-116, -57), (-167, -55)),
        ] {
            let r = row - i64::from(backdrop.first_row());
            assert_eq!(f.block(col, r, 0), jan);
            assert_eq!(f.block(col, r, 6), jul);
        }
        for (i, expected) in [
            (47700, (-137, -330)),
            (47744, (-140, -331)),
            (47765, (-142, -330)),
            (0, (-142, -330)),
            (31, (-145, -330)),
            (64, (-149, -330)),
        ] {
            let (u, v, _) = f.monthly(i, 23904, 0).unwrap();
            assert_eq!((u, v), expected);
        }
        assert_eq!(f.block(356, 0, 0), (-270, -295));
        assert_eq!(f.block(356, 1, 0), (-262, -306));
        assert_eq!(f.block(356, i64::from(backdrop.rows()) - 1, 0), (187, 36));
        assert_eq!(f.monthly(22816, 8448, 0), f.monthly(22816, 8479, 0));
        assert_eq!(f.monthly(22816, 33916, 0), f.monthly(22816, 33919, 0));
        assert!(f.monthly(22816, 8447, 0).is_none());
        assert!(f.monthly(22816, 33920, 0).is_none());
        let months = std::array::from_fn(|m| f.monthly(22833, 15538, m).unwrap());
        for (year, month, date, expected) in [
            (768, 10, 12, (37, 74, 101_273)),
            (768, 10, 13, (36, 74, 101_263)),
            (769, 1, 13, (84, 202, 101_182)),
            (769, 1, 14, (83, 204, 101_178)),
            (772, 2, 29, (71, 70, 101_403)),
        ] {
            assert_eq!(day(&months, year, month, date), expected);
        }
    }

    #[test]
    fn direction_and_month_boundaries() {
        for (u, v, expected) in [
            (100, 0, "W"),
            (-100, 0, "E"),
            (0, 100, "S"),
            (0, -100, "N"),
            (100, 100, "SW"),
            (100, -100, "NW"),
            (-100, 100, "SE"),
            (-100, -100, "NE"),
            (1_000_000, 414_214, "W"),
            (1_000_000, 414_215, "SW"),
            (414_214, 1_000_000, "S"),
        ] {
            assert_eq!(display(u, v).1, expected);
        }
        assert_eq!(display(257, 0).0, 5);
        assert_eq!(display(0, -26).0, 1);
        assert_eq!(display(300, 400).0, 10);
        assert_eq!(display(25, 0).0, 0);
        let mut m = [(0, 0, 0); 12];
        m[0] = (100, 100, 100);
        m[1] = (200, 200, 200);
        assert_eq!(day(&m, 769, 1, 16).0, 100);
        assert_eq!(day(&m, 769, 1, 31).0, 151);
        assert_eq!(day(&m, 769, 1, 1).0, 52);
    }

    #[test]
    fn monthly_values_at_three_places() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
        let backdrop = ck_map::load_backdrop(&root.join("map/backdrop")).unwrap();
        let rules =
            WeatherRules::parse(&std::fs::read_to_string(root.join("game/weather.toml")).unwrap())
                .unwrap();
        let f = WindField::new(&backdrop, &rules).unwrap();
        for (i, j, expected) in [
            (
                22833,
                15538,
                [
                    (81, 208),
                    (82, 86),
                    (58, 52),
                    (-12, 35),
                    (35, -2),
                    (65, 28),
                    (92, 40),
                    (100, 44),
                    (50, 91),
                    (35, 72),
                    (84, 87),
                    (116, 146),
                ],
            ),
            (
                22999,
                15257,
                [
                    (91, 196),
                    (97, 138),
                    (70, 79),
                    (1, 49),
                    (16, 10),
                    (72, 25),
                    (94, 43),
                    (99, 61),
                    (97, 103),
                    (80, 82),
                    (60, 117),
                    (110, 150),
                ],
            ),
            (
                22484,
                15826,
                [
                    (447, 412),
                    (228, 226),
                    (156, 99),
                    (121, 78),
                    (87, 21),
                    (255, 18),
                    (292, 7),
                    (286, 17),
                    (207, 170),
                    (264, 102),
                    (272, 246),
                    (320, 298),
                ],
            ),
        ] {
            for (month, want) in expected.into_iter().enumerate() {
                let (u, v, _) = f.monthly(i, j, month).unwrap();
                assert_eq!((u, v), want, "{i},{j} month {month}");
            }
        }
        let pressures = [
            101_169, 101_422, 101_381, 101_464, 101_576, 101_593, 101_546, 101_513, 101_535,
            101_233, 101_251, 101_306,
        ];
        for (month, want) in pressures.into_iter().enumerate() {
            assert_eq!(f.monthly(22833, 15538, month).unwrap().2, want);
        }
    }

    #[test]
    fn start_rejects_zero_or_negative_cosines_and_wide_slope() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
        let backdrop = ck_map::load_backdrop(&root.join("map/backdrop")).unwrap();
        let text = std::fs::read_to_string(root.join("game/weather.toml")).unwrap();
        for value in [0, -1] {
            let changed = text.replacen("600420, 599024", &format!("{value}, {value}"), 1);
            assert_ne!(changed, text);
            let rules = WeatherRules::parse(&changed).unwrap();
            let error = WindField::new(&backdrop, &rules).err().unwrap();
            assert!(error.contains("cosine") && error.contains("242"), "{error}");
        }
        let fixture =
            ck_map::load_backdrop(&root.join("../crates/map/tests/fixtures/backdrop")).unwrap();
        let mut rules = WeatherRules::parse(&text).unwrap();
        rules.wind_slope_blocks = 5;
        assert!(WindField::new(&fixture, &rules).is_ok());
        rules.steer_smooth_blocks = 6;
        assert!(
            WindField::new(&fixture, &rules)
                .err()
                .unwrap()
                .contains("steer_smooth_blocks")
        );
        rules.steer_smooth_blocks = 5;
        rules.wind_slope_blocks = 6;
        assert!(
            WindField::new(&fixture, &rules)
                .err()
                .unwrap()
                .contains("wind_slope_blocks")
        );
    }

    #[test]
    fn pressure_slope_worked_examples() {
        for (dx, dy, sx, sy, cosine, sine, pair, want) in [
            (8, 0, 256, 256, 600_000, 800_000, (15_000, 690), (-4, 29)),
            (8, 0, 256, 256, 600_000, -800_000, (15_000, 690), (-4, -29)),
            (8, 0, 256, 256, 600_000, 800_000, (70_000, 330), (-6, 11)),
            (8, 0, 256, 256, 1_000_000, 0, (15_000, 690), (-140, 0)),
            (0, 10, 256, 256, 600_000, 800_000, (15_000, 690), (-37, -5)),
            (8, 10, 256, 256, 600_000, 800_000, (15_000, 690), (-41, 25)),
            (8, 10, 256, 128, 600_000, 800_000, (15_000, 690), (-77, 20)),
            (8, 0, 278, 0, 600_000, 800_000, (15_000, 690), (-3, 27)),
            (-1, 0, 256, 256, 600_000, 800_000, (15_000, 690), (0, -4)),
            (0, 0, 256, 256, 600_000, 800_000, (15_000, 690), (0, 0)),
        ] {
            assert_eq!(pressure_wind(dx, dy, sx, sy, cosine, sine, pair), want);
        }
    }

    #[test]
    #[expect(
        clippy::too_many_lines,
        reason = "one fixture compares both belt pairs and a truncated backdrop"
    )]
    fn fixture_belt_uses_the_carried_blocks_pair_at_both_edges() {
        use std::{fs, io::BufWriter};
        fn write_image(
            path: &std::path::Path,
            width: u32,
            height: u32,
            depth: png::BitDepth,
            data: &[u8],
        ) {
            let file = BufWriter::new(fs::File::create(path).unwrap());
            let mut encoder = png::Encoder::new(file, width, height);
            encoder.set_color(png::ColorType::Grayscale);
            encoder.set_depth(depth);
            encoder
                .write_header()
                .unwrap()
                .write_image_data(data)
                .unwrap();
        }
        let dir = crate::testing::Dir::new();
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
        let fixture = root.join("../crates/map/tests/fixtures/backdrop");
        fs::copy(fixture.join("backdrop.toml"), dir.0.join("backdrop.toml")).unwrap();
        let mut land = vec![0u8; 84];
        // Row 5 is the belt. Column 5 is land between sea edges; column 6 is sea between land edges.
        land[3 * 12 + 5] = 255;
        land[2 * 12 + 6] = 255;
        land[4 * 12 + 6] = 255;
        write_image(&dir.0.join("land.png"), 12, 7, png::BitDepth::Eight, &land);
        let words = |f: &dyn Fn(usize, usize) -> u16| {
            (0..12)
                .flat_map(|_| (0..7).flat_map(|r| (0..12).flat_map(move |c| f(r, c).to_be_bytes())))
                .collect::<Vec<_>>()
        };
        let pressure = words(&|r, c| 41000 + u16::try_from(80 * r + 150 * c).unwrap());
        let air = words(&|_, _| 1035);
        let sea = words(&|r, c| if land[r * 12 + c] == 255 { 0 } else { 1000 });
        for (name, data) in [
            ("pressure.png", pressure),
            ("air_temperature.png", air),
            ("sea_temperature.png", sea),
        ] {
            write_image(&dir.0.join(name), 12, 84, png::BitDepth::Sixteen, &data);
        }
        let backdrop = ck_map::load_backdrop(&dir.0).unwrap();
        let mut rules =
            WeatherRules::parse(&fs::read_to_string(root.join("game/weather.toml")).unwrap())
                .unwrap();
        rules.wind_belt_latitude = 150_000;
        let field = WindField::new(&backdrop, &rules).unwrap();
        for (col, pair) in [(5, (70_000, 330)), (6, (15_000, 690))] {
            let (north, south) = (field.rule(col, 2, 0, pair), field.rule(col, 4, 0, pair));
            let whole = field.latitude(2) - field.latitude(4);
            let part = field.latitude(2) - field.latitude(3);
            let interpolate = |a: i64, b: i64| {
                round(i128::from(a * (whole - part) + b * part), i128::from(whole))
            };
            let actual = field.block(col, 3, 0);
            assert_eq!(
                actual,
                (interpolate(north.0, south.0), interpolate(north.1, south.1))
            );
            let other = if col == 5 {
                (15_000, 690)
            } else {
                (70_000, 330)
            };
            let (a, b) = (field.rule(col, 2, 0, other), field.rule(col, 4, 0, other));
            assert_ne!(actual, (interpolate(a.0, b.0), interpolate(a.1, b.1)));
        }
        rules.wind_belt_latitude = 0;
        let field = WindField::new(&backdrop, &rules).unwrap();
        assert_eq!(field.block(5, 3, 0), field.rule(5, 3, 0, (70_000, 330)));
        // Truncating the backdrop removes the southern belt edge; rule 7 then applies directly.
        let manifest = fs::read_to_string(dir.0.join("backdrop.toml"))
            .unwrap()
            .replace("rows = 7", "rows = 5")
            .replace(
                "[711279, 582007, 379549, 101559, -202277, -457261, -632957]",
                "[711279, 582007, 379549, 101559, -202277]",
            );
        fs::write(dir.0.join("backdrop.toml"), manifest).unwrap();
        write_image(
            &dir.0.join("land.png"),
            12,
            5,
            png::BitDepth::Eight,
            &[0; 60],
        );
        let words5 = |value: u16| {
            (0..12 * 5 * 12)
                .flat_map(|_| value.to_be_bytes())
                .collect::<Vec<_>>()
        };
        let pressure5 = (0..12)
            .flat_map(|_| {
                (0..5).flat_map(|r| {
                    (0..12).flat_map(move |c| {
                        (41000u16 + u16::try_from(80 * r + 150 * c).unwrap()).to_be_bytes()
                    })
                })
            })
            .collect::<Vec<_>>();
        write_image(
            &dir.0.join("pressure.png"),
            12,
            60,
            png::BitDepth::Sixteen,
            &pressure5,
        );
        for (name, value) in [("air_temperature.png", 1035), ("sea_temperature.png", 1000)] {
            write_image(
                &dir.0.join(name),
                12,
                60,
                png::BitDepth::Sixteen,
                &words5(value),
            );
        }
        let short = ck_map::load_backdrop(&dir.0).unwrap();
        rules.wind_belt_latitude = 300_000;
        let field = WindField::new(&short, &rules).unwrap();
        assert_eq!(field.block(5, 3, 0), field.rule(5, 3, 0, (15_000, 690)));
        // The truncated backdrop has no southern edge; neither belt row borrows the northern edge's rate.
        let northern_edge = field.low_turning(2);
        for (row, expected) in [(3, 25716), (4, -50425)] {
            let own_rate = round(i128::from(145_842 * field.trig(row).1), 1_000_000);
            assert_eq!(field.low_turning(row), own_rate);
            assert_eq!(field.low_turning(row), expected);
            assert_ne!(field.low_turning(row), northern_edge);
        }
        let low = Low {
            number: 1,
            x: 10_000_000,
            y: 23_897_112,
            radius: 500_000,
            depth: 3000,
            strongest: 0,
        };
        assert_eq!(field.point_latitude(low.y), 0);
        assert_eq!(field.strength(&low), 0);
    }

    #[test]
    fn shipped_birr_months_and_display() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
        let backdrop = ck_map::load_backdrop(&root.join("map/backdrop")).unwrap();
        let rules =
            WeatherRules::parse(&std::fs::read_to_string(root.join("game/weather.toml")).unwrap())
                .unwrap();
        let field = WindField::new(&backdrop, &rules).unwrap();
        assert_eq!(
            field.block(356, 242 - i64::from(backdrop.first_row()), 0),
            (78, 211)
        );
        assert_eq!(field.monthly(22833, 15538, 0), Some((81, 208, 101_169)));
        assert_eq!(field.monthly(22833, 15538, 6), Some((92, 40, 101_546)));
        assert_eq!(display(257, 257), (7, "SW"));
        assert_eq!(display(25, 0), (0, ""));
    }

    #[test]
    fn at_with_monthly_matches_at_with_empty_low_and_high_systems() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
        let backdrop = ck_map::load_backdrop(&root.join("map/backdrop")).unwrap();
        let rules =
            WeatherRules::parse(&std::fs::read_to_string(root.join("game/weather.toml")).unwrap())
                .unwrap();
        let field = WindField::new(&backdrop, &rules).unwrap();
        let (i, j) = (22833_u32, 15538_u32);
        let months: [(i64, i64, i64); 12] =
            std::array::from_fn(|m| field.monthly(i, j, m).unwrap());
        let empty = Lows::default();
        assert_eq!(
            field.at_with_monthly(&empty, i, j, &months, 768, 10, 15),
            field.at(&empty, i, j, 768, 10, 15)
        );
        let with_low = Lows {
            next: 2,
            entries: vec![Low {
                number: 1,
                x: i64::from(i) * 1000 + 400_000,
                y: i64::from(j) * 1000 + 300_000,
                radius: 1_500_000,
                depth: 2500,
                strongest: 2500,
            }],
            highs: Vec::new(),
        };
        assert_eq!(
            field.at_with_monthly(&with_low, i, j, &months, 768, 10, 15),
            field.at(&with_low, i, j, 768, 10, 15)
        );
        let with_high = Lows {
            next: 2,
            entries: Vec::new(),
            highs: vec![High {
                number: 1,
                x: i64::from(i) * 1000 + 400_000,
                y: i64::from(j) * 1000 + 300_000,
                radius: 800_000,
                height: 2000,
                air: 5000,
                greatest: 2000,
                worn: 0,
                fed: 0,
            }],
        };
        assert_eq!(
            field.at_with_monthly(&with_high, i, j, &months, 768, 10, 15),
            field.at(&with_high, i, j, 768, 10, 15)
        );
    }
}
