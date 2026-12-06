//! Sex-aware monthly hiring from anonymous unemployed adults.

use crate::{
    DataError, PlaceState, ProductionJob, Rules, SexCounts, missing_data,
    population::{Population, Sex, Stage},
};

fn fail() -> DataError {
    missing_data(
        "employment.hiring".into(),
        "invalid census, job, or hiring input",
    )
}

#[cfg(test)]
mod ck486_leave_tests {
    #[test]
    fn fractional_allowance_accumulates_without_banking_whole_people() {
        let mut carry = 0;
        assert_eq!(
            super::super::accrue_leave(10, 0, 50, &mut carry).unwrap(),
            0
        );
        assert_eq!(carry, 500);
        assert_eq!(
            super::super::accrue_leave(10, 0, 50, &mut carry).unwrap(),
            1
        );
        assert_eq!(carry, 0);
        assert_eq!(
            super::super::accrue_leave(10, 0, 50, &mut carry).unwrap(),
            0
        );
        assert_eq!(carry, 500);
    }

    #[test]
    fn leave_uses_home_workers_and_retains_only_the_fraction() {
        let mut carry = 0;
        assert_eq!(
            super::super::accrue_leave(19, 0, 50, &mut carry).unwrap(),
            0
        );
        assert_eq!(carry, 950);
        assert_eq!(
            super::super::accrue_leave(19, 0, 50, &mut carry).unwrap(),
            1
        );
        assert_eq!(carry, 900);
        assert_eq!(
            super::super::accrue_leave(19, 0, 50, &mut carry).unwrap(),
            1
        );
        assert_eq!(carry, 850);
        carry = 0;
        assert_eq!(
            super::super::accrue_leave(20, 0, 50, &mut carry).unwrap(),
            1
        );
        assert_eq!(carry, 0);
        assert_eq!(
            super::super::accrue_leave(20, 10, 50, &mut carry).unwrap(),
            0
        );
        assert_eq!(carry, 500);
    }
}

/// The sex and source chosen for one hire.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Choice {
    /// Called sex or the allowed fallback.
    pub sex: Sex,
    /// Source order: quitter, unemployed, then movement.
    pub source: usize,
    /// The share used to update the carry after a called-sex hire.
    pub women_share: u16,
}

/// Choose one hire across quitter, unemployed and movement pools, without advancing the carry.
/// `room` holds the job's remaining sex-capacity slots.
#[must_use]
pub fn choose(
    carry: &crate::population::HireCarry,
    target: Option<u16>,
    pass: u8,
    pools: &[SexCounts; 3],
    room: &SexCounts,
) -> Option<Choice> {
    if !(1..=2).contains(&pass)
        || target.is_some_and(|value| value > 1000)
        || (pass == 1 && target.is_none())
    {
        return None;
    }
    let women = pools
        .iter()
        .map(|pool| u128::from(pool.women))
        .sum::<u128>()
        * u128::from(room.women > 0);
    let men =
        pools.iter().map(|pool| u128::from(pool.men)).sum::<u128>() * u128::from(room.men > 0);
    let total = women + men;
    if total == 0 {
        return None;
    }
    let share = if let Some(target) = target {
        target
    } else {
        u16::try_from(women * 1000 / total).ok()?
    };
    let called = carry.called(share)?;
    let allowed = |sex| {
        if sex == Sex::Woman {
            women > 0
        } else {
            men > 0
        }
    };
    let other = if called == Sex::Woman {
        Sex::Man
    } else {
        Sex::Woman
    };
    let sex = if allowed(called) {
        called
    } else if pass == 2 && allowed(other) {
        other
    } else {
        return None;
    };
    let source = pools.iter().position(|pool| {
        if sex == Sex::Woman {
            pool.women > 0
        } else {
            pool.men > 0
        }
    })?;
    Some(Choice {
        sex,
        source,
        women_share: share,
    })
}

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
}

