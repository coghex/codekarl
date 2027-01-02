//! What a home gives of its own goods: out of its store, and then out of its accounts in the storehouses, in building order (CK-831).

use crate::{
    DataError, PlaceState,
    contracts::PlaceEstateLocks,
    debit_storehouse,
    food_plan::{GrainPlace, Kept},
    missing_data,
    spoilage::{Ages, transfer_remainders},
    storehouses,
};

/// Units of one good that a home gives, by where they lie.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HomeParts {
    /// Out of its own store.
    pub store: u64,
    /// Out of its account in each of these buildings, in their order. None is empty.
    pub accounts: Vec<(usize, u64)>,
}

impl HomeParts {
    /// Up to `units` of a good, as far as the home holds them and no estate does, and without what it has `kept` in each place of a grain
    /// that must be milled. A source whose age cannot be right is an error, also where it gives nothing.
    ///
    /// # Errors
    /// Returns an error for a state that does not fit the rules.
    pub fn of(
        place: &PlaceState,
        locks: Option<&PlaceEstateLocks>,
        pop: usize,
        good: usize,
        units: u64,
        kept: &Kept,
    ) -> Result<Self, DataError> {
        if units == 0 {
            return Ok(Self::default());
        }
        let fail = || missing_data("home.goods".into(), "invalid holding or estate lock");
        let held = *place.pops[pop].stock.get(good).ok_or_else(fail)?;
        let free = locks.map_or(Some(held), |locks| {
            locks.personal_available(pop, good, held)
        });
        let free = free.ok_or_else(fail)?;
        let store = free
            .saturating_sub(kept.at(GrainPlace::Store, good))
            .min(units);
        let key = u32::try_from(good).map_err(|_| fail())?;
        let owner = u32::try_from(pop).map_err(|_| fail())?;
        let sound = |held, ages: Option<&Ages>, problem: &str| {
            let age = ages.map_or(0, |ages| ages.get(key));
            transfer_remainders((held, age), (0, 0), 0, 1)
                .map(|_| ())
                .ok_or_else(|| missing_data("trade.spoilage".into(), problem))
        };
        let ages = &place.pops[pop].consumption.stock_spoilage;
        sound(held, Some(ages), "invalid personal age")?;
        let mut parts = Self {
            store,
            accounts: Vec::new(),
        };
        let mut left = units - store;
        for house in storehouses(&place.buildings) {
            if left == 0 {
                break;
            }
            let held = account(place, house, pop, good).ok_or_else(fail)?;
            let ages = &place.buildings[house].recipe_state.account_spoilage;
            sound(held, ages.get(&owner), "invalid account age")?;
            let free = locks.map_or(Some(held), |locks| {
                locks.account_available(house, pop, good, held)
            });
            let free = free.ok_or_else(fail)?;
            let kept = kept.at(GrainPlace::Account(house), good);
            let taken = free.saturating_sub(kept).min(left);
            if taken > 0 {
                parts.accounts.push((house, taken));
                left -= taken;
            }
        }
        Ok(parts)
    }

    /// The units in all.
    #[must_use]
    pub fn units(&self) -> u64 {
        // They are no more than was asked for.
        self.store + self.accounts.iter().map(|&(_, units)| units).sum::<u64>()
    }

    /// Moves the units out of the home with their age, `into` what holds `held` units of the good already. An error leaves the place
    /// and that age as they were.
    ///
    /// # Errors
    /// Returns an error for a state that does not fit the rules.
    pub fn take(
        &self,
        place: &mut PlaceState,
        pop: usize,
        good: usize,
        mut held: u64,
        into: &mut Ages,
    ) -> Result<(), DataError> {
        if self.units() == 0 {
            return Ok(());
        }
        let fail = || missing_data("home.goods".into(), "invalid holding or its age");
        let key = u32::try_from(good).map_err(|_| fail())?;
        let owner = u32::try_from(pop).map_err(|_| fail())?;
        let mut home = place.pops[pop].consumption.stock_spoilage.clone();
        let mut moved = into.clone();
        let stock = place.pops[pop].stock[good];
        home.transfer(&mut moved, key, stock, self.store, held, 1)
            .ok_or_else(fail)?;
        held = held.checked_add(self.store).ok_or_else(fail)?;
        let mut accounts = Vec::with_capacity(self.accounts.len());
        for &(house, units) in &self.accounts {
            let stock = account(place, house, pop, good).ok_or_else(fail)?;
            let ages = &place.buildings[house].recipe_state.account_spoilage;
            let mut ages = ages.get(&owner).cloned().unwrap_or_default();
            ages.transfer(&mut moved, key, stock, units, held, 1)
                .ok_or_else(fail)?;
            held = held.checked_add(units).ok_or_else(fail)?;
            accounts.push((house, ages));
        }
        self.leave(place, pop, good)?;
        *into = moved;
        place.pops[pop].consumption.stock_spoilage = home;
        for (house, ages) in accounts {
            let all = &mut place.buildings[house].recipe_state.account_spoilage;
            if ages.is_empty() {
                all.remove(&owner);
            } else {
                all.insert(owner, ages);
            }
        }
        Ok(())
    }

    /// Takes the units off what the home holds, and off what lies in each storehouse. Their age stays: this is enough on a copy that is
    /// only counted. All of it is there, or nothing is taken.
    pub(crate) fn leave(
        &self,
        place: &mut PlaceState,
        pop: usize,
        good: usize,
    ) -> Result<(), DataError> {
        let short = || missing_data("home.goods".into(), "the home holds too little");
        let left = place.pops[pop].stock[good]
            .checked_sub(self.store)
            .ok_or_else(short)?;
        for &(house, units) in &self.accounts {
            let held = account(place, house, pop, good).ok_or_else(short)?;
            let lies = *place.buildings[house].stock.get(good).ok_or_else(short)?;
            if held.min(lies) < units {
                return Err(short());
            }
        }
        for &(house, units) in &self.accounts {
            debit_storehouse(&mut place.buildings[house], Some(pop), good, units)?;
        }
        place.pops[pop].stock[good] = left;
        Ok(())
    }

    /// For each source, the units and the age there before the units leave it, and the units that do.
    pub fn sources(
        &self,
        place: &PlaceState,
        pop: usize,
        good: usize,
    ) -> Option<Vec<((u64, u128), u64)>> {
        if self.units() == 0 {
            return Some(Vec::new());
        }
        let key = u32::try_from(good).ok()?;
        let owner = u32::try_from(pop).ok()?;
        let home = &place.pops[pop];
        let age = home.consumption.stock_spoilage.get(key);
        let mut sources = vec![((home.stock[good], age), self.store)];
        for &(house, units) in &self.accounts {
            let ages = &place.buildings[house].recipe_state.account_spoilage;
            let age = ages.get(&owner).map_or(0, |ages| ages.get(key));
            sources.push(((account(place, house, pop, good)?, age), units));
        }
        Some(sources)
    }
}

/// What a home holds of a good in its account in a building.
fn account(place: &PlaceState, house: usize, pop: usize, good: usize) -> Option<u64> {
    let accounts = place.buildings.get(house)?.storehouse_accounts.as_ref()?;
    accounts.pops.get(pop)?.get(good).copied()
}

/// [`account`] for the fixtures of the tests.
#[cfg(any(test, feature = "test-fixtures"))]
pub(crate) fn account_units(
    place: &PlaceState,
    house: usize,
    pop: usize,
    good: usize,
) -> Option<u64> {
    account(place, house, pop, good)
}

#[cfg(test)]
#[path = "home_goods_tests.rs"]
mod tests;
