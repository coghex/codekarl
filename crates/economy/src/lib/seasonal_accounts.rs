//! Seasonal accounts.

use super::{
    BTreeMap, BuildingState, BuildingType, DataError, MATURE_PAYDAYS, Method, PopState, Rules,
    bigint, building_job_pools, good_staffing, herd_supplies, land_claims, manager_factor,
    missing_data, pool_staffing,
};

/// The empty accounts of a level for the crops of its method that are paid by the season.
#[must_use]
pub fn seasonal_accounts(
    rules: &Rules,
    building: &BuildingType,
    method: &Method,
) -> BTreeMap<String, bigint::Big> {
    method
        .annual_output
        .keys()
        .filter(|good| method.grows && !herd_supplies(rules, building, good))
        .map(|good| (good.clone(), bigint::Big::default()))
        .collect()
}

/// Give each level at the start the work that its people have put into the crops of the season and that no harvest has paid yet.
///
/// # Errors
/// Returns an error when the rules lack a building or a season, or a number overflows.
pub fn seed_unpaid_work(
    rules: &Rules,
    pops: &[PopState],
    buildings: &mut [BuildingState],
    quality: &crate::FarmlandQuality,
    start_month: u8,
) -> Result<(), DataError> {
    for building in buildings {
        let definition = rules
            .buildings
            .iter()
            .find(|item| item.id == building.kind)
            .ok_or_else(|| {
                missing_data(
                    format!("buildings.{}", building.kind),
                    "definition is missing",
                )
            })?;
        if definition.methods.is_empty() {
            continue;
        }
        if building.levels == 0 {
            continue;
        }
        let away = vec![0; pops.len()];
        let efficiency = manager_factor(definition, building, &away, 1)?;
        let pools = building_job_pools(definition, building)?;
        let staffed = pool_staffing(&pools, &building.employment, &away, 1)?;
        for record in &mut building.level_records {
            let method = &definition.methods[record.method as usize];
            for (good, account) in &mut record.unpaid_work {
                let (filled, places) = good_staffing(method, good, &pools, &staffed, 1, 1000)?;
                if places == 0 {
                    continue;
                }
                let season_key = if ["oats", "barley", "peas_beans"].contains(&good.as_str()) {
                    "grain"
                } else {
                    good.as_str()
                };
                let season = rules.seasons.get(season_key).ok_or_else(|| {
                    missing_data(format!("seasons.{season_key}"), "season table is missing")
                })?;
                let suitability = method_suitability_pm(
                    rules,
                    definition,
                    method,
                    good,
                    record.ground.as_deref(),
                );
                let (q, reference) = if method.resource == "usable_land" {
                    (
                        quality.on(record.ground.as_deref()),
                        rules.fertility_reference_pm,
                    )
                } else {
                    (1, 1)
                };
                for offset in 0..12 {
                    let month = usize::from((start_month - 1 + offset) % 12);
                    accrue_unpaid_work(
                        account,
                        method.annual_output[good],
                        suitability,
                        MATURE_PAYDAYS,
                        u128::from(season[month]),
                        filled,
                        places,
                        efficiency,
                        q,
                        reference,
                    );
                }
            }
        }
    }
    Ok(())
}

// The account records work at this payday's yield, before the building's output carry.
#[expect(
    clippy::too_many_arguments,
    reason = "The inputs are the distinct factors of one payday's exact production formula."
)]
pub(super) fn accrue_unpaid_work(
    account: &mut bigint::Big,
    annual: u64,
    suitability: u16,
    count: u8,
    month_share: u128,
    staffed: u64,
    positions: u64,
    coverage: u64,
    quality: u16,
    reference: u16,
) {
    accrue_unpaid_work_with_factor(
        account,
        annual,
        suitability,
        count,
        month_share,
        staffed,
        positions,
        coverage,
        quality,
        reference,
        1000,
    );
}

#[expect(
    clippy::too_many_arguments,
    reason = "The accrued work follows the production factors."
)]
fn accrue_unpaid_work_with_factor(
    account: &mut bigint::Big,
    annual: u64,
    suitability: u16,
    count: u8,
    month_share: u128,
    staffed: u64,
    positions: u64,
    coverage: u64,
    quality: u16,
    reference: u16,
    factor_pm: u64,
) {
    let seasonal = i128::try_from(month_share).unwrap_or(0) * 12;
    let balance = 1000_i128 - seasonal;
    let factors = [
        u128::from(annual),
        u128::from(suitability),
        u128::from(count - 1),
        balance.unsigned_abs(),
        u128::from(staffed),
        u128::from(coverage),
        u128::from(quality),
        u128::from(factor_pm),
    ];
    let denominator = u128::from(positions) * 1_000_000_000 * u128::from(reference);
    let small = factors
        .iter()
        .try_fold(1_u128, |product, factor| product.checked_mul(*factor));
    let (amount, has_remainder) = if let Some(numerator) = small {
        (
            bigint::Big::new(numerator / denominator),
            numerator % denominator != 0,
        )
    } else {
        let (amount, remainder) = bigint::product(&factors).divmod(&bigint::Big::new(denominator));
        (amount, remainder != bigint::Big::default())
    };
    if balance >= 0 {
        *account = account.add(&amount);
    } else {
        let debit = if has_remainder {
            amount.add(&bigint::Big::new(1))
        } else {
            amount
        };
        *account = account.sub(&debit).unwrap_or_default();
    }
}

/// What the working levels of a farming method add up to for a good: each its suitability times the quality of its own ground.
///
/// The building's saved sums hold suitability alone, where the ground is already lost.
#[must_use]
pub fn farmed_suitability(
    rules: &Rules,
    definition: &BuildingType,
    building: &BuildingState,
    method_index: usize,
    good_id: &str,
    quality: &crate::FarmlandQuality,
) -> u128 {
    let Some(method) = definition.methods.get(method_index) else {
        return 0;
    };
    building
        .level_records
        .iter()
        .filter(|record| !record.paused && record.method as usize == method_index)
        .map(|record| {
            let ground = record.ground.as_deref();
            u128::from(method_suitability_pm(
                rules, definition, method, good_id, ground,
            )) * u128::from(quality.on(ground))
        })
        .sum()
}

/// How well the ground suits a method, in parts of a thousand.
#[must_use]
pub fn method_suitability_pm(
    rules: &Rules,
    building: &BuildingType,
    method: &Method,
    good_id: &str,
    terrain: Option<&str>,
) -> u16 {
    let suitability = if method.resource == "none"
        || land_claims::MATERIALS.contains(&method.resource.as_str())
    {
        1000_u128
    } else if herd_supplies(rules, building, good_id) {
        // Preserve the authored startup estimate for outputs supplied by this herd.
        750_u128
    } else if method.resource == "sea" {
        1000_u128
    } else {
        terrain
            .and_then(|key| rules.suitability.get(key))
            .and_then(|values| {
                values
                    .get(good_id)
                    .or_else(|| values.get(&method.suitability))
            })
            .copied()
            .unwrap_or(0)
            .into()
    };
    u16::try_from(suitability).unwrap_or(0)
}

/// The name of the season in which a method makes a good: that of its resource, or of all grain for a kind of grain, else that of the good.
#[must_use]
pub fn production_season<'a>(method: &Method, good: &'a str) -> &'a str {
    match method.resource.as_str() {
        "clay" => "clay",
        "fieldstone" => "stone",
        "quality_stone" => "quarry_stone",
        "limestone" => "limestone",
        "iron_ore" => "bog_ore",
        _ if ["oats", "barley", "peas_beans"].contains(&good) => "grain",
        _ => good,
    }
}
