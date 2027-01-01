//! Commitment of a hire and one job’s hiring turn.

use super::{
    DataError, HireSource, MovementInputs, NextHire, NextInputs, Population, ProductionJob, Rules,
    fail, hire_unemployed, movement_candidates, next_hire,
};

/// Context for committing one previously selected hire.
pub struct CommitInputs<'a> {
    /// Destination place index.
    pub destination_place: usize,
    /// Destination building index.
    pub destination_building: usize,
    /// Destination job.
    pub job: &'a ProductionJob,
    /// Number of job places at its current levels.
    pub places: u64,
    /// Selected sex, carry share and source.
    pub selected: &'a NextHire,
    /// Full-day destination heating degree-hours, for a newly created pop.
    pub degree_hours: u64,
}

/// Commit one selected hire, sharing the job carry and source leave budget.
/// Returns the destination pop for a movement, or none for a local hire.
///
/// # Errors
/// Rejects a stale selection, inconsistent census or capacity atomically.
pub fn commit_hire(
    rules: &Rules,
    economy: &mut crate::EconomyState,
    ledger: &mut crate::place_movement::StagedLedger,
    named: &mut Vec<Vec<Population>>,
    leave: &mut Vec<Vec<u64>>,
    input: &CommitInputs<'_>,
) -> Result<Option<usize>, DataError> {
    let mut next = economy.clone();
    let mut next_ledger = ledger.clone();
    let mut next_named = named.clone();
    let mut next_leave = leave.clone();
    let moved = commit_hire_inner(
        rules,
        &mut next,
        &mut next_ledger,
        &mut next_named,
        &mut next_leave,
        input,
    )?;
    *economy = next;
    *ledger = next_ledger;
    *named = next_named;
    *leave = next_leave;
    Ok(moved)
}

