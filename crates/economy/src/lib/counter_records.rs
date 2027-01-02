//! Counter records.

use super::{
    BTreeMap, Canonical, CanonicalError, DataError, PlaceState, Reader, Rules, encode_length,
    missing_data,
};

/// Monthly births, deaths and per-good production, use and overflow losses.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MonthlyCounters {
    /// People born.
    pub births: u64,
    /// People who died.
    pub deaths: u64,
    /// Whole goods units lost after payday overflow.
    pub losses: u64,
    /// Rent that left a tenant pop's store this month (the debit), valued at the local prices, in
    /// thousandths of a value unit.
    pub rent_paid_milli: u64,
    /// Rent due and not paid this month: due minus paid, forgiven residue included, in thousandths
    /// of a value unit.
    pub rent_short_milli: u64,
    /// Whole units produced, indexed by `Rules::goods` order.
    pub produced: Vec<u64>,
    /// Whole units opened or ticked by pops, indexed by `Rules::goods` order.
    pub used_by_pops: Vec<u64>,
    /// Whole units lost to overflow, indexed by `Rules::goods` order.
    pub lost: Vec<u64>,
    /// Produced units valued at the rollover's local prices, in thousandths.
    pub produced_value_milli: Vec<u128>,
    /// Pop-used units valued at the rollover's local prices, in thousandths.
    pub used_by_pops_value_milli: Vec<u128>,
    /// Opened pantry milli-units written off when an empty ruins row is removed.
    pub ruin_removed_milli: BTreeMap<String, u64>,
}

/// Display-only counters saved across a quicksave.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CounterBuckets {
    /// Events accumulated since this month's first-of-month rollover.
    pub current: MonthlyCounters,
    /// Events from the month completed by the most recent rollover.
    pub last: MonthlyCounters,
    /// Whether `last` contains a completed month rather than an unclosed start state.
    pub closed: bool,
}

/// Close the current month of a counter and begin the next. With prices, the closed month also keeps the value of what was made and used.
///
/// # Errors
/// Returns an error if the counters do not match the prices.
pub fn roll_counter_month(
    counters: &mut CounterBuckets,
    rollover_prices: Option<&[u64]>,
) -> Result<(), DataError> {
    let mut last = counters.current.clone();
    if let Some(prices) = rollover_prices {
        if last.produced.len() != prices.len()
            || last.used_by_pops.len() != prices.len()
            || last.lost.len() != prices.len()
        {
            return Err(missing_data(
                "counters.goods".to_owned(),
                "place counter dimensions do not match goods",
            ));
        }
        last.produced_value_milli = last
            .produced
            .iter()
            .zip(prices)
            .map(|(units, price)| u128::from(*units) * u128::from(*price))
            .collect();
        last.used_by_pops_value_milli = last
            .used_by_pops
            .iter()
            .zip(prices)
            .map(|(units, price)| u128::from(*units) * u128::from(*price))
            .collect();
    }
    counters.last = last;
    counters.current = rollover_prices.map_or_else(MonthlyCounters::default, |prices| {
        MonthlyCounters::for_goods(prices.len())
    });
    counters.closed = true;
    Ok(())
}

/// [`roll_counter_month`], which leaves the births and the deaths of both months as they are.
///
/// # Errors
/// Returns an error if the counters do not match the prices.
pub fn roll_counter_month_preserving_demography(
    counters: &mut CounterBuckets,
    rollover_prices: Option<&[u64]>,
) -> Result<(), DataError> {
    let births = (counters.last.births, counters.current.births);
    let deaths = (counters.last.deaths, counters.current.deaths);
    roll_counter_month(counters, rollover_prices)?;
    (counters.last.births, counters.current.births) = births;
    (counters.last.deaths, counters.current.deaths) = deaths;
    Ok(())
}

impl MonthlyCounters {
    /// Empty counters of a month for so many goods.
    #[must_use]
    pub fn for_goods(goods: usize) -> Self {
        Self {
            produced: vec![0; goods],
            used_by_pops: vec![0; goods],
            lost: vec![0; goods],
            produced_value_milli: vec![0; goods],
            used_by_pops_value_milli: vec![0; goods],
            ..Self::default()
        }
    }
}

impl CounterBuckets {
    /// Empty counters for a place with this many goods.
    #[must_use]
    pub fn for_place(goods: usize) -> Self {
        Self {
            current: MonthlyCounters::for_goods(goods),
            last: MonthlyCounters::for_goods(goods),
            closed: false,
        }
    }
}

/// Give a place's empty month counters one entry for each good.
///
/// # Errors
/// Returns an error if a counter in use has another length.
pub fn prepare_place_counters(
    counters: &mut CounterBuckets,
    goods: usize,
) -> Result<(), DataError> {
    for bucket in [&mut counters.current, &mut counters.last] {
        for values in [
            &mut bucket.produced,
            &mut bucket.used_by_pops,
            &mut bucket.lost,
        ] {
            if values.is_empty() {
                values.resize(goods, 0);
            } else if values.len() != goods {
                return Err(missing_data(
                    "counters.goods".to_owned(),
                    "place counter dimensions do not match goods",
                ));
            }
        }
        for values in [
            &mut bucket.produced_value_milli,
            &mut bucket.used_by_pops_value_milli,
        ] {
            if values.is_empty() {
                values.resize(goods, 0);
            } else if values.len() != goods {
                return Err(missing_data(
                    "counters.goods".to_owned(),
                    "place value counter dimensions do not match goods",
                ));
            }
        }
    }
    Ok(())
}

