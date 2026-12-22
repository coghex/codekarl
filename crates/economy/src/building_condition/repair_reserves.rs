//! Repair backing, stock debits, commitment, and estate capture.

use super::{BTreeSet, RepairSource, remaining_repair_materials};

/// One source's backed reservation of one repair good.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RepairReserveLot {
    /// Milli-units reserved from an already-open pantry.
    pub pantry_milli: u64,
    /// Whole stock units earmarked but not yet opened.
    pub earmarked_units: u64,
    /// Total milli-units still reserved, including the pantry part.
    pub reserved_milli: u64,
}

impl RepairReserveLot {
    /// Debit a committed part of this lot; unopened earmarks remain whole.
    /// The returned balances belong to the same source as the reserve.
    ///
    /// # Errors
    /// Rejects inconsistent backing or a debit larger than the reservation.
    pub fn committed_balances(
        &self,
        debit_milli: u64,
        pantry_milli: u64,
        whole_units: u64,
    ) -> Result<RepairDebit, &'static str> {
        self.validate().map_err(|_| "invalid repair lot")?;
        if debit_milli > self.reserved_milli
            || self.pantry_milli > pantry_milli
            || self.earmarked_units > whole_units
        {
            return Err("repair lot is not backed");
        }
        let from_pantry = debit_milli.min(self.pantry_milli);
        let left = debit_milli - from_pantry;
        let opened = left.div_ceil(1000);
        if opened > self.earmarked_units {
            return Err("repair exceeds earmarked units");
        }
        let remainder =
            u128::from(pantry_milli - from_pantry) + u128::from(opened) * 1000 - u128::from(left);
        Ok(RepairDebit {
            pantry_milli: u64::try_from(remainder).map_err(|_| "repair pantry overflow")?,
            whole_units: whole_units - opened,
            opened_units: opened,
        })
    }

    /// Reserve an exact milli-unit need from an eligible pantry and whole stock.
    ///
    /// # Errors
    /// Rejects a need larger than the available backing or overflowing units.
    pub fn new(need: u64, pantry: u64, whole: u64) -> Result<Self, &'static str> {
        let pantry_milli = pantry.min(need);
        let earmarked_units = (need - pantry_milli).div_ceil(1000);
        if earmarked_units > whole {
            return Err("insufficient repair reserve backing");
        }
        Ok(Self {
            pantry_milli,
            earmarked_units,
            reserved_milli: need,
        })
    }

    /// Apply a new estate lock against currently eligible whole stock.
    /// Unreserved units lock first; earmarks displaced by the rest no longer
    /// back the reserve. Already-open pantry balance is never locked.
    ///
    /// # Errors
    /// Rejects inconsistent stock, lock or reserve backing.
    pub fn lock(&mut self, whole_stock: u64, lock_units: u64) -> Result<(), &'static str> {
        if self.earmarked_units > whole_stock || lock_units > whole_stock {
            return Err("invalid repair reserve lock");
        }
        let backing = self
            .earmarked_units
            .checked_mul(1000)
            .and_then(|n| n.checked_add(self.pantry_milli))
            .ok_or("repair reserve overflow")?;
        if self.reserved_milli < self.pantry_milli || self.reserved_milli > backing {
            return Err("invalid repair reserve backing");
        }
        let unreserved = whole_stock - self.earmarked_units;
        let displaced = lock_units.saturating_sub(unreserved);
        self.earmarked_units -= displaced;
        let remaining = self
            .earmarked_units
            .checked_mul(1000)
            .and_then(|n| n.checked_add(self.pantry_milli))
            .ok_or("repair reserve overflow")?;
        self.reserved_milli = self.reserved_milli.min(remaining);
        Ok(())
    }
}

/// Source balances after a repair debit, including opened-unit accounting.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RepairDebit {
    /// Opened pantry balance left at the source.
    pub pantry_milli: u64,
    /// Whole stock left at the source.
    pub whole_units: u64,
    /// Whole units opened by this debit.
    pub opened_units: u64,
}

