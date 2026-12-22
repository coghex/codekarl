//! Monthly historical distribution of the retained make after operational protection.

use super::{
    Holding, PlaceLedger, Receipts, add, compute_protection, error, stock_rows, surplus::Lot,
};
use crate::{
    BuildingState, BuildingType, DataError, Date, Good, PlaceState, Rules, building_job_pools,
    largest_remainder, owner_shares_readonly, staffed_job_days, working_method_levels,
};
use ck_sim::exact_ratio::ExactRatio;

pub(super) struct Payday {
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
        monthly_make: &mut [Vec<u64>],
        ledger: &mut PlaceLedger,
        receipts: &Receipts,
    ) -> Result<(), DataError> {
        let stock = stock_rows(place)?;
        let protection = compute_protection(rules, place, &stock, day.year, None)?;
        let owners = (0..place.buildings.len())
            .map(|b| owner_shares_readonly(place, b).map(|(shares, _)| shares))
            .collect::<Result<Vec<_>, _>>()?;
        for (b, make) in monthly_make.iter_mut().enumerate() {
            let building = &place.buildings[b];
            if building.abandoned || make.iter().all(|&units| units == 0) {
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
            for (g, retained) in make.iter_mut().enumerate() {
                if *retained == 0 {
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
                let distributable = retained.saturating_sub(protected.saturating_sub(old));
                let worker_total = worker_share(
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
                payment.split(place, retained, worker_total, &workers, ledger)?;
                let owner_total = distributable - worker_total;
                if matches!(
                    def.id.as_str(),
                    "farm" | "monastery" | "nunnery" | "demesne"
                ) && household_good(rules, &rules.goods[g])
                    && owners[b].iter().any(|&weight| weight > 0)
                {
                    payment.split(place, retained, owner_total, &owners[b], ledger)?;
                }
            }
        }
        for make in monthly_make {
            make.fill(0);
        }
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

fn worker_share(
    distributable: u64,
    labour_pm: u16,
    workers: &[u64],
    carry: &mut ExactRatio,
) -> Result<u64, DataError> {
    if labour_pm == 0 || workers.iter().all(|&weight| weight == 0) {
        return Ok(0);
    }
    *carry +=
        ExactRatio::from(distributable) * ExactRatio::from_signed(i128::from(labour_pm), 1000);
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
    ) -> Result<(), DataError> {
        if total == 0 {
            return Ok(());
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
        }
        Ok(())
    }
}
