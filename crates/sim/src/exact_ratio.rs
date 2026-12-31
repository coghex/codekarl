//! Reduced exact fractions with an inline representation for common values.

use std::{
    cmp::Ordering,
    fmt,
    num::NonZeroI64,
    ops::{Add, AddAssign, Div, DivAssign, Mul, MulAssign, Neg, Rem, RemAssign, Sub, SubAssign},
};

use num_bigint::{BigInt, Sign};
use num_integer::Integer;

const ONE_DENOM: NonZeroI64 = NonZeroI64::new(1).unwrap();

#[derive(Clone, PartialEq, Eq)]
enum LargeParts {
    /// Reduced `(n, d)` with `d > 0`, `gcd(|n|, d) == 1`, outside `Parts::Small`.
    Word(i128, u128),
    /// Reduced `(n, d)` with `d > 0`, `gcd(|n|, d) == 1`, outside `Word`.
    Big(BigInt, BigInt),
}

#[derive(Clone, PartialEq, Eq)]
enum Parts {
    Small(i64, NonZeroI64),
    Large(Box<LargeParts>),
}

/// Exact 256-bit product `(hi, lo)` of two `u128` values, never overflowing.
#[inline]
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

/// Divides out `gcd(a, b)` when both operands are greater than 1.
#[inline]
fn cancel_u128(a: u128, b: u128) -> (u128, u128) {
    if a == 1 || b == 1 {
        return (a, b);
    }
    let g = gcd_u128(a, b);
    if g == 1 { (a, b) } else { (a / g, b / g) }
}

impl ExactRatio {
    /// The additive identity.
    pub const ZERO: Self = Self(Parts::Small(0, ONE_DENOM));

    /// The multiplicative identity.
    pub const ONE: Self = Self(Parts::Small(1, ONE_DENOM));

    /// Constructs a whole number from a borrowed `BigInt` without cloning when it fits inline or in `i128`.
    #[inline]
    fn from_integer_ref(value: &BigInt) -> Self {
        if let Ok(value) = i64::try_from(value) {
            Self(Parts::Small(value, ONE_DENOM))
        } else if let Ok(value) = i128::try_from(value) {
            Self(Parts::Large(Box::new(LargeParts::Word(value, 1))))
        } else {
            Self(Parts::Large(Box::new(LargeParts::Big(
                value.clone(),
                BigInt::from(1),
            ))))
        }
    }

    /// Packs already-coprime `(negative, n, d)` with `d > 0` and `n > 0`.
    #[inline]
    fn from_reduced(negative: bool, n: u128, d: u128) -> Self {
        if let Ok(d_i64) = i64::try_from(d)
            && let Some(d_nz) = NonZeroI64::new(d_i64)
        {
            if let Ok(n_i64) = i64::try_from(n) {
                return Self(Parts::Small(if negative { -n_i64 } else { n_i64 }, d_nz));
            }
            if negative && n == u128::from(i64::MIN.unsigned_abs()) {
                return Self(Parts::Small(i64::MIN, d_nz));
            }
        }
        Self::from_reduced_large(negative, n, d)
    }

    #[cold]
    fn from_reduced_large(negative: bool, n: u128, d: u128) -> Self {
        if let Ok(n_i128) = i128::try_from(n) {
            return Self(Parts::Large(Box::new(LargeParts::Word(
                if negative { -n_i128 } else { n_i128 },
                d,
            ))));
        }
        if negative && n == i128::MIN.unsigned_abs() {
            return Self(Parts::Large(Box::new(LargeParts::Word(i128::MIN, d))));
        }
        let n_big = BigInt::from(n);
        Self(Parts::Large(Box::new(LargeParts::Big(
            if negative { -n_big } else { n_big },
            BigInt::from(d),
        ))))
    }

