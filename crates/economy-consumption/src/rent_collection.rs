//! Rent collection.

use crate::{
    food_lots::FoodLots,
    food_plan::{GrainPlace, Kept},
    home_goods::HomeParts,
};

use super::{
    BTreeMap, DataError, HousingFill, PlaceProductionLedger, PlaceState, Rules, food_credit,
    food_target_units, fuel, missing_data, mul_div_floor, record_stock_change,
    settle_overflow_credited, spoilage, total_stored_goods, value_at_price,
};

/// The population type whose buildings charge rent on their living space (rent-r1 rule 1).
const RENT_OWNER_KIND: &str = "noble";

/// Rent is one twentieth of a person's monthly necessities (rent-r1 rule 3).
const RENT_BASKET_DIVISOR: u128 = 20;

/// The value, in thousandths of a value unit at the place's local prices, of one person's
/// necessities for `days` days: the units the food target gives one person of `kind`, each
/// valued at its local price.
///
/// # Errors
/// Returns an error for a state that does not fit the rules.
pub fn rent_basket_milli(
    rules: &Rules,
    place: &PlaceState,
    kind: &str,
    days: u64,
) -> Result<u128, DataError> {
    let mut total = 0_u128;
    for (good_index, price) in place.prices_milli.iter().copied().enumerate() {
        let units = food_target_units(rules, kind, 1, good_index, days)?;
        total = value_at_price(units, price)
            .ok()
            .and_then(|value| total.checked_add(value))
            .ok_or_else(|| missing_data("rent.basket".to_owned(), "basket value overflow"))?;
    }
    Ok(total)
}

/// The whole units of each good a tenant pays towards `due_milli`, taken from `stock`.
///
/// A store worth no more than the rent is paid whole. Otherwise each good gives its proportional
/// share rounded down; then, while what is still owed is at least the price of some good with
/// stock left, units of the cheapest such good (ties in rules order) are taken, as many as fit.
/// What is still owed after that is less than the cheapest remaining unit: forgiven residue.
pub(super) fn rent_payment_units(
    prices_milli: &[u64],
    stock: &[u64],
    store_milli: u128,
    due_milli: u128,
) -> Result<Vec<u64>, DataError> {
    let refuse =
        |entry: &str, problem: &'static str| missing_data(format!("rent.{entry}"), problem);
    if store_milli <= due_milli {
        return Ok(stock.to_vec());
    }
    // Each share is below the whole stock, because the due is below the store's value.
    let mut taken = stock
        .iter()
        .map(|units| {
            mul_div_floor(due_milli, u128::from(*units), store_milli)
                .and_then(|share| u64::try_from(share).ok())
                .ok_or_else(|| refuse("share", "proportional share overflow"))
        })
        .collect::<Result<Vec<_>, _>>()?;
    let mut taken_value = 0_u128;
    for (units, price) in taken.iter().zip(prices_milli) {
        taken_value = value_at_price(u128::from(*units), *price)
            .ok()
            .and_then(|value| taken_value.checked_add(value))
            .ok_or_else(|| refuse("share", "paid value overflow"))?;
    }
    let mut owed = due_milli - taken_value;
    while let Some((good_index, price)) = prices_milli
        .iter()
        .copied()
        .enumerate()
        .filter(|(index, price)| {
            *price > 0 && taken[*index] < stock[*index] && u128::from(*price) <= owed
        })
        .min_by_key(|(index, price)| (*price, *index))
    {
        let units = (stock[good_index] - taken[good_index])
            .min(u64::try_from(owed / u128::from(price)).unwrap_or(u64::MAX));
        taken[good_index] += units;
        owed -= u128::from(units) * u128::from(price);
    }
    Ok(taken)
}

/// One tenant pop's rent, fixed from the snapshot taken before any rent moves.
struct RentDebit {
    pop_index: usize,
    units: Vec<u64>,
    ages: Vec<u128>,
}

/// A place without what the estates hold, and the homes' lots in its buildings. None where no grain must be milled (CK-894).
fn grain_view(
    rules: &Rules,
    place: &PlaceState,
    locks: &crate::contracts::PlaceEstateLocks,
) -> Result<Option<(PlaceState, FoodLots)>, DataError> {
    if !crate::food_plan::milling_active(rules) {
        return Ok(None);
    }
    let view = locks
        .supply_view(place, rules)
        .ok_or_else(|| missing_data("rent.estate".into(), "invalid estate locks"))?;
    let lots = crate::food_lots::divide_lots(rules, &view, &view.prices_milli)?;
    Ok(Some((view, lots)))
}

