//! Commit local and remote primary and household moves.

use super::{
    DataError, EmploymentChoice, PlaceState, Population, Primary, Rules, Sex, SexCounts, Stage,
    StagedLedger, fail,
};

/// One local class-change movement and the job receiving its primaries.
pub struct LocalMove<'a> {
    /// Source population slot.
    pub source_pop: usize,
    /// Existing destination population slot.
    pub destination_pop: usize,
    /// Destination building.
    pub destination_building: usize,
    /// Destination job identifier.
    pub destination_job: &'a str,
    /// Named-character census in the source pop.
    pub named: &'a Population,
    /// Primaries, each with fixed employment membership.
    pub primaries: &'a [Primary],
    /// Religious primary movers go alone.
    pub alone: bool,
}

/// Move local primaries and their memberships now, deferring their assets and averages.
/// The ledger records the group and settles it after monthly hiring.
///
/// # Errors
/// Rejects invalid selected states or job capacity without mutation.
pub fn move_local_primary_deferred(
    rules: &Rules,
    place: &mut PlaceState,
    place_index: usize,
    request: &LocalMove<'_>,
    ledger: &mut StagedLedger,
) -> Result<u64, DataError> {
    validate_local_deferred(place, request)?;
    let mut next = place.clone();
    let mut next_ledger = ledger.clone();
    let moved = apply_local_deferred(rules, &mut next, place_index, request, &mut next_ledger)?;
    *place = next;
    *ledger = next_ledger;
    Ok(moved)
}

/// Move primaries within the caller's private hiring transaction.
/// Failure invalidates the entire enclosing transaction.
pub(crate) fn move_local_primary_in_transaction(
    rules: &Rules,
    place: &mut PlaceState,
    place_index: usize,
    request: &LocalMove<'_>,
    ledger: &mut StagedLedger,
) -> Result<u64, DataError> {
    validate_local_deferred(place, request)?;
    apply_local_deferred(rules, place, place_index, request, ledger)
}

fn validate_local_deferred(place: &PlaceState, request: &LocalMove<'_>) -> Result<(), DataError> {
    if request.source_pop == request.destination_pop
        || request.source_pop >= place.pops.len()
        || request.destination_pop >= place.pops.len()
        || request.destination_building >= place.buildings.len()
        || request.primaries.is_empty()
    {
        return Err(fail());
    }
    Ok(())
}

fn apply_local_deferred(
    rules: &Rules,
    next: &mut PlaceState,
    place_index: usize,
    request: &LocalMove<'_>,
    next_ledger: &mut StagedLedger,
) -> Result<u64, DataError> {
    next_ledger.check_original_primaries(
        rules,
        next,
        place_index,
        request.source_pop,
        request.primaries,
    )?;
    let primary_request = LocalMove {
        alone: true,
        ..*request
    };
    let Prepared {
        counts,
        selected,
        moved,
        ..
    } = prepare_source(rules, next, &primary_request)?;
    let template = next.pops[request.destination_pop].clone();
    let staged = next_ledger.stage_for(
        (place_index, request.source_pop),
        (place_index, request.destination_pop),
        &template,
    )?;
    let (source, destination) = if request.source_pop < request.destination_pop {
        let (left, right) = next.pops.split_at_mut(request.destination_pop);
        (&mut left[request.source_pop], &mut right[0])
    } else {
        let (left, right) = next.pops.split_at_mut(request.source_pop);
        (&mut right[0], &mut left[request.destination_pop])
    };
    for sex in [Sex::Man, Sex::Woman] {
        let count = counts[crate::deaths::DeathPlans::index(sex, Stage::Adult)];
        for _ in 0..count {
            if !staged.move_person(source, destination, sex, Stage::Adult) {
                return Err(fail());
            }
        }
    }
    assign_destination(rules, next, request, &selected)?;
    for primary in request.primaries {
        next_ledger.note(
            (place_index, request.source_pop),
            (place_index, request.destination_pop),
            primary.sex,
            primary.employment == EmploymentChoice::Unemployed,
            request.alone,
            false,
            0,
        )?;
        next_ledger.record_incoming_job(
            place_index,
            request.destination_pop,
            request.destination_building,
            request.destination_job,
            primary.sex,
        )?;
    }
    Ok(moved)
}

