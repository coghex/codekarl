//! Exhaustive proof that the half-life lookup preserves the serial decay rule.

use super::super::{KEEP_DAY_THRESHOLDS, keep_days};

#[expect(
    clippy::option_option,
    reason = "Copy of the original keep_days return contract."
)]
fn serial_keep_days(rate: u32) -> Option<Option<u16>> {
    if rate > 1_000_000 {
        return None;
    }
    if rate == 0 {
        return Some(None);
    }
    let mut remaining = 1_000_000_000_000_u128;
    for day in 1..=366 {
        remaining = remaining * u128::from(1_000_000 - rate) / 1_000_000;
        if remaining <= 500_000_000_000 {
            return Some(Some(day));
        }
    }
    Some(Some(366))
}

#[test]
fn ck645_keep_days_matches_every_rate_and_threshold() {
    for rate in (0..=1_000_000).chain([1_000_001, u32::MAX]) {
        assert_eq!(keep_days(rate), serial_keep_days(rate), "rate {rate}");
    }

    assert!(KEEP_DAY_THRESHOLDS.windows(2).all(|pair| pair[0] > pair[1]));
    for (index, &threshold) in KEEP_DAY_THRESHOLDS.iter().enumerate() {
        let day = u16::try_from(index + 1).unwrap();
        assert_eq!(
            serial_keep_days(threshold),
            Some(Some(day)),
            "day {day}, rate {threshold}"
        );
        assert_eq!(
            serial_keep_days(threshold - 1),
            Some(Some(day + 1)),
            "day {day}, rate {}",
            threshold - 1
        );
    }

    for (rate, day) in [(1_897, 366), (1_898, 365), (499_999, 2), (500_000, 1)] {
        assert_eq!(keep_days(rate), Some(Some(day)), "rate {rate}");
    }
}