    #[inline]
    fn word_parts(&self) -> Option<(i128, u128)> {
        match &self.0 {
            Parts::Small(n, d) => Some((i128::from(*n), d.get().cast_unsigned().into())),
            Parts::Large(parts) => match &**parts {
                LargeParts::Word(n, d) => Some((*n, *d)),
                LargeParts::Big(..) => None,
            },
        }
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
            Self(Parts::Small(value, ONE_DENOM))
        } else if let Ok(value) = i128::try_from(&value) {
            Self(Parts::Large(Box::new(LargeParts::Word(value, 1))))
        } else {
            Self(Parts::Large(Box::new(LargeParts::Big(
                value,
                BigInt::from(1),
            ))))
        }
    }

    /// Reduces a fraction of signed integers.
    ///
    /// # Panics
    /// Panics if the denominator is zero.
    #[must_use]
    #[inline]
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
    #[inline]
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
            return Self(Parts::Small(if negative { -1 } else { 1 }, ONE_DENOM));
        }
        if let (Ok(n64), Ok(d64)) = (u64::try_from(numerator), u64::try_from(denominator)) {
            let divisor = gcd_u64(n64, d64);
            let (n, d) = if divisor == 1 {
                (n64, d64)
            } else {
                (n64 / divisor, d64 / divisor)
            };
            if let (Ok(n_i64), Ok(d_i64)) = (i64::try_from(n), i64::try_from(d))
                && let Some(d_nz) = NonZeroI64::new(d_i64)
            {
                return Self(Parts::Small(if negative { -n_i64 } else { n_i64 }, d_nz));
            }
            return Self::from_reduced(negative, u128::from(n), u128::from(d));
        }
        let divisor = gcd_u128(numerator, denominator);
        let (n, d) = if divisor == 1 {
            (numerator, denominator)
        } else {
            (numerator / divisor, denominator / divisor)
        };
        Self::from_reduced(negative, n, d)
    }

    fn reduce_large(mut n: BigInt, mut d: BigInt) -> Self {
        assert_ne!(d.sign(), Sign::NoSign, "zero denominator");
        if n.sign() == Sign::NoSign {
            return Self::ZERO;
        }
        let gcd = n.gcd(&d);
        n /= &gcd;
        d /= gcd;
        if d.sign() == Sign::Minus {
            n = -n;
            d = -d;
        }
        if let (Ok(n_i64), Ok(d_i64)) = (i64::try_from(&n), i64::try_from(&d))
            && let Some(d_nz) = NonZeroI64::new(d_i64)
        {
            Self(Parts::Small(n_i64, d_nz))
        } else if let (Ok(n_i128), Ok(d_u128)) = (i128::try_from(&n), u128::try_from(&d)) {
            Self(Parts::Large(Box::new(LargeParts::Word(n_i128, d_u128))))
        } else {
            Self(Parts::Large(Box::new(LargeParts::Big(n, d))))
        }
    }

    /// Reads the reduced numerator.
    #[must_use]
    pub fn numer(&self) -> BigInt {
        match &self.0 {
            Parts::Small(n, _) => BigInt::from(*n),
            Parts::Large(parts) => match &**parts {
                LargeParts::Word(n, _) => BigInt::from(*n),
                LargeParts::Big(n, _) => n.clone(),
            },
        }
    }

    /// Reads the positive, reduced denominator.
    #[must_use]
    pub fn denom(&self) -> BigInt {
        match &self.0 {
            Parts::Small(_, d) => BigInt::from(d.get()),
            Parts::Large(parts) => match &**parts {
                LargeParts::Word(_, d) => BigInt::from(*d),
                LargeParts::Big(_, d) => d.clone(),
            },
        }
    }

    /// Reads the reduced parts if both fit in signed 128-bit integers.
    #[must_use]
    #[inline]
    pub fn signed_parts(&self) -> Option<(i128, i128)> {
        match &self.0 {
            Parts::Small(n, d) => Some((i128::from(*n), i128::from(d.get()))),
            Parts::Large(parts) => match &**parts {
                LargeParts::Word(n, d) => Some((*n, i128::try_from(*d).ok()?)),
                LargeParts::Big(n, d) => Some((i128::try_from(n).ok()?, i128::try_from(d).ok()?)),
            },
        }
    }

    /// Reads the reduced parts if both fit in unsigned 128-bit integers.
    #[must_use]
    #[inline]
    pub fn unsigned_parts(&self) -> Option<(u128, u128)> {
        match &self.0 {
            Parts::Small(n, d) => Some((u128::try_from(*n).ok()?, d.get().cast_unsigned().into())),
            Parts::Large(parts) => match &**parts {
                LargeParts::Word(n, d) => Some((u128::try_from(*n).ok()?, *d)),
                LargeParts::Big(n, d) => Some((u128::try_from(n).ok()?, u128::try_from(d).ok()?)),
            },
        }
    }

    /// Whether this fraction is zero.
    #[must_use]
    #[inline]
    pub fn is_zero(&self) -> bool {
        matches!(self.0, Parts::Small(0, _))
    }

    /// Whether this fraction is negative.
    #[must_use]
    #[inline]
    pub fn is_negative(&self) -> bool {
        match &self.0 {
            Parts::Small(n, _) => *n < 0,
            Parts::Large(parts) => match &**parts {
                LargeParts::Word(n, _) => *n < 0,
                LargeParts::Big(n, _) => n.sign() == Sign::Minus,
            },
        }
    }

    /// Whether this fraction is a whole number.
    #[must_use]
    #[inline]
    pub fn is_integer(&self) -> bool {
        match &self.0 {
            Parts::Small(_, d) => d.get() == 1,
            Parts::Large(parts) => match &**parts {
                LargeParts::Word(_, d) => *d == 1,
                LargeParts::Big(_, d) => *d == BigInt::from(1),
            },
        }
    }

    /// Converts to a whole number, truncating toward zero.
    #[must_use]
    pub fn to_integer(&self) -> BigInt {
        match &self.0 {
            Parts::Small(n, d) => BigInt::from(n / d.get()),
            Parts::Large(parts) => match &**parts {
                LargeParts::Word(n, d) => {
                    let q = n.unsigned_abs() / *d;
                    if *n < 0 {
                        -BigInt::from(q)
                    } else {
                        BigInt::from(q)
                    }
                }
                LargeParts::Big(n, d) => n / d,
            },
        }
    }

    /// Rounds toward negative infinity.
    #[must_use]
    pub fn floor(&self) -> Self {
        match &self.0 {
            Parts::Small(n, d) => Self::from(n.div_euclid(d.get())),
            Parts::Large(parts) => match &**parts {
                LargeParts::Word(n, d) => {
                    let un = n.unsigned_abs();
                    let q = un / *d;
                    let r = un % *d;
                    if *n >= 0 {
                        if q == 0 {
                            Self::ZERO
                        } else {
                            Self::from_reduced(false, q, 1)
                        }
                    } else {
                        let mag = q + u128::from(r != 0);
                        Self::from_reduced(true, mag, 1)
                    }
                }
                LargeParts::Big(n, d) => Self::from_integer(n.div_floor(d)),
            },
        }
    }

    /// Rounds toward positive infinity.
    #[must_use]
    pub fn ceil(&self) -> Self {
        match &self.0 {
            Parts::Small(n, d) => {
                let d = d.get();
                Self::from(n / d + i64::from(n % d > 0))
            }
            Parts::Large(parts) => match &**parts {
                LargeParts::Word(n, d) => {
                    let un = n.unsigned_abs();
                    let q = un / *d;
                    let r = un % *d;
                    if *n > 0 {
                        let mag = q + u128::from(r != 0);
                        Self::from_reduced(false, mag, 1)
                    } else if q == 0 {
                        Self::ZERO
                    } else {
                        Self::from_reduced(true, q, 1)
                    }
                }
                LargeParts::Big(n, d) => Self::from_integer(n.div_ceil(d)),
            },
        }
    }

    /// Rounds to the nearest integer, rounding ties away from zero.
    #[must_use]
    pub fn round(&self) -> Self {
        match &self.0 {
            Parts::Small(n, d) => {
                let d = d.get();
                let remainder = i128::from(n % d).abs();
                let away = i64::from(remainder * 2 >= i128::from(d));
                Self::from(n / d + away * n.signum())
            }
            Parts::Large(parts) => match &**parts {
                LargeParts::Word(n, d) => {
                    let un = n.unsigned_abs();
                    let q = un / *d;
                    let r = un % *d;
                    let mag = q + u128::from(r >= (*d >> 1) + (*d & 1));
                    if mag == 0 {
                        Self::ZERO
                    } else {
                        Self::from_reduced(*n < 0, mag, 1)
                    }
                }
                LargeParts::Big(n, d) => {
                    let (whole, remainder) = n.div_rem(d);
                    if remainder.magnitude() << 1_usize >= *d.magnitude() {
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
            },
        }
    }

    /// Rounds toward zero.
    #[must_use]
    pub fn trunc(&self) -> Self {
        match &self.0 {
            Parts::Small(n, d) => Self::from(n / d.get()),
            Parts::Large(parts) => match &**parts {
                LargeParts::Word(n, d) => {
                    let q = n.unsigned_abs() / *d;
                    if q == 0 {
                        Self::ZERO
                    } else {
                        Self::from_reduced(*n < 0, q, 1)
                    }
                }
                LargeParts::Big(n, d) => Self::from_integer(n / d),
            },
        }
    }

    /// Returns the fractional part left by truncation toward zero.
    #[must_use]
    pub fn fract(&self) -> Self {
        match &self.0 {
            Parts::Small(n, d) => {
                let d_val = d.get();
                let r = n % d_val;
                if r == 0 {
                    Self::ZERO
                } else {
                    Self(Parts::Small(r, *d))
                }
            }
            Parts::Large(parts) => match &**parts {
                LargeParts::Word(n, d) => {
                    let r = n.unsigned_abs() % *d;
                    if r == 0 {
                        Self::ZERO
                    } else {
                        Self::from_reduced(*n < 0, r, *d)
                    }
                }
                LargeParts::Big(n, d) => Self::new(n % d, d.clone()),
            },
        }
    }

    fn mul_small(an: i64, ad: i64, bn: i64, bd: i64) -> Self {
        let neg = (an < 0) ^ (bn < 0);
        let (ua, ub, uc, ud) = (
            an.unsigned_abs(),
            ad.unsigned_abs(),
            bn.unsigned_abs(),
            bd.unsigned_abs(),
        );
        let (na, dd) = if ud == 1 {
            (ua, 1)
        } else {
            let g1 = gcd_u64(ua, ud);
            if g1 == 1 {
                (ua, ud)
            } else {
                (ua / g1, ud / g1)
            }
        };
        let (nc, db) = if ub == 1 {
            (uc, 1)
        } else {
            let g2 = gcd_u64(uc, ub);
            if g2 == 1 {
                (uc, ub)
            } else {
                (uc / g2, ub / g2)
            }
        };
        Self::from_reduced(
            neg,
            u128::from(na) * u128::from(nc),
            u128::from(db) * u128::from(dd),
        )
    }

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
        let (na, dc) = if g1 == 1 {
            (ua, uc)
        } else {
            (ua / g1, uc / g1)
        };
        let (db, nd) = if ub == 1 || ud == 1 {
            (ub, ud)
        } else {
            let g2 = gcd_u64(ub, ud);
            if g2 == 1 {
                (ub, ud)
            } else {
                (ub / g2, ud / g2)
            }
        };
        Self::from_reduced(
            neg,
            u128::from(na) * u128::from(nd),
            u128::from(db) * u128::from(dc),
        )
    }

    fn add_sub_same_denom(an: i64, bn: i64, ad: NonZeroI64, is_add: bool) -> Self {
        let num = if is_add {
            i128::from(an) + i128::from(bn)
        } else {
            i128::from(an) - i128::from(bn)
        };
        if num == 0 {
            return Self::ZERO;
        }
        let neg = num < 0;
        let un = num.unsigned_abs();
        let ub = ad.get().unsigned_abs();
        if let Ok(un64) = u64::try_from(un) {
            let rem = un64 % ub;
            if rem == 0 {
                let q = un64 / ub;
                if let Ok(q64) = i64::try_from(q) {
                    return Self(Parts::Small(if neg { -q64 } else { q64 }, ONE_DENOM));
                }
                return Self::from_reduced(neg, u128::from(q), 1);
            }
            let gcd = gcd_u64(rem, ub);
            if gcd == 1 {
                if let Ok(n64) = i64::try_from(num) {
                    return Self(Parts::Small(n64, ad));
                }
                return Self::from_reduced(neg, un, u128::from(ub));
            }
            return Self::from_reduced(neg, u128::from(un64 / gcd), u128::from(ub / gcd));
        }
        let rem = u64::try_from(un % u128::from(ub)).expect("remainder fits in u64");
        let gcd = gcd_u64(rem, ub);
        if gcd == 1 {
            return Self::from_reduced(neg, un, u128::from(ub));
        }
        Self::from_reduced(neg, un / u128::from(gcd), u128::from(ub / gcd))
    }

    fn add_sub_small(
        an: i64,
        ad: NonZeroI64,
        bn: i64,
        bd: NonZeroI64,
        is_add: bool,
    ) -> Option<Self> {
        let (ad_val, bd_val) = (ad.get(), bd.get());
        if ad_val == bd_val {
            return Some(Self::add_sub_same_denom(an, bn, ad, is_add));
        }
        // Adding/subtracting an integer to a reduced fraction with d > 1 is always nonzero and already reduced.
        if bd_val == 1 {
            let rhs = i128::from(bn) * i128::from(ad_val);
            let num = if is_add {
                i128::from(an).checked_add(rhs)?
            } else {
                i128::from(an).checked_sub(rhs)?
            };
            if let Ok(n64) = i64::try_from(num) {
                return Some(Self(Parts::Small(n64, ad)));
            }
            return Some(Self::from_reduced_large(
                num < 0,
                num.unsigned_abs(),
                ad_val.cast_unsigned().into(),
            ));
        }
        if ad_val == 1 {
            let lhs = i128::from(an) * i128::from(bd_val);
            let num = if is_add {
                lhs.checked_add(i128::from(bn))?
            } else {
                lhs.checked_sub(i128::from(bn))?
            };
            if let Ok(n64) = i64::try_from(num) {
                return Some(Self(Parts::Small(n64, bd)));
            }
            return Some(Self::from_reduced_large(
                num < 0,
                num.unsigned_abs(),
                bd_val.cast_unsigned().into(),
            ));
        }
        let (ub, ud) = (ad_val.unsigned_abs(), bd_val.unsigned_abs());
        let gcd = gcd_u64(ub, ud);
        if gcd == 1 {
            let lhs = i128::from(an) * i128::from(ud);
            let rhs = i128::from(bn) * i128::from(ub);
            let num = if is_add {
                lhs.checked_add(rhs)?
            } else {
                lhs.checked_sub(rhs)?
            };
            return Some(Self::from_reduced(
                num < 0,
                num.unsigned_abs(),
                u128::from(ub) * u128::from(ud),
            ));
        }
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
        let rem = if let Ok(un64) = u64::try_from(un) {
            un64 % gcd
        } else {
            u64::try_from(un % u128::from(gcd)).expect("remainder fits in u64")
        };
        let g2 = gcd_u64(rem, gcd);
        if g2 == 1 {
            return Some(Self::from_reduced(neg, un, den_no_g * u128::from(gcd)));
        }
        let n_red = if let Ok(un64) = u64::try_from(un) {
            u128::from(un64 / g2)
        } else {
            un / u128::from(g2)
        };
        let den = den_no_g * u128::from(gcd / g2);
        Some(Self::from_reduced(neg, n_red, den))
    }

    #[inline]
    fn add_impl(&self, other: &Self) -> Self {
        if let (Parts::Small(a, b), Parts::Small(c, d)) = (&self.0, &other.0) {
            let (a, b, c, d) = (*a, *b, *c, *d);
            if c == 0 {
                return Self(Parts::Small(a, b));
            }
            if a == 0 {
                return Self(Parts::Small(c, d));
            }
            if b == ONE_DENOM
                && d == ONE_DENOM
                && let Some(sum) = a.checked_add(c)
            {
                return Self(Parts::Small(sum, ONE_DENOM));
            }
            if let Some(result) = Self::add_sub_small(a, b, c, d, true) {
                return result;
            }
        }
        self.binary_large(other, Operation::Add)
    }

    #[inline]
    fn sub_impl(&self, other: &Self) -> Self {
        if let (Parts::Small(a, b), Parts::Small(c, d)) = (&self.0, &other.0) {
            let (a, b, c, d) = (*a, *b, *c, *d);
            if c == 0 {
                return Self(Parts::Small(a, b));
            }
            if a == 0 {
                return -other;
            }
            if b == ONE_DENOM
                && d == ONE_DENOM
                && let Some(diff) = a.checked_sub(c)
            {
                return Self(Parts::Small(diff, ONE_DENOM));
            }
            if let Some(result) = Self::add_sub_small(a, b, c, d, false) {
                return result;
            }
        }
        self.binary_large(other, Operation::Sub)
    }

    #[inline]
    fn mul_impl(&self, other: &Self) -> Self {
        if let (Parts::Small(a, b), Parts::Small(c, d)) = (&self.0, &other.0) {
            let (a, b_val, c, d_val) = (*a, b.get(), *c, d.get());
            if a == 0 || c == 0 {
                return Self::ZERO;
            }
            if b_val == 1
                && d_val == 1
                && let Some(prod) = a.checked_mul(c)
            {
                return Self(Parts::Small(prod, ONE_DENOM));
            }
            return Self::mul_small(a, b_val, c, d_val);
        }
        self.binary_large(other, Operation::Mul)
    }

    #[inline]
    fn div_impl(&self, other: &Self) -> Self {
        if let (Parts::Small(a, b), Parts::Small(c, d)) = (&self.0, &other.0) {
            return Self::div_small(*a, b.get(), *c, d.get());
        }
        self.binary_large(other, Operation::Div)
    }

    #[inline]
    fn rem_impl(&self, other: &Self) -> Self {
        if let (Parts::Small(a, b), Parts::Small(c, d)) = (&self.0, &other.0) {
            let (a, b, c, d) = (
                i128::from(*a),
                i128::from(b.get()),
                i128::from(*c),
                i128::from(d.get()),
            );
            return Self::from_signed(a * d % (c * b), b * d);
        }
        self.binary_large(other, Operation::Rem)
    }

    fn binary_word(
        &self,
        other: &Self,
        an: i128,
        ad: u128,
        bn: i128,
        bd: u128,
        operation: Operation,
    ) -> Option<Self> {
        match operation {
            Operation::Add | Operation::Sub => {
                let is_add = matches!(operation, Operation::Add);
                if bn == 0 {
                    return Some(self.clone());
                }
                if an == 0 {
                    return Some(if is_add { other.clone() } else { -other });
                }
                if ad == bd {
                    let num = if is_add {
                        an.checked_add(bn)?
                    } else {
                        an.checked_sub(bn)?
                    };
                    if num == 0 {
                        return Some(Self::ZERO);
                    }
                    let neg = num < 0;
                    let un = num.unsigned_abs();
                    if ad == 1 {
                        return Some(Self::from_reduced(neg, un, 1));
                    }
                    let g = gcd_u128(un % ad, ad);
                    return Some(if g == 1 {
                        Self::from_reduced(neg, un, ad)
                    } else {
                        Self::from_reduced(neg, un / g, ad / g)
                    });
                }
                let g = gcd_u128(ad, bd);
                let (b_red, d_red) = if g == 1 { (ad, bd) } else { (ad / g, bd / g) };
                let lhs = an.checked_mul(i128::try_from(d_red).ok()?)?;
                let rhs = bn.checked_mul(i128::try_from(b_red).ok()?)?;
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
                let den_no_g = b_red.checked_mul(d_red)?;
                if g == 1 {
                    return Some(Self::from_reduced(neg, un, den_no_g));
                }
                let g2 = gcd_u128(un % g, g);
                let (n_red, g_rem) = if g2 == 1 { (un, g) } else { (un / g2, g / g2) };
                let den = den_no_g.checked_mul(g_rem)?;
                Some(Self::from_reduced(neg, n_red, den))
            }
            Operation::Mul => {
                if an == 0 || bn == 0 {
                    return Some(Self::ZERO);
                }
                let neg = (an < 0) ^ (bn < 0);
                let (ua, uc) = (an.unsigned_abs(), bn.unsigned_abs());
                let (na, dd) = cancel_u128(ua, bd);
                let (nc, db) = cancel_u128(uc, ad);
                let num = na.checked_mul(nc)?;
                let den = db.checked_mul(dd)?;
                Some(Self::from_reduced(neg, num, den))
            }
            Operation::Div => {
                assert_ne!(bn, 0, "zero denominator");
                if an == 0 {
                    return Some(Self::ZERO);
                }
                let neg = (an < 0) ^ (bn < 0);
                let (ua, uc) = (an.unsigned_abs(), bn.unsigned_abs());
                let (na, dc) = cancel_u128(ua, uc);
                let (db, nd) = cancel_u128(ad, bd);
                let num = na.checked_mul(nd)?;
                let den = db.checked_mul(dc)?;
                Some(Self::from_reduced(neg, num, den))
            }
            Operation::Rem => None,
        }
    }

    #[cold]
    fn binary_large(&self, other: &Self, operation: Operation) -> Self {
        if let (Some((an, ad)), Some((bn, bd))) = (self.word_parts(), other.word_parts())
            && let Some(result) = self.binary_word(other, an, ad, bn, bd, operation)
        {
            return result;
        }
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
    #[inline]
    fn cmp(&self, other: &Self) -> Ordering {
        if let (Parts::Small(a, b), Parts::Small(c, d)) = (&self.0, &other.0) {
            let (b, d) = (b.get(), d.get());
            if b == d {
                return a.cmp(c);
            }
            return (i128::from(*a) * i128::from(d)).cmp(&(i128::from(*c) * i128::from(b)));
        }
        self.cmp_large(other)
    }
}

impl ExactRatio {
    #[cold]
    fn cmp_large(&self, other: &Self) -> Ordering {
        if let (Some((an, ad)), Some((bn, bd))) = (self.word_parts(), other.word_parts()) {
            if (an < 0) != (bn < 0) {
                return if an < 0 {
                    Ordering::Less
                } else {
                    Ordering::Greater
                };
            }
            if an == 0 || bn == 0 || ad == bd {
                return an.cmp(&bn);
            }
            let ord =
                mul_u128_wide(an.unsigned_abs(), bd).cmp(&mul_u128_wide(bn.unsigned_abs(), ad));
            return if an < 0 { ord.reverse() } else { ord };
        }
        (self.numer() * other.denom()).cmp(&(other.numer() * self.denom()))
    }
}

impl PartialOrd for ExactRatio {
    #[inline]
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
        fn parts<N: fmt::Display, D: fmt::Display>(
            f: &mut fmt::Formatter<'_>,
            n: &N,
            d: &D,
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
            Parts::Small(n, d) => parts(f, n, &d.get(), d.get() == 1),
            Parts::Large(value) => match &**value {
                LargeParts::Word(n, d) => parts(f, n, d, *d == 1),
                LargeParts::Big(n, d) => parts(f, n, d, *d == BigInt::from(1)),
            },
        }
    }
}