/// Constraints for finding quitters eligible for a destination job's turn.
pub struct QuitterInputs<'a> {
    /// Named census in source pop order.
    pub named: &'a [Population],
    /// Destination building; inside-building transfers are handled separately.
    pub destination_building: usize,
    /// Destination job offer.
    pub offer: u64,
    /// Count-only remaining leave budgets in pop order.
    pub leave: &'a [u64],
    /// Pop eligibility for this destination job, including its wage minimum.
    pub eligible: &'a [bool],
    /// Monthly hiring pass, one or two.
    pub pass: u8,
}

/// Find live at-home quitters in existing pop, offer, building and job order.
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
        if building_index == inputs.destination_building {
            continue;
        }
        let definition = rules
            .buildings
            .iter()
            .find(|item| item.id == building.kind)
            .ok_or_else(fail)?;
        if definition.methods.is_empty() {
            continue;
        }
        let levels = crate::working_method_levels(building).map_err(|_| fail())?;
        for (order, pool) in crate::building_job_pools(definition, &levels)?
            .into_iter()
            .enumerate()
        {
            if pool.job.pop_types.iter().all(|kind| kind == "clergy") {
                continue;
            }
            let offer = building.wage_offers.get(&pool.job.id).copied().unwrap_or(0);
            if u128::from(offer) * (1000 + u128::from(rules.quit_margin_pm))
                >= u128::from(inputs.offer) * 1000
            {
                continue;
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
            for (sex_index, sex) in [Sex::Man, Sex::Woman].into_iter().enumerate() {
                let count = if sex == Sex::Man {
                    occupied.men
                } else {
                    occupied.women
                };
                let surplus = quitter_surplus(
                    pool.job.sex_target.as_ref(),
                    sex,
                    pool.places,
                    count,
                    inputs.pass,
                )
                .ok_or_else(fail)?;
                for (pop, jobs) in rosters.iter().enumerate() {
                    if !inputs.eligible[pop] || inputs.leave[pop] == 0 || surplus == 0 {
                        continue;
                    }
                    let available = jobs[sex_index]
                        .iter()
                        .find(|entry| {
                            entry.building as usize == building_index && entry.job == pool.job.id
                        })
                        .map_or(0, |entry| entry.count);
                    if available > 0 {
                        result.push(Quitter {
                            pop,
                            building: building_index,
                            job: pool.job.id.clone(),
                            sex,
                            count: available,
                            offer,
                            order,
                        });
                    }
                }
            }
        }
    }
    result.sort_by_key(|entry| {
        (
            entry.pop,
            entry.offer,
            entry.building,
            entry.order,
            usize::from(entry.sex == Sex::Woman),
        )
    });
    Ok(result)
}

/// Move one selected quitter into a job at another building, preserving sex.
/// The caller chooses from a freshly computed pool and applies the job carry.
///
/// # Errors
/// Leaves the place and leave budget unchanged if the selected worker or destination is unavailable.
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
        || quitter.building == destination
        || quitter.pop >= place.pops.len()
        || destination >= place.buildings.len()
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
    let levels = if definition.methods.is_empty() {
        vec![building.levels]
    } else {
        crate::working_method_levels(building)?
    };
    let pool = crate::building_job_pools(definition, &levels)?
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
    next.buildings[destination].abandoned = false;
    crate::resolve_owner_shares(&mut next, destination)?;
    *place = next;
    *leave -= 1;
    Ok(())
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
        let available = |sex| {
            order.iter().try_fold(0_u128, |sum, &index| {
                let count = &free[index];
                sum.checked_add(u128::from(if sex == Sex::Woman {
                    count.women
                } else {
                    count.men
                }))
            })
        };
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
        let index = order
            .iter()
            .copied()
            .find(|&index| {
                if sex == Sex::Woman {
                    free[index].women > 0
                } else {
                    free[index].men > 0
                }
            })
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
    let levels = if definition.methods.is_empty() {
        vec![state.levels]
    } else {
        crate::working_method_levels(state)?
    };
    let actual = crate::building_job_pools(definition, &levels)?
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

