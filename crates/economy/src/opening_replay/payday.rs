//! Monthly historical distribution of the retained make after operational protection.
//!
//! The workers are owed their share of all the month's make (CK-689) and are paid it from what the building still keeps. Their part of the
//! food is theirs from the day it is made, and payday hands them what is left of it (CK-796).

use super::{
    Holding, PlaceLedger, Receipts, add, compute_protection, error,
    make::MonthMake,
    stock_rows,
    surplus::Lot,
    workers_part::{stock as own_stock, worker_weights},
};
use crate::{DataError, Date, Good, PlaceState, Rules, largest_remainder, owner_shares_readonly};
use ck_sim::exact_ratio::ExactRatio;

pub(super) struct Payday {
    /// What the workers are still owed of goods that are no food, by building and good: fractions, and what the building could not pay.
    pub(super) carry: Vec<Vec<ExactRatio>>,
}

impl Payday {
    pub(super) fn new(rules: &Rules, place: &PlaceState) -> Self {
        Self {
            carry: vec![vec![ExactRatio::ZERO; rules.goods.len()]; place.buildings.len()],
        }
    }

    pub(super) fn pay(
        &mut self,
        rules: &Rules,
        place: &mut PlaceState,
        day: Date,
        monthly_make: &mut MonthMake,
        ledger: &mut PlaceLedger,
        receipts: &Receipts,
    ) -> Result<(), DataError> {
        let stock = stock_rows(place)?;
        let protection = compute_protection(rules, place, &stock, day.year, None)?;
        let owners = (0..place.buildings.len())
            .map(|b| owner_shares_readonly(place, b).map(|(shares, _)| shares))
            .collect::<Result<Vec<_>, _>>()?;
        for b in 0..place.buildings.len() {
            let building = &place.buildings[b];
            if building.abandoned
                || (monthly_make.made[b].iter().all(|&units| units == 0)
                    && monthly_make.part.foods(b).is_empty())
            {
                continue;
            }
            let def = rules
                .buildings
                .iter()
                .find(|def| def.id == building.kind)
                .ok_or_else(|| error("unknown building for payday"))?;
            let workers = worker_weights(def, building, &owners[b])?;
            let holding = if building.storehouse_accounts.is_some() {
                Holding::Communal(b)
            } else {
                Holding::Building(b)
            };
            for (g, item) in rules.goods.iter().enumerate() {
                let (retained, made) = (monthly_make.kept[b][g], monthly_make.made[b][g]);
                if made == 0 && monthly_make.part.held(b, g) == 0 {
                    continue;
                }
                let old = own_stock(&place.buildings[b], g)
                    .checked_sub(retained)
                    .ok_or_else(|| error("retained make exceeds stock"))?;
                let protected = stock[&holding][g] - protection.free[&holding][g];
                let withheld = protected.saturating_sub(old);
                let distributable = retained.saturating_sub(withheld);
                let payment = Payment {
                    rules,
                    receipts,
                    owners: &owners,
                    payer: b,
                    good: g,
                };
                let worker_total = if item.kcal > 0 {
                    payment.pay_part(place, monthly_make, ledger)?
                } else {
                    let total = worker_share(
                        made.saturating_sub(withheld),
                        distributable,
                        def.labour_share_pm,
                        &workers,
                        &mut self.carry[b][g],
                    )?;
                    payment.split(place, monthly_make, total, &workers, ledger)?;
                    total
                };
                let owner_total = distributable.saturating_sub(worker_total);
                if matches!(
                    def.id.as_str(),
                    "farm" | "monastery" | "nunnery" | "demesne"
                ) && household_good(rules, &rules.goods[g])
                    && owners[b].iter().any(|&weight| weight > 0)
                {
                    payment.split(place, monthly_make, owner_total, &owners[b], ledger)?;
                }
            }
        }
        monthly_make.clear();
        Ok(())
    }
}

/// The year is over: each worker's home gets what is left of its portion of every food, so that the game begins without a workers' part.
pub(super) fn pay_the_rest(
    rules: &Rules,
    place: &mut PlaceState,
    make: &mut MonthMake,
    ledger: &mut PlaceLedger,
    receipts: &Receipts,
) -> Result<(), DataError> {
    let owners = (0..place.buildings.len())
        .map(|b| owner_shares_readonly(place, b).map(|(shares, _)| shares))
        .collect::<Result<Vec<_>, _>>()?;
    for payer in 0..place.buildings.len() {
        for good in make.part.foods(payer) {
            let payment = Payment {
                rules,
                receipts,
                owners: &owners,
                payer,
                good,
            };
            payment.pay_part(place, make, ledger)?;
        }
    }
    Ok(())
}

/// Add the share of what was `made` to what is owed, and pay as much of it as is `distributable`.
fn worker_share(
    made: u64,
    distributable: u64,
    labour_pm: u16,
    workers: &[u64],
    carry: &mut ExactRatio,
) -> Result<u64, DataError> {
    if labour_pm == 0 || workers.iter().all(|&weight| weight == 0) {
        return Ok(0);
    }
    *carry += ExactRatio::from(made) * ExactRatio::from_signed(i128::from(labour_pm), 1000);
    let paid = u64::try_from(
        carry
            .floor()
            .min(ExactRatio::from(distributable))
            .to_integer(),
    )
    .map_err(|_| error("historical worker share exceeds u64"))?;
    *carry -= ExactRatio::from(paid);
    Ok(paid)
}

fn household_good(rules: &Rules, good: &Good) -> bool {
    good.kcal > 0
        || good.category_supplied("fuel", 1) > 0
        || good.clothing_person_days > 0
        || crate::meal_energy::burned_daily(rules, good)
        || good.niceties_centi > 0
        || good.luxuries_centi > 0
}

struct Payment<'a> {
    rules: &'a Rules,
    owners: &'a [Vec<u64>],
    receipts: &'a Receipts,
    payer: usize,
    good: usize,
}

impl Payment<'_> {
    fn split(
        &self,
        place: &mut PlaceState,
        make: &mut MonthMake,
        total: u64,
        weights: &[u64],
        ledger: &mut PlaceLedger,
    ) -> Result<(), DataError> {
        if total == 0 {
            return Ok(());
        }
        let shares = largest_remainder(total, weights).map_err(error)?;
        self.hand_out(place, make, shares, ledger)
    }

    /// Pay each worker's home what is left of its portion of a food, and return how much that is in all.
    fn pay_part(
        &self,
        place: &mut PlaceState,
        make: &mut MonthMake,
        ledger: &mut PlaceLedger,
    ) -> Result<u64, DataError> {
        let due = make.part.pay_out(self.payer, self.good)?;
        let total = due.iter().sum();
        self.hand_out(place, make, due, ledger)?;
        Ok(total)
    }

    fn hand_out(
        &self,
        place: &mut PlaceState,
        make: &mut MonthMake,
        shares: Vec<u64>,
        ledger: &mut PlaceLedger,
    ) -> Result<(), DataError> {
        for (pop, units) in shares
            .into_iter()
            .enumerate()
            .filter(|&(_, units)| units > 0)
        {
            let payer = &mut place.buildings[self.payer];
            let mut lot = Lot::withdraw(self.rules, payer, self.good, units)?;
            make.left(self.payer, self.good, own_stock(payer, self.good))?;
            lot.receive_pop(self.rules, &mut place.pops[pop])?;
            let dropped = lot.route(self.rules, place, self.owners, pop, self.receipts)?;
            add(&mut ledger.overflow_loss[self.good], dropped)?;
        }
        Ok(())
    }
}
