//! Quitter selection, surplus and job transfers.

use super::{DataError, PlaceState, Population, Rules, Sex, SexCounts, Stage, fail};

/// Number of a sex's workers above a job's protected target in the selected pass.
/// `occupied` includes held places; callers additionally limit this to workers at home.
#[must_use]
pub fn quitter_surplus(
    target: Option<&crate::SexShares>,
    sex: Sex,
    places: u64,
    occupied: u64,
    pass: u8,
) -> Option<u64> {
    if !(1..=2).contains(&pass) {
        return None;
    }
    let Some(target) = target else {
        return Some(occupied);
    };
    if target.women > 1000
        || target.men > 1000
        || u32::from(target.women) + u32::from(target.men) != 1000
    {
        return None;
    }
    if pass == 1 {
        return Some(occupied);
    }
    let share = if sex == Sex::Woman {
        target.women
    } else {
        target.men
    };
    let quota = (u128::from(places) * u128::from(share)).div_ceil(1000);
    let quota = u64::try_from(quota).ok()?;
    Some(occupied.saturating_sub(quota))
}

/// An eligible anonymous quitter from one at-home job roster.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Quitter {
    /// Source pop slot.
    pub pop: usize,
    /// Source building index.
    pub building: usize,
    /// Source job identifier.
    pub job: String,
    /// Sex of eligible workers.
    pub sex: Sex,
    /// Number of individually available workers.
    pub count: u64,
    /// The source job's committed offer.
    pub offer: u64,
    order: usize,
    /// The job they were chosen for. No other takes them.
    target: Target,
}

/// The job, offer and pass for which a quitter was chosen.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Target {
    building: usize,
    job: String,
    offer: u64,
    pass: u8,
}

/// How many workers of each sex a job's places give up to an offer in a pass: none where the offer is not above the margin, or the
/// job is monks' and nuns' (CK-818).
fn given_up(
    rules: &Rules,
    building: &crate::BuildingState,
    pool: &crate::JobPool,
    offer: u64,
    pass: u8,
) -> Result<SexCounts, DataError> {
    let own = building.wage_offers.get(&pool.job.id).copied().unwrap_or(0);
    if pool.job.pop_types.iter().all(|kind| kind == "clergy")
        || u128::from(own) * (1000 + u128::from(rules.quit_margin_pm)) >= u128::from(offer) * 1000
    {
        return Ok(SexCounts::default());
    }
    let mut occupied = SexCounts::default();
    for entry in &building.employment {
        let counts = entry
            .sex_jobs
            .get(&pool.job.id)
            .cloned()
            .unwrap_or_default();
        occupied.men = occupied.men.checked_add(counts.men).ok_or_else(fail)?;
        occupied.women = occupied.women.checked_add(counts.women).ok_or_else(fail)?;
    }
    let target = pool.job.sex_target.as_ref();
    let surplus = |sex, held| quitter_surplus(target, sex, pool.places, held, pass);
    Ok(SexCounts {
        men: surplus(Sex::Man, occupied.men).ok_or_else(fail)?,
        women: surplus(Sex::Woman, occupied.women).ok_or_else(fail)?,
    })
}

/// Constraints for finding quitters eligible for a destination job's turn.
pub struct QuitterInputs<'a> {
    /// Named census in source pop order.
    pub named: &'a [Population],
    /// Destination building.
    pub destination_building: usize,
    /// Destination job. A job is a building and a job id, so the building's other jobs are sources like any other's (CK-873).
    pub destination_job: &'a str,
    /// Destination job offer.
    pub offer: u64,
    /// Count-only remaining leave budgets in pop order.
    pub leave: &'a [u64],
    /// Pop eligibility for this destination job, including its wage minimum.
    pub eligible: &'a [bool],
    /// Monthly hiring pass, one or two.
    pub pass: u8,
    /// The kinds the destination job asks, in its order.
    pub pop_types: &'a [String],
    /// The place's index and the month's ledger. Whoever took a place this month does not quit it the same month (CK-873).
    pub placed: Option<(usize, &'a crate::place_movement::StagedLedger)>,
}

