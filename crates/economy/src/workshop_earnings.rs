//! What a craft workshop really sold and used over the past year (CK-655).
//!
//! Each movement calls one function here, on the path that commits it. The record is part of the building, so a noon that
//! fails and is repeated rebuilds it with everything else.

use crate::{
    BuildingState, Canonical, CanonicalError, DataError, Date, PlaceState, Reader, Rules,
    is_craft_workshop, missing_data, workshop_store::main_good_cost,
};
use ck_sim::exact_ratio::ExactRatio;

/// Quarters a workshop is judged on.
const YEAR_QUARTERS: usize = 4;

/// A workshop's earnings by quarter, in milli-price units. Empty for every other building.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WorkshopEarnings {
    /// The running quarter so far.
    running: i64,
    /// The counted quarters, newest first; the ones not yet filled are zero.
    quarters: [i64; YEAR_QUARTERS],
    /// How many of `quarters` are filled.
    filled: u8,
    /// Whether the running quarter began on its first day. One that did not is thrown away at its end.
    full: bool,
    /// The units of the main good in the store when the running quarter began (CK-657).
    store: u64,
}

impl WorkshopEarnings {
    /// Whether four counted quarters sum to less than nothing.
    pub fn loses(&self) -> bool {
        usize::from(self.filled) == YEAR_QUARTERS
            && self.quarters.iter().copied().map(i128::from).sum::<i128>() < 0
    }

    /// The running quarter, the counted quarters and how many of them are filled, and the store count.
    #[cfg(any(test, feature = "test-fixtures"))]
    pub(crate) fn figures(&self) -> (i64, [i64; YEAR_QUARTERS], u8, u64) {
        (self.running, self.quarters, self.filled, self.store)
    }

    /// Constructs a `WorkshopEarnings` value for integration tests.
    #[cfg(any(test, feature = "test-fixtures"))]
    #[must_use]
    pub fn test_new(quarters: [i64; 4], filled: u8, running: i64, full: bool, store: u64) -> Self {
        Self {
            running,
            quarters,
            filled,
            full,
            store,
        }
    }

    /// Returns the running quarter figure for tests.
    #[cfg(any(test, feature = "test-fixtures"))]
    #[must_use]
    pub fn test_running(&self) -> i64 {
        self.running
    }

    /// Sets the running quarter figure for tests.
    #[cfg(any(test, feature = "test-fixtures"))]
    pub fn test_set_running(&mut self, value: i64) {
        self.running = value;
    }

    /// Returns the counted quarters, filled count, and full-quarter flag for tests.
    #[cfg(any(test, feature = "test-fixtures"))]
    #[must_use]
    pub fn test_quarters_state(&self) -> ([i64; 4], u8, bool) {
        (self.quarters, self.filled, self.full)
    }

    fn add(&mut self, amount: i128) -> Result<(), DataError> {
        self.running = i128::from(self.running)
            .checked_add(amount)
            .and_then(|total| i64::try_from(total).ok())
            .ok_or_else(overflow)?;
        Ok(())
    }

    /// An empty record for a workshop that goes on with what is in its store.
    ///
    /// # Errors
    /// Returns an error for a state that does not fit the rules.
    pub fn begin(rules: &Rules, building: &BuildingState) -> Result<Self, DataError> {
        Ok(Self {
            store: main_good_in_store(rules, building)?.0,
            ..Self::default()
        })
    }

    /// Count the running quarter if it was full, with what its store of `store` units gained or lost at `cost_milli` each.
    fn close_quarter(&mut self, store: u64, cost_milli: u64) -> Result<(), DataError> {
        if self.full {
            let gained = (i128::from(store) - i128::from(self.store))
                .checked_mul(i128::from(cost_milli))
                .ok_or_else(overflow)?;
            self.add(gained)?;
            self.quarters.rotate_right(1);
            self.quarters[0] = self.running;
            self.filled = (self.filled + 1).min(4);
        }
        self.running = 0;
        self.full = true;
        self.store = store;
        Ok(())
    }
}

