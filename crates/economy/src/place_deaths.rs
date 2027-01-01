//! Atomic removal of an anonymous person from a place.

use crate::{
    DataError, PlaceState, Rules, missing_data,
    population::{EmploymentChoice, PersonCell, Population, Sex, Stage},
};

fn fail() -> DataError {
    missing_data(
        "death.remove".into(),
        "inconsistent home census or selected membership",
    )
}

/// What a pop was owed for work when it died out, kept so that a staged death can put it back.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct LapsedWork {
    /// Building index with the arrears, the current claim and the worth drawn that it held.
    claims: Vec<(usize, [Option<u64>; 3])>,
    /// Worked-day rows, by building, pop slot and job.
    worked_days: Vec<((u32, u32, String), u64)>,
    /// The part of a load of night soil that no one is left to finish (CK-875).
    night_soil_kcal: u64,
}

/// What a building owes for work and what has been drawn of it (CK-796), by pop slot.
fn claims_of(
    building: &mut crate::BuildingState,
) -> [&mut std::collections::BTreeMap<u32, u64>; 3] {
    [
        &mut building.wage_arrears,
        &mut building.wage_current,
        &mut building.workers_part.drawn,
    ]
}

impl LapsedWork {
    /// Remove everything a place owes for work to a pop that has died out. A claim or worked day left behind would make the next
    /// payday pay a pop with no people; the employers keep the goods instead.
    pub(crate) fn clear(place: &mut PlaceState, pop_index: usize) -> Self {
        let mut lapsed = Self::default();
        if let Some(pop) = place.pops.get_mut(pop_index) {
            lapsed.night_soil_kcal = std::mem::take(&mut pop.consumption.night_soil_kcal);
        }
        // Claims and worked days are keyed by `u32`, so a slot past it has none.
        let Ok(slot) = u32::try_from(pop_index) else {
            return lapsed;
        };
        for (index, building) in place.buildings.iter_mut().enumerate() {
            let claims = claims_of(building).map(|claims| claims.remove(&slot));
            if claims.iter().any(Option::is_some) {
                lapsed.claims.push((index, claims));
            }
        }
        place.trade.worked_days_millionths.retain(|key, days| {
            let kept = key.1 != slot;
            if !kept {
                lapsed.worked_days.push((key.clone(), *days));
            }
            kept
        });
        lapsed
    }

    /// Put back exactly what [`clear`](Self::clear) removed from the pop.
    pub(crate) fn restore(&self, place: &mut PlaceState, pop_index: usize) {
        if self.night_soil_kcal > 0
            && let Some(pop) = place.pops.get_mut(pop_index)
        {
            pop.consumption.night_soil_kcal = self.night_soil_kcal;
        }
        let Ok(slot) = u32::try_from(pop_index) else {
            return;
        };
        for (index, amounts) in &self.claims {
            if let Some(building) = place.buildings.get_mut(*index) {
                for (claims, amount) in claims_of(building).into_iter().zip(amounts) {
                    if let Some(amount) = amount {
                        claims.insert(slot, *amount);
                    }
                }
            }
        }
        place
            .trade
            .worked_days_millionths
            .extend(self.worked_days.iter().cloned());
    }
}

/// A cause's eligible condition membership.
#[derive(Clone, Copy, Debug)]
pub enum CausePool<'a> {
    /// An infectious condition and its exclusive state.
    Disease(&'a str, usize),
    /// A genetic or environmental condition and its exact affected state.
    Condition(&'a str, usize),
}

/// Remove a person at home, optionally fixing the cause's condition membership.
/// Employment and all condition memberships are settled with the person, and a pop's last
/// death ends what it is owed for work and every building's record of it as an owner, and
/// settles who owns the place's buildings.
/// The caller records the cause and counters after this operation succeeds.
///
/// # Errors
/// Returns an error without changing the place if the person or any roster is unavailable.
pub fn remove(
    rules: &Rules,
    place: &mut PlaceState,
    pop_index: usize,
    named: &Population,
    sex: Sex,
    stage: Stage,
    fixed: Option<CausePool<'_>>,
) -> Result<(), DataError> {
    remove_inner(
        rules, place, pop_index, named, sex, stage, fixed, None, None,
    )
}

/// Takes the dead out of a place, with what they leave.
///
/// # Errors
/// Returns an error for a place that does not fit the rules.
#[expect(
    clippy::too_many_arguments,
    reason = "The event and optional saved estate book are passed together."
)]
pub fn remove_with_estates(
    rules: &Rules,
    place: &mut PlaceState,
    pop_index: usize,
    named: &Population,
    sex: Sex,
    stage: Stage,
    fixed: Option<CausePool<'_>>,
    book: &mut crate::contracts::ContractBook,
) -> Result<(), DataError> {
    remove_inner(
        rules,
        place,
        pop_index,
        named,
        sex,
        stage,
        fixed,
        None,
        Some(book),
    )
}

