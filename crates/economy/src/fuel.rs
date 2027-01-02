//! Fuel accounting and ordering for the daily economy.
use super::{
    DailyConsumptionLedger, DataError, EconomyState, PlaceState, PopState, Rules, missing_data,
    receive_pop,
};
use std::collections::BTreeMap;

use num_bigint::BigUint;

pub(crate) mod after_homes;
pub(crate) mod floor;
mod schedule;
pub(crate) mod surplus;

pub(crate) use after_homes::{
    LookFuel, SpareFuel, SpareTallow, is_zero_procurement_input, is_zero_procurement_recipe_input,
};
pub use schedule::Schedule;
pub use surplus::{Homes, Origin, Rounds, SurplusDay, is_home_fuel};

/// Compares two goods by price for what each supplies, the cheaper first. Each is given by its index and its supply.
#[inline]
#[must_use]
pub fn compare_effective_rate(
    prices: &[u64],
    a: (usize, u128),
    b: (usize, u128),
) -> std::cmp::Ordering {
    let left = u128::from(prices[a.0]).checked_mul(b.1);
    let right = u128::from(prices[b.0]).checked_mul(a.1);
    match (left, right) {
        (Some(left), Some(right)) => left.cmp(&right),
        _ => (BigUint::from(prices[a.0]) * BigUint::from(b.1))
            .cmp(&(BigUint::from(prices[b.0]) * BigUint::from(a.1))),
    }
}

/// Rank class members with their effective `supply * quality_pm` by price per effective class unit,
/// preserving good order on ties.
pub(crate) fn class_ranking_with_effective(
    rules: &Rules,
    prices: &[u64],
    class: &str,
    quality: &BTreeMap<String, u64>,
    dearest_first: bool,
) -> Result<Vec<(usize, u128)>, DataError> {
    if prices.len() != rules.goods.len() {
        return Err(missing_data(
            "class.prices".to_owned(),
            "price dimensions do not match goods",
        ));
    }
    let mut members = Vec::new();
    rules.for_each_category_member(class, |index, supplied| {
        let quality_pm = if quality.is_empty() {
            1000
        } else {
            quality.get(&rules.goods[index].id).copied().unwrap_or(1000)
        };
        if quality_pm == 0 {
            return Err(missing_data(
                "class.quality".to_owned(),
                "quality must be positive",
            ));
        }
        members.push((index, supplied * u128::from(quality_pm)));
        Ok(())
    })?;
    members.sort_by(|&a, &b| {
        let order = compare_effective_rate(prices, a, b);
        if dearest_first {
            order.reverse()
        } else {
            order
        }
    });
    Ok(members)
}

/// Cheapest class member `(good_index, supplied * quality_pm)`, matching
/// `class_ranking(..., false).first()` without allocating or sorting.
pub(crate) fn cheapest_class_member(
    rules: &Rules,
    prices: &[u64],
    class: &str,
    quality: &BTreeMap<String, u64>,
) -> Result<Option<(usize, u128)>, DataError> {
    if prices.len() != rules.goods.len() {
        return Err(missing_data(
            "class.prices".to_owned(),
            "price dimensions do not match goods",
        ));
    }
    let mut best: Option<(usize, u128)> = None;
    rules.for_each_category_member(class, |index, supplied| {
        let quality_pm = if quality.is_empty() {
            1000
        } else {
            quality.get(&rules.goods[index].id).copied().unwrap_or(1000)
        };
        if quality_pm == 0 {
            return Err(missing_data(
                "class.quality".to_owned(),
                "quality must be positive",
            ));
        }
        let candidate = (index, supplied * u128::from(quality_pm));
        if best.is_none_or(|cur| compare_effective_rate(prices, candidate, cur).is_lt()) {
            best = Some(candidate);
        }
        Ok(())
    })?;
    Ok(best)
}

/// Rank class members by price per effective class unit, preserving good order on ties.
///
/// # Errors
/// Returns an error if the class has no member with a price, or a total overflows.
pub fn class_ranking(
    rules: &Rules,
    prices: &[u64],
    class: &str,
    quality: &BTreeMap<String, u64>,
    dearest_first: bool,
) -> Result<Vec<usize>, DataError> {
    Ok(
        class_ranking_with_effective(rules, prices, class, quality, dearest_first)?
            .into_iter()
            .map(|(index, _)| index)
            .collect(),
    )
}

/// The fuels in the order of their price for heat, the cheapest first or, with `dearest_first`, the dearest.
///
/// # Errors
/// Returns an error for prices that do not fit the goods.
pub fn fuel_ranking(
    rules: &Rules,
    prices: &[u64],
    dearest_first: bool,
) -> Result<Vec<usize>, DataError> {
    if prices.len() != rules.goods.len() {
        return Err(missing_data(
            "class.prices".to_owned(),
            "price dimensions do not match goods",
        ));
    }
    let mut members = Vec::new();
    let _ = rules.for_each_fuel_member::<()>(|index, supply| {
        members.push((index, supply));
        Ok(())
    });
    members.sort_by(|&a, &b| {
        let order = compare_effective_rate(prices, a, b);
        if dearest_first {
            order.reverse()
        } else {
            order
        }
    });
    Ok(members.into_iter().map(|(index, _)| index).collect())
}

/// Which fuels a home burns before others against the cold: ordinary fuel, then manure (CK-739), then what is also burned for light
/// (CK-724).
#[must_use]
pub fn heat_group(rules: &Rules, good: usize) -> usize {
    if crate::meal_energy::burned_daily(rules, &rules.goods[good]) {
        2
    } else {
        usize::from(rules.goods[good].id == crate::manure::MANURE)
    }
}

