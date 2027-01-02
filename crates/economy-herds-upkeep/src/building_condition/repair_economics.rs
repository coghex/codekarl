//! Standing capacity, producer work, and the economics of repair intent.

use super::{
    BTreeSet, ProductionValueRing, RepairIntent, building_class_ranking, building_class_supply,
    remaining_repair_materials,
};

/// Exact benefit and cost of a repair, in milli-value at opening prices.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RepairEconomics {
    /// Annual full-condition production value regained.
    pub gain_milli: ck_sim::exact_ratio::ExactRatio,
    /// Materials and work required to reach full condition.
    pub cost_milli: ck_sim::exact_ratio::ExactRatio,
}

impl RepairEconomics {
    /// The rule requires a strict gain, not an equal-value tie.
    #[must_use]
    pub fn worthwhile(&self) -> bool {
        self.gain_milli > self.cost_milli
    }
}

/// Value a repair using exact class prices and the producer work-day price.
/// No result means the building has no closed production month, no capacity,
/// or condition is at least 90 percent.
///
/// # Errors
/// Rejects invalid condition, negative prices, or a missing material price.
pub fn repair_economics(
    condition: u32,
    units: u32,
    ring: &ProductionValueRing,
    cost: &crate::BuildingCost,
    class_prices: &std::collections::BTreeMap<String, ck_sim::exact_ratio::ExactRatio>,
    workday_price: &ck_sim::exact_ratio::ExactRatio,
) -> Result<Option<RepairEconomics>, &'static str> {
    use ck_sim::exact_ratio::ExactRatio as R;
    let zero = R::ZERO;
    if condition > 120_000 || workday_price < &zero {
        return Err("invalid repair valuation");
    }
    if condition >= 108_000 || units == 0 {
        return Ok(None);
    }
    let Some(annual) = ring.annual_value() else {
        return Ok(None);
    };
    let mut construction = workday_price * num_bigint::BigInt::from(cost.work_days);
    for (class, quantity) in [
        ("timber", cost.timber),
        ("wood", cost.wood),
        ("clay", cost.clay),
        ("straw", cost.straw),
        ("stone", cost.stone),
        ("cut_stone", cost.cut_stone),
        ("lime", cost.lime),
    ] {
        if quantity == 0 {
            continue;
        }
        let price = class_prices
            .get(class)
            .ok_or("missing repair material price")?;
        if price < &zero {
            return Err("negative repair material price");
        }
        construction += price * num_bigint::BigInt::from(quantity);
    }
    let lost_factor = R::from_signed(i128::from(60_000_u32.saturating_sub(condition)), 60_000);
    let missing = R::from_signed(i128::from(120_000 - condition), 120_000);
    Ok(Some(RepairEconomics {
        gain_milli: annual * num_bigint::BigInt::from(1000) * lost_factor,
        cost_milli: construction * missing * R::from_signed(i128::from(units), 5),
    }))
}

/// Number of standing structural capacity units charged for maintenance.
///
/// # Errors
/// Rejects a storage-level count too large to represent in capacity units.
pub fn standing_units(
    definition: &crate::BuildingType,
    building: &crate::BuildingState,
) -> Result<u32, &'static str> {
    if definition.methods.is_empty() {
        building
            .levels
            .checked_mul(5)
            .ok_or("structural capacity overflow")
    } else {
        Ok(building.units)
    }
}

/// Place-weighted committed offers per producer work-day, in the offers' units.
/// Returns none when the producer pool has no places.
///
/// # Errors
/// Rejects a zero-length month or overflowing place count.
pub fn producer_workday_price(
    offers: &[(u64, u64)],
    month_days: u8,
) -> Result<Option<ck_sim::exact_ratio::ExactRatio>, &'static str> {
    if !(28..=31).contains(&month_days) {
        return Err("invalid producer month");
    }
    let mut places = 0_u64;
    let mut value = num_bigint::BigInt::from(0);
    for &(count, offer) in offers {
        places = places
            .checked_add(count)
            .ok_or("producer places overflow")?;
        value += num_bigint::BigInt::from(count) * num_bigint::BigInt::from(offer);
    }
    if places == 0 {
        return Ok(None);
    }
    Ok(Some(ck_sim::exact_ratio::ExactRatio::new(
        value,
        num_bigint::BigInt::from(places) * month_days,
    )))
}

