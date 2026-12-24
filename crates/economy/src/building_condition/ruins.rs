//! Saved ruins, expiry, away-hand references, and removal.

use super::standing_units;

/// Whether a ruin has decayed after the given number of calendar months.
#[must_use]
pub const fn ruin_expired(form: crate::BuildingForm, age_months: u32) -> bool {
    matches!(
        form,
        crate::BuildingForm::WattleClay | crate::BuildingForm::Timber
    ) && age_months >= 60
}

/// One collapsed piece of a building, retained with its original form and date.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ruin {
    /// Structural form at the time of collapse.
    pub form: crate::BuildingForm,
    /// Capacity units lost, from one to five.
    pub units: u8,
    /// Calendar year and month of collapse.
    pub year: u16,
    /// Calendar month of collapse.
    pub month: u8,
}

impl Ruin {
    fn valid(&self) -> bool {
        (1..=5).contains(&self.units) && self.year != 0 && (1..=12).contains(&self.month)
    }
}

impl ck_sim::Canonical for Ruin {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), ck_sim::CanonicalError> {
        if !self.valid() {
            return Err(ck_sim::CanonicalError::BadTag {
                ty: "building ruin",
                tag: 0,
            });
        }
        self.form.encode(out)?;
        self.units.encode(out)?;
        self.year.encode(out)?;
        self.month.encode(out)
    }
    fn decode(input: &mut ck_sim::Reader<'_>) -> Result<Self, ck_sim::CanonicalError> {
        let ruin = Self {
            form: crate::BuildingForm::decode(input)?,
            units: u8::decode(input)?,
            year: u16::decode(input)?,
            month: u8::decode(input)?,
        };
        if !ruin.valid() {
            return Err(ck_sim::CanonicalError::BadTag {
                ty: "building ruin",
                tag: 0,
            });
        }
        Ok(ruin)
    }
}

/// Remove timber and wattle ruins after sixty calendar months.
///
/// # Errors
/// Rejects an invalid or earlier date, without changing the list.
pub fn decay_ruins(ruins: &mut Vec<Ruin>, year: u16, month: u8) -> Result<(), &'static str> {
    if year == 0 || !(1..=12).contains(&month) {
        return Err("invalid ruin date");
    }
    let now = u32::from(year) * 12 + u32::from(month - 1);
    if ruins
        .iter()
        .any(|ruin| !ruin.valid() || u32::from(ruin.year) * 12 + u32::from(ruin.month - 1) > now)
    {
        return Err("invalid future ruin");
    }
    ruins.retain(|ruin| {
        let then = u32::from(ruin.year) * 12 + u32::from(ruin.month - 1);
        !ruin_expired(ruin.form, now - then)
    });
    Ok(())
}

/// Whether a job or expedition still holds a hand from this building.
/// A ruins-only row cannot be removed while any such reference remains.
#[must_use]
pub fn ruin_has_away_reference(trade: &crate::trade::PlaceTrade, building: u32) -> bool {
    let held = |by_building: &[(u32, u64)], rows: &[crate::away::AwayRow]| {
        by_building
            .iter()
            .any(|&(index, count)| index == building && count != 0)
            || rows
                .iter()
                .any(|row| row.building == Some(building) && row.count != 0)
    };
    trade
        .jobs
        .iter()
        .filter_map(|job| job.hands.as_ref())
        .any(|hands| held(&hands.by_building, &hands.rows))
        || trade
            .expeditions
            .iter()
            .flat_map(|expedition| &expedition.groups)
            .any(|group| held(&group.by_building, &group.rows))
}

fn shift_slot_map<T>(map: &mut std::collections::BTreeMap<u32, T>, removed: u32) {
    *map = std::mem::take(map)
        .into_iter()
        .filter_map(|(index, value)| {
            (index != removed).then_some((index - u32::from(index > removed), value))
        })
        .collect();
}

