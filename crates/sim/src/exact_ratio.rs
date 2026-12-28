//! Reduced exact fractions with an inline representation for common values.

use std::{
    cmp::Ordering,
    fmt,
    ops::{Add, AddAssign, Div, DivAssign, Mul, MulAssign, Neg, Rem, RemAssign, Sub, SubAssign},
};

use num_bigint::{BigInt, Sign};
use num_integer::Integer;

#[derive(Clone, PartialEq, Eq)]
enum Parts {
    Small(i64, i64),
    Large(Box<(BigInt, BigInt)>),
}

/// An exact fraction in lowest terms, with a positive denominator and canonical zero.
#[derive(Clone, PartialEq, Eq)]
pub struct ExactRatio(Parts);

/// Fast binary Stein GCD for 64-bit integers.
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

/// Fast binary Stein GCD for 128-bit integers, dropping into 64-bit arithmetic once values fit.
#[inline]
fn gcd_u128(mut u: u128, mut v: u128) -> u128 {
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

impl ExactRatio {
    /// The additive identity.
    pub const ZERO: Self = Self(Parts::Small(0, 1));

    /// The multiplicative identity.
    pub const ONE: Self = Self(Parts::Small(1, 1));

    /// Constructs a whole number from a borrowed `BigInt` without cloning when it fits in `i64`.
    #[inline]
    fn from_integer_ref(value: &BigInt) -> Self {
        if let Ok(value) = i64::try_from(value) {
            Self(Parts::Small(value, 1))
        } else {
            Self(Parts::Large(Box::new((value.clone(), BigInt::from(1)))))
        }
    }

    /// Packs already-coprime `(negative, n, d)` with `d > 0` and `n > 0`.
    #[inline]
    fn from_reduced(negative: bool, n: u128, d: u128) -> Self {
        if let Ok(d_i64) = i64::try_from(d) {
            if let Ok(n_i64) = i64::try_from(n) {
                return Self(Parts::Small(if negative { -n_i64 } else { n_i64 }, d_i64));
            }
            if negative && n == u128::from(i64::MIN.unsigned_abs()) {
                return Self(Parts::Small(i64::MIN, d_i64));
            }
        }
        let n_big = BigInt::from(n);
        Self(Parts::Large(Box::new((
            if negative { -n_big } else { n_big },
            BigInt::from(d),
        ))))
    }

    /// Reduces a fraction of arbitrary integers.
    ///
    /// # Panics
    /// Panics if the denominator is zero.
    #[must_use]
    pub fn new(numerator: BigInt, denominator: BigInt) -> Self {
        if let (Ok(n), Ok(d)) = (i128::try_from(&numerator), i128::try_from(&denominator)) {
            return Self::from_signed(n, d);
        }
        Self::reduce_large(numerator, denominator)
    }

    /// Constructs a whole number.
    #[must_use]
    pub fn from_integer(value: BigInt) -> Self {
        if let Ok(value) = i64::try_from(&value) {
            Self(Parts::Small(value, 1))
        } else {
            Self(Parts::Large(Box::new((value, BigInt::from(1)))))
        }
    }

    /// Reduces a fraction of signed integers.
    ///
    /// # Panics
    /// Panics if the denominator is zero.
    #[must_use]
    pub fn from_signed(numerator: i128, denominator: i128) -> Self {
        Self::reduce_words(
            (numerator < 0) ^ (denominator < 0),
            numerator.unsigned_abs(),
            denominator.unsigned_abs(),
        )
    }

    /// Reduces a fraction of nonnegative integers.
    ///
    /// # Panics
    /// Panics if the denominator is zero.
    #[must_use]
    pub fn from_unsigned(numerator: u128, denominator: u128) -> Self {
        Self::reduce_words(false, numerator, denominator)
    }

    fn reduce_words(negative: bool, numerator: u128, denominator: u128) -> Self {
        assert_ne!(denominator, 0, "zero denominator");
        if numerator == 0 {
            return Self::ZERO;
        }
        if denominator == 1 {
            return Self::from_reduced(negative, numerator, 1);
        }
        if numerator == denominator {
            return Self(Parts::Small(if negative { -1 } else { 1 }, 1));
        }
        let (n, d) =
            if let (Ok(n64), Ok(d64)) = (u64::try_from(numerator), u64::try_from(denominator)) {
                let divisor = gcd_u64(n64, d64);
                if divisor == 1 {
                    (numerator, denominator)
                } else {
                    (u128::from(n64 / divisor), u128::from(d64 / divisor))
                }
            } else {
                let divisor = gcd_u128(numerator, denominator);
                if divisor == 1 {
                    (numerator, denominator)
                } else {
                    (numerator / divisor, denominator / divisor)
                }
            };
        Self::from_reduced(negative, n, d)
    }

    fn reduce_large(mut n: BigInt, mut d: BigInt) -> Self {
        assert_ne!(d.sign(), Sign::NoSign, "zero denominator");
        let gcd = n.gcd(&d);
        n /= &gcd;
        d /= gcd;
        if d.sign() == Sign::Minus {
            n = -n;
            d = -d;
        }
        if let (Ok(n), Ok(d)) = (i64::try_from(&n), i64::try_from(&d)) {
            Self(Parts::Small(n, d))
        } else {
            Self(Parts::Large(Box::new((n, d))))
        }
    }

    /// Reads the reduced numerator.
    #[must_use]
    pub fn numer(&self) -> BigInt {
        match &self.0 {
            Parts::Small(n, _) => BigInt::from(*n),
            Parts::Large(parts) => parts.0.clone(),
        }
    }

    /// Reads the positive, reduced denominator.
    #[must_use]
    pub fn denom(&self) -> BigInt {
        match &self.0 {
            Parts::Small(_, d) => BigInt::from(*d),
            Parts::Large(parts) => parts.1.clone(),
        }
    }

    /// Reads the reduced parts if both fit in signed 128-bit integers.
    #[must_use]
    pub fn signed_parts(&self) -> Option<(i128, i128)> {
        match &self.0 {
            Parts::Small(n, d) => Some((i128::from(*n), i128::from(*d))),
            Parts::Large(parts) => Some((
                i128::try_from(&parts.0).ok()?,
                i128::try_from(&parts.1).ok()?,
            )),
        }
    }

    /// Reads the reduced parts if both fit in unsigned 128-bit integers.
    #[must_use]
    pub fn unsigned_parts(&self) -> Option<(u128, u128)> {
        match &self.0 {
            Parts::Small(n, d) => Some((u128::try_from(*n).ok()?, u128::try_from(*d).ok()?)),
            Parts::Large(parts) => Some((
                u128::try_from(&parts.0).ok()?,
                u128::try_from(&parts.1).ok()?,
            )),
        }
    }

    /// Whether this fraction is zero.
    #[must_use]
    pub fn is_zero(&self) -> bool {
        matches!(self.0, Parts::Small(0, 1))
    }

    /// Whether this fraction is negative.
    #[must_use]
    pub fn is_negative(&self) -> bool {
        match &self.0 {
            Parts::Small(n, _) => *n < 0,
            Parts::Large(parts) => parts.0.sign() == Sign::Minus,
        }
    }

    /// Whether this fraction is a whole number.
    #[must_use]
    pub fn is_integer(&self) -> bool {
        match &self.0 {
            Parts::Small(_, d) => *d == 1,
            Parts::Large(parts) => parts.1 == BigInt::from(1),
        }
    }

    /// Converts to a whole number, truncating toward zero.
    #[must_use]
    pub fn to_integer(&self) -> BigInt {
        match &self.0 {
            Parts::Small(n, d) => BigInt::from(n / d),
            Parts::Large(parts) => &parts.0 / &parts.1,
        }
    }

    /// Rounds toward negative infinity.
    #[must_use]
    pub fn floor(&self) -> Self {
        match &self.0 {
            Parts::Small(n, d) => Self::from(n.div_euclid(*d)),
            Parts::Large(parts) => Self::from_integer(parts.0.div_floor(&parts.1)),
        }
    }

    /// Rounds toward positive infinity.
    #[must_use]
    pub fn ceil(&self) -> Self {
        match &self.0 {
            Parts::Small(n, d) => Self::from(n / d + i64::from(n % d > 0)),
            Parts::Large(parts) => Self::from_integer(parts.0.div_ceil(&parts.1)),
        }
    }

    /// Rounds to the nearest integer, rounding ties away from zero.
    #[must_use]
    pub fn round(&self) -> Self {
        match &self.0 {
            Parts::Small(n, d) => {
                let remainder = i128::from(n % d).abs();
                let away = i64::from(remainder * 2 >= i128::from(*d));
                Self::from(n / d + away * n.signum())
            }
            Parts::Large(parts) => {
                let (whole, remainder) = parts.0.div_rem(&parts.1);
                if remainder.magnitude() << 1_usize >= *parts.1.magnitude() {
                    Self::from_integer(
                        whole
                            + if remainder.sign() == Sign::Minus {
                                -1
                            } else {
                                1
                            },
                    )
                } else {
                    Self::from_integer(whole)
                }
            }
        }
    }

    /// Rounds toward zero.
    #[must_use]
    pub fn trunc(&self) -> Self {
        match &self.0 {
            Parts::Small(n, d) => Self::from(n / d),
            Parts::Large(parts) => Self::from_integer(&parts.0 / &parts.1),
        }
    }

    /// Returns the fractional part left by truncation toward zero.
    #[must_use]
    pub fn fract(&self) -> Self {
        match &self.0 {
            Parts::Small(n, d) => Self::from_signed(i128::from(n % d), i128::from(*d)),
            Parts::Large(parts) => Self::new(&parts.0 % &parts.1, parts.1.clone()),
        }
    }

    #[inline]
    fn mul_small(an: i64, ad: i64, bn: i64, bd: i64) -> Self {
        if an == 0 || bn == 0 {
            return Self::ZERO;
        }
        let neg = (an < 0) ^ (bn < 0);
        let (ua, ub, uc, ud) = (
            an.unsigned_abs(),
            ad.unsigned_abs(),
            bn.unsigned_abs(),
            bd.unsigned_abs(),
        );
        let g1 = gcd_u64(ua, ud);
        let g2 = gcd_u64(uc, ub);
        let num = u128::from(ua / g1) * u128::from(uc / g2);
        let den = u128::from(ub / g2) * u128::from(ud / g1);
        Self::from_reduced(neg, num, den)
    }

    #[inline]
    fn div_small(an: i64, ad: i64, bn: i64, bd: i64) -> Self {
        assert_ne!(bn, 0, "zero denominator");
        if an == 0 {
            return Self::ZERO;
        }
        let neg = (an < 0) ^ (bn < 0);
        let (ua, ub, uc, ud) = (
            an.unsigned_abs(),
            ad.unsigned_abs(),
            bn.unsigned_abs(),
            bd.unsigned_abs(),
        );
        let g1 = gcd_u64(ua, uc);
        let g2 = gcd_u64(ub, ud);
        let num = u128::from(ua / g1) * u128::from(ud / g2);
        let den = u128::from(ub / g2) * u128::from(uc / g1);
        Self::from_reduced(neg, num, den)
    }

    #[inline]
    fn add_sub_small(
        &self,
        other: &Self,
        an: i64,
        ad: i64,
        bn: i64,
        bd: i64,
        is_add: bool,
    ) -> Option<Self> {
        if bn == 0 {
            return Some(self.clone());
        }
        if an == 0 {
            return Some(if is_add { other.clone() } else { -other });
        }
        if ad == bd {
            let num = if is_add {
                i128::from(an) + i128::from(bn)
            } else {
                i128::from(an) - i128::from(bn)
            };
            if num == 0 {
                return Some(Self::ZERO);
            }
            let neg = num < 0;
            let un = num.unsigned_abs();
            if ad == 1 {
                return Some(Self::from_reduced(neg, un, 1));
            }
            let ub = ad.unsigned_abs();
            let rem = if let Ok(un64) = u64::try_from(un) {
                un64 % ub
            } else {
                u64::try_from(un % u128::from(ub)).expect("remainder fits in u64")
            };
            let gcd = gcd_u64(rem, ub);
            if gcd == 1 {
                return Some(Self::from_reduced(neg, un, u128::from(ub)));
            }
            let n_red = if let Ok(un64) = u64::try_from(un) {
                u128::from(un64 / gcd)
            } else {
                un / u128::from(gcd)
            };
            return Some(Self::from_reduced(neg, n_red, u128::from(ub / gcd)));
        }
        let (ub, ud) = (ad.unsigned_abs(), bd.unsigned_abs());
        let gcd = gcd_u64(ub, ud);
        let (b_red, d_red) = (ub / gcd, ud / gcd);
        let lhs = i128::from(an) * i128::from(d_red);
        let rhs = i128::from(bn) * i128::from(b_red);
        let num = if is_add {
            lhs.checked_add(rhs)?
        } else {
            lhs.checked_sub(rhs)?
        };
        if num == 0 {
            return Some(Self::ZERO);
        }
        let neg = num < 0;
        let un = num.unsigned_abs();
        let den_no_g = u128::from(b_red) * u128::from(d_red);
        if gcd == 1 {
            return Some(Self::from_reduced(neg, un, den_no_g));
        }
        let rem = if let Ok(un64) = u64::try_from(un) {
            un64 % gcd
        } else {
            u64::try_from(un % u128::from(gcd)).expect("remainder fits in u64")
        };
        let g2 = gcd_u64(rem, gcd);
        let n_red = if g2 == 1 {
            un
        } else if let Ok(un64) = u64::try_from(un) {
            u128::from(un64 / g2)
        } else {
            un / u128::from(g2)
        };
        let den = den_no_g * u128::from(gcd / g2);
        Some(Self::from_reduced(neg, n_red, den))
    }

    fn binary(&self, other: &Self, operation: Operation) -> Self {
        if let (Parts::Small(a, b), Parts::Small(c, d)) = (&self.0, &other.0) {
            let (a, b, c, d) = (*a, *b, *c, *d);
            match operation {
                Operation::Mul => return Self::mul_small(a, b, c, d),
                Operation::Div => return Self::div_small(a, b, c, d),
                Operation::Add => {
                    if let Some(result) = self.add_sub_small(other, a, b, c, d, true) {
                        return result;
                    }
                }
                Operation::Sub => {
                    if let Some(result) = self.add_sub_small(other, a, b, c, d, false) {
                        return result;
                    }
                }
                Operation::Rem => {
                    let (a, b, c, d) = (i128::from(a), i128::from(b), i128::from(c), i128::from(d));
                    return Self::from_signed(a * d % (c * b), b * d);
                }
            }
        }
        self.binary_large(other, operation)
    }

    #[cold]
    fn binary_large(&self, other: &Self, operation: Operation) -> Self {
        let (a, b, c, d) = (self.numer(), self.denom(), other.numer(), other.denom());
        let (numerator, denominator) = match operation {
            Operation::Add => (a * &d + c * &b, b * d),
            Operation::Sub => (a * &d - c * &b, b * d),
            Operation::Mul => (a * c, b * d),
            Operation::Div => (a * d, b * c),
            Operation::Rem => (a * &d % (c * &b), b * d),
        };
        Self::new(numerator, denominator)
    }
}

impl Default for ExactRatio {
    fn default() -> Self {
        Self::ZERO
    }
}

impl Ord for ExactRatio {
    fn cmp(&self, other: &Self) -> Ordering {
        match (&self.0, &other.0) {
            (Parts::Small(a, b), Parts::Small(c, d)) => {
                (i128::from(*a) * i128::from(*d)).cmp(&(i128::from(*c) * i128::from(*b)))
            }
            _ => (self.numer() * other.denom()).cmp(&(other.numer() * self.denom())),
        }
    }
}

impl PartialOrd for ExactRatio {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl fmt::Debug for ExactRatio {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Preserve the derived Ratio debug format in existing diagnostics.
        f.debug_struct("Ratio")
            .field("numer", &self.numer())
            .field("denom", &self.denom())
            .finish()
    }
}

impl fmt::Display for ExactRatio {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fn parts<T: fmt::Display>(
            f: &mut fmt::Formatter<'_>,
            n: &T,
            d: &T,
            integer: bool,
        ) -> fmt::Result {
            let display = if integer {
                format!("{n}")
            } else {
                format!("{n}/{d}")
            };
            if let Some(magnitude) = display.strip_prefix('-') {
                f.pad_integral(false, "", magnitude)
            } else {
                f.pad_integral(true, "", &display)
            }
        }
        match &self.0 {
            Parts::Small(n, d) => parts(f, n, d, *d == 1),
            Parts::Large(value) => parts(f, &value.0, &value.1, self.is_integer()),
        }
    }
}