/// Resolve class prices and the producer work-day price from a live building.
/// The result uses the current month's opening prices and committed offers.
///
/// # Errors
/// Rejects missing rules, prices, jobs or an invalid calendar date.
pub fn repair_economics_for_building(
    rules: &crate::Rules,
    building: &crate::BuildingState,
    prices: &[u64],
    date: ck_sim::Date,
) -> Result<Option<RepairEconomics>, crate::DataError> {
    use ck_sim::exact_ratio::ExactRatio as R;
    let fail = || {
        crate::missing_data(
            "building.repair_value".into(),
            "invalid repair valuation data",
        )
    };
    if building.condition.value >= 108_000 || building.condition.production_value.months.is_empty()
    {
        return Ok(None);
    }
    // What is made to order counts among the recorded value, but the hour of its worker is not priced (CK-877).
    let rules = crate::method_rules::judging(rules);
    let definition = rules
        .buildings
        .iter()
        .find(|kind| kind.id == building.kind)
        .ok_or_else(fail)?;
    let units = standing_units(definition, building).map_err(|_| fail())?;
    if units == 0 {
        return Ok(None);
    }
    let active = crate::working_method_levels(building)?;
    let pools = crate::building_job_pools(definition, building)?;
    let producer_pools = producer_pool_indices(definition, &active, &pools);
    if producer_pools.is_empty() {
        return Ok(None);
    }
    let cost = rules.building_cost(&building.kind, building.form)?;
    let mut class_prices = std::collections::BTreeMap::new();
    for (class, quantity) in [
        ("timber", cost.timber),
        ("wood", cost.wood),
        ("clay", cost.clay),
        ("straw", cost.straw),
        ("stone", cost.stone),
        ("cut_stone", cost.cut_stone),
        ("lime", cost.lime),
    ] {
        if quantity == 0 {
            continue;
        }
        let ranking = building_class_ranking(rules, prices, class)?;
        let good = *ranking.first().ok_or_else(fail)?;
        let supply = building_class_supply(rules, &rules.goods[good], class);
        class_prices.insert(
            class.to_owned(),
            R::new(num_bigint::BigInt::from(prices[good]) * 1000, supply.into()),
        );
    }
    let offers = producer_pools
        .into_iter()
        .map(|index| {
            let pool = &pools[index];
            (
                pool.places,
                building.wage_offers.get(&pool.job.id).copied().unwrap_or(0),
            )
        })
        .collect::<Vec<_>>();
    let days = ck_sim::days_in_month(date.year, date.month).map_err(|_| fail())?;
    let workday = producer_workday_price(&offers, days)
        .map_err(|_| fail())?
        .ok_or_else(fail)?;
    repair_economics(
        building.condition.value,
        units,
        &building.condition.production_value,
        cost,
        &class_prices,
        &workday,
    )
    .map_err(|_| fail())
}

/// Create a profitable repair intent, preserve an existing one, or release it
/// when its building is abandoned, gone or has reached the target.
///
/// # Errors
/// Rejects inconsistent construction, condition, price or producer-offer data.
pub fn refresh_repair_intent(
    rules: &crate::Rules,
    building: &mut crate::BuildingState,
    prices: &[u64],
    date: ck_sim::Date,
) -> Result<bool, crate::DataError> {
    let fail = || crate::missing_data("building.repair_decision".into(), "invalid repair decision");
    let definition = rules
        .buildings
        .iter()
        .find(|item| item.id == building.kind)
        .ok_or_else(fail)?;
    let units = standing_units(definition, building).map_err(|_| fail())?;
    if building.abandoned || units == 0 {
        building.condition.repair_intent = None;
        building.condition.repair_reserve.clear();
        return Ok(false);
    }
    if let Some(intent) = &building.condition.repair_intent {
        let actual = ck_sim::exact_ratio::ExactRatio::from(building.condition.value)
            + &building.condition.recovery_carry;
        if actual > ck_sim::exact_ratio::ExactRatio::from(intent.target) {
            return Err(fail());
        }
        if actual == ck_sim::exact_ratio::ExactRatio::from(intent.target) {
            if intent.plan.is_some() {
                return Err(fail());
            }
            building.condition.repair_intent = None;
            building.condition.repair_reserve.clear();
            return Ok(false);
        }
        let target = intent.target;
        let materials = remaining_repair_materials(rules, building, target)?;
        building
            .condition
            .repair_intent
            .as_mut()
            .ok_or_else(fail)?
            .remaining_materials = materials;
        return Ok(true);
    }
    if !building.condition.repair_reserve.is_empty() {
        return Err(fail());
    }
    if repair_economics_for_building(rules, building, prices, date)?
        .is_some_and(|value| value.worthwhile())
    {
        let materials = remaining_repair_materials(rules, building, 120_000)?;
        building.condition.repair_intent = Some(RepairIntent {
            target: 120_000,
            remaining_materials: materials,
            plan: None,
        });
        return Ok(true);
    }
    Ok(false)
}

/// The job pools whose workers make the output of the methods at work, by index.
#[must_use]
pub fn producer_pool_indices(
    definition: &crate::BuildingType,
    active: &[u32],
    pools: &[crate::JobPool],
) -> Vec<usize> {
    let mut jobs = BTreeSet::new();
    let mut pooled_raw = false;
    for (method, count) in definition.methods.iter().zip(active) {
        if *count == 0 {
            continue;
        }
        if let Some(producer) = method.producer.as_deref() {
            jobs.insert(producer);
        }
        for good in method.annual_output.keys().chain(method.byproducts.keys()) {
            if let Some(producer) = method.made_by.get(good) {
                jobs.insert(producer.as_str());
            } else {
                pooled_raw = true;
            }
        }
    }
    pools
        .iter()
        .enumerate()
        .filter_map(|(index, pool)| {
            (jobs.contains(pool.job.id.as_str()) || (pooled_raw && !pool.job.manager))
                .then_some(index)
        })
        .collect()
}

/// Read filled producer places, including employed hands temporarily away.
/// Paused methods do not contribute places to the monthly repair snapshot.
///
/// # Errors
/// Rejects an unknown building or inconsistent method and job data.
pub fn has_filled_producer(
    rules: &crate::Rules,
    building: &crate::BuildingState,
) -> Result<bool, crate::DataError> {
    let fail = || crate::missing_data("building.repair".into(), "invalid producer snapshot");
    let definition = rules
        .buildings
        .iter()
        .find(|item| item.id == building.kind)
        .ok_or_else(fail)?;
    let active = crate::working_method_levels(building)?;
    let pools = crate::building_job_pools(definition, building)?;
    for index in producer_pool_indices(definition, &active, &pools) {
        let pool = &pools[index];
        if pool.places > 0
            && building
                .employment
                .iter()
                .any(|row| row.jobs.get(&pool.job.id).copied().unwrap_or(0) > 0)
        {
            return Ok(true);
        }
    }
    Ok(false)
}