/// The fuels in the order a home burns them: by group, and in a group the cheapest heat first.
fn burning_ranking(rules: &Rules, prices: &[u64]) -> Result<Vec<usize>, DataError> {
    let mut ranking = fuel_ranking(rules, prices, false)?;
    ranking.sort_by_key(|&good| heat_group(rules, good));
    Ok(ranking)
}

/// The heat of some units of a good in an extra fire. Manure keeps out cold but gives no extra comfort (CK-739).
#[must_use]
pub fn comfort_heat(good: &crate::Good, units: u128) -> u128 {
    if good.id == crate::manure::MANURE {
        0
    } else {
        good.category_supplied("fuel", units)
    }
}

/// The heat that a stock can give an extra fire: that of its fuels but manure, with the hearth's, and none without a whole unit of such
/// a fuel.
///
/// # Errors
/// Returns an error when the heat overflows.
pub fn comfort_holding(rules: &Rules, stock: &[u64], hearth: u64) -> Result<u128, DataError> {
    let overflow = || missing_data("fuel.comfort".to_owned(), "holding overflow");
    let heat = rules
        .goods
        .iter()
        .zip(stock)
        .try_fold(0_u128, |total, (good, &units)| {
            if units == 0 {
                return Some(total);
            }
            total.checked_add(comfort_heat(good, u128::from(units)))
        })
        .ok_or_else(overflow)?;
    if heat == 0 {
        return Ok(0);
    }
    heat.checked_add(u128::from(hearth)).ok_or_else(overflow)
}

/// The heat of the fuel in `stock` and in the hearth, in thousandths of a fuel unit.
///
/// # Errors
/// Returns an error when the stock does not fit the goods or the sum overflows.
pub fn fuel_holding(rules: &Rules, stock: &[u64], hearth: u64) -> Result<u128, DataError> {
    if stock.len() != rules.goods.len() {
        return Err(missing_data(
            "fuel.stock".to_owned(),
            "stock dimensions do not match goods",
        ));
    }
    let mut total = u128::from(hearth);
    rules.for_each_fuel_member(|index, supply| {
        let amount = stock[index];
        if amount != 0 {
            total = total
                .checked_add(u128::from(amount).saturating_mul(supply))
                .ok_or_else(|| missing_data("fuel.holding".to_owned(), "holding overflow"))?;
        }
        Ok(())
    })?;
    Ok(total)
}

/// A place's fuel capacity at full staffing, in thousandths of the fuel units of one year: for every standing level of every producing
/// building, the annual amount of each fuel good of its method's outputs and by-products (a by-product at its fixed amount) times what a
/// unit of it supplies, at the suitability of the level's own ground and at its
/// carrying factor. It is the figure the opening's comparison of fuel setups reads
/// (CK-498).
#[must_use]
pub fn fuel_capacity(rules: &Rules, place: &PlaceState) -> u128 {
    let mut total = 0_u128;
    for building in &place.buildings {
        let Some(definition) = rules.buildings.iter().find(|item| item.id == building.kind) else {
            continue;
        };
        for record in &building.level_records {
            let Some(method) = definition.methods.get(record.method as usize) else {
                continue;
            };
            for (good, annual) in method.annual_output.iter().chain(&method.byproducts) {
                let Some(item) = rules.goods.iter().find(|item| item.id == *good) else {
                    continue;
                };
                let fuel = item.category_supplied("fuel", 1);
                if fuel == 0 {
                    continue;
                }
                let suitability = if method.annual_output.contains_key(good) {
                    u128::from(super::method_suitability_pm(
                        rules,
                        definition,
                        method,
                        good,
                        record.ground.as_deref(),
                    ))
                } else {
                    1000
                };
                let factor = u128::from(record.ore_factor_pm);
                total += u128::from(*annual) * fuel * suitability * factor / 1_000_000;
            }
        }
    }
    total
}

/// Whole days of survival fuel through the saved months, starting with the oldest month.
///
/// Includes the pop's storehouse accounts, interpolates within the month that exhausts
/// the holding, and caps the result at 365. Returns none for invalid data or an empty pop.
#[must_use]
pub fn holding_days(rules: &Rules, place: &PlaceState, pop_index: usize) -> Option<u64> {
    let pop = place.pops.get(pop_index)?;
    if pop.workers.checked_add(pop.dependents)? == 0
        || place.dh_months.len() != 12
        || place.dh_month_days.len() != 12
    {
        return None;
    }
    let mut holding = fuel_holding(rules, &pop.stock, pop.consumption.hearth_milli).ok()?;
    for account in place
        .buildings
        .iter()
        .filter_map(|building| building.storehouse_accounts.as_ref())
    {
        holding =
            holding.checked_add(fuel_holding(rules, account.pops.get(pop_index)?, 0).ok()?)?;
    }
    holding = holding.saturating_sub(u128::from(pop.consumption.comfort_milli));
    let mut elapsed = 0_u64;
    for (&heat, &days) in place.dh_months.iter().zip(&place.dh_month_days) {
        let need = fuel_year_need(rules, pop, u64::from(days), heat).ok()?;
        if holding < need {
            let partial = u64::try_from(holding.checked_mul(u128::from(days))? / need).ok()?;
            return Some(elapsed.saturating_add(partial).min(365));
        }
        holding -= need;
        elapsed = elapsed.saturating_add(u64::from(days));
        if elapsed >= 365 {
            return Some(365);
        }
    }
    Some(elapsed.min(365))
}

pub(super) fn debit_comfort_first(rules: &Rules, pop: &mut PopState, good: usize, units: u64) {
    let heat = u128::from(units).saturating_mul(rules.fuel_supply(good));
    let debit = heat.min(u128::from(pop.consumption.comfort_milli));
    pop.consumption.comfort_milli -= u64::try_from(debit).expect("bounded by comfort balance");
}