#[expect(
    clippy::too_many_lines,
    reason = "The commit updates the selected source and shared budgets."
)]
pub(super) fn commit_hire_inner(
    rules: &Rules,
    next: &mut crate::EconomyState,
    next_ledger: &mut crate::place_movement::StagedLedger,
    next_named: &mut [Vec<Population>],
    next_leave: &mut [Vec<u64>],
    input: &CommitInputs<'_>,
) -> Result<Option<usize>, DataError> {
    let destination = input.destination_place;
    if destination >= next.places.len()
        || input.destination_building >= next.places[destination].buildings.len()
        || next_named.len() != next.places.len()
        || next_leave.len() != next.places.len()
    {
        return Err(fail());
    }
    let mut moved_to = None;
    match &input.selected.source {
        HireSource::Quitter(quitter) => {
            if quitter.sex != input.selected.choice.sex {
                return Err(fail());
            }
            let census = next_named[destination].get(quitter.pop).ok_or_else(fail)?;
            let allowance = next_leave[destination]
                .get_mut(quitter.pop)
                .ok_or_else(fail)?;
            next_ledger.move_local_quitter(
                rules,
                &mut next.places[destination],
                destination,
                census,
                quitter,
                input.destination_building,
                &input.job.id,
                allowance,
            )?;
        }
        HireSource::Unemployed(pop) => {
            let census = next_named[destination].get(*pop).ok_or_else(fail)?;
            hire_unemployed(
                rules,
                &mut next.places[destination],
                census,
                *pop,
                input.destination_building,
                input.job,
                input.places,
                input.selected.choice.sex,
            )?;
            next_ledger.record_placed(
                destination,
                *pop,
                input.destination_building,
                &input.job.id,
                input.selected.choice.sex,
            )?;
        }
        HireSource::Movement {
            source_place,
            source_pop,
            destination_kind: kind,
        } => {
            if input.job.newcomers_become() != Some(kind.as_str())
                || *source_place >= next.places.len()
                || *source_pop >= next.places[*source_place].pops.len()
                || next_leave
                    .get(*source_place)
                    .and_then(|pops| pops.get(*source_pop))
                    .copied()
                    .unwrap_or(0)
                    == 0
            {
                return Err(fail());
            }
            let census = next_named[*source_place]
                .get(*source_pop)
                .ok_or_else(fail)?
                .clone();
            let employment = crate::place_movement::select_primary_for_month(
                rules,
                &next.places[*source_place],
                *source_place,
                *source_pop,
                &census,
                input.selected.choice.sex,
                next_ledger,
            )?
            .ok_or_else(fail)?;
            let primary = [crate::place_movement::Primary {
                sex: input.selected.choice.sex,
                employment,
            }];
            if *source_place == destination {
                let culture = next.places[destination].pops[*source_pop].culture.clone();
                let religion = next.places[destination].pops[*source_pop].religion.clone();
                let old_len = next.places[destination].pops.len();
                let target = crate::ensure_pop_with_estates(
                    &mut next.places[destination],
                    kind,
                    &culture,
                    &religion,
                    &mut next.next_pop_serial,
                    &next.contracts,
                )?;
                let formed = target == old_len
                    || (next.places[destination].pops[target].workers == 0
                        && next.places[destination].pops[target].dependents == 0);
                while next_named[destination].len() < next.places[destination].pops.len() {
                    next_named[destination].push(Population::default());
                }
                while next_leave[destination].len() < next.places[destination].pops.len() {
                    next_leave[destination].push(0);
                }
                let request = crate::place_movement::LocalMove {
                    source_pop: *source_pop,
                    destination_pop: target,
                    destination_building: input.destination_building,
                    destination_job: &input.job.id,
                    named: &census,
                    primaries: &primary,
                    alone: kind == "clergy",
                };
                crate::place_movement::move_local_primary_in_transaction(
                    rules,
                    &mut next.places[destination],
                    destination,
                    &request,
                    next_ledger,
                )?;
                if formed {
                    next_ledger.mark_new_destination(destination, target, input.degree_hours)?;
                }
                moved_to = Some(target);
            } else {
                let request = crate::place_movement::RemoteMove {
                    source_place: *source_place,
                    source_pop: *source_pop,
                    destination_place: destination,
                    destination_kind: kind,
                    destination_building: input.destination_building,
                    destination_job: &input.job.id,
                    named: &census,
                    primaries: &primary,
                    alone: kind == "clergy",
                    degree_hours: input.degree_hours,
                };
                let (_, target, _) = crate::place_movement::move_remote_primary_in_transaction(
                    rules,
                    next,
                    &request,
                    next_ledger,
                )?;
                while next_named[destination].len() < next.places[destination].pops.len() {
                    next_named[destination].push(Population::default());
                }
                while next_leave[destination].len() < next.places[destination].pops.len() {
                    next_leave[destination].push(0);
                }
                moved_to = Some(target);
            }
            next_leave[*source_place][*source_pop] -= 1;
        }
    }
    let carry = next.places[destination].buildings[input.destination_building]
        .hire_carries
        .entry(input.job.id.clone())
        .or_default();
    carry.hired(input.selected.choice.women_share, input.selected.choice.sex);
    Ok(moved_to)
}

/// Context for one job's turn in a monthly hiring pass.
pub struct TurnInputs<'a> {
    /// Destination place index.
    pub destination_place: usize,
    /// Destination building index.
    pub destination_building: usize,
    /// Destination job definition.
    pub job: &'a ProductionJob,
    /// Job places at the current levels.
    pub places: u64,
    /// Committed destination offer.
    pub offer: u64,
    /// Monthly pass, one or two.
    pub pass: u8,
    /// The job's remaining shared monthly intake budget.
    pub budget: u64,
    /// Neighbouring places in recruitment order.
    pub nearby: &'a std::collections::BTreeMap<String, Vec<crate::NearbyPlace>>,
    /// Destination full-day heating degree-hours.
    pub degree_hours: u64,
}

/// Hires and primary movement destinations from a job turn.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TurnResult {
    /// Number of hires spent from the shared budget.
    pub hired: u64,
    /// Destination-pop slot for each primary mover.
    pub moved_to: Vec<usize>,
}

/// Fill a job's turn one person at a time from its three live sources.
/// The caller keeps the remaining budget and invokes the two passes in job order.
///
/// # Errors
/// Rejects malformed inputs or an inconsistent hire without mutation.
pub fn run_turn(
    rules: &Rules,
    economy: &mut crate::EconomyState,
    ledger: &mut crate::place_movement::StagedLedger,
    named: &mut Vec<Vec<Population>>,
    leave: &mut Vec<Vec<u64>>,
    input: &TurnInputs<'_>,
) -> Result<TurnResult, DataError> {
    let mut next = economy.clone();
    let mut next_ledger = ledger.clone();
    let mut next_named = named.clone();
    let mut next_leave = leave.clone();
    let result = run_turn_inner(
        rules,
        &mut next,
        &mut next_ledger,
        &mut next_named,
        &mut next_leave,
        input,
    )?;
    *economy = next;
    *ledger = next_ledger;
    *named = next_named;
    *leave = next_leave;
    Ok(result)
}