/// The grain that a home keeps once it has paid these units by good. What it pays of the grain itself was free.
fn kept_beside(
    rules: &Rules,
    view: &PlaceState,
    pop_index: usize,
    lots: &FoodLots,
    paid: Option<&[u64]>,
) -> Result<Kept, DataError> {
    // Rent is paid out of the home's own store.
    let ready = paid.map(|paid| {
        let rows = paid.iter().zip(&rules.goods);
        rows.map(|(&units, good)| HomeParts {
            store: if good.is_unmilled() { 0 } else { units },
            accounts: Vec::new(),
        })
        .collect::<Vec<_>>()
    });
    crate::food_plan::kept_after(rules, view, pop_index, lots, ready.as_deref())
}

/// One tenant's snapshot: the rent due for `people` of its pop at the month's basket, the units it
/// will pay from its store as it stands, its shortfall flag and its counters. The units are debited
/// later, after every tenant of the building has been read.
fn rent_snapshot(
    place: &mut PlaceState,
    pop_index: usize,
    people: u64,
    basket: u128,
    kept: impl Fn(Option<&[u64]>) -> Result<Kept, DataError>,
) -> Result<RentDebit, DataError> {
    let due_milli = u128::from(people)
        .checked_mul(basket)
        .ok_or_else(|| missing_data("rent.due".to_owned(), "rent overflow"))?
        / (RENT_BASKET_DIVISOR * 1000)
        * 1000;
    let mut stock = place.pops[pop_index].stock.clone();
    let mut kept_now = kept(None)?;
    let (store_milli, units) = loop {
        for (good, left) in stock.iter_mut().enumerate() {
            let held = place.pops[pop_index].stock[good];
            *left = (*left).min(held.saturating_sub(kept_now.at(GrainPlace::Store, good)));
        }
        let store_milli =
            stock
                .iter()
                .zip(&place.prices_milli)
                .try_fold(0_u128, |total, (units, price)| {
                    value_at_price(u128::from(*units), *price)
                        .ok()
                        .and_then(|value| total.checked_add(value))
                });
        let store_milli = store_milli
            .ok_or_else(|| missing_data("rent.store".to_owned(), "store value overflow"))?;
        let units = rent_payment_units(&place.prices_milli, &stock, store_milli, due_milli)?;
        // The food that goes for the rent feeds nobody here, and the home may have to keep more grain for it. What the store gives of
        // grain only falls, so this comes to an end.
        kept_now = kept(Some(&units))?;
        let fits = units.iter().enumerate().all(|(good, &units)| {
            let held = place.pops[pop_index].stock[good];
            units <= held.saturating_sub(kept_now.at(GrainPlace::Store, good))
        });
        if fits {
            break (store_milli, units);
        }
    };
    let mut paid_milli = 0_u128;
    for (units, price) in units.iter().zip(&place.prices_milli) {
        paid_milli = value_at_price(u128::from(*units), *price)
            .ok()
            .and_then(|value| paid_milli.checked_add(value))
            .ok_or_else(|| missing_data("rent.paid".to_owned(), "paid value overflow"))?;
    }
    // The counters are exact or the pass refuses: a value past `u64` is an error, never a cap.
    let counter = |value: u128| {
        u64::try_from(value)
            .map_err(|_| missing_data("counters.rent".to_owned(), "rent counter exceeds u64"))
    };
    let paid_counter = counter(paid_milli)?;
    let short_counter = counter(due_milli - paid_milli)?;
    let pop = &mut place.pops[pop_index];
    pop.short_on_rent |= store_milli < due_milli;
    pop.counters.current.rent_paid_milli = pop
        .counters
        .current
        .rent_paid_milli
        .checked_add(paid_counter)
        .ok_or_else(|| missing_data("counters.rent".to_owned(), "rent counter overflow"))?;
    pop.counters.current.rent_short_milli = pop
        .counters
        .current
        .rent_short_milli
        .checked_add(short_counter)
        .ok_or_else(|| missing_data("counters.rent".to_owned(), "rent counter overflow"))?;
    Ok(RentDebit {
        pop_index,
        units,
        ages: Vec::new(),
    })
}

/// The monthly rent pass for one place, run right after the monthly housing fill.
///
/// Each noble-owned building in building order takes, from every pop housed in it that is not of its
/// owner kind, one twentieth of that many people's monthly necessities at local prices, in whole
/// goods units (rent-r1). The order within a building is fixed: every tenant's store, value and
/// due are read first; then every payment is debited, in pop order; only then are the debited
/// goods delivered, pop by pop, through the overhead path into the building's store, so alms the
/// pass produces cannot fund a tenant's rent in the same pass. What a tenant cannot pay is
/// forgiven; a pop whose store was worth less than its rent is flagged short for the next fill.
///
/// # Errors
/// Refuses malformed saved state or checked arithmetic overflow; `place` is then partly updated and
/// the caller discards it with the rest of the monthly state.
#[cfg(any(test, feature = "test-fixtures"))]
pub fn collect_monthly_rent(
    rules: &Rules,
    place: &mut PlaceState,
    fill: &HousingFill,
    days: u64,
    ledger: &mut PlaceProductionLedger,
) -> Result<(), DataError> {
    let locks = crate::contracts::PlaceEstateLocks::default();
    collect_monthly_rent_traced(rules, place, fill, days, &locks, ledger).map(|_| ())
}

