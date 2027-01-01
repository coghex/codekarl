//! Unemployed pools, selection and hiring.

use super::{
    DataError, PlaceState, Population, ProductionJob, Rules, Sex, SexCounts, Stage, choose, fail,
};

/// A household asked for its next local without work.
pub struct Idle<'a> {
    /// Its index among the pops of the place.
    pub pop: usize,
    /// Its kind.
    pub kind: &'a str,
    /// Its adults of the sex asked for who are free.
    pub free: u64,
    /// All its adults of that sex, those at work among them.
    pub adults: u64,
}

/// The household that gives the next local (CK-745): of the first kind in the order asked that has anybody free, the one with the
/// largest part of its adults free. Of equal parts the earlier gives.
pub fn most_idle<'a>(asked: impl Iterator<Item = Idle<'a>>) -> Option<usize> {
    let part = |one: &Idle<'_>, other: &Idle<'_>| u128::from(one.free) * u128::from(other.adults);
    asked
        .filter(|row| row.free > 0)
        .reduce(|best, row| {
            if row.kind == best.kind && part(&row, &best) > part(&best, &row) {
                row
            } else {
                best
            }
        })
        .map(|row| row.pop)
}

/// Whether among `people` is somebody of a sex the job has `room` for.
pub(super) fn has_room(people: &SexCounts, room: &SexCounts) -> bool {
    people.women.min(room.women) > 0 || people.men.min(room.men) > 0
}

