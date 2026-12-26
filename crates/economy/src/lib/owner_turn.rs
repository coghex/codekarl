//! A household's turn at the buildings it owns together with others (CK-744): of what is there it takes at most its share.

use std::collections::BTreeMap;

#[cfg(test)]
#[path = "owner_turn_tests.rs"]
mod tests;

/// What a household takes from under one limit of a draw. Draws under the same limit share one count.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum TurnPool {
    /// A good's free stock: neither locked nor kept back by the building.
    Free(usize),
    /// A good's stock set aside for work, without a workshop's month.
    SetAside(usize),
    /// A good's stock in a workshop's month of materials.
    WorkshopMonth(usize),
    /// A good's stock that backs a repair.
    Repairs(usize),
    /// The heads of a species that the household may kill.
    Herd(usize),
}

/// A household's place in one pass over the households, and what it has taken in it. It lives for that turn and is never saved.
#[derive(Debug, Default)]
pub(crate) struct OwnerTurn<'a> {
    /// The household whose turn it is, and the households the pass goes past without a turn. `None` outside a pass.
    pass: Option<(usize, &'a [bool])>,
    taken: BTreeMap<(usize, TurnPool), u64>,
}

impl<'a> OwnerTurn<'a> {
    /// A turn of the household `pop` in a pass that goes past the households marked in `passed_over`.
    pub(crate) fn of(pop: usize, passed_over: &'a [bool]) -> Self {
        Self {
            pass: Some((pop, passed_over)),
            taken: BTreeMap::new(),
        }
    }

    /// A draw outside any pass, which this rule does not limit.
    pub(crate) fn outside() -> Self {
        Self::default()
    }

    /// How many more of the `there` units the household may take now: its share of what was there when its turn began among the owners
    /// whose turn has not come, to the nearest unit and a half up, less what it has taken since.
    pub(crate) fn most(&self, shares: &[u64], building: usize, pool: TurnPool, there: u64) -> u64 {
        let Some((pop, passed_over)) = self.pass else {
            return there;
        };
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
    pub(crate) fn took(&mut self, building: usize, pool: TurnPool, units: u64) {
        if self.pass.is_some() && units > 0 {
            *self.taken.entry((building, pool)).or_default() += units;
        }
    }
}
