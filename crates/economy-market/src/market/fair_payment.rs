//! Fair payments in whole goods, and the bounded search for how much one buyer takes (CK-656).

use crate::DataError;

/// Payments one search may work out, fair or not.
const TRIES: u32 = 24;

/// What is on sale or given in payment: a good, or animals that all fetch the same.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Ware {
    pub(super) good: usize,
    /// What one unit fetches, in thousandths of the good's price. Less than all only for animals in poor condition (CK-881).
    pub(super) pm: u16,
}

impl Ware {
    /// The price of one unit, from the price of the good.
    pub(super) fn worth(self, price: u128) -> u128 {
        crate::herd_condition::worth_at(price, self.pm)
    }
}

impl From<usize> for Ware {
    fn from(good: usize) -> Self {
        Self { good, pm: 1000 }
    }
}

/// One ware the buyer can pay with, in payment order.
#[derive(Clone, Copy)]
pub(super) struct PayGood {
    pub(super) ware: Ware,
    /// What the seller counts one unit as worth. Never zero.
    pub(super) worth: u128,
    /// The most units the seller would take.
    pub(super) most: u128,
    /// Whether it is grain from the buyer's last resort. It pays only for what all the goods before it leave open (CK-895).
    pub(super) held: bool,
}

/// What one unit of a sale costs, and the most its buyer bids for one.
#[derive(Clone, Copy)]
pub(super) struct Terms {
    pub(super) price: u128,
    pub(super) bid: u128,
}

/// Units of each ware that pay for one amount.
pub(super) type Basket = Vec<(Ware, u64)>;

enum Payment {
    /// The basket is worth the price of the amount to within a tenth.
    WithinTenth(Basket),
    /// The basket and its worth, which only the bid makes fair, or nothing that fits. Then the largest worth in whole units
    /// that stayed under the price.
    Beyond(Option<(Basket, u128)>, u128),
    OutOfTries,
}

/// At least the price, and no more than a tenth of what is given lies above it.
fn is_fair(paid: u128, cost: u128) -> bool {
    paid.checked_sub(cost).is_some_and(|over| over <= paid / 10)
}

/// In the order of the goods, biggest surplus first, with the last unit rounded up.
fn rounded_up(goods: &[PayGood], cost: u128, units: &mut [u128]) -> Option<u128> {
    let mut left = cost;
    let mut paid = 0_u128;
    units.fill(0);
    for (unit, item) in units.iter_mut().zip(goods) {
        *unit = left.div_ceil(item.worth).min(item.most);
        let worth = unit.checked_mul(item.worth)?;
        paid = paid.checked_add(worth)?;
        left = left.saturating_sub(worth);
    }
    (left == 0).then_some(paid)
}

/// Whole units that fit under the price, then one unit of the least valuable good left.
/// Returns the worth under the price beside the finished payment.
fn topped_up(
    goods: &[PayGood],
    cost: u128,
    left_out: Option<usize>,
    units: &mut [u128],
) -> (u128, Option<u128>) {
    let mut left = cost;
    units.fill(0);
    for (index, item) in goods.iter().enumerate() {
        if left_out != Some(index) {
            units[index] = (left / item.worth).min(item.most);
            left -= units[index] * item.worth;
        }
    }
    let under = cost - left;
    if left == 0 {
        return (under, Some(under));
    }
    let least = goods
        .iter()
        .enumerate()
        .filter(|&(index, item)| left_out != Some(index) && units[index] < item.most)
        .min_by_key(|(_, item)| item.worth);
    let paid = least.and_then(|(index, item)| {
        units[index] += 1;
        under.checked_add(item.worth)
    });
    (under, paid)
}

fn basket_of(goods: &[PayGood], units: &[u128]) -> Option<Basket> {
    units
        .iter()
        .zip(goods)
        .filter(|&(&units, _)| units > 0)
        .map(|(&units, item)| Some((item.ware, u64::try_from(units).ok()?)))
        .collect()
}

/// The first payment within a tenth of `cost`, or else the least that is worth no more than `most`, what the buyer bids for the
/// amount (CK-720).
fn payment(
    goods: &[PayGood],
    cost: u128,
    most: u128,
    tries: &mut u32,
    units: &mut [u128],
) -> Payment {
    let kinds = if goods.iter().any(|item| item.held) {
        // Any other way may leave out something that is free.
        1
    } else if goods.len() < 2 {
        2
    } else {
        2 + goods.len().min(3)
    };
    let mut most_under = 0;
    let mut by_bid: Option<(Basket, u128)> = None;
    for kind in 0..kinds {
        if *tries == TRIES {
            return Payment::OutOfTries;
        }
        *tries += 1;
        let found = if kind == 0 {
            rounded_up(goods, cost, units)
        } else {
            let (under, found) = topped_up(goods, cost, kind.checked_sub(2), units);
            most_under = most_under.max(under);
            found
        };
        let Some(paid) = found else { continue };
        let fair = is_fair(paid, cost);
        let by_bid_only =
            (cost..=most).contains(&paid) && by_bid.as_ref().is_none_or(|&(_, least)| paid < least);
        if !(fair || by_bid_only) {
            continue;
        }
        let Some(basket) = basket_of(goods, units) else {
            continue;
        };
        if fair {
            return Payment::WithinTenth(basket);
        }
        by_bid = Some((basket, paid));
    }
    Payment::Beyond(by_bid, most_under)
}

