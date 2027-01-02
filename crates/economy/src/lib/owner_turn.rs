//! A household's turn at the buildings it owns together with others (CK-744): of what is there it takes at most its share.

use super::{DataError, food_energy::plate::Foods, largest_remainder, missing_data};
use std::collections::BTreeMap;

#[cfg(test)]
#[path = "owner_turn_tests.rs"]
mod tests;

/// What a household takes from under one limit of a draw. Draws under the same limit share one count.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum TurnPool {
    /// A good's free stock: neither locked nor kept back by the building.
    Free(usize),
    /// A good's stock set aside for work, without a workshop's month.
    SetAside(usize),
    /// A good's stock in a workshop's month of materials.
    WorkshopMonth(usize),
    /// A good's stock that backs a repair.
    Repairs(usize),
    /// The wood that lies in a building for the fires of its salt pans.
    Firewood(usize),
    /// The heads of a species that the household may kill.
    Herd(usize),
}

/// A household's place in one pass over the households, and what it has taken in it. It lives for that turn and is never saved.
#[derive(Debug, Default)]
pub struct OwnerTurn<'a> {
    /// The household whose turn it is, and the households the pass goes past without a turn. `None` outside a pass.
    pass: Option<(usize, &'a [bool])>,
    taken: BTreeMap<(usize, TurnPool), u64>,
    /// At a meal, what the household may still take of fresh food, in place of its share of what is there (CK-793).
    rights: Option<&'a mut FreshRights>,
}

/// Test-fixture wrapper for `OwnerTurn` so integration tests can invoke noon meal helpers directly.
#[cfg(any(test, feature = "test-fixtures"))]
pub struct TestOwnerTurn<'a>(pub(crate) OwnerTurn<'a>);

impl<'a> OwnerTurn<'a> {
    /// A turn of the household `pop` in a pass that goes past the households marked in `passed_over`.
    #[must_use]
    pub fn of(pop: usize, passed_over: &'a [bool]) -> Self {
        Self {
            pass: Some((pop, passed_over)),
            taken: BTreeMap::new(),
            rights: None,
        }
    }

    /// The same turn at a meal, whose fresh food goes by rights.
    pub(crate) fn with_rights(mut self, rights: &'a mut FreshRights) -> Self {
        self.rights = Some(rights);
        self
    }

    /// What the household may still take by its right of the `there` units of a good. None where no right counts.
    pub(crate) fn right(&self, building: usize, good: usize, there: u64) -> Option<u64> {
        let rights = self.rights.as_ref().filter(|rights| rights.hold(good))?;
        let (pop, _) = self.pass?;
        Some(rights.most(pop, building, good, there))
    }

    /// A draw outside any pass, which this rule does not limit.
    #[must_use]
    pub fn outside() -> Self {
        Self::default()
    }

    /// How many more of the `there` units the household may take now: its share of what was there when its turn began among the owners
    /// whose turn has not come, to the nearest unit and a half up, less what it has taken since.
    #[must_use]
    pub fn most(&self, shares: &[u64], building: usize, pool: TurnPool, there: u64) -> u64 {
        let Some((pop, passed_over)) = self.pass else {
            return there;
        };
        if let TurnPool::Free(good) = pool
            && let Some(right) = self.right(building, good, there)
        {
            return right;
        }
        if shares.iter().filter(|share| **share > 0).count() < 2 {
            return there;
        }
        let share = u128::from(shares.get(pop).copied().unwrap_or(0));
        if share == 0 {
            return 0;
        }
        let waiting = shares
            .iter()
            .enumerate()
            .filter(|&(owner, _)| owner >= pop || passed_over.get(owner) == Some(&true))
            .map(|(_, share)| u128::from(*share))
            .sum::<u128>();
        let taken = u128::from(self.taken.get(&(building, pool)).copied().unwrap_or(0));
        let part = (2 * (u128::from(there) + taken) * share + waiting) / (2 * waiting);
        u64::try_from(part.saturating_sub(taken)).map_or(there, |most| most.min(there))
    }

