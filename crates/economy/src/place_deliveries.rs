//! Hourly deliveries for anonymous women at home.

use crate::{
    DataError, PlaceState, Rules, births,
    deaths::DeathPlans,
    missing_data,
    population::{Population, Sex, Stage},
};
use num_bigint::BigInt;
use num_rational::BigRational;
use std::collections::BTreeSet;

pub(crate) fn fail() -> DataError {
    missing_data(
        "births.hour".into(),
        "inconsistent delivery plan, census, or condition",
    )
}

const INHERITED: [&str; 7] = [
    "bleeder",
    "cystic_fibrosis",
    "g6pd_deficiency",
    "haemochromatosis",
    "phenylketonuria",
    "sickle_cell",
    "thalassaemia",
];

/// Accrue the next delivery hour and commit each due delivery atomically.
/// Named people and those away are excluded from the eligible mothers.
///
/// # Errors
/// Rejects inconsistent state, unavailable genetic rules, or counter overflow without mutation.
pub fn hour(rules: &Rules, place: &mut PlaceState, named: &[Population]) -> Result<(), DataError> {
    let mut next = place.clone();
    hour_in_place(rules, &mut next, named)?;
    *place = next;
    Ok(())
}

pub(crate) fn hour_in_place(
    rules: &Rules,
    place: &mut PlaceState,
    named: &[Population],
) -> Result<(), DataError> {
    if named.len() != place.pops.len() {
        return Err(fail());
    }
    let next = &mut *place;
    for (index, census) in named.iter().enumerate() {
        let mut plan = std::mem::take(&mut next.pops[index].delivery_plan);
        if !plan.accrue_hour() {
            return Err(fail());
        }
        loop {
            let pop = &next.pops[index];
            let home = next
                .trade
                .anonymous_at_home(index, &pop.cells, census)
                .ok_or_else(fail)?;
            let eligible = home
                .women
                .adults
                .checked_add(home.women.disabled)
                .ok_or_else(fail)?;
            if !plan.take_delivery(eligible > 0) {
                break;
            }
            let babies = plan.multiplicity();
            let weight =
                pop.cell_weights.cells[DeathPlans::index(Sex::Woman, Stage::Adult)].value();
            // Population weight can fall below zero. The hunger curve is already at its maximum there.
            let hunger = births::stillbirth_hunger(&BigRational::new(
                BigInt::from(weight.max(0)),
                1000.into(),
            ))
            .ok_or_else(fail)?;
            for _ in 0..babies {
                let sex = plan.baby_sex();
                let mut affected = BTreeSet::new();
                if !rules.genetics.is_empty() {
                    for id in INHERITED {
                        let rule = rules.genetics.mendelian().get(id).ok_or_else(fail)?;
                        let allele = *next.pops[index].genetics.carrier.get(id).ok_or_else(fail)?;
                        if plan
                            .genetic_affects(id, rule, allele, sex)
                            .ok_or_else(fail)?
                        {
                            affected.insert(id.to_owned());
                        }
                    }
                }
                let defect = plan.birth_defect(&hunger).ok_or_else(fail)?;
                if plan.stillborn(babies, &hunger).ok_or_else(fail)? {
                    if !births::commit_stillbirth(&mut next.pops[index], sex) {
                        return Err(fail());
                    }
                } else if !births::commit_newborn(&mut *next, index, sex, defect, &affected) {
                    return Err(fail());
                }
            }
            if plan.mother_dies(babies).ok_or_else(fail)? {
                let stage = plan
                    .maternal_stage(home.women.adults, home.women.disabled)
                    .ok_or_else(fail)?;
                crate::place_deaths::remove(
                    rules,
                    &mut *next,
                    index,
                    census,
                    Sex::Woman,
                    stage,
                    None,
                )?;
                let pop = &mut next.pops[index];
                if !pop.demography.death("childbirth", Sex::Woman) {
                    return Err(fail());
                }
                pop.demography.current.mothers_lost = pop
                    .demography
                    .current
                    .mothers_lost
                    .checked_add(1)
                    .ok_or_else(fail)?;
                pop.counters.current.deaths = pop
                    .counters
                    .current
                    .deaths
                    .checked_add(1)
                    .ok_or_else(fail)?;
                next.counters.current.deaths = next
                    .counters
                    .current
                    .deaths
                    .checked_add(1)
                    .ok_or_else(fail)?;
            }
        }
        next.pops[index].delivery_plan = plan;
    }
    Ok(())
}
