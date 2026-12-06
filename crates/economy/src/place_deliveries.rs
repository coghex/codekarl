//! Hourly deliveries for anonymous women at home.

use crate::{
    DataError, PlaceState, Rules, births,
    deaths::DeathPlans,
    missing_data,
    population::{Population, Sex},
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
    hour_in_place(rules, &mut next, named, None)?;
    *place = next;
    Ok(())
}

#[expect(
    clippy::too_many_lines,
    reason = "The delivery step keeps maternal selection and all outcomes together."
)]
pub(crate) fn hour_in_place(
    rules: &Rules,
    place: &mut PlaceState,
    named: &[Population],
    mut book: Option<&mut crate::contracts::ContractBook>,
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
            let stage = plan
                .maternal_stage(home.women.adults, home.women.disabled)
                .ok_or_else(fail)?;
            let cell = DeathPlans::index(Sex::Woman, stage);
            let mark_counts = pop.condition_states.as_ref().and_then(|conditions| {
                let pos = conditions
                    .ids()
                    .binary_search_by(|id| id.as_str().cmp("pelvis_mark"))
                    .ok()?;
                let row = conditions.cell(cell)?.states().nth(pos)?;
                (row.len() == 2).then_some([row[0], row[1]])
            });
            let marked = if let Some([unmarked, marked]) = mark_counts {
                plan.maternal_mark(unmarked, marked).ok_or_else(fail)?
            } else {
                false
            };
            let babies = plan.multiplicity();
            let weight = pop.cell_weights.cells[DeathPlans::index(Sex::Woman, stage)]
                .exact_value()
                .max(BigRational::from_integer(0.into()));
            let hunger =
                births::stillbirth_hunger(&(weight / BigInt::from(1000))).ok_or_else(fail)?;
            let (maternal_factor, stillbirth_factor, iodine_chance) =
                crate::food_energy::delivery_effects(
                    &rules.food_energy,
                    &pop.consumption.nutrients[cell],
                    marked,
                )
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
                let iodine_defect = plan.iodine_defect(&iodine_chance).ok_or_else(fail)?;
                let defect = defect || iodine_defect;
                if plan
                    .stillborn(babies, &(&hunger * &stillbirth_factor))
                    .ok_or_else(fail)?
                {
                    if !births::commit_stillbirth(&mut next.pops[index], sex) {
                        return Err(fail());
                    }
                } else if !births::commit_newborn_with_mother(
                    &mut *next, index, sex, defect, &affected, stage,
                ) {
                    return Err(fail());
                }
            }
            if plan
                .mother_dies_with_factor(babies, &maternal_factor)
                .ok_or_else(fail)?
            {
                let fixed = mark_counts.map(|_| {
                    crate::place_deaths::CausePool::Condition("pelvis_mark", usize::from(marked))
                });
                if let Some(book) = book.as_deref_mut() {
                    crate::place_deaths::remove_with_estates(
                        rules,
                        &mut *next,
                        index,
                        census,
                        Sex::Woman,
                        stage,
                        fixed,
                        book,
                    )?;
                } else {
                    crate::place_deaths::remove(
                        rules,
                        &mut *next,
                        index,
                        census,
                        Sex::Woman,
                        stage,
                        fixed,
                    )?;
                }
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
