//! Non-negative integers of any size, with canonical inline 128-bit storage and
//! little-endian 32-bit limb fallback (CK-363, CK-364, CK-531): exact arithmetic
//! for chance products, skill formulas, and switching fractions without heap
//! allocation when values fit 128 bits.
#![deny(clippy::float_arithmetic)]

use std::cmp::Ordering;

use num_bigint::BigUint;
use num_integer::Integer;

#[derive(Clone, Debug, PartialEq, Eq)]
enum Repr {
    /// Any integer `<= u128::MAX` is stored inline.
    Small(u128),
    /// Strictly `> u128::MAX`, so `limbs.len() > 4` and `limbs.last() != Some(&0)`.
    Large(Vec<u32>),
}

/// A non-negative integer, with canonical inline 128-bit storage and no leading zero limb.
#[derive(Clone, PartialEq, Eq)]
pub struct Big(Repr);

impl std::fmt::Debug for Big {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match &self.0 {
            Repr::Small(value) => {
                let (limbs, count) = small_to_limbs(*value);
                f.debug_tuple("Big").field(&&limbs[..count]).finish()
            }
            Repr::Large(limbs) => f.debug_tuple("Big").field(limbs).finish(),
        }
    }
}

impl Default for Big {
    fn default() -> Self {
        Self(Repr::Small(0))
    }
}

fn small_to_limbs(mut value: u128) -> ([u32; 4], usize) {
    let mut limbs = [0_u32; 4];
    let mut count = 0;
    while value != 0 {
        limbs[count] = u32::try_from(value & u128::from(u32::MAX)).unwrap_or(0);
        value >>= 32;
        count += 1;
    }
    (limbs, count)
}

fn add_slices(a: &[u32], b: &[u32]) -> Vec<u32> {
    let len = a.len().max(b.len());
    let mut out = Vec::with_capacity(len + 1);
    let mut carry = 0_u64;
    for i in 0..len {
        let total = u64::from(a.get(i).copied().unwrap_or(0))
            + u64::from(b.get(i).copied().unwrap_or(0))
            + carry;
        out.push(u32::try_from(total & u64::from(u32::MAX)).unwrap_or(0));
        carry = total >> 32;
    }
    if carry != 0 {
        out.push(u32::try_from(carry).unwrap_or(0));
    }
    out
}

fn sub_slices(a: &[u32], b: &[u32]) -> Vec<u32> {
    let mut out = Vec::with_capacity(a.len());
    let mut borrow = 0_i64;
    for (i, &lhs) in a.iter().enumerate() {
        let mut diff = i64::from(lhs) - i64::from(b.get(i).copied().unwrap_or(0)) - borrow;
        borrow = i64::from(diff < 0);
        if diff < 0 {
            diff += 1 << 32;
        }
        out.push(u32::try_from(diff).unwrap_or(0));
    }
    out
}

fn mul_slices(a: &[u32], b: &[u32]) -> Vec<u32> {
    if a.is_empty() || b.is_empty() {
        return Vec::new();
    }
    let mut out = vec![0_u32; a.len() + b.len()];
    for (i, x) in a.iter().enumerate() {
        let mut carry = 0_u64;
        for (j, y) in b.iter().enumerate() {
            let total = u64::from(out[i + j]) + u64::from(*x) * u64::from(*y) + carry;
            out[i + j] = u32::try_from(total & u64::from(u32::MAX)).unwrap_or(0);
            carry = total >> 32;
        }
        out[i + b.len()] = u32::try_from(carry).unwrap_or(0);
    }
    out
}

impl Big {
    fn from_limbs(mut limbs: Vec<u32>) -> Self {
        while limbs.last() == Some(&0) {
            limbs.pop();
        }
        if limbs.len() <= 4 {
            let value = limbs
                .iter()
                .rev()
                .fold(0_u128, |total, limb| (total << 32) | u128::from(*limb));
            Self(Repr::Small(value))
        } else {
            Self(Repr::Large(limbs))
        }
    }

