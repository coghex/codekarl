//! How much of each of several goods fills one need (CK-872).

use super::{BigInt, DataError, ExactRatio, missing_data};
use std::borrow::Borrow;

/// A need's own measure: an exact ratio, or a whole number such as calories.
pub trait Measure: Clone + Ord {
    /// Nothing at all.
    const NOTHING: Self;
    /// The fewest whole units, each of this use, that cover the amount. Nothing on overflow. The use is above nothing.
    fn units_of(&self, useful: &Self) -> Option<u128>;
    /// What is left of the amount after so many units of this use, and nothing where they give more.
    #[must_use]
    fn after(self, useful: &Self, units: u128) -> Self;
}

impl Measure for ExactRatio {
    const NOTHING: Self = Self::ZERO;

    fn units_of(&self, useful: &Self) -> Option<u128> {
        u128::try_from((self / useful).ceil().to_integer()).ok()
    }

    fn after(self, useful: &Self, units: u128) -> Self {
        (self - useful * BigInt::from(units)).max(Self::ZERO)
    }
}

impl Measure for u128 {
    const NOTHING: Self = 0;

    fn units_of(&self, useful: &Self) -> Option<u128> {
        Some(self.div_ceil(*useful))
    }

    fn after(self, useful: &Self, units: u128) -> Self {
        self.saturating_sub(useful.saturating_mul(units))
    }
}

/// What was taken for a need, in the order of its candidates.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Filled<N = ExactRatio> {
    /// Whole units of each candidate.
    pub units: Vec<u128>,
    /// What they cover of the need. What the last unit gives beyond it is not in this.
    pub covered: N,
    /// What of the need is still open.
    pub lacks: N,
}

/// Fills a need from candidates in the caller's order, each given as what a unit of it is worth to the need: as many whole units of
/// one as the rest of the need asks for and the caller grants, and then the next.
///
/// `grant` is told a candidate's place in the order and the units asked for. It returns how many of them the offers, the room and any
/// other limit allow, and takes them off its limits before it is asked for the next. The order is by cost for a unit of the need
/// (`fuel::compare_effective_rate`) unless the caller has a reason for another. It leaves out what may not serve.
///
/// # Errors
/// Returns an error for a candidate that is worth nothing, for a grant of more than was asked for, or on overflow.
pub fn fill<N: Measure>(
    need: &N,
    candidates: impl IntoIterator<Item: Borrow<N>>,
    mut grant: impl FnMut(usize, u128) -> Result<u128, DataError>,
) -> Result<Filled<N>, DataError> {
    let refuse = |problem| missing_data("supply.fill".into(), problem);
    let need = need.clone().max(N::NOTHING);
    let mut lacks = need.clone();
    let mut units = Vec::new();
    for (at, useful) in candidates.into_iter().enumerate() {
        let useful = useful.borrow();
        if *useful <= N::NOTHING {
            return Err(refuse("a unit must be worth something"));
        }
        let mut taken = 0;
        if lacks > N::NOTHING {
            let asked = lacks
                .units_of(useful)
                .ok_or_else(|| refuse("quantity overflow"))?;
            taken = grant(at, asked)?;
            if taken > asked {
                return Err(refuse("more granted than asked for"));
            }
            lacks = lacks.after(useful, taken);
        }
        units.push(taken);
    }
    Ok(Filled {
        units,
        covered: need.after(&lacks, 1),
        lacks,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Thirteen useful units, with A giving 5 for a price of 4 and B giving 2 for 2.
    fn thirteen(mut limits: [u128; 2]) -> (Vec<u128>, u128, u128) {
        let whole = |units: u128| ExactRatio::from(units);
        let filled = fill(&whole(13), &[whole(5), whole(2)], |at, asked| {
            let units = asked.min(limits[at]);
            limits[at] -= units;
            Ok(units)
        })
        .unwrap();
        assert_eq!(&filled.covered + &filled.lacks, whole(13));
        let cost = filled.units[0] * 4 + filled.units[1] * 2;
        let covered = u128::try_from(filled.covered.to_integer()).unwrap();
        (filled.units, covered, cost)
    }

    #[test]
    fn ck872_the_cheaper_good_comes_first_and_the_next_fills_the_rest() {
        for (limits, units, covered, cost) in [
            ([u128::MAX, u128::MAX], [3, 0], 13, 12),
            ([1, 10], [1, 4], 13, 12),
            ([1, 2], [1, 2], 9, 8),
            // The one A serves another use. Seven B give 14, and the need is still 13.
            ([0, 10], [0, 7], 13, 14),
            ([0, 0], [0, 0], 0, 0),
        ] {
            assert_eq!(thirteen(limits), (units.to_vec(), covered, cost));
        }
    }

    #[test]
    fn ck872_a_shared_limit_is_handed_on() {
        // Eleven litres in all, five for a unit of the first and three for one of the second.
        let mut litres = 11;
        let one = ExactRatio::ONE;
        let filled = fill(
            &ExactRatio::from(9_u128),
            &[one.clone(), one],
            |at, asked| {
                let size = [5, 3][at];
                let units = asked.min(litres / size);
                litres -= units * size;
                Ok(units)
            },
        )
        .unwrap();
        assert_eq!((filled.units, litres), (vec![2, 0], 1));
        assert_eq!(filled.lacks, ExactRatio::from(7_u128));
    }

    #[test]
    fn ck874_whole_numbers_fill_as_ratios_do() {
        for (need, limits) in [(13, [3, 0]), (13, [1, 10]), (13, [0, 0]), (0, [5, 5])] {
            let grant = |at: usize, asked: u128| Ok(asked.min(limits[at]));
            let whole = fill(&need, [5_u128, 2], grant).unwrap();
            let ratio = |units: u128| ExactRatio::from(units);
            let exact = fill(&ratio(need), &[ratio(5), ratio(2)], grant).unwrap();
            assert_eq!(whole.units, exact.units);
            assert_eq!(ratio(whole.covered), exact.covered);
            assert_eq!(ratio(whole.lacks), exact.lacks);
        }
    }

    #[test]
    fn ck872_a_worthless_candidate_is_refused() {
        for useful in [ExactRatio::ZERO, ExactRatio::from_signed(-1, 2)] {
            assert!(fill(&ExactRatio::ONE, &[useful], |_, asked| Ok(asked)).is_err());
        }
        assert!(
            fill(&ExactRatio::ONE, &[ExactRatio::ONE], |_, asked| Ok(
                asked + 1
            ))
            .is_err()
        );
    }
}