impl Neg for &ExactRatio {
    type Output = ExactRatio;

    fn neg(self) -> Self::Output {
        match &self.0 {
            Parts::Small(n, d) => {
                if let Some(neg) = n.checked_neg() {
                    ExactRatio(Parts::Small(neg, *d))
                } else {
                    ExactRatio::from_reduced(
                        false,
                        u128::from(n.unsigned_abs()),
                        u128::from(d.unsigned_abs()),
                    )
                }
            }
            Parts::Large(value) => ExactRatio::new(-&value.0, value.1.clone()),
        }
    }
}

impl Neg for ExactRatio {
    type Output = Self;

    fn neg(self) -> Self {
        -&self
    }
}

macro_rules! whole_numbers {
    ($($kind:ty),* $(,)?) => {$(
        impl From<$kind> for ExactRatio {
            fn from(value: $kind) -> Self {
                if let Ok(value) = i64::try_from(i128::from(value)) {
                    Self(Parts::Small(value, 1))
                } else {
                    Self::from_integer(BigInt::from(value))
                }
            }
        }
    )*};
}

whole_numbers!(i8, i16, i32, i64, i128, u8, u16, u32, u64);

impl From<u128> for ExactRatio {
    fn from(value: u128) -> Self {
        Self::from_unsigned(value, 1)
    }
}