    /// Whether it is zero.
    #[inline]
    #[must_use]
    pub fn is_zero(&self) -> bool {
        matches!(self.0, Repr::Small(0))
    }

    /// The number of these bytes, the lowest first.
    #[must_use]
    pub fn from_le_bytes(bytes: &[u8]) -> Self {
        let len = bytes.iter().rposition(|&b| b != 0).map_or(0, |i| i + 1);
        if len <= 16 {
            let mut buf = [0_u8; 16];
            buf[..len].copy_from_slice(&bytes[..len]);
            return Self(Repr::Small(u128::from_le_bytes(buf)));
        }
        let limbs = bytes[..len]
            .chunks(4)
            .map(|chunk| {
                let mut buf = [0_u8; 4];
                buf[..chunk.len()].copy_from_slice(chunk);
                u32::from_le_bytes(buf)
            })
            .collect();
        Self::from_limbs(limbs)
    }

    /// The bytes of the limbs, the lowest first.
    #[must_use]
    pub fn to_le_bytes(&self) -> Vec<u8> {
        match &self.0 {
            Repr::Small(value) => {
                let (limbs, count) = small_to_limbs(*value);
                limbs[..count]
                    .iter()
                    .flat_map(|limb| limb.to_le_bytes())
                    .collect()
            }
            Repr::Large(limbs) => limbs.iter().flat_map(|limb| limb.to_le_bytes()).collect(),
        }
    }

    /// The integer `value`.
    #[must_use]
    #[inline]
    pub fn new(value: u128) -> Self {
        Self(Repr::Small(value))
    }

    pub(crate) fn as_biguint(&self) -> BigUint {
        match &self.0 {
            Repr::Small(value) => BigUint::from(*value),
            Repr::Large(limbs) => BigUint::from_slice(limbs),
        }
    }

    /// `self x other`.
    #[must_use]
    pub fn mul(&self, other: &Self) -> Self {
        match (&self.0, &other.0) {
            (Repr::Small(0), _) | (_, Repr::Small(0)) => Self(Repr::Small(0)),
            (Repr::Small(a), Repr::Small(b)) => {
                if let Some(prod) = a.checked_mul(*b) {
                    return Self(Repr::Small(prod));
                }
                let (al, ac) = small_to_limbs(*a);
                let (bl, bc) = small_to_limbs(*b);
                Self::from_limbs(mul_slices(&al[..ac], &bl[..bc]))
            }
            (Repr::Small(a), Repr::Large(b)) => {
                let (al, ac) = small_to_limbs(*a);
                Self::from_limbs(mul_slices(&al[..ac], b))
            }
            (Repr::Large(a), Repr::Small(b)) => {
                let (bl, bc) = small_to_limbs(*b);
                Self::from_limbs(mul_slices(a, &bl[..bc]))
            }
            (Repr::Large(a), Repr::Large(b)) => Self::from_limbs(mul_slices(a, b)),
        }
    }