#[expect(
    clippy::too_many_lines,
    reason = "The job turn recomputes its source pools after each hire."
)]
pub(super) fn run_turn_inner(
    rules: &Rules,
    next: &mut crate::EconomyState,
    next_ledger: &mut crate::place_movement::StagedLedger,
    next_named: &mut [Vec<Population>],
    next_leave: &mut [Vec<u64>],
    input: &TurnInputs<'_>,
) -> Result<TurnResult, DataError> {
    if input.destination_place >= next.places.len()
        || input.destination_building >= next.places[input.destination_place].buildings.len()
        || next_named.len() != next.places.len()
        || next_leave.len() != next.places.len()
        || !(1..=2).contains(&input.pass)
    {
        return Err(fail());
    }
    if input.pass == 1 && input.job.sex_target.is_none() {
        return Ok(TurnResult::default());
    }
    let mut result = TurnResult::default();
    while result.hired < input.budget {
        let storehouse = next.places[input.destination_place].buildings[input.destination_building]
            .kind
            == "storehouse";
        let storage = next.places[input.destination_place].buildings[input.destination_building]
            .storage
            .is_some();
        let religious = !input.job.pop_types.is_empty()
            && input.job.pop_types.iter().all(|kind| kind == "clergy");
        let mut owns = vec![false; next.places[input.destination_place].pops.len()];
        if storehouse {
            for building in 0..input.destination_building {
                let shares = crate::resolve_owner_shares(
                    &mut next.places[input.destination_place],
                    building,
                )?;
                for (flag, share) in owns.iter_mut().zip(shares) {
                    *flag |= share > 0;
                }
            }
        } else if storage {
            owns = crate::storage_keeper_pool(
                &mut next.places[input.destination_place],
                input.destination_building,
            )?;
        }
        let place = &next.places[input.destination_place];
        let eligible = place
            .pops
            .iter()
            .enumerate()
            .map(|(index, pop)| {
                if storehouse || storage {
                    return Ok(owns[index]);
                }
                if !input.job.pop_types.is_empty() && !input.job.pop_types.contains(&pop.kind) {
                    return Ok(false);
                }
                if religious {
                    return Ok(true);
                }
                let minimum =
                    crate::wages::pop_minimum_wage(rules, &place.prices_milli, pop, &pop.kind)
                        .ok_or_else(fail)?;
                Ok(minimum <= input.offer)
            })
            .collect::<Result<Vec<_>, DataError>>()?;
        let movement = movement_candidates(
            rules,
            next,
            &MovementInputs {
                named: next_named,
                leave: next_leave,
                nearby: input.nearby,
                ledger: next_ledger,
                destination_place: input.destination_place,
                destination_building: input.destination_building,
                job: input.job,
                offer: input.offer,
            },
        )?;
        let carry = place.buildings[input.destination_building]
            .hire_carries
            .get(&input.job.id)
            .cloned()
            .unwrap_or_default();
        let selected = next_hire(
            rules,
            place,
            &NextInputs {
                named: &next_named[input.destination_place],
                eligible: &eligible,
                leave: &next_leave[input.destination_place],
                movement: &movement,
                building: input.destination_building,
                job: input.job,
                places: input.places,
                offer: input.offer,
                pass: input.pass,
                carry: &carry,
                placed: Some((input.destination_place, &*next_ledger)),
            },
        )?;
        let Some(selected) = selected else {
            break;
        };
        let moved = commit_hire_inner(
            rules,
            next,
            next_ledger,
            next_named,
            next_leave,
            &CommitInputs {
                destination_place: input.destination_place,
                destination_building: input.destination_building,
                job: input.job,
                places: input.places,
                selected: &selected,
                degree_hours: input.degree_hours,
            },
        )
        .map_err(|mut error| {
            error.problem = format!(
                "{}; destination {} building {} job {}, selected {:?}",
                error.problem,
                next.places[input.destination_place].id,
                input.destination_building,
                input.job.id,
                selected.source
            );
            error
        })?;
        if let Some(pop) = moved {
            result.moved_to.push(pop);
        }
        result.hired = result.hired.checked_add(1).ok_or_else(fail)?;
    }
    Ok(result)
}
