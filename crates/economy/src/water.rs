//! Reproducible fixed-point water draws. All factors use billionths.

const Q: i128 = 1_000_000_000;
const LN_2: i128 = 693_147_181;
const PI: i128 = 3_141_592_654;

fn multiply(a: i128, b: i128) -> i128 {
    a * b / Q
}

// Argument is a positive fraction in (0, 1]. Range reduction keeps the atanh series fast.
fn logarithm(mut x: i128) -> i128 {
    let mut shift = 0;
    while x < Q / 2 {
        x *= 2;
        shift += 1;
    }
    let z = (x - Q) * Q / (x + Q);
    let square = multiply(z, z);
    let mut term = z;
    let mut sum = term;
    for n in (3..=41).step_by(2) {
        term = multiply(term, square);
        sum += term / n;
    }
    2 * sum - shift * LN_2
}

fn square_root(value: i128) -> i128 {
    let value = u128::try_from(value.max(0)).expect("nonnegative") * Q as u128;
    if value == 0 {
        return 0;
    }
    let mut x = value;
    loop {
        let next = u128::midpoint(x, value / x);
        if next >= x {
            return i128::try_from(x).expect("square root fits i128");
        }
        x = next;
    }
}

fn cosine(mut x: i128) -> i128 {
    if x > PI {
        x -= 2 * PI;
    }
    let square = multiply(x, x);
    let mut term = Q;
    let mut sum = term;
    for n in 1..=9 {
        term = -multiply(term, square) / ((2 * n - 1) * (2 * n));
        sum += term;
    }
    sum
}

fn exponential(x: i128) -> i128 {
    let shift = x.div_euclid(LN_2);
    let remainder = x - shift * LN_2;
    let mut term = Q;
    let mut sum = term;
    for n in 1..=22 {
        term = multiply(term, remainder) / n;
        sum += term;
    }
    if shift >= 0 {
        sum.checked_shl(u32::try_from(shift).unwrap_or(u32::MAX))
            .unwrap_or(i128::MAX)
    } else {
        sum >> u32::try_from(-shift).unwrap_or(u32::MAX).min(126)
    }
}

fn uniform(seed: u64, keys: &[&str], lane: &str) -> i128 {
    let mut parts = keys.to_vec();
    parts.push(lane);
    // Exclude zero for the logarithm and keep all arithmetic integral.
    i128::from((super::herd_draw(seed, &parts) >> 32) + 1) * Q / (i128::from(u32::MAX) + 1)
}

fn normal(seed: u64, keys: &[&str]) -> i128 {
    let u = uniform(seed, keys, "normal-radius").max(1);
    let angle = uniform(seed, keys, "normal-angle") * (2 * PI) / Q;
    multiply(square_root(-2 * logarithm(u)), cosine(angle))
}

/// A mean-one lognormal multiplier, keyed independently for each stream.
pub(super) fn factor(seed: u64, keys: &[&str], sigma_pm: u16) -> u64 {
    let sigma = i128::from(sigma_pm) * Q / 1000;
    let exponent = multiply(sigma, normal(seed, keys)) - multiply(sigma, sigma) / 2;
    u64::try_from(exponential(exponent).max(0)).unwrap_or(u64::MAX)
}

/// Draw a zero-mean normal step in billionths.
pub(super) fn step(seed: u64, keys: &[&str], sigma_pm: u16) -> i128 {
    multiply(i128::from(sigma_pm) * Q / 1000, normal(seed, keys))
}

/// Evolve abundance by a lognormal step and one-percent return to 1000.
///
/// # Panics
/// Never: the result is held between 50 and 2000, which fits its type.
#[must_use]
pub fn abundance(seed: u64, keys: &[&str], current: u16) -> u16 {
    let moved = i128::from(current) * exponential(step(seed, keys, 30));
    let pulled = (moved * 99 + 1000 * Q + 50 * Q) / (100 * Q);
    u16::try_from(pulled.clamp(50, 2000)).expect("bounded")
}

/// Spread of each water method, or `None` for ordinary production.
#[must_use]
pub fn spread(method: &str) -> Option<u16> {
    match method {
        "sea_fishing" => Some(800),
        "river_fishing" => Some(400),
        "pond_fishing" => Some(200),
        "shore_gathering" => Some(300),
        "seabird_fowling" => Some(500),
        _ => None,
    }
}