/// Fill one job's turn from eligible unemployed adults; returns the hires made.
/// Call only after quitter and movement sources are exhausted. The caller supplies
/// the remaining budget and invokes targeted jobs in both passes and untargeted
/// jobs in pass two.
///
/// # Errors
/// Rejects inconsistent census, rosters or job parameters without changing the place.
#[expect(
    clippy::too_many_arguments,
    clippy::too_many_lines,
    reason = "The turn receives its job, pass, budget and eligibility explicitly."
)]
pub fn unemployed_turn(
    rules: &Rules,
    place: &mut PlaceState,
    named: &[Population],
    building: usize,
    job: &ProductionJob,
    places: u64,
    budget: u64,
    pass: u8,
    eligible: &[bool],
) -> Result<u64, DataError> {
    if named.len() != place.pops.len()
        || eligible.len() != place.pops.len()
        || !(1..=2).contains(&pass)
        || building >= place.buildings.len()
    {
        return Err(fail());
    }
    if pass == 1 && job.sex_target.is_none() {
        return Ok(0);
    }
    if job.sex_target.as_ref().is_some_and(|v| {
        v.women > 1000 || v.men > 1000 || u32::from(v.women) + u32::from(v.men) != 1000
    }) || job
        .sex_max
        .as_ref()
        .is_some_and(|v| v.women > 1000 || v.men > 1000)
    {
        return Err(fail());
    }
    let mut next = place.clone();
    let mut free = Vec::with_capacity(named.len());
    let mut adults = Vec::with_capacity(named.len());
    for (index, census) in named.iter().enumerate() {
        let home = next
            .trade
            .anonymous_at_home(index, &next.pops[index].cells, census)
            .ok_or_else(fail)?;
        let rosters = crate::place_ageing::rosters(rules, &next, index).ok_or_else(fail)?;
        let employed = |sex: usize| {
            rosters[sex]
                .iter()
                .try_fold(0_u64, |sum, row| sum.checked_add(row.count))
        };
        adults.push(SexCounts {
            men: home.cell_count(Sex::Man, Stage::Adult),
            women: home.cell_count(Sex::Woman, Stage::Adult),
        });
        free.push(SexCounts {
            men: home
                .cell_count(Sex::Man, Stage::Adult)
                .checked_sub(employed(0).ok_or_else(fail)?)
                .ok_or_else(fail)?,
            women: home
                .cell_count(Sex::Woman, Stage::Adult)
                .checked_sub(employed(1).ok_or_else(fail)?)
                .ok_or_else(fail)?,
        });
    }
    let mut order = Vec::new();
    if job.pop_types.is_empty() {
        order.extend((0..free.len()).filter(|&index| eligible[index]));
    } else {
        for kind in &job.pop_types {
            for (index, pop) in next.pops.iter().enumerate() {
                if eligible[index] && pop.kind == *kind && !order.contains(&index) {
                    order.push(index);
                }
            }
        }
    }
    let mut carry = next.buildings[building]
        .hire_carries
        .get(&job.id)
        .cloned()
        .unwrap_or_default();
    let mut hired = 0;
    while hired < budget {
        let entries = &next.buildings[building].employment;
        let mut occupied = SexCounts::default();
        for entry in entries {
            let counts = entry.sex_jobs.get(&job.id).cloned().unwrap_or_default();
            occupied.men = occupied.men.checked_add(counts.men).ok_or_else(fail)?;
            occupied.women = occupied.women.checked_add(counts.women).ok_or_else(fail)?;
        }
        if occupied.men.checked_add(occupied.women).ok_or_else(fail)? >= places {
            break;
        }
        let women_max = job.sex_max.as_ref().map_or(1000, |v| v.women);
        let men_max = job.sex_max.as_ref().map_or(1000, |v| v.men);
        let room = SexCounts {
            women: crate::population::sex_capacity(places, women_max)
                .ok_or_else(fail)?
                .saturating_sub(occupied.women),
            men: crate::population::sex_capacity(places, men_max)
                .ok_or_else(fail)?
                .saturating_sub(occupied.men),
        };
        // Without a target the sex is drawn among the first kind that has somebody for the job, not among all (CK-818).
        let asked = order
            .iter()
            .find(|&&index| has_room(&free[index], &room))
            .filter(|_| job.is_mixed() && job.sex_target.is_none())
            .map(|&index| next.pops[index].kind.as_str());
        let available = |sex| {
            order
                .iter()
                .filter(|&&index| asked.is_none_or(|kind| next.pops[index].kind == kind))
                .try_fold(0_u128, |sum, &index| {
                    sum.checked_add(u128::from(free[index].of(sex)))
                })
        };
        let pool = SexCounts {
            women: u64::try_from(available(Sex::Woman).ok_or_else(fail)?).unwrap_or(u64::MAX),
            men: u64::try_from(available(Sex::Man).ok_or_else(fail)?).unwrap_or(u64::MAX),
        };
        let pools = [SexCounts::default(), pool, SexCounts::default()];
        let Some(choice) = choose(
            &carry,
            job.sex_target.as_ref().map(|v| v.women),
            pass,
            &pools,
            &room,
        ) else {
            break;
        };
        let sex = choice.sex;
        let share = choice.women_share;
        let index = most_idle(order.iter().map(|&pop| Idle {
            pop,
            kind: &next.pops[pop].kind,
            free: free[pop].of(sex),
            adults: adults[pop].of(sex),
        }))
        .ok_or_else(fail)?;
        if sex == Sex::Woman {
            free[index].women -= 1;
        } else {
            free[index].men -= 1;
        }
        let entry = &mut next.buildings[building].employment[index];
        if !entry.add_sex_job(&job.id, sex, 1) {
            return Err(fail());
        }
        next.pops[index].employment[building] = entry.clone();
        next.buildings[building].abandoned = false;
        carry.hired(share, sex);
        hired += 1;
    }
    next.buildings[building]
        .hire_carries
        .insert(job.id.clone(), carry);
    if hired > 0 {
        crate::resolve_owner_shares(&mut next, building)?;
    }
    *place = next;
    Ok(hired)
}

/// An eligible pop's unemployed adults at home, in job preference order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnemployedPool {
    /// Population slot.
    pub pop: usize,
    /// Anonymous at-home free adults.
    pub people: SexCounts,
    /// All anonymous adults at home, those at work among them.
    pub adults: SexCounts,
}