#[derive(Clone, Copy)]
enum Operation {
    Add,
    Sub,
    Mul,
    Div,
    Rem,
}

macro_rules! arithmetic {
    ($trait:ident, $method:ident, $assign:ident, $assign_method:ident) => {
        impl $trait<&ExactRatio> for &ExactRatio {
            type Output = ExactRatio;

            fn $method(self, rhs: &ExactRatio) -> Self::Output {
                self.binary(rhs, Operation::$trait)
            }
        }

        impl $trait<ExactRatio> for &ExactRatio {
            type Output = ExactRatio;
            fn $method(self, rhs: ExactRatio) -> Self::Output {
                self.$method(&rhs)
            }
        }

        impl $trait<&ExactRatio> for ExactRatio {
            type Output = ExactRatio;
            fn $method(self, rhs: &ExactRatio) -> Self::Output {
                (&self).$method(rhs)
            }
        }

        impl $trait<ExactRatio> for ExactRatio {
            type Output = ExactRatio;
            fn $method(self, rhs: ExactRatio) -> Self::Output {
                (&self).$method(&rhs)
            }
        }

        impl $assign<&ExactRatio> for ExactRatio {
            fn $assign_method(&mut self, rhs: &ExactRatio) {
                *self = (&*self).$method(rhs);
            }
        }

        impl $assign<ExactRatio> for ExactRatio {
            fn $assign_method(&mut self, rhs: ExactRatio) {
                self.$assign_method(&rhs);
            }
        }

        impl $trait<BigInt> for &ExactRatio {
            type Output = ExactRatio;
            fn $method(self, rhs: BigInt) -> Self::Output {
                self.$method(ExactRatio::from_integer(rhs))
            }
        }

        impl $trait<BigInt> for ExactRatio {
            type Output = ExactRatio;
            fn $method(self, rhs: BigInt) -> Self::Output {
                (&self).$method(rhs)
            }
        }

        impl $trait<&BigInt> for &ExactRatio {
            type Output = ExactRatio;
            fn $method(self, rhs: &BigInt) -> Self::Output {
                self.$method(ExactRatio::from_integer_ref(rhs))
            }
        }

        impl $trait<&BigInt> for ExactRatio {
            type Output = ExactRatio;
            fn $method(self, rhs: &BigInt) -> Self::Output {
                (&self).$method(ExactRatio::from_integer_ref(rhs))
            }
        }

        impl $assign<BigInt> for ExactRatio {
            fn $assign_method(&mut self, rhs: BigInt) {
                self.$assign_method(ExactRatio::from_integer(rhs));
            }
        }
    };
}