/// Move selected people and assign the primary workers atomically.
/// Goods, balances and claims move with the group. The caller consumes hiring and leave budgets.
///
/// # Errors
/// Rejects invalid selected states, condition memberships or job capacity without mutation.
pub fn move_local(
    rules: &Rules,
    place: &mut PlaceState,
    request: &LocalMove<'_>,
) -> Result<u64, DataError> {
    if request.source_pop == request.destination_pop
        || request.source_pop >= place.pops.len()
        || request.destination_pop >= place.pops.len()
        || request.destination_building >= place.buildings.len()
        || request.primaries.is_empty()
    {
        return Err(fail());
    }
    let mut next = place.clone();
    let refilled = next.pops[request.destination_pop].workers == 0
        && next.pops[request.destination_pop].dependents == 0;
    let Prepared {
        source_snapshot,
        source_size,
        counts,
        selected,
        moved,
    } = prepare_source(rules, &mut next, request)?;
    let away =
        crate::population_transfer::away_counts(&next, request.destination_pop).ok_or_else(fail)?;
    let (source, destination) = if request.source_pop < request.destination_pop {
        let (left, right) = next.pops.split_at_mut(request.destination_pop);
        (&mut left[request.source_pop], &mut right[0])
    } else {
        let (left, right) = next.pops.split_at_mut(request.source_pop);
        (&mut right[0], &mut left[request.destination_pop])
    };
    if !crate::population_transfer::move_group(rules, source, destination, counts, away) {
        return Err(fail());
    }
    assign_destination(rules, &mut next, request, &selected)?;
    if next.pops[request.source_pop].workers == 0 && next.pops[request.source_pop].dependents == 0 {
        for building in &mut next.buildings {
            if building.heir.and_then(|slot| usize::try_from(slot).ok()) == Some(request.source_pop)
            {
                building.heir = None;
            }
            if building
                .opening_owner
                .and_then(|slot| usize::try_from(slot).ok())
                == Some(request.source_pop)
            {
                building.opening_owner = None;
            }
            crate::forget_recorded_owner(building, request.source_pop);
        }
    }
    crate::transfer_movement_assets(
        rules,
        std::slice::from_mut(&mut next),
        0,
        request.source_pop,
        0,
        request.destination_pop,
        &source_snapshot,
        moved,
        moved,
        source_size,
    )?;
    if refilled {
        crate::security::sample_new_pop(rules, &mut next, request.destination_pop)?;
    }
    *place = next;
    Ok(moved)
}

struct Prepared {
    source_snapshot: crate::PopState,
    source_size: u64,
    counts: [u64; 10],
    selected: SexCounts,
    moved: u64,
}

fn prepare_source(
    rules: &Rules,
    next: &mut PlaceState,
    request: &LocalMove<'_>,
) -> Result<Prepared, DataError> {
    let source_snapshot = next.pops[request.source_pop].clone();
    let source_size = source_snapshot
        .workers
        .checked_add(source_snapshot.dependents)
        .ok_or_else(fail)?;
    let home = next
        .trade
        .anonymous_at_home(
            request.source_pop,
            &next.pops[request.source_pop].cells,
            request.named,
        )
        .ok_or_else(fail)?;
    let original_rosters =
        crate::place_ageing::rosters(rules, next, request.source_pop).ok_or_else(fail)?;
    let total = |sex: usize| {
        original_rosters[sex]
            .iter()
            .try_fold(0_u64, |sum, row| sum.checked_add(row.count))
    };
    let employed = SexCounts {
        men: total(0).ok_or_else(fail)?,
        women: total(1).ok_or_else(fail)?,
    };
    let mut selected = SexCounts::default();
    let mut selected_unemployed = SexCounts::default();
    for primary in request.primaries {
        let sex_index = usize::from(primary.sex == Sex::Woman);
        let rosters =
            crate::place_ageing::rosters(rules, next, request.source_pop).ok_or_else(fail)?;
        let employed_now = rosters[sex_index]
            .iter()
            .try_fold(0_u64, |sum, row| sum.checked_add(row.count))
            .ok_or_else(fail)?;
        let reserved = if primary.sex == Sex::Man {
            selected.men
        } else {
            selected.women
        };
        let unemployed = home
            .cell_count(primary.sex, Stage::Adult)
            .checked_sub(employed_now)
            .and_then(|n| n.checked_sub(reserved))
            .ok_or_else(fail)?;
        if !next.pops[request.source_pop].employment_allocations[sex_index].take_fixed(
            unemployed,
            &rosters[sex_index],
            &primary.employment,
        ) {
            return Err(fail());
        }
        let n = if primary.sex == Sex::Man {
            &mut selected.men
        } else {
            &mut selected.women
        };
        *n = n.checked_add(1).ok_or_else(fail)?;
        if let EmploymentChoice::Job { building, job } = &primary.employment {
            let index = usize::try_from(*building).map_err(|_| fail())?;
            let entry = next
                .buildings
                .get_mut(index)
                .and_then(|b| b.employment.get_mut(request.source_pop))
                .ok_or_else(fail)?;
            if !entry.remove_sex_job(job, primary.sex, 1) {
                return Err(fail());
            }
            next.pops[request.source_pop].employment[index] = entry.clone();
        } else {
            let n = if primary.sex == Sex::Man {
                &mut selected_unemployed.men
            } else {
                &mut selected_unemployed.women
            };
            *n = n.checked_add(1).ok_or_else(fail)?;
        }
    }
    let mut counts = if request.alone {
        [0; 10]
    } else {
        crate::population_transfer::plan_group(&home, &employed, &selected, &selected_unemployed)
            .ok_or_else(fail)?
    };
    if request.alone {
        counts[crate::deaths::DeathPlans::index(Sex::Man, Stage::Adult)] = selected.men;
        counts[crate::deaths::DeathPlans::index(Sex::Woman, Stage::Adult)] = selected.women;
    }
    let moved = counts
        .into_iter()
        .try_fold(0_u64, u64::checked_add)
        .ok_or_else(fail)?;
    Ok(Prepared {
        source_snapshot,
        source_size,
        counts,
        selected,
        moved,
    })
}

