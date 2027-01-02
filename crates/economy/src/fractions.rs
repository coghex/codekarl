//! Exact arithmetic for forecast quantities and signed values.

use ck_sim::exact_ratio::ExactRatio;
use num_bigint::BigInt;
use std::cmp::Ordering;

use crate::bigint::Big;

#[inline]
fn gcd_u64(mut u: u64, mut v: u64) -> u64 {
    if u == 0 {
        return v;
    }
    if v == 0 {
        return u;
    }
    let shift = (u | v).trailing_zeros();
    u >>= u.trailing_zeros();
    loop {
        v >>= v.trailing_zeros();
        if u > v {
            std::mem::swap(&mut u, &mut v);
        }
        v -= u;
        if v == 0 {
            return u << shift;
        }
    }
}

#[inline]
pub(crate) fn gcd_u128(mut u: u128, mut v: u128) -> u128 {
    if u == 0 {
        return v;
    }
    if v == 0 {
        return u;
    }
    let shift = (u | v).trailing_zeros();
    u >>= u.trailing_zeros();
    loop {
        v >>= v.trailing_zeros();
        if let (Ok(u64_val), Ok(v64_val)) = (u64::try_from(u), u64::try_from(v)) {
            return u128::from(gcd_u64(u64_val, v64_val)) << shift;
        }
        if u > v {
            std::mem::swap(&mut u, &mut v);
        }
        v -= u;
        if v == 0 {
            return u << shift;
        }
    }
}

#[inline]
fn div_exact_u128(value: u128, divisor: u128) -> u128 {
    if divisor == 1 {
        value
    } else if let (Ok(v64), Ok(d64)) = (u64::try_from(value), u64::try_from(divisor)) {
        u128::from(v64 / d64)
    } else {
        value / divisor
    }
}

/// Exact 256-bit product `(hi, lo)` of two `u128` values, never overflowing.
fn mul_u128_wide(a: u128, b: u128) -> (u128, u128) {
    let mask = u128::from(u64::MAX);
    let (a_lo, a_hi) = (a & mask, a >> 64);
    let (b_lo, b_hi) = (b & mask, b >> 64);
    let ll = a_lo * b_lo;
    let lh = a_lo * b_hi;
    let hl = a_hi * b_lo;
    let hh = a_hi * b_hi;
    let mid = (ll >> 64) + (lh & mask) + (hl & mask);
    let lo = (ll & mask) | ((mid & mask) << 64);
    let hi = hh + (lh >> 64) + (hl >> 64) + (mid >> 64);
    (hi, lo)
}

/// A nonnegative exact quantity, reduced to lowest terms.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fraction {
    /// Numerator in lowest terms.
    pub numerator: Big,
    /// Positive denominator in lowest terms.
    pub denominator: Big,
}

impl Default for Fraction {
    fn default() -> Self {
        Self::integer(0)
    }
}

