//! Stage allowances, stock receipts, and transfers at a place.

use super::{ContractBook, EstateHold, PlaceEstateLocks, Resource, whole_share};

/// One day's remaining allowances keyed by pop, building and resource.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StageAllowances(std::collections::BTreeMap<(u64, u32, Resource), u64>);

impl ck_sim::Canonical for StageAllowances {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), ck_sim::CanonicalError> {
        u32::try_from(self.0.len())
            .map_err(|_| ck_sim::CanonicalError::TooLong { len: self.0.len() })?
            .encode(out)?;
        for ((pop, building, resource), amount) in &self.0 {
            pop.encode(out)?;
            building.encode(out)?;
            resource.encode(out)?;
            amount.encode(out)?;
        }
        Ok(())
    }

    fn decode(input: &mut ck_sim::Reader<'_>) -> Result<Self, ck_sim::CanonicalError> {
        let count = input.length()?;
        let mut values = std::collections::BTreeMap::new();
        for _ in 0..count {
            let key = (
                u64::decode(input)?,
                u32::decode(input)?,
                Resource::decode(input)?,
            );
            if values
                .last_key_value()
                .is_some_and(|(previous, _)| previous >= &key)
            {
                return Err(ck_sim::CanonicalError::KeysNotAscending);
            }
            if values.insert(key, u64::decode(input)?).is_some() {
                return Err(ck_sim::CanonicalError::BadTag {
                    ty: "duplicate supper stage allowance",
                    tag: 0,
                });
            }
        }
        Ok(Self(values))
    }
}

impl StageAllowances {
    pub(crate) fn retain_live(&mut self, place: &crate::PlaceState) {
        self.0.retain(|(pop, building, _), _| {
            (*building as usize) < place.buildings.len()
                && place.pops.iter().any(|row| row.id == *pop)
        });
    }

    pub(crate) fn valid_for(&self, rules: &crate::Rules, place: &crate::PlaceState) -> bool {
        self.0.keys().all(|(pop, building, resource)| {
            (*building as usize) < place.buildings.len()
                && place.pops.iter().any(|row| row.id == *pop)
                && match resource {
                    Resource::Good(good) => (*good as usize) < rules.goods.len(),
                    Resource::Herd(species) => (*species as usize) < rules.herd_species.len(),
                }
        })
    }

    /// Set the allowance from the stage-opening stock and saved ownership weights.
    /// Returns `None` for an invalid share or a repeated key.
    pub fn insert(
        &mut self,
        pop: u64,
        building: u32,
        resource: Resource,
        stock: u64,
        weight: u64,
        total_weight: u64,
    ) -> Option<()> {
        let share = whole_share(stock, weight, total_weight)?;
        if self.0.contains_key(&(pop, building, resource)) {
            return None;
        }
        self.0.insert((pop, building, resource), share);
        Some(())
    }

    /// Remaining daily allowance for `(pop, building, resource)`, or zero if absent.
    #[must_use]
    pub fn remaining(&self, pop: u64, building: u32, resource: Resource) -> u64 {
        self.0.get(&(pop, building, resource)).copied().unwrap_or(0)
    }

    /// Draw no more than the allowance and the currently available, unlocked stock.
    pub fn draw(
        &mut self,
        pop: u64,
        building: u32,
        resource: Resource,
        requested: u64,
        unlocked: u64,
    ) -> Option<u64> {
        let remaining = self.0.get_mut(&(pop, building, resource))?;
        let taken = requested.min(unlocked).min(*remaining);
        *remaining -= taken;
        Some(taken)
    }
}

/// The lock for a dying owner, capped by the physical amount not already locked.
#[must_use]
pub fn estate_lock(stock: u64, weight: u64, total_weight: u64, already_locked: u64) -> Option<u64> {
    if already_locked > stock {
        return None;
    }
    Some(whole_share(stock, weight, total_weight)?.min(stock - already_locked))
}

/// A place's ownership shares and per-resource draw limits fixed at the start of a contract stage.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlaceAssetStage {
    pub(super) shares: Vec<Vec<u64>>,
    totals: Vec<u64>,
    allowances: StageAllowances,
}

/// Result of receiving a contract payment at a local place.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Receipt {
    /// Units stored for the receiving pop or its owned buildings and account.
    pub held: u64,
    /// Units routed to other local recipients by the existing overflow route.
    pub overflowed: u64,
    /// Units without any room, or unplaced units when overflow is not allowed.
    pub unplaced: u64,
}