/// A movement source already filtered for range, leave, offer and destination eligibility.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MovementPool {
    /// Source place index.
    pub source_place: usize,
    /// Source population slot.
    pub source_pop: usize,
    /// All individually eligible original adults by sex.
    pub people: SexCounts,
}

/// The exact source selected for one hire.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HireSource {
    /// A quitter's fixed source job.
    Quitter(Quitter),
    /// An unemployed source pop.
    Unemployed(usize),
    /// A source place and pop for movement.
    Movement {
        /// Source place index.
        source_place: usize,
        /// Source population slot.
        source_pop: usize,
    },
}

/// One choice from the three live hiring sources.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NextHire {
    /// Called or fallback sex and the corresponding carry share.
    pub choice: Choice,
    /// The fixed source in the established order.
    pub source: HireSource,
}

/// Inputs for one job's next hire; movement pools are in recruitment order.
pub struct NextInputs<'a> {
    /// Named census in population order.
    pub named: &'a [Population],
    /// Destination eligibility including minimum wage.
    pub eligible: &'a [bool],
    /// Source-pop leave budgets shared by quitting and movement.
    pub leave: &'a [u64],
    /// Already filtered movement candidates in source order.
    pub movement: &'a [MovementPool],
    /// Destination building.
    pub building: usize,
    /// Destination job.
    pub job: &'a ProductionJob,
    /// Job places at the current levels.
    pub places: u64,
    /// Destination committed offer.
    pub offer: u64,
    /// Monthly pass, one or two.
    pub pass: u8,
    /// The job's saved carry before this hire.
    pub carry: &'a crate::population::HireCarry,
}

/// Select the sex across all sources, then select that sex in source order.
/// No carry or population changes until the caller commits the returned hire.
///
/// # Errors
/// Rejects inconsistent input, home rosters or job limits.
#[expect(
    clippy::too_many_lines,
    reason = "The choice combines all source pools, job limits and source order."
)]
pub fn next_hire(
    rules: &Rules,
    place: &PlaceState,
    input: &NextInputs<'_>,
) -> Result<Option<NextHire>, DataError> {
    if input.building >= place.buildings.len()
        || !(1..=2).contains(&input.pass)
        || input.named.len() != place.pops.len()
        || input.eligible.len() != place.pops.len()
        || input.leave.len() != place.pops.len()
    {
        return Err(fail());
    }
    let quitter_input = QuitterInputs {
        named: input.named,
        destination_building: input.building,
        offer: input.offer,
        leave: input.leave,
        eligible: input.eligible,
        pass: input.pass,
    };
    let special = place.buildings[input.building].kind == "storehouse"
        || place.buildings[input.building].storage.is_some()
        || (!input.job.pop_types.is_empty()
            && input.job.pop_types.iter().all(|kind| kind == "clergy"));
    let quitters = if special {
        Vec::new()
    } else {
        quitters(rules, place, &quitter_input)?
    };
    let unemployed = unemployed_pools(rules, place, input.named, input.job, input.eligible)?;
    let mut pools = [
        SexCounts::default(),
        SexCounts::default(),
        SexCounts::default(),
    ];
    for row in &quitters {
        let value = if row.sex == Sex::Man {
            &mut pools[0].men
        } else {
            &mut pools[0].women
        };
        *value = value.saturating_add(row.count);
    }
    for row in &unemployed {
        pools[1].men = pools[1].men.saturating_add(row.people.men);
        pools[1].women = pools[1].women.saturating_add(row.people.women);
    }
    for row in input.movement {
        pools[2].men = pools[2].men.saturating_add(row.people.men);
        pools[2].women = pools[2].women.saturating_add(row.people.women);
    }
    let mut occupied = SexCounts::default();
    for entry in &place.buildings[input.building].employment {
        let count = entry
            .sex_jobs
            .get(&input.job.id)
            .cloned()
            .unwrap_or_default();
        occupied.men = occupied.men.checked_add(count.men).ok_or_else(fail)?;
        occupied.women = occupied.women.checked_add(count.women).ok_or_else(fail)?;
    }
    if occupied.men.checked_add(occupied.women).ok_or_else(fail)? >= input.places {
        return Ok(None);
    }
    let room = SexCounts {
        men: crate::population::sex_capacity(
            input.places,
            input.job.sex_max.as_ref().map_or(1000, |cap| cap.men),
        )
        .ok_or_else(fail)?
        .saturating_sub(occupied.men),
        women: crate::population::sex_capacity(
            input.places,
            input.job.sex_max.as_ref().map_or(1000, |cap| cap.women),
        )
        .ok_or_else(fail)?
        .saturating_sub(occupied.women),
    };
    let Some(choice) = choose(
        input.carry,
        input.job.sex_target.as_ref().map(|target| target.women),
        input.pass,
        &pools,
        &room,
    ) else {
        return Ok(None);
    };
    let has = |people: &SexCounts| {
        if choice.sex == Sex::Man {
            people.men > 0
        } else {
            people.women > 0
        }
    };
    let source = match choice.source {
        0 => HireSource::Quitter(
            quitters
                .into_iter()
                .find(|entry| entry.sex == choice.sex)
                .ok_or_else(fail)?,
        ),
        1 => HireSource::Unemployed(
            unemployed
                .into_iter()
                .find(|entry| has(&entry.people))
                .ok_or_else(fail)?
                .pop,
        ),
        2 => {
            let row = input
                .movement
                .iter()
                .find(|entry| has(&entry.people))
                .ok_or_else(fail)?;
            HireSource::Movement {
                source_place: row.source_place,
                source_pop: row.source_pop,
            }
        }
        _ => return Err(fail()),
    };
    Ok(Some(NextHire { choice, source }))
}

