//! Exact daily disease factors, flow expectations and work share.

use super::{BigInt, DailyFlows, DiseaseCell, ExactRatio};

/// Working share in millionths from independently distributed sick conditions.
/// Each factor and successive product is rounded to the nearest millionth, halves up.
/// Returns none for an impossible affected count or a penalty above 1000 per-mille.
#[must_use]
pub fn work_share_ppm(adults: u64, conditions: &[(u64, u16)]) -> Option<u32> {
    let mut share = 1_000_000_u128;
    for &(affected, penalty_pm) in conditions {
        if affected > adults || penalty_pm > 1000 {
            return None;
        }
        if adults != 0 {
            let denominator = u128::from(adults);
            let loss = u128::from(affected) * u128::from(penalty_pm) * 1000;
            let numerator = denominator * 1_000_000 - loss;
            let factor = (numerator + denominator / 2) / denominator;
            share = (share * factor + 500_000) / 1_000_000;
        }
    }
    u32::try_from(share).ok()
}

/// Factors used to compute one cell's start-of-day disease expectations.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DailyFactors {
    /// Reproduction number divided by infection duration in days.
    pub beta: ExactRatio,
    /// This cell's susceptibility multiplier.
    pub susceptibility: ExactRatio,
    /// Combined season, crowding and cold multipliers.
    pub exposure: ExactRatio,
    /// Mean infection duration in days.
    pub duration: ExactRatio,
    /// Fatal share of those leaving infection, already including modifiers.
    pub fatal_share: ExactRatio,
    /// Immunity duration in days; none means no waning.
    pub wane_days: Option<ExactRatio>,
    /// Whether recovery confers immunity.
    pub immunity: bool,
}

/// Form one disease cell's exact daily factors from the authored row and snapshot.
/// Returns none for an invalid month, introduction, cold pressure or disease row.
#[must_use]
#[expect(
    clippy::too_many_arguments,
    reason = "The place and cell snapshot determine these factors."
)]
pub fn daily_factors(
    rules: &crate::disease_data::Diseases,
    row: &crate::disease_data::Disease,
    month: u8,
    sex: crate::population::Sex,
    stage: crate::population::Stage,
    weight_millionths: i64,
    introduction_ppm: u32,
    crowding_pm: u64,
    cold_day: &ExactRatio,
) -> Option<DailyFactors> {
    daily_factors_precise(
        rules,
        row,
        month,
        sex,
        stage,
        weight_millionths.saturating_mul(1000),
        introduction_ppm,
        crowding_pm,
        cold_day,
    )
}

/// Calculate factors with weight at the full billionth precision used by CK-458.
#[must_use]
#[expect(
    clippy::too_many_arguments,
    reason = "The place and cell snapshot determine these factors."
)]
pub fn daily_factors_precise(
    rules: &crate::disease_data::Diseases,
    row: &crate::disease_data::Disease,
    month: u8,
    sex: crate::population::Sex,
    stage: crate::population::Stage,
    weight_billionths: i64,
    introduction_ppm: u32,
    crowding_pm: u64,
    cold_day: &ExactRatio,
) -> Option<DailyFactors> {
    use crate::population::{Sex, Stage};
    let index = match stage {
        Stage::Infant => 0,
        Stage::Child => 1,
        Stage::Adult | Stage::Disabled => 2,
        Stage::Elder => 3,
    };
    if !(1..=12).contains(&month)
        || introduction_ppm > 1_000_000
        || cold_day < &ExactRatio::ZERO
        || row.duration_days_milli == 0
        || row.r0_milli == 0
        || row.introduction_max_pm > 1000
        || row.fatal_pm.iter().any(|&share| share > 1000)
        || !matches!(
            row.immunity.as_str(),
            "lifelong" | "none" | "waning" | "plague"
        )
        || (matches!(row.immunity.as_str(), "waning" | "plague") != (row.wane_days > 0))
    {
        return None;
    }
    let season = *rules
        .seasons
        .get(&row.season)?
        .months
        .get(usize::from(month - 1))?;
    let unit = ExactRatio::ONE;
    let crowding = (unit.clone()
        + ExactRatio::new(
            BigInt::from(row.crowding_level_pm) * (BigInt::from(crowding_pm) - 1000),
            1_000_000.into(),
        ))
    .max(ExactRatio::from_signed(1, 2));
    let cold = one_plus_scaled(cold_day, row.cold_level_pm);
    let shortfall =
        (BigInt::from(1_000_000_000) - BigInt::from(weight_billionths)).max(BigInt::from(0));
    let hunger = unit.clone()
        + ExactRatio::new(
            BigInt::from(row.hunger_level_pm) * shortfall,
            100_000_000_000_u64.into(),
        );
    let protection = unit.clone()
        - ExactRatio::from_signed(
            i128::from(u64::from(introduction_ppm) * u64::from(row.introduction_max_pm)),
            1_000_000_000,
        );
    let sex_factor = if sex == Sex::Woman {
        ExactRatio::from_signed(i128::from(row.women_factor_pm), 1000)
    } else {
        unit.clone()
    };
    let fatal_share = exact_fatal_share(row.fatal_pm[index], &hunger, &protection, &sex_factor);
    Some(DailyFactors {
        beta: ExactRatio::from_signed(
            i128::from(row.r0_milli),
            i128::from(row.duration_days_milli),
        ),
        susceptibility: ExactRatio::from_signed(i128::from(row.susceptibility_pm[index]), 1000),
        exposure: ExactRatio::from_signed(i128::from(season), 1000) * crowding * cold,
        duration: ExactRatio::from_signed(i128::from(row.duration_days_milli), 1000),
        fatal_share,
        wane_days: (row.wane_days != 0).then(|| ExactRatio::from(row.wane_days)),
        immunity: row.immunity != "none",
    })
}