fn assign_destination(
    rules: &Rules,
    next: &mut PlaceState,
    request: &LocalMove<'_>,
    selected: &SexCounts,
) -> Result<(), DataError> {
    let building = &next.buildings[request.destination_building];
    let definition = rules
        .buildings
        .iter()
        .find(|item| item.id == building.kind)
        .ok_or_else(fail)?;
    let levels = if definition.methods.is_empty() {
        vec![building.levels]
    } else {
        crate::working_method_levels(building)?
    };
    let pool = crate::building_job_pools(definition, &levels)?
        .into_iter()
        .find(|pool| pool.job.id == request.destination_job)
        .ok_or_else(fail)?;
    let mut occupied = SexCounts::default();
    for entry in &building.employment {
        let counts = entry
            .sex_jobs
            .get(request.destination_job)
            .cloned()
            .unwrap_or_default();
        occupied.men = occupied.men.checked_add(counts.men).ok_or_else(fail)?;
        occupied.women = occupied.women.checked_add(counts.women).ok_or_else(fail)?;
    }
    let after_men = occupied.men.checked_add(selected.men).ok_or_else(fail)?;
    let after_women = occupied
        .women
        .checked_add(selected.women)
        .ok_or_else(fail)?;
    let max = pool.job.sex_max.as_ref();
    if after_men.checked_add(after_women).ok_or_else(fail)? > pool.places
        || after_men
            > crate::population::sex_capacity(pool.places, max.map_or(1000, |v| v.men))
                .ok_or_else(fail)?
        || after_women
            > crate::population::sex_capacity(pool.places, max.map_or(1000, |v| v.women))
                .ok_or_else(fail)?
    {
        return Err(fail());
    }
    let entry =
        &mut next.buildings[request.destination_building].employment[request.destination_pop];
    if (selected.men > 0 && !entry.add_sex_job(request.destination_job, Sex::Man, selected.men))
        || (selected.women > 0
            && !entry.add_sex_job(request.destination_job, Sex::Woman, selected.women))
    {
        return Err(fail());
    }
    next.pops[request.destination_pop].employment[request.destination_building] = entry.clone();
    next.buildings[request.destination_building].abandoned = false;
    crate::resolve_owner_shares(next, request.destination_building)?;
    Ok(())
}

/// One cross-place movement, creating a destination pop when none matches.
pub struct RemoteMove<'a> {
    /// Source place index.
    pub source_place: usize,
    /// Source pop slot.
    pub source_pop: usize,
    /// Destination place index.
    pub destination_place: usize,
    /// Destination pop kind.
    pub destination_kind: &'a str,
    /// Destination building index.
    pub destination_building: usize,
    /// Destination job identifier.
    pub destination_job: &'a str,
    /// Named census in the source pop.
    pub named: &'a Population,
    /// Primaries with fixed source employment.
    pub primaries: &'a [Primary],
    /// Religious primary movers go alone.
    pub alone: bool,
    /// Destination's full-day heating degree-hours.
    pub degree_hours: u64,
}