    /// `self + other`.
    #[must_use]
    pub fn add(&self, other: &Self) -> Self {
        match (&self.0, &other.0) {
            (Repr::Small(a), Repr::Small(b)) => {
                let (sum, carry) = a.overflowing_add(*b);
                if !carry {
                    return Self(Repr::Small(sum));
                }
                let low = sum.to_le_bytes();
                let mut limbs = Vec::with_capacity(5);
                for chunk in low.chunks_exact(4) {
                    limbs.push(u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]));
                }
                limbs.push(1);
                Self(Repr::Large(limbs))
            }
            (Repr::Small(0), Repr::Large(b)) => Self(Repr::Large(b.clone())),
            (Repr::Large(a), Repr::Small(0)) => Self(Repr::Large(a.clone())),
            (Repr::Small(a), Repr::Large(b)) => {
                let (al, ac) = small_to_limbs(*a);
                Self::from_limbs(add_slices(&al[..ac], b))
            }
            (Repr::Large(a), Repr::Small(b)) => {
                let (bl, bc) = small_to_limbs(*b);
                Self::from_limbs(add_slices(a, &bl[..bc]))
            }
            (Repr::Large(a), Repr::Large(b)) => Self::from_limbs(add_slices(a, b)),
        }
    }

    /// `self - other`, or `None` when `other` is larger.
    #[must_use]
    pub fn sub(&self, other: &Self) -> Option<Self> {
        match (&self.0, &other.0) {
            (Repr::Small(a), Repr::Small(b)) => a.checked_sub(*b).map(|d| Self(Repr::Small(d))),
            (Repr::Small(_), Repr::Large(_)) => None,
            (Repr::Large(a), Repr::Small(0)) => Some(Self(Repr::Large(a.clone()))),
            (Repr::Large(a), Repr::Small(b)) => {
                let (bl, bc) = small_to_limbs(*b);
                Some(Self::from_limbs(sub_slices(a, &bl[..bc])))
            }
            (Repr::Large(a), Repr::Large(b)) => {
                if self.cmp(other) == Ordering::Less {
                    return None;
                }
                Some(Self::from_limbs(sub_slices(a, b)))
            }
        }
    }

    /// How `self` compares with `other`.
    #[must_use]
    #[expect(
        clippy::should_implement_trait,
        reason = "an inherent comparison: Big is not Ord, and its callers compare by name"
    )]
    pub fn cmp(&self, other: &Self) -> Ordering {
        match (&self.0, &other.0) {
            (Repr::Small(a), Repr::Small(b)) => a.cmp(b),
            (Repr::Small(_), Repr::Large(_)) => Ordering::Less,
            (Repr::Large(_), Repr::Small(_)) => Ordering::Greater,
            (Repr::Large(a), Repr::Large(b)) => a
                .len()
                .cmp(&b.len())
                .then_with(|| a.iter().rev().cmp(b.iter().rev())),
        }
    }

    /// `(self / divisor, self % divisor)`; `divisor` must not be zero.
    ///
    /// # Panics
    /// Panics if `divisor` is zero.
    #[must_use]
    pub fn divmod(&self, divisor: &Self) -> (Self, Self) {
        assert!(!divisor.is_zero(), "division by zero");
        match (&self.0, &divisor.0) {
            (Repr::Small(a), Repr::Small(b)) => {
                (Self(Repr::Small(a / b)), Self(Repr::Small(a % b)))
            }
            (Repr::Small(a), Repr::Large(_)) => (Self(Repr::Small(0)), Self(Repr::Small(*a))),
            (Repr::Large(_), _) => {
                let dividend = self.as_biguint();
                let div = divisor.as_biguint();
                let (quotient, remainder) = dividend.div_rem(&div);
                (
                    Self::from_limbs(quotient.to_u32_digits()),
                    Self::from_limbs(remainder.to_u32_digits()),
                )
            }
        }
    }

    /// The value, if it fits 128 bits.
    #[must_use]
    #[inline]
    pub fn to_u128(&self) -> Option<u128> {
        match self.0 {
            Repr::Small(value) => Some(value),
            Repr::Large(_) => None,
        }
    }

    /// `self` to the power `exponent`.
    #[must_use]
    pub fn pow(&self, mut exponent: u32) -> Self {
        if exponent == 0 {
            return Self::new(1);
        }
        let mut base = self.clone();
        let mut acc = Self::new(1);
        while exponent > 1 {
            if exponent & 1 == 1 {
                acc = acc.mul(&base);
            }
            base = base.mul(&base);
            exponent >>= 1;
        }
        acc.mul(&base)
    }

    /// `round(self / divisor)` to the nearest integer, a tie up.
    ///
    /// # Panics
    /// Panics if `divisor` is zero.
    #[must_use]
    pub fn round_div(&self, divisor: &Self) -> Self {
        assert!(!divisor.is_zero(), "division by zero");
        if let (Repr::Small(a), Repr::Small(b)) = (&self.0, &divisor.0) {
            let q = a / b;
            let r = a % b;
            // `2 * r < b` rewritten as `r < b - r` so `u128` never overflows.
            return if r < b - r {
                Self(Repr::Small(q))
            } else {
                Self(Repr::Small(q + 1))
            };
        }
        let (quotient, rest) = self.divmod(divisor);
        if rest.add(&rest).cmp(divisor) == Ordering::Less {
            quotient
        } else {
            quotient.add(&Self::new(1))
        }
    }
}