/// The level spread and the per-good spread of a water method's draw, or `None` for ordinary production.
pub(super) fn spreads(method: &str) -> Option<(u16, u16)> {
    let sigma = spread(method)?;
    Some((sigma, 200))
}

#[expect(
    clippy::too_many_arguments,
    reason = "The draw uses its complete place, level and date key."
)]
pub(super) fn day_factor(
    seed: u64,
    place: &str,
    building: usize,
    level: u32,
    date: ck_sim::Date,
    good: &str,
    sigma: u16,
    good_sigma: u16,
    rough: u16,
) -> u128 {
    let building = building.to_string();
    let level = level.to_string();
    let year = date.year.to_string();
    let month = date.month.to_string();
    let day = date.day.to_string();
    let closure = [
        "water", place, &building, &level, &year, &month, &day, "rough",
    ];
    if super::herd_draw(seed, &closure) % 1000 < u64::from(rough) {
        return 0;
    }
    let shared = [
        "water", place, &building, &level, &year, &month, &day, "level",
    ];
    let draw_good = if good == "shells" { "shellfish" } else { good };
    let individual = [
        "water", place, &building, &level, &year, &month, &day, "good", draw_good,
    ];
    u128::from(factor(seed, &shared, sigma)) * u128::from(factor(seed, &individual, good_sigma))
        / Q as u128
}

