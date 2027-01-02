//! What dead pops leave locked, and what a place may not use for that.

use crate::contract_data::Resource;
use crate::contract_data::book::ContractBook;
use crate::state_records::condition::RepairSource;
use crate::state_records::{HoldSplit, split_hold};
use ck_sim::{Canonical, CanonicalError, Reader};

/// A dead pop's locked assets, kept at their original locations until settlement.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EstateHold {
    /// Dead pop's stable identity.
    pub pop: u64,
    /// Place at which the assets remain locked.
    pub place: String,
    /// The dead owner's last shares, retained for later deaths before this estate settles.
    pub owner_shares: std::collections::BTreeMap<u32, u16>,
    /// Personal stores by good index.
    pub personal: std::collections::BTreeMap<u32, u64>,
    /// Owned-building locks by building and resource, including live herds.
    pub buildings: std::collections::BTreeMap<u32, std::collections::BTreeMap<Resource, u64>>,
    /// The month-make part of each locked building good; the rest of its lock is old stock.
    pub building_made: std::collections::BTreeMap<u32, std::collections::BTreeMap<u32, u64>>,
    /// Locked private storehouse account balances by building and good.
    pub accounts: std::collections::BTreeMap<u32, std::collections::BTreeMap<u32, u64>>,
}

/// Estate reservations at one place, used to exclude held assets without freeing their storage room.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PlaceEstateLocks {
    pub(crate) personal: std::collections::BTreeMap<(usize, usize), u64>,
    pub(crate) accounts: std::collections::BTreeMap<(usize, usize, usize), u64>,
    /// What estates hold of the goods and animals of each building.
    pub buildings: std::collections::BTreeMap<(usize, Resource), u64>,
    /// Of the goods held in buildings, the part from this month's make.
    pub building_made: std::collections::BTreeMap<(usize, u32), u64>,
    repair_whole: std::collections::BTreeMap<(usize, u32), HoldSplit>,
    pub(crate) building_pantry: std::collections::BTreeMap<(usize, u32), u64>,
    /// Of the holds on building goods, the workers' part of the food (CK-796).
    workers: std::collections::BTreeMap<(usize, u32), HoldSplit>,
    /// Estate ownership shares remain distinct even when the estate holds no stock.
    status_estates: std::collections::BTreeMap<u64, EstateHold>,
}

impl PlaceEstateLocks {
    /// The holds of the estates by pop, also of those that hold no stock.
    #[inline]
    #[must_use]
    pub fn status_estates(&self) -> &std::collections::BTreeMap<u64, EstateHold> {
        &self.status_estates
    }
    /// Set how many animals of a species in a building are held for estates and contracts.
    pub fn set_herd_total(&mut self, building: usize, species: u32, held: u64) {
        let key = (building, Resource::Herd(species));
        if held == 0 {
            self.buildings.remove(&key);
        } else {
            self.buildings.insert(key, held);
        }
    }