/// `search_above` from nothing.
#[cfg(test)]
pub(super) fn search<T>(
    goods: &[PayGood],
    terms: Terms,
    start: u64,
    first_pass_only: bool,
    check: impl FnMut(u64, &Basket, u128) -> Result<Option<T>, DataError>,
) -> Result<Option<T>, DataError> {
    search_above(goods, terms, (0, start), first_pass_only, check)
}

/// Finds an amount from `start` down, but more than `above`, that has a fair payment and passes `check`, and returns what
/// `check` made of the largest one found. `check` gets the amount, its payment and what the deal is
/// worth. A few possible trades are missed, by design.
pub(super) fn search_above<T>(
    goods: &[PayGood],
    Terms { price, bid }: Terms,
    (above, start): (u64, u64),
    first_pass_only: bool,
    mut check: impl FnMut(u64, &Basket, u128) -> Result<Option<T>, DataError>,
) -> Result<Option<T>, DataError> {
    let (mut passed, mut failed, mut amount) = (above, start, start);
    let mut tries = 0;
    let mut best = None;
    let mut units_scratch = vec![0_u128; goods.len()];
    while amount > above {
        let units = u128::from(amount);
        let cost = units.checked_mul(price);
        let (offer, under) = match cost {
            None => (None, None),
            Some(cost) => match payment(
                goods,
                cost,
                units.saturating_mul(bid),
                &mut tries,
                &mut units_scratch,
            ) {
                Payment::OutOfTries => break,
                Payment::WithinTenth(basket) => (Some((basket, cost)), None),
                Payment::Beyond(offer, under) => (offer, Some(under)),
            },
        };
        let plan = match offer {
            Some((basket, value)) => check(amount, &basket, value)?,
            None => None,
        };
        let mut jump = None;
        if plan.is_some() {
            best = plan;
            if first_pass_only || amount == start {
                break;
            }
            passed = amount;
        } else {
            failed = amount;
            // Also after a refused payment that only the bid made fair, so that no smaller deal within a tenth is missed.
            jump = under
                .and_then(|under| under.checked_div(price))
                .and_then(|units| u64::try_from(units).ok())
                .filter(|&units| passed < units && units < failed);
        }
        if failed - passed < 2 {
            break;
        }
        amount = jump.unwrap_or(passed + (failed - passed) / 2);
    }
    Ok(best)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ck895_all_that_is_free_pays_before_the_first_held_unit() {
        let pay = |free: u128, held: u128, bags: u64| {
            let good = |good: usize, worth, most, held| PayGood {
                ware: good.into(),
                worth,
                most,
                held,
            };
            let goods = [
                good(0, 45, free, false),
                good(1, 100, held, true),
                good(2, 30, held, true),
            ];
            let terms = Terms { price: 26, bid: 26 };
            search(&goods, terms, bags, false, |bags, basket, _| {
                Ok(Some((bags, basket.clone())))
            })
            .unwrap()
        };
        // 13 bushels and 50 bags are both worth 1,300.
        assert_eq!(pay(0, 13, 50), Some((50, vec![(1.into(), 13)])));
        // The free ones first, and then no more bushels than the rest of the price needs.
        assert_eq!(
            pay(4, 13, 50),
            Some((50, vec![(0.into(), 4), (1.into(), 12)]))
        );
        for free in 0..40 {
            for held in 0..14 {
                for bags in 0..60 {
                    let Some((bags, basket)) = pay(free, held, bags) else {
                        continue;
                    };
                    let units = |good: usize| {
                        basket
                            .iter()
                            .find(|row| row.0.good == good)
                            .map_or(0, |row| u128::from(row.1))
                    };
                    let cost = u128::from(bags) * 26;
                    let given = units(1) + units(2);
                    assert!(given == 0 || units(0) == free, "{free} {held} {bags}");
                    // Without the last of the held units the payment would be too small.
                    let least = if units(2) > 0 { 30 } else { 100 };
                    let paid = units(0) * 45 + units(1) * 100 + units(2) * 30;
                    assert!(paid >= cost && (given == 0 || paid - least < cost));
                }
            }
        }
    }
}