/// Release returned hands and remove empty, expired ruins at the monthly pass.
/// All saved and live building slots are shifted together; opened pantry losses
/// are kept separately from the whole-stock ledger.
///
/// # Errors
/// Leaves the place and contract book unchanged for invalid employment, holds or inventory.
#[expect(
    clippy::too_many_lines,
    reason = "A removed slot must update each saved reference atomically."
)]
pub fn remove_expired_ruins(
    rules: &crate::Rules,
    place: &mut crate::PlaceState,
    book: &mut crate::contracts::ContractBook,
    date: ck_sim::Date,
    prices: &[u64],
    quality: &crate::FarmlandQuality,
    seed: u64,
) -> Result<(), crate::DataError> {
    let fail = || crate::missing_data("building.ruin".into(), "invalid ruins removal");
    if !place
        .buildings
        .iter()
        .any(|building| building.condition.ruins_only)
    {
        return Ok(());
    }
    let mut staged = place.clone();
    let mut staged_book = book.clone();
    for index in (0..staged.buildings.len()).rev() {
        let building = &staged.buildings[index];
        let definition = rules
            .buildings
            .iter()
            .find(|item| item.id == building.kind)
            .ok_or_else(fail)?;
        if !building.condition.ruins_only
            || standing_units(definition, building).map_err(|_| fail())? != 0
        {
            continue;
        }
        crate::switching::release_ruin_employment(
            rules,
            &mut staged,
            index,
            date,
            prices,
            quality,
            seed,
        )?;
        let building = &staged.buildings[index];
        let slot = u32::try_from(index).map_err(|_| fail())?;
        if !building.condition.ruins.is_empty()
            || building.stock.iter().any(|&units| units != 0)
            || building.herds.iter().any(|&heads| heads != 0)
            || ruin_has_away_reference(&staged.trade, slot)
        {
            continue;
        }
        if building.employment.iter().any(|row| row.workers != 0)
            || staged
                .pops
                .iter()
                .any(|pop| pop.employment.len() != staged.buildings.len())
        {
            return Err(fail());
        }
        for hold in staged_book
            .estates
            .values()
            .filter(|hold| hold.place == staged.id)
        {
            if hold
                .buildings
                .get(&slot)
                .is_some_and(|resources| resources.values().any(|&n| n != 0))
                || hold
                    .building_made
                    .get(&slot)
                    .is_some_and(|goods| goods.values().any(|&n| n != 0))
                || hold
                    .accounts
                    .get(&slot)
                    .is_some_and(|goods| goods.values().any(|&n| n != 0))
            {
                return Err(fail());
            }
        }
        for (good, &amount) in &building.recipe_state.pantry_milli {
            let total = staged
                .counters
                .current
                .ruin_removed_milli
                .entry(good.clone())
                .or_default();
            *total = total.checked_add(amount).ok_or_else(fail)?;
        }
        if building.storehouse_accounts.is_some() {
            if building.fee_pending.len() != rules.goods.len() {
                return Err(fail());
            }
            for (good, &units) in rules.goods.iter().zip(&building.fee_pending) {
                if units == 0 {
                    continue;
                }
                let amount = units.checked_mul(1_000).ok_or_else(fail)?;
                let total = staged
                    .counters
                    .current
                    .ruin_removed_milli
                    .entry(good.id.clone())
                    .or_default();
                *total = total.checked_add(amount).ok_or_else(fail)?;
            }
        }
        for hold in staged_book
            .estates
            .values_mut()
            .filter(|hold| hold.place == staged.id)
        {
            shift_slot_map(&mut hold.owner_shares, slot);
            shift_slot_map(&mut hold.buildings, slot);
            shift_slot_map(&mut hold.building_made, slot);
            shift_slot_map(&mut hold.accounts, slot);
        }
        for pop in &mut staged.pops {
            pop.employment.remove(index);
            for allocation in &mut pop.employment_allocations {
                allocation.remove_building_slot(slot);
            }
        }
        let shift_rows = |by_building: &mut Vec<(u32, u64)>,
                          rows: &mut Vec<crate::away::AwayRow>| {
            by_building.retain(|(building, _)| *building != slot);
            for (building, _) in by_building {
                if *building > slot {
                    *building -= 1;
                }
            }
            rows.retain(|row| row.building != Some(slot));
            for row in rows {
                if let Some(building) = &mut row.building
                    && *building > slot
                {
                    *building -= 1;
                }
            }
        };
        for hands in staged
            .trade
            .jobs
            .iter_mut()
            .filter_map(|job| job.hands.as_mut())
        {
            shift_rows(&mut hands.by_building, &mut hands.rows);
        }
        for group in staged
            .trade
            .expeditions
            .iter_mut()
            .flat_map(|expedition| &mut expedition.groups)
        {
            shift_rows(&mut group.by_building, &mut group.rows);
        }
        staged.trade.days_away = std::mem::take(&mut staged.trade.days_away)
            .into_iter()
            .filter_map(|((building, pop), value)| {
                (building != slot).then_some(((building - u32::from(building > slot), pop), value))
            })
            .collect();
        staged.trade.sick_days_millionths = std::mem::take(&mut staged.trade.sick_days_millionths)
            .into_iter()
            .filter_map(|((building, pop), value)| {
                (building != slot).then_some(((building - u32::from(building > slot), pop), value))
            })
            .collect();
        staged.trade.worked_days_millionths =
            std::mem::take(&mut staged.trade.worked_days_millionths)
                .into_iter()
                .filter_map(|((building, pop, job), value)| {
                    (building != slot)
                        .then_some(((building - u32::from(building > slot), pop, job), value))
                })
                .collect();
        if let Some(orders) = &mut staged.last_market_orders {
            orders.status_rows.retain(|row| row.building != index);
            for row in &mut orders.status_rows {
                if row.building > index {
                    row.building -= 1;
                }
            }
        }
        staged.buildings.remove(index);
        staged.supply_cache = crate::supply::Cache::default();
    }
    *place = staged;
    *book = staged_book;
    Ok(())
}
