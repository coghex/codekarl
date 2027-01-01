//! Assets held in estates and reconciliation of estate locks.

use super::{
    AnimalLot, Arrivals, Canonical, CanonicalError, ContractBook, Reader, Resource, Stand,
};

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
    personal: std::collections::BTreeMap<(usize, usize), u64>,
    accounts: std::collections::BTreeMap<(usize, usize, usize), u64>,
    pub(super) buildings: std::collections::BTreeMap<(usize, Resource), u64>,
    pub(super) building_made: std::collections::BTreeMap<(usize, u32), u64>,
    repair_whole: std::collections::BTreeMap<(usize, u32), crate::daily_production::HoldSplit>,
    building_pantry: std::collections::BTreeMap<(usize, u32), u64>,
    /// Of the holds on building goods, the workers' part of the food (CK-796).
    workers: std::collections::BTreeMap<(usize, u32), crate::daily_production::HoldSplit>,
    /// Estate ownership shares remain distinct even when the estate holds no stock.
    status_estates: std::collections::BTreeMap<u64, EstateHold>,
}

impl PlaceEstateLocks {
    pub(crate) fn status_estates(&self) -> &std::collections::BTreeMap<u64, EstateHold> {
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
                self.workers.insert(
                    (index, good),
                    crate::daily_production::HoldSplit { old, made },
                );
            }
        }
        Some(())
    }

    /// The units held for a building's workers of a food.
    pub(crate) fn part(&self, building: usize, good: u32) -> u64 {
        self.workers
            .get(&(building, good))
            .map_or(0, |hold| hold.old + hold.made)
    }

    /// The workers take units of their part, which leave its hold: this month's make first. Returns how many of them are of that make.
    pub(crate) fn release_part(&mut self, building: usize, good: u32, units: u64) -> Option<u64> {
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
    pub(crate) fn building_rows(
        &self,
        building: usize,
        goods: usize,
    ) -> Option<Vec<crate::daily_production::HoldSplit>> {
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
                    if matches!(source, crate::building_condition::RepairSource::Building)
                        && lot.pantry_milli > 0
                    {
                        locks
                            .building_pantry
                            .insert((building_index, good), lot.pantry_milli);
                    }
                    if lot.earmarked_units == 0 {
                        continue;
                    }
                    match source {
                        crate::building_condition::RepairSource::Building => {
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
                                crate::daily_production::HoldSplit {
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
    pub(crate) fn displace_repair_fuel(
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
            .get_mut(&crate::building_condition::RepairSource::Building)?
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

    pub(crate) fn repair_good_split(
        &self,
        building: usize,
        good: u32,
    ) -> crate::daily_production::HoldSplit {
        self.repair_whole
            .get(&(building, good))
            .copied()
            .unwrap_or_default()
    }

    pub(crate) fn repair_fuel_units(&self, building: usize, good: u32) -> Option<u64> {
        let Some(split) = self.repair_whole.get(&(building, good)) else {
            return Some(0);
        };
        split.old.checked_add(split.made)
    }

    /// Add a temporary recipe reservation to a day's inventory view. The reservation
    /// binds old units first and is discarded with this view after processing.
    pub(crate) fn reserve_building_good(
        &mut self,
        building: usize,
        good: u32,
        physical: u64,
        make: u64,
        units: u64,
    ) -> Option<()> {
        let held = self.building_good_split(building, good)?;
        let reservation =
            crate::daily_production::split_hold(physical, make, held.old, held.made, units)?;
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
    pub fn personal_available(&self, pop: usize, good: usize, physical: u64) -> Option<u64> {
        physical.checked_sub(*self.personal.get(&(pop, good)).unwrap_or(&0))
    }

    /// The spendable portion of one private account; it does not include communal locks.
    #[must_use]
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
    pub fn building_good_split(
        &self,
        building: usize,
        good: u32,
    ) -> Option<crate::daily_production::HoldSplit> {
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
        Some(crate::daily_production::HoldSplit {
            old: total.checked_sub(made)?,
            made,
        })
    }

    /// Validate every lock in `self` against `place` and `rules` without cloning `place`.
    /// Matches the validation semantics of [`Self::supply_view`] identically.
    #[must_use]
    pub(crate) fn validate_against(
        &self,
        place: &crate::PlaceState,
        rules: &crate::Rules,
    ) -> Option<()> {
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
    pub(crate) fn building_supply_view_unchecked<'a>(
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
    pub(crate) fn free_personal_stocks(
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
    pub(crate) fn building_supply_view<'a>(
        &self,
        place: &'a crate::PlaceState,
        building_index: usize,
        rules: &crate::Rules,
    ) -> Option<std::borrow::Cow<'a, crate::BuildingState>> {
        self.validate_against(place, rules)?;
        self.building_supply_view_unchecked(place, building_index, rules)
    }

    /// A home's own store without what is held of it. None if any home has less than is held of its own.
    pub(crate) fn free_at_home(&self, place: &crate::PlaceState, pop: usize) -> Option<Vec<u64>> {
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
fn past_part(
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

    /// Draw locked goods directly in estate order: personal stores, building locks, then private accounts.
    /// Storehouse ownership locks debit the communal account, never another pop's private account.
    /// The hold and place are unchanged on invalid dimensions, missing assets or arithmetic failure.
    /// The comfort set-aside is the caller's: a committed payment of personal fuel must lower it.
    pub fn draw_good(
        &mut self,
        place: &mut crate::PlaceState,
        good: u32,
        requested: u64,
    ) -> Option<u64> {
        self.draw_good_with_age(place, good, requested)
            .map(|(units, _)| units)
    }

    #[expect(
        clippy::too_many_lines,
        reason = "Each stock source and its age move atomically. "
    )]
    pub(super) fn draw_good_with_age(
        &mut self,
        place: &mut crate::PlaceState,
        good: u32,
        requested: u64,
    ) -> Option<(u64, crate::spoilage::Ages)> {
        if place.id != self.place {
            return None;
        }
        let mut hold = self.clone();
        let mut next = place.clone();
        let pop = next.pops.iter().position(|pop| pop.id == hold.pop)?;
        let index = usize::try_from(good).ok()?;
        let mut remaining = requested;
        let mut age = crate::spoilage::Ages::default();
        if let Some(locked) = hold.personal.get_mut(&good) {
            let amount = remaining.min(*locked);
            let payer = next.pops.get_mut(pop)?;
            let stock = *payer.stock.get(index)?;
            payer.consumption.stock_spoilage.transfer(
                &mut age,
                good,
                stock,
                amount,
                requested - remaining,
                1,
            )?;
            payer.stock[index] = stock.checked_sub(amount)?;
            *locked -= amount;
            remaining -= amount;
        }
        for (&slot, resources) in &mut hold.buildings {
            if remaining == 0 {
                break;
            }
            let Some(locked) = resources.get_mut(&Resource::Good(good)) else {
                continue;
            };
            let amount = remaining.min(*locked);
            let locked_make = hold
                .building_made
                .get(&slot)
                .and_then(|goods| goods.get(&good))
                .copied()
                .unwrap_or(0);
            let split = crate::daily_production::HoldSplit {
                old: locked.checked_sub(locked_make)?,
                made: locked_make,
            };
            let (left, made_taken) = crate::daily_production::debit_hold(split, amount)?;
            let building = next.buildings.get_mut(usize::try_from(slot).ok()?)?;
            let source_stock = building
                .storehouse_accounts
                .as_ref()
                .map_or(building.stock[index], |accounts| accounts.communal[index]);
            let ages = if building.storehouse_accounts.is_some() {
                &mut building.recipe_state.communal_spoilage
            } else {
                &mut building.recipe_state.stock_spoilage
            };
            ages.transfer(
                &mut age,
                good,
                source_stock,
                amount,
                requested - remaining,
                1,
            )?;
            if building.storehouse_accounts.is_some() {
                crate::debit_storehouse(building, None, index, amount).ok()?;
            } else {
                let stock = building.stock.get_mut(index)?;
                *stock = stock.checked_sub(amount)?;
            }
            *locked -= amount;
            if let Some(goods) = hold.building_made.get_mut(&slot) {
                if left.made == 0 {
                    goods.remove(&good);
                } else {
                    goods.insert(good, left.made);
                }
                if goods.is_empty() {
                    hold.building_made.remove(&slot);
                }
            }
            if made_taken > 0 {
                let make = building.monthly_make.get_mut(&good)?;
                *make = make.checked_sub(made_taken)?;
                if *make == 0 {
                    building.monthly_make.remove(&good);
                }
            }
            remaining -= amount;
        }
        for (&slot, goods) in &mut hold.accounts {
            if remaining == 0 {
                break;
            }
            let Some(locked) = goods.get_mut(&good) else {
                continue;
            };
            let amount = remaining.min(*locked);
            let building = next.buildings.get_mut(usize::try_from(slot).ok()?)?;
            let source_stock = *building
                .storehouse_accounts
                .as_ref()?
                .pops
                .get(pop)?
                .get(index)?;
            let owner = u32::try_from(pop).ok()?;
            let ages = building
                .recipe_state
                .account_spoilage
                .entry(owner)
                .or_default();
            ages.transfer(
                &mut age,
                good,
                source_stock,
                amount,
                requested - remaining,
                1,
            )?;
            if ages.is_empty() {
                building.recipe_state.account_spoilage.remove(&owner);
            }
            crate::debit_storehouse(building, Some(pop), index, amount).ok()?;
            *locked -= amount;
            remaining -= amount;
        }
        *self = hold;
        *place = next;
        Some((requested - remaining, age))
    }

    /// Draw locked live heads directly, carrying their proportional fleece with them, those of each herd apart.
    /// The hold and place are unchanged on missing assets or arithmetic failure.
    pub fn draw_herd(
        &mut self,
        rules: &crate::Rules,
        place: &mut crate::PlaceState,
        species: u32,
        requested: u64,
    ) -> Option<Arrivals> {
        let index = usize::try_from(species).ok()?;
        let mut remaining = requested;
        let mut lots = Vec::new();
        for (&slot, resources) in &self.buildings {
            let locked = resources.get(&Resource::Herd(species)).copied();
            let heads = remaining.min(locked.unwrap_or(0));
            if heads == 0 {
                continue;
            }
            let slot = usize::try_from(slot).ok()?;
            let building = place.buildings.get(slot)?;
            lots.push(AnimalLot {
                from: Stand::Building(slot),
                points: building.recipe_state.conditions.points(index),
                heads,
            });
            remaining -= heads;
        }
        self.draw_herd_lots(rules, place, species, &lots)
    }

    /// Draw these heads of an earlier draw, each from where it stood. Nothing is drawn if a herd has come into another condition (CK-881).
    pub(super) fn draw_herd_lots(
        &mut self,
        rules: &crate::Rules,
        place: &mut crate::PlaceState,
        species: u32,
        lots: &[AnimalLot],
    ) -> Option<Arrivals> {
        if place.id != self.place {
            return None;
        }
        let mut hold = self.clone();
        let mut next = place.clone();
        let index = usize::try_from(species).ok()?;
        rules.herd_species.get(index)?;
        let mut leaving = Arrivals::default();
        for lot in lots {
            let Stand::Building(slot) = lot.from else {
                return None;
            };
            let building = next.buildings.get_mut(slot)?;
            if building.recipe_state.conditions.points(index) != lot.points {
                return None;
            }
            let locked = hold
                .buildings
                .get_mut(&u32::try_from(slot).ok()?)?
                .get_mut(&Resource::Herd(species))?;
            *locked = locked.checked_sub(lot.heads)?;
            leaving.push(lot.from, building.take_heads(rules, index, lot.heads).ok()?);
        }
        *self = hold;
        *place = next;
        Some(leaving)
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

#[cfg(test)]
mod building_view_tests {
    use std::borrow::Cow;
    use std::collections::BTreeMap;

    use super::{PlaceEstateLocks, Resource};

    #[test]
    fn building_supply_view_matches_full_supply_view_and_borrows_unlocked_buildings() {
        let rules = crate::fixtures::rules();
        let mut place = crate::swap_tests::place(&rules, 2);
        let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
        let store = crate::swap_tests::storehouse(&rules, &mut place);
        let good = 0_usize;
        let good_u32 = u32::try_from(good).unwrap();
        let good_id = rules.goods[good].id.clone();

        place.buildings[farm].stock[good] = 10;
        place.buildings[farm].monthly_make.insert(good_u32, 4);
        place.buildings[farm]
            .recipe_state
            .pantry_milli
            .insert(good_id.clone(), 1_500);
        place.buildings[farm].condition.repair_reserve.insert(
            crate::building_condition::RepairSource::Building,
            BTreeMap::from([(
                good_u32,
                crate::building_condition::RepairReserveLot {
                    pantry_milli: 500,
                    earmarked_units: 3,
                    reserved_milli: 3_500,
                },
            )]),
        );
        place.buildings[store].stock[good] = 12;
        let accounts = place.buildings[store]
            .storehouse_accounts
            .as_mut()
            .expect("storehouse fixture has accounts");
        accounts.communal[good] = 5;
        accounts.pops[0][good] = 4;
        accounts.pops[1][good] = 3;

        let mut locks = PlaceEstateLocks::default();
        locks.buildings.insert((farm, Resource::Good(good_u32)), 3);
        locks.building_made.insert((farm, good_u32), 2);
        locks.building_pantry.insert((farm, good_u32), 500);

        let full = locks.supply_view(&place, &rules).unwrap();
        // Locked farm returns Cow::Owned matching full.buildings[farm].
        let farm_view = locks.building_supply_view(&place, farm, &rules).unwrap();
        assert!(matches!(farm_view, Cow::Owned(_)));
        assert_eq!(farm_view.as_ref(), &full.buildings[farm]);
        // Unlocked storehouse returns Cow::Borrowed matching full.buildings[store].
        let store_view = locks.building_supply_view(&place, store, &rules).unwrap();
        assert!(matches!(store_view, Cow::Borrowed(_)));
        assert_eq!(store_view.as_ref(), &full.buildings[store]);

        // An invalid lock on a different building or pop must fail validation identically to supply_view.
        let mut bad_pop = locks.clone();
        bad_pop
            .personal
            .insert((0, good), place.pops[0].stock[good] + 1);
        assert!(bad_pop.supply_view(&place, &rules).is_none());
        assert!(
            bad_pop
                .building_supply_view(&place, store, &rules)
                .is_none()
        );

        // Cumulative storehouse account + communal locks exceeding physical stock must fail identically.
        place.buildings[store].stock[good] = 6;
        let mut over_store = locks;
        over_store.accounts.insert((store, 0, good), 4);
        over_store
            .buildings
            .insert((store, Resource::Good(good_u32)), 3);
        assert!(over_store.supply_view(&place, &rules).is_none());
        assert!(
            over_store
                .building_supply_view(&place, farm, &rules)
                .is_none()
        );
    }

    #[test]
    fn building_supply_view_validates_cumulative_pantry_locks_sharing_good_id() {
        let mut rules = crate::fixtures::rules();
        let dup_index = rules.goods.len();
        let mut dup = rules.goods[0].clone();
        let shared_id = dup.id.clone();
        dup.id = shared_id.clone();
        rules.goods.push(dup);
        rules.invalidate_derived_caches();

        let mut place = crate::swap_tests::place(&rules, 1);
        let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
        let other = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
        place.buildings[farm]
            .recipe_state
            .pantry_milli
            .insert(shared_id, 1_000);

        // Exactly matching combined pantry balance succeeds identically for both views.
        let mut exact = PlaceEstateLocks::default();
        exact.building_pantry.insert((farm, 0), 600);
        exact
            .building_pantry
            .insert((farm, u32::try_from(dup_index).unwrap()), 400);
        let full = exact.supply_view(&place, &rules).unwrap();
        let farm_view = exact.building_supply_view(&place, farm, &rules).unwrap();
        let other_view = exact.building_supply_view(&place, other, &rules).unwrap();
        assert_eq!(farm_view.as_ref(), &full.buildings[farm]);
        assert_eq!(other_view.as_ref(), &full.buildings[other]);

        // Combined pantry locks exceeding balance reject both full and unrelated building views.
        let mut over = exact;
        over.building_pantry
            .insert((farm, u32::try_from(dup_index).unwrap()), 401);
        assert!(over.supply_view(&place, &rules).is_none());
        assert!(over.building_supply_view(&place, farm, &rules).is_none());
        assert!(over.building_supply_view(&place, other, &rules).is_none());
    }
}