// Form the sum before reduction; arbitrary-precision integers keep the full input range.
pub(super) fn one_plus_scaled(value: &ExactRatio, factor_pm: u16) -> ExactRatio {
    if let Some(result) = small_one_plus_scaled(value, factor_pm) {
        return result;
    }
    let denominator = value.denom() * BigInt::from(1000);
    ExactRatio::new(&denominator + value.numer() * factor_pm, denominator)
}

fn small_one_plus_scaled(value: &ExactRatio, factor_pm: u16) -> Option<ExactRatio> {
    let (n, d) = value.unsigned_parts()?;
    let denominator = d.checked_mul(1000)?;
    let numerator = n
        .checked_mul(u128::from(factor_pm))?
        .checked_add(denominator)?;
    Some(ExactRatio::from_unsigned(numerator, denominator))
}

// Combining the factors before reduction keeps the result exact while avoiding intermediate gcds.
pub(super) fn exact_fatal_share(
    fatal_pm: u16,
    hunger: &ExactRatio,
    protection: &ExactRatio,
    sex_factor: &ExactRatio,
) -> ExactRatio {
    ExactRatio::new(
        BigInt::from(fatal_pm) * hunger.numer() * protection.numer() * sex_factor.numer(),
        BigInt::from(1000) * hunger.denom() * protection.denom() * sex_factor.denom(),
    )
    .min(ExactRatio::ONE)
}

/// Compute flows and expected disease deaths from one start-of-day snapshot.
/// Returns none for negative factors, an invalid fatal share or zero duration.
#[must_use]
pub fn expectations(
    cell: &DiseaseCell,
    factors: &DailyFactors,
    effective_infected: &ExactRatio,
    place_people: u64,
) -> Option<(DailyFlows, ExactRatio)> {
    let zero = ExactRatio::ZERO;
    let one = ExactRatio::ONE;
    if factors.beta < zero
        || factors.susceptibility < zero
        || factors.exposure < zero
        || factors.duration <= zero
        || factors.fatal_share < zero
        || factors.fatal_share > one
        || effective_infected < &zero
        || factors.wane_days.as_ref().is_some_and(|days| days <= &zero)
    {
        return None;
    }
    let infection = if place_people == 0 || cell.susceptible == 0 || effective_infected.is_zero() {
        zero.clone()
    } else {
        ExactRatio::from(cell.susceptible)
            * &factors.susceptibility
            * &factors.beta
            * &factors.exposure
            * effective_infected
            / BigInt::from(place_people)
    };
    let (deaths, recoveries) = if cell.infected == 0 {
        (zero.clone(), zero.clone())
    } else {
        let exits = ExactRatio::from(cell.infected) / &factors.duration;
        (
            &exits * &factors.fatal_share,
            exits * (&one - &factors.fatal_share),
        )
    };
    let waning = if cell.immune == 0 {
        zero
    } else {
        factors
            .wane_days
            .as_ref()
            .map_or(zero, |days| ExactRatio::from(cell.immune) / days)
    };
    Some((
        DailyFlows {
            infections: infection,
            recoveries,
            waning,
            immunity: factors.immunity,
        },
        deaths,
    ))
}