/// The fuel that a pop can spare.
///
/// # Errors
/// Returns an error for a state that does not fit the rules.
pub fn fuel_spare(
    rules: &Rules,
    stock: &[u64],
    hearth: u64,
    target: u128,
    prices: &[u64],
) -> Result<Vec<u64>, DataError> {
    let mut holding = fuel_holding(rules, stock, hearth)?;
    let mut spare = vec![0; rules.goods.len()];
    for index in fuel_ranking(rules, prices, true)? {
        let supply = rules.fuel_supply(index);
        let available = holding.saturating_sub(target) / supply;
        let units = u128::from(stock[index]).min(available);
        spare[index] = u64::try_from(units)
            .map_err(|_| missing_data("fuel.spare".to_owned(), "spare exceeds u64"))?;
        holding -= units * supply;
    }
    Ok(spare)
}

/// The fuel that a pop needs on one day.
///
/// # Errors
/// Returns an error for a state that does not fit the rules.
#[cfg(any(test, feature = "test-fixtures"))]
pub fn fuel_daily_need(rules: &Rules, pop: &PopState) -> Result<u128, DataError> {
    fuel_daily_need_at(rules, pop, 0)
}

/// The fuel that a pop needs on a day of so many degree-hours.
///
/// # Errors
/// Returns an error for a state that does not fit the rules.
pub fn fuel_daily_need_at(
    rules: &Rules,
    pop: &PopState,
    degree_hours: u64,
) -> Result<u128, DataError> {
    let people = u128::from(pop.workers) + u128::from(pop.dependents);
    let kind = rules
        .pop_types
        .iter()
        .find(|kind| kind.id == pop.kind)
        .ok_or_else(|| missing_data(format!("pop_types.{}", pop.kind), "definition is missing"))?;
    seasonal_need(
        people,
        u128::from(kind.fuel_need_milli_day),
        u128::from(kind.fuel_heat_micro_per_degree_day),
        u128::from(degree_hours),
    )
}

/// How far the fuel and clothes of a pop keep out the cold at the start.
///
/// # Errors
/// Returns an error for a state that does not fit the rules.
pub fn initial_cold_coverage(
    rules: &Rules,
    pop: &PopState,
    degree_hours: u64,
) -> Result<u16, DataError> {
    let need = fuel_daily_need_at(rules, pop, degree_hours)?;
    let held = fuel_holding(rules, &pop.stock, pop.consumption.hearth_milli)?;
    let burned = held.min(need);
    let need = u64::try_from(need)
        .map_err(|_| missing_data("cold.need".to_owned(), "need exceeds u64"))?;
    let burned = u64::try_from(burned)
        .map_err(|_| missing_data("cold.burn".to_owned(), "burn exceeds u64"))?;
    let people = pop
        .workers
        .checked_add(pop.dependents)
        .ok_or_else(|| missing_data("cold.people".to_owned(), "population overflow"))?;
    crate::cold::coverage_pm(need, burned, people, rules.cold.hearth_capacity_milli_day)
        .ok_or_else(|| missing_data("cold.coverage".to_owned(), "invalid opening coverage"))
}

/// Set opening cold coverage from the fuel held for the first day's survival need.
///
/// # Errors
/// Rejects invalid fuel data or arithmetic overflow without changing the state.
pub fn initialize_cold_coverage(
    rules: &Rules,
    state: &mut EconomyState,
    degree_hours: &BTreeMap<String, u64>,
) -> Result<(), DataError> {
    let coverage = state
        .places
        .iter()
        .map(|place| {
            let hours = *degree_hours.get(&place.id).unwrap_or(&0);
            place
                .pops
                .iter()
                .map(|pop| initial_cold_coverage(rules, pop, hours))
                .collect::<Result<Vec<_>, _>>()
        })
        .collect::<Result<Vec<_>, _>>()?;
    for (place, rows) in state.places.iter_mut().zip(coverage) {
        for (pop, value) in place.pops.iter_mut().zip(rows) {
            pop.cold_state.cover_pm = value;
        }
    }
    Ok(())
}

// Degree-hours are in tenths; heat is in millionths per degree-day.
fn seasonal_need(
    people: u128,
    flat: u128,
    heat: u128,
    degree_hours: u128,
) -> Result<u128, DataError> {
    let overflow = || missing_data("fuel.need".to_owned(), "daily need overflow");
    let cooking = people.checked_mul(flat).ok_or_else(overflow)?;
    let heating = people
        .checked_mul(heat)
        .and_then(|v| v.checked_mul(degree_hours))
        .ok_or_else(overflow)?
        / 240_000;
    cooking.checked_add(heating).ok_or_else(overflow)
}

/// The fuel that a home burns against the cold in `days` days with this many degree-hours.
///
/// # Errors
/// Returns an error for an unknown kind of pop or an overflow.
pub fn fuel_year_need(
    rules: &Rules,
    pop: &PopState,
    days: u64,
    degree_hours: u64,
) -> Result<u128, DataError> {
    let kind = rules
        .pop_types
        .iter()
        .find(|kind| kind.id == pop.kind)
        .ok_or_else(|| missing_data(format!("pop_types.{}", pop.kind), "definition is missing"))?;
    let overflow = || missing_data("fuel.year".to_owned(), "year target overflow");
    let flat = u128::from(kind.fuel_need_milli_day)
        .checked_mul(u128::from(days))
        .ok_or_else(overflow)?;
    let heat = u128::from(kind.fuel_heat_micro_per_degree_day)
        .checked_mul(u128::from(degree_hours))
        .ok_or_else(overflow)?
        / 240_000;
    let people = u128::from(pop.workers) + u128::from(pop.dependents);
    people
        .checked_mul(flat.checked_add(heat).ok_or_else(overflow)?)
        .ok_or_else(overflow)
}