/// Heads and their fleece travelling together during a live-animal payment.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HerdTransfer {
    /// Whole animals.
    pub heads: u64,
    /// Their allocated saved fleece in the herd model's unit.
    pub fleece: u64,
}

/// Where a live-animal payment ended up.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HerdReceipt {
    /// Animals and fleece placed in owned herds.
    pub held: HerdTransfer,
    /// Animals and fleece still requiring the accepted herd overflow route.
    pub unplaced: HerdTransfer,
}

impl PlaceAssetStage {
    /// Save the unspent slot-indexed allowances under stable population identities.
    pub(crate) fn remaining_for_supper(
        &self,
        place: &crate::PlaceState,
    ) -> Option<StageAllowances> {
        let mut result = StageAllowances::default();
        for (&(slot, building, resource), &amount) in &self.allowances.0 {
            if amount == 0 {
                continue;
            }
            let pop = place.pops.get(usize::try_from(slot).ok()?)?;
            if result
                .0
                .insert((pop.id, building, resource), amount)
                .is_some()
            {
                return None;
            }
        }
        Some(result)
    }

    /// Intersect today's remaining stable rights with the current slot-indexed live allowance.
    pub(crate) fn limit_to_remaining(
        &mut self,
        remaining: &StageAllowances,
        place: &crate::PlaceState,
    ) -> Option<()> {
        for (&(slot, building, resource), cap) in &mut self.allowances.0 {
            let pop = place.pops.get(usize::try_from(slot).ok()?)?;
            *cap = (*cap).min(
                remaining
                    .0
                    .get(&(pop.id, building, resource))
                    .copied()
                    .unwrap_or(0),
            );
        }
        Some(())
    }

    /// Snapshot the accepted ownership vector and each owned building's opening goods and herds.
    /// Returns `None` for malformed ownership, stock or an overflowing index.
    #[must_use]
    pub fn snapshot(place: &crate::PlaceState) -> Option<Self> {
        Self::snapshot_with_estates(place, &std::collections::BTreeMap::new())
    }

    pub(super) fn snapshot_with_estates(
        place: &crate::PlaceState,
        estates: &std::collections::BTreeMap<u64, EstateHold>,
    ) -> Option<Self> {
        Self::snapshot_with_weights(place, estates, |index| {
            crate::contract_owner_shares(place, index).ok()
        })
    }

    fn snapshot_with_weights(
        place: &crate::PlaceState,
        estates: &std::collections::BTreeMap<u64, EstateHold>,
        mut raw_weights: impl FnMut(usize) -> Option<Vec<u64>>,
    ) -> Option<Self> {
        let mut shares = Vec::with_capacity(place.buildings.len());
        let mut totals = Vec::with_capacity(place.buildings.len());
        let mut allowances = StageAllowances::default();
        for building_index in 0..place.buildings.len() {
            let mut weights = raw_weights(building_index)?;
            if weights.len() != place.pops.len() {
                return None;
            }
            let building_slot = u32::try_from(building_index).ok()?;
            let held: Vec<_> = estates
                .values()
                .filter(|estate| estate.place == place.id)
                .filter_map(|estate| estate.owner_shares.get(&building_slot).copied())
                .collect();
            if !held.is_empty() {
                for (pop, weight) in place.pops.iter().zip(&mut weights) {
                    if estates.contains_key(&pop.id) {
                        *weight = 0;
                    }
                }
                weights = EstateHold::living_shares(&weights, &held)?;
            }
            let living_total = weights
                .iter()
                .try_fold(0_u64, |sum, weight| sum.checked_add(*weight))?;
            let total = held.iter().try_fold(living_total, |sum, &share| {
                sum.checked_add(u64::from(share))
            })?;
            let building = &place.buildings[building_index];
            if building.storehouse_accounts.is_none() && total > 0 {
                for (pop_index, weight) in weights
                    .iter()
                    .copied()
                    .enumerate()
                    .filter(|(_, weight)| *weight > 0)
                {
                    let pop_slot = u64::try_from(pop_index).ok()?;
                    for (good, stock) in building.stock.iter().copied().enumerate() {
                        let good = u32::try_from(good).ok()?;
                        let reserved = building
                            .condition
                            .repair_reserve
                            .get(&crate::building_condition::RepairSource::Building)
                            .and_then(|goods| goods.get(&good))
                            .map_or(0, |lot| lot.earmarked_units);
                        allowances.insert(
                            pop_slot,
                            building_slot,
                            Resource::Good(good),
                            stock.checked_sub(reserved)?,
                            weight,
                            total,
                        )?;
                    }
                    for (species, heads) in building.herds.iter().copied().enumerate() {
                        allowances.insert(
                            pop_slot,
                            building_slot,
                            Resource::Herd(u32::try_from(species).ok()?),
                            heads,
                            weight,
                            total,
                        )?;
                    }
                }
            }
            shares.push(weights);
            totals.push(total);
        }
        Some(Self {
            shares,
            totals,
            allowances,
        })
    }