/// Inputs for the movement sources available to a job's next hire.
pub struct MovementInputs<'a> {
    /// Named census by place and population.
    pub named: &'a [Vec<Population>],
    /// Remaining shared leave budgets by place and population.
    pub leave: &'a [Vec<u64>],
    /// Neighbouring places in nearest-first order.
    pub nearby: &'a std::collections::BTreeMap<String, Vec<crate::NearbyPlace>>,
    /// Monthly snapshots and staged arrivals.
    pub ledger: &'a crate::place_movement::StagedLedger,
    /// Destination place index.
    pub destination_place: usize,
    /// Destination building index.
    pub destination_building: usize,
    /// Job receiving the recruit.
    pub job: &'a ProductionJob,
    /// Destination committed offer.
    pub offer: u64,
}

/// Find eligible movement sources in local then nearest-neighbour order.
/// Counts are the individual next-hire pool, not capped by shared leave slots.
///
/// # Errors
/// Rejects inconsistent place data, wages, ranges, leave budgets or censuses.
pub fn movement_candidates(
    rules: &Rules,
    economy: &crate::EconomyState,
    input: &MovementInputs<'_>,
) -> Result<Vec<MovementPool>, DataError> {
    let destination = economy
        .places
        .get(input.destination_place)
        .ok_or_else(fail)?;
    let building = destination
        .buildings
        .get(input.destination_building)
        .ok_or_else(fail)?;
    if input.named.len() != economy.places.len() || input.leave.len() != economy.places.len() {
        return Err(fail());
    }
    let definition = rules
        .buildings
        .iter()
        .find(|item| item.id == building.kind)
        .ok_or_else(fail)?;
    let Some(kind) = input
        .job
        .pop_types
        .iter()
        .find(|kind| kind.as_str() == "clergy" || kind.as_str() == "labourer")
    else {
        return Ok(Vec::new());
    };
    let range = definition.recruit_range_m.ok_or_else(fail)?;
    let mut locations = vec![input.destination_place];
    if let Some(nearby) = input.nearby.get(&destination.id) {
        for neighbour in nearby {
            if neighbour.distance_m > range {
                continue;
            }
            if let Some(index) = economy
                .places
                .iter()
                .position(|place| place.id == neighbour.id)
                && !locations.contains(&index)
            {
                locations.push(index);
            }
        }
    }
    let mut result = Vec::new();
    for source_place in locations {
        let place = &economy.places[source_place];
        if input.leave[source_place].len() != place.pops.len()
            || input.named[source_place].len() != place.pops.len()
        {
            return Err(fail());
        }
        for source_pop in
            crate::source_order(rules, place, kind, input.offer, &input.leave[source_place])?
        {
            let pop = &place.pops[source_pop];
            let minimum =
                crate::wages::pop_minimum_wage(rules, &destination.prices_milli, pop, kind)
                    .ok_or_else(fail)?;
            if minimum > input.offer {
                continue;
            }
            let people = crate::place_movement::movement_pool(
                rules,
                place,
                source_place,
                source_pop,
                &input.named[source_place][source_pop],
                input.ledger,
            )?;
            if people.men > 0 || people.women > 0 {
                result.push(MovementPool {
                    source_place,
                    source_pop,
                    people,
                });
            }
        }
    }
    Ok(result)
}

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
fn commit_hire_inner(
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
        }
        HireSource::Movement {
            source_place,
            source_pop,
        } => {
            if *source_place >= next.places.len()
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
            let kind = input
                .job
                .pop_types
                .iter()
                .find(|kind| kind.as_str() == "clergy" || kind.as_str() == "labourer")
                .ok_or_else(fail)?;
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
                crate::place_movement::move_local_primary_deferred(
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
                let (_, target, _) = crate::place_movement::move_remote_primary_deferred(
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
fn run_turn_inner(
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

#[derive(Clone)]
struct PlaceJob {
    building: usize,
    order: usize,
    pool: crate::JobPool,
    offer: u64,
    special: u8,
}

fn place_jobs(rules: &Rules, place: &PlaceState) -> Result<Vec<PlaceJob>, DataError> {
    let mut jobs = Vec::new();
    for (building, state) in place.buildings.iter().enumerate() {
        let definition = rules
            .buildings
            .iter()
            .find(|item| item.id == state.kind)
            .ok_or_else(fail)?;
        let levels = if definition.methods.is_empty() {
            vec![state.levels]
        } else {
            crate::working_method_levels(state)?
        };
        for (order, pool) in crate::building_job_pools(definition, &levels)?
            .into_iter()
            .enumerate()
        {
            let special = if state.kind == "storehouse" || state.storage.is_some() {
                2
            } else {
                u8::from(
                    !pool.job.pop_types.is_empty()
                        && pool.job.pop_types.iter().all(|kind| kind == "clergy"),
                )
            };
            let offer = if special == 2 {
                0
            } else if definition.methods.is_empty() {
                u64::try_from(
                    u128::from(state.posted_wage()) * u128::from(pool.job.wage_weight_pm) / 1000,
                )
                .map_err(|_| fail())?
            } else {
                state.wage_offers.get(&pool.job.id).copied().unwrap_or(0)
            };
            jobs.push(PlaceJob {
                building,
                order,
                pool,
                offer,
                special,
            });
        }
    }
    jobs.sort_by_key(|job| {
        (
            job.special,
            std::cmp::Reverse(if job.special == 0 { job.offer } else { 0 }),
            job.building,
            job.order,
        )
    });
    Ok(jobs)
}

/// Inputs for internal owner placement before job turns.
pub struct FillPlacement<'a> {
    /// Calendar month.
    pub month: u8,
    /// Number of days in the calendar month.
    pub month_days: u64,
    /// Frozen prices by place order.
    pub prices: &'a [Vec<u64>],
    /// Place fertility quality.
    pub quality: &'a std::collections::BTreeMap<String, u16>,
}

/// Inputs for the place-wide monthly hiring and movement phase, after housing and rent.
pub struct FillInputs<'a> {
    /// Named census by place and population slot.
    pub named: &'a std::collections::BTreeMap<String, Vec<Population>>,
    /// Recruitment neighbours in nearest-first order.
    pub nearby: &'a std::collections::BTreeMap<String, Vec<crate::NearbyPlace>>,
    /// Optional owner placement, after below-minimum quits.
    pub placement: Option<FillPlacement<'a>>,
    /// Full-day heating degree-hours by destination place.
    pub degree_hours: &'a std::collections::BTreeMap<String, u64>,
}

/// Fill all places' jobs in two ordinary passes, then the special religious and keeper turns.
/// Returns movement counts in destination place and population order.
///
/// # Errors
/// Rejects inconsistent inputs, hiring, or grouped movement without mutation.
#[expect(
    clippy::too_many_lines,
    reason = "The monthly phase shares leave and job budgets across its ordered passes."
)]
pub fn fill_places(
    rules: &Rules,
    economy: &mut crate::EconomyState,
    input: &FillInputs<'_>,
) -> Result<Vec<Vec<u64>>, DataError> {
    let mut next = economy.clone();
    let mut named = next
        .places
        .iter()
        .map(|place| input.named.get(&place.id).cloned().ok_or_else(fail))
        .collect::<Result<Vec<_>, _>>()?;
    if next
        .places
        .iter()
        .zip(&named)
        .any(|(place, census)| place.pops.len() != census.len())
    {
        return Err(fail());
    }
    let mut ledger =
        crate::place_movement::StagedLedger::snapshot_world_with_named(rules, &next, &named)
            .map_err(|mut error| {
                error.problem = format!("{}; hiring snapshot", error.problem);
                error
            })?;
    for (place_index, place) in next.places.iter_mut().enumerate() {
        crate::fill_monthly_hiring(rules, place)?;
        if let Some(placement) = &input.placement {
            let prices = placement.prices.get(place_index).ok_or_else(fail)?;
            let quality = placement
                .quality
                .get(&place.id)
                .copied()
                .unwrap_or(rules.fertility_reference_pm);
            for building_index in 0..place.buildings.len() {
                let definition = rules
                    .buildings
                    .iter()
                    .find(|item| item.id == place.buildings[building_index].kind)
                    .ok_or_else(fail)?;
                if definition.methods.is_empty() || place.buildings[building_index].abandoned {
                    continue;
                }
                let mut held = vec![std::collections::BTreeMap::new(); place.pops.len()];
                for (pop, jobs) in held.iter_mut().enumerate() {
                    for id in place.buildings[building_index].employment[pop].jobs.keys() {
                        jobs.insert(
                            id.clone(),
                            crate::trade::held_job_counts(place, building_index, pop, id)?,
                        );
                    }
                }
                crate::switching::place_internal_for_days(
                    rules,
                    prices,
                    &mut place.pops,
                    &mut place.buildings[building_index],
                    definition,
                    building_index,
                    placement.month,
                    placement.month_days,
                    quality,
                    &held,
                    &place.waters,
                )
                .map_err(|mut error| {
                    error.problem = format!(
                        "{}; owner placement at {} building {}",
                        error.problem, place.id, building_index
                    );
                    error
                })?;
            }
        }
    }
    let mut leave = Vec::new();
    for (place, census) in next.places.iter_mut().zip(&named) {
        let mut per_pop = Vec::new();
        for (index, pop) in place.pops.iter_mut().enumerate() {
            let home = place
                .trade
                .anonymous_at_home(index, &pop.cells, &census[index])
                .ok_or_else(fail)?;
            per_pop.push(crate::accrue_leave(
                home.workers(),
                0,
                rules.leave_pm,
                &mut pop.leave_carry,
            )?);
        }
        leave.push(per_pop);
    }
    for destination in 0..next.places.len() {
        let jobs = place_jobs(rules, &next.places[destination])?;
        let mut per_job = std::collections::BTreeMap::<(usize, String), u64>::new();
        for pass in 1..=2 {
            for row in jobs
                .iter()
                .filter(|row| row.special == 0 && (pass == 2 || row.pool.job.sex_target.is_some()))
            {
                let key = (row.building, row.pool.job.id.clone());
                if !per_job.contains_key(&key) {
                    let occupied = next.places[destination].buildings[row.building]
                        .employment
                        .iter()
                        .try_fold(0_u64, |n, entry| {
                            n.checked_add(entry.jobs.get(&row.pool.job.id).copied().unwrap_or(0))
                        })
                        .ok_or_else(fail)?;
                    let open = row.pool.places.saturating_sub(occupied);
                    per_job.insert(key.clone(), crate::hiring_cap(open, rules.hire_pm)?);
                }
                let budget = *per_job.get(&key).ok_or_else(fail)?;
                if budget == 0 {
                    continue;
                }
                let degree_hours = input
                    .degree_hours
                    .get(&next.places[destination].id)
                    .copied()
                    .unwrap_or(0);
                let result = run_turn_inner(
                    rules,
                    &mut next,
                    &mut ledger,
                    &mut named,
                    &mut leave,
                    &TurnInputs {
                        destination_place: destination,
                        destination_building: row.building,
                        job: &row.pool.job,
                        places: row.pool.places,
                        offer: row.offer,
                        pass,
                        budget,
                        nearby: input.nearby,
                        degree_hours,
                    },
                )
                .map_err(|mut error| {
                    error.problem = format!(
                        "{}; ordinary turn at {} job {}",
                        error.problem, next.places[destination].id, row.pool.job.id
                    );
                    error
                })?;
                *per_job.get_mut(&key).ok_or_else(fail)? =
                    budget.checked_sub(result.hired).ok_or_else(fail)?;
            }
        }
        for row in jobs.iter().filter(|row| row.special > 0) {
            let occupied = next.places[destination].buildings[row.building]
                .employment
                .iter()
                .try_fold(0_u64, |n, entry| {
                    n.checked_add(entry.jobs.get(&row.pool.job.id).copied().unwrap_or(0))
                })
                .ok_or_else(fail)?;
            let open = row.pool.places.saturating_sub(occupied);
            let budget = if next.places[destination].buildings[row.building]
                .storage
                .is_some()
            {
                open
            } else {
                crate::hiring_cap(open, rules.hire_pm)?
            };
            let degree_hours = input
                .degree_hours
                .get(&next.places[destination].id)
                .copied()
                .unwrap_or(0);
            run_turn_inner(
                rules,
                &mut next,
                &mut ledger,
                &mut named,
                &mut leave,
                &TurnInputs {
                    destination_place: destination,
                    destination_building: row.building,
                    job: &row.pool.job,
                    places: row.pool.places,
                    offer: row.offer,
                    pass: 2,
                    budget,
                    nearby: input.nearby,
                    degree_hours,
                },
            )
            .map_err(|mut error| {
                error.problem = format!(
                    "{}; special turn at {} job {}",
                    error.problem, next.places[destination].id, row.pool.job.id
                );
                error
            })?;
        }
    }
    let movement = ledger
        .settle_with_movement(rules, &mut next, &named)
        .map_err(|mut error| {
            error.problem = format!("{}; household settlement", error.problem);
            error
        })?;
    *economy = next;
    Ok(movement)
}