/// Divide each committed good over the sources in the order they were reserved.
///
/// # Errors
/// Rejects overflow or a commitment larger than the surviving reserve.
pub fn split_repair_debits(
    reserve: &std::collections::BTreeMap<
        RepairSource,
        std::collections::BTreeMap<u32, RepairReserveLot>,
    >,
    debit: &std::collections::BTreeMap<u32, u64>,
    source_order: &[RepairSource],
) -> Result<
    std::collections::BTreeMap<RepairSource, std::collections::BTreeMap<u32, u64>>,
    &'static str,
> {
    let mut seen = BTreeSet::new();
    if source_order.iter().any(|source| !seen.insert(source))
        || reserve.keys().any(|source| !seen.contains(source))
    {
        return Err("invalid repair source order");
    }
    let mut result = std::collections::BTreeMap::new();
    for (&good, &amount) in debit {
        let mut left = amount;
        for source in source_order {
            let Some(goods) = reserve.get(source) else {
                continue;
            };
            let available = goods.get(&good).map_or(0, |lot| lot.reserved_milli);
            let take = left.min(available);
            if take != 0 {
                result
                    .entry(source.clone())
                    .or_insert_with(std::collections::BTreeMap::new)
                    .insert(good, take);
                left -= take;
            }
            if left == 0 {
                break;
            }
        }
        if left != 0 {
            return Err("repair debit exceeds surviving reserve");
        }
    }
    Ok(result)
}

/// Commit one building's closing-month plan, releasing all unused backing.
/// Returns the whole units opened by good for the payday stock ledger.
/// Changes are staged so an invalid reserve cannot partially settle a place.
///
/// # Errors
/// Rejects invalid saved plans, estate holds, inventories or arithmetic.
#[expect(
    clippy::too_many_lines,
    reason = "One staged operation settles all repair sources atomically."
)]
pub(crate) fn commit_repair_building(
    rules: &crate::Rules,
    place: &mut crate::PlaceState,
    book: &crate::contracts::ContractBook,
    building_index: usize,
) -> Result<Vec<u64>, crate::DataError> {
    let fail = || crate::missing_data("building.repair".into(), "invalid repair commitment");
    let existing = place.buildings.get(building_index).ok_or_else(fail)?;
    if existing
        .condition
        .repair_intent
        .as_ref()
        .and_then(|intent| intent.plan.as_ref())
        .is_none()
    {
        return Ok(vec![0; rules.goods.len()]);
    }
    let mut staged = place.clone();
    let building = staged.buildings.get_mut(building_index).ok_or_else(fail)?;
    let Some(intent) = building.condition.repair_intent.clone() else {
        return Ok(vec![0; rules.goods.len()]);
    };
    let Some(plan) = intent.plan else {
        return Ok(vec![0; rules.goods.len()]);
    };
    let reserve = std::mem::take(&mut building.condition.repair_reserve);
    let mut held = std::collections::BTreeMap::<u32, u64>::new();
    for goods in reserve.values() {
        for (&good, lot) in goods {
            let entry = held.entry(good).or_default();
            *entry = entry.checked_add(lot.reserved_milli).ok_or_else(fail)?;
        }
    }
    let committed = plan.commitment(&held).map_err(|_| fail())?;
    let parts = split_repair_debits(&reserve, &committed.debit_milli, &plan.source_order)
        .map_err(|_| fail())?;
    let locks = crate::contracts::PlaceEstateLocks::snapshot(&staged, book).ok_or_else(fail)?;
    let mut opened = vec![0_u64; rules.goods.len()];
    for (source, goods) in parts {
        for (good, amount) in goods {
            let index = usize::try_from(good).map_err(|_| fail())?;
            let name = &rules.goods.get(index).ok_or_else(fail)?.id;
            let lot = reserve
                .get(&source)
                .and_then(|goods| goods.get(&good))
                .ok_or_else(fail)?;
            let debit = match source {
                RepairSource::Building => {
                    let building = staged.buildings.get_mut(building_index).ok_or_else(fail)?;
                    let physical = building
                        .storehouse_accounts
                        .as_ref()
                        .map_or(&building.stock, |accounts| &accounts.communal)
                        .get(index)
                        .copied()
                        .ok_or_else(fail)?;
                    let pantry = building
                        .recipe_state
                        .pantry_milli
                        .get(name)
                        .copied()
                        .unwrap_or(0);
                    let debit = lot
                        .committed_balances(amount, pantry, physical)
                        .map_err(|_| fail())?;
                    let (stock_age, pantry_age) = crate::spoilage::building_pantry_transition(
                        building,
                        good,
                        physical,
                        pantry,
                        debit.opened_units,
                        debit.pantry_milli,
                    )
                    .ok_or_else(fail)?;
                    crate::daily_production::debit_building(
                        building,
                        index,
                        debit.opened_units,
                        locks
                            .building_good_split(building_index, good)
                            .ok_or_else(fail)?,
                        crate::daily_production::DrawSource::Ordinary,
                    )
                    .ok_or_else(fail)?;
                    crate::spoilage::commit_building_pantry_transition(
                        building, stock_age, pantry_age,
                    );
                    if debit.pantry_milli == 0 {
                        building.recipe_state.pantry_milli.remove(name);
                    } else {
                        building
                            .recipe_state
                            .pantry_milli
                            .insert(name.clone(), debit.pantry_milli);
                    }
                    debit
                }
            };
            opened[index] = opened[index]
                .checked_add(debit.opened_units)
                .ok_or_else(fail)?;
        }
    }
    let condition = &mut staged.buildings[building_index].condition;
    condition
        .book_repair(intent.target, &committed.progress)
        .map_err(|_| fail())?;
    if condition.value == intent.target {
        condition.repair_intent = None;
    } else if let Some(intent) = &mut condition.repair_intent {
        intent.plan = None;
    }
    if let Some(target) = staged.buildings[building_index]
        .condition
        .repair_intent
        .as_ref()
        .map(|intent| intent.target)
    {
        let materials =
            remaining_repair_materials(rules, &staged.buildings[building_index], target)?;
        staged.buildings[building_index]
            .condition
            .repair_intent
            .as_mut()
            .ok_or_else(fail)?
            .remaining_materials = materials;
    }
    *place = staged;
    Ok(opened)
}