    /// Whether no assets are reserved at this place.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.personal.is_empty()
            && self.accounts.is_empty()
            && self.buildings.is_empty()
            && self.building_pantry.is_empty()
    }

    /// Collect the holds of this place for everyone but the workers' homes, payday and a building's own work: the saved holds, and after them
    /// the workers' part of the food. Returns `None` on invalid identities or overflowing totals.
    #[must_use]
    pub fn snapshot(place: &crate::PlaceState, book: &ContractBook) -> Option<Self> {
        let mut locks = Self::before_parts(place, book)?;
        locks.hold_parts(place, &[])?;
        Some(locks)
    }

    /// Hold the workers' part of the food in every building, after the holds that are here already. `reserved` has the units of each good
    /// that a building's recipes have bound today among those holds, by building. They will come from both sides, so what they take of the
    /// part is not held twice.
    #[must_use]
    pub fn hold_parts(&mut self, place: &crate::PlaceState, reserved: &[Vec<u64>]) -> Option<()> {
        for (index, building) in place.buildings.iter().enumerate() {
            for (&good, food) in &building.workers_part.foods {
                if food.counts == 0 {
                    continue;
                }
                let store = building
                    .storehouse_accounts
                    .as_ref()
                    .map_or(&building.stock, |accounts| &accounts.communal);
                let physical = *store.get(good as usize)?;
                let bound = reserved
                    .get(index)
                    .and_then(|row| row.get(good as usize))
                    .copied()
                    .unwrap_or(0);
                let held = self.building_good_split(index, good)?;
                let total = held.old.checked_add(held.made)?;
                let free = physical.checked_sub(total)?;
                let given = building
                    .workers_part
                    .given(good, bound, free.checked_add(bound)?)?;
                let units = food.counts.checked_sub(given)?.min(free);
                if units == 0 {
                    continue;
                }
                let this_month = building.monthly_make.get(&good).copied().unwrap_or(0);
                let made = units.min(this_month.checked_sub(held.made)?);
                self.buildings
                    .insert((index, Resource::Good(good)), total + units);
                if held.made + made > 0 {
                    self.building_made.insert((index, good), held.made + made);
                }
                let old = units - made;
                self.workers.insert((index, good), HoldSplit { old, made });
            }
        }
        Some(())
    }

    /// The units held for a building's workers of a food.
    #[must_use]
    pub fn part(&self, building: usize, good: u32) -> u64 {
        self.workers
            .get(&(building, good))
            .map_or(0, |hold| hold.old + hold.made)
    }

    /// The workers take units of their part, which leave its hold: this month's make first. Returns how many of them are of that make.
    pub fn release_part(&mut self, building: usize, good: u32, units: u64) -> Option<u64> {
        let hold = self.workers.get_mut(&(building, good))?;
        let made = units.min(hold.made);
        hold.made -= made;
        hold.old = hold.old.checked_sub(units - made)?;
        let total = self.buildings.get_mut(&(building, Resource::Good(good)))?;
        *total = total.checked_sub(units)?;
        if *total == 0 {
            self.buildings.remove(&(building, Resource::Good(good)));
        }
        if made > 0 {
            let this_month = self.building_made.get_mut(&(building, good))?;
            *this_month = this_month.checked_sub(made)?;
            if *this_month == 0 {
                self.building_made.remove(&(building, good));
            }
        }
        Some(made)
    }

    /// The holds on a building's goods, in goods order.
    #[must_use]
    pub fn building_rows(&self, building: usize, goods: usize) -> Option<Vec<HoldSplit>> {
        (0..goods)
            .map(|good| self.building_good_split(building, u32::try_from(good).ok()?))
            .collect()
    }

    /// Collect the holds made before the workers' part: the estates' and the repairs'. The workers' homes, payday and a building's own work
    /// go by these. Returns `None` on invalid identities or overflowing totals.
    #[must_use]
    pub fn before_parts(place: &crate::PlaceState, book: &ContractBook) -> Option<Self> {
        let mut locks = Self::default();
        for hold in book.estates.values().filter(|hold| hold.place == place.id) {
            locks.status_estates.insert(hold.pop, hold.clone());
            let pop = place.pops.iter().position(|pop| pop.id == hold.pop)?;
            for (&good, &units) in &hold.personal {
                let key = (pop, usize::try_from(good).ok()?);
                let total = locks.personal.entry(key).or_insert(0_u64);
                *total = total.checked_add(units)?;
            }
            for (&building, goods) in &hold.accounts {
                for (&good, &units) in goods {
                    let key = (
                        usize::try_from(building).ok()?,
                        pop,
                        usize::try_from(good).ok()?,
                    );
                    let total = locks.accounts.entry(key).or_insert(0_u64);
                    *total = total.checked_add(units)?;
                }
            }
            for (&building, resources) in &hold.buildings {
                for (&resource, &units) in resources {
                    let key = (usize::try_from(building).ok()?, resource);
                    let total = locks.buildings.entry(key).or_insert(0_u64);
                    *total = total.checked_add(units)?;
                }
            }
            for (&building, goods) in &hold.building_made {
                for (&good, &amount) in goods {
                    let key = (usize::try_from(building).ok()?, good);
                    let total = locks.building_made.entry(key).or_insert(0_u64);
                    *total = total.checked_add(amount)?;
                }
            }
        }
        // Repair earmarks remain physical stock and room, but are unavailable
        // to every ordinary draw. Estate capture itself still sees whole stock.
        for (building_index, building) in place.buildings.iter().enumerate() {
            for (source, goods) in &building.condition.repair_reserve {
                for (&good, lot) in goods {
                    if matches!(source, RepairSource::Building) && lot.pantry_milli > 0 {
                        locks
                            .building_pantry
                            .insert((building_index, good), lot.pantry_milli);
                    }
                    if lot.earmarked_units == 0 {
                        continue;
                    }
                    match source {
                        RepairSource::Building => {
                            let physical = building
                                .storehouse_accounts
                                .as_ref()
                                .map_or(&building.stock, |accounts| &accounts.communal);
                            let units = *physical.get(usize::try_from(good).ok()?)?;
                            let made = building.monthly_make.get(&good).copied().unwrap_or(0);
                            let before = locks.building_good_split(building_index, good)?;
                            locks.reserve_building_good(
                                building_index,
                                good,
                                units,
                                made,
                                lot.earmarked_units,
                            )?;
                            let after = locks.building_good_split(building_index, good)?;
                            locks.repair_whole.insert(
                                (building_index, good),
                                HoldSplit {
                                    old: after.old.checked_sub(before.old)?,
                                    made: after.made.checked_sub(before.made)?,
                                },
                            );
                        }
                    }
                }
            }
        }
        Some(locks)
    }

    /// Release repair earmarks, never estate holds, for an owner's survival fuel.
    pub fn displace_repair_fuel(
        &mut self,
        building: &mut crate::BuildingState,
        index: usize,
        good: u32,
        units: u64,
    ) -> Option<()> {
        let split = self.repair_whole.get_mut(&(index, good))?;
        let old = units.min(split.old);
        let made = units.checked_sub(old)?;
        split.old -= old;
        split.made = split.made.checked_sub(made)?;
        let lot = building
            .condition
            .repair_reserve
            .get_mut(&RepairSource::Building)?
            .get_mut(&good)?;
        lot.lock(lot.earmarked_units, units).ok()?;
        let held = self.buildings.get_mut(&(index, Resource::Good(good)))?;
        *held = held.checked_sub(units)?;
        if *held == 0 {
            self.buildings.remove(&(index, Resource::Good(good)));
        }
        if made > 0 {
            let held_make = self.building_made.get_mut(&(index, good))?;
            *held_make = held_make.checked_sub(made)?;
            if *held_make == 0 {
                self.building_made.remove(&(index, good));
            }
        }
        Some(())
    }

    pub(crate) fn repair_good_split(&self, building: usize, good: u32) -> HoldSplit {
        self.repair_whole
            .get(&(building, good))
            .copied()
            .unwrap_or_default()
    }

    /// The whole units of a fuel that a building holds for its repairs. None if they do not fit.
    #[must_use]
    pub fn repair_fuel_units(&self, building: usize, good: u32) -> Option<u64> {
        let Some(split) = self.repair_whole.get(&(building, good)) else {
            return Some(0);
        };
        split.old.checked_add(split.made)
    }

    /// Add a temporary recipe reservation to a day's inventory view. The reservation
    /// binds old units first and is discarded with this view after processing.
    pub fn reserve_building_good(
        &mut self,
        building: usize,
        good: u32,
        physical: u64,
        make: u64,
        units: u64,
    ) -> Option<()> {
        let held = self.building_good_split(building, good)?;
        let reservation = split_hold(physical, make, held.old, held.made, units)?;
        let total = held.old.checked_add(held.made)?.checked_add(units)?;
        let reserved_made = held.made.checked_add(reservation.made)?;
        if total != 0 {
            self.buildings
                .insert((building, Resource::Good(good)), total);
        }
        if reserved_made != 0 {
            self.building_made.insert((building, good), reserved_made);
        }
        Some(())
    }

    /// The spendable portion of a personal stock; returns `None` if the hold exceeds stock.
    #[must_use]
    #[inline]
    pub fn personal_available(&self, pop: usize, good: usize, physical: u64) -> Option<u64> {
        physical.checked_sub(*self.personal.get(&(pop, good)).unwrap_or(&0))
    }

    /// The spendable portion of one private account; it does not include communal locks.
    #[must_use]
    #[inline]
    pub fn account_available(
        &self,
        building: usize,
        pop: usize,
        good: usize,
        physical: u64,
    ) -> Option<u64> {
        physical.checked_sub(*self.accounts.get(&(building, pop, good)).unwrap_or(&0))
    }

    /// The spendable portion of a building good or herd; for a storehouse pass the communal balance.
    #[must_use]
    #[inline]
    pub fn building_available(
        &self,
        building: usize,
        resource: Resource,
        physical: u64,
    ) -> Option<u64> {
        physical.checked_sub(*self.buildings.get(&(building, resource)).unwrap_or(&0))
    }

    /// The aggregate old-stock and make portions of this good's building holds.
    #[must_use]
    pub fn building_good_split(&self, building: usize, good: u32) -> Option<HoldSplit> {
        let total = self
            .buildings
            .get(&(building, Resource::Good(good)))
            .copied()
            .unwrap_or(0);
        let made = self
            .building_made
            .get(&(building, good))
            .copied()
            .unwrap_or(0);
        Some(HoldSplit {
            old: total.checked_sub(made)?,
            made,
        })
    }

    /// Validate every lock in `self` against `place` and `rules` without cloning `place`.
    /// Matches the validation semantics of [`Self::supply_view`] identically.
    #[must_use]
    pub fn validate_against(&self, place: &crate::PlaceState, rules: &crate::Rules) -> Option<()> {
        for (&(pop, good), &units) in &self.personal {
            place.pops.get(pop)?.stock.get(good)?.checked_sub(units)?;
        }
        let mut storehouse_stock_debits = std::collections::BTreeMap::<(usize, usize), u64>::new();
        for (&(building_index, pop, good), &units) in &self.accounts {
            let building = place.buildings.get(building_index)?;
            let accounts = building.storehouse_accounts.as_ref()?;
            accounts.pops.get(pop)?.get(good)?.checked_sub(units)?;
            let total = storehouse_stock_debits
                .entry((building_index, good))
                .or_insert(0);
            *total = total.checked_add(units)?;
            building.stock.get(good)?.checked_sub(*total)?;
        }
        for (&(building_index, resource), &units) in &self.buildings {
            let building = place.buildings.get(building_index)?;
            match resource {
                Resource::Good(good) => {
                    let locked_make = self
                        .building_made
                        .get(&(building_index, good))
                        .copied()
                        .unwrap_or(0);
                    if locked_make > 0 {
                        building.monthly_make.get(&good)?.checked_sub(locked_make)?;
                    }
                    let good_index = usize::try_from(good).ok()?;
                    if let Some(accounts) = &building.storehouse_accounts {
                        accounts.communal.get(good_index)?.checked_sub(units)?;
                        let prev = storehouse_stock_debits
                            .get(&(building_index, good_index))
                            .copied()
                            .unwrap_or(0);
                        let total = prev.checked_add(units)?;
                        building.stock.get(good_index)?.checked_sub(total)?;
                    } else {
                        building.stock.get(good_index)?.checked_sub(units)?;
                    }
                }
                Resource::Herd(species) => {
                    building
                        .herds
                        .get(usize::try_from(species).ok()?)?
                        .checked_sub(units)?;
                }
            }
        }
        if self.building_pantry.len() <= 1 {
            for (&(building_index, good), &held) in &self.building_pantry {
                let id = &rules.goods.get(usize::try_from(good).ok()?)?.id;
                place
                    .buildings
                    .get(building_index)?
                    .recipe_state
                    .pantry_milli
                    .get(id)?
                    .checked_sub(held)?;
            }
        } else {
            let mut pantry_debits = std::collections::BTreeMap::<(usize, &str), u64>::new();
            for (&(building_index, good), &held) in &self.building_pantry {
                let id = rules.goods.get(usize::try_from(good).ok()?)?.id.as_str();
                let pantry = &place
                    .buildings
                    .get(building_index)?
                    .recipe_state
                    .pantry_milli;
                let balance = *pantry.get(id)?;
                let total = pantry_debits.entry((building_index, id)).or_insert(0);
                *total = total.checked_add(held)?;
                balance.checked_sub(*total)?;
            }
        }
        Some(())
    }

    /// Build a single building's supply view assuming [`Self::validate_against`] has already passed.
    /// Borrows `place.buildings[building_index]` directly whenever that building has no locks or
    /// repair reserves, otherwise clones only that single [`crate::BuildingState`].
    #[must_use]
    pub fn building_supply_view_unchecked<'a>(
        &self,
        place: &'a crate::PlaceState,
        building_index: usize,
        rules: &crate::Rules,
    ) -> Option<std::borrow::Cow<'a, crate::BuildingState>> {
        let building = place.buildings.get(building_index)?;
        let has_accounts = self
            .accounts
            .range((building_index, 0, 0)..=(building_index, usize::MAX, usize::MAX))
            .next()
            .is_some();
        let has_buildings = self
            .buildings
            .range((building_index, Resource::Good(0))..=(building_index, Resource::Herd(u32::MAX)))
            .next()
            .is_some();
        let has_pantry = self
            .building_pantry
            .range((building_index, 0)..=(building_index, u32::MAX))
            .next()
            .is_some();
        if !has_accounts
            && !has_buildings
            && !has_pantry
            && building.condition.repair_reserve.is_empty()
        {
            return Some(std::borrow::Cow::Borrowed(building));
        }
        let mut view = building.clone();
        for (&(_, pop, good), &units) in self
            .accounts
            .range((building_index, 0, 0)..=(building_index, usize::MAX, usize::MAX))
        {
            crate::debit_storehouse(&mut view, Some(pop), good, units).ok()?;
        }
        for (&(_, resource), &units) in self
            .buildings
            .range((building_index, Resource::Good(0))..=(building_index, Resource::Herd(u32::MAX)))
        {
            match resource {
                Resource::Good(good) => {
                    let locked_make = self
                        .building_made
                        .get(&(building_index, good))
                        .copied()
                        .unwrap_or(0);
                    if locked_make > 0 {
                        let make = view.monthly_make.get_mut(&good)?;
                        *make = make.checked_sub(locked_make)?;
                        if *make == 0 {
                            view.monthly_make.remove(&good);
                        }
                    }
                    let good_index = usize::try_from(good).ok()?;
                    if view.storehouse_accounts.is_some() {
                        crate::debit_storehouse(&mut view, None, good_index, units).ok()?;
                    } else {
                        let stock = view.stock.get_mut(good_index)?;
                        *stock = stock.checked_sub(units)?;
                    }
                }
                Resource::Herd(species) => {
                    let herd = view.herds.get_mut(usize::try_from(species).ok()?)?;
                    *herd = herd.checked_sub(units)?;
                }
            }
        }
        for (&(_, good), &held) in self
            .building_pantry
            .range((building_index, 0)..=(building_index, u32::MAX))
        {
            let id = &rules.goods.get(usize::try_from(good).ok()?)?.id;
            let balance = view.recipe_state.pantry_milli.get_mut(id)?;
            *balance = balance.checked_sub(held)?;
            if *balance == 0 {
                view.recipe_state.pantry_milli.remove(id);
            }
        }
        view.condition.repair_reserve.clear();
        Some(std::borrow::Cow::Owned(view))
    }

    /// The households' own stores less what is held of them, for those that something is held of.
    pub fn free_personal_stocks(
        &self,
        place: &crate::PlaceState,
    ) -> Option<std::collections::BTreeMap<usize, Vec<u64>>> {
        let mut free = std::collections::BTreeMap::new();
        for (&(pop, good), &units) in &self.personal {
            let stock = match free.entry(pop) {
                std::collections::btree_map::Entry::Occupied(entry) => entry.into_mut(),
                std::collections::btree_map::Entry::Vacant(entry) => {
                    entry.insert(place.pops.get(pop)?.stock.clone())
                }
            };
            let left = stock.get_mut(good)?;
            *left = left.checked_sub(units)?;
        }
        Some(free)
    }

    /// Validate all place locks and return a supply view for a single building without cloning
    /// [`crate::PlaceState`]. Matches `self.supply_view(place, rules).map(|v| v.buildings[building_index])`.
    #[must_use]
    pub fn building_supply_view<'a>(
        &self,
        place: &'a crate::PlaceState,
        building_index: usize,
        rules: &crate::Rules,
    ) -> Option<std::borrow::Cow<'a, crate::BuildingState>> {
        self.validate_against(place, rules)?;
        self.building_supply_view_unchecked(place, building_index, rules)
    }

    /// A home's own store without what is held of it. None if any home has less than is held of its own.
    pub fn free_at_home(&self, place: &crate::PlaceState, pop: usize) -> Option<Vec<u64>> {
        for (&(home, good), &units) in &self.personal {
            place.pops.get(home)?.stock.get(good)?.checked_sub(units)?;
        }
        let mut stock = place.pops.get(pop)?.stock.clone();
        for (&(_, good), &units) in self.personal.range((pop, 0)..=(pop, usize::MAX)) {
            stock[good] -= units;
        }
        Some(stock)
    }

    /// Make a supply view with repair pantry balances excluded as well as whole holds.
    #[must_use]
    pub fn supply_view(
        &self,
        place: &crate::PlaceState,
        rules: &crate::Rules,
    ) -> Option<crate::PlaceState> {
        let mut view = self.supply_view_whole(place)?;
        for (&(building, good), &held) in &self.building_pantry {
            let id = &rules.goods.get(usize::try_from(good).ok()?)?.id;
            let pantry = &mut view.buildings.get_mut(building)?.recipe_state.pantry_milli;
            let balance = pantry.get_mut(id)?;
            *balance = balance.checked_sub(held)?;
            if *balance == 0 {
                pantry.remove(id);
            }
        }
        // The view already excludes these holds; clearing their metadata avoids
        // applying the same reservation a second time in forecast planners.
        for building in &mut view.buildings {
            building.condition.repair_reserve.clear();
        }
        Some(view)
    }

    /// Make a read-only inventory view for supply calculations. Do not use it to calculate storage room or commit it as a place.
    /// Returns `None` if a saved hold exceeds its physical source.
    #[must_use]
    fn supply_view_whole(&self, place: &crate::PlaceState) -> Option<crate::PlaceState> {
        let mut view = place.clone();
        view.food_day.set_apart(self.clone());
        for (&(pop, good), &units) in &self.personal {
            let stock = view.pops.get_mut(pop)?.stock.get_mut(good)?;
            *stock = stock.checked_sub(units)?;
        }
        for (&(building, pop, good), &units) in &self.accounts {
            crate::debit_storehouse(view.buildings.get_mut(building)?, Some(pop), good, units)
                .ok()?;
        }
        for (&(building_index, resource), &units) in &self.buildings {
            let building = view.buildings.get_mut(building_index)?;
            match resource {
                Resource::Good(good) => {
                    let locked_make = self
                        .building_made
                        .get(&(building_index, good))
                        .copied()
                        .unwrap_or(0);
                    if locked_make > 0 {
                        let make = building.monthly_make.get_mut(&good)?;
                        *make = make.checked_sub(locked_make)?;
                        if *make == 0 {
                            building.monthly_make.remove(&good);
                        }
                    }
                    let good = usize::try_from(good).ok()?;
                    if building.storehouse_accounts.is_some() {
                        crate::debit_storehouse(building, None, good, units).ok()?;
                    } else {
                        let stock = building.stock.get_mut(good)?;
                        *stock = stock.checked_sub(units)?;
                    }
                }
                Resource::Herd(species) => {
                    let herd = building.herds.get_mut(usize::try_from(species).ok()?)?;
                    *herd = herd.checked_sub(units)?;
                }
            }
        }
        Some(view)
    }
}

