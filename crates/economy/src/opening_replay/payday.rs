//! Monthly historical distribution of the retained make after operational protection.
//!
//! The workers are owed their share of all the month's make (CK-689) and are paid it from what the building still keeps.

use super::{
    Holding, PlaceLedger, Receipts, add, compute_protection, error,
    food_pay::{FoodPay, Holdings},
    make::MonthMake,
    stock_rows,
    surplus::Lot,
};
use crate::{
    BuildingState, BuildingType, DataError, Date, Good, PlaceState, Rules, building_job_pools,
    largest_remainder, owner_shares_readonly, staffed_job_days, working_method_levels,
};
use ck_sim::exact_ratio::ExactRatio;

pub(super) struct Payday {
    /// What the workers are still owed, by building and good: fractions, and what the building could not pay.
    pub(super) carry: Vec<Vec<ExactRatio>>,
    /// The food of the workers' pay, for the records each household starts with.
    pub(super) food: FoodPay,
}

impl Payday {
    pub(super) fn new(rules: &Rules, place: &PlaceState) -> Self {
        Self {
            carry: vec![vec![ExactRatio::ZERO; rules.goods.len()]; place.buildings.len()],
            food: FoodPay::default(),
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
        self.food.open_payday(place.pops.len());
        let stock = stock_rows(place)?;
        let protection = compute_protection(rules, place, &stock, day.year, None)?;
        let owners = (0..place.buildings.len())
            .map(|b| owner_shares_readonly(place, b).map(|(shares, _)| shares))
            .collect::<Result<Vec<_>, _>>()?;
        for (b, (kept, made)) in monthly_make
            .kept
            .iter_mut()
            .zip(&monthly_make.made)
            .enumerate()
        {
            let building = &place.buildings[b];
            if building.abandoned || made.iter().all(|&units| units == 0) {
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
            for (g, (retained, &made)) in kept.iter_mut().zip(made).enumerate() {
                if made == 0 {
                    continue;
                }
                let building = &place.buildings[b];
                let held = building
                    .storehouse_accounts
                    .as_ref()
                    .map_or(building.stock[g], |a| a.communal[g]);
                let old = held
                    .checked_sub(*retained)
                    .ok_or_else(|| error("retained make exceeds stock"))?;
                let protected = stock[&holding][g] - protection.free[&holding][g];
                let withheld = protected.saturating_sub(old);
                let distributable = retained.saturating_sub(withheld);
                let worker_total = worker_share(
                    made.saturating_sub(withheld),
                    distributable,
                    def.labour_share_pm,
                    &workers,
                    &mut self.carry[b][g],
                )?;
                let payment = Payment {
                    rules,
                    receipts,
                    owners: &owners,
                    payer: b,
                    good: g,
                };
                payment.split(
                    place,
                    retained,
                    worker_total,
                    &workers,
                    ledger,
                    Some(&mut self.food),
                )?;
                let owner_total = distributable - worker_total;
                if matches!(
                    def.id.as_str(),
                    "farm" | "monastery" | "nunnery" | "demesne"
                ) && household_good(rules, &rules.goods[g])
                    && owners[b].iter().any(|&weight| weight > 0)
                {
                    payment.split(place, retained, owner_total, &owners[b], ledger, None)?;
                }
            }
        }
        monthly_make.clear();
        Ok(())
    }
}

fn worker_weights(
    def: &BuildingType,
    building: &BuildingState,
    owners: &[u64],
) -> Result<Vec<u64>, DataError> {
    let levels = if def.methods.is_empty() {
        vec![building.levels]
    } else {
        working_method_levels(building)?
    };
    let pools = building_job_pools(def, &levels)?;
    building
        .employment
        .iter()
        .zip(owners)
        .map(|(employment, &owner)| {
            if owner > 0 {
                return Ok(0);
            }
            let staffed = staffed_job_days(&pools, employment, 1, 0)?;
            pools
                .iter()
                .zip(staffed)
                .try_fold(0, |mut total, (pool, workers)| {
                    let weight = workers
                        .checked_mul(u64::from(pool.job.wage_weight_pm))
                        .ok_or_else(|| error("historical worker weight overflow"))?;
                    add(&mut total, weight)?;
                    Ok(total)
                })
        })
        .collect()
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
        || rules.ticking_rates_million.contains_key(&good.id)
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
        retained: &mut u64,
        total: u64,
        weights: &[u64],
        ledger: &mut PlaceLedger,
        food: Option<&mut FoodPay>,
    ) -> Result<(), DataError> {
        if total == 0 {
            return Ok(());
        }
        let kcal = self.rules.goods[self.good].kcal;
        let mut food = food.filter(|_| kcal > 0);
        if let Some(food) = &mut food {
            food.gave(&self.owners[self.payer], total, kcal)?;
        }
        let shares = largest_remainder(total, weights).map_err(error)?;
        for (pop, units) in shares
            .into_iter()
            .enumerate()
            .filter(|&(_, units)| units > 0)
        {
            let mut lot = Lot::withdraw(
                self.rules,
                &mut place.buildings[self.payer],
                retained,
                self.good,
                units,
            )?;
            let before = food.is_some().then(|| Holdings::of(place, pop, self.good));
            lot.receive_pop(self.rules, &mut place.pops[pop])?;
            let dropped = lot.route(
                self.rules,
                place,
                self.owners,
                self.payer,
                pop,
                self.receipts,
            )?;
            add(&mut ledger.overflow_loss[self.good], dropped)?;
            if let (Some(food), Some(before)) = (&mut food, before) {
                let after = Holdings::of(place, pop, self.good);
                food.landed(pop, self.owners, &before, &after, kcal)?;
            }
        }
        Ok(())
    }
}