/// Collect the month's rent, and note the goods that change hands.
///
/// # Errors
/// Returns an error for a state that does not fit the rules.
pub fn collect_monthly_rent_traced(
    rules: &Rules,
    place: &mut PlaceState,
    fill: &HousingFill,
    days: u64,
    locks: &crate::contracts::PlaceEstateLocks,
    ledger: &mut PlaceProductionLedger,
) -> Result<Vec<u64>, DataError> {
    for pop in &mut place.pops {
        pop.short_on_rent = false;
    }
    let stock_before = total_stored_goods(rules, place)?;
    let mut paid = vec![0_u64; rules.goods.len()];
    let mut basket_by_kind = BTreeMap::<String, u128>::new();
    for building_index in 0..place.buildings.len() {
        let definition = rules
            .buildings
            .iter()
            .find(|item| item.id == place.buildings[building_index].kind)
            .ok_or_else(|| {
                missing_data(
                    format!("buildings.{}", place.buildings[building_index].kind),
                    "definition is missing",
                )
            })?;
        if definition.id != "demesne" {
            continue;
        }
        // 1. Snapshot: each tenant's people, due, store and the units it will pay.
        let mut debits = Vec::new();
        for pop_index in 0..place.pops.len() {
            let people = fill.housed[pop_index][building_index];
            if people == 0 || place.pops[pop_index].kind == RENT_OWNER_KIND {
                continue;
            }
            let kind = place.pops[pop_index].kind.clone();
            let basket = if let Some(value) = basket_by_kind.get(&kind) {
                *value
            } else {
                let value = rent_basket_milli(rules, place, &kind, days)?;
                basket_by_kind.insert(kind, value);
                value
            };
            let food = grain_view(rules, place, locks)?;
            let kept = |paid: Option<&[u64]>| match &food {
                Some((view, lots)) => kept_beside(rules, view, pop_index, lots, paid),
                None => Ok(Kept::default()),
            };
            debits.push(rent_snapshot(place, pop_index, people, basket, kept)?);
        }
        // 2. Debit every tenant, in pop order.
        for debit in &mut debits {
            let pop = &mut place.pops[debit.pop_index];
            // The opening stock total checked every store against the rules' goods, and the units match the store.
            for (good, units) in debit.units.iter().copied().enumerate() {
                let key = u32::try_from(good)
                    .map_err(|_| missing_data("rent.spoilage".into(), "good index overflow"))?;
                let mut age = spoilage::Ages::default();
                pop.consumption
                    .stock_spoilage
                    .transfer(&mut age, key, pop.stock[good], units, 0, 1)
                    .ok_or_else(|| missing_data("rent.spoilage".into(), "invalid rent age"))?;
                debit.ages.push(age.get(key));
                // Fuel paid away leaves the comfort set-aside first, or it would outlast its holding.
                fuel::debit_comfort_first(rules, pop, good, units);
                pop.stock[good] -= units;
                paid[good] = paid[good]
                    .checked_add(units)
                    .ok_or_else(|| missing_data("ledger.rent".into(), "rent total overflow"))?;
            }
        }
        let alms = crate::food_plan::alms::alms_day_of(rules, place)?;
        // 3. Receipt: deliver the debited goods through the overhead path, pop by pop.
        for debit in &debits {
            for (good_index, units) in debit.units.iter().copied().enumerate() {
                if units == 0 {
                    continue;
                }
                let kcal = units
                    .checked_mul(rules.goods[good_index].kcal)
                    .ok_or_else(|| missing_data("rent.spoilage".into(), "rent credit overflow"))?;
                let mut lot = food_credit::CreditLot::new(units, kcal)
                    .ok_or_else(|| missing_data("rent.spoilage".into(), "invalid rent lot"))?;
                lot.spoilage_age = debit.ages[good_index];
                settle_overflow_credited(
                    rules,
                    &alms,
                    &crate::LiveCaps,
                    &mut place.pops,
                    &mut place.buildings,
                    building_index,
                    good_index,
                    &[(None, lot)],
                    &mut place.counters,
                    ledger,
                    false,
                )?;
            }
        }
    }
    let stock_after = total_stored_goods(rules, place)?;
    record_stock_change(ledger, &stock_before, &stock_after, "rent")?;
    Ok(paid)
}