/// The fuel that a home burns in a year against the cold, by the weather of the place's last twelve months.
///
/// # Errors
/// Returns an error when the months are not twelve or the sum overflows.
pub fn fuel_year_target(
    rules: &Rules,
    place: &PlaceState,
    pop: &PopState,
) -> Result<u128, DataError> {
    let overflow = || missing_data(format!("places.{}.fuel", place.id), "year record overflow");
    if place.dh_months.len() != 12 || place.dh_month_days.len() != 12 {
        return Err(missing_data(
            format!("places.{}.fuel", place.id),
            "expected twelve months",
        ));
    }
    let degree_hours = place
        .dh_months
        .iter()
        .try_fold(0_u64, |sum, value| sum.checked_add(*value))
        .ok_or_else(overflow)?;
    let days = place
        .dh_month_days
        .iter()
        .map(|days| u64::from(*days))
        .sum();
    fuel_year_need(rules, pop, days, degree_hours)
}

/// The fuel that a home would burn in a year for comfort, by the weather of the place's last twelve months.
///
/// # Errors
/// Returns an error for an unknown kind of pop or an overflow.
pub fn comfort_target(
    rules: &Rules,
    place: &PlaceState,
    pop: &PopState,
) -> Result<u128, DataError> {
    let kind = rules
        .pop_types
        .iter()
        .find(|kind| kind.id == pop.kind)
        .ok_or_else(|| missing_data(format!("pop_types.{}", pop.kind), "definition is missing"))?;
    let overflow = || {
        missing_data(
            format!("places.{}.fuel.comfort", place.id),
            "comfort target overflow",
        )
    };
    let dh = place
        .dh_months
        .iter()
        .try_fold(0_u128, |sum, v| sum.checked_add(u128::from(*v)))
        .ok_or_else(overflow)?;
    (u128::from(pop.workers) + u128::from(pop.dependents))
        .checked_mul(u128::from(kind.fuel_heat_micro_per_degree_day))
        .and_then(|v| v.checked_mul(dh))
        .and_then(|v| v.checked_mul(u128::from(rules.comfort_heat_pm)))
        .map(|v| v / 240_000_000)
        .ok_or_else(overflow)
}

/// What a home sets aside for comfort of the fuel in `stock` and its hearth, when it had `set_aside` before: what it had, and the
/// heat it holds above its year's need, up to a year's comfort and to the fuel that gives comfort.
///
/// # Errors
/// Returns an error for stock that does not fit the goods or an overflow.
pub fn comfort_set_aside(
    rules: &Rules,
    place: &PlaceState,
    pop: &PopState,
    stock: &[u64],
    hearth: u64,
    set_aside: u128,
) -> Result<u128, DataError> {
    let holding = fuel_holding(rules, stock, hearth)?;
    let survival = fuel_year_target(rules, place, pop)?;
    let comfort = comfort_target(rules, place, pop)?;
    let assigned = set_aside.min(holding).min(comfort);
    let surplus = holding.saturating_sub(assigned).saturating_sub(survival);
    let fire = comfort_holding(rules, stock, hearth)?;
    Ok((assigned + surplus.min(comfort - assigned)).min(fire))
}

#[cfg(test)]
pub(super) fn assign_comfort(rules: &Rules, place: &mut PlaceState) -> Result<(), DataError> {
    assign_comfort_with_locks(rules, place, &crate::contracts::PlaceEstateLocks::default())
}

/// Set aside what each home keeps of its fuel for comfort, leaving out what an estate holds locked.
///
/// # Errors
/// Returns an error for a lock that does not fit the stock, or an overflow.
pub fn assign_comfort_with_locks(
    rules: &Rules,
    place: &mut PlaceState,
    locks: &crate::contracts::PlaceEstateLocks,
) -> Result<(), DataError> {
    for index in 0..place.pops.len() {
        let pop = &place.pops[index];
        let available = if locks.is_empty() {
            None
        } else {
            Some(
                pop.stock
                    .iter()
                    .enumerate()
                    .map(|(good, &amount)| {
                        locks
                            .personal_available(index, good, amount)
                            .ok_or_else(|| {
                                missing_data("fuel.estate".into(), "invalid personal lock")
                            })
                    })
                    .collect::<Result<Vec<_>, _>>()?,
            )
        };
        let new = comfort_set_aside(
            rules,
            place,
            pop,
            available.as_deref().unwrap_or(&pop.stock),
            pop.consumption.hearth_milli,
            u128::from(pop.consumption.comfort_milli),
        )?;
        place.pops[index].consumption.comfort_milli = u64::try_from(new).map_err(|_| {
            missing_data(
                format!("places.{}.fuel.comfort", place.id),
                "set-aside exceeds u64",
            )
        })?;
    }
    Ok(())
}

/// Draws the fuel of one day and burns it.
///
/// # Errors
/// Returns an error for stock that does not fit the rules.
#[cfg(any(test, feature = "test-fixtures"))]
pub fn draw_and_burn(
    rules: &Rules,
    place: &mut PlaceState,
    pop_index: usize,
    prices: &[u64],
    ledger: &mut DailyConsumptionLedger,
) -> Result<(), DataError> {
    let (owners, mut allowances) = super::daily_ownership(place, rules.goods.len())?;
    draw_and_burn_with_owners(
        rules,
        place,
        pop_index,
        prices,
        ledger,
        &owners,
        &mut allowances,
        0,
    )
}