impl Canonical for WorkshopEarnings {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        self.running.encode(out)?;
        for quarter in &self.quarters {
            quarter.encode(out)?;
        }
        self.filled.encode(out)?;
        self.full.encode(out)?;
        self.store.encode(out)
    }

    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        let running = i64::decode(input)?;
        let mut quarters = [0; YEAR_QUARTERS];
        for quarter in &mut quarters {
            *quarter = i64::decode(input)?;
        }
        let filled = u8::decode(input)?;
        if quarters
            .iter()
            .skip(usize::from(filled))
            .any(|quarter| *quarter != 0)
            || usize::from(filled) > YEAR_QUARTERS
        {
            return Err(CanonicalError::BadTag {
                ty: "workshop earnings",
                tag: filled,
            });
        }
        Ok(Self {
            running,
            quarters,
            filled,
            full: bool::decode(input)?,
            store: u64::decode(input)?,
        })
    }
}

fn overflow() -> DataError {
    missing_data("workshop.earnings".into(), "earnings overflow")
}

fn value(units: u64, price_milli: u64) -> Result<i128, DataError> {
    i128::try_from(u128::from(units) * u128::from(price_milli)).map_err(|_| overflow())
}

/// The units of a workshop's main good in its store, and the fixed cost of one.
fn main_good_in_store(rules: &Rules, building: &BuildingState) -> Result<(u64, u64), DataError> {
    let Some((good, cost)) = main_good_cost(rules, &building.kind)? else {
        return Ok((0, 0));
    };
    Ok((building.stock.get(good).copied().unwrap_or(0), cost))
}

fn keeps_record(building: &BuildingState) -> bool {
    !building.abandoned && is_craft_workshop(&building.kind)
}

/// Whether a craft workshop of this kind can make the good by any of its methods.
pub(crate) fn is_product(rules: &Rules, kind: &str, good: usize) -> bool {
    is_craft_workshop(kind) && makes(rules, kind, good)
}

/// Whether a building of this kind can make the good by any of its methods.
pub(crate) fn makes(rules: &Rules, kind: &str, good: usize) -> bool {
    let Some(id) = rules.goods.get(good).map(|good| &good.id) else {
        return false;
    };
    rules
        .buildings
        .iter()
        .find(|definition| definition.id == kind)
        .is_some_and(|definition| {
            definition.methods.iter().any(|method| {
                method.annual_output.contains_key(id)
                    || method.byproducts.contains_key(id)
                    || method.weight_byproducts.iter().any(|item| item.good == *id)
                    || method.recipes.iter().any(|recipe| {
                        recipe.outputs_milli.contains_key(id)
                            || recipe
                                .physical_byproducts
                                .iter()
                                .any(|product| product.output_good == *id)
                    })
            })
        })
}

/// Food, drink, clothing, comforts and the fuels a hearth burns.
fn households_use(rules: &Rules, good: usize) -> bool {
    rules.goods.get(good).is_some_and(|item| {
        item.kcal > 0
            || item.clothing_person_days > 0
            || item.necessities_centi > 0
            || item.niceties_centi > 0
            || item.luxuries_centi > 0
            || rules.fuel_supply(good) > 0
    })
}

/// Units of a product that left for pay: sold, loaded for a trip, or paid as a wage or under a contract.
///
/// # Errors
/// Returns an error when an amount is too large to count.
pub fn income(
    rules: &Rules,
    building: &mut BuildingState,
    good: usize,
    units: u64,
    price_milli: u64,
) -> Result<(), DataError> {
    sold(
        rules,
        building,
        good,
        u128::from(units) * u128::from(price_milli),
    )
}

/// A product that left for pay worth `worth_milli` in all.
///
/// # Errors
/// Returns an error when an amount is too large to count.
pub fn sold(
    rules: &Rules,
    building: &mut BuildingState,
    good: usize,
    worth_milli: u128,
) -> Result<(), DataError> {
    if worth_milli == 0 || !keeps_record(building) || !is_product(rules, &building.kind, good) {
        return Ok(());
    }
    building
        .earnings
        .add(i128::try_from(worth_milli).map_err(|_| overflow())?)
}

/// Units of a product an owner's household took home. Goods no household uses are not income.
pub(crate) fn taken_home(
    rules: &Rules,
    building: &mut BuildingState,
    good: usize,
    units: u64,
    price_milli: u64,
) -> Result<(), DataError> {
    if households_use(rules, good) {
        income(rules, building, good, units, price_milli)?;
    }
    Ok(())
}

/// One source of a payment at noon.
pub struct PaymentPart {
    /// The paying building, or none for the payer's own store.
    pub building: Option<usize>,
    /// The good given.
    pub good: usize,
    /// How many units of it.
    pub units: u64,
    /// The good's price at the seller's place that day.
    pub price_milli: u64,
}