    /// Counts what the household really took.
    pub fn took(&mut self, building: usize, pool: TurnPool, units: u64) {
        if let (Some((pop, _)), TurnPool::Free(good), Some(rights)) =
            (self.pass, pool, &mut self.rights)
        {
            rights.took(pop, building, good, units);
        }
        if self.pass.is_some() && units > 0 {
            *self.taken.entry((building, pool)).or_default() += units;
        }
    }
}

/// What each home may still take of the fresh food in the stores it shares, for the meal of one evening (CK-793). It is never saved.
///
/// Unlike a turn, it keeps a home's part for it while the others eat: what a home leaves is there when it comes again, and nobody else takes
/// it.
#[derive(Debug)]
pub struct FreshRights {
    /// Which goods are fresh food.
    fresh: Vec<bool>,
    /// By building and good, the units each household may still take.
    open: BTreeMap<(usize, usize), Vec<u64>>,
}

impl FreshRights {
    /// The rights to these fresh foods, with nothing opened yet.
    #[must_use]
    pub fn new(foods: &Foods) -> Self {
        Self {
            fresh: foods.are_fresh().to_vec(),
            open: BTreeMap::new(),
        }
    }

    /// The rights of a building's workers' homes in their part, where food that keeps goes by rights too (CK-796).
    pub(crate) fn of_workers(goods: usize) -> Self {
        Self {
            fresh: vec![true; goods],
            open: BTreeMap::new(),
        }
    }

    /// The rights of a building's owners' homes in the food that keeps which it has set aside for its recipes (CK-795).
    #[must_use]
    pub fn of_recipes(goods: usize) -> Self {
        Self::of_workers(goods)
    }

    /// Whether what a home takes of a good goes by these rights.
    #[must_use]
    pub fn hold(&self, good: usize) -> bool {
        self.fresh[good]
    }

    /// Divides `units` that a store holds free among the households by their shares, the odd units by the largest remainder and to the
    /// earlier household where two are equal. A household that does not eat has no share here.
    ///
    /// # Errors
    /// Returns an error when the parts cannot be worked out.
    pub fn divide(
        &mut self,
        building: usize,
        good: usize,
        units: u64,
        shares: &[u64],
    ) -> Result<(), DataError> {
        if units == 0 {
            return Ok(());
        }
        let row = parts(units, shares)?;
        let open = self
            .open
            .entry((building, good))
            .or_insert_with(|| vec![0; shares.len()]);
        for (open, units) in open.iter_mut().zip(row) {
            *open += units;
        }
        Ok(())
    }

    /// How many of the `there` units the household may still take.
    #[must_use]
    pub fn most(&self, pop: usize, building: usize, good: usize, there: u64) -> u64 {
        self.open
            .get(&(building, good))
            .and_then(|row| row.get(pop))
            .map_or(0, |open| there.min(*open))
    }

    /// Counts what the household really took.
    pub fn took(&mut self, pop: usize, building: usize, good: usize, units: u64) {
        if let Some(open) = self
            .open
            .get_mut(&(building, good))
            .and_then(|row| row.get_mut(pop))
        {
            *open = open.saturating_sub(units);
        }
    }

    /// The stores and the foods in which rights are open, as pairs of a building and a good.
    #[must_use]
    pub fn stores(&self) -> Vec<(usize, usize)> {
        self.open.keys().copied().collect()
    }

    /// Where a store holds less of a food than the rights still open in it, divides the `there` units that are left among them by those
    /// rights.
    ///
    /// # Errors
    /// Returns an error when the parts cannot be worked out.
    pub fn fit(&mut self, building: usize, good: usize, there: u64) -> Result<(), DataError> {
        if let Some(row) = self.open.get_mut(&(building, good)) {
            let open = row.iter().map(|&units| u128::from(units)).sum::<u128>();
            if open > there.into() {
                *row = parts(there, row)?;
            }
        }
        Ok(())
    }
}

fn parts(units: u64, weights: &[u64]) -> Result<Vec<u64>, DataError> {
    largest_remainder(units, weights)
        .map_err(|problem| missing_data("food.rights".to_owned(), problem))
}
