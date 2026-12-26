//! Noon death plans and the live pools to which their credits apply.

use crate::{
    DataError, PlaceState, Rules,
    deaths::{DayPlan, DeathPlans, Ledger},
    missing_data,
    place_disease::CellPlan,
    population::{Population, Sex, Stage},
};
use num_bigint::BigInt;

pub(crate) fn fail() -> DataError {
    missing_data(
        "deaths.plan".into(),
        "inconsistent census, pool, or daily plan",
    )
}

/// Live eligible counts in cause-table order for one anonymous home cell.
///
/// # Errors
/// Rejects an inconsistent census or condition roster.
pub fn eligible_counts(
    rules: &Rules,
    place: &PlaceState,
    pop_index: usize,
    named: &Population,
    sex: Sex,
    stage: Stage,
) -> Result<Vec<u64>, DataError> {
    let pop = place.pops.get(pop_index).ok_or_else(fail)?;
    let home = place
        .trade
        .anonymous_at_home(pop_index, &pop.cells, named)
        .ok_or_else(fail)?;
    eligible_counts_for_home(rules, pop, &home, sex, stage)
}

// The caller may reuse the same validated home census while the place is immutable.
pub(crate) fn eligible_counts_for_home(
    rules: &Rules,
    pop: &crate::PopState,
    home: &Population,
    sex: Sex,
    stage: Stage,
) -> Result<Vec<u64>, DataError> {
    let people = home.cell_count(sex, stage);
    let cell = DeathPlans::index(sex, stage);
    rules
        .causes
        .cause
        .iter()
        .map(|cause| match cause.category.as_str() {
            "infectious" => {
                if cause.id == "plague_bubonic" || cause.id == "plague_pneumonic" {
                    let p = &pop.disease_state.plague[cell];
                    if [p.susceptible, p.bubonic, p.pneumonic, p.immune]
                        .into_iter()
                        .try_fold(0_u64, u64::checked_add)
                        != Some(people)
                    {
                        return Err(fail());
                    }
                    Ok(if cause.id == "plague_bubonic" {
                        p.bubonic
                    } else {
                        p.pneumonic
                    })
                } else if let Some(track) = pop.disease_state.diseases.get(&cause.id) {
                    let d = &track.cells[cell];
                    if [d.susceptible, d.infected, d.immune]
                        .into_iter()
                        .try_fold(0_u64, u64::checked_add)
                        != Some(people)
                    {
                        return Err(fail());
                    }
                    Ok(d.infected)
                } else {
                    Ok(0)
                }
            }
            "genetic" | "environmental" => {
                let id = match cause.id.as_str() {
                    "haemophilia" => "bleeder",
                    "phenylketonuria" => "pku_mark",
                    id => id,
                };
                let Some(conditions) = &pop.condition_states else {
                    return Ok(0);
                };
                let Ok(pos) = conditions.ids().binary_search_by(|s| s.as_str().cmp(id)) else {
                    return Ok(0);
                };
                let states = conditions
                    .cell(cell)
                    .ok_or_else(fail)?
                    .states()
                    .nth(pos)
                    .ok_or_else(fail)?;
                if states.iter().try_fold(0_u64, |sum, &n| sum.checked_add(n)) != Some(people) {
                    return Err(fail());
                }
                if id == "pku_mark" {
                    states
                        .get(2)
                        .and_then(|a| states.get(3).and_then(|b| a.checked_add(*b)))
                        .ok_or_else(fail)
                } else {
                    states
                        .get(if id == "haemochromatosis" { 2 } else { 1 })
                        .copied()
                        .ok_or_else(fail)
                }
            }
            "childbirth" | "work" => Ok(0),
            _ => Ok(people),
        })
        .collect()
}