    /// Snapshot a place's ownership shares and CK-470 §4.2 daily building allowances against a contract book.
    #[must_use]
    pub(crate) fn snapshot_for_book(
        place: &crate::PlaceState,
        book: &ContractBook,
    ) -> Option<Self> {
        Self::snapshot_with_estates(place, &book.estates)
    }

    /// Total whole units of `good` available to `pop` under CK-470 §4.1–§4.2:
    /// unlocked personal stock + capped unlocked shares of owned non-storehouse buildings
    /// + unlocked stock in `pop`'s own storehouse account (never communal or another pop's account).
    #[must_use]
    pub(crate) fn available_good_assets(
        &self,
        place: &crate::PlaceState,
        pop: usize,
        good: usize,
        locks: &PlaceEstateLocks,
    ) -> Option<u64> {
        if pop >= place.pops.len()
            || self.shares.len() != place.buildings.len()
            || self
                .shares
                .iter()
                .any(|shares| shares.len() != place.pops.len())
        {
            return None;
        }
        let resource = Resource::Good(u32::try_from(good).ok()?);
        let personal = *place.pops.get(pop)?.stock.get(good)?;
        let mut total = locks.personal_available(pop, good, personal)?;
        for (index, building) in place.buildings.iter().enumerate() {
            if let Some(accounts) = &building.storehouse_accounts {
                let account = *accounts.pops.get(pop)?.get(good)?;
                let avail = locks.account_available(index, pop, good, account)?;
                total = total.checked_add(avail)?;
                continue;
            }
            if self.shares[index][pop] == 0 {
                continue;
            }
            let physical = *building.stock.get(good)?;
            let unlocked = locks.building_available(index, resource, physical)?;
            let allowance = self.remaining_allowance(pop, index, resource)?;
            total = total.checked_add(unlocked.min(allowance))?;
        }
        Some(total)
    }