/// Add whole units of one good to a counter, which is given its length at first use. `path` names it in an error.
///
/// # Errors
/// Returns an error for a good outside the counter or on overflow.
pub fn add_counter_units(
    values: &mut Vec<u64>,
    goods: usize,
    index: usize,
    amount: u64,
    path: &str,
) -> Result<(), DataError> {
    if values.is_empty() {
        values.resize(goods, 0);
    }
    let value = values
        .get_mut(index)
        .ok_or_else(|| missing_data(path.to_owned(), "good index is outside counters"))?;
    *value = value
        .checked_add(amount)
        .ok_or_else(|| missing_data(path.to_owned(), "whole unit counter overflow"))?;
    Ok(())
}

pub(super) fn encode_counters(
    counters: &CounterBuckets,
    out: &mut Vec<u8>,
) -> Result<(), CanonicalError> {
    for bucket in [&counters.current, &counters.last] {
        bucket.births.encode(out)?;
        bucket.deaths.encode(out)?;
        bucket.losses.encode(out)?;
        bucket.rent_paid_milli.encode(out)?;
        bucket.rent_short_milli.encode(out)?;
    }
    counters.closed.encode(out)?;
    Ok(())
}

pub(super) fn encode_place_counters(
    counters: &CounterBuckets,
    out: &mut Vec<u8>,
) -> Result<(), CanonicalError> {
    encode_counters(counters, out)?;
    for bucket in [&counters.current, &counters.last] {
        bucket.produced.encode(out)?;
        bucket.used_by_pops.encode(out)?;
        bucket.lost.encode(out)?;
        bucket.ruin_removed_milli.encode(out)?;
        encode_u128_values(&bucket.produced_value_milli, out)?;
        encode_u128_values(&bucket.used_by_pops_value_milli, out)?;
    }
    Ok(())
}

fn encode_u128_values(values: &[u128], out: &mut Vec<u8>) -> Result<(), CanonicalError> {
    encode_length(values.len(), out)?;
    for value in values {
        u64::try_from(*value & u128::from(u64::MAX))
            .unwrap_or_default()
            .encode(out)?;
        u64::try_from(*value >> 64)
            .unwrap_or_default()
            .encode(out)?;
    }
    Ok(())
}

fn decode_u128_values(input: &mut Reader<'_>) -> Result<Vec<u128>, CanonicalError> {
    let length = input.length()?;
    let mut values = Vec::with_capacity(length);
    for _ in 0..length {
        let low = u64::decode(input)?;
        let high = u64::decode(input)?;
        values.push(u128::from(low) | (u128::from(high) << 64));
    }
    Ok(values)
}

pub(super) fn decode_counters(input: &mut Reader<'_>) -> Result<CounterBuckets, CanonicalError> {
    let current = MonthlyCounters {
        births: u64::decode(input)?,
        deaths: u64::decode(input)?,
        losses: u64::decode(input)?,
        rent_paid_milli: u64::decode(input)?,
        rent_short_milli: u64::decode(input)?,
        ..MonthlyCounters::default()
    };
    let last = MonthlyCounters {
        births: u64::decode(input)?,
        deaths: u64::decode(input)?,
        losses: u64::decode(input)?,
        rent_paid_milli: u64::decode(input)?,
        rent_short_milli: u64::decode(input)?,
        ..MonthlyCounters::default()
    };
    let closed = bool::decode(input)?;
    Ok(CounterBuckets {
        current,
        last,
        closed,
    })
}

pub(super) fn decode_place_counters(
    input: &mut Reader<'_>,
) -> Result<CounterBuckets, CanonicalError> {
    let mut counters = decode_counters(input)?;
    for bucket in [&mut counters.current, &mut counters.last] {
        bucket.produced = Vec::<u64>::decode(input)?;
        bucket.used_by_pops = Vec::<u64>::decode(input)?;
        bucket.lost = Vec::<u64>::decode(input)?;
        bucket.ruin_removed_milli = BTreeMap::decode(input)?;
        bucket.produced_value_milli = decode_u128_values(input)?;
        bucket.used_by_pops_value_milli = decode_u128_values(input)?;
    }
    Ok(counters)
}

/// Records units lost at a place on its counters.
pub(crate) fn record_place_loss(
    rules: &Rules,
    place: &mut PlaceState,
    good: usize,
    units: u64,
) -> Result<(), DataError> {
    place.counters.current.losses = place
        .counters
        .current
        .losses
        .checked_add(units)
        .ok_or_else(|| missing_data("counters.losses".to_owned(), "place loss counter overflow"))?;
    add_counter_units(
        &mut place.counters.current.lost,
        rules.goods.len(),
        good,
        units,
        "counters.lost",
    )
}

/// Records units lost because nothing at the place could take them, on the place's and the pop's counters.
///
/// # Errors
/// Returns an error for a state that does not fit the rules, or if an amount does not fit.
pub fn record_loss(
    rules: &Rules,
    place: &mut PlaceState,
    pop: usize,
    good: usize,
    units: u64,
) -> Result<(), DataError> {
    if units == 0 {
        return Ok(());
    }
    record_place_loss(rules, place, good, units)?;
    let counters = &mut place.pops[pop].counters.current;
    counters.losses = counters
        .losses
        .checked_add(units)
        .ok_or_else(|| missing_data("counters.losses".to_owned(), "pop loss counter overflow"))?;
    Ok(())
}
