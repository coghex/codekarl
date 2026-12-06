//! Seeded hourly work accidents over anonymous at-home job rosters.

use crate::{
    DataError, PlaceState, Rules, missing_data,
    population::{EmploymentChoice, Population, Sex},
};
use num_bigint::BigInt;
use num_rational::BigRational;

fn fail() -> DataError {
    missing_data(
        "work.accident".into(),
        "invalid job, roster, rate, or event",
    )
}

fn roll(stream: &mut ck_sim::Stream, chance: &BigRational) -> Result<bool, DataError> {
    if chance < &BigRational::from_integer(0.into()) {
        return Err(fail());
    }
    if chance >= &BigRational::from_integer(1.into()) {
        return Ok(true);
    }
    Ok(BigInt::from(stream.draw()) * chance.denom() < chance.numer() * (BigInt::from(1_u8) << 64))
}

fn accident_count(
    stream: &mut ck_sim::Stream,
    expected: &BigRational,
    people: u64,
) -> Result<u64, DataError> {
    if expected < &BigRational::from_integer(0.into()) {
        return Err(fail());
    }
    let whole = expected.numer() / expected.denom();
    let fraction = expected - BigRational::from_integer(whole.clone());
    let additional = u64::from(roll(stream, &fraction)?);
    Ok(u64::try_from(whole)
        .unwrap_or(people)
        .min(people)
        .saturating_add(additional)
        .min(people))
}

/// Validate the work-hour draws without changing the place. True means no accident is scheduled.
pub(crate) fn quiet(
    rules: &Rules,
    place: &PlaceState,
    named: &[Population],
    seed: u64,
    when: ck_sim::GameTime,
) -> Result<bool, DataError> {
    if named.len() != place.pops.len() {
        return Err(fail());
    }
    let date = when.date().map_err(|_| fail())?;
    if !(6..18).contains(&date.hour) {
        return Ok(true);
    }
    let next = place;
    // Each worker holds one job, so an accident cannot change another job's roster.
    let job_rosters = (0..next.pops.len())
        .map(|pop| crate::place_ageing::rosters(rules, next, pop))
        .collect::<Option<Vec<_>>>()
        .ok_or_else(fail)?;
    for building_index in 0..next.buildings.len() {
        let building = &next.buildings[building_index];
        let def = rules
            .buildings
            .iter()
            .find(|row| row.id == building.kind)
            .ok_or_else(fail)?;
        let levels = if def.methods.is_empty() {
            vec![building.levels]
        } else {
            crate::working_method_levels(building).map_err(|_| fail())?
        };
        let pools = crate::building_job_pools(def, &levels).map_err(|_| fail())?;
        for pool in pools {
            let mut roster = Vec::with_capacity(next.pops.len());
            for jobs in &job_rosters {
                let get = |sex: usize| {
                    jobs[sex]
                        .iter()
                        .find(|row| {
                            row.building as usize == building_index && row.job == pool.job.id
                        })
                        .map_or(0, |row| row.count)
                };
                roster.push([get(0), get(1)]);
            }
            let totals = roster
                .iter()
                .try_fold([0_u64; 2], |mut sum, row| {
                    sum[0] = sum[0].checked_add(row[0])?;
                    sum[1] = sum[1].checked_add(row[1])?;
                    Some(sum)
                })
                .ok_or_else(fail)?;
            let n = totals[0].checked_add(totals[1]).ok_or_else(fail)?;
            if n == 0 {
                continue;
            }
            let men = rules
                .causes
                .work_rate(def, &levels, &pool.job.id, Sex::Man)
                .ok_or_else(fail)?;
            let women = rules
                .causes
                .work_rate(def, &levels, &pool.job.id, Sex::Woman)
                .ok_or_else(fail)?;
            let rates = [men, women];
            let expected = (0..2)
                .map(|sex| (&rates[sex].0 + &rates[sex].1) * BigInt::from(totals[sex]))
                .sum::<BigRational>()
                / BigInt::from(1_000_000_u64 * 365 * 12);
            let capped_mean = BigRational::new(
                BigInt::from(800 + 120 * n.min(2) + 60 * n.min(4) + 20 * n.min(12)),
                1000.into(),
            );
            let mut stream = ck_sim::Stream::new(
                seed,
                format!("work.accident:{}:{building_index}:{}", next.id, pool.job.id),
                when,
            );
            let accidents = accident_count(&mut stream, &(expected / capped_mean), n)?;
            if accidents > 0 {
                return Ok(false);
            }
        }
    }
    Ok(true)
}

