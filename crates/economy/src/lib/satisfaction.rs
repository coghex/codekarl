//! Satisfaction.

use super::{DataError, Good, PopState, PopType, Rules, missing_data, security, status};

/// Apply one saved signed drift step, preserving the fractional remainder.
///
/// # Errors
/// Returns an error when the arithmetic overflows.
pub fn drift_value(
    value: i64,
    target: i64,
    numerator: i64,
    denominator: i64,
    carry: &mut i64,
    minimum: i64,
    maximum: i64,
) -> Result<i64, DataError> {
    let difference = target - value;
    if *carry != 0 && difference.signum() != carry.signum() {
        *carry = 0;
    }
    let total = difference
        .checked_mul(numerator)
        .and_then(|step| step.checked_add(*carry))
        .ok_or_else(|| missing_data("needs.drift".to_owned(), "drift numerator overflow"))?;
    let step = total / denominator;
    *carry = total % denominator;
    Ok(value.saturating_add(step).clamp(minimum, maximum))
}

pub(super) fn curve_value(points: &[[i32; 2]], x: u64) -> Result<u64, DataError> {
    let x = i64::try_from(x)
        .map_err(|_| missing_data("curves.intake_food_days".to_owned(), "input exceeds i64"))?;
    curve_value_signed(points, x)
}

pub(super) fn curve_value_signed(points: &[[i32; 2]], x: i64) -> Result<u64, DataError> {
    let first = points
        .first()
        .ok_or_else(|| missing_data("curves.intake_food_days".to_owned(), "curve has no points"))?;
    if x <= i64::from(first[0]) {
        return u64::try_from(i64::from(first[1]).max(0)).map_err(|_| {
            missing_data(
                "curves.intake_food_days".to_owned(),
                "curve value exceeds u64",
            )
        });
    }
    for pair in points.windows(2) {
        let (x0, y0) = (i64::from(pair[0][0]), i64::from(pair[0][1]));
        let (x1, y1) = (i64::from(pair[1][0]), i64::from(pair[1][1]));
        if x <= x1 {
            let numerator = (x - x0).checked_mul(y1 - y0).ok_or_else(|| {
                missing_data(
                    "curves.intake_food_days".to_owned(),
                    "interpolation overflow",
                )
            })?;
            let value = y0 + numerator.div_euclid(x1 - x0);
            return u64::try_from(value.max(0)).map_err(|_| {
                missing_data(
                    "curves.intake_food_days".to_owned(),
                    "curve value exceeds u64",
                )
            });
        }
    }
    let last = points
        .last()
        .ok_or_else(|| missing_data("curves.intake_food_days".to_owned(), "curve has no points"))?;
    u64::try_from(i64::from(last[1]).max(0)).map_err(|_| {
        missing_data(
            "curves.intake_food_days".to_owned(),
            "curve value exceeds u64",
        )
    })
}

/// The satisfaction `pop` drifts toward on its present needs met: the baseline its monthly drift aims at, which the character screen's pop tab
/// shows as the equilibrium (CK-378). `None` when `rules` has no definition of the pop's kind.
#[must_use]
pub fn satisfaction_equilibrium(rules: &Rules, pop: &PopState) -> Option<i64> {
    let kind = rules
        .pop_types
        .iter()
        .find(|candidate| candidate.id == pop.kind)?;
    Some(satisfaction_adjusted(
        kind,
        [
            pop.consumption.necessities_pm,
            pop.consumption.niceties_pm,
            pop.consumption.luxuries_pm,
        ],
        pop.consumption.status.as_ref(),
        rules.status_pts,
        pop.consumption.security.as_ref(),
        rules.security_pts,
    ))
}

#[cfg(test)]
pub(super) fn satisfaction_baseline(pop: &PopType, needs: [u16; 3]) -> i64 {
    satisfaction_adjusted(pop, needs, None, 0, None, 0)
}