/// An owner's share is in what stands past the workers' part (CK-796): that, and what of it no older hold has.
pub(crate) fn past_part(
    building: &crate::BuildingState,
    good: u32,
    units: u64,
    locked: u64,
) -> Option<(u64, u64)> {
    let part = building.workers_part.counts(good);
    let unlocked = units.checked_sub(locked)?.saturating_sub(part);
    Some((units.checked_sub(part)?, unlocked))
}

impl EstateHold {
    /// Preserve earlier estates' saved shares while scaling living owners into the remaining share.
    /// Living weights are in pop order; an empty living vector leaves the remaining share unowned.
    #[must_use]
    pub fn living_shares(living: &[u64], held_shares: &[u16]) -> Option<Vec<u64>> {
        let held = held_shares
            .iter()
            .try_fold(0_u64, |sum, &share| sum.checked_add(u64::from(share)))?;
        let available = 1000_u64.checked_sub(held)?;
        if living.iter().all(|&weight| weight == 0) {
            return Some(vec![0; living.len()]);
        }
        crate::largest_remainder(available, living).ok()
    }

    /// Lock a dying pop's assets using its last living ownership shares in whole per-mille.
    /// `already_locked` combines earlier estate building locks; each new lock is capped by the physical remainder.
    /// Returns `None` for invalid dimensions, shares, existing locks, or arithmetic.
    #[must_use]
    pub fn capture(
        place: &crate::PlaceState,
        pop: usize,
        shares: &[u64],
        already_locked: &std::collections::BTreeMap<(u32, Resource), u64>,
    ) -> Option<Self> {
        use std::collections::BTreeMap;
        if shares.len() != place.buildings.len() || shares.iter().any(|&share| share > 1000) {
            return None;
        }
        let owner = place.pops.get(pop)?;
        let mut hold = Self {
            pop: owner.id,
            place: place.id.clone(),
            owner_shares: BTreeMap::new(),
            personal: BTreeMap::new(),
            buildings: BTreeMap::new(),
            building_made: BTreeMap::new(),
            accounts: BTreeMap::new(),
        };
        for (good, &units) in owner
            .stock
            .iter()
            .enumerate()
            .filter(|(_, units)| **units > 0)
        {
            hold.personal.insert(u32::try_from(good).ok()?, units);
        }
        for (index, building) in place.buildings.iter().enumerate() {
            let slot = u32::try_from(index).ok()?;
            if shares[index] > 0 {
                hold.owner_shares
                    .insert(slot, u16::try_from(shares[index]).ok()?);
            }
            if let Some(accounts) = &building.storehouse_accounts {
                let mut saved = BTreeMap::new();
                for (good, &units) in accounts
                    .pops
                    .get(pop)?
                    .iter()
                    .enumerate()
                    .filter(|(_, units)| **units > 0)
                {
                    saved.insert(u32::try_from(good).ok()?, units);
                }
                if !saved.is_empty() {
                    hold.accounts.insert(slot, saved);
                }
                // A storehouse's physical stock also contains other pops' private accounts.
                // Ownership locks apply only to the communal account, separately from this pop's private account.
                let mut communal_locks = BTreeMap::new();
                for (good, &units) in accounts.communal.iter().enumerate() {
                    let good = u32::try_from(good).ok()?;
                    let resource = Resource::Good(good);
                    let locked = *already_locked.get(&(slot, resource)).unwrap_or(&0);
                    let (units, unlocked) = past_part(building, good, units, locked)?;
                    let share =
                        u64::try_from(u128::from(units) * u128::from(shares[index]) / 1000).ok()?;
                    if share.min(unlocked) > 0 {
                        communal_locks.insert(resource, share.min(unlocked));
                    }
                }
                for (species, &units) in building.herds.iter().enumerate() {
                    let resource = Resource::Herd(u32::try_from(species).ok()?);
                    let unlocked =
                        units.checked_sub(*already_locked.get(&(slot, resource)).unwrap_or(&0))?;
                    let share =
                        u64::try_from(u128::from(units) * u128::from(shares[index]) / 1000).ok()?;
                    if share.min(unlocked) > 0 {
                        communal_locks.insert(resource, share.min(unlocked));
                    }
                }
                if !communal_locks.is_empty() {
                    hold.buildings.insert(slot, communal_locks);
                }
                continue;
            }
            let mut saved = BTreeMap::new();
            for (index, &units) in building.stock.iter().enumerate() {
                let good = u32::try_from(index).ok()?;
                let resource = Resource::Good(good);
                let locked = *already_locked.get(&(slot, resource)).unwrap_or(&0);
                let (units, unlocked) = past_part(building, good, units, locked)?;
                let share = u64::try_from(
                    u128::from(units) * u128::from(shares[usize::try_from(slot).ok()?]) / 1000,
                )
                .ok()?;
                if share.min(unlocked) > 0 {
                    saved.insert(resource, share.min(unlocked));
                }
            }
            for (index, &units) in building.herds.iter().enumerate() {
                let resource = Resource::Herd(u32::try_from(index).ok()?);
                let unlocked =
                    units.checked_sub(*already_locked.get(&(slot, resource)).unwrap_or(&0))?;
                let share = u64::try_from(
                    u128::from(units) * u128::from(shares[usize::try_from(slot).ok()?]) / 1000,
                )
                .ok()?;
                if share.min(unlocked) > 0 {
                    saved.insert(resource, share.min(unlocked));
                }
            }
            if !saved.is_empty() {
                hold.buildings.insert(slot, saved);
            }
        }
        Some(hold)
    }
}