/// Run work accidents during the working day, atomically for one place.
///
/// # Errors
/// Rejects inconsistent rosters or rates without changing the place.
pub fn hour(
    rules: &Rules,
    place: &mut PlaceState,
    named: &[Population],
    seed: u64,
    when: ck_sim::GameTime,
) -> Result<(), DataError> {
    let mut next = place.clone();
    hour_in_place(rules, &mut next, named, seed, when, None)?;
    *place = next;
    Ok(())
}

#[expect(
    clippy::too_many_lines,
    reason = "The roster and casualty draws form one ordered event."
)]
pub(crate) fn hour_in_place(
    rules: &Rules,
    place: &mut PlaceState,
    named: &[Population],
    seed: u64,
    when: ck_sim::GameTime,
    mut book: Option<&mut crate::contracts::ContractBook>,
) -> Result<(), DataError> {
    if named.len() != place.pops.len() {
        return Err(fail());
    }
    let date = when.date().map_err(|_| fail())?;
    if !(6..18).contains(&date.hour) {
        return Ok(());
    }
    let next = &mut *place;
    // Each worker holds one job, so an accident cannot change another job's roster.
    let job_rosters = (0..next.pops.len())
        .map(|pop| crate::place_ageing::rosters(rules, &*next, pop))
        .collect::<Option<Vec<_>>>()
        .ok_or_else(fail)?;
    for building_index in 0..next.buildings.len() {
        let building = &next.buildings[building_index];
        let def = rules
            .buildings
            .iter()
            .find(|row| row.id == building.kind)
            .ok_or_else(fail)?;
        let levels = if def.methods.is_empty() {
            vec![building.levels]
        } else {
            crate::working_method_levels(building).map_err(|_| fail())?
        };
        let pools = crate::building_job_pools(def, &levels).map_err(|_| fail())?;
        for pool in pools {
            let mut roster = Vec::with_capacity(next.pops.len());
            for jobs in &job_rosters {
                let get = |sex: usize| {
                    jobs[sex]
                        .iter()
                        .find(|row| {
                            row.building as usize == building_index && row.job == pool.job.id
                        })
                        .map_or(0, |row| row.count)
                };
                roster.push([get(0), get(1)]);
            }
            let totals = roster
                .iter()
                .try_fold([0_u64; 2], |mut sum, row| {
                    sum[0] = sum[0].checked_add(row[0])?;
                    sum[1] = sum[1].checked_add(row[1])?;
                    Some(sum)
                })
                .ok_or_else(fail)?;
            let n = totals[0].checked_add(totals[1]).ok_or_else(fail)?;
            if n == 0 {
                continue;
            }
            let men = rules
                .causes
                .work_rate(def, &levels, &pool.job.id, Sex::Man)
                .ok_or_else(fail)?;
            let women = rules
                .causes
                .work_rate(def, &levels, &pool.job.id, Sex::Woman)
                .ok_or_else(fail)?;
            let rates = [men, women];
            let expected = (0..2)
                .map(|sex| (&rates[sex].0 + &rates[sex].1) * BigInt::from(totals[sex]))
                .sum::<BigRational>()
                / BigInt::from(1_000_000_u64 * 365 * 12);
            let capped_mean = BigRational::new(
                BigInt::from(800 + 120 * n.min(2) + 60 * n.min(4) + 20 * n.min(12)),
                1000.into(),
            );
            let mut stream = ck_sim::Stream::new(
                seed,
                format!("work.accident:{}:{building_index}:{}", next.id, pool.job.id),
                when,
            );
            let accidents = accident_count(&mut stream, &(expected / capped_mean), n)?;
            let job = EmploymentChoice::Job {
                building: u32::try_from(building_index).map_err(|_| fail())?,
                job: pool.job.id.clone(),
            };
            'accidents: for _ in 0..accidents {
                let remaining = roster
                    .iter()
                    .try_fold(0_u64, |sum, row| {
                        sum.checked_add(row[0])?.checked_add(row[1])
                    })
                    .ok_or_else(fail)?;
                if remaining == 0 {
                    break;
                }
                let draw = stream.below(1000).map_err(|_| fail())?;
                let victims = (if draw < 800 {
                    1
                } else if draw < 920 {
                    2
                } else if draw < 980 {
                    4
                } else {
                    12
                })
                .min(remaining);
                for _ in 0..victims {
                    let weighted = [0, 1].map(|sex| {
                        (&rates[sex].0 + &rates[sex].1)
                            * BigInt::from(roster.iter().map(|row| row[sex]).sum::<u64>())
                    });
                    let total = &weighted[0] + &weighted[1];
                    if total == BigRational::from_integer(0.into()) {
                        break 'accidents;
                    }
                    let sex_index = usize::from(!roll(&mut stream, &(&weighted[0] / &total))?);
                    let sex = if sex_index == 0 { Sex::Man } else { Sex::Woman };
                    let count = roster
                        .iter()
                        .try_fold(0_u64, |sum, row| sum.checked_add(row[sex_index]))
                        .ok_or_else(fail)?;
                    let mut choice = stream.below(count).map_err(|_| fail())?;
                    let mut chosen = None;
                    for (pop, row) in roster.iter_mut().enumerate() {
                        if choice < row[sex_index] {
                            row[sex_index] -= 1;
                            chosen = Some(pop);
                            break;
                        }
                        choice -= row[sex_index];
                    }
                    let pop = chosen.ok_or_else(fail)?;
                    let cell =
                        crate::deaths::DeathPlans::index(sex, crate::population::Stage::Adult);
                    let factor = crate::food_energy::vulnerability(
                        &rules.food_energy,
                        "work",
                        &next.pops[pop].consumption.nutrients[cell],
                    )
                    .ok_or_else(fail)?;
                    let death_chance = (&rates[sex_index].0
                        / (&rates[sex_index].0 + &rates[sex_index].1)
                        * factor)
                        .min(BigRational::from_integer(1.into()));
                    let death = roll(&mut stream, &death_chance)?;
                    if death {
                        if let Some(book) = book.as_deref_mut() {
                            crate::place_deaths::remove_from_job_with_estates(
                                rules,
                                &mut *next,
                                pop,
                                &named[pop],
                                sex,
                                &job,
                                book,
                            )?;
                        } else {
                            crate::place_deaths::remove_from_job(
                                rules,
                                &mut *next,
                                pop,
                                &named[pop],
                                sex,
                                &job,
                            )?;
                        }
                        if !next.pops[pop].demography.death("work", sex) {
                            return Err(fail());
                        }
                        next.pops[pop].counters.current.deaths = next.pops[pop]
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
                    } else {
                        crate::place_disability::move_adult_from_job(
                            rules,
                            &mut *next,
                            pop,
                            &named[pop],
                            sex,
                            &job,
                        )?;
                    }
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn large_expected_accident_count_keeps_whole_events_and_caps_to_people() {
        let time = ck_sim::GameTime::from_date(ck_sim::Date {
            year: 768,
            month: 1,
            day: 1,
            hour: 6,
        })
        .unwrap();
        let mut stream = ck_sim::Stream::new(42, "test.work", time);
        let expectation = BigRational::new(21.into(), 4.into());
        let count = accident_count(&mut stream, &expectation, 20).unwrap();
        assert!((5..=6).contains(&count));
        let mut stream = ck_sim::Stream::new(42, "test.work", time);
        assert_eq!(accident_count(&mut stream, &expectation, 2).unwrap(), 2);
    }
}
