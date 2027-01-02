//! What a craft workshop really sold and used over the past year (CK-655).
//!
//! Each movement calls one function here, on the path that commits it. The record is part of the building, so a noon that
//! fails and is repeated rebuilds it with everything else.

use crate::ledger_ops::made_room::main_good_cost;
pub use crate::state_records::work::WorkshopEarnings;
use crate::{BuildingState, DataError, Date, PlaceState, Rules, is_craft_workshop, missing_data};
use ck_sim::exact_ratio::ExactRatio;

fn add(earnings: &mut WorkshopEarnings, amount: i128) -> Result<(), DataError> {
    earnings.running = i128::from(earnings.running)
        .checked_add(amount)
        .and_then(|total| i64::try_from(total).ok())
        .ok_or_else(overflow)?;
    Ok(())
}

/// An empty record for a workshop that goes on with what is in its store.
///
/// # Errors
/// Returns an error for a state that does not fit the rules.
pub fn begin(rules: &Rules, building: &BuildingState) -> Result<WorkshopEarnings, DataError> {
    Ok(WorkshopEarnings {
        store: main_good_in_store(rules, building)?.0,
        ..WorkshopEarnings::default()
    })
}

/// Count the running quarter if it was full, with what its store of `store` units gained or lost at `cost_milli` each.
fn close_quarter(
    earnings: &mut WorkshopEarnings,
    store: u64,
    cost_milli: u64,
) -> Result<(), DataError> {
    if earnings.full {
        let gained = (i128::from(store) - i128::from(earnings.store))
            .checked_mul(i128::from(cost_milli))
            .ok_or_else(overflow)?;
        add(earnings, gained)?;
        earnings.quarters.rotate_right(1);
        earnings.quarters[0] = earnings.running;
        earnings.filled = (earnings.filled + 1).min(4);
    }
    earnings.running = 0;
    earnings.full = true;
    earnings.store = store;
    Ok(())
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
#[inline]
#[must_use]
pub fn is_product(rules: &Rules, kind: &str, good: usize) -> bool {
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
    add(
        &mut building.earnings,
        i128::try_from(worth_milli).map_err(|_| overflow())?,
    )
}

/// Units of a product an owner's household took home. Goods no household uses are not income.
///
/// # Errors
/// Returns an error if the record of earnings overflows.
pub fn taken_home(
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
        add(
            &mut building.earnings,
            i128::try_from(share).map_err(|_| overflow())?,
        )?;
    }
    Ok(())
}

/// What each workshop holds of a good, taken before a contract payment draws on the place.
pub fn holdings(place: &PlaceState, good: usize) -> Vec<(usize, u64)> {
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
///
/// # Errors
/// Refuses a workshop that holds more than before, a good without a price, and an overflow.
pub fn contract_payment(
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
            add(&mut building.earnings, -value(units, price)?)?;
        }
    }
    Ok(())
}

/// Charge what hired workers earned in the month, whether it was paid or is still owed.
///
/// # Errors
/// Returns an error if the record of earnings overflows.
pub fn wages(building: &mut BuildingState, earned_milli: u64) -> Result<(), DataError> {
    if keeps_record(building) {
        add(&mut building.earnings, -i128::from(earned_milli))?;
    }
    Ok(())
}

/// Charge a month's structural upkeep, rounded once, half away from zero.
///
/// # Errors
/// Returns an error for a cost that is too large to count.
pub fn upkeep(building: &mut BuildingState, cost: &ExactRatio) -> Result<(), DataError> {
    if keeps_record(building) {
        let cost = i128::try_from(cost.round().to_integer()).map_err(|_| overflow())?;
        add(&mut building.earnings, -cost)?;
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
            close_quarter(&mut building.earnings, store, cost)?;
        }
    }
    Ok(())
}
