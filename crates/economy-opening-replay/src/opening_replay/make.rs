//! What each building made in the month so far, what it still keeps of that, and what of the food in its store is its workers'.

use super::{add_stock, error, firewood::Firewood, workers_part::WorkersPart};
use crate::{DataError, PlaceState, Rules};

/// The counts are by building and good, and are cleared at payday.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct MonthMake {
    /// Units of the month's make that the building still holds; its older stock leaves first.
    pub(super) kept: Vec<Vec<u64>>,
    /// Units made in the month, wherever they went, less what the building's own recipes and upkeep used of them (CK-689).
    /// The workers' share of goods that are no food is reckoned on these. Not stock: no holding and no ledger counts them.
    pub(super) made: Vec<Vec<u64>>,
    /// The food that is the workers' from the day it is made (CK-796).
    pub(super) part: WorkersPart,
    /// The wood that lies in each store for the fires of its salt pans. It is no make, and no payday clears it (CK-836).
    pub(super) firewood: Firewood,
}

impl MonthMake {
    pub(super) fn new(rules: &Rules, place: &PlaceState) -> Result<Self, DataError> {
        let empty = vec![vec![0; rules.goods.len()]; place.buildings.len()];
        Ok(Self {
            kept: empty.clone(),
            made: empty,
            part: WorkersPart::new(rules, place)?,
            firewood: Firewood::new(rules, place.buildings.len()),
        })
    }

    /// Something left a building's own store, which holds `stock` units of the good now. Older stock leaves first, and both counts are
    /// never more than the store without the wood for its pans' fires.
    pub(super) fn left(
        &mut self,
        building: usize,
        good: usize,
        stock: u64,
    ) -> Result<(), DataError> {
        let stock = stock
            .checked_sub(self.firewood.of(building, good))
            .ok_or_else(|| error("more firewood than the store holds"))?;
        let kept = &mut self.kept[building][good];
        *kept = (*kept).min(stock);
        self.part.clip(building, good, stock)
    }

    /// The building used stock of its own; what that took of its `before` kept units was not made for others.
    pub(super) fn used(
        &mut self,
        building: usize,
        good: usize,
        before: u64,
    ) -> Result<(), DataError> {
        let made = &mut self.made[building][good];
        *made = before
            .checked_sub(self.kept[building][good])
            .and_then(|used| made.checked_sub(used))
            .ok_or_else(|| error("own use exceeds the month's make"))?;
        Ok(())
    }

    /// Add a day's counts, or none of them.
    pub(super) fn commit(&mut self, kept: &[Vec<u64>], made: &[Vec<u64>]) -> Result<(), DataError> {
        let mut next = [self.kept.clone(), self.made.clone()];
        for (totals, days) in next.iter_mut().zip([kept, made]) {
            for (total, day) in totals.iter_mut().zip(days) {
                add_stock(total, day)?;
            }
        }
        [self.kept, self.made] = next;
        Ok(())
    }

    pub(super) fn clear(&mut self) {
        for row in self.kept.iter_mut().chain(&mut self.made) {
            row.fill(0);
        }
    }
}
