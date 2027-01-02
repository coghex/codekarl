//! What each pop may take in a day of what it owns with others.

use crate::contract_data::book::ContractBook;
use crate::contract_data::locks::EstateHold;
use crate::contract_data::{Resource, whole_share};
use crate::state_records::condition::RepairSource;

/// One day's remaining allowances keyed by pop, building and resource.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StageAllowances(pub(crate) std::collections::BTreeMap<(u64, u32, Resource), u64>);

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
    /// Forgets the homes and the buildings that the place no longer has.
    pub fn retain_live(&mut self, place: &crate::PlaceState) {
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

/// A place's ownership shares and per-resource draw limits fixed at the start of a contract stage.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlaceAssetStage {
    /// The share of each pop in each building, by building and then by pop.
    pub shares: Vec<Vec<u64>>,
    pub(crate) totals: Vec<u64>,
    /// What each pop may still draw from each building during the stage.
    pub allowances: StageAllowances,
}

impl PlaceAssetStage {
    /// Save the unspent slot-indexed allowances under stable population identities.
    pub fn remaining_for_supper(&self, place: &crate::PlaceState) -> Option<StageAllowances> {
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
    pub fn limit_to_remaining(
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

    /// The ownership shares of a place as the day's payments begin, and what estates hold back in its buildings.
    pub fn snapshot_with_estates(
        place: &crate::PlaceState,
        estates: &std::collections::BTreeMap<u64, EstateHold>,
    ) -> Option<Self> {
        Self::snapshot_with_weights(place, estates, |index| {
            crate::contract_owner_shares(place, index).ok()
        })
    }

    pub(crate) fn snapshot_with_weights(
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
                            .get(&RepairSource::Building)
                            .and_then(|goods| goods.get(&good))
                            .map_or(0, |lot| lot.earmarked_units);
                        // What the owners' animals ate this noon was part of it, and comes off the part of its owner.
                        let fed = building.recipe_state.fed_units.get(&good);
                        let eaten = fed.map_or(0, |fed| fed.values().sum::<u64>());
                        let resource = Resource::Good(good);
                        allowances.insert(
                            pop_slot,
                            building_slot,
                            resource,
                            stock.checked_sub(reserved)?.checked_add(eaten)?,
                            weight,
                            total,
                        )?;
                        let key = u32::try_from(pop_index).ok()?;
                        if let Some(&own) = fed.and_then(|fed| fed.get(&key)) {
                            let left = allowances.0.get_mut(&(pop_slot, building_slot, resource));
                            let left = left?;
                            *left = left.saturating_sub(own);
                        }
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
    pub fn snapshot_for_book(place: &crate::PlaceState, book: &ContractBook) -> Option<Self> {
        Self::snapshot_with_estates(place, &book.estates)
    }

    /// Stage-opening ownership share and total weight for `(building, pop)`.
    #[must_use]
    pub fn share_ratio(&self, building: usize, pop: usize) -> Option<(u64, u64)> {
        let share = *self.shares.get(building)?.get(pop)?;
        let total = *self.totals.get(building)?;
        Some((share, total))
    }

    /// Remaining stage allowance for `(pop, building, resource)`.
    #[must_use]
    pub fn remaining_allowance(
        &self,
        pop: usize,
        building: usize,
        resource: Resource,
    ) -> Option<u64> {
        let pop_slot = u64::try_from(pop).ok()?;
        let building_slot = u32::try_from(building).ok()?;
        Some(self.allowances.remaining(pop_slot, building_slot, resource))
    }
}