arithmetic!(Add, add, AddAssign, add_assign);
arithmetic!(Sub, sub, SubAssign, sub_assign);
arithmetic!(Mul, mul, MulAssign, mul_assign);
arithmetic!(Div, div, DivAssign, div_assign);
arithmetic!(Rem, rem, RemAssign, rem_assign);

impl std::iter::Sum for ExactRatio {
    fn sum<I: Iterator<Item = Self>>(values: I) -> Self {
        values.fold(Self::ZERO, Add::add)
    }
}

impl<'a> std::iter::Sum<&'a Self> for ExactRatio {
    fn sum<I: Iterator<Item = &'a Self>>(values: I) -> Self {
        values.fold(Self::ZERO, Add::add)
    }
}

#[cfg(test)]
mod tests {
    use super::{ExactRatio, Parts};
    use num_bigint::BigInt;
    use num_rational::BigRational;

    fn reference(n: i128, d: i128) -> BigRational {
        BigRational::new(n.into(), d.into())
    }

    fn check(value: &ExactRatio, expected: &BigRational) {
        assert_eq!(&value.numer(), expected.numer());
        assert_eq!(&value.denom(), expected.denom());
        let fits =
            i64::try_from(expected.numer()).is_ok() && i64::try_from(expected.denom()).is_ok();
        assert_eq!(matches!(value.0, Parts::Small(..)), fits);
    }