impl Neg for &ExactRatio {
    type Output = ExactRatio;

    #[inline]
    fn neg(self) -> Self::Output {
        match &self.0 {
            Parts::Small(n, d) => {
                if let Some(neg) = n.checked_neg() {
                    ExactRatio(Parts::Small(neg, *d))
                } else {
                    ExactRatio::from_reduced(
                        false,
                        u128::from(n.unsigned_abs()),
                        d.get().cast_unsigned().into(),
                    )
                }
            }
            Parts::Large(value) => match &**value {
                LargeParts::Word(n, d) => ExactRatio::from_reduced(*n > 0, n.unsigned_abs(), *d),
                LargeParts::Big(n, d) => ExactRatio::new(-n, d.clone()),
            },
        }
    }
}

impl Neg for ExactRatio {
    type Output = Self;

    #[inline]
    fn neg(self) -> Self {
        -&self
    }
}

macro_rules! whole_numbers {
    ($($kind:ty),* $(,)?) => {$(
        impl From<$kind> for ExactRatio {
            #[inline]
            fn from(value: $kind) -> Self {
                if let Ok(value) = i64::try_from(i128::from(value)) {
                    Self(Parts::Small(value, ONE_DENOM))
                } else {
                    Self(Parts::Large(Box::new(LargeParts::Word(i128::from(value), 1))))
                }
            }
        }
    )*};
}

