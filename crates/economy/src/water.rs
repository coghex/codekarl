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
pub(super) fn abundance(seed: u64, keys: &[&str], current: u16) -> u16 {
    let moved = i128::from(current) * exponential(step(seed, keys, 30));
    let pulled = (moved * 99 + 1000 * Q + 50 * Q) / (100 * Q);
    u16::try_from(pulled.clamp(50, 2000)).expect("bounded")
}

/// Spread of each water method, or `None` for ordinary production.
pub(super) fn spread(method: &str) -> Option<u16> {
    match method {
        "sea_fishing" => Some(800),
        "river_fishing" => Some(400),
        "pond_fishing" => Some(200),
        "shore_gathering" => Some(300),
        "seabird_fowling" => Some(500),
        _ => None,
    }
}

#[cfg(test)]
thread_local! {
    static ZERO_SPREADS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// The level spread and the per-good spread of a water method's draw, or `None` for ordinary production.
pub(super) fn spreads(method: &str) -> Option<(u16, u16)> {
    let sigma = spread(method)?;
    #[cfg(test)]
    if ZERO_SPREADS.with(std::cell::Cell::get) {
        return Some((0, 0));
    }
    Some((sigma, 200))
}

/// Run `run` with every water draw's spreads at zero, so that a water method makes exactly its mean (a test witness of CK-495).
#[cfg(test)]
pub(super) fn with_zero_spreads<T>(run: impl FnOnce() -> T) -> T {
    ZERO_SPREADS.with(|flag| flag.set(true));
    let result = run();
    ZERO_SPREADS.with(|flag| flag.set(false));
    result
}

#[expect(
    clippy::too_many_arguments,
    reason = "The draw key includes the level and calendar date"
)]
pub(super) fn day_factors(
    seed: u64,
    place: &str,
    building: usize,
    level: u32,
    year: u16,
    month: u8,
    days: u64,
    good: &str,
    sigma: u16,
    good_sigma: u16,
    rough: u16,
) -> u128 {
    let building = building.to_string();
    let level = level.to_string();
    let year = year.to_string();
    let month = month.to_string();
    let mut sum = 0_u128;
    for day in 1..=days {
        let day = day.to_string();
        let keys = ["water", place, &building, &level, &year, &month, &day];
        let mut closure = keys.to_vec();
        closure.push("rough");
        if super::herd_draw(seed, &closure) % 1000 < u64::from(rough) {
            continue;
        }
        let mut shared = keys.to_vec();
        shared.push("level");
        let mut individual = keys.to_vec();
        individual.push("good");
        individual.push(good);
        sum += u128::from(factor(seed, &shared, sigma))
            * u128::from(factor(seed, &individual, good_sigma))
            / Q as u128;
    }
    sum
}

/// Exact annual mean, including the local oily share and abundance.
pub(super) fn annual_mean(
    method: &str,
    good: &str,
    annual: u64,
    waters: &super::PlaceWaters,
) -> (u128, u128) {
    if method != "sea_fishing" {
        return (u128::from(annual), 1);
    }
    match good {
        "white_fish" => (5000 * u128::from(1000 - waters.oily_share_pm), 1000),
        "oily_fish" => (
            5000 * u128::from(waters.oily_share_pm) * u128::from(waters.abundance_pm),
            1_000_000,
        ),
        _ => (u128::from(annual), 1),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
            day_factors(1, "shore", 0, 0, 768, 7, 31, "shellfish", 0, 0, 0),
            31 * Q as u128
        );
        let mut total = 0_u128;
        for seed in 0..10_000 {
            total += day_factors(seed, "sea", 0, 0, 768, 7, 31, "white_fish", 0, 0, 100);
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
            white += day_factors(seed, "place", 0, 0, 768, 7, 31, "white_fish", 800, 200, 100);
            oily += day_factors(seed, "place", 0, 0, 768, 7, 31, "oily_fish", 800, 200, 100);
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