impl Canonical for EstateHold {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        self.pop.encode(out)?;
        self.place.encode(out)?;
        self.owner_shares.encode(out)?;
        self.personal.encode(out)?;
        self.buildings.encode(out)?;
        self.building_made.encode(out)?;
        self.accounts.encode(out)
    }

    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        let pop = u64::decode(input)?;
        let place = String::decode(input)?;
        if place.is_empty() {
            return Err(CanonicalError::BadTag {
                ty: "estate place",
                tag: 0,
            });
        }
        let owner_shares = std::collections::BTreeMap::<u32, u16>::decode(input)?;
        if owner_shares
            .values()
            .any(|share| *share == 0 || *share > 1000)
        {
            return Err(CanonicalError::BadTag {
                ty: "estate owner share",
                tag: 0,
            });
        }
        let personal = std::collections::BTreeMap::decode(input)?;
        let buildings: std::collections::BTreeMap<u32, std::collections::BTreeMap<Resource, u64>> =
            std::collections::BTreeMap::decode(input)?;
        let building_made: std::collections::BTreeMap<u32, std::collections::BTreeMap<u32, u64>> =
            std::collections::BTreeMap::decode(input)?;
        if building_made.iter().any(|(building, goods)| {
            goods.iter().any(|(good, made)| {
                *made == 0
                    || buildings
                        .get(building)
                        .and_then(|values| values.get(&Resource::Good(*good)))
                        .is_none_or(|total| made > total)
            })
        }) {
            return Err(CanonicalError::BadTag {
                ty: "estate made lock",
                tag: 0,
            });
        }
        Ok(Self {
            pop,
            place,
            owner_shares,
            personal,
            buildings,
            building_made,
            accounts: std::collections::BTreeMap::decode(input)?,
        })
    }
}

