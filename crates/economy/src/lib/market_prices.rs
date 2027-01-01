//! Market prices.

use super::{
    BTreeMap, DataError, EconomyState, Good, IndexedParallelIterator, IntoParallelRefMutIterator,
    ParallelIterator, Rules, TasteSnapshot, contracts, daily_market_orders_with_pop_orders,
    drift_value, good_market, missing_data,
};

/// Compute the integer target price from value-denominated buy and sell orders.
///
/// Prices are thousandths of a value unit. `k_pm` is explicit so callers cannot
/// accidentally test only the default response.
///
/// # Errors
/// Returns an error if values exceed the supported ranges or checked integer arithmetic overflows.
pub fn target_price(
    base: u64,
    buy_value: u128,
    sell_value: u128,
    k_pm: u32,
) -> Result<u64, &'static str> {
    if !(1..=1_000_000).contains(&base) || k_pm > 10_000 {
        return Err("base price or k is out of range");
    }
    let base_m = i128::from(base).checked_mul(1000).ok_or("base overflow")?;
    let buy = i128::try_from(buy_value).map_err(|_| "buy value exceeds i128")?;
    let sell = i128::try_from(sell_value).map_err(|_| "sell value exceeds i128")?;
    if buy.checked_add(sell).ok_or("order sum overflow")? == 0 {
        return u64::try_from(base_m).map_err(|_| "price overflow");
    }
    let difference = buy.checked_sub(sell).ok_or("order difference overflow")?;
    let ratio = difference
        .checked_mul(1_000_000)
        .ok_or("ratio overflow")?
        .div_euclid(buy + sell);
    let factor = 1_000_000_000_i128
        .checked_add(
            i128::from(k_pm)
                .checked_mul(ratio)
                .ok_or("response overflow")?,
        )
        .ok_or("response overflow")?;
    let raw = base_m
        .checked_mul(factor)
        .ok_or("target overflow")?
        .div_euclid(1_000_000_000);
    let lower = (base_m * 200).div_euclid(1000).max(1);
    let upper = (base_m * 5000).div_euclid(1000);
    u64::try_from(raw.clamp(lower, upper)).map_err(|_| "target price is outside u64")
}

/// Value whole good units in the local price representation (milli-value units).
///
/// # Errors
/// Returns an error if the checked value multiplication overflows.
pub fn value_at_price(units: u128, price_milli: u64) -> Result<u128, &'static str> {
    units
        .checked_mul(u128::from(price_milli))
        .ok_or("local price value overflow")
}

/// Split a weighted total into integer shares by largest remainder in input order.
///
/// # Errors
/// Returns an error if intermediate checked arithmetic or the resulting shares overflow.
pub fn largest_remainder(total: u64, weights: &[u64]) -> Result<Vec<u64>, &'static str> {
    let sum = weights.iter().try_fold(0_u128, |sum, weight| {
        sum.checked_add(u128::from(*weight))
            .ok_or("weight sum overflow")
    })?;
    if sum == 0 {
        return Ok(vec![0; weights.len()]);
    }
    let mut result = Vec::with_capacity(weights.len());
    let mut remainders = Vec::with_capacity(weights.len());
    let mut assigned = 0_u64;
    for (index, weight) in weights.iter().enumerate() {
        let product = u128::from(total)
            .checked_mul(u128::from(*weight))
            .ok_or("share product overflow")?;
        let quotient = u64::try_from(product / sum).map_err(|_| "share exceeds u64")?;
        assigned = assigned.checked_add(quotient).ok_or("share sum overflow")?;
        result.push(quotient);
        remainders.push((product % sum, index));
    }
    remainders.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    for (_, index) in remainders
        .into_iter()
        .take(usize::try_from(total - assigned).map_err(|_| "remainder too large")?)
    {
        result[index] += 1;
    }
    Ok(result)
}

pub(super) fn daily_price_target(
    rules: &Rules,
    good: &Good,
    current_milli: u64,
    buy_units: u128,
    sell_units: u128,
) -> Result<u64, DataError> {
    if buy_units == 0 && sell_units == 0 {
        return Ok(current_milli);
    }
    let buy_value = value_at_price(buy_units, current_milli)
        .map_err(|problem| missing_data("market.buy_value".to_owned(), problem))?;
    let sell_value = value_at_price(sell_units, current_milli)
        .map_err(|problem| missing_data("market.sell_value".to_owned(), problem))?;
    target_price(good.base_price, buy_value, sell_value, rules.price_k_pm)
        .map_err(|problem| missing_data(format!("target_price.{}", good.id), problem))
}

#[cfg(test)]
pub(super) fn update_daily_prices(
    rules: &Rules,
    state: &mut EconomyState,
) -> Result<(), DataError> {
    update_daily_prices_at(rules, state, 0, &BTreeMap::new())
}

