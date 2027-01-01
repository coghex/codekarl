//! Wage payments.

use super::{
    BTreeMap, BuildingState, BuildingType, DataError, PendingOverflow, PlaceState, PopState, Rules,
    bigint, building_job_pools, contracts, daily_production, food_credit, missing_data,
    payday_credits::book_payment, payday_plan, staffed_job_days, wages, workers_part::less_drawn,
    workshop_earnings,
};

/// The calendar months of wages offered, wages paid and years that a building keeps.
pub const WAGE_HISTORY_MONTHS: usize = 12;

/// Pays the month's wages of one building, with nothing held by a contract.
///
/// # Errors
/// Returns an error for a building that does not fit its people or the rules.
#[expect(
    clippy::too_many_arguments,
    reason = "Payday settles a building against its workers, owners, output and opening prices."
)]
#[cfg(any(test, feature = "test-fixtures"))]
pub fn pay_committed_wages(
    rules: &Rules,
    prices: &[u64],
    pops: &mut [PopState],
    building: &mut BuildingState,
    definition: &BuildingType,
    building_index: usize,
    output: &[u64],
    away: &[u64],
    days: u64,
    owners: &[u64],
) -> Result<PendingOverflow, DataError> {
    let mut wages = vec![0; rules.goods.len()];
    pay_committed_wages_with_locks(
        rules,
        prices,
        pops,
        building,
        definition,
        building_index,
        output,
        away,
        days,
        owners,
        &contracts::PlaceEstateLocks::default(),
        &vec![0; rules.goods.len()],
        None,
        None,
        None,
        &mut wages,
    )
}

/// Pay a building's workers what they have earned and are still owed, out of its output and its unlocked stock, and return what does not fit in
/// their stores.
///
/// # Errors
/// Returns an error if the saved dimensions do not match or a claim overflows.
#[expect(
    clippy::too_many_arguments,
    clippy::too_many_lines,
    reason = "The three claim classes settle together against output and unlocked stock."
)]
pub fn pay_committed_wages_with_locks(
    rules: &Rules,
    prices: &[u64],
    pops: &mut [PopState],
    building: &mut BuildingState,
    definition: &BuildingType,
    building_index: usize,
    output: &[u64],
    away: &[u64],
    days: u64,
    owners: &[u64],
    locks: &contracts::PlaceEstateLocks,
    kept: &[u64],
    recipe_output: Option<&[u64]>,
    recipe_rates: Option<&[Option<ck_sim::exact_ratio::ExactRatio>]>,
    worked_days: Option<&BTreeMap<(u32, u32, String), u64>>,
    wages: &mut [u64],
) -> Result<PendingOverflow, DataError> {
    if pops.len() != building.employment.len()
        || pops.len() != owners.len()
        || output.len() != rules.goods.len()
        || building.stock.len() != rules.goods.len()
        || prices.len() != rules.goods.len()
        || wages.len() != rules.goods.len()
        || kept.len() != rules.goods.len()
        || (!away.is_empty() && away.len() != pops.len())
    {
        return Err(missing_data(
            "wages.payday".into(),
            "saved dimensions do not match",
        ));
    }
    let pools = building_job_pools(definition, building)?;
    let mut arrears = vec![0; pops.len()];
    let mut current = vec![0; pops.len()];
    let mut owner_wages = vec![0; pops.len()];
    let mut hired = 0_u64;
    for (index, employment) in building.employment.iter().enumerate() {
        let slot = u32::try_from(index)
            .map_err(|_| missing_data("wages.claim".into(), "pop slot exceeds u32"))?;
        let earned = if let Some(worked) = worked_days {
            daily_production::worked_pay(worked, &building.wage_offers, building_index, index, days)
        } else {
            let staffed = staffed_job_days(
                &pools,
                employment,
                days,
                away.get(index).copied().unwrap_or(0),
            )?;
            let jobs = pools
                .iter()
                .zip(staffed)
                .map(|(pool, staffed)| {
                    (
                        building.wage_offers.get(&pool.job.id).copied().unwrap_or(0),
                        staffed,
                    )
                })
                .collect::<Vec<_>>();
            wages::monthly_earnings(&jobs, days)
        }
        .ok_or_else(|| missing_data("wages.earnings".into(), "invalid or overflowing earnings"))?;
        if owners[index] > 0 {
            owner_wages[index] = earned;
        } else {
            arrears[index] = building.wage_arrears.get(&slot).copied().unwrap_or(0);
            current[index] = building
                .wage_current
                .get(&slot)
                .copied()
                .unwrap_or(0)
                .checked_add(earned)
                .ok_or_else(|| missing_data("wages.claim".into(), "claim overflow"))?;
            // The whole month's claim is a cost now; what stays unpaid is not charged again as arrears.
            hired = hired
                .checked_add(current[index])
                .ok_or_else(|| missing_data("wages.claim".into(), "claim overflow"))?;
        }
    }
    workshop_earnings::wages(building, hired)?;
    // What the homes ate by day was pay (CK-796).
    for (&slot, &drawn) in &building.workers_part.drawn {
        let claims = usize::try_from(slot)
            .ok()
            .and_then(|slot| arrears.get_mut(slot).zip(current.get_mut(slot)));
        if let Some((arrears, current)) = claims {
            less_drawn(drawn, arrears, current);
        }
    }
    building.workers_part.end_month();
    let mut output_lots = food_credit::output_lots(rules, recipe_rates, output, recipe_output)?;
    let mut output = output.to_vec();
    let mut overflow = Vec::new();
    let lots = payday_plan::Lots::of(rules, building, building_index, &output, locks)?;
    let payday = payday_plan::plan(rules, prices, lots, kept, &[arrears, current], owner_wages)?;
    for payment in payday.payments {
        book_payment(
            rules,
            prices,
            pops,
            building,
            &mut output,
            payment,
            building_index,
            &mut overflow,
            locks,
            owners,
            &mut output_lots,
            wages,
        )?;
    }
    let [arrears, current] = payday.owing;
    building.wage_arrears.clear();
    building.wage_current.clear();
    for (index, (old, new)) in arrears.into_iter().zip(current).enumerate() {
        let remaining = old
            .checked_add(new)
            .ok_or_else(|| missing_data("wages.claim".into(), "arrears overflow"))?;
        if remaining > 0 {
            let slot = u32::try_from(index)
                .map_err(|_| missing_data("wages.claim".into(), "pop slot exceeds u32"))?;
            building.wage_arrears.insert(slot, remaining);
        }
    }
    for (good, units) in output.into_iter().enumerate() {
        if units > 0 {
            let lots = food_credit::take_lots(&mut output_lots[good], units)
                .ok_or_else(|| missing_data("food.credit".into(), "output lots underflow"))?;
            overflow.push((
                building_index,
                good,
                lots.into_iter().map(|lot| (None, lot)).collect(),
            ));
        }
    }
    Ok(overflow)
}

