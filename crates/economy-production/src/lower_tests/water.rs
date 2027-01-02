//! Tests of `water`.

use ck_economy::internal::production_tests::water::Q;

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
fn closures_preserve_the_daily_mean_and_zero_spread_is_exact() {
    assert_eq!(
        crate::fixtures::daily_water_factor_sum(1, "shore", 0, 0, 768, 7, 31, "shellfish", 0, 0, 0),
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