/// Inputs for the monthly housing, rent, hiring, movement and satisfaction phase.
pub struct MonthlyInputs<'a> {
    /// Game date, on the first day of a month.
    pub date: ck_sim::Date,
    /// Named census by place and pop.
    pub named: &'a std::collections::BTreeMap<String, Vec<Population>>,
    /// Natural shelter by place.
    pub shelter: &'a std::collections::BTreeMap<String, u64>,
    /// Recruitment neighbours in nearest-first order.
    pub nearby: &'a std::collections::BTreeMap<String, Vec<crate::NearbyPlace>>,
    /// Committed prices by place order.
    pub prices: &'a [Vec<u64>],
    /// Place fertility quality.
    pub quality: &'a std::collections::BTreeMap<String, u16>,
    /// Destination full-day heating degree-hours.
    pub degree_hours: &'a std::collections::BTreeMap<String, u64>,
}

/// Run the monthly non-vital economy after consumption and before daily demography.
/// Rent precedes movement snapshots; vital events and ageing belong to the daily/hourly plans.
///
/// # Errors
/// Rejects inconsistent housing, ledger, wage, movement or satisfaction data atomically.
pub fn monthly_phase(
    rules: &Rules,
    economy: &mut crate::EconomyState,
    production: &mut crate::ProductionLedger,
    input: &MonthlyInputs<'_>,
) -> Result<(), DataError> {
    if input.date.day != 1 || !(1..=12).contains(&input.date.month) {
        return Err(fail());
    }
    let mut next = economy.clone();
    let mut next_production = production.clone();
    crate::reconcile_intervening_stock(rules, &next, &mut next_production)?;
    let days = ck_sim::days_in_month(input.date.year, input.date.month).map_err(|_| fail())?;
    for (index, place) in next.places.iter_mut().enumerate() {
        let shelter = input.shelter.get(&place.id).copied().unwrap_or(0);
        for pop in &mut place.pops {
            pop.housed_last = pop.short_on_rent;
        }
        let fill = crate::housing_fill(rules, place, shelter)?;
        let place_ledger = next_production
            .places
            .get_mut(index)
            .filter(|row| row.place_id == place.id)
            .ok_or_else(fail)?;
        crate::collect_monthly_rent(rules, place, &fill, u64::from(days), place_ledger)?;
        for pop in &mut place.pops {
            pop.consumption.fuel_need_month = 0;
            pop.consumption.fuel_burned_month = 0;
        }
    }
    let movement = fill_places(
        rules,
        &mut next,
        &FillInputs {
            named: input.named,
            nearby: input.nearby,
            degree_hours: input.degree_hours,
            placement: Some(FillPlacement {
                month: input.date.month,
                month_days: u64::from(days),
                prices: input.prices,
                quality: input.quality,
            }),
        },
    )?;
    crate::reconcile_intervening_stock(rules, &next, &mut next_production)?;
    crate::charge_storehouse_fees(
        rules,
        &mut next,
        usize::from(input.date.month - 1),
        input.date.year,
        &mut next_production,
    )?;
    for place in &mut next.places {
        for pop in &mut place.pops {
            let kind = rules
                .pop_types
                .iter()
                .find(|candidate| candidate.id == pop.kind)
                .ok_or_else(fail)?;
            let target = crate::satisfaction_baseline(
                kind,
                [
                    pop.consumption.necessities_pm,
                    pop.consumption.niceties_pm,
                    pop.consumption.luxuries_pm,
                ],
            );
            pop.consumption.satisfaction = i16::try_from(crate::drift_value(
                i64::from(pop.consumption.satisfaction),
                target,
                100,
                1000,
                &mut pop.consumption.drift_carries[3],
                -100,
                100,
            )?)
            .map_err(|_| fail())?;
        }
    }
    next_production.movement_by_pop = movement;
    for (index, place) in next.places.iter().enumerate() {
        let intake = next_production.intake_pm.get_mut(index).ok_or_else(fail)?;
        intake.resize(place.pops.len(), 0);
    }
    *economy = next;
    *production = next_production;
    Ok(())
}