impl Fraction {
    /// Whether it is above zero.
    #[inline]
    #[must_use]
    pub fn positive(&self) -> bool {
        !self.numerator.is_zero()
    }
    /// The fraction of two whole numbers, in lowest terms. It panics on a denominator of zero.
    ///
    /// # Panics
    /// Panics at a denominator of zero.
    #[expect(
        clippy::needless_pass_by_value,
        reason = "Callers construct these integers for reduction and hand ownership to the fraction."
    )]
    #[must_use]
    pub fn new(numerator: Big, denominator: Big) -> Self {
        assert!(!denominator.is_zero(), "zero denominator");
        if numerator.is_zero() {
            return Self::integer(0);
        }
        // Most quantities fit 128 bits, where reduction avoids heap allocation altogether.
        if let (Some(n), Some(d)) = (numerator.to_u128(), denominator.to_u128()) {
            return Self::ratio(n, d);
        }
        let mut a = numerator.clone();
        let mut b = denominator.clone();
        while !b.is_zero() {
            let r = a.divmod(&b).1;
            a = b;
            b = r;
        }
        Self {
            numerator: numerator.divmod(&a).0,
            denominator: denominator.divmod(&a).0,
        }
    }
    /// Converts an exact nonnegative rational without narrowing its integers.
    #[must_use]
    pub fn from_nonnegative_rational(value: &ExactRatio) -> Option<Self> {
        (!value.is_negative()).then(|| Self::from_magnitude(value))
    }

    fn from_magnitude(value: &ExactRatio) -> Self {
        let parts = value
            .signed_parts()
            .map(|(n, d)| (n.unsigned_abs(), d.unsigned_abs()))
            .or_else(|| value.unsigned_parts());
        if let Some((n, d)) = parts {
            Self {
                numerator: Big::new(n),
                denominator: Big::new(d),
            }
        } else {
            Self {
                numerator: Big::from_le_bytes(&value.numer().magnitude().to_bytes_le()),
                denominator: Big::from_le_bytes(&value.denom().magnitude().to_bytes_le()),
            }
        }
    }

    /// Converts to the shared exact fraction type.
    ///
    /// # Panics
    /// Panics if the denominator is zero.
    #[must_use]
    pub fn to_exact_ratio(&self) -> ExactRatio {
        if let (Some(n), Some(d)) = (self.numerator.to_u128(), self.denominator.to_u128()) {
            ExactRatio::from_unsigned(n, d)
        } else {
            ExactRatio::new(
                BigInt::from(self.numerator.as_biguint()),
                BigInt::from(self.denominator.as_biguint()),
            )
        }
    }

    /// The whole number `n`.
    #[must_use]
    #[inline]
    pub fn integer(n: u128) -> Self {
        Self {
            numerator: Big::new(n),
            denominator: Big::new(1),
        }
    }
    #[inline]
    fn reduced(n: u128, d: u128) -> Self {
        Self {
            numerator: Big::new(n),
            denominator: Big::new(d),
        }
    }

    /// One number over another.
    ///
    /// # Panics
    /// Panics for nothing below the line.
    #[must_use]
    pub fn ratio(n: u128, d: u128) -> Self {
        assert_ne!(d, 0, "zero denominator");
        if n == 0 {
            return Self::integer(0);
        }
        if d == 1 {
            return Self::reduced(n, 1);
        }
        let g = gcd_u128(n, d);
        if g == 1 {
            Self::reduced(n, d)
        } else {
            Self::reduced(div_exact_u128(n, g), div_exact_u128(d, g))
        }
    }
    /// The sum.
    ///
    /// # Panics
    /// Panics at a denominator of zero.
    #[must_use]
    pub fn add(&self, other: &Self) -> Self {
        assert!(
            !self.denominator.is_zero() && !other.denominator.is_zero(),
            "zero denominator"
        );
        if self.numerator.is_zero() {
            return if other.numerator.is_zero() {
                Self::integer(0)
            } else {
                other.clone()
            };
        }
        if other.numerator.is_zero() {
            return self.clone();
        }
        if let (Some(n1), Some(d1), Some(n2), Some(d2)) = (
            self.numerator.to_u128(),
            self.denominator.to_u128(),
            other.numerator.to_u128(),
            other.denominator.to_u128(),
        ) {
            if d1 == d2 {
                if let Some(num) = n1.checked_add(n2) {
                    return if d1 == 1 {
                        Self::reduced(num, 1)
                    } else {
                        Self::ratio(num, d1)
                    };
                }
            } else if d2 == 1 {
                if let Some(rhs) = n2.checked_mul(d1)
                    && let Some(num) = n1.checked_add(rhs)
                {
                    return Self::reduced(num, d1);
                }
            } else if d1 == 1 {
                if let Some(lhs) = n1.checked_mul(d2)
                    && let Some(num) = lhs.checked_add(n2)
                {
                    return Self::reduced(num, d2);
                }
            } else {
                let g = gcd_u128(d1, d2);
                if g == 1 {
                    if let (Some(a), Some(b), Some(den)) =
                        (n1.checked_mul(d2), n2.checked_mul(d1), d1.checked_mul(d2))
                        && let Some(num) = a.checked_add(b)
                    {
                        return Self::reduced(num, den);
                    }
                } else {
                    let (d1_g, d2_g) = (div_exact_u128(d1, g), div_exact_u128(d2, g));
                    if let (Some(a), Some(b), Some(den_no_g)) = (
                        n1.checked_mul(d2_g),
                        n2.checked_mul(d1_g),
                        d1_g.checked_mul(d2_g),
                    ) && let Some(num) = a.checked_add(b)
                    {
                        let rem = if let (Ok(n64), Ok(g64)) = (u64::try_from(num), u64::try_from(g))
                        {
                            u128::from(n64 % g64)
                        } else {
                            num % g
                        };
                        let g2 = gcd_u128(rem, g);
                        let (n_red, g_rem) = if g2 == 1 {
                            (num, g)
                        } else {
                            (div_exact_u128(num, g2), div_exact_u128(g, g2))
                        };
                        if let Some(den) = den_no_g.checked_mul(g_rem) {
                            return Self::reduced(n_red, den);
                        }
                    }
                }
            }
        }
        Self::new(
            self.numerator
                .mul(&other.denominator)
                .add(&other.numerator.mul(&self.denominator)),
            self.denominator.mul(&other.denominator),
        )
    }
    /// The difference, or none below zero.
    ///
    /// # Panics
    /// Panics at a denominator of zero.
    #[must_use]
    pub fn sub(&self, other: &Self) -> Option<Self> {
        assert!(
            !self.denominator.is_zero() && !other.denominator.is_zero(),
            "zero denominator"
        );
        if other.numerator.is_zero() {
            return Some(if self.numerator.is_zero() {
                Self::integer(0)
            } else {
                self.clone()
            });
        }
        if self.numerator.is_zero() {
            return None;
        }
        if let (Some(n1), Some(d1), Some(n2), Some(d2)) = (
            self.numerator.to_u128(),
            self.denominator.to_u128(),
            other.numerator.to_u128(),
            other.denominator.to_u128(),
        ) {
            if d1 == d2 {
                return n1.checked_sub(n2).map(|num| {
                    if d1 == 1 {
                        Self::reduced(num, 1)
                    } else {
                        Self::ratio(num, d1)
                    }
                });
            } else if d2 == 1 {
                if let Some(rhs) = n2.checked_mul(d1) {
                    return n1.checked_sub(rhs).map(|num| Self::reduced(num, d1));
                }
            } else if d1 == 1 {
                if let Some(lhs) = n1.checked_mul(d2) {
                    return lhs.checked_sub(n2).map(|num| Self::reduced(num, d2));
                }
            } else {
                let g = gcd_u128(d1, d2);
                if g == 1 {
                    if let (Some(a), Some(b), Some(den)) =
                        (n1.checked_mul(d2), n2.checked_mul(d1), d1.checked_mul(d2))
                    {
                        return a.checked_sub(b).map(|num| Self::reduced(num, den));
                    }
                } else {
                    let (d1_g, d2_g) = (div_exact_u128(d1, g), div_exact_u128(d2, g));
                    if let (Some(a), Some(b), Some(den_no_g)) = (
                        n1.checked_mul(d2_g),
                        n2.checked_mul(d1_g),
                        d1_g.checked_mul(d2_g),
                    ) {
                        let num = a.checked_sub(b)?;
                        if num == 0 {
                            return Some(Self::integer(0));
                        }
                        let rem = if let (Ok(n64), Ok(g64)) = (u64::try_from(num), u64::try_from(g))
                        {
                            u128::from(n64 % g64)
                        } else {
                            num % g
                        };
                        let g2 = gcd_u128(rem, g);
                        let (n_red, g_rem) = if g2 == 1 {
                            (num, g)
                        } else {
                            (div_exact_u128(num, g2), div_exact_u128(g, g2))
                        };
                        if let Some(den) = den_no_g.checked_mul(g_rem) {
                            return Some(Self::reduced(n_red, den));
                        }
                    }
                }
            }
        }
        self.numerator
            .mul(&other.denominator)
            .sub(&other.numerator.mul(&self.denominator))
            .map(|n| Self::new(n, self.denominator.mul(&other.denominator)))
    }
    /// The whole units, rounded down, if they fit.
    #[must_use]
    #[inline]
    pub fn whole(&self) -> Option<u128> {
        self.numerator.divmod(&self.denominator).0.to_u128()
    }

    /// The product.
    ///
    /// # Panics
    /// Panics at a denominator of zero.
    #[must_use]
    pub fn mul(&self, other: &Self) -> Self {
        assert!(
            !self.denominator.is_zero() && !other.denominator.is_zero(),
            "zero denominator"
        );
        if self.numerator.is_zero() || other.numerator.is_zero() {
            return Self::integer(0);
        }
        if let (Some(n1), Some(d1), Some(n2), Some(d2)) = (
            self.numerator.to_u128(),
            self.denominator.to_u128(),
            other.numerator.to_u128(),
            other.denominator.to_u128(),
        ) {
            let g1 = if d2 == 1 { 1 } else { gcd_u128(n1, d2) };
            let g2 = if d1 == 1 { 1 } else { gcd_u128(n2, d1) };
            if let (Some(num), Some(den)) = (
                div_exact_u128(n1, g1).checked_mul(div_exact_u128(n2, g2)),
                div_exact_u128(d1, g2).checked_mul(div_exact_u128(d2, g1)),
            ) {
                return Self::reduced(num, den);
            }
        }
        Self::new(
            self.numerator.mul(&other.numerator),
            self.denominator.mul(&other.denominator),
        )
    }
    /// The quotient. It panics on a divisor of zero.
    ///
    /// # Panics
    /// Panics at a divisor of zero.
    #[must_use]
    pub fn div(&self, other: &Self) -> Self {
        assert!(
            !self.denominator.is_zero()
                && !other.numerator.is_zero()
                && !other.denominator.is_zero(),
            "zero denominator"
        );
        if self.numerator.is_zero() {
            return Self::integer(0);
        }
        if let (Some(n1), Some(d1), Some(n2), Some(d2)) = (
            self.numerator.to_u128(),
            self.denominator.to_u128(),
            other.numerator.to_u128(),
            other.denominator.to_u128(),
        ) {
            let g1 = gcd_u128(n1, n2);
            let g2 = if d1 == 1 || d2 == 1 {
                1
            } else {
                gcd_u128(d2, d1)
            };
            if let (Some(num), Some(den)) = (
                div_exact_u128(n1, g1).checked_mul(div_exact_u128(d2, g2)),
                div_exact_u128(d1, g2).checked_mul(div_exact_u128(n2, g1)),
            ) {
                return Self::reduced(num, den);
            }
        }
        Self::new(
            self.numerator.mul(&other.denominator),
            self.denominator.mul(&other.numerator),
        )
    }
    /// The order of two amounts.
    #[expect(
        clippy::should_implement_trait,
        reason = "the order of amounts takes references and is called by name"
    )]
    #[must_use]
    pub fn cmp(&self, other: &Self) -> Ordering {
        if let (Some(n1), Some(d1), Some(n2), Some(d2)) = (
            self.numerator.to_u128(),
            self.denominator.to_u128(),
            other.numerator.to_u128(),
            other.denominator.to_u128(),
        ) {
            if d1 == d2 {
                return n1.cmp(&n2);
            }
            return mul_u128_wide(n1, d2).cmp(&mul_u128_wide(n2, d1));
        }
        self.numerator
            .mul(&other.denominator)
            .cmp(&other.numerator.mul(&self.denominator))
    }
    /// The smaller of two amounts.
    #[inline]
    #[must_use]
    pub fn min(&self, other: &Self) -> Self {
        if self.cmp(other) == Ordering::Greater {
            other.clone()
        } else {
            self.clone()
        }
    }
    /// The difference, or zero where the other is larger.
    #[inline]
    #[must_use]
    pub fn saturating_sub(&self, other: &Self) -> Self {
        self.sub(other).unwrap_or_else(|| Self::integer(0))
    }
}

