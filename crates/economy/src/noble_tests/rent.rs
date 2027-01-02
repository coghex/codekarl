//! Rent assessment, settlement, saved counters and exact arithmetic.

use super::*;

// ---------------------------------------------------------------- determinism

// ---------------------------------------------------------------- exact rent arithmetic

#[test]
fn a_product_wider_than_128_bits_is_divided_exactly() {
    let top = u128::MAX;
    for (a, b, c, expected) in [
        (
            1_u128 << 100,
            1_u128 << 100,
            1_u128 << 100,
            Some(1_u128 << 100),
        ),
        (top, top, top, Some(top)),
        (
            (1 << 127) + 5,
            3,
            7,
            Some(72_917_650_054_486_813_599_294_558_735_378_902_457),
        ),
        (
            (1 << 127) + 12_345,
            (1 << 126) + 999,
            (1 << 127) + 1,
            Some(85_070_591_730_234_615_865_843_651_857_942_060_035),
        ),
        (
            3_458_764_513_820_540_928_000,
            1 << 60,
            3_458_764_513_820_540_928_000 * 2,
            Some(1 << 59),
        ),
        // The quotient does not fit, or the divisor is zero.
        (top, top - 1, top - 2, None),
        (
            3 * 10_u128.pow(38),
            7 * 10_u128.pow(37),
            5 * 10_u128.pow(30),
            None,
        ),
        (1, 1, 0, None),
        // A product that fits takes the plain path.
        (10, 7, 3, Some(23)),
    ] {
        assert_eq!(mul_div_floor(a, b, c), expected, "{a} * {b} / {c}");
    }
}
