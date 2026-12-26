//! Passing highs: how they raise the pressure, blow, turn lows aside, travel, grow, fade, meet and end.
//!
//! Nothing in a game places one yet. The trial tool and the tests do.
use ck_sim::weather::WeatherRules;

use super::{
    High, Low, Lows, WORLD, WindField, cell_of, joined_centre, month_weights, nearest_root, round,
    shape,
};
use crate::game::lows::{HighEnd, HighEnding};

/// Each difference of the highs' raising is held within this, in pascals, before a wind is worked from it.
/// No weather comes near it; it keeps the wind's arithmetic within 128 bits whatever the list holds.
const SLOPE_MOST: i64 = 1_000_000;
/// A high's air stays within this either side of nothing, in thousandths of a degree.
const AIR_MOST: i64 = 100_000;
/// Each total of a high's life is held within this, in pascals.
const TOTAL_MOST: i64 = 1_000_000_000;
/// The day's length is worked no nearer a pole than this, in ten-thousandths of a degree.
const DAY_LATITUDE_MOST: i64 = 850_000;

/// A Gregorian year, month and day.
type Day = (i64, usize, i64);

fn divide(n: i64, d: i64) -> i64 {
    round(i128::from(n), i128::from(d))
}

/// An amount times the room a high has left to grow.
fn room(rules: &WeatherRules, amount: i64, height: i64) -> i64 {
    if height < rules.high_top {
        divide(amount * (rules.high_top - height), rules.high_top)
    } else {
        0
    }
}

/// What the surface does in an hour to a high's air and to its height.
fn cold(rules: &WeatherRules, surface: i64, air: i64, height: i64) -> (i64, i64) {
    let gap = surface - air;
    let warmer = if gap > 0 {
        divide(gap, rules.high_toward_warm)
    } else {
        -room(rules, divide(-gap, rules.high_toward_cold), height)
    };
    (warmer, -divide(rules.high_pa_per_degree * warmer, 1000))
}

/// What one low does to a high in an hour: pascals worn off and built on, and how much colder the air is
/// counted.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Touch {
    worn: i64,
    built: i64,
    colder: i64,
}

/// A low whose centre is inside the high's core wears it; one farther out, whose circle still overlaps the
/// high's, builds it.
fn touch(
    rules: &WeatherRules,
    distance: i64,
    (high_radius, height): (i64, i64),
    (low_radius, depth): (i64, i64),
) -> Touch {
    let core = divide(rules.high_core_share * high_radius, 1000);
    if distance < core {
        let near = divide((core - distance) * 1000, core);
        return Touch {
            worn: divide(depth * rules.high_wear * near * near, 10_000_000_000),
            ..Touch::default()
        };
    }
    if distance >= high_radius + low_radius {
        return Touch::default();
    }
    let near = if distance <= high_radius {
        divide((distance - core) * 1000, high_radius - core)
    } else {
        divide((high_radius + low_radius - distance) * 1000, low_radius)
    };
    let built = room(
        rules,
        divide(depth * rules.high_feed * near, 10_000_000),
        height,
    );
    Touch {
        built,
        colder: divide(built * 1000, rules.high_pa_per_degree),
        ..Touch::default()
    }
}

/// A high after an hour over a surface and beside the lows that touch it, and how it ended if it did.
fn lived(
    rules: &WeatherRules,
    high: &High,
    surface: i64,
    touches: impl IntoIterator<Item = Touch>,
) -> (High, Option<HighEnd>) {
    let (warmer, by_surface) = cold(rules, surface, high.air, high.height);
    let mut lows = Touch::default();
    for touch in touches {
        lows.worn += touch.worn;
        lows.built += touch.built;
        lows.colder += touch.colder;
    }
    let height = (high.height + by_surface + lows.built - lows.worn).min(rules.high_top);
    let after = High {
        height,
        air: (high.air + warmer - lows.colder).clamp(-AIR_MOST, AIR_MOST),
        greatest: high.greatest.max(height),
        worn: (high.worn + lows.worn).min(TOTAL_MOST),
        fed: (high.fed + by_surface).clamp(-TOTAL_MOST, TOTAL_MOST),
        ..high.clone()
    };
    let end = (height < rules.high_min).then(|| {
        if after.worn > (-after.fed).max(0) {
            HighEnd::Worn
        } else {
            HighEnd::Faded
        }
    });
    (after, end)
}