/// The product of non-negative factors.
#[must_use]
pub fn product(factors: &[u128]) -> Big {
    let mut small = 1_u128;
    for (index, &factor) in factors.iter().enumerate() {
        if factor == 0 {
            return Big::new(0);
        }
        if let Some(next) = small.checked_mul(factor) {
            small = next;
        } else {
            let mut total = Big::new(small).mul(&Big::new(factor));
            for &rest in &factors[index + 1..] {
                if rest == 0 {
                    return Big::new(0);
                }
                total = total.mul(&Big::new(rest));
            }
            return total;
        }
    }
    Big::new(small)
}

impl ck_sim::Canonical for Big {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), ck_sim::CanonicalError> {
        match &self.0 {
            Repr::Small(value) => {
                let (limbs, count) = small_to_limbs(*value);
                u32::try_from(count).unwrap_or(4).encode(out)?;
                for &limb in &limbs[..count] {
                    limb.encode(out)?;
                }
                Ok(())
            }
            Repr::Large(limbs) => limbs.encode(out),
        }
    }

    fn decode(input: &mut ck_sim::Reader<'_>) -> Result<Self, ck_sim::CanonicalError> {
        let limbs = Vec::<u32>::decode(input)?;
        if limbs.last() == Some(&0) {
            return Err(ck_sim::CanonicalError::BadTag {
                ty: "Big's leading limb",
                tag: 0,
            });
        }
        Ok(Self::from_limbs(limbs))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ck_sim::{Canonical, CanonicalError, Reader};

    fn canonical_vec_u32(limbs: &[u32]) -> Vec<u8> {
        let mut out = Vec::new();
        limbs.to_vec().encode(&mut out).unwrap();
        out
    }

    #[test]
    fn boundaries_and_small_large_transitions() {
        let zero = Big::default();
        let one = Big::new(1);
        let max_u128 = Big::new(u128::MAX);
        assert!(zero.is_zero());
        assert_eq!(zero.to_u128(), Some(0));
        assert_eq!(max_u128.to_u128(), Some(u128::MAX));

        // Transition Small -> Large on add, then back Large -> Small on sub.
        let over = max_u128.add(&one);
        assert_eq!(over.to_u128(), None);
        assert_eq!(over.cmp(&max_u128), Ordering::Greater);
        assert_eq!(max_u128.cmp(&over), Ordering::Less);
        assert_eq!(max_u128.sub(&over), None);
        let back = over.sub(&one).unwrap();
        assert_eq!(back, max_u128);
        assert_eq!(back.to_u128(), Some(u128::MAX));

        // Transition Small -> Large on mul, then back to Small on divmod.
        let big = max_u128.mul(&Big::new(3));
        assert_eq!(big.to_u128(), None);
        let (q, r) = big.divmod(&Big::new(3));
        assert_eq!(q, max_u128);
        assert_eq!(r, zero);
        assert_eq!(q.to_u128(), Some(u128::MAX));

        // Multi-word (>256-bit) divmod with both Large and Small remainder.
        let huge = max_u128.pow(3).add(&Big::new(77));
        let (hq, hr) = huge.divmod(&max_u128);
        assert_eq!(hq, max_u128.mul(&max_u128));
        assert_eq!(hr, Big::new(77));
        assert_eq!(hr.to_u128(), Some(77));
        // Small divided by Large gives quotient 0, remainder self.
        assert_eq!(Big::new(42).divmod(&over), (zero.clone(), Big::new(42)));
    }

    #[test]
    fn canonical_encoding_and_le_bytes_parity() {
        for (value, expected_limbs) in [
            (Big::default(), vec![]),
            (Big::new(1), vec![1]),
            (Big::new(u128::from(u32::MAX)), vec![u32::MAX]),
            (Big::new(u128::from(u32::MAX) + 1), vec![0, 1]),
            (Big::new(u128::from(u64::MAX)), vec![u32::MAX, u32::MAX]),
            (Big::new(u128::MAX), vec![u32::MAX; 4]),
            (Big::new(u128::MAX).add(&Big::new(1)), vec![0, 0, 0, 0, 1]),
        ] {
            let mut encoded = Vec::new();
            value.encode(&mut encoded).unwrap();
            assert_eq!(encoded, canonical_vec_u32(&expected_limbs));
            assert_eq!(format!("{value:?}"), format!("Big({expected_limbs:?})"));
            let mut reader = Reader::new(&encoded);
            let decoded = Big::decode(&mut reader).unwrap();
            assert_eq!(decoded, value);
            let expected_le: Vec<u8> = expected_limbs
                .iter()
                .flat_map(|l| l.to_le_bytes())
                .collect();
            assert_eq!(value.to_le_bytes(), expected_le);
            // Padded little-endian bytes round-trip identically.
            let mut padded = expected_le.clone();
            padded.extend_from_slice(&[0, 0, 0, 0, 0]);
            assert_eq!(Big::from_le_bytes(&padded), value);
        }

        // Leading zero limb rejected with exact BadTag.
        let bad_bytes = canonical_vec_u32(&[1, 0]);
        let mut reader = Reader::new(&bad_bytes);
        assert_eq!(
            Big::decode(&mut reader),
            Err(CanonicalError::BadTag {
                ty: "Big's leading limb",
                tag: 0
            })
        );

        // Truncated canonical encoding rejected.
        let valid = canonical_vec_u32(&[1, 2]);
        let mut truncated = Reader::new(&valid[..valid.len() - 1]);
        assert!(Big::decode(&mut truncated).is_err());
    }

    #[test]
    fn pow_round_div_and_product_edge_cases() {
        assert_eq!(Big::new(0).pow(0), Big::new(1));
        assert_eq!(Big::new(0).pow(5), Big::new(0));
        assert_eq!(Big::new(3).pow(13), Big::new(1_594_323));

        // Exact half ties round up, including near u128::MAX without overflow.
        assert_eq!(Big::new(5).round_div(&Big::new(2)), Big::new(3));
        assert_eq!(Big::new(4).round_div(&Big::new(2)), Big::new(2));
        assert_eq!(Big::new(5).round_div(&Big::new(3)), Big::new(2));
        assert_eq!(Big::new(4).round_div(&Big::new(3)), Big::new(1));
        assert_eq!(
            Big::new(u128::MAX).round_div(&Big::new(1)),
            Big::new(u128::MAX)
        );
        assert_eq!(
            Big::new(u128::MAX - 1).round_div(&Big::new(2)),
            Big::new((u128::MAX - 1) / 2)
        );
        assert_eq!(
            Big::new(u128::MAX).round_div(&Big::new(2)),
            Big::new(u128::MAX / 2 + 1)
        );
        // Large exact half tie rounds up.
        let large_div = Big::new(u128::MAX).add(&Big::new(1)); // 2^128
        let half = Big::new(1_u128 << 127);
        let one_and_half = large_div.add(&half);
        assert_eq!(one_and_half.round_div(&large_div), Big::new(2));
        let just_below = one_and_half.sub(&Big::new(1)).unwrap();
        assert_eq!(just_below.round_div(&large_div), Big::new(1));

        // Product empty, zero, small, and overflowing.
        assert_eq!(product(&[]), Big::new(1));
        assert_eq!(product(&[u128::MAX, 0, 5]), Big::new(0));
        assert_eq!(product(&[6, 7]), Big::new(42));
        assert_eq!(
            product(&[u128::MAX, 2, 3]),
            Big::new(u128::MAX).mul(&Big::new(6))
        );
    }
}