/// Apply a newly captured estate to repair backing on the staged place.
/// The caller has already captured the estate and commits the staged place
/// and book together, so any error leaves the live state unchanged.
///
/// # Errors
/// Returns an error if the estate is missing, or does not fit the place.
pub fn apply_estate_capture(
    place: &mut crate::PlaceState,
    book: &ContractBook,
    dead: u64,
) -> Result<(), &'static str> {
    use Resource;
    let hold = book.estates.get(&dead).ok_or("repair estate missing")?;
    if hold.place != place.id {
        return Err("repair estate place mismatch");
    }
    for (&building_index, resources) in &hold.buildings {
        let building = place
            .buildings
            .get_mut(building_index as usize)
            .ok_or("repair estate building missing")?;
        for (&resource, &new_lock) in resources {
            let Resource::Good(good_index) = resource else {
                continue;
            };
            let previous = book
                .estates
                .iter()
                .filter(|(id, other)| **id != dead && other.place == place.id)
                .try_fold(0_u64, |sum, (_, other)| {
                    sum.checked_add(
                        other
                            .buildings
                            .get(&building_index)
                            .and_then(|goods| goods.get(&resource))
                            .copied()
                            .unwrap_or(0),
                    )
                })
                .ok_or("repair estate lock overflow")?;
            let previous_made = book
                .estates
                .iter()
                .filter(|(id, other)| **id != dead && other.place == place.id)
                .try_fold(0_u64, |sum, (_, other)| {
                    sum.checked_add(
                        other
                            .building_made
                            .get(&building_index)
                            .and_then(|goods| goods.get(&good_index))
                            .copied()
                            .unwrap_or(0),
                    )
                })
                .ok_or("repair estate make lock overflow")?;
            let stock = building
                .storehouse_accounts
                .as_ref()
                .map_or(&building.stock, |accounts| &accounts.communal)
                .get(good_index as usize)
                .copied()
                .ok_or("repair estate stock missing")?;
            let eligible = stock
                .checked_sub(previous)
                .ok_or("repair estate locks exceed stock")?;
            if let Some(lot) = building
                .condition
                .repair_reserve
                .get_mut(&RepairSource::Building)
                .and_then(|goods| goods.get_mut(&good_index))
            {
                let made = building.monthly_make.get(&good_index).copied().unwrap_or(0);
                let eligible_made = made
                    .checked_sub(previous_made)
                    .ok_or("invalid prior make lock")?;
                let eligible_old = eligible
                    .checked_sub(eligible_made)
                    .ok_or("invalid old stock")?;
                let earmarked_old = lot.earmarked_units.min(eligible_old);
                let earmarked_made = lot
                    .earmarked_units
                    .checked_sub(earmarked_old)
                    .ok_or("invalid earmark")?;
                let new_made = hold
                    .building_made
                    .get(&building_index)
                    .and_then(|goods| goods.get(&good_index))
                    .copied()
                    .unwrap_or(0);
                let new_old = new_lock.checked_sub(new_made).ok_or("invalid make lock")?;
                let displaced = new_old
                    .saturating_sub(eligible_old - earmarked_old)
                    .checked_add(
                        new_made.saturating_sub(
                            eligible_made
                                .checked_sub(earmarked_made)
                                .ok_or("invalid make earmark")?,
                        ),
                    )
                    .ok_or("repair displacement overflow")?;
                lot.lock(lot.earmarked_units, displaced)?;
            }
        }
    }
    Ok(())
}