/// A high's own drift to the west, in centimetres a second, at a latitude's cosine.
fn drift(rules: &WeatherRules, radius: i64, cosine: i64) -> i64 {
    let kilometres = i128::from(divide(radius, 1000));
    round(
        i128::from(rules.high_drift) * kilometres.pow(2) * i128::from(cosine),
        1_000_000_000_000,
    )
}

fn amount(high: &High) -> i128 {
    i128::from(high.height) * i128::from(high.radius).pow(2)
}

/// Two highs that have met, as the bigger of them after it has taken in the smaller, and the smaller.
fn joined(rules: &WeatherRules, left: &High, right: &High) -> (High, High) {
    let size = |high: &High| (amount(high), high.radius, std::cmp::Reverse(high.number));
    let (big, small) = if size(left) >= size(right) {
        (left, right)
    } else {
        (right, left)
    };
    let (of_big, of_small) = (amount(big), amount(small));
    let (x, y) = joined_centre((big.x, big.y, of_big), (small.x, small.y, of_small));
    let radius = big.radius.max(small.radius);
    let height = round(of_big + of_small, i128::from(radius).pow(2)).clamp(1, rules.high_top);
    let one = High {
        x,
        y,
        radius,
        height,
        air: round(
            i128::from(big.air) * of_big + i128::from(small.air) * of_small,
            of_big + of_small,
        ),
        greatest: big.greatest.max(height),
        ..big.clone()
    };
    (one, small.clone())
}