/// Exact annual mean, including the local oily share and abundance.
#[must_use]
pub fn annual_mean(
    method: &str,
    good: &str,
    annual: u64,
    waters: &super::PlaceWaters,
) -> (u128, u128) {
    if method != "sea_fishing" {
        return (u128::from(annual), 1);
    }
    match good {
        "white_fish" => (
            u128::from(annual) * u128::from(1000 - waters.oily_share_pm),
            700,
        ),
        "oily_fish" => (
            u128::from(annual) * u128::from(waters.oily_share_pm) * u128::from(waters.abundance_pm),
            300_000,
        ),
        _ => (u128::from(annual), 1),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sea_catch_uses_converted_table_and_local_waters() {
        use ck_sim::exact_ratio::ExactRatio;

        fn means(waters: &crate::PlaceWaters) -> [ExactRatio; 3] {
            [
                ("sea_fishing", "white_fish", 37_458),
                ("sea_fishing", "oily_fish", 6_189),
                ("river_fishing", "salmon", 1_152),
            ]
            .map(|(method, good, annual)| {
                let (numerator, denominator) = annual_mean(method, good, annual, waters);
                ExactRatio::from_unsigned(numerator, denominator)
            })
        }

        let mut waters = crate::PlaceWaters::default();
        assert_eq!(
            means(&waters),
            [
                ExactRatio::from(37_458_u64),
                ExactRatio::from(6_189_u64),
                ExactRatio::from(1_152_u64)
            ]
        );
        waters.oily_share_pm = 200;
        assert_eq!(
            means(&waters),
            [
                ExactRatio::from_unsigned(299_664, 7),
                ExactRatio::from(4_126_u64),
                ExactRatio::from(1_152_u64)
            ]
        );
        waters.oily_share_pm = 300;
        waters.abundance_pm = 1500;
        assert_eq!(
            means(&waters),
            [
                ExactRatio::from(37_458_u64),
                ExactRatio::from_unsigned(18_567, 2),
                ExactRatio::from(1_152_u64)
            ]
        );
    }

    #[test]
    fn ck525_daily_shells_share_the_shellfish_draw() {
        for day in 1..=31 {
            let date = ck_sim::Date {
                year: 768,
                month: 12,
                day,
                hour: 12,
            };
            assert_eq!(
                day_factor(1, "test", 0, 0, date, "shells", 300, 200, 0),
                day_factor(1, "test", 0, 0, date, "shellfish", 300, 200, 0),
                "day {day}",
            );
        }
        let date = ck_sim::Date {
            year: 768,
            month: 12,
            day: 1,
            hour: 12,
        };
        for (good, expected) in [
            ("shellfish", 954_258_154),
            ("seaweed", 673_983_286),
            ("brushwood", 800_975_231),
            ("white_fish", 851_228_091),
        ] {
            assert_eq!(
                day_factor(1, "test", 0, 0, date, good, 300, 200, 0),
                expected,
                "unchanged draw for {good}",
            );
        }
    }

    #[test]
    fn shells_share_shellfish_day_factors() {
        for month in 1..=12 {
            for level in 0..3 {
                let shellfish = crate::fixtures::daily_water_factor_sum(
                    42,
                    "shore",
                    2,
                    level,
                    768,
                    month,
                    30,
                    "shellfish",
                    300,
                    200,
                    0,
                );
                let shells = crate::fixtures::daily_water_factor_sum(
                    42, "shore", 2, level, 768, month, 30, "shells", 300, 200, 0,
                );
                assert_eq!(shells, shellfish);
            }
        }
    }

    #[test]
    fn fixed_point_math_and_draws_are_stable() {
        assert!((logarithm(Q / 2) + LN_2).abs() < 100);
        assert!((exponential(LN_2) - 2 * Q).abs() < 100);
        assert!((square_root(4 * Q) - 2 * Q).abs() < 10);
        assert!((cosine(PI) + Q).abs() < 100);
        assert_eq!(
            factor(123, &["place", "date"], 800),
            factor(123, &["place", "date"], 800)
        );
        assert_eq!(
            factor(123, &["place", "date"], 0),
            u64::try_from(Q).unwrap()
        );
        let mut value = 1000;
        for month in 0..5000 {
            value = abundance(7, &[&month.to_string()], value);
            assert!((50..=2000).contains(&value));
        }
    }

    #[test]
    fn closures_preserve_the_daily_mean_and_zero_spread_is_exact() {
        assert_eq!(
            crate::fixtures::daily_water_factor_sum(
                1,
                "shore",
                0,
                0,
                768,
                7,
                31,
                "shellfish",
                0,
                0,
                0
            ),
            31 * Q as u128
        );
        let mut total = 0_u128;
        for seed in 0..10_000 {
            total += crate::fixtures::daily_water_factor_sum(
                seed,
                "sea",
                0,
                0,
                768,
                7,
                31,
                "white_fish",
                0,
                0,
                100,
            );
        }
        // The fishing-day factor is divided by 0.9 by the caller.
        let mean = total / 10_000;
        assert!(
            (27_750_000_000..=28_050_000_000).contains(&mean),
            "open days {mean}"
        );
    }

    #[test]
    fn split_catch_keeps_each_goods_mean_when_the_spreads_are_nonzero() {
        let mut white = 0_u128;
        let mut oily = 0_u128;
        let seeds = 8_000_u128;
        for seed in 0..u64::try_from(seeds).unwrap() {
            white += crate::fixtures::daily_water_factor_sum(
                seed,
                "place",
                0,
                0,
                768,
                7,
                31,
                "white_fish",
                800,
                200,
                100,
            );
            oily += crate::fixtures::daily_water_factor_sum(
                seed,
                "place",
                0,
                0,
                768,
                7,
                31,
                "oily_fish",
                800,
                200,
                100,
            );
        }
        // Per-day factors are multiplied by the 560 and 300 monthly expectations,
        // and the conditional mean divides by the 0.9 open-day probability.
        let denominator = seeds * 31 * 9 * Q as u128;
        let white_mean = white * 5600 / denominator;
        let oily_mean = oily * 3000 / denominator;
        assert!((540..=580).contains(&white_mean), "white mean {white_mean}");
        assert!((290..=310).contains(&oily_mean), "oily mean {oily_mean}");
        let abundance_1500 = oily * 4500 / denominator;
        assert!(
            (435..=465).contains(&abundance_1500),
            "abundance mean {abundance_1500}"
        );
    }

    #[test]
    fn lognormal_factors_have_their_unconditional_mean() {
        let mut total = 0_u128;
        for seed in 0..50_000 {
            total += u128::from(factor(seed, &["white_fish"], 800));
        }
        let mean = total / 50_000;
        assert!((970_000_000..=1_030_000_000).contains(&mean), "mean {mean}");
    }
}