/// Draws and burns the fuel of a home for a day, without locked goods.
///
/// # Errors
/// Returns an error for an inconsistent place.
#[expect(
    clippy::too_many_arguments,
    reason = "The daily draw shares ownership, allowances, prices, ledger and weather."
)]
#[cfg(any(test, feature = "test-fixtures"))]
pub fn draw_and_burn_with_owners(
    rules: &Rules,
    place: &mut PlaceState,
    pop_index: usize,
    prices: &[u64],
    ledger: &mut DailyConsumptionLedger,
    owners: &[Vec<u64>],
    allowances: &mut [Vec<u64>],
    degree_hours: u64,
) -> Result<(), DataError> {
    draw_and_burn_with_locks(
        rules,
        place,
        pop_index,
        prices,
        ledger,
        owners,
        allowances,
        degree_hours,
        &mut crate::contracts::PlaceEstateLocks::default(),
        &mut crate::OwnerTurn::outside(),
    )
}

/// The order in which an owner takes fuel home from its buildings.
#[derive(Clone, Copy, PartialEq, Eq)]
enum FuelPass {
    /// Stock not set aside for work, up to the year's target.
    Spare,
    /// Stock set aside for work, up to the year's target, but not a workshop's month of materials.
    SetAside,
    /// A workshop's month of materials, or a church's month of light, only until the home has its near need (CK-658, CK-801).
    WorkshopMonth,
    /// Stock earmarked for repairs, up to the year's target.
    Repairs,
    /// Stock not set aside for work, for comfort.
    Comfort,
}

impl FuelPass {
    const ORDER: [Self; 5] = [
        Self::Spare,
        Self::SetAside,
        Self::WorkshopMonth,
        Self::Repairs,
        Self::Comfort,
    ];
}

/// The month of materials in each craft workshop the pop has a share in, by building.
///
/// It is part of what the yearly plan sets aside, so the passes over spare stock never reach it.
fn workshop_months(
    rules: &Rules,
    place: &PlaceState,
    pop_index: usize,
    prices: &[u64],
    owners: &[Vec<u64>],
    locks: &crate::contracts::PlaceEstateLocks,
) -> Result<BTreeMap<usize, Vec<u64>>, DataError> {
    let mut months = BTreeMap::new();
    for (index, building) in place.buildings.iter().enumerate() {
        if !super::is_craft_workshop(&building.kind)
            || owners
                .get(index)
                .is_none_or(|shares| shares[pop_index] == 0)
        {
            continue;
        }
        let stock = building
            .stock
            .iter()
            .enumerate()
            .map(|(good, &held)| {
                let good = crate::contracts::Resource::Good(u32::try_from(good).ok()?);
                locks.building_available(index, good, held)
            })
            .collect::<Option<Vec<_>>>()
            .ok_or_else(|| missing_data("fuel.estate".into(), "invalid building lock"))?;
        let month = crate::supply::reserve::workshop_month(
            rules,
            building,
            place.supply_year,
            prices,
            &stock,
        )?;
        months.insert(index, month.kept);
    }
    Ok(months)
}

/// Adds to what the buildings protect the month of light that each church keeps for its services, and gives those rows (CK-801).
fn keep_light_for_services(
    rules: &Rules,
    place: &PlaceState,
    prices: &[u64],
    locks: &crate::contracts::PlaceEstateLocks,
    protected: &mut [Vec<u64>],
) -> Result<BTreeMap<usize, Vec<u64>>, DataError> {
    let light = crate::church_light::kept_from_homes(rules, place, prices, locks, protected)?;
    for (&building, row) in &light {
        for (protected, units) in protected[building].iter_mut().zip(row) {
            *protected += units;
        }
    }
    Ok(light)
}