/// Credit each workshop its share, rounded down, of the agreed price of what a payment bought.
///
/// # Errors
/// Returns an error when an amount is too large to count.
pub fn payment(
    rules: &Rules,
    buildings: &mut [BuildingState],
    agreed_milli: u128,
    parts: &[PaymentPart],
) -> Result<(), DataError> {
    let worth = |part: &PaymentPart| u128::from(part.units) * u128::from(part.price_milli);
    let total = parts
        .iter()
        .try_fold(0_u128, |sum, part| sum.checked_add(worth(part)))
        .ok_or_else(overflow)?;
    if total == 0 {
        return Ok(());
    }
    let mut paying = parts
        .iter()
        .filter_map(|part| part.building)
        .collect::<Vec<_>>();
    paying.sort_unstable();
    paying.dedup();
    for index in paying {
        let building = buildings.get_mut(index).ok_or_else(overflow)?;
        if !keeps_record(building) {
            continue;
        }
        let own = parts
            .iter()
            .filter(|part| {
                part.building == Some(index) && is_product(rules, &building.kind, part.good)
            })
            .map(worth)
            .sum::<u128>();
        let share = agreed_milli.checked_mul(own).ok_or_else(overflow)? / total;
        building
            .earnings
            .add(i128::try_from(share).map_err(|_| overflow())?)?;
    }
    Ok(())
}

/// What each workshop holds of a good, taken before a contract payment draws on the place.
pub(crate) fn holdings(place: &PlaceState, good: usize) -> Vec<(usize, u64)> {
    place
        .buildings
        .iter()
        .enumerate()
        .filter(|(_, building)| keeps_record(building))
        .filter_map(|(index, building)| {
            building
                .stock
                .get(good)
                .filter(|held| **held > 0)
                .map(|held| (index, *held))
        })
        .collect()
}

/// Credit what a contract payment took from each workshop since `before`.
pub(crate) fn contract_payment(
    rules: &Rules,
    place: &mut PlaceState,
    good: usize,
    before: &[(usize, u64)],
) -> Result<(), DataError> {
    for &(index, held) in before {
        let building = &mut place.buildings[index];
        let units = held
            .checked_sub(building.stock[good])
            .ok_or_else(overflow)?;
        if units > 0 {
            let price = *place
                .prices_milli
                .get(good)
                .ok_or_else(|| missing_data("workshop.earnings".into(), "missing price"))?;
            income(rules, building, good, units, price)?;
        }
    }
    Ok(())
}

/// Charge the materials a workshop took from stock into its work. Its own products are not charged.
pub(crate) fn materials(
    rules: &Rules,
    building: &mut BuildingState,
    opened: &[u64],
    prices_milli: &[u64],
) -> Result<(), DataError> {
    if !keeps_record(building) {
        return Ok(());
    }
    for (good, (&units, &price)) in opened.iter().zip(prices_milli).enumerate() {
        if units > 0 && !is_product(rules, &building.kind, good) {
            building.earnings.add(-value(units, price)?)?;
        }
    }
    Ok(())
}

/// Charge what hired workers earned in the month, whether it was paid or is still owed.
pub(crate) fn wages(building: &mut BuildingState, earned_milli: u64) -> Result<(), DataError> {
    if keeps_record(building) {
        building.earnings.add(-i128::from(earned_milli))?;
    }
    Ok(())
}

/// Charge a month's structural upkeep, rounded once, half away from zero.
pub(crate) fn upkeep(building: &mut BuildingState, cost: &ExactRatio) -> Result<(), DataError> {
    if keeps_record(building) {
        let cost = i128::try_from(cost.round().to_integer()).map_err(|_| overflow())?;
        building.earnings.add(-cost)?;
    }
    Ok(())
}

/// On the first day of a quarter, after that day's payday, downsizes and upkeep, count the quarter just ended if it was full
/// and begin the next. Main goods that joined or left the store count at their fixed cost, so filling it is not a loss (CK-657).
pub(crate) fn close_quarters(
    rules: &Rules,
    place: &mut PlaceState,
    date: Date,
) -> Result<(), DataError> {
    if date.day != 1 || !matches!(date.month, 1 | 4 | 7 | 10) {
        return Ok(());
    }
    for building in &mut place.buildings {
        if keeps_record(building) {
            let (store, cost) = main_good_in_store(rules, building)?;
            building.earnings.close_quarter(store, cost)?;
        }
    }
    Ok(())
}
