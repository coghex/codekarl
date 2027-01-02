//! Exact arithmetic and fractional carries across paydays.

use super::*;

#[test]
fn ck499_exact_factor_conversion_preserves_large_rational_values() {
    use ExactRatio;
    use num_bigint::BigInt;
    let denominator = (BigInt::from(1) << 200) + 7;
    let exact = ExactRatio::new(BigInt::from(2), denominator);
    let factor = Fraction::from_nonnegative_rational(&exact).unwrap();
    assert_eq!(
        BigInt::from_bytes_le(num_bigint::Sign::Plus, &factor.numerator.to_le_bytes()),
        exact.numer()
    );
    assert_eq!(
        BigInt::from_bytes_le(num_bigint::Sign::Plus, &factor.denominator.to_le_bytes()),
        exact.denom()
    );
    assert_eq!(factor.to_exact_ratio(), exact);
    assert!(Fraction::from_nonnegative_rational(&ExactRatio::from(-1)).is_none());
}

#[test]
fn rational_arithmetic_reduces_and_compares_without_overflow() {
    let half = Fraction::ratio(1, 2);
    let third = Fraction::ratio(1, 3);
    assert_eq!(half.add(&third), Fraction::ratio(5, 6));
    assert_eq!(half.sub(&third), Some(Fraction::ratio(1, 6)));
    assert_eq!(
        SignedFraction::difference(&third, &half).magnitude,
        Fraction::ratio(1, 6)
    );
    let big = Fraction::new(Big::new(u128::MAX).mul(&Big::new(u128::MAX)), Big::new(3));
    assert_eq!(
        big.mul(&Fraction::ratio(3, 1)),
        Fraction::new(Big::new(u128::MAX).mul(&Big::new(u128::MAX)), Big::new(1))
    );
}

#[test]
fn fraction_u128_fast_paths_fallbacks_and_256bit_cmp() {
    let zero = Fraction::integer(0);
    // Valid zero always reduces to 0/1; negative subtraction returns None; empty amount is 1/1.
    assert_eq!(Fraction::ratio(0, 999), zero);
    assert_eq!(Fraction::new(Big::new(0), Big::new(u128::MAX)), zero);
    assert_eq!(zero.sub(&Fraction::ratio(1, 2)), None);
    assert_eq!(Fraction::ratio(1, 3).sub(&Fraction::ratio(1, 2)), None);
    assert_eq!(amount(&[], &[]), Fraction::integer(1));
    assert_eq!(amount(&[0, u128::MAX], &[7, 11]), zero);

    // 256-bit widening comparison near u128::MAX (products exceed 128 bits).
    let a = Fraction::ratio(u128::MAX - 2, u128::MAX - 1);
    let b = Fraction::ratio(u128::MAX - 1, u128::MAX);
    assert_eq!(a.cmp(&b), Ordering::Less);
    assert_eq!(b.cmp(&a), Ordering::Greater);
    assert_eq!(a.cmp(&a), Ordering::Equal);

    // Overflowing add/sub/mul/div fall back to Big and agree with exact arithmetic.
    let p = Fraction::ratio(u128::MAX, 2);
    let q = Fraction::ratio(u128::MAX, 3);
    let sum = p.add(&q);
    assert_eq!(
        sum,
        Fraction::new(Big::new(u128::MAX).mul(&Big::new(5)), Big::new(6))
    );
    assert_eq!(sum.sub(&q), Some(p.clone()));
    assert_eq!(
        p.mul(&q),
        Fraction::new(Big::new(u128::MAX).mul(&Big::new(u128::MAX)), Big::new(6))
    );
    assert_eq!(p.div(&q), Fraction::ratio(3, 2));
    // Overflowing amount falls back cleanly.
    assert_eq!(
        amount(&[u128::MAX, 6], &[3]),
        Fraction::new(Big::new(u128::MAX).mul(&Big::new(2)), Big::new(1))
    );
}

#[test]
#[should_panic(expected = "zero denominator")]
fn fraction_ratio_zero_denominator_still_panics() {
    let _ = Fraction::ratio(0, 0);
}

#[test]
#[should_panic(expected = "zero denominator")]
fn fraction_div_zero_by_zero_still_panics() {
    let z = Fraction::integer(0);
    let _ = z.div(&z);
}

#[test]
#[should_panic(expected = "zero denominator")]
fn amount_zero_num_with_zero_den_still_panics() {
    let _ = amount(&[0], &[0]);
}