/// Find live at-home quitters in the order of the destination's kinds, then in existing pop, offer, building and job order.
/// Monks and nuns never leave a place for better pay (CK-818).
/// Count-only leave budgets permit every individually eligible worker to enter
/// the next sex share while at least one slot remains.
///
/// # Errors
/// Rejects inconsistent rosters, job data, or input dimensions.
#[expect(
    clippy::too_many_lines,
    reason = "Roster validation and source ordering form one snapshot."
)]
pub fn quitters(
    rules: &Rules,
    place: &PlaceState,
    inputs: &QuitterInputs<'_>,
) -> Result<Vec<Quitter>, DataError> {
    if inputs.named.len() != place.pops.len()
        || inputs.leave.len() != place.pops.len()
        || inputs.eligible.len() != place.pops.len()
        || inputs.destination_building >= place.buildings.len()
        || !(1..=2).contains(&inputs.pass)
    {
        return Err(fail());
    }
    let rosters = (0..place.pops.len())
        .map(|pop| crate::place_ageing::rosters(rules, place, pop))
        .collect::<Option<Vec<_>>>()
        .ok_or_else(fail)?;
    for (index, census) in inputs.named.iter().enumerate() {
        let home = place
            .trade
            .anonymous_at_home(index, &place.pops[index].cells, census)
            .ok_or_else(fail)?;
        for (sex_index, sex) in [Sex::Man, Sex::Woman].into_iter().enumerate() {
            let employed = rosters[index][sex_index]
                .iter()
                .try_fold(0_u64, |sum, job| sum.checked_add(job.count))
                .ok_or_else(fail)?;
            if employed > home.cell_count(sex, Stage::Adult) {
                return Err(fail());
            }
        }
    }
    let mut result = Vec::new();
    for (building_index, building) in place.buildings.iter().enumerate() {
        let definition = rules
            .buildings
            .iter()
            .find(|item| item.id == building.kind)
            .ok_or_else(fail)?;
        if definition.methods.is_empty() {
            continue;
        }
        for (order, pool) in crate::building_job_pools(definition, building)?
            .into_iter()
            .enumerate()
        {
            let present = building_index == inputs.destination_building
                && pool.job.id == inputs.destination_job;
            if present {
                continue;
            }
            let given = given_up(rules, building, &pool, inputs.offer, inputs.pass)?;
            let offer = building.wage_offers.get(&pool.job.id).copied().unwrap_or(0);
            for (sex_index, sex) in [Sex::Man, Sex::Woman].into_iter().enumerate() {
                if given.of(sex) == 0 {
                    continue;
                }
                for (pop, jobs) in rosters.iter().enumerate() {
                    if !inputs.eligible[pop]
                        || inputs.leave[pop] == 0
                        || place.pops[pop].kind == "clergy"
                    {
                        continue;
                    }
                    let available = jobs[sex_index]
                        .iter()
                        .find(|entry| {
                            entry.building as usize == building_index && entry.job == pool.job.id
                        })
                        .map_or(0, |entry| entry.count)
                        .saturating_sub(building.employment[pop].labour_count(&pool.job.id, sex));
                    let placed = inputs.placed.map_or(0, |(place, ledger)| {
                        ledger.placed(place, pop, building_index, &pool.job.id, sex)
                    });
                    let available = available.checked_sub(placed).ok_or_else(fail)?;
                    if available > 0 {
                        result.push(Quitter {
                            pop,
                            building: building_index,
                            job: pool.job.id.clone(),
                            sex,
                            count: available,
                            offer,
                            order,
                            target: Target {
                                building: inputs.destination_building,
                                job: inputs.destination_job.to_owned(),
                                offer: inputs.offer,
                                pass: inputs.pass,
                            },
                        });
                    }
                }
            }
        }
    }
    let rank = |pop: usize| {
        let mut kinds = inputs.pop_types.iter();
        kinds
            .position(|kind| *kind == place.pops[pop].kind)
            .unwrap_or(0)
    };
    result.sort_by_key(|entry| {
        (
            rank(entry.pop),
            entry.pop,
            entry.offer,
            entry.building,
            entry.order,
            usize::from(entry.sex == Sex::Woman),
        )
    });
    Ok(result)
}

/// Whether the job a quitter was chosen for still takes their kind at that offer, and theirs still gives up one of their sex.
fn still_quits(rules: &Rules, place: &PlaceState, quitter: &Quitter) -> Result<bool, DataError> {
    let pool_of = |index: usize, job: &str| {
        let building = place.buildings.get(index).ok_or_else(fail)?;
        let mut definitions = rules.buildings.iter();
        let definition = definitions.find(|item| item.id == building.kind);
        let pools = crate::building_job_pools(definition.ok_or_else(fail)?, building)?;
        let pool = pools.into_iter().find(|pool| pool.job.id == job);
        Ok::<_, DataError>((building, pool.ok_or_else(fail)?))
    };
    let Target {
        building,
        job,
        offer,
        pass,
    } = &quitter.target;
    let (_, wanted) = pool_of(*building, job)?;
    let pop = &place.pops[quitter.pop];
    let kinds = &wanted.job.pop_types;
    if pop.kind == "clergy" || !(kinds.is_empty() || kinds.contains(&pop.kind)) {
        return Ok(false);
    }
    let least = crate::wages::pop_minimum_wage(rules, &place.prices_milli, pop, &pop.kind);
    if least.ok_or_else(fail)? > *offer {
        return Ok(false);
    }
    let (source, held) = pool_of(quitter.building, &quitter.job)?;
    Ok(given_up(rules, source, &held, *offer, *pass)?.of(quitter.sex) > 0)
}