/// Remove an adult selected from a particular job without advancing employment allocation.
///
/// # Errors
/// Returns an error without changing the place if that at-home job has no eligible worker.
pub fn remove_from_job(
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
    remove_inner(
        rules,
        place,
        pop_index,
        named,
        sex,
        Stage::Adult,
        None,
        Some(job),
        None,
    )
}

pub(crate) fn remove_from_job_with_estates(
    rules: &Rules,
    place: &mut PlaceState,
    pop_index: usize,
    named: &Population,
    sex: Sex,
    job: &EmploymentChoice,
    book: &mut crate::contracts::ContractBook,
) -> Result<(), DataError> {
    if !matches!(job, EmploymentChoice::Job { .. }) {
        return Err(fail());
    }
    remove_inner(
        rules,
        place,
        pop_index,
        named,
        sex,
        Stage::Adult,
        None,
        Some(job),
        Some(book),
    )
}

#[expect(
    clippy::too_many_arguments,
    clippy::too_many_lines,
    reason = "The person, optional cause and optional job define the event, and all it settles is one staged step."
)]
fn remove_inner(
    rules: &Rules,
    place: &mut PlaceState,
    pop_index: usize,
    named: &Population,
    sex: Sex,
    stage: Stage,
    fixed: Option<CausePool<'_>>,
    fixed_job: Option<&EmploymentChoice>,
    book: Option<&mut crate::contracts::ContractBook>,
) -> Result<(), DataError> {
    let mut next = place.clone();
    let pop = next.pops.get(pop_index).ok_or_else(fail)?;
    let last_person = pop.workers.checked_add(pop.dependents) == Some(1);
    let mut staged_book = if last_person {
        book.as_deref().cloned()
    } else {
        None
    };
    if let Some(book) = &mut staged_book {
        crate::trade_data::end_unstarted_jobs(rules, &mut next, pop_index)?;
        book.capture_estate(&next, pop_index).map_err(|_| fail())?;
    }
    let home = next
        .trade
        .anonymous_at_home(pop_index, &next.pops[pop_index].cells, named)
        .ok_or_else(fail)?;
    if home.cell_count(sex, stage) == 0 {
        return Err(fail());
    }
    if let Some(book) = &staged_book {
        let dead = next.pops.get(pop_index).ok_or_else(fail)?.id;
        crate::building_condition::apply_estate_capture(&mut next, book, dead)
            .map_err(|_| fail())?;
    }
    let jobs = crate::place_ageing::rosters(rules, &next, pop_index).ok_or_else(fail)?;
    if stage == Stage::Adult {
        let index = usize::from(sex == Sex::Woman);
        let employed = jobs[index]
            .iter()
            .try_fold(0_u64, |sum, job| sum.checked_add(job.count))
            .ok_or_else(fail)?;
        let unemployed = home
            .cell_count(sex, stage)
            .checked_sub(employed)
            .ok_or_else(fail)?;
        let allocation = &mut next.pops[pop_index].employment_allocations[index];
        if !allocation.reconcile(&jobs[index]) {
            return Err(fail());
        }
        let choice = if let Some(choice) = fixed_job {
            if !allocation.take_fixed(unemployed, &jobs[index], choice) {
                return Err(fail());
            }
            choice.clone()
        } else {
            allocation.take(unemployed, &jobs[index]).ok_or_else(fail)?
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
    }
    let pop = &mut next.pops[pop_index];
    let index = crate::deaths::DeathPlans::index(sex, stage);
    let conditions = pop.condition_states.as_mut().ok_or_else(fail)?;
    let pku = conditions
        .ids()
        .binary_search_by(|id| id.as_str().cmp("pku_mark"))
        .map_err(|_| fail())?;
    let mut fixed_states = vec![None; conditions.ids().len()];
    if let Some(CausePool::Condition(id, state)) = fixed {
        let condition = conditions
            .ids()
            .binary_search_by(|name| name.as_str().cmp(id))
            .map_err(|_| fail())?;
        fixed_states[condition] = Some(state);
    }
    let selected = conditions.take(index, &fixed_states).ok_or_else(fail)?;
    let marked = matches!(stage, Stage::Infant | Stage::Child) && matches!(selected[pku], 1 | 2);
    let disease = match fixed {
        Some(CausePool::Disease(id, membership)) => Some((id, membership)),
        _ => None,
    };
    if !pop.disease_state.remove_person(index, disease)
        || !pop.cells.remove_person(PersonCell {
            sex,
            stage,
            childhood_mark: marked,
        })
    {
        return Err(fail());
    }
    pop.workers = pop.cells.workers();
    pop.dependents = pop.cells.dependents();
    if last_person {
        LapsedWork::clear(&mut next, pop_index);
        crate::ForgottenOwner::clear(&mut next, pop_index);
        crate::resolve_place_ownership(&mut next)?;
    }
    if let Some(book) = &staged_book {
        // What the estate holds now is nobody's flour or reserve.
        crate::food_plan::renew(rules, &mut next, book)?;
    }
    *place = next;
    if let (Some(book), Some(staged)) = (book, staged_book) {
        *book = staged;
    }
    Ok(())
}
