//! What each building made in the month so far, and what it still keeps of that.

use super::{add_stock, error};
use crate::{DataError, PlaceState, Rules};

/// Both counts are by building and good, and both are cleared at payday.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct MonthMake {
    /// Units of the month's make that the building still holds; its older stock leaves first.
    pub(super) kept: Vec<Vec<u64>>,
    /// Units made in the month, wherever they went, less what the building's own recipes and upkeep used of them (CK-689).
    /// The workers' share is reckoned on these. Not stock: no holding and no ledger counts them.
    pub(super) made: Vec<Vec<u64>>,
}

impl MonthMake {
    pub(super) fn new(rules: &Rules, place: &PlaceState) -> Self {
        let empty = vec![vec![0; rules.goods.len()]; place.buildings.len()];
        Self {
            kept: empty.clone(),
            made: empty,
        }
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
        let mut next = self.clone();
        for (total, day) in next
            .kept
            .iter_mut()
            .zip(kept)
            .chain(next.made.iter_mut().zip(made))
        {
            add_stock(total, day)?;
        }
        *self = next;
        Ok(())
    }

    pub(super) fn clear(&mut self) {
        for row in self.kept.iter_mut().chain(&mut self.made) {
            row.fill(0);
        }
    }
}
