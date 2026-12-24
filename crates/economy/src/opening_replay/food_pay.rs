//! The food that changes hands at the replayed year's paydays, kept until the year ends (CK-685).

use super::{add, error};
use crate::{DataError, PlaceState, food_energy::FoodHistory, largest_remainder};

/// One payday's food, in kcal by household.
struct Month {
    /// What the workers' pay brought to whoever it landed with.
    received: Vec<u64>,
    /// What the paying buildings' owners gave.
    paid: Vec<u64>,
}

/// Every payday of the replayed year, the first one first.
#[derive(Default)]
pub(super) struct FoodPay {
    paydays: Vec<Month>,
}

/// The units of one good that a payment can add to.
pub(super) struct Holdings {
    pops: Vec<u64>,
    /// The paid household's own account at the storehouse.
    account: u64,
    /// Each building's stock, or a storehouse's common stock.
    shared: Vec<u64>,
}

impl Holdings {
    pub(super) fn of(place: &PlaceState, giver: usize, good: usize) -> Self {
        let accounts = |b: &crate::BuildingState| {
            b.storehouse_accounts
                .as_ref()
                .map_or(0, |accounts| accounts.pops[giver][good])
        };
        Self {
            pops: place.pops.iter().map(|pop| pop.stock[good]).collect(),
            account: place.buildings.iter().map(accounts).sum(),
            shared: place
                .buildings
                .iter()
                .map(|b| {
                    b.storehouse_accounts
                        .as_ref()
                        .map_or(b.stock[good], |accounts| accounts.communal[good])
                })
                .collect(),
        }
    }
}

fn kcal(units: u64, each: u64) -> Result<u64, DataError> {
    units
        .checked_mul(each)
        .ok_or_else(|| error("historical food pay overflow"))
}

/// The exact split play uses. Where nobody owns, nobody is charged or credited.
fn share(row: &mut [u64], owners: &[u64], amount: u64) -> Result<(), DataError> {
    if amount == 0 || owners.iter().all(|&weight| weight == 0) {
        return Ok(());
    }
    for (total, part) in row
        .iter_mut()
        .zip(largest_remainder(amount, owners).map_err(error)?)
    {
        add(total, part)?;
    }
    Ok(())
}

impl FoodPay {
    pub(super) fn open_payday(&mut self, households: usize) {
        self.paydays.push(Month {
            received: vec![0; households],
            paid: vec![0; households],
        });
    }

    /// The owners of the paying building give this food, wherever it then goes.
    pub(super) fn gave(&mut self, owners: &[u64], units: u64, each: u64) -> Result<(), DataError> {
        let month = self
            .paydays
            .last_mut()
            .ok_or_else(|| error("no historical payday"))?;
        share(&mut month.paid, owners, kcal(units, each)?)
    }

    /// Count one household's pay for whoever it landed with: its own store and account for itself, other stores for their
    /// households, and a building's stock for its owners. What was lost is nobody's.
    pub(super) fn landed(
        &mut self,
        giver: usize,
        owners: &[Vec<u64>],
        before: &Holdings,
        after: &Holdings,
        each: u64,
    ) -> Result<(), DataError> {
        let month = self
            .paydays
            .last_mut()
            .ok_or_else(|| error("no historical payday"))?;
        let gained = |new: u64, old: u64| {
            new.checked_sub(old)
                .ok_or_else(|| error("a historical payment took stock"))
        };
        add(
            &mut month.received[giver],
            kcal(gained(after.account, before.account)?, each)?,
        )?;
        for (total, (&new, &old)) in month
            .received
            .iter_mut()
            .zip(after.pops.iter().zip(&before.pops))
        {
            add(total, kcal(gained(new, old)?, each)?)?;
        }
        for (owners, (&new, &old)) in owners.iter().zip(after.shared.iter().zip(&before.shared)) {
            share(&mut month.received, owners, kcal(gained(new, old)?, each)?)?;
        }
        Ok(())
    }

    /// Add the year's paydays to what each household starts by expecting.
    pub(super) fn write(&self, place: &mut PlaceState) -> Result<(), DataError> {
        let write = |history: &mut FoodHistory, row: &dyn Fn(&Month) -> u64| {
            let latest_first = self.paydays.iter().rev().map(row).collect::<Vec<_>>();
            if history.add_past_paydays(&latest_first) {
                Ok(())
            } else {
                Err(error("historical food pay does not fit a year"))
            }
        };
        for (index, pop) in place.pops.iter_mut().enumerate() {
            write(&mut pop.consumption.food_history, &|month| {
                month.received[index]
            })?;
            write(&mut pop.consumption.food_out_history, &|month| {
                month.paid[index]
            })?;
        }
        Ok(())
    }
}