/// An exact signed difference, with a single representation of zero.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SignedFraction {
    /// Whether the value is below zero.
    pub negative: bool,
    /// Absolute value.
    pub magnitude: Fraction,
}

impl SignedFraction {
    /// The same amount as a fraction with a sign.
    #[must_use]
    pub fn from_rational(value: &ExactRatio) -> Self {
        Self {
            negative: value.is_negative(),
            magnitude: Fraction::from_magnitude(value),
        }
    }
    /// The sum.
    #[must_use]
    pub fn add(&self, other: &Self) -> Self {
        match (self.negative, other.negative) {
            (false, false) => {
                Self::difference(&self.magnitude.add(&other.magnitude), &Fraction::integer(0))
            }
            (true, true) => {
                Self::difference(&Fraction::integer(0), &self.magnitude.add(&other.magnitude))
            }
            (false, true) => Self::difference(&self.magnitude, &other.magnitude),
            (true, false) => Self::difference(&other.magnitude, &self.magnitude),
        }
    }
    /// What the first has above the second, negative where it has less.
    ///
    /// # Panics
    /// Panics at a denominator of zero.
    #[must_use]
    pub fn difference(a: &Fraction, b: &Fraction) -> Self {
        if let Some(magnitude) = a.sub(b) {
            Self {
                negative: false,
                magnitude,
            }
        } else {
            Self {
                negative: true,
                magnitude: b.sub(a).expect("ordered"),
            }
        }
    }
    /// Whether it is above zero.
    #[inline]
    #[must_use]
    pub fn positive(&self) -> bool {
        !self.negative && self.magnitude.numerator != Big::default()
    }
    /// The order of two amounts.
    #[expect(
        clippy::should_implement_trait,
        reason = "the order of amounts takes references and is called by name"
    )]
    #[must_use]
    pub fn cmp(&self, other: &Self) -> Ordering {
        match (self.negative, other.negative) {
            (true, false) => Ordering::Less,
            (false, true) => Ordering::Greater,
            (true, true) => other.magnitude.cmp(&self.magnitude),
            (false, false) => self.magnitude.cmp(&other.magnitude),
        }
    }
}

