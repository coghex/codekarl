//! Fair payments in whole goods, and the bounded search for how much one buyer takes (CK-656).

use crate::DataError;

/// Payments one search may work out, fair or not.
const TRIES: u32 = 24;

/// One good the buyer can pay with, in payment order.
#[derive(Clone, Copy)]
pub(super) struct PayGood {
    pub(super) good: usize,
    /// What the seller counts one unit as worth. Never zero.
    pub(super) worth: u128,
    /// The most units the seller would take.
    pub(super) most: u128,
}

/// Units of each good that pay for one amount.
pub(super) type Basket = Vec<(usize, u64)>;

enum Payment {
    Fair(Basket),
    /// Nothing fits. Holds the largest worth in whole units that stayed under the price.
    None(u128),
    OutOfTries,
}

/// At least the price, and no more than a tenth of what is given lies above it.
fn is_fair(paid: u128, cost: u128) -> bool {
    paid.checked_sub(cost).is_some_and(|over| over <= paid / 10)
}

/// Biggest surplus first, with the last unit rounded up.
fn rounded_up(goods: &[PayGood], cost: u128) -> Option<(Vec<u128>, u128)> {
    let mut left = cost;
    let mut paid = 0_u128;
    let mut units = vec![0; goods.len()];
    for (unit, item) in units.iter_mut().zip(goods) {
        *unit = left.div_ceil(item.worth).min(item.most);
        let worth = unit.checked_mul(item.worth)?;
        paid = paid.checked_add(worth)?;
        left = left.saturating_sub(worth);
    }
    (left == 0).then_some((units, paid))
}

/// Whole units that fit under the price, then one unit of the least valuable good left.
/// Returns the worth under the price beside the finished payment.
fn topped_up(
    goods: &[PayGood],
    cost: u128,
    left_out: Option<usize>,
) -> (u128, Option<(Vec<u128>, u128)>) {
    let mut left = cost;
    let mut units = vec![0; goods.len()];
    for (index, item) in goods.iter().enumerate() {
        if left_out != Some(index) {
            units[index] = (left / item.worth).min(item.most);
            left -= units[index] * item.worth;
        }
    }
    let under = cost - left;
    if left == 0 {
        return (under, Some((units, under)));
    }
    let least = goods
        .iter()
        .enumerate()
        .filter(|&(index, item)| left_out != Some(index) && units[index] < item.most)
        .min_by_key(|(_, item)| item.worth);
    let paid = least.and_then(|(index, item)| {
        units[index] += 1;
        Some((units, under.checked_add(item.worth)?))
    });
    (under, paid)
}

fn payment(goods: &[PayGood], cost: u128, tries: &mut u32) -> Payment {
    let kinds = if goods.len() < 2 {
        2
    } else {
        2 + goods.len().min(3)
    };
    let mut most_under = 0;
    for kind in 0..kinds {
        if *tries == TRIES {
            return Payment::OutOfTries;
        }
        *tries += 1;
        let found = if kind == 0 {
            rounded_up(goods, cost)
        } else {
            let (under, found) = topped_up(goods, cost, kind.checked_sub(2));
            most_under = most_under.max(under);
            found
        };
        let Some((units, paid)) = found else { continue };
        if !is_fair(paid, cost) {
            continue;
        }
        let basket: Option<Basket> = units
            .iter()
            .zip(goods)
            .filter(|&(&units, _)| units > 0)
            .map(|(&units, item)| Some((item.good, u64::try_from(units).ok()?)))
            .collect();
        if let Some(basket) = basket {
            return Payment::Fair(basket);
        }
    }
    Payment::None(most_under)
}

/// Finds an amount from `start` down that has a fair payment and passes `check`, and returns what
/// `check` made of the largest one found. A few possible trades are missed, by design.
pub(super) fn search<T>(
    goods: &[PayGood],
    price: u128,
    start: u64,
    first_pass_only: bool,
    mut check: impl FnMut(u64, &Basket) -> Result<Option<T>, DataError>,
) -> Result<Option<T>, DataError> {
    let (mut passed, mut failed, mut amount) = (0, start, start);
    let mut tries = 0;
    let mut best = None;
    while amount > 0 {
        let mut jump = None;
        match u128::from(amount)
            .checked_mul(price)
            .map(|cost| payment(goods, cost, &mut tries))
        {
            Some(Payment::OutOfTries) => break,
            Some(Payment::Fair(basket)) => {
                if let Some(plan) = check(amount, &basket)? {
                    best = Some(plan);
                    if first_pass_only || amount == start {
                        break;
                    }
                    passed = amount;
                } else {
                    failed = amount;
                }
            }
            Some(Payment::None(under)) => {
                failed = amount;
                jump = under
                    .checked_div(price)
                    .and_then(|units| u64::try_from(units).ok())
                    .filter(|&units| passed < units && units < failed);
            }
            None => failed = amount,
        }
        if failed - passed < 2 {
            break;
        }
        amount = jump.unwrap_or(passed + (failed - passed) / 2);
    }
    Ok(best)
}