pub(super) fn update_daily_prices_at(
    rules: &Rules,
    state: &mut EconomyState,
    now: u64,
    latitudes: &BTreeMap<String, i32>,
) -> Result<(), DataError> {
    rules.validate("economy rules")?;
    update_daily_prices_selected(rules, state, now, None, None, Some(latitudes))
}

/// Validate one place's saved price dimensions (and dense price clamps) before daily price stepping.
pub(crate) fn validate_saved_prices_for_step(
    rules: &Rules,
    place: &crate::PlaceState,
    sparse: bool,
) -> Result<(), DataError> {
    let goods = rules.goods.len();
    if place.prices_milli.len() != goods || place.price_drift_carries.len() != goods {
        return Err(missing_data(
            format!("places.{}.prices", place.id),
            "saved price dimensions do not match goods",
        ));
    }
    if !sparse {
        for (index, good) in rules.goods.iter().enumerate() {
            let current = place.prices_milli[index];
            let maximum = good.base_price.checked_mul(5000).ok_or_else(|| {
                missing_data(
                    format!("goods.{}.base_price", good.id),
                    "price clamp overflow",
                )
            })?;
            if current == 0 || current > maximum {
                return Err(missing_data(
                    format!("places.{}.prices.{}", place.id, good.id),
                    "saved local price is outside its clamp",
                ));
            }
        }
    }
    Ok(())
}

/// Apply one place's daily price drift and save its display order caches from `orders` and `pop_orders`.
pub(crate) fn apply_daily_price_step(
    rules: &Rules,
    place: &mut crate::PlaceState,
    sparse: bool,
    orders: crate::DailyMarketOrders,
    pop_orders: Vec<crate::PopMarketOrders>,
) -> Result<(), DataError> {
    let goods = rules.goods.len();
    validate_saved_prices_for_step(rules, place, sparse)?;
    if orders.buy_units.len() != goods || orders.sell_units.len() != goods {
        return Err(missing_data(
            "market.prices".into(),
            "invalid market prices or dimensions",
        ));
    }
    if pop_orders.len() != place.pops.len()
        || pop_orders
            .iter()
            .any(|row| row.buy_orders.len() != goods || row.sell_orders.len() != goods)
    {
        return Err(missing_data(
            format!("places.{}.market_orders", place.id),
            "pop order dimensions do not match place or goods",
        ));
    }
    if sparse {
        good_market::step_prices(rules, &mut place.market, &orders)?;
        for (&good, entry) in &place.market.0 {
            let index = usize::try_from(good)
                .map_err(|_| missing_data("market.good".into(), "index overflow"))?;
            let price = place
                .prices_milli
                .get_mut(index)
                .ok_or_else(|| missing_data("market.good".into(), "index outside prices"))?;
            *price = entry.price_milli;
            place.price_drift_carries[index] = entry.drift_carry;
        }
        for (pop, saved) in place.pops.iter_mut().zip(pop_orders) {
            pop.consumption.market_orders = Some(saved);
        }
        place.last_market_orders = Some(orders);
        return Ok(());
    }
    let mut next_prices = place.prices_milli.clone();
    let mut next_carries = place.price_drift_carries.clone();
    for (index, good) in rules.goods.iter().enumerate() {
        let current = next_prices[index];
        let maximum = good.base_price.checked_mul(5000).ok_or_else(|| {
            missing_data(
                format!("goods.{}.base_price", good.id),
                "price clamp overflow",
            )
        })?;
        if current == 0 || current > maximum {
            return Err(missing_data(
                format!("places.{}.prices.{}", place.id, good.id),
                "saved local price is outside its clamp",
            ));
        }
        let target = daily_price_target(
            rules,
            good,
            current,
            orders.buy_units[index],
            orders.sell_units[index],
        )?;
        let value = i64::try_from(current)
            .map_err(|_| missing_data("market.price".to_owned(), "current price exceeds i64"))?;
        let target = i64::try_from(target)
            .map_err(|_| missing_data("market.price".to_owned(), "target price exceeds i64"))?;
        next_prices[index] = u64::try_from(drift_value(
            value,
            target,
            100,
            1000,
            &mut next_carries[index],
            1,
            i64::try_from(maximum).unwrap_or(i64::MAX),
        )?)
        .map_err(|_| missing_data("market.price".to_owned(), "drifted price is negative"))?;
    }
    place.prices_milli = next_prices;
    place.price_drift_carries = next_carries;
    for (pop, saved) in place.pops.iter_mut().zip(pop_orders) {
        pop.consumption.market_orders = Some(saved);
    }
    place.last_market_orders = Some(orders);
    Ok(())
}