whole_numbers!(i8, i16, i32, i64, i128, u8, u16, u32, u64);

impl From<u128> for ExactRatio {
    #[inline]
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
    ($trait:ident, $method:ident, $impl_fn:ident, $assign:ident, $assign_method:ident) => {
        impl $trait<&ExactRatio> for &ExactRatio {
            type Output = ExactRatio;

            #[inline]
            fn $method(self, rhs: &ExactRatio) -> Self::Output {
                self.$impl_fn(rhs)
            }
        }

        impl $trait<ExactRatio> for &ExactRatio {
            type Output = ExactRatio;
            #[inline]
            fn $method(self, rhs: ExactRatio) -> Self::Output {
                self.$impl_fn(&rhs)
            }
        }

        impl $trait<&ExactRatio> for ExactRatio {
            type Output = ExactRatio;
            #[inline]
            fn $method(self, rhs: &ExactRatio) -> Self::Output {
                (&self).$impl_fn(rhs)
            }
        }

        impl $trait<ExactRatio> for ExactRatio {
            type Output = ExactRatio;
            #[inline]
            fn $method(self, rhs: ExactRatio) -> Self::Output {
                (&self).$impl_fn(&rhs)
            }
        }

        impl $assign<&ExactRatio> for ExactRatio {
            #[inline]
            fn $assign_method(&mut self, rhs: &ExactRatio) {
                *self = (&*self).$impl_fn(rhs);
            }
        }

        impl $assign<ExactRatio> for ExactRatio {
            #[inline]
            fn $assign_method(&mut self, rhs: ExactRatio) {
                self.$assign_method(&rhs);
            }
        }

        impl $trait<BigInt> for &ExactRatio {
            type Output = ExactRatio;
            #[inline]
            fn $method(self, rhs: BigInt) -> Self::Output {
                self.$impl_fn(&ExactRatio::from_integer(rhs))
            }
        }

        impl $trait<BigInt> for ExactRatio {
            type Output = ExactRatio;
            #[inline]
            fn $method(self, rhs: BigInt) -> Self::Output {
                (&self).$impl_fn(&ExactRatio::from_integer(rhs))
            }
        }

        impl $trait<&BigInt> for &ExactRatio {
            type Output = ExactRatio;
            #[inline]
            fn $method(self, rhs: &BigInt) -> Self::Output {
                self.$impl_fn(&ExactRatio::from_integer_ref(rhs))
            }
        }

        impl $trait<&BigInt> for ExactRatio {
            type Output = ExactRatio;
            #[inline]
            fn $method(self, rhs: &BigInt) -> Self::Output {
                (&self).$impl_fn(&ExactRatio::from_integer_ref(rhs))
            }
        }

        impl $assign<BigInt> for ExactRatio {
            #[inline]
            fn $assign_method(&mut self, rhs: BigInt) {
                *self = (&*self).$impl_fn(&ExactRatio::from_integer(rhs));
            }
        }
    };
}

