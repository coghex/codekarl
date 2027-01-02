//! How many units may leave a stock that several homes own, for grain, feed and fuel alike (CK-887, CK-890, CK-895).

use super::wide_shares;
use crate::{DataError, missing_data};

fn fail() -> DataError {
    missing_data(
        "stock.shares".into(),
        "shares and needs do not fit the stock",
    )
}

/// How many of `wanted` units may leave a joint stock of so many, so that after any part of them the owners still get what each of them
/// `needs` when the rest is divided by their `shares`.
///
/// # Errors
/// Returns an error for a state that does not fit the rules, or if an amount does not fit.
pub fn may_leave(
    there: u64,
    shares: &[u64],
    needs: &[(usize, u64)],
    wanted: u64,
) -> Result<u64, DataError> {
    let all = shares.iter().map(|&share| u128::from(share)).sum::<u128>();
    // With so many left everybody has enough, even without the units that the remainders give.
    let mut enough = 0_u128;
    for &(pop, need) in needs {
        let share = shares.get(pop).copied().filter(|&share| share > 0);
        let units = u128::from(need).checked_mul(all).ok_or_else(fail)?;
        enough = enough.max(units.div_ceil(share.ok_or_else(fail)?.into()));
    }
    let wanted = wanted.min(there);
    let spare = u128::from(there).saturating_sub(enough);
    let mut leave = u64::try_from(spare).unwrap_or(u64::MAX).min(wanted);
    while leave < wanted {
        let parts = wide_shares((there - leave - 1).into(), shares).map_err(|_| fail())?;
        if needs.iter().any(|&(pop, need)| parts[pop] < need.into()) {
            break;
        }
        leave += 1;
    }
    Ok(leave)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ck895_what_is_left_of_a_joint_stock_is_enough_after_any_part_of_it() {
        for (there, shares, needs, wanted, leave) in [
            (2, vec![1, 1], vec![(1, 1)], 1, 0),
            (3, vec![1, 1], vec![(1, 1)], 2, 1),
            (1, vec![1, 1], vec![], 1, 1),
            // Of the three that are left the odd one is the first owner's.
            (5, vec![1, 1], vec![(0, 2)], 3, 2),
            (100, vec![1, 3], vec![(0, 10), (1, 30)], 60, 60),
            (100, vec![1, 3], vec![(0, 10), (1, 60)], 60, 20),
            // No more leaves than is there.
            (4, vec![1, 1], vec![], 9, 4),
        ] {
            let found = may_leave(there, &shares, &needs, wanted).unwrap();
            assert_eq!(found, leave, "{there} {shares:?} {needs:?}");
        }
        let mut stopped = 0;
        for shares in [vec![1, 1], vec![14, 14, 72], vec![5, 0, 3, 1], vec![999, 1]] {
            for there in 0..60_u64 {
                let lots = wide_shares(there.into(), &shares).unwrap();
                for part in 0..=4 {
                    // Each owner needs this part of its lot, the last one all of it.
                    let needs = lots.iter().enumerate().map(|(pop, &lot)| {
                        let lot = u64::try_from(lot).unwrap();
                        (
                            pop,
                            if pop + 1 == shares.len() {
                                lot
                            } else {
                                lot * part / 4
                            },
                        )
                    });
                    let needs: Vec<_> = needs.filter(|row| row.1 > 0).collect();
                    let wanted = there - needs.iter().map(|row| row.1).sum::<u64>();
                    let leave = may_leave(there, &shares, &needs, wanted).unwrap();
                    let fed = |gone: u64| {
                        let lots = wide_shares((there - gone).into(), &shares).unwrap();
                        needs.iter().all(|&(pop, need)| lots[pop] >= need.into())
                    };
                    assert!((0..=leave).all(fed), "{there} {shares:?} {needs:?}");
                    assert!(leave == wanted || !fed(leave + 1));
                    stopped += usize::from(leave < wanted);
                }
            }
        }
        assert!(stopped > 200, "{stopped}");
    }
}