/// The satisfaction that needs, status and security lead to.
#[must_use]
pub fn satisfaction_adjusted(
    pop: &PopType,
    needs: [u16; 3],
    status: Option<&status::Snapshot>,
    status_points: u16,
    security: Option<&security::Snapshot>,
    security_points: u16,
) -> i64 {
    let n_gap = i64::from(pop.necessities_expectation_pm) - i64::from(needs[0]);
    let w_gap = i64::from(pop.niceties_expectation_pm) - i64::from(needs[1]);
    let l_gap = i64::from(needs[2]) - i64::from(pop.luxuries_expectation_pm);
    let mut baseline = -10 * n_gap.max(0) / 100 - 3 * w_gap.max(0) / 100
        + 2 * (-w_gap).max(0) / 100
        + 3 * l_gap.max(0) / 100;
    if needs[0] < 500 {
        baseline -= 20;
    }
    if l_gap >= 200 {
        baseline += 10;
    }
    if let Some(status) = status {
        baseline -= i64::from(status_points)
            * i64::from(status.wanted_pm.saturating_sub(status.status_pm))
            / 1000;
    }
    if let Some(security) = security {
        baseline -= i64::from(security_points)
            * i64::from(security.wanted_pm.saturating_sub(security.security_pm))
            / 1000;
    }
    baseline.clamp(-100, 100)
}

/// Divide `total` over the amounts held, in proportion to them.
///
/// # Errors
/// Returns an error when `total` is more than is held, or a number overflows.
pub fn apportion_food(total: u128, monastery: &[u128]) -> Result<Vec<u128>, DataError> {
    let sum = monastery
        .iter()
        .try_fold(0_u128, |sum, amount| sum.checked_add(*amount))
        .ok_or_else(|| missing_data("eating.apportionment".to_owned(), "held food sum overflow"))?;
    if total == 0 || sum == 0 {
        return Ok(vec![0; monastery.len()]);
    }
    if total > sum {
        return Err(missing_data(
            "eating.apportionment".to_owned(),
            "intake exceeds held food",
        ));
    }
    let mut result = Vec::with_capacity(monastery.len());
    let mut remainders = Vec::with_capacity(monastery.len());
    let mut apportioned = 0_u128;
    for (index, amount) in monastery.iter().enumerate() {
        let numerator = total.checked_mul(*amount).ok_or_else(|| {
            missing_data(
                "eating.apportionment".to_owned(),
                "share numerator overflow",
            )
        })?;
        let share = numerator / sum;
        apportioned += share;
        result.push(share);
        remainders.push((numerator % sum, index));
    }
    remainders.sort_by(|left, right| right.0.cmp(&left.0).then(left.1.cmp(&right.1)));
    let remaining = usize::try_from(total - apportioned)
        .map_err(|_| missing_data("eating.apportionment".to_owned(), "remainder exceeds usize"))?;
    for (_, index) in remainders.into_iter().take(remaining) {
        result[index] += 1;
    }
    if result.iter().sum::<u128>() != total
        || result
            .iter()
            .zip(monastery)
            .any(|(share, held)| share > held)
    {
        return Err(missing_data(
            "eating.apportionment".to_owned(),
            "apportionment failed conservation",
        ));
    }
    Ok(result)
}

/// Credits a home with what the use of a good is worth to it.
///
/// # Errors
/// Returns an error for a state that does not fit the rules, or if an amount does not fit.
pub fn credit_benefits(pop: &mut PopState, good: &Good, units: u64) -> Result<(), DataError> {
    for (balance, value, tier) in [
        (
            &mut pop.consumption.necessities_centi,
            good.necessities_centi,
            "necessities",
        ),
        (
            &mut pop.consumption.niceties_centi,
            good.niceties_centi,
            "niceties",
        ),
        (
            &mut pop.consumption.luxuries_centi,
            good.luxuries_centi,
            "luxuries",
        ),
    ] {
        let amount = units
            .checked_mul(u64::from(value))
            .ok_or_else(|| missing_data(format!("eating.{tier}"), "benefit value overflow"))?;
        *balance = balance
            .checked_add(amount)
            .ok_or_else(|| missing_data(format!("eating.{tier}"), "benefit balance overflow"))?;
    }
    Ok(())
}
