//! Exact arithmetic for forecast quantities and signed values.

use super::{Big, BigInt, ExactRatio, Ordering};

pub(crate) fn gcd_u128(mut a: u128, mut b: u128) -> u128 {
    if a == 0 {
        return b;
    }
    if b == 0 {
        return a;
    }
    while a > u128::from(u64::MAX) || b > u128::from(u64::MAX) {
        (a, b) = (b, a % b);
        if b == 0 {
            return a;
        }
    }
    let (mut x, mut y) = (u64::try_from(a).unwrap_or(0), u64::try_from(b).unwrap_or(0));
    while y != 0 {
        (x, y) = (y, x % y);
    }
    u128::from(x)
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
    pub(crate) fn positive(&self) -> bool {
        !self.numerator.is_zero()
    }
    #[expect(
        clippy::needless_pass_by_value,
        reason = "Callers construct these integers for reduction and hand ownership to the fraction."
    )]
    pub(crate) fn new(numerator: Big, denominator: Big) -> Self {
        assert!(!denominator.is_zero(), "zero denominator");
        if numerator.is_zero() {
            return Self::integer(0);
        }
        // Most quantities fit 128 bits, where reduction avoids heap allocation altogether.
        if let (Some(n), Some(d)) = (numerator.to_u128(), denominator.to_u128()) {
            let g = gcd_u128(n, d);
            return Self {
                numerator: Big::new(n / g),
                denominator: Big::new(d / g),
            };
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

    pub(crate) fn integer(n: u128) -> Self {
        Self {
            numerator: Big::new(n),
            denominator: Big::new(1),
        }
    }
    pub(crate) fn ratio(n: u128, d: u128) -> Self {
        assert_ne!(d, 0, "zero denominator");
        if n == 0 {
            return Self::integer(0);
        }
        let g = gcd_u128(n, d);
        Self {
            numerator: Big::new(n / g),
            denominator: Big::new(d / g),
        }
    }
    pub(crate) fn add(&self, other: &Self) -> Self {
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
            let g = gcd_u128(d1, d2);
            let (d1_g, d2_g) = (d1 / g, d2 / g);
            if let (Some(a), Some(b), Some(den)) = (
                n1.checked_mul(d2_g),
                n2.checked_mul(d1_g),
                d1_g.checked_mul(d2),
            ) && let Some(num) = a.checked_add(b)
            {
                return Self::ratio(num, den);
            }
        }
        Self::new(
            self.numerator
                .mul(&other.denominator)
                .add(&other.numerator.mul(&self.denominator)),
            self.denominator.mul(&other.denominator),
        )
    }
    pub(crate) fn sub(&self, other: &Self) -> Option<Self> {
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
            let g = gcd_u128(d1, d2);
            let (d1_g, d2_g) = (d1 / g, d2 / g);
            if let (Some(a), Some(b), Some(den)) = (
                n1.checked_mul(d2_g),
                n2.checked_mul(d1_g),
                d1_g.checked_mul(d2),
            ) {
                return a.checked_sub(b).map(|num| Self::ratio(num, den));
            }
        }
        self.numerator
            .mul(&other.denominator)
            .sub(&other.numerator.mul(&self.denominator))
            .map(|n| Self::new(n, self.denominator.mul(&other.denominator)))
    }
    /// The whole units, rounded down, if they fit.
    pub(crate) fn whole(&self) -> Option<u128> {
        self.numerator.divmod(&self.denominator).0.to_u128()
    }

    pub(crate) fn mul(&self, other: &Self) -> Self {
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
            let g1 = gcd_u128(n1, d2);
            let g2 = gcd_u128(n2, d1);
            if let (Some(num), Some(den)) = (
                (n1 / g1).checked_mul(n2 / g2),
                (d1 / g2).checked_mul(d2 / g1),
            ) {
                return Self::ratio(num, den);
            }
        }
        Self::new(
            self.numerator.mul(&other.numerator),
            self.denominator.mul(&other.denominator),
        )
    }
    pub(crate) fn div(&self, other: &Self) -> Self {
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
            let g2 = gcd_u128(d2, d1);
            if let (Some(num), Some(den)) = (
                (n1 / g1).checked_mul(d2 / g2),
                (d1 / g2).checked_mul(n2 / g1),
            ) {
                return Self::ratio(num, den);
            }
        }
        Self::new(
            self.numerator.mul(&other.denominator),
            self.denominator.mul(&other.numerator),
        )
    }
    pub(crate) fn cmp(&self, other: &Self) -> Ordering {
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
    pub(crate) fn min(&self, other: &Self) -> Self {
        if self.cmp(other) == Ordering::Greater {
            other.clone()
        } else {
            self.clone()
        }
    }
    pub(super) fn saturating_sub(&self, other: &Self) -> Self {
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
    pub(super) fn from_rational(value: &ExactRatio) -> Self {
        Self {
            negative: value.is_negative(),
            magnitude: Fraction::from_magnitude(value),
        }
    }
    pub(super) fn add(&self, other: &Self) -> Self {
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
    pub(super) fn difference(a: &Fraction, b: &Fraction) -> Self {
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
    pub(super) fn positive(&self) -> bool {
        !self.negative && self.magnitude.numerator != Big::default()
    }
    pub(super) fn cmp(&self, other: &Self) -> Ordering {
        match (self.negative, other.negative) {
            (true, false) => Ordering::Less,
            (false, true) => Ordering::Greater,
            (true, true) => other.magnitude.cmp(&self.magnitude),
            (false, false) => self.magnitude.cmp(&other.magnitude),
        }
    }
}

pub(crate) fn as_rational(value: &Fraction) -> ExactRatio {
    value.to_exact_ratio()
}