/// List unemployed people who can accept this job, in pop-type and pop order.
///
/// # Errors
/// Rejects inconsistent eligibility, home populations or employment rosters.
pub fn unemployed_pools(
    rules: &Rules,
    place: &PlaceState,
    named: &[Population],
    job: &ProductionJob,
    eligible: &[bool],
) -> Result<Vec<UnemployedPool>, DataError> {
    if named.len() != place.pops.len() || eligible.len() != place.pops.len() {
        return Err(fail());
    }
    let mut order = Vec::new();
    if job.pop_types.is_empty() {
        order.extend((0..place.pops.len()).filter(|&index| eligible[index]));
    } else {
        for kind in &job.pop_types {
            for (index, pop) in place.pops.iter().enumerate() {
                if eligible[index] && pop.kind == *kind && !order.contains(&index) {
                    order.push(index);
                }
            }
        }
    }
    let mut result = Vec::new();
    for pop in order {
        let home = place
            .trade
            .anonymous_at_home(pop, &place.pops[pop].cells, &named[pop])
            .ok_or_else(fail)?;
        let rosters = crate::place_ageing::rosters(rules, place, pop).ok_or_else(fail)?;
        let mut counts = [0_u64; 2];
        for (index, sex) in [Sex::Man, Sex::Woman].into_iter().enumerate() {
            let employed = rosters[index]
                .iter()
                .try_fold(0_u64, |sum, row| sum.checked_add(row.count))
                .ok_or_else(fail)?;
            counts[index] = home
                .cell_count(sex, Stage::Adult)
                .checked_sub(employed)
                .ok_or_else(fail)?;
        }
        result.push(UnemployedPool {
            pop,
            people: SexCounts {
                men: counts[0],
                women: counts[1],
            },
            adults: SexCounts {
                men: home.cell_count(Sex::Man, Stage::Adult),
                women: home.cell_count(Sex::Woman, Stage::Adult),
            },
        });
    }
    Ok(result)
}

/// Hire one selected unemployed adult without choosing or advancing the job carry.
///
/// # Errors
/// Rejects a missing person or destination job, sex limit or capacity without mutation.
#[expect(
    clippy::too_many_arguments,
    reason = "One chosen person retains its population, census, destination job and sex."
)]
pub fn hire_unemployed(
    rules: &Rules,
    place: &mut PlaceState,
    named: &Population,
    pop: usize,
    building: usize,
    job: &ProductionJob,
    places: u64,
    sex: Sex,
) -> Result<(), DataError> {
    if pop >= place.pops.len() || building >= place.buildings.len() {
        return Err(fail());
    }
    if !job.pop_types.is_empty() && !job.pop_types.contains(&place.pops[pop].kind) {
        return Err(fail());
    }
    let home = place
        .trade
        .anonymous_at_home(pop, &place.pops[pop].cells, named)
        .ok_or_else(fail)?;
    let rosters = crate::place_ageing::rosters(rules, place, pop).ok_or_else(fail)?;
    let index = usize::from(sex == Sex::Woman);
    let employed = rosters[index]
        .iter()
        .try_fold(0_u64, |n, row| n.checked_add(row.count))
        .ok_or_else(fail)?;
    if home.cell_count(sex, Stage::Adult) <= employed {
        return Err(fail());
    }
    let state = &place.buildings[building];
    let definition = rules
        .buildings
        .iter()
        .find(|item| item.id == state.kind)
        .ok_or_else(fail)?;
    let actual = crate::building_job_pools(definition, state)?
        .into_iter()
        .find(|pool| pool.job.id == job.id)
        .ok_or_else(fail)?;
    if actual.places != places || actual.job != *job {
        return Err(fail());
    }
    let mut occupied = SexCounts::default();
    for entry in &state.employment {
        let count = entry.sex_jobs.get(&job.id).cloned().unwrap_or_default();
        occupied.men = occupied.men.checked_add(count.men).ok_or_else(fail)?;
        occupied.women = occupied.women.checked_add(count.women).ok_or_else(fail)?;
    }
    let limit =
        job.sex_max.as_ref().map_or(
            1000,
            |cap| if sex == Sex::Man { cap.men } else { cap.women },
        );
    let same = if sex == Sex::Man {
        occupied.men
    } else {
        occupied.women
    };
    if occupied.men.checked_add(occupied.women).ok_or_else(fail)? >= places
        || same >= crate::population::sex_capacity(places, limit).ok_or_else(fail)?
    {
        return Err(fail());
    }
    let mut next = place.clone();
    let entry = &mut next.buildings[building].employment[pop];
    if !entry.add_sex_job(&job.id, sex, 1) {
        return Err(fail());
    }
    next.pops[pop].employment[building] = entry.clone();
    next.buildings[building].abandoned = false;
    crate::resolve_owner_shares(&mut next, building)?;
    *place = next;
    Ok(())
}
