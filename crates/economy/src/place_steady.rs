//! Steady-cause expectations from a place's anonymous home census.

use crate::{
    DataError, PlaceState, Rules, missing_data,
    population::{Population, Sex, Stage},
};
use num_bigint::BigInt;
use num_rational::BigRational;

fn fail() -> DataError {
    missing_data(
        "deaths.steady".into(),
        "inconsistent home census or steady rules",
    )
}

fn condition_expectation(
    rules: &Rules,
    pop: &crate::PopState,
    cell: usize,
    stage: Stage,
    people: u64,
    cause: &str,
) -> Option<BigRational> {
    if cause == "scurvy" {
        let Some(conditions) = &pop.condition_states else {
            return Some(BigRational::from_integer(0.into()));
        };
        let Ok(index) = conditions
            .ids()
            .binary_search_by(|id| id.as_str().cmp("scurvy"))
        else {
            return Some(BigRational::from_integer(0.into()));
        };
        let row = conditions.cell(cell)?.states().nth(index)?;
        if row.len() != 2 || row[0].checked_add(row[1])? != people {
            return None;
        }
        return Some(BigRational::new(
            BigInt::from(row[1]) * rules.food_energy.scurvy_death_pm_month * 1000,
            30.into(),
        ));
    }
    let age = match stage {
        Stage::Infant => 0,
        Stage::Child => 1,
        Stage::Adult | Stage::Disabled => 2,
        Stage::Elder => 3,
    };
    let genetic = rules
        .steady_deaths
        .genetic_ppm
        .get(cause)
        .map(|rates| rates[age]);
    let environmental = rules
        .diseases
        .environmental
        .iter()
        .find(|row| row.id == cause)
        .map(|row| u32::from(row.death_pm_year) * 1000);
    let Some(rate) = genetic.or(environmental) else {
        return Some(BigRational::from_integer(0.into()));
    };
    let Some(conditions) = &pop.condition_states else {
        return Some(BigRational::from_integer(0.into()));
    };
    let id = if cause == "haemophilia" {
        "bleeder"
    } else {
        cause
    };
    let Ok(position) = conditions
        .ids()
        .binary_search_by(|name| name.as_str().cmp(id))
    else {
        return Some(BigRational::from_integer(0.into()));
    };
    let row = conditions.cell(cell)?.states().nth(position)?;
    if row.iter().try_fold(0_u64, |sum, &n| sum.checked_add(n))? != people {
        return None;
    }
    let affected = *row.get(if cause == "haemochromatosis" { 2 } else { 1 })?;
    Some(BigRational::new(BigInt::from(affected) * rate, 365.into()))
}

/// Compute exact steady-cause millionths for each pop and cell, in cause-table order.
/// Infectious and cold causes are zero and are supplied by their own steps.
///
/// # Errors
/// Rejects an inconsistent named or away census without modifying the place.
pub fn expectations(
    rules: &Rules,
    place: &PlaceState,
    named: &[Population],
) -> Result<Vec<[Vec<BigRational>; 10]>, DataError> {
    if named.len() != place.pops.len() {
        return Err(fail());
    }
    let mut result = Vec::with_capacity(named.len());
    for (pop_index, (pop, census)) in place.pops.iter().zip(named).enumerate() {
        let home = place
            .trade
            .anonymous_at_home(pop_index, &pop.cells, census)
            .ok_or_else(fail)?;
        let mut cells = std::array::from_fn(|_| {
            vec![BigRational::from_integer(0.into()); rules.causes.cause.len()]
        });
        for stage in [
            Stage::Infant,
            Stage::Child,
            Stage::Adult,
            Stage::Disabled,
            Stage::Elder,
        ] {
            for sex in [Sex::Man, Sex::Woman] {
                let index = crate::deaths::DeathPlans::index(sex, stage);
                let count = home.cell_count(sex, stage);
                for (cause_index, cause) in rules.causes.cause.iter().enumerate() {
                    if !matches!(
                        cause.id.as_str(),
                        "age" | "starvation" | "accident" | "suicide" | "homicide" | "abandonment"
                    ) {
                        cells[index][cause_index] =
                            condition_expectation(rules, pop, index, stage, count, &cause.id)
                                .ok_or_else(fail)?;
                        continue;
                    }
                    let rate = rules
                        .steady_deaths
                        .annual_ppm(
                            &cause.id,
                            sex,
                            stage,
                            &pop.cell_weights.cells[index],
                            &rules.weight,
                            pop.consumption.satisfaction,
                            pop.consumption.food_part_pm,
                        )
                        .ok_or_else(fail)?;
                    cells[index][cause_index] = rate * BigInt::from(count) / BigInt::from(365);
                }
            }
        }
        result.push(cells);
    }
    Ok(result)
}