/// The same amount as an exact ratio.
#[must_use]
pub fn as_rational(value: &Fraction) -> ExactRatio {
    value.to_exact_ratio()
}

/// The product of the numerators over the product of the denominators.
///
/// # Panics
/// Panics at a denominator of zero.
#[must_use]
pub fn amount(n: &[u128], d: &[u128]) -> Fraction {
    // Guard zero denominator factors before any zero-numerator shortcut.
    assert!(!d.contains(&0), "zero denominator");
    if n.contains(&0) {
        return Fraction::integer(0);
    }
    let mut num = 1_u128;
    let mut den = 1_u128;
    let mut fits = true;
    for &factor in n {
        if let Some(next) = num.checked_mul(factor) {
            num = next;
        } else {
            fits = false;
            break;
        }
    }
    if fits {
        for &factor in d {
            if let Some(next) = den.checked_mul(factor) {
                den = next;
            } else {
                fits = false;
                break;
            }
        }
    }
    if fits {
        Fraction::ratio(num, den)
    } else {
        Fraction::new(crate::bigint::product(n), crate::bigint::product(d))
    }
}

#[cfg(test)]
mod tests {
    use super::{Big, Fraction, gcd_u128};
    use ck_sim::exact_ratio::ExactRatio;

    #[test]
    fn fraction_fast_paths_and_big_fallback_match_exact_ratio() {
        let pairs: &[(u128, u128)] = &[
            (0, 1),
            (1, 1),
            (7, 1),
            (1, 2),
            (5, 6),
            (7, 12),
            (11, 18),
            (13, 35),
            (1_000_000_007, 1_000_000_009),
            (u128::from(u64::MAX), 3),
            (u128::MAX - 1, 2),
            (u128::MAX, 1),
            (1, u128::MAX),
        ];
        let items: Vec<(Fraction, ExactRatio)> = pairs
            .iter()
            .map(|&(n, d)| (Fraction::ratio(n, d), ExactRatio::from_unsigned(n, d)))
            .collect();
        for (a, ea) in &items {
            assert_eq!(a.to_exact_ratio(), *ea);
            for (b, eb) in &items {
                let sum = a.add(b);
                assert_eq!(sum.to_exact_ratio(), ea + eb);
                if let (Some(n), Some(d)) = (sum.numerator.to_u128(), sum.denominator.to_u128()) {
                    assert_eq!(gcd_u128(n, d), 1);
                }
                let diff = a.sub(b);
                if ea >= eb {
                    let diff = diff.expect("a >= b");
                    assert_eq!(diff.to_exact_ratio(), ea - eb);
                    if let (Some(n), Some(d)) =
                        (diff.numerator.to_u128(), diff.denominator.to_u128())
                    {
                        assert_eq!(gcd_u128(n, d), 1);
                    }
                } else {
                    assert!(diff.is_none());
                }
                let prod = a.mul(b);
                assert_eq!(prod.to_exact_ratio(), ea * eb);
                if let (Some(n), Some(d)) = (prod.numerator.to_u128(), prod.denominator.to_u128()) {
                    assert_eq!(gcd_u128(n, d), 1);
                }
                if !eb.is_zero() {
                    let quot = a.div(b);
                    assert_eq!(quot.to_exact_ratio(), ea / eb);
                    if let (Some(n), Some(d)) =
                        (quot.numerator.to_u128(), quot.denominator.to_u128())
                    {
                        assert_eq!(gcd_u128(n, d), 1);
                    }
                }
            }
        }
        // Explicitly exercise > u128 overflow fallback in add/sub/mul/div.
        let huge = Fraction::new(Big::new(u128::MAX).mul(&Big::new(3)), Big::new(2));
        let half = Fraction::ratio(1, 2);
        assert_eq!(
            huge.add(&half).to_exact_ratio(),
            huge.to_exact_ratio() + half.to_exact_ratio()
        );
        assert_eq!(
            huge.sub(&half).expect("huge > half").to_exact_ratio(),
            huge.to_exact_ratio() - half.to_exact_ratio()
        );
        assert_eq!(
            huge.mul(&half).to_exact_ratio(),
            huge.to_exact_ratio() * half.to_exact_ratio()
        );
        assert_eq!(
            huge.div(&half).to_exact_ratio(),
            huge.to_exact_ratio() / half.to_exact_ratio()
        );
    }
}