#[expect(
    clippy::too_many_arguments,
    clippy::too_many_lines,
    reason = "The daily draw shares ownership, allowances, locks, prices, ledger and weather."
)]
pub(super) fn draw_and_burn_with_locks(
    rules: &Rules,
    place: &mut PlaceState,
    pop_index: usize,
    prices: &[u64],
    ledger: &mut DailyConsumptionLedger,
    owners: &[Vec<u64>],
    allowances: &mut [Vec<u64>],
    degree_hours: u64,
    locks: &mut crate::contracts::PlaceEstateLocks,
    turn: &mut crate::OwnerTurn<'_>,
) -> Result<(), DataError> {
    let need = fuel_daily_need_at(rules, &place.pops[pop_index], degree_hours)?;
    let survival_target = fuel_year_target(rules, place, &place.pops[pop_index])?;
    let target = survival_target
        .checked_add(comfort_target(rules, place, &place.pops[pop_index])?)
        .ok_or_else(|| missing_data("fuel.draw".to_owned(), "target overflow"))?;
    let ranking = burning_ranking(rules, prices)?;
    let stock = &place.pops[pop_index].stock;
    let available = if locks.is_empty() {
        None
    } else {
        Some(
            stock
                .iter()
                .enumerate()
                .map(|(good, &amount)| {
                    locks
                        .personal_available(pop_index, good, amount)
                        .ok_or_else(|| missing_data("fuel.estate".into(), "invalid personal lock"))
                })
                .collect::<Result<Vec<_>, _>>()?,
        )
    };
    let mut holding = fuel_holding(
        rules,
        available.as_deref().unwrap_or(stock),
        place.pops[pop_index].consumption.hearth_milli,
    )?;
    let mut protected = if holding < target
        || holding.saturating_sub(u128::from(place.pops[pop_index].consumption.comfort_milli))
            < survival_target
    {
        protected_from_homes(rules, place, locks, prices)?
    } else {
        Vec::new()
    };
    let near = super::mul_div_floor(survival_target, u128::from(rules.fuel_near_pm), 1000)
        .ok_or_else(|| missing_data("fuel.draw".to_owned(), "near need overflow"))?;
    let light = if protected.is_empty() {
        BTreeMap::new()
    } else {
        keep_light_for_services(rules, place, prices, locks, &mut protected)?
    };
    let mut months = BTreeMap::new();
    let mut assigned_drawn = false;
    for pass in FuelPass::ORDER {
        if pass == FuelPass::SetAside
            && holding.saturating_sub(u128::from(place.pops[pop_index].consumption.comfort_milli))
                < survival_target
        {
            months = workshop_months(rules, place, pop_index, prices, owners, locks)?;
            months.extend(light.clone());
        }
        for building_index in super::needs_draw_order(&place.buildings) {
            let Some(owner_shares) = owners.get(building_index) else {
                continue;
            };
            if owner_shares[pop_index] == 0 {
                continue;
            }
            for &index in &ranking {
                let survival_holding = holding
                    .saturating_sub(u128::from(place.pops[pop_index].consumption.comfort_milli));
                let shortfall = match pass {
                    FuelPass::Spare | FuelPass::SetAside | FuelPass::Repairs => {
                        survival_target.saturating_sub(survival_holding)
                    }
                    FuelPass::WorkshopMonth => near.saturating_sub(survival_holding),
                    FuelPass::Comfort => target.saturating_sub(holding),
                };
                if shortfall == 0 {
                    break;
                }
                if pass == FuelPass::Comfort && comfort_heat(&rules.goods[index], 1) == 0 {
                    continue;
                }
                let supply = rules.goods[index].category_supplied("fuel", 1);
                let is_storehouse = place.buildings[building_index]
                    .storehouse_accounts
                    .is_some();
                let held = if is_storehouse {
                    place.buildings[building_index]
                        .storehouse_accounts
                        .as_ref()
                        .expect("storehouse")
                        .communal[index]
                } else {
                    place.buildings[building_index].stock[index]
                };
                let unlocked = locks
                    .building_available(
                        building_index,
                        crate::contracts::Resource::Good(
                            u32::try_from(index)
                                .map_err(|_| missing_data("fuel.estate".into(), "good overflow"))?,
                        ),
                        held,
                    )
                    .ok_or_else(|| missing_data("fuel.estate".into(), "invalid building lock"))?;
                let eligible = if is_storehouse {
                    unlocked.min(allowances[pop_index][index])
                } else {
                    unlocked
                };
                let free = unlocked
                    .saturating_sub(protected[building_index][index])
                    .min(eligible);
                let good = u32::try_from(index)
                    .map_err(|_| missing_data("fuel.estate".into(), "good overflow"))?;
                let month = months
                    .get(&building_index)
                    .map_or(0, |kept: &Vec<u64>| kept[index]);
                let available = match pass {
                    FuelPass::SetAside => eligible.saturating_sub(free).saturating_sub(month),
                    FuelPass::WorkshopMonth => eligible.saturating_sub(free).min(month),
                    FuelPass::Repairs => {
                        let earmarked =
                            locks
                                .repair_fuel_units(building_index, good)
                                .ok_or_else(|| {
                                    missing_data("fuel.estate".into(), "invalid repair reserve")
                                })?;
                        if is_storehouse {
                            earmarked.min(allowances[pop_index][index])
                        } else {
                            earmarked
                        }
                    }
                    FuelPass::Spare | FuelPass::Comfort => free,
                };
                let pool = match pass {
                    FuelPass::Spare | FuelPass::Comfort => crate::TurnPool::Free(index),
                    FuelPass::SetAside => crate::TurnPool::SetAside(index),
                    FuelPass::WorkshopMonth => crate::TurnPool::WorkshopMonth(index),
                    FuelPass::Repairs => crate::TurnPool::Repairs(index),
                };
                let available = if is_storehouse {
                    available
                } else {
                    turn.most(owner_shares, building_index, pool, available)
                };
                let wanted = shortfall.div_ceil(supply).min(u128::from(available));
                let offered = u64::try_from(wanted)
                    .map_err(|_| missing_data("fuel.draw".to_owned(), "draw exceeds u64"))?;
                let before = place.pops[pop_index].stock[index];
                let rejected = receive_pop(rules, &mut place.pops[pop_index], index, offered)?;
                let moved = offered - rejected;
                turn.took(building_index, pool, moved);
                let building = &mut place.buildings[building_index];
                let ages = if is_storehouse {
                    &mut building.recipe_state.communal_spoilage
                } else {
                    &mut building.recipe_state.stock_spoilage
                };
                ages.transfer(
                    &mut place.pops[pop_index].consumption.stock_spoilage,
                    good,
                    held,
                    moved,
                    before,
                    1,
                )
                .ok_or_else(|| missing_data("fuel.spoilage".into(), "invalid owner draw age"))?;
                if pass == FuelPass::Repairs && moved > 0 {
                    locks
                        .displace_repair_fuel(
                            &mut place.buildings[building_index],
                            building_index,
                            good,
                            moved,
                        )
                        .ok_or_else(|| {
                            missing_data("fuel.estate".into(), "invalid repair displacement")
                        })?;
                }
                let locked = locks
                    .building_good_split(building_index, good)
                    .ok_or_else(|| missing_data("fuel.estate".into(), "invalid building lock"))?;
                crate::daily_production::debit_building(
                    &mut place.buildings[building_index],
                    index,
                    moved,
                    locked,
                    crate::daily_production::DrawSource::Ordinary,
                )
                .ok_or_else(|| missing_data("fuel.draw".into(), "invalid building stock"))?;
                crate::workshop_earnings::taken_home(
                    rules,
                    &mut place.buildings[building_index],
                    index,
                    moved,
                    prices[index],
                )?;
                if is_storehouse {
                    allowances[pop_index][index] -= moved;
                }
                if matches!(pass, FuelPass::SetAside | FuelPass::WorkshopMonth) {
                    protected[building_index][index] -= moved;
                    assigned_drawn |= moved > 0;
                }
                holding += u128::from(moved) * supply;
            }
        }
        if pass == FuelPass::WorkshopMonth && assigned_drawn {
            protected = protected_from_homes(rules, place, locks, prices)?;
            keep_light_for_services(rules, place, prices, locks, &mut protected)?;
        }
    }
    assign_comfort_with_locks(rules, place, locks)?;
    let mut balance = u128::from(place.pops[pop_index].consumption.hearth_milli);
    open_for_fire(
        rules,
        place,
        pop_index,
        &ranking,
        (need, &mut balance),
        ledger,
        locks,
    )?;
    // With nothing else left to burn today, a home burns the wood of its vehicles, one after the other (CK-882).
    while balance < need {
        let fire = crate::trade_data::Need::Fire;
        let found =
            crate::trade_data::to_take_apart(rules, place, pop_index, fire, need - balance)?;
        let Some(vehicle) = found else {
            break;
        };
        let now = place.now.hours();
        let (parts, team) = crate::trade_data::take_apart(rules, place, vehicle, fire, now)?;
        ledger.count_taken_apart(&parts)?;
        crate::trade_data::let_go(rules, place, pop_index, team, now)?;
        open_for_fire(
            rules,
            place,
            pop_index,
            &ranking,
            (need, &mut balance),
            ledger,
            locks,
        )?;
    }
    let pop = &mut place.pops[pop_index];
    let burned = balance.min(need);
    pop.consumption.hearth_milli = u64::try_from(balance - burned)
        .map_err(|_| missing_data("fuel.hearth".to_owned(), "balance exceeds u64"))?;
    let need = u64::try_from(need)
        .map_err(|_| missing_data("fuel.need".to_owned(), "need exceeds u64"))?;
    let burned = u64::try_from(burned)
        .map_err(|_| missing_data("fuel.burn".to_owned(), "burned exceeds u64"))?;
    let people = pop
        .workers
        .checked_add(pop.dependents)
        .ok_or_else(|| missing_data("cold.people".to_owned(), "population overflow"))?;
    pop.cold_state.cover_pm =
        crate::cold::coverage_pm(need, burned, people, rules.cold.hearth_capacity_milli_day)
            .ok_or_else(|| missing_data("cold.coverage".to_owned(), "invalid noon coverage"))?;
    pop.consumption.fuel_need_month = pop
        .consumption
        .fuel_need_month
        .checked_add(need)
        .ok_or_else(|| missing_data("fuel.need_month".to_owned(), "total overflow"))?;
    pop.consumption.fuel_burned_month = pop
        .consumption
        .fuel_burned_month
        .checked_add(burned)
        .ok_or_else(|| missing_data("fuel.burned_month".to_owned(), "total overflow"))?;
    burn_comfort(rules, pop, &ranking, ledger, degree_hours)
}