    /// Debit `requested` whole units of `good` from `pop`'s CK-470 §4.1–§4.2 assets in canonical
    /// order: personal stock, owned non-storehouse buildings by share (capped by daily allowance and
    /// estate locks), then `pop`'s own storehouse account (never communal or another pop's account).
    #[expect(
        clippy::too_many_lines,
        reason = "Each stock source and its age move atomically. "
    )]
    pub(crate) fn debit_good_assets(
        &mut self,
        place: &mut crate::PlaceState,
        pop: usize,
        good: usize,
        requested: u64,
        locks: &PlaceEstateLocks,
    ) -> Option<(u64, crate::spoilage::Ages)> {
        if requested == 0 {
            return Some((0, crate::spoilage::Ages::default()));
        }
        let mut next = place.clone();
        let mut stage = self.clone();
        if pop >= next.pops.len()
            || stage.shares.len() != next.buildings.len()
            || stage
                .shares
                .iter()
                .any(|shares| shares.len() != next.pops.len())
        {
            return None;
        }
        let good_u32 = u32::try_from(good).ok()?;
        let resource = Resource::Good(good_u32);
        let pop_slot = u64::try_from(pop).ok()?;
        let personal_avail =
            locks.personal_available(pop, good, *next.pops.get(pop)?.stock.get(good)?)?;
        let from_personal = requested.min(personal_avail);
        let personal = *next.pops[pop].stock.get(good)?;
        let mut age = crate::spoilage::Ages::default();
        next.pops[pop].consumption.stock_spoilage.transfer(
            &mut age,
            good_u32,
            personal,
            from_personal,
            0,
            1,
        )?;
        *next.pops[pop].stock.get_mut(good)? -= from_personal;
        let mut remaining = requested - from_personal;

        let mut ordered: Vec<_> = next
            .buildings
            .iter()
            .enumerate()
            .filter_map(|(index, building)| {
                let share = stage.shares[index][pop];
                (share > 0 && building.storehouse_accounts.is_none()).then_some((index, share))
            })
            .collect();
        ordered.sort_by_key(|&(index, share)| {
            let building = &next.buildings[index];
            let tier = match building.kind.as_str() {
                "barn" if building.storage.is_some() => 1,
                "granary" if building.storage.is_some() => 2,
                _ => 0,
            };
            (tier, std::cmp::Reverse(share), index)
        });
        for (index, _) in ordered {
            if remaining == 0 {
                break;
            }
            let slot = u32::try_from(index).ok()?;
            let physical = *next.buildings[index].stock.get(good)?;
            let unlocked = locks.building_available(index, resource, physical)?;
            let amount = stage
                .allowances
                .draw(pop_slot, slot, resource, remaining, unlocked)?;
            if amount > 0 {
                let split = locks.building_good_split(index, good_u32)?;
                next.buildings[index].recipe_state.stock_spoilage.transfer(
                    &mut age,
                    good_u32,
                    physical,
                    amount,
                    requested - remaining,
                    1,
                )?;
                crate::daily_production::debit_building(
                    &mut next.buildings[index],
                    good,
                    amount,
                    split,
                    crate::daily_production::DrawSource::Ordinary,
                )?;
                remaining -= amount;
            }
        }
        for (index, building) in next.buildings.iter_mut().enumerate() {
            if remaining == 0 {
                break;
            }
            let Some(accounts) = &building.storehouse_accounts else {
                continue;
            };
            let account = *accounts.pops.get(pop)?.get(good)?;
            let available = locks.account_available(index, pop, good, account)?;
            let amount = remaining.min(available);
            if amount > 0 {
                let owner = u32::try_from(pop).ok()?;
                let ages = building
                    .recipe_state
                    .account_spoilage
                    .entry(owner)
                    .or_default();
                ages.transfer(
                    &mut age,
                    good_u32,
                    account,
                    amount,
                    requested - remaining,
                    1,
                )?;
                if ages.is_empty() {
                    building.recipe_state.account_spoilage.remove(&owner);
                }
                crate::debit_storehouse(building, Some(pop), good, amount).ok()?;
                remaining -= amount;
            }
        }
        *place = next;
        *self = stage;
        Some((requested - remaining, age))
    }

    /// Stage-opening ownership share and total weight for `(building, pop)`.
    #[must_use]
    pub(crate) fn share_ratio(&self, building: usize, pop: usize) -> Option<(u64, u64)> {
        let share = *self.shares.get(building)?.get(pop)?;
        let total = *self.totals.get(building)?;
        Some((share, total))
    }

    /// Remaining stage allowance for `(pop, building, resource)`.
    #[must_use]
    pub(crate) fn remaining_allowance(
        &self,
        pop: usize,
        building: usize,
        resource: Resource,
    ) -> Option<u64> {
        let pop_slot = u64::try_from(pop).ok()?;
        let building_slot = u32::try_from(building).ok()?;
        Some(self.allowances.remaining(pop_slot, building_slot, resource))
    }

    /// Draw live animals with an extra per-building cap (used by clientship fiefs so herds never drop
    /// below their ordinary line or status reserve while still observing stage allowances).
    #[expect(
        clippy::too_many_arguments,
        reason = "Mirrors draw_herd with the per-building fief cap slice."
    )]
    pub(crate) fn draw_herd_capped(
        &mut self,
        rules: &crate::Rules,
        place: &mut crate::PlaceState,
        pop: usize,
        species: usize,
        requested: u64,
        locks: &std::collections::BTreeMap<(u32, Resource), u64>,
        per_building_cap: &[u64],
    ) -> Option<HerdTransfer> {
        let mut next = place.clone();
        let mut stage = self.clone();
        if pop >= next.pops.len()
            || stage.shares.len() != next.buildings.len()
            || per_building_cap.len() != next.buildings.len()
            || stage
                .shares
                .iter()
                .any(|shares| shares.len() != next.pops.len())
        {
            return None;
        }
        let resource = Resource::Herd(u32::try_from(species).ok()?);
        let name = &rules.herd_species.get(species)?.animal;
        let pop_slot = u64::try_from(pop).ok()?;
        let mut remaining = requested;
        let mut fleece = 0_u64;
        let mut ordered: Vec<_> = next
            .buildings
            .iter()
            .enumerate()
            .filter_map(|(index, building)| {
                let share = stage.shares[index][pop];
                (share > 0
                    && building.storehouse_accounts.is_none()
                    && species < building.herds.len())
                .then_some((index, share))
            })
            .collect();
        ordered.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        for (index, _) in ordered {
            if remaining == 0 {
                break;
            }
            let slot = u32::try_from(index).ok()?;
            let building = &mut next.buildings[index];
            let heads = building.herds.get_mut(species)?;
            let unlocked = heads.checked_sub(*locks.get(&(slot, resource)).unwrap_or(&0))?;
            let capped = unlocked.min(per_building_cap[index]);
            let amount = stage
                .allowances
                .draw(pop_slot, slot, resource, remaining, capped)?;
            if let Some(total) = building.recipe_state.fleece.get_mut(name) {
                let carried = crate::herd::fleece_share(*total, *heads, amount).ok()?;
                *total -= carried;
                fleece = fleece.checked_add(carried)?;
            }
            *heads -= amount;
            remaining -= amount;
        }
        *place = next;
        *self = stage;
        Some(HerdTransfer {
            heads: requested - remaining,
            fleece,
        })
    }

    /// Draw a good from personal stock, owned buildings by share, then the pop's storehouse accounts.
    /// Building locks are unavailable but continue occupying their physical stock. The place and
    /// stage are unchanged if any index, account or arithmetic is invalid.
    pub fn draw_good(
        &mut self,
        place: &mut crate::PlaceState,
        pop: usize,
        good: usize,
        requested: u64,
        locks: &std::collections::BTreeMap<(u32, Resource), u64>,
    ) -> Option<u64> {
        self.draw_good_with_make(
            place,
            pop,
            good,
            requested,
            locks,
            &std::collections::BTreeMap::new(),
        )
        .map(|(units, _)| units)
    }

    /// How many units of a good [`Self::draw_good`] could take from a pop's store, its owned buildings and its accounts.
    pub(super) fn drawable_good(
        &self,
        place: &crate::PlaceState,
        pop: usize,
        good: usize,
        locks: &std::collections::BTreeMap<(u32, Resource), u64>,
    ) -> Option<u64> {
        let resource = Resource::Good(u32::try_from(good).ok()?);
        let mut total = *place.pops.get(pop)?.stock.get(good)?;
        for (index, building) in place.buildings.iter().enumerate() {
            let units = if let Some(accounts) = &building.storehouse_accounts {
                *accounts.pops.get(pop)?.get(good)?
            } else if *self.shares.get(index)?.get(pop)? > 0 {
                let slot = u32::try_from(index).ok()?;
                let locked = locks.get(&(slot, resource)).copied().unwrap_or(0);
                let unlocked = building.stock.get(good)?.checked_sub(locked)?;
                unlocked.min(self.remaining_allowance(pop, index, resource)?)
            } else {
                0
            };
            total = total.checked_add(units)?;
        }
        Some(total)
    }

    #[expect(
        clippy::too_many_lines,
        reason = "Each stock source and its age move atomically. "
    )]
    pub(super) fn draw_good_with_make(
        &mut self,
        place: &mut crate::PlaceState,
        pop: usize,
        good: usize,
        requested: u64,
        locks: &std::collections::BTreeMap<(u32, Resource), u64>,
        made_locks: &std::collections::BTreeMap<(u32, u32), u64>,
    ) -> Option<(u64, crate::spoilage::Ages)> {
        let mut next = place.clone();
        let mut stage = self.clone();
        if stage.shares.len() != next.buildings.len()
            || stage
                .shares
                .iter()
                .any(|shares| shares.len() != next.pops.len())
        {
            return None;
        }
        let resource = Resource::Good(u32::try_from(good).ok()?);
        let pop_slot = u64::try_from(pop).ok()?;
        let key = u32::try_from(good).ok()?;
        let payer = next.pops.get_mut(pop)?;
        let personal = *payer.stock.get(good)?;
        let from_personal = requested.min(personal);
        let mut age = crate::spoilage::Ages::default();
        payer
            .consumption
            .stock_spoilage
            .transfer(&mut age, key, personal, from_personal, 0, 1)?;
        payer.stock[good] -= from_personal;
        let mut remaining = requested - from_personal;
        let mut ordered: Vec<_> = next
            .buildings
            .iter()
            .enumerate()
            .filter_map(|(index, building)| {
                let share = stage.shares.get(index)?.get(pop).copied()?;
                (share > 0 && building.storehouse_accounts.is_none()).then_some((index, share))
            })
            .collect();
        ordered.sort_by_key(|&(index, share)| {
            let building = &next.buildings[index];
            let tier = match building.kind.as_str() {
                "barn" if building.storage.is_some() => 1,
                "granary" if building.storage.is_some() => 2,
                _ => 0,
            };
            (tier, std::cmp::Reverse(share), index)
        });
        for (index, _) in ordered {
            if remaining == 0 {
                break;
            }
            let slot = u32::try_from(index).ok()?;
            let stock = *next.buildings[index].stock.get(good)?;
            let total_locked = *locks.get(&(slot, resource)).unwrap_or(&0);
            let locked_make = *made_locks
                .get(&(slot, u32::try_from(good).ok()?))
                .unwrap_or(&0);
            let unlocked = stock.checked_sub(total_locked)?;
            let amount = stage
                .allowances
                .draw(pop_slot, slot, resource, remaining, unlocked)?;
            let split = crate::daily_production::HoldSplit {
                old: total_locked.checked_sub(locked_make)?,
                made: locked_make,
            };
            next.buildings[index].recipe_state.stock_spoilage.transfer(
                &mut age,
                key,
                stock,
                amount,
                requested - remaining,
                1,
            )?;
            crate::daily_production::debit_building(
                &mut next.buildings[index],
                good,
                amount,
                split,
                crate::daily_production::DrawSource::Ordinary,
            )?;
            remaining -= amount;
        }
        for building in &mut next.buildings {
            if remaining == 0 {
                break;
            }
            let Some(accounts) = &building.storehouse_accounts else {
                continue;
            };
            let available = *accounts.pops.get(pop)?.get(good)?;
            let amount = remaining.min(available);
            let owner = u32::try_from(pop).ok()?;
            let ages = building
                .recipe_state
                .account_spoilage
                .entry(owner)
                .or_default();
            ages.transfer(&mut age, key, available, amount, requested - remaining, 1)?;
            if ages.is_empty() {
                building.recipe_state.account_spoilage.remove(&owner);
            }
            crate::debit_storehouse(building, Some(pop), good, amount).ok()?;
            remaining -= amount;
        }
        *place = next;
        *self = stage;
        Some((requested - remaining, age))
    }

    /// Draw live animals from owned buildings in descending share order, respecting locks and daily allowances.
    /// The place and stage are unchanged if any index or lock is invalid.
    pub fn draw_herd(
        &mut self,
        rules: &crate::Rules,
        place: &mut crate::PlaceState,
        pop: usize,
        species: usize,
        requested: u64,
        locks: &std::collections::BTreeMap<(u32, Resource), u64>,
    ) -> Option<HerdTransfer> {
        let mut next = place.clone();
        let mut stage = self.clone();
        if pop >= next.pops.len()
            || stage.shares.len() != next.buildings.len()
            || stage
                .shares
                .iter()
                .any(|shares| shares.len() != next.pops.len())
        {
            return None;
        }
        let resource = Resource::Herd(u32::try_from(species).ok()?);
        let name = &rules.herd_species.get(species)?.animal;
        let pop_slot = u64::try_from(pop).ok()?;
        let mut remaining = requested;
        let mut fleece = 0_u64;
        let mut ordered: Vec<_> = next
            .buildings
            .iter()
            .enumerate()
            .filter_map(|(index, building)| {
                let share = stage.shares[index][pop];
                (share > 0
                    && building.storehouse_accounts.is_none()
                    && species < building.herds.len())
                .then_some((index, share))
            })
            .collect();
        ordered.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        for (index, _) in ordered {
            if remaining == 0 {
                break;
            }
            let slot = u32::try_from(index).ok()?;
            let building = &mut next.buildings[index];
            let heads = building.herds.get_mut(species)?;
            let unlocked = heads.checked_sub(*locks.get(&(slot, resource)).unwrap_or(&0))?;
            let amount = stage
                .allowances
                .draw(pop_slot, slot, resource, remaining, unlocked)?;
            if let Some(total) = building.recipe_state.fleece.get_mut(name) {
                let carried = crate::herd::fleece_share(*total, *heads, amount).ok()?;
                *total -= carried;
                fleece = fleece.checked_add(carried)?;
            }
            *heads -= amount;
            remaining -= amount;
        }
        *place = next;
        *self = stage;
        Some(HerdTransfer {
            heads: requested - remaining,
            fleece,
        })
    }

    /// Receive into personal stock, eligible owned buildings and owned storehouse accounts, then optionally overflow.
    /// Call on a cloned place with `overflow` false to check a potential initial payment can fit in full.
    pub fn receive_good(
        &self,
        rules: &crate::Rules,
        place: &mut crate::PlaceState,
        pop: usize,
        good: usize,
        offered: u64,
        overflow: bool,
    ) -> Option<Receipt> {
        self.receive_good_with_age(
            rules,
            place,
            pop,
            good,
            offered,
            overflow,
            &mut crate::spoilage::Ages::default(),
        )
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "The receipt carries its stock, route and exact age together."
    )]
    #[expect(
        clippy::too_many_lines,
        reason = "The atomic receipt and final landing attribution share one transaction."
    )]
    pub(super) fn receive_good_with_age(
        &self,
        rules: &crate::Rules,
        place: &mut crate::PlaceState,
        pop: usize,
        good: usize,
        offered: u64,
        overflow: bool,
        age: &mut crate::spoilage::Ages,
    ) -> Option<Receipt> {
        let mut age_next = age.clone();
        let key = u32::try_from(good).ok()?;
        let mut next = place.clone();
        if self.shares.len() != next.buildings.len()
            || self
                .shares
                .iter()
                .any(|shares| shares.len() != next.pops.len())
        {
            return None;
        }
        let held_for_pop = |place: &crate::PlaceState, slot: usize| -> Option<u64> {
            let mut held = *place.pops.get(slot)?.stock.get(good)?;
            for building in &place.buildings {
                if let Some(accounts) = &building.storehouse_accounts {
                    held = held.checked_add(*accounts.pops.get(slot)?.get(good)?)?;
                }
            }
            Some(held)
        };
        let record_food = rules.goods.get(good)?.kcal > 0;
        let before = if record_food {
            (0..next.pops.len())
                .map(|slot| held_for_pop(&next, slot))
                .collect::<Option<Vec<_>>>()?
        } else {
            Vec::new()
        };
        let shared_before = if record_food {
            next.buildings
                .iter()
                .map(|building| {
                    building
                        .storehouse_accounts
                        .as_ref()
                        .map_or(building.stock[good], |accounts| accounts.communal[good])
                })
                .collect::<Vec<_>>()
        } else {
            Vec::new()
        };
        let personal_before = *next.pops.get(pop)?.stock.get(good)?;
        let mut remaining =
            crate::receive_pop(rules, next.pops.get_mut(pop)?, good, offered).ok()?;
        age_next.transfer(
            &mut next.pops[pop].consumption.stock_spoilage,
            key,
            offered,
            offered - remaining,
            personal_before,
            1,
        )?;
        let mut owned_buildings = next
            .buildings
            .iter()
            .enumerate()
            .filter_map(|(index, building)| {
                (self.shares[index][pop] > 0 && building.storehouse_accounts.is_none())
                    .then_some(index)
            })
            .collect::<Vec<_>>();
        owned_buildings.sort_by_key(|&index| {
            let building = &next.buildings[index];
            let tier = match building.kind.as_str() {
                "granary" if building.storage.is_some() => 1,
                "barn" if building.storage.is_some() => 2,
                _ => 0,
            };
            (
                tier,
                std::cmp::Reverse(if tier == 0 {
                    0
                } else {
                    self.shares[index][pop]
                }),
                index,
            )
        });
        for index in owned_buildings {
            if remaining == 0 {
                break;
            }
            let building = &mut next.buildings[index];
            let before = *building.stock.get(good)?;
            let from = remaining;
            // A workshop of the receiver takes only what other surplus may bring into it (CK-821).
            let offer = crate::open_to_surplus(rules, building, good, remaining).ok()?;
            remaining -= offer - crate::receive_building(rules, building, good, offer).ok()?;
            age_next.transfer(
                &mut building.recipe_state.stock_spoilage,
                key,
                from,
                from - remaining,
                before,
                1,
            )?;
        }
        for (index, building) in next.buildings.iter_mut().enumerate() {
            if remaining == 0 {
                break;
            }
            if self.shares[index][pop] > 0 && building.storehouse_accounts.is_some() {
                let before = *building
                    .storehouse_accounts
                    .as_ref()?
                    .pops
                    .get(pop)?
                    .get(good)?;
                let from = remaining;
                remaining =
                    crate::receive_storehouse(rules, building, Some(pop), good, remaining).ok()?;
                let owner = u32::try_from(pop).ok()?;
                let ages = building
                    .recipe_state
                    .account_spoilage
                    .entry(owner)
                    .or_default();
                age_next.transfer(ages, key, from, from - remaining, before, 1)?;
                if ages.is_empty() {
                    building.recipe_state.account_spoilage.remove(&owner);
                }
            }
        }
        let held = offered - remaining;
        let before_overflow = remaining;
        if overflow && remaining > 0 {
            remaining = crate::route_pop_surplus_aged(
                rules,
                &mut next.pops,
                &mut next.buildings,
                pop,
                good,
                remaining,
                &mut age_next,
            )
            .ok()?;
        }
        if record_food {
            for (index, previous) in shared_before.into_iter().enumerate() {
                let building = &next.buildings[index];
                let now = building
                    .storehouse_accounts
                    .as_ref()
                    .map_or(building.stock[good], |accounts| accounts.communal[good]);
                let received = now.checked_sub(previous)?;
                crate::record_shared_food_receipt(
                    rules,
                    &mut next.pops,
                    &mut next.buildings,
                    index,
                    good,
                    received,
                )
                .ok()?;
            }
            for (slot, previous) in before.into_iter().enumerate() {
                let received = held_for_pop(&next, slot)?.checked_sub(previous)?;
                crate::record_food_receipt(rules, &mut next.pops[slot], good, received).ok()?;
            }
        }
        let receipt = Receipt {
            held,
            overflowed: before_overflow - remaining,
            unplaced: remaining,
        };
        *place = next;
        *age = age_next;
        Some(receipt)
    }

    /// Receive live animals into owned buildings with herd room, returning any unplaced heads.
    /// Herd overflow is left to the caller's existing herd route.
    pub fn receive_herd(
        &self,
        rules: &crate::Rules,
        place: &mut crate::PlaceState,
        pop: usize,
        species: usize,
        offered: HerdTransfer,
    ) -> Option<HerdReceipt> {
        let mut next = place.clone();
        if pop >= next.pops.len()
            || self.shares.len() != next.buildings.len()
            || self
                .shares
                .iter()
                .any(|shares| shares.len() != next.pops.len())
        {
            return None;
        }
        let mut remaining = offered.heads;
        let mut fleece_left = offered.fleece;
        let name = &rules.herd_species.get(species)?.animal;
        for to_standard in [true, false] {
            for (index, building) in next.buildings.iter_mut().enumerate() {
                if remaining == 0 {
                    break;
                }
                if self.shares[index][pop] == 0 {
                    continue;
                }
                let maximum = crate::herd_maximums(rules, building)
                    .ok()?
                    .get(species)
                    .copied()
                    .flatten()
                    .unwrap_or(0);
                let limit = if to_standard {
                    crate::herd_standard_level(rules, maximum)
                } else {
                    maximum
                };
                if limit == 0 {
                    continue;
                }
                let heads = building.herds.get_mut(species)?;
                let amount = remaining.min(limit.saturating_sub(*heads));
                let fleece = crate::herd::fleece_share(fleece_left, remaining, amount).ok()?;
                if fleece > 0 {
                    let stored = building
                        .recipe_state
                        .fleece
                        .entry(name.clone())
                        .or_default();
                    *stored = stored.checked_add(fleece)?;
                    fleece_left -= fleece;
                }
                *heads = heads.checked_add(amount)?;
                remaining -= amount;
            }
        }
        *place = next;
        Some(HerdReceipt {
            held: HerdTransfer {
                heads: offered.heads - remaining,
                fleece: offered.fleece - fleece_left,
            },
            unplaced: HerdTransfer {
                heads: remaining,
                fleece: fleece_left,
            },
        })
    }
}

#[cfg(test)]
#[path = "asset_stage_shares_tests.rs"]
mod shares_tests;
