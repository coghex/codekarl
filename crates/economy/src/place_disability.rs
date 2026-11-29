//! Move an anonymous adult into the disabled stage.

use crate::{
    DataError, PlaceState, Rules, missing_data,
    place_deaths::CausePool,
    population::{EmploymentChoice, PersonCell, Population, Sex, Stage},
};

fn fail() -> DataError {
    missing_data(
        "disability.move".into(),
        "inconsistent home census or selected membership",
    )
}

/// Move an anonymous at-home adult, preserving condition memberships and releasing any job.
/// The optional cause fixes its selected condition state without advancing that allocation carry.
///
/// # Errors
/// Returns an error without changing the place when the person or any membership is unavailable.
pub fn move_adult(
    rules: &Rules,
    place: &mut PlaceState,
    pop_index: usize,
    named: &Population,
    sex: Sex,
    fixed: Option<CausePool<'_>>,
) -> Result<(), DataError> {
    move_inner(rules, place, pop_index, named, sex, fixed, None)
}

/// Disable an adult from a selected job without advancing employment allocation.
///
/// # Errors
/// Returns an error without changing the place if the job has no at-home worker.
pub fn move_adult_from_job(
    rules: &Rules,
    place: &mut PlaceState,
    pop_index: usize,
    named: &Population,
    sex: Sex,
    job: &EmploymentChoice,
) -> Result<(), DataError> {
    if !matches!(job, EmploymentChoice::Job { .. }) {
        return Err(fail());
    }
    move_inner(rules, place, pop_index, named, sex, None, Some(job))
}

fn move_inner(
    rules: &Rules,
    place: &mut PlaceState,
    pop_index: usize,
    named: &Population,
    sex: Sex,
    fixed: Option<CausePool<'_>>,
    fixed_job: Option<&EmploymentChoice>,
) -> Result<(), DataError> {
    let mut next = place.clone();
    let pop = next.pops.get(pop_index).ok_or_else(fail)?;
    let home = next
        .trade
        .anonymous_at_home(pop_index, &pop.cells, named)
        .ok_or_else(fail)?;
    let count = home.cell_count(sex, Stage::Adult);
    if count == 0 {
        return Err(fail());
    }
    let jobs = crate::place_ageing::rosters(rules, &next, pop_index).ok_or_else(fail)?;
    let sex_index = usize::from(sex == Sex::Woman);
    let employed = jobs[sex_index]
        .iter()
        .try_fold(0_u64, |sum, job| sum.checked_add(job.count))
        .ok_or_else(fail)?;
    let unemployed = count.checked_sub(employed).ok_or_else(fail)?;
    let allocation = &mut next.pops[pop_index].employment_allocations[sex_index];
    if !allocation.reconcile(&jobs[sex_index]) {
        return Err(fail());
    }
    let choice = if let Some(choice) = fixed_job {
        if !allocation.take_fixed(unemployed, &jobs[sex_index], choice) {
            return Err(fail());
        }
        choice.clone()
    } else {
        allocation
            .take(unemployed, &jobs[sex_index])
            .ok_or_else(fail)?
    };
    if let EmploymentChoice::Job { building, job } = choice {
        let building = usize::try_from(building).map_err(|_| fail())?;
        let employment = next
            .buildings
            .get_mut(building)
            .and_then(|b| b.employment.get_mut(pop_index))
            .ok_or_else(fail)?;
        if !employment.remove_sex_job(&job, sex, 1) {
            return Err(fail());
        }
        next.pops[pop_index].employment[building] = employment.clone();
    }
    let pop = &mut next.pops[pop_index];
    let from = crate::deaths::DeathPlans::index(sex, Stage::Adult);
    let to = crate::deaths::DeathPlans::index(sex, Stage::Disabled);
    let conditions = pop.condition_states.as_mut().ok_or_else(fail)?;
    let mut states = vec![None; conditions.ids().len()];
    if let Some(CausePool::Condition(id, state)) = fixed {
        let index = conditions
            .ids()
            .binary_search_by(|name| name.as_str().cmp(id))
            .map_err(|_| fail())?;
        states[index] = Some(state);
    }
    if !conditions.move_person(from, to, &states) {
        return Err(fail());
    }
    let disease = match fixed {
        Some(CausePool::Disease(id, membership)) => Some((id, membership)),
        _ => None,
    };
    if !pop.disease_state.move_person_fixed(from, to, disease) {
        return Err(fail());
    }
    let source_weight = pop.cell_weights.cells[from].clone();
    if !pop.cell_weights.cells[to].mix(
        pop.cells.cell_count(sex, Stage::Disabled),
        &source_weight,
        1,
    ) {
        return Err(fail());
    }
    if !pop.cells.move_person(
        PersonCell {
            sex,
            stage: Stage::Adult,
            childhood_mark: false,
        },
        PersonCell {
            sex,
            stage: Stage::Disabled,
            childhood_mark: false,
        },
    ) {
        return Err(fail());
    }
    pop.workers = pop.cells.workers();
    pop.dependents = pop.cells.dependents();
    *place = next;
    Ok(())
}

/// Mark one anonymous infant or child who became disabled, without moving their cell.
/// Existing marks remain single, and the joint PKU state is preserved.
///
/// # Errors
/// Returns an error without changing the place if the child or fixed membership is unavailable.
pub fn mark_child(
    place: &mut PlaceState,
    pop_index: usize,
    named: &Population,
    sex: Sex,
    stage: Stage,
    fixed: Option<CausePool<'_>>,
) -> Result<(), DataError> {
    if !matches!(stage, Stage::Infant | Stage::Child) {
        return Err(fail());
    }
    let mut next = place.clone();
    let pop = next.pops.get(pop_index).ok_or_else(fail)?;
    let home = next
        .trade
        .anonymous_at_home(pop_index, &pop.cells, named)
        .ok_or_else(fail)?;
    if home.cell_count(sex, stage) == 0 {
        return Err(fail());
    }
    let pop = &mut next.pops[pop_index];
    let cell = crate::deaths::DeathPlans::index(sex, stage);
    let conditions = pop.condition_states.as_mut().ok_or_else(fail)?;
    let pku = conditions
        .ids()
        .binary_search_by(|id| id.as_str().cmp("pku_mark"))
        .map_err(|_| fail())?;
    let mut fixed_states = vec![None; conditions.ids().len()];
    if let Some(CausePool::Condition(id, state)) = fixed {
        let index = conditions
            .ids()
            .binary_search_by(|name| name.as_str().cmp(id))
            .map_err(|_| fail())?;
        fixed_states[index] = Some(state);
    }
    let mut selected = conditions.take(cell, &fixed_states).ok_or_else(fail)?;
    let added = match selected[pku] {
        0 => {
            selected[pku] = 1;
            true
        }
        1 | 2 => false,
        _ => return Err(fail()),
    };
    if !conditions.put(cell, &selected) {
        return Err(fail());
    }
    let disease = match fixed {
        Some(CausePool::Disease(id, membership)) => Some((id, membership)),
        _ => None,
    };
    if !pop.disease_state.touch_person_fixed(cell, disease) {
        return Err(fail());
    }
    if added {
        let stages = if sex == Sex::Man {
            &mut pop.cells.men
        } else {
            &mut pop.cells.women
        };
        let mark = if stage == Stage::Infant {
            &mut stages.marked_infants
        } else {
            &mut stages.marked_children
        };
        *mark = mark.checked_add(1).ok_or_else(fail)?;
    }
    *place = next;
    Ok(())
}