/// Opens fuel of a pop's own store, in the order of `ranking`, until `balance` covers today's `need` or none is left.
fn open_for_fire(
    rules: &Rules,
    place: &mut PlaceState,
    pop_index: usize,
    ranking: &[usize],
    (need, balance): (u128, &mut u128),
    ledger: &mut DailyConsumptionLedger,
    locks: &crate::contracts::PlaceEstateLocks,
) -> Result<(), DataError> {
    let pop = &mut place.pops[pop_index];
    for &index in ranking {
        if *balance >= need {
            break;
        }
        let supply = rules.goods[index].category_supplied("fuel", 1);
        let available = locks
            .personal_available(pop_index, index, pop.stock[index])
            .ok_or_else(|| missing_data("fuel.estate".into(), "invalid personal lock"))?;
        let opened = (need - *balance)
            .div_ceil(supply)
            .min(u128::from(available));
        let opened = u64::try_from(opened)
            .map_err(|_| missing_data("fuel.burn".to_owned(), "opened exceeds u64"))?;
        let mut consumed_age = crate::spoilage::Ages::default();
        let key = u32::try_from(index)
            .map_err(|_| missing_data("fuel.spoilage".into(), "good index overflow"))?;
        pop.consumption
            .stock_spoilage
            .transfer(&mut consumed_age, key, pop.stock[index], opened, 0, 1)
            .ok_or_else(|| missing_data("fuel.spoilage".into(), "invalid opened fuel age"))?;
        pop.stock[index] -= opened;
        ledger.opened[index] = ledger.opened[index]
            .checked_add(opened)
            .ok_or_else(|| missing_data("fuel.burn".to_owned(), "ledger overflow"))?;
        ledger.record_culture_opening(&pop.culture, index, opened)?;
        *balance = balance
            .checked_add(u128::from(opened) * supply)
            .ok_or_else(|| missing_data("fuel.burn".to_owned(), "balance overflow"))?;
    }
    Ok(())
}

/// What each building protects of its stock from the homes, with what estates hold in it left out.
fn protected_from_homes(
    rules: &Rules,
    place: &PlaceState,
    locks: &crate::contracts::PlaceEstateLocks,
    prices: &[u64],
) -> Result<Vec<Vec<u64>>, DataError> {
    let buildings = crate::unlocked_buildings(rules, place, locks)
        .ok_or_else(|| missing_data("fuel.estate".into(), "invalid supply view"))?;
    crate::unlocked_supply_protection(rules, place, &buildings, prices)
}