    #[test]
    fn reduced_values_determine_storage() {
        let max = i128::from(i64::MAX);
        for (n, d) in [
            (max, 1),
            (max + 1, 1),
            (1, max),
            (1, max + 1),
            (-max - 1, 1),
            (-max - 2, 1),
            (2, 4),
            (0, 7),
            (2, -4),
            (i128::MIN, i128::MIN),
            (i128::MIN, -1),
        ] {
            check(&ExactRatio::from_signed(n, d), &reference(n, d));
        }
        let a = ExactRatio::from(i64::MAX);
        let b = ExactRatio::from_signed(max, max - 1);
        let c = ExactRatio::from_signed(max - 2, max - 1);
        check(&(&a + ExactRatio::ONE), &reference(max + 1, 1));
        check(&(&b + &c), &reference(2, 1));
        let product = &a * &a;
        check(&product, &reference(max * max, 1));
        check(&(&product / &a), &reference(max, 1));

        // A reduction with both parts wider than the checked working still contracts.
        let beyond = BigInt::from(1) << 200_usize;
        check(&ExactRatio::new(&beyond * 3, &beyond * 6), &reference(1, 2));
    }

    #[test]
    fn operations_match_the_unbounded_reference() {
        let max = i128::from(i64::MAX);
        let values = [
            (0, 1),
            (-1, 2),
            (1, 2),
            (-4, 3),
            (4, 3),
            (5, 3),
            (-5, 3),
            (max, 2),
            (-max - 1, 3),
            (max + 1, 3),
            (2, max),
            (3, max + 1),
            (i128::MAX, 2),
            (i128::MIN, 3),
        ];
        for (n, d) in values {
            let a = ExactRatio::from_signed(n, d);
            let ra = reference(n, d);
            check(&(-&a), &(-&ra));
            check(&a.floor(), &ra.floor());
            check(&a.ceil(), &ra.ceil());
            check(&a.round(), &ra.round());
            check(&a.trunc(), &ra.trunc());
            check(&a.fract(), &ra.fract().reduced());
            assert_eq!(a.to_integer(), ra.to_integer());
            assert_eq!(a.is_integer(), ra.is_integer());
            check(&ExactRatio::from_integer(a.to_integer()), &ra.trunc());
            assert_eq!(format!("{a:+010}"), format!("{ra:+010}"));
            assert_eq!(format!("{a:?}"), format!("{ra:?}"));
            for (n, d) in values {
                let b = ExactRatio::from_signed(n, d);
                let rb = reference(n, d);
                assert_eq!(a.cmp(&b), ra.cmp(&rb));
                assert_eq!(a == b, ra == rb);
                check(&(&a + &b), &(&ra + &rb));
                check(&(&a - &b), &(&ra - &rb));
                check(&(&a * &b), &(&ra * &rb));
                if !b.is_zero() {
                    check(&(&a / &b), &(&ra / &rb));
                    check(&(&a % &b), &(&ra % &rb));
                }
            }
        }
    }