/// Move cross-place primaries and memberships, deferring assets, averages and new-pop cold cover.
/// Returns the number of primaries, destination pop slot, and whether that pop was created.
///
/// # Errors
/// Rejects invalid selected states, destination capacity, or arithmetic without mutation.
pub fn move_remote_primary_deferred(
    rules: &Rules,
    economy: &mut crate::EconomyState,
    request: &RemoteMove<'_>,
    ledger: &mut StagedLedger,
) -> Result<(u64, usize, bool), DataError> {
    validate_remote_deferred(economy, request)?;
    let mut next = economy.clone();
    let mut next_ledger = ledger.clone();
    let moved = apply_remote_deferred(rules, &mut next, request, &mut next_ledger)?;
    *economy = next;
    *ledger = next_ledger;
    Ok(moved)
}

/// Move primaries within the caller's private hiring transaction.
/// Failure invalidates the entire enclosing transaction.
pub(crate) fn move_remote_primary_in_transaction(
    rules: &Rules,
    economy: &mut crate::EconomyState,
    request: &RemoteMove<'_>,
    ledger: &mut StagedLedger,
) -> Result<(u64, usize, bool), DataError> {
    validate_remote_deferred(economy, request)?;
    apply_remote_deferred(rules, economy, request, ledger)
}

fn validate_remote_deferred(
    economy: &crate::EconomyState,
    request: &RemoteMove<'_>,
) -> Result<(), DataError> {
    if request.source_place == request.destination_place
        || request.source_place >= economy.places.len()
        || request.destination_place >= economy.places.len()
        || request.source_pop >= economy.places[request.source_place].pops.len()
        || request.destination_building >= economy.places[request.destination_place].buildings.len()
        || request.primaries.is_empty()
    {
        return Err(fail());
    }
    Ok(())
}

fn apply_remote_deferred(
    rules: &Rules,
    next: &mut crate::EconomyState,
    request: &RemoteMove<'_>,
    next_ledger: &mut StagedLedger,
) -> Result<(u64, usize, bool), DataError> {
    next_ledger.check_original_primaries(
        rules,
        &next.places[request.source_place],
        request.source_place,
        request.source_pop,
        request.primaries,
    )?;
    let source = &next.places[request.source_place].pops[request.source_pop];
    let culture = source.culture.clone();
    let religion = source.religion.clone();
    let previous_len = next.places[request.destination_place].pops.len();
    let destination_pop = crate::ensure_pop_with_estates(
        &mut next.places[request.destination_place],
        request.destination_kind,
        &culture,
        &religion,
        &mut next.next_pop_serial,
        &next.contracts,
    )?;
    let formed = destination_pop == previous_len
        || (next.places[request.destination_place].pops[destination_pop].workers == 0
            && next.places[request.destination_place].pops[destination_pop].dependents == 0);
    let local = LocalMove {
        source_pop: request.source_pop,
        destination_pop,
        destination_building: request.destination_building,
        destination_job: request.destination_job,
        named: request.named,
        primaries: request.primaries,
        alone: true,
    };
    let Prepared {
        counts,
        selected,
        moved,
        ..
    } = prepare_source(rules, &mut next.places[request.source_place], &local)?;
    let template = next.places[request.destination_place].pops[destination_pop].clone();
    let staged = next_ledger.stage_for(
        (request.source_place, request.source_pop),
        (request.destination_place, destination_pop),
        &template,
    )?;
    let (source, destination) = if request.source_place < request.destination_place {
        let (left, right) = next.places.split_at_mut(request.destination_place);
        (
            &mut left[request.source_place].pops[request.source_pop],
            &mut right[0].pops[destination_pop],
        )
    } else {
        let (left, right) = next.places.split_at_mut(request.source_place);
        (
            &mut right[0].pops[request.source_pop],
            &mut left[request.destination_place].pops[destination_pop],
        )
    };
    for sex in [Sex::Man, Sex::Woman] {
        let count = counts[crate::deaths::DeathPlans::index(sex, Stage::Adult)];
        for _ in 0..count {
            if !staged.move_person(source, destination, sex, Stage::Adult) {
                return Err(fail());
            }
        }
    }
    assign_destination(
        rules,
        &mut next.places[request.destination_place],
        &local,
        &selected,
    )?;
    for (index, primary) in request.primaries.iter().enumerate() {
        next_ledger.note(
            (request.source_place, request.source_pop),
            (request.destination_place, destination_pop),
            primary.sex,
            primary.employment == EmploymentChoice::Unemployed,
            request.alone,
            formed && index == 0,
            request.degree_hours,
        )?;
        next_ledger.record_incoming_job(
            request.destination_place,
            destination_pop,
            request.destination_building,
            request.destination_job,
            primary.sex,
        )?;
    }
    Ok((moved, destination_pop, destination_pop == previous_len))
}

