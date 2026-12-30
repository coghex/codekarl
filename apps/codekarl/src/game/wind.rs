//! Integer steady-pressure wind derived from the validated backdrop.
use ck_map::Backdrop;
use ck_sim::weather::WeatherRules;

use super::lows::{EndKind, Ending, Endings, High, Low, Lows};

mod highs;
mod lows;
#[cfg(test)]
mod tests;

pub(super) use self::lows::{PictureField, day, display};
#[cfg(test)]
use self::lows::{balance, low_wind};
use self::lows::{joined_centre, month_weights, nearest_root, shape};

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