    #[test]
    fn seeded_mixed_operations_match_at_every_step() {
        let mut state = 0x34cf_98f3_96a1_ccfe_u64;
        let mut value = ExactRatio::ONE;
        let mut expected = reference(1, 1);
        for _ in 0..192 {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            let n = i128::from(state & 0x0000_ffff_ffff_ffff) + 1;
            let d = i128::from((state >> 31) | 1);
            let rhs = ExactRatio::from_signed(n, d);
            let other = reference(n, d);
            match state & 7 {
                0 => {
                    value += &rhs;
                    expected += &other;
                }
                1 => {
                    value -= &rhs;
                    expected -= &other;
                }
                2 | 3 => {
                    value *= &rhs;
                    expected *= &other;
                }
                4 | 5 => {
                    value /= &rhs;
                    expected /= &other;
                }
                6 => {
                    value %= &rhs;
                    expected %= &other;
                }
                _ => {
                    value = -value;
                    expected = -expected;
                }
            }
            check(&value, &expected);
        }
    }

    #[test]
    fn small_fast_paths_handle_extremes_and_common_factors() {
        let min64 = i128::from(i64::MIN);
        let max64 = i128::from(i64::MAX);
        // i64::MIN negation promotes cleanly to Parts::Large without overflow.
        let neg_min64 = -&ExactRatio::from(i64::MIN);
        check(&neg_min64, &reference(-min64, 1));
        // Actual i128::MIN / i128::MAX boundaries, zero numerators, and negative denominators.
        let min128 = ExactRatio::from_signed(i128::MIN, 1);
        let max128 = ExactRatio::from_signed(i128::MAX, 1);
        check(&min128, &reference(i128::MIN, 1));
        check(&max128, &reference(i128::MAX, 1));
        check(&(-&min128), &(-reference(i128::MIN, 1)));
        check(&(-&max128), &(-reference(i128::MAX, 1)));
        check(
            &(&min128 + &max128),
            &(reference(i128::MIN, 1) + reference(i128::MAX, 1)),
        );
        check(
            &(&max128 - &min128),
            &(reference(i128::MAX, 1) - reference(i128::MIN, 1)),
        );
        check(
            &ExactRatio::from_signed(i128::MIN, -2),
            &reference(i128::MIN, -2),
        );
        check(
            &ExactRatio::from_signed(i128::MAX, -1),
            &reference(i128::MAX, -1),
        );
        check(&ExactRatio::from_signed(0, -7), &reference(0, -7));
        check(
            &ExactRatio::from_signed(0, i128::MIN),
            &reference(0, i128::MIN),
        );
        check(&(-&ExactRatio::ZERO), &reference(0, 1));
        check(&ExactRatio::from_signed(12, -18), &reference(12, -18));
        check(&ExactRatio::from_signed(-12, -18), &reference(-12, -18));
        check(
            &(&ExactRatio::ZERO * &ExactRatio::from_signed(12, -18)),
            &reference(0, 1),
        );
        check(
            &(&ExactRatio::ZERO / &ExactRatio::from_signed(12, -18)),
            &reference(0, 1),
        );
        // Cross-canceling Mul/Div keep reduced results inline when factors cancel.
        let left = ExactRatio::from_signed(3 * 7 * 1_000_003, 5 * 11 * 1_000_033);
        let right = ExactRatio::from_signed(5 * 1_000_033, 7 * 1_000_003);
        check(
            &(&left * &right),
            &(reference(3 * 7 * 1_000_003, 5 * 11 * 1_000_033)
                * reference(5 * 1_000_033, 7 * 1_000_003)),
        );
        check(
            &(&left / &right),
            &(reference(3 * 7 * 1_000_003, 5 * 11 * 1_000_033)
                / reference(5 * 1_000_033, 7 * 1_000_003)),
        );
        // Add/Sub with shared denominator factor g > 1 and with coprime denominators g == 1.
        let first = ExactRatio::from_signed(min64, 12);
        let second = ExactRatio::from_signed(max64, 18);
        check(
            &(&first + &second),
            &(reference(min64, 12) + reference(max64, 18)),
        );
        check(
            &(&first - &second),
            &(reference(min64, 12) - reference(max64, 18)),
        );
        let near_max = ExactRatio::from_signed(max64 - 1, max64);
        let next_max = ExactRatio::from_signed(max64 - 2, max64 - 1);
        check(
            &(&near_max + &next_max),
            &(reference(max64 - 1, max64) + reference(max64 - 2, max64 - 1)),
        );
        check(
            &(&near_max - &next_max),
            &(reference(max64 - 1, max64) - reference(max64 - 2, max64 - 1)),
        );
    }

    #[test]
    #[should_panic(expected = "zero denominator")]
    fn div_small_zero_by_zero_panics() {
        let _ = ExactRatio::ZERO / ExactRatio::ZERO;
    }

    #[test]
    #[should_panic(expected = "zero denominator")]
    fn div_small_one_by_zero_panics() {
        let _ = ExactRatio::ONE / ExactRatio::ZERO;
    }
}