arithmetic!(Add, add, add_impl, AddAssign, add_assign);
arithmetic!(Sub, sub, sub_impl, SubAssign, sub_assign);
arithmetic!(Mul, mul, mul_impl, MulAssign, mul_assign);
arithmetic!(Div, div, div_impl, DivAssign, div_assign);
arithmetic!(Rem, rem, rem_impl, RemAssign, rem_assign);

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
    use super::{ExactRatio, LargeParts, Parts};
    use num_bigint::BigInt;
    use num_rational::BigRational;

    fn reference(n: i128, d: i128) -> BigRational {
        BigRational::new(n.into(), d.into())
    }

    fn check(value: &ExactRatio, expected: &BigRational) {
        assert_eq!(&value.numer(), expected.numer());
        assert_eq!(&value.denom(), expected.denom());
        let fits_small =
            i64::try_from(expected.numer()).is_ok() && i64::try_from(expected.denom()).is_ok();
        let fits_word = !fits_small
            && i128::try_from(expected.numer()).is_ok()
            && u128::try_from(expected.denom()).is_ok();
        match &value.0 {
            Parts::Small(..) => assert!(fits_small, "unexpected Small for {expected}"),
            Parts::Large(parts) => match &**parts {
                LargeParts::Word(..) => assert!(fits_word, "unexpected Word for {expected}"),
                LargeParts::Big(..) => {
                    assert!(!fits_small && !fits_word, "unexpected Big for {expected}");
                }
            },
        }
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

    #[test]
    #[should_panic(expected = "zero denominator")]
    fn div_word_by_zero_panics() {
        let word = ExactRatio::from_signed(i128::from(i64::MAX) + 1, 1);
        assert!(matches!(
            &word.0,
            Parts::Large(parts) if matches!(**parts, LargeParts::Word(..))
        ));
        let _ = word / ExactRatio::ZERO;
    }

    #[test]
    #[should_panic(expected = "zero denominator")]
    fn div_big_by_zero_panics() {
        let big = ExactRatio::from_unsigned(u128::MAX, 1);
        assert!(matches!(
            &big.0,
            Parts::Large(parts) if matches!(**parts, LargeParts::Big(..))
        ));
        let _ = big / ExactRatio::ZERO;
    }

    #[test]
    fn promotion_and_demotion_preserve_canonical_tiers() {
        assert_eq!(size_of::<ExactRatio>(), 16);

        let max64 = i128::from(i64::MAX);
        // Verify explicit promotion and demotion across Small <-> Word <-> Big boundaries.
        let small = ExactRatio::from(i64::MAX);
        let word = &small + ExactRatio::ONE;
        check(&word, &reference(max64 + 1, 1));
        assert!(matches!(
            &word.0,
            Parts::Large(parts) if matches!(**parts, LargeParts::Word(..))
        ));
        let back_to_small = &word - ExactRatio::ONE;
        check(&back_to_small, &reference(max64, 1));
        assert!(matches!(back_to_small.0, Parts::Small(..)));

        let max_word = ExactRatio::from_signed(i128::MAX, 1);
        let big = &max_word + ExactRatio::ONE;
        let big_expected = BigRational::from_integer(BigInt::from(i128::MAX) + 1);
        check(&big, &big_expected);
        assert!(matches!(
            &big.0,
            Parts::Large(parts) if matches!(**parts, LargeParts::Big(..))
        ));
        let back_to_word = &big - ExactRatio::ONE;
        check(&back_to_word, &reference(i128::MAX, 1));
        assert!(matches!(
            &back_to_word.0,
            Parts::Large(parts) if matches!(**parts, LargeParts::Word(..))
        ));
        let back_to_small_from_big = &big - &big + ExactRatio::ONE;
        check(&back_to_small_from_big, &reference(1, 1));
        assert!(matches!(back_to_small_from_big.0, Parts::Small(..)));
    }

    #[test]
    fn exact_ratio_is_sixteen_bytes_and_word_tier_matches_big_rational() {
        let max64 = i128::from(i64::MAX);
        let min64 = i128::from(i64::MIN);
        let word_cases: &[(i128, i128)] = &[
            (max64 + 1, 1),
            (min64 - 1, 1),
            (max64 + 5, 3),
            (min64 - 5, 3),
            (1, max64 + 2),
            (-1, max64 + 2),
            (i128::MAX, 1),
            (i128::MIN, 1),
            (i128::MAX - 1, 3),
            (i128::MIN + 2, 3),
            (3, i128::MAX),
            (-5, i128::MAX - 1),
            (0, 1),
            (7, 1),
            (-7, 1),
            (5, 6),
            (-5, 6),
            (7, 12),
            (11, 18),
        ];
        // Include unsigned denominators above i128::MAX as well.
        let mut extras: Vec<(ExactRatio, BigRational)> = word_cases
            .iter()
            .map(|&(n, d)| (ExactRatio::from_signed(n, d), reference(n, d)))
            .collect();
        for (neg, n, d) in [
            (false, 1_u128, u128::MAX),
            (true, 1_u128, u128::MAX),
            (false, u128::MAX - 1, u128::MAX),
            (true, i128::MIN.unsigned_abs(), u128::MAX - 2),
            (false, (u128::MAX >> 1) + 1, u128::MAX),
            (false, u128::MAX >> 1, u128::MAX - 1),
            (true, (u128::MAX >> 1) + 1, u128::MAX),
            (false, u128::MAX, 1),
            (true, u128::MAX, 1),
        ] {
            let r = ExactRatio::reduce_words(neg, n, d);
            let bn = BigInt::from(n);
            let br = BigRational::new(if neg { -bn } else { bn }, BigInt::from(d));
            extras.push((r, br));
        }

        for (a, ra) in &extras {
            check(a, ra);
            check(&(-a), &(-ra));
            check(&a.floor(), &ra.floor());
            check(&a.ceil(), &ra.ceil());
            check(&a.round(), &ra.round());
            check(&a.trunc(), &ra.trunc());
            check(&a.fract(), &ra.fract().reduced());
            assert_eq!(a.to_integer(), ra.to_integer());
            assert_eq!(a.is_integer(), ra.is_integer());
            assert_eq!(a.is_negative(), ra < &reference(0, 1));
            assert_eq!(a.is_zero(), ra == &reference(0, 1));
            assert_eq!(format!("{a}"), format!("{ra}"));
            for (b, rb) in &extras {
                assert_eq!(a.cmp(b), ra.cmp(rb));
                assert_eq!(a == b, ra == rb);
                check(&(a + b), &(ra + rb));
                check(&(a - b), &(ra - rb));
                check(&(a * b), &(ra * rb));
                if !b.is_zero() {
                    check(&(a / b), &(ra / rb));
                }
            }
        }
    }
}