/// Move a selected group across places and return people moved and destination slot.
/// A new pop starts with empty carries and cold cover based on its transferred fuel.
/// The noon planner then creates its death and delivery plans along with the other pops.
///
/// # Errors
/// Rejects invalid inputs, selected states, job capacity, or arithmetic without mutation.
#[expect(
    clippy::too_many_lines,
    reason = "The atomic remote transfer updates destination security alongside cold cover and assets."
)]
pub fn move_remote(
    rules: &Rules,
    economy: &mut crate::EconomyState,
    request: &RemoteMove<'_>,
) -> Result<(u64, usize), DataError> {
    if request.source_place == request.destination_place
        || request.source_place >= economy.places.len()
        || request.destination_place >= economy.places.len()
        || request.source_pop >= economy.places[request.source_place].pops.len()
        || request.destination_building >= economy.places[request.destination_place].buildings.len()
        || request.primaries.is_empty()
    {
        return Err(fail());
    }
    let mut next = economy.clone();
    let source = &next.places[request.source_place].pops[request.source_pop];
    let culture = source.culture.clone();
    let religion = source.religion.clone();
    let previous_len = next.places[request.destination_place].pops.len();
    let destination_pop = crate::ensure_pop_with_estates(
        &mut next.places[request.destination_place],
        request.destination_kind,
        &culture,
        &religion,
        &mut next.next_pop_serial,
        &next.contracts,
    )?;
    let created = destination_pop == previous_len;
    let formed = created
        || (next.places[request.destination_place].pops[destination_pop].workers == 0
            && next.places[request.destination_place].pops[destination_pop].dependents == 0);
    let local = LocalMove {
        source_pop: request.source_pop,
        destination_pop,
        destination_building: request.destination_building,
        destination_job: request.destination_job,
        named: request.named,
        primaries: request.primaries,
        alone: request.alone,
    };
    let Prepared {
        source_snapshot,
        source_size,
        counts,
        selected,
        moved,
    } = prepare_source(rules, &mut next.places[request.source_place], &local)?;
    let away = crate::population_transfer::away_counts(
        &next.places[request.destination_place],
        destination_pop,
    )
    .ok_or_else(fail)?;
    let (source, destination) = if request.source_place < request.destination_place {
        let (left, right) = next.places.split_at_mut(request.destination_place);
        (
            &mut left[request.source_place].pops[request.source_pop],
            &mut right[0].pops[destination_pop],
        )
    } else {
        let (left, right) = next.places.split_at_mut(request.source_place);
        (
            &mut right[0].pops[request.source_pop],
            &mut left[request.destination_place].pops[destination_pop],
        )
    };
    if !crate::population_transfer::move_group(rules, source, destination, counts, away) {
        return Err(fail());
    }
    assign_destination(
        rules,
        &mut next.places[request.destination_place],
        &local,
        &selected,
    )?;
    let source = &mut next.places[request.source_place];
    if source.pops[request.source_pop].workers == 0
        && source.pops[request.source_pop].dependents == 0
    {
        for building in &mut source.buildings {
            if building.heir.and_then(|slot| usize::try_from(slot).ok()) == Some(request.source_pop)
            {
                building.heir = None;
            }
            if building
                .opening_owner
                .and_then(|slot| usize::try_from(slot).ok())
                == Some(request.source_pop)
            {
                building.opening_owner = None;
            }
            crate::forget_recorded_owner(building, request.source_pop);
        }
    }
    crate::transfer_movement_assets(
        rules,
        &mut next.places,
        request.source_place,
        request.source_pop,
        request.destination_place,
        destination_pop,
        &source_snapshot,
        moved,
        moved,
        source_size,
    )?;
    if created {
        let pop = &mut next.places[request.destination_place].pops[destination_pop];
        pop.cold_state.cover_pm =
            crate::fuel::initial_cold_coverage(rules, pop, request.degree_hours)?;
    }
    if formed {
        crate::security::sample_new_pop(
            rules,
            &mut next.places[request.destination_place],
            destination_pop,
        )?;
    }
    *economy = next;
    Ok((moved, destination_pop))
}