impl ck_sim::Canonical for RepairReserveLot {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), ck_sim::CanonicalError> {
        self.validate()?;
        self.pantry_milli.encode(out)?;
        self.earmarked_units.encode(out)?;
        self.reserved_milli.encode(out)
    }
    fn decode(input: &mut ck_sim::Reader<'_>) -> Result<Self, ck_sim::CanonicalError> {
        let lot = Self {
            pantry_milli: u64::decode(input)?,
            earmarked_units: u64::decode(input)?,
            reserved_milli: u64::decode(input)?,
        };
        lot.validate()?;
        Ok(lot)
    }
}

impl RepairReserveLot {
    fn validate(&self) -> Result<(), ck_sim::CanonicalError> {
        let backing = u128::from(self.earmarked_units) * 1000 + u128::from(self.pantry_milli);
        if self.reserved_milli < self.pantry_milli || u128::from(self.reserved_milli) > backing {
            return Err(ck_sim::CanonicalError::BadTag {
                ty: "repair reserve backing",
                tag: 0,
            });
        }
        Ok(())
    }
}

/// Apply a newly captured estate to repair backing on the staged place.
/// The caller has already captured the estate and commits the staged place
/// and book together, so any error leaves the live state unchanged.
pub(crate) fn apply_estate_capture(
    place: &mut crate::PlaceState,
    book: &crate::contracts::ContractBook,
    dead: u64,
) -> Result<(), &'static str> {
    use crate::contracts::Resource;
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

/// The portion of this building's opened pantry held for repair.
pub(crate) fn reserved_building_pantry(
    building: &crate::BuildingState,
    good: usize,
) -> Option<u64> {
    let good = u32::try_from(good).ok()?;
    Some(
        building
            .condition
            .repair_reserve
            .get(&RepairSource::Building)
            .and_then(|goods| goods.get(&good))
            .map_or(0, |lot| lot.pantry_milli),
    )
}