/// Move one selected quitter into another job, at another building or their own, preserving sex.
/// The caller chooses from a freshly computed pool and applies the job carry. The choice holds for its own job alone, and only
/// while that job still takes them and theirs still gives them up.
///
/// # Errors
/// Leaves the place and leave budget unchanged if the selected worker or destination is unavailable or no longer fits the choice.
pub fn move_quitter(
    rules: &Rules,
    place: &mut PlaceState,
    named: &Population,
    quitter: &Quitter,
    destination: usize,
    job: &str,
    leave: &mut u64,
) -> Result<(), DataError> {
    if *leave == 0
        || quitter.count == 0
        || (quitter.building == destination && quitter.job == job)
        || (quitter.target.building, quitter.target.job.as_str()) != (destination, job)
        || quitter.pop >= place.pops.len()
        || destination >= place.buildings.len()
        || !still_quits(rules, place, quitter)?
    {
        return Err(fail());
    }
    let mut next = place.clone();
    let home = next
        .trade
        .anonymous_at_home(quitter.pop, &next.pops[quitter.pop].cells, named)
        .ok_or_else(fail)?;
    let rosters = crate::place_ageing::rosters(rules, &next, quitter.pop).ok_or_else(fail)?;
    let sex_index = usize::from(quitter.sex == Sex::Woman);
    let employed = rosters[sex_index]
        .iter()
        .try_fold(0_u64, |sum, row| sum.checked_add(row.count))
        .ok_or_else(fail)?;
    let unemployed = home
        .cell_count(quitter.sex, Stage::Adult)
        .checked_sub(employed)
        .ok_or_else(fail)?;
    let fixed = crate::population::EmploymentChoice::Job {
        building: u32::try_from(quitter.building).map_err(|_| fail())?,
        job: quitter.job.clone(),
    };
    if !next.pops[quitter.pop].employment_allocations[sex_index].take_fixed(
        unemployed,
        &rosters[sex_index],
        &fixed,
    ) {
        return Err(fail());
    }
    let building = &next.buildings[destination];
    let definition = rules
        .buildings
        .iter()
        .find(|item| item.id == building.kind)
        .ok_or_else(fail)?;
    let pool = crate::building_job_pools(definition, building)?
        .into_iter()
        .find(|pool| pool.job.id == job)
        .ok_or_else(fail)?;
    let mut occupied = SexCounts::default();
    for entry in &building.employment {
        let counts = entry.sex_jobs.get(job).cloned().unwrap_or_default();
        occupied.men = occupied.men.checked_add(counts.men).ok_or_else(fail)?;
        occupied.women = occupied.women.checked_add(counts.women).ok_or_else(fail)?;
    }
    let max = pool.job.sex_max.as_ref().map_or(1000, |limits| {
        if quitter.sex == Sex::Woman {
            limits.women
        } else {
            limits.men
        }
    });
    let same_sex = if quitter.sex == Sex::Woman {
        occupied.women
    } else {
        occupied.men
    };
    if occupied.women.checked_add(occupied.men).ok_or_else(fail)? >= pool.places
        || same_sex >= crate::population::sex_capacity(pool.places, max).ok_or_else(fail)?
    {
        return Err(fail());
    }
    let entry = &mut next.buildings[quitter.building].employment[quitter.pop];
    if !entry.remove_sex_job(&quitter.job, quitter.sex, 1) {
        return Err(fail());
    }
    next.pops[quitter.pop].employment[quitter.building] = entry.clone();
    let entry = &mut next.buildings[destination].employment[quitter.pop];
    if !entry.add_sex_job(job, quitter.sex, 1) {
        return Err(fail());
    }
    next.pops[quitter.pop].employment[destination] = entry.clone();
    if quitter.building != destination {
        next.buildings[destination].abandoned = false;
        crate::resolve_owner_shares(&mut next, destination)?;
    }
    *place = next;
    *leave -= 1;
    Ok(())
}