pub(super) fn update_daily_prices_selected(
    rules: &Rules,
    state: &mut EconomyState,
    _now: u64,
    active: Option<&[bool]>,
    frozen_locks: Option<&[contracts::PlaceEstateLocks]>,
    latitudes: Option<&BTreeMap<String, i32>>,
) -> Result<(), DataError> {
    if active.is_some_and(|items| items.len() != state.places.len())
        || frozen_locks.is_some_and(|items| items.len() != state.places.len())
    {
        return Err(missing_data(
            "market.opening".into(),
            "place dimension mismatch",
        ));
    }
    let sparse = !state.culture_goods.is_empty();
    let mut presence = Vec::with_capacity(state.places.len());
    if sparse {
        for place in &state.places {
            presence.push(
                place
                    .market
                    .day_presence(rules.goods.len())
                    .ok_or_else(|| {
                        missing_data("market.presence".into(), "invalid saved snapshot")
                    })?,
            );
        }
    }
    let cultures = &state.culture_goods;
    let contracts = &state.contracts;
    let results: Vec<Result<(), DataError>> = state
        .places
        .par_iter_mut()
        .enumerate()
        .map(|(place_index, place)| {
            if active.is_some_and(|items| !items[place_index]) {
                return Ok(());
            }
            if place.prices_milli.len() != rules.goods.len()
                || place.price_drift_carries.len() != rules.goods.len()
            {
                return Err(missing_data(
                    format!("places.{}.prices", place.id),
                    "saved price dimensions do not match goods",
                ));
            }
            let taste = sparse.then(|| TasteSnapshot {
                cultures,
                present: &presence[place_index],
                latitude_e4: latitudes.and_then(|places| places.get(&place.id).copied()),
            });
            let locks = if let Some(locks) = frozen_locks {
                locks[place_index].clone()
            } else {
                contracts::PlaceEstateLocks::snapshot(place, contracts)
                    .ok_or_else(|| missing_data("market.estate".into(), "invalid estate locks"))?
            };
            let view =
                if locks.is_empty() {
                    None
                } else {
                    Some(locks.supply_view(place, rules).ok_or_else(|| {
                        missing_data("market.estate".into(), "invalid estate locks")
                    })?)
                };
            let (orders, pop_orders) = daily_market_orders_with_pop_orders(
                rules,
                place,
                view.as_ref().unwrap_or(place),
                taste.as_ref(),
                Some(&locks),
            )?;
            apply_daily_price_step(rules, place, sparse, orders, pop_orders)
        })
        .collect();
    for result in results {
        result?;
    }
    Ok(())
}

/// Rebuild dense price caches after decoding sparse markets, using rules for absent goods.
///
/// # Errors
/// Rejects a missing good, invalid saved price or carry, and overflow in base prices.
pub fn rehydrate_market_prices(rules: &Rules, state: &mut EconomyState) -> Result<(), DataError> {
    let base = rules
        .goods
        .iter()
        .map(|good| good.base_price.checked_mul(1000))
        .collect::<Option<Vec<_>>>()
        .ok_or_else(|| missing_data("market.price".into(), "base price overflow"))?;
    let mut rebuilt = Vec::with_capacity(state.places.len());
    for place in &state.places {
        let mut prices = base.clone();
        let mut opening = base.clone();
        let mut carries = vec![0_i64; base.len()];
        for (&good, entry) in &place.market.0 {
            let index = usize::try_from(good)
                .map_err(|_| missing_data("market.good".into(), "index overflow"))?;
            let definition = rules
                .goods
                .get(index)
                .ok_or_else(|| missing_data("market.good".into(), "unknown saved good"))?;
            let maximum = definition
                .base_price
                .checked_mul(5000)
                .ok_or_else(|| missing_data("market.price".into(), "price clamp overflow"))?;
            if entry.price_milli == 0
                || entry.price_milli > maximum
                || entry.month_opening_milli == 0
                || entry.month_opening_milli > maximum
                || entry.drift_carry.unsigned_abs() >= 1000
                || entry.absent_days >= rules.goods_foundation.expiry_days
            {
                return Err(missing_data(
                    format!("places.{}.market.{}", place.id, definition.id),
                    "invalid saved market state",
                ));
            }
            prices[index] = entry.price_milli;
            opening[index] = entry.month_opening_milli;
            carries[index] = entry.drift_carry;
        }
        rebuilt.push((prices, opening, carries));
    }
    for (place, (prices, opening, carries)) in state.places.iter_mut().zip(rebuilt) {
        place.prices_milli = prices;
        place.month_opening_prices_milli = opening;
        place.price_drift_carries = carries;
    }
    Ok(())
}