pub(super) fn pop_wage_per_head(
    rules: &Rules,
    place: &PlaceState,
    pop_index: usize,
) -> Result<u64, DataError> {
    let workers = place.pops[pop_index].workers;
    if workers == 0 {
        return Ok(0);
    }
    let mut total = 0_u128;
    for (building, employment) in place
        .buildings
        .iter()
        .zip(&place.pops[pop_index].employment)
    {
        let definition = rules
            .buildings
            .iter()
            .find(|kind| kind.id == building.kind)
            .ok_or_else(|| {
                missing_data("movement.wage".to_owned(), "building definition missing")
            })?;
        for pool in building_job_pools(definition, building)? {
            let rate = if definition.methods.is_empty() {
                u128::from(building.posted_wage()) * u128::from(pool.job.wage_weight_pm) / 1000
            } else {
                u128::from(building.wage_offers.get(&pool.job.id).copied().unwrap_or(0))
            };
            total = total
                .checked_add(
                    u128::from(employment.jobs.get(&pool.job.id).copied().unwrap_or(0)) * rate,
                )
                .ok_or_else(|| missing_data("movement.wage".to_owned(), "wage total overflow"))?;
        }
    }
    u64::try_from(total / u128::from(workers))
        .map_err(|_| missing_data("movement.wage".to_owned(), "wage per head exceeds u64"))
}

/// The month's output and the carry that is left: `factors` multiplied together and the carry added, divided by `denominator`.
///
/// The product is worked in 128 bits when it fits and exactly in arbitrary size when it does not: the factor of twelve a level's
/// count brings may take a legal payday past 128 bits that the old units held, and what is paid and kept is the same.
pub(super) fn payday_division(
    factors: &[u128],
    carry: u128,
    denominator: u128,
) -> Option<(u128, u128)> {
    let narrow = factors
        .iter()
        .try_fold(1_u128, |total, factor| total.checked_mul(*factor))
        .and_then(|total| total.checked_add(carry));
    if let Some(numerator) = narrow {
        return Some((numerator / denominator, numerator % denominator));
    }
    let numerator = bigint::product(factors).add(&bigint::Big::new(carry));
    let (quotient, remainder) = numerator.divmod(&bigint::Big::new(denominator));
    Some((quotient.to_u128()?, remainder.to_u128()?))
}
