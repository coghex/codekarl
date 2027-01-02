//! Noon death plans and the live pools to which their credits apply.

pub(crate) use crate::death_risks::PopEligibilityPlan;
pub(crate) use crate::death_risks::RulesEligibilityTable;
pub use crate::death_risks::eligible_counts;
pub(crate) use crate::death_risks::fail;
pub use crate::death_risks::plan;
use crate::{
    DataError, PlaceState, Rules,
    deaths::{DayPlan, DeathPlans, Ledger},
    population::{Population, Sex, Stage},
};
use ck_sim::exact_ratio::ExactRatio;
/// Accrue one hour and remove due people from their live cause pools atomically.
/// `cold` contains exact millionths per pop and cell for this hour.
///
/// # Errors
/// Rejects invalid plans, pools, cold values, or counter overflow without mutation.
pub fn hour(
    rules: &Rules,
    place: &mut PlaceState,
    named: &[Population],
    cold: &[[ExactRatio; 10]],
) -> Result<(), DataError> {
    let mut next = place.clone();
    hour_in_place(rules, &mut next, named, cold, None)?;
    *place = next;
    Ok(())
}

pub(crate) fn hour_in_place(
    rules: &Rules,
    place: &mut PlaceState,
    named: &[Population],
    cold: &[[ExactRatio; 10]],
    mut book: Option<&mut crate::contracts::ContractBook>,
) -> Result<(), DataError> {
    if named.len() != place.pops.len() || cold.len() != named.len() {
        return Err(fail());
    }
    let cold_index = rules
        .causes
        .cause
        .iter()
        .position(|c| c.id == "cold")
        .ok_or_else(fail)?;
    let next = &mut *place;
    for (pop_index, census) in named.iter().enumerate() {
        for stage in [
            Stage::Infant,
            Stage::Child,
            Stage::Adult,
            Stage::Disabled,
            Stage::Elder,
        ] {
            for sex in [Sex::Man, Sex::Woman] {
                let cell = DeathPlans::index(sex, stage);
                let mut plan = next.pops[pop_index].death_plans.cells[cell]
                    .take()
                    .ok_or_else(fail)?;
                if !plan.hour(&rules.causes, cold_index, &cold[pop_index][cell]) {
                    return Err(fail());
                }
                loop {
                    let counts = eligible_counts(rules, &*next, pop_index, census, sex, stage)?;
                    let allowed = counts.iter().map(|&n| n > 0).collect::<Vec<_>>();
                    let Some(index) = plan.take(&rules.causes, &allowed) else {
                        break;
                    };
                    let cause = &rules.causes.cause[index];
                    let fixed = match cause.category.as_str() {
                        "infectious" => Some(match cause.id.as_str() {
                            "plague_bubonic" => {
                                crate::place_deaths::CausePool::Disease("plague", 1)
                            }
                            "plague_pneumonic" => {
                                crate::place_deaths::CausePool::Disease("plague", 2)
                            }
                            id => crate::place_deaths::CausePool::Disease(id, 1),
                        }),
                        "genetic" | "environmental" => Some(match cause.id.as_str() {
                            "haemophilia" => {
                                crate::place_deaths::CausePool::Condition("bleeder", 1)
                            }
                            "haemochromatosis" => {
                                crate::place_deaths::CausePool::Condition("haemochromatosis", 2)
                            }
                            "phenylketonuria" => crate::place_deaths::CausePool::Condition(
                                "pku_mark",
                                if matches!(stage, Stage::Infant | Stage::Child) {
                                    2
                                } else {
                                    3
                                },
                            ),
                            id => crate::place_deaths::CausePool::Condition(id, 1),
                        }),
                        _ => None,
                    };
                    if let Some(book) = book.as_deref_mut() {
                        crate::place_deaths::remove_with_estates(
                            rules, &mut *next, pop_index, census, sex, stage, fixed, book,
                        )?;
                    } else {
                        crate::place_deaths::remove(
                            rules, &mut *next, pop_index, census, sex, stage, fixed,
                        )?;
                    }
                    if !next.pops[pop_index].demography.death(&cause.id, sex) {
                        return Err(fail());
                    }
                    if cause.id == "homicide" && !next.security.violence.record_homicide() {
                        return Err(fail());
                    }
                    next.pops[pop_index].counters.current.deaths = next.pops[pop_index]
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
                next.pops[pop_index].death_plans.cells[cell] = Some(plan);
            }
        }
    }
    Ok(())
}
/// Create zero-expectation plans at an opening hour, preserving morning cold accrual until noon.
///
/// # Errors
/// Rejects malformed cause data, clock hour, or an already-started plan atomically.
pub fn opening(rules: &Rules, place: &mut PlaceState, clock_hour: u8) -> Result<(), DataError> {
    if clock_hour >= 24 || !rules.causes.cause.iter().any(|cause| cause.id == "cold") {
        return Err(fail());
    }
    let mut next = place.clone();
    for pop in &mut next.pops {
        opening_pop(rules, pop, clock_hour)?;
    }
    *place = next;
    Ok(())
}

/// Create zero-expectation plans for one newly created pop at an hour boundary.
///
/// # Errors
/// Rejects malformed cause data, clock hour, or an already-started plan without mutation.
pub fn opening_pop(
    rules: &Rules,
    pop: &mut crate::PopState,
    clock_hour: u8,
) -> Result<(), DataError> {
    if clock_hour >= 24 {
        return Err(fail());
    }
    let cold = rules
        .causes
        .cause
        .iter()
        .position(|c| c.id == "cold")
        .ok_or_else(fail)?;
    let zero = ExactRatio::ZERO;
    let mut next = pop.clone();
    for slot in &mut next.death_plans.cells {
        if slot.is_some() {
            return Err(fail());
        }
        let mut plan = DayPlan::new(
            Ledger::new(rules.causes.cause.len()),
            vec![zero.clone(); rules.causes.cause.len()],
            &rules.causes,
        )
        .ok_or_else(fail)?;
        for _ in 0..((clock_hour + 12) % 24) {
            if !plan.hour(&rules.causes, cold, &zero) {
                return Err(fail());
            }
        }
        *slot = Some(plan);
    }
    *pop = next;
    Ok(())
}
/// Apply one hour's protected cold exposure and the death carry together.
///
/// # Errors
/// Rejects invalid inputs or state without modifying the place.
pub fn hour_at_temperature(
    rules: &Rules,
    place: &mut PlaceState,
    named: &[Population],
    temperature_tenths: i64,
) -> Result<(), DataError> {
    let mut next = place.clone();
    hour_at_temperature_in_place(rules, &mut next, named, temperature_tenths, None)?;
    *place = next;
    Ok(())
}

pub(crate) fn hour_at_temperature_in_place(
    rules: &Rules,
    place: &mut PlaceState,
    named: &[Population],
    temperature_tenths: i64,
    book: Option<&mut crate::contracts::ContractBook>,
) -> Result<(), DataError> {
    if named.len() != place.pops.len() {
        return Err(fail());
    }
    let next = &mut *place;
    let mut cold = Vec::with_capacity(named.len());
    for (index, census) in named.iter().enumerate() {
        let pop = &next.pops[index];
        let home = next
            .trade
            .anonymous_at_home(index, &pop.cells, census)
            .ok_or_else(fail)?;
        let clothing = pop.clothing_state.condition_pm;
        let pressure = next.pops[index]
            .cold_state
            .hour(&rules.cold, temperature_tenths, clothing)
            .ok_or_else(fail)?;
        let mut amounts = std::array::from_fn(|_| ExactRatio::ZERO);
        for stage in [
            Stage::Infant,
            Stage::Child,
            Stage::Adult,
            Stage::Disabled,
            Stage::Elder,
        ] {
            for sex in [Sex::Man, Sex::Woman] {
                let cell = DeathPlans::index(sex, stage);
                amounts[cell] = crate::cold::expected_deaths(
                    &rules.cold,
                    home.cell_count(sex, stage),
                    stage,
                    &pressure,
                    clothing,
                )
                .ok_or_else(fail)?
                    * ExactRatio::from(1_000_000_u64);
            }
        }
        cold.push(amounts);
    }
    hour_in_place(rules, &mut *next, named, &cold, book)?;
    Ok(())
}