impl WindField<'_> {
    /// How far highs raise the pressure at a point, in pascals.
    pub(super) fn raised(&self, highs: &[High], x: i64, y: i64) -> i64 {
        highs
            .iter()
            .map(|high| {
                shape(
                    self.distance_squared(x, y, high.x, high.y),
                    high.radius,
                    high.height,
                )
            })
            .sum()
    }

    /// The highs' part of the wind at a block, by the slope of what they raise about it.
    pub(super) fn high_block(
        &self,
        k: i64,
        r: i64,
        highs: &[High],
        pair: (i64, i64),
    ) -> (i64, i64) {
        self.belt_block(k, r, 0, pair, |field, k, r, _, pair| {
            field.sloped(k, r, pair, SLOPE_MOST, |k, r| {
                let (x, y) = field.block_centre(k, r);
                field.raised(highs, x, y)
            })
        })
    }

    /// The steady pressure of a cell on a day.
    fn steady_pressure(&self, i: u32, j: u32, (year, month, date): Day) -> Option<i64> {
        let (other, mine, theirs, whole) = month_weights(year, month, date);
        let of_month = |month: usize| {
            self.interpolate(i, j, month - 1, |field, k, r, month| {
                (0, 0, i64::from(field.sample(k, r, month).pressure_pa))
            })
            .map(|(_, _, pressure)| pressure)
        };
        Some(divide(
            of_month(month)? * mine + of_month(other)? * theirs,
            whole,
        ))
    }

    /// The surface of one block under a high, in thousandths of a degree: open sea as warm as its water,
    /// and land or frozen sea as cold or as warm as a clear sky makes the ground.
    fn block_surface(&self, k: i64, r: i64, (year, month, date): Day) -> i64 {
        let (other, mine, theirs, whole) = month_weights(year, month, date);
        let (here, there) = (self.sample(k, r, month - 1), self.sample(k, r, other - 1));
        let of_day = |a: i32, b: i32| divide(i64::from(a) * mine + i64::from(b) * theirs, whole);
        if let (Some(a), Some(b)) = (here.sea_temperature_tenths, there.sea_temperature_tenths) {
            let sea = of_day(a, b);
            if sea > self.rules.high_frozen_sea {
                return sea * 100;
            }
        }
        let air = of_day(here.air_temperature_tenths, there.air_temperature_tenths);
        air * 100 + clear_sky(self.rules, self.latitude(r), month, date)
    }

    /// The blocks whose surface a high feels: those with their centre near enough, or else the nearest in
    /// its own row, the western of two as near.
    fn blocks_under(&self, high: &High) -> Vec<(i64, i64)> {
        let reach = i128::from(self.rules.high_under_share * high.radius).pow(2);
        let within = |square: i64| i128::from(square) * 1_000_000 <= reach;
        let mut found = Vec::new();
        for r in 0..i64::from(self.backdrop.rows()) {
            let (_, y) = self.block_centre(0, r);
            let (north, _) = self.displacement(high.x, high.y, high.x, y);
            if within(north * north) {
                found.extend((0..self.count).map(|k| (k, r)).filter(|&(k, r)| {
                    let (x, y) = self.block_centre(k, r);
                    within(self.distance_squared(x, y, high.x, high.y))
                }));
            }
        }
        if found.is_empty() {
            let world = WORLD * 1000;
            let k = (0..self.count)
                .min_by_key(|&k| {
                    let west = (high.x - self.block_centre(k, 0).0).rem_euclid(world);
                    (west.min(world - west), 2 * west > world)
                })
                .expect("a ring of blocks");
            let row = high.y / 1000 / i64::from(self.backdrop.block_cells());
            found.push((k, row - i64::from(self.backdrop.first_row())));
        }
        found
    }

    /// The surface under a high on a day, in thousandths of a degree: the mean of its blocks by their area
    /// on the ground.
    pub(in crate::game) fn surface_under(&self, high: &High, day: Day) -> i64 {
        let (mut sum, mut weights) = (0i128, 0i128);
        for (k, r) in self.blocks_under(high) {
            let weight = i128::from(divide(self.trig(r).0, 1000)).pow(2);
            sum += i128::from(self.block_surface(k, r, day)) * weight;
            weights += weight;
        }
        round(sum, weights)
    }

    /// A high after an hour beside these lows, before it travels, and how it ended if it did.
    pub(super) fn life(&self, high: &High, lows: &[Low], day: Day) -> (High, Option<HighEnd>) {
        let touches = lows.iter().map(|low| {
            let square = self.distance_squared(low.x, low.y, high.x, high.y);
            touch(
                self.rules,
                nearest_root(u128::try_from(square).expect("a square")),
                (high.radius, high.height),
                (low.radius, low.depth),
            )
        });
        lived(self.rules, high, self.surface_under(high, day), touches)
    }

    pub(super) fn meet_highs(&self, highs: &mut Vec<High>) -> Vec<HighEnding> {
        let systems: Vec<_> = highs
            .iter()
            .map(|high| (high.number, high.x, high.y, high.radius))
            .collect();
        let mut ended = Vec::new();
        for (a, b) in self.meetings(&systems) {
            let find = |number| {
                highs
                    .iter()
                    .find(|high| high.number == number)
                    .expect("pair exists")
            };
            let (one, gone) = joined(self.rules, find(a), find(b));
            ended.push(HighEnding {
                number: gone.number,
                kind: HighEnd::Merged(one.number),
                cell: cell_of(one.x, i128::from(one.y)),
                greatest: gone.greatest,
            });
            let number = one.number;
            highs.retain(|high| high.number != gone.number);
            *highs
                .iter_mut()
                .find(|high| high.number == number)
                .expect("survivor") = one;
        }
        ended
    }

    /// The wind that carries a high: the steering wind less its own drift to the west.
    fn carrying_high(&self, high: &High, (year, month, date): Day) -> (i64, i64) {
        let i = u32::try_from(high.x / 1000).expect("valid x");
        let j = u32::try_from(high.y / 1000).expect("valid y");
        let (u, v) = self
            .steering(i, j, year, month, date)
            .expect("valid centre");
        let cosine = self.cos(self.point_latitude(high.y).abs());
        (u - drift(self.rules, high.radius, cosine), v)
    }

    /// Whether a high that has come to a place inside the rows ends there.
    fn arrived(&self, high: &High, day: Day) -> Option<HighEnd> {
        if self.belt_edges().is_some()
            && self.point_latitude(high.y).abs() < self.rules.wind_belt_latitude
        {
            return Some(HighEnd::Belt);
        }
        let i = u32::try_from(high.x / 1000).expect("valid x");
        let j = u32::try_from(high.y / 1000).expect("valid y");
        let steady = self.steady_pressure(i, j, day).expect("inside the rows");
        (steady >= self.rules.high_join_pressure).then_some(HighEnd::Joined)
    }

    /// Takes the highs that lived through the hour on their way and gives back those still in the list.
    pub(super) fn travel_highs(
        &self,
        lived: Vec<(High, Option<HighEnd>)>,
        day: Day,
        ended: &mut Vec<HighEnding>,
    ) -> Vec<High> {
        let mut staying = Vec::new();
        for (high, end) in lived {
            if let Some(kind) = end {
                ended.push(HighEnding {
                    number: high.number,
                    kind,
                    cell: cell_of(high.x, i128::from(high.y)),
                    greatest: high.greatest,
                });
            } else {
                staying.push(high);
            }
        }
        staying.retain_mut(|high| {
            let (x, y) = self.travelled(high.x, high.y, self.carrying_high(high, day));
            high.x = x;
            let end = if let Some(inside) = self.within_rows(y) {
                high.y = inside;
                self.arrived(high, day)
            } else {
                Some(HighEnd::Left)
            };
            if let Some(kind) = end {
                ended.push(HighEnding {
                    number: high.number,
                    kind,
                    cell: cell_of(x, y),
                    greatest: high.greatest,
                });
            }
            end.is_none()
        });
        staying
    }

    /// Adds a high whose centre is the middle of a cell. Placing ends nothing, wherever it is.
    pub(in crate::game) fn place_high(
        &self,
        list: &mut Lows,
        cell: [u32; 2],
        radius: i64,
        height: i64,
        air: i64,
    ) -> Result<(), String> {
        let mut candidate = list.clone();
        candidate.next = list
            .next
            .checked_add(1)
            .ok_or("weather list: next number exhausted")?;
        candidate.highs.push(High {
            number: list.next,
            x: i64::from(cell[0]) * 1000 + 500,
            y: i64::from(cell[1]) * 1000 + 500,
            radius,
            height,
            air,
            greatest: height,
            worn: 0,
            fed: 0,
        });
        self.validate_list(&candidate)?;
        *list = candidate;
        Ok(())
    }

    pub(super) fn validate_highs(&self, list: &Lows) -> Result<(), String> {
        let rows = self.rows_span();
        let mut previous = 0;
        for high in &list.highs {
            let shared = list.entries.iter().any(|low| low.number == high.number);
            for (fits, what) in [
                (
                    high.number > previous && high.number < list.next && !shared,
                    "number",
                ),
                (
                    (0..WORLD * 1000).contains(&high.x) && rows.contains(&high.y),
                    "centre",
                ),
                ((50_000..=3_000_000).contains(&high.radius), "radius"),
                ((1..=self.rules.high_top).contains(&high.height), "height"),
                ((-AIR_MOST..=AIR_MOST).contains(&high.air), "air"),
                (
                    (high.height..=self.rules.high_top).contains(&high.greatest),
                    "greatest height",
                ),
                ((0..=TOTAL_MOST).contains(&high.worn), "worn total"),
                ((-TOTAL_MOST..=TOTAL_MOST).contains(&high.fed), "fed total"),
            ] {
                if !fits {
                    return Err(format!("weather list: a high's {what}"));
                }
            }
            previous = high.number;
        }
        Ok(())
    }
}

/// What a clear sky adds to the ground's temperature at a latitude on a day, in thousandths of a degree.
fn clear_sky(rules: &WeatherRules, latitude: i64, month: usize, date: i64) -> i64 {
    let half = ck_sim::weather::half_day_at(
        rules,
        latitude.clamp(-DAY_LATITUDE_MOST, DAY_LATITUDE_MOST),
        i64::try_from(month).expect("valid month"),
        date,
    )
    .expect("a latitude within 85 degrees");
    divide(rules.high_clear_sky * (2 * half - 720), 720)
}

#[cfg(test)]
mod tests;