/// Validates the same disease and condition pool invariants as [`eligible_counts_for_home`]
/// without allocating a per-cause count vector.
pub(crate) fn validate_eligible_home(
    rules: &Rules,
    pop: &crate::PopState,
    home: &Population,
    sex: Sex,
    stage: Stage,
) -> Result<(), DataError> {
    let people = home.cell_count(sex, stage);
    let cell = DeathPlans::index(sex, stage);
    for cause in &rules.causes.cause {
        match cause.category.as_str() {
            "infectious" => {
                if cause.id == "plague_bubonic" || cause.id == "plague_pneumonic" {
                    let p = &pop.disease_state.plague[cell];
                    if [p.susceptible, p.bubonic, p.pneumonic, p.immune]
                        .into_iter()
                        .try_fold(0_u64, u64::checked_add)
                        != Some(people)
                    {
                        return Err(fail());
                    }
                } else if let Some(track) = pop.disease_state.diseases.get(&cause.id) {
                    let d = &track.cells[cell];
                    if [d.susceptible, d.infected, d.immune]
                        .into_iter()
                        .try_fold(0_u64, u64::checked_add)
                        != Some(people)
                    {
                        return Err(fail());
                    }
                }
            }
            "genetic" | "environmental" => {
                let id = match cause.id.as_str() {
                    "haemophilia" => "bleeder",
                    "phenylketonuria" => "pku_mark",
                    id => id,
                };
                let Some(conditions) = &pop.condition_states else {
                    continue;
                };
                let Ok(pos) = conditions.ids().binary_search_by(|s| s.as_str().cmp(id)) else {
                    continue;
                };
                let states = conditions
                    .cell(cell)
                    .ok_or_else(fail)?
                    .states()
                    .nth(pos)
                    .ok_or_else(fail)?;
                if states.iter().try_fold(0_u64, |sum, &n| sum.checked_add(n)) != Some(people) {
                    return Err(fail());
                }
                if id == "pku_mark" {
                    states
                        .get(2)
                        .and_then(|a| states.get(3).and_then(|b| a.checked_add(*b)))
                        .ok_or_else(fail)?;
                } else {
                    states
                        .get(if id == "haemochromatosis" { 2 } else { 1 })
                        .ok_or_else(fail)?;
                }
            }
            _ => {}
        }
    }
    Ok(())
}

/// Replace all noon plans atomically, retaining and capping signed prior credits.
/// Disease deaths are exact people from the pre-transition snapshot.
///
/// # Errors
/// Rejects malformed expectations, rosters, or an unfinished prior plan.
pub fn plan(
    rules: &Rules,
    place: &mut PlaceState,
    named: &[Population],
    diseases: &[CellPlan],
) -> Result<(), DataError> {
    let mut expected = crate::place_steady::expectations(rules, place, named)?;
    for disease in diseases {
        let cause = rules
            .causes
            .cause
            .iter()
            .position(|c| c.id == disease.disease && c.category == "infectious")
            .ok_or_else(fail)?;
        let amount = expected
            .get_mut(disease.pop)
            .and_then(|p| p.get_mut(disease.cell))
            .and_then(|c| c.get_mut(cause))
            .ok_or_else(fail)?;
        *amount += &disease.deaths * BigInt::from(1_000_000);
    }
    for (pop_index, cells) in expected.iter_mut().enumerate() {
        let pop = place.pops.get(pop_index).ok_or_else(fail)?;
        for causes in cells.iter_mut() {
            for (amount, cause) in causes.iter_mut().zip(&rules.causes.cause) {
                *amount *= ck_sim::exact_ratio::ExactRatio::new(
                    crate::food_energy::vulnerability(
                        &rules.food_energy,
                        &cause.id,
                        &pop.consumption.nutrients,
                    )
                    .ok_or_else(fail)?
                    .into(),
                    1_000_000.into(),
                );
            }
        }
    }
    let mut next = place.clone();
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
                let eligible = eligible_counts(rules, &next, pop_index, census, sex, stage)?;
                let previous = next.pops[pop_index].death_plans.cells[cell].take();
                let ledger = if let Some(previous) = previous {
                    previous.finish(&rules.causes, &eligible).ok_or_else(fail)?
                } else {
                    Ledger::new(rules.causes.cause.len())
                };
                next.pops[pop_index].death_plans.cells[cell] = Some(
                    DayPlan::new(ledger, expected[pop_index][cell].clone(), &rules.causes)
                        .ok_or_else(fail)?,
                );
            }
        }
    }
    *place = next;
    Ok(())
}
/// Accrue one hour and remove due people from their live cause pools atomically.
/// `cold` contains exact millionths per pop and cell for this hour.
///
/// # Errors
/// Rejects invalid plans, pools, cold values, or counter overflow without mutation.
pub fn hour(
    rules: &Rules,
    place: &mut PlaceState,
    named: &[Population],
    cold: &[[ck_sim::exact_ratio::ExactRatio; 10]],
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
    cold: &[[ck_sim::exact_ratio::ExactRatio; 10]],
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
    let zero = ck_sim::exact_ratio::ExactRatio::ZERO;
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
        let mut amounts = std::array::from_fn(|_| ck_sim::exact_ratio::ExactRatio::ZERO);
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
                    * BigInt::from(1_000_000);
            }
        }
        cold.push(amounts);
    }
    hour_in_place(rules, &mut *next, named, &cold, book)?;
    Ok(())
}