fn burn_comfort(
    rules: &Rules,
    pop: &mut PopState,
    ranking: &[usize],
    ledger: &mut DailyConsumptionLedger,
    degree_hours: u64,
) -> Result<(), DataError> {
    let holding = comfort_holding(rules, &pop.stock, pop.consumption.hearth_milli)?;
    pop.consumption.comfort_milli =
        u64::try_from(u128::from(pop.consumption.comfort_milli).min(holding))
            .map_err(|_| missing_data("fuel.comfort".to_owned(), "set-aside overflow"))?;
    let kind = rules
        .pop_types
        .iter()
        .find(|kind| kind.id == pop.kind)
        .ok_or_else(|| missing_data(format!("pop_types.{}", pop.kind), "definition is missing"))?;
    let people = u128::from(pop.workers) + u128::from(pop.dependents);
    let overflow = || missing_data("fuel.comfort".to_owned(), "comfort arithmetic overflow");
    let allowance = people
        .checked_mul(u128::from(kind.fuel_heat_micro_per_degree_day))
        .and_then(|v| v.checked_mul(u128::from(degree_hours)))
        .and_then(|v| v.checked_mul(u128::from(rules.comfort_heat_pm)))
        .ok_or_else(overflow)?
        / 240_000_000;
    let comfort_burn = allowance.min(u128::from(pop.consumption.comfort_milli));
    let mut balance = u128::from(pop.consumption.hearth_milli);
    for &index in ranking {
        if balance >= comfort_burn {
            break;
        }
        let supply = comfort_heat(&rules.goods[index], 1);
        if supply == 0 {
            continue;
        }
        let opened = (comfort_burn - balance)
            .div_ceil(supply)
            .min(u128::from(pop.stock[index]));
        let opened = u64::try_from(opened).map_err(|_| overflow())?;
        let mut consumed_age = crate::spoilage::Ages::default();
        let key = u32::try_from(index)
            .map_err(|_| missing_data("fuel.spoilage".into(), "good index overflow"))?;
        pop.consumption
            .stock_spoilage
            .transfer(&mut consumed_age, key, pop.stock[index], opened, 0, 1)
            .ok_or_else(|| missing_data("fuel.spoilage".into(), "invalid opened fuel age"))?;
        pop.stock[index] -= opened;
        ledger.opened[index] = ledger.opened[index]
            .checked_add(opened)
            .ok_or_else(overflow)?;
        ledger.record_culture_opening(&pop.culture, index, opened)?;
        balance = balance
            .checked_add(u128::from(opened) * supply)
            .ok_or_else(overflow)?;
    }
    pop.consumption.hearth_milli = u64::try_from(balance - comfort_burn).map_err(|_| overflow())?;
    pop.consumption.comfort_milli -= u64::try_from(comfort_burn).map_err(|_| overflow())?;
    if allowance != 0 {
        let niceties = 100_u128
            .checked_mul(people)
            .and_then(|v| v.checked_mul(u128::from(kind.fuel_comfort_niceties_pm)))
            .and_then(|v| v.checked_mul(comfort_burn))
            .ok_or_else(overflow)?
            / allowance.checked_mul(1000).ok_or_else(overflow)?;
        let niceties = u64::try_from(niceties).map_err(|_| overflow())?;
        pop.consumption.niceties_centi = pop
            .consumption
            .niceties_centi
            .checked_add(niceties)
            .ok_or_else(overflow)?;
    }
    Ok(())
}

#[cfg(test)]
mod fuel_tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn seasonal_need_counts_flat_and_degree_hours_with_exact_rounding() {
        assert_eq!(seasonal_need(3, 20, 9_400, 0).unwrap(), 60);
        assert_eq!(seasonal_need(3, 20, 9_400, 240).unwrap(), 88);
        assert_eq!(seasonal_need(0, 20, 9_400, 240).unwrap(), 0);
        assert!(seasonal_need(u128::MAX, 20, 9_400, 240).is_err());
    }

    #[test]
    fn class_ranking_uses_effective_supply_and_method_quality() {
        let rules = Rules::load(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/game/economy.toml"),
        )
        .unwrap();
        let index = |id: &str| rules.goods.iter().position(|good| good.id == id).unwrap();
        let cow = index("cow_milk");
        let sheep = index("sheep_milk");
        let prices: Vec<_> = rules.goods.iter().map(|good| good.base_price).collect();
        assert_eq!(
            class_ranking(&rules, &prices, "milk", &BTreeMap::new(), false).unwrap(),
            [cow, sheep]
        );
        let quality = BTreeMap::from([("sheep_milk".to_owned(), 1700)]);
        assert_eq!(
            class_ranking(&rules, &prices, "milk", &quality, false).unwrap(),
            [sheep, cow]
        );
        assert!(class_ranking(&rules, &prices[..1], "milk", &quality, false).is_err());
    }

    #[test]
    fn fuel_order_and_spare_use_price_per_fuel_unit_and_skip_unspareable_loads() {
        let mut rules = Rules::load(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/game/economy.toml"),
        )
        .unwrap();
        crate::fixtures::without_brushwood_fuel(&mut rules);
        let hardwood = rules
            .goods
            .iter()
            .position(|good| good.id == "hardwood")
            .unwrap();
        let peat = rules
            .goods
            .iter()
            .position(|good| good.id == "peat")
            .unwrap();
        let mut prices: Vec<_> = rules
            .goods
            .iter()
            .map(|good| good.base_price * 1000)
            .collect();
        assert_eq!(fuel_ranking(&rules, &prices, false).unwrap()[0], peat);
        prices[peat] = 8000;
        assert_eq!(fuel_ranking(&rules, &prices, false).unwrap()[0], hardwood);
        let mut stock = vec![0; rules.goods.len()];
        stock[hardwood] = 5;
        assert_eq!(fuel_holding(&rules, &stock, 0).unwrap(), 5000);
        assert_eq!(
            fuel_spare(&rules, &stock, 0, 4800, &prices).unwrap()[hardwood],
            0
        );
        stock[hardwood] = 6;
        assert_eq!(
            fuel_spare(&rules, &stock, 0, 4800, &prices).unwrap()[hardwood],
            1
        );
        stock[hardwood] = 5;
        stock[peat] = 1;
        prices[peat] = 6000;
        let spare = fuel_spare(&rules, &stock, 0, 4800, &prices).unwrap();
        assert_eq!((spare[hardwood], spare[peat]), (0, 1));
    }
}
